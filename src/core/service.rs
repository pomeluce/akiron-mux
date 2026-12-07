use serde_json::Map;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::adapters::{adapter, AuthState, BackupClassification, PlanContext};
use crate::core::apply::{evaluate_sync_with_desired, load_official_auth_restore, restore_snapshot, Applier, ApplyOptions, ApplyOutcome, ApplyRequest};
use crate::core::backup::{BackupFileInput, BackupManager, BackupRecord};
use crate::core::command::{CommandRunner, LocalCommandRunner};
use crate::core::config::ConfigStore;
use crate::core::credentials::{CredentialStore, OsCredentialStore};
use crate::core::diagnostics;
use crate::core::error::{Error, Result};
use crate::core::fingerprint::sha256_hex;
use crate::core::import::{self, ImportPreview};
use crate::core::model::{
    credential_ref, now_rfc3339, AppConfig, AppliedState, ClaudeProfile, Profile, ProfileMode, SyncState, Target, TargetKind, TargetStatus, ToolDetection, ToolId,
};
use crate::core::redaction::{redact_path, redact_text};
use crate::targets::discovery;
use crate::targets::exec::TargetExecutor;
use crate::targets::io::{LocalTargetIo, TargetIo};
use crate::targets::paths::{host_path_for_native, native_parent, PathPair, TargetPaths};

#[derive(Clone, Debug)]
pub struct ToolStatus
{
    pub tool: ToolId,
    pub detection: Option<ToolDetection>,
    pub active_profile: Option<Profile>,
    pub applied: Option<AppliedState>,
    pub sync: SyncState,
    pub auth: Option<AuthState>,
    pub warnings: Vec<String>,
    pub config_paths: Vec<String>,
    pub credential_available: Option<bool>,
}

#[derive(Debug)]
pub struct ToolApplyResult
{
    pub tool: ToolId,
    pub result: std::result::Result<ApplyOutcome, Error>,
}

#[derive(Clone, Debug)]
pub struct RestoreOutcome
{
    pub backup_id: String,
    pub new_backup_id: Option<String>,
    pub files_restored: Vec<String>,
    pub warnings: Vec<String>,
}

/// A secret-free description of what an apply would change.
#[derive(Clone, Debug)]
pub struct ApplyPreview
{
    pub tool: ToolId,
    pub profile_id: String,
    pub files: Vec<PreviewFile>,
    pub managed_changes: Vec<PreviewChange>,
    pub secret_changes: Vec<PreviewSecretChange>,
    pub warnings: Vec<String>,
    pub sync: SyncState,
}

#[derive(Clone, Debug)]
pub struct PreviewFile
{
    pub logical_name: String,
    pub native_path: String,
    pub action: &'static str,
}

#[derive(Clone, Debug)]
pub struct PreviewChange
{
    pub field: String,
    pub current: String,
    pub desired: String,
}

#[derive(Clone, Debug)]
pub struct PreviewSecretChange
{
    pub field: String,
    pub current_present: bool,
    pub desired_present: bool,
}

pub struct AkmuxService
{
    store: ConfigStore,
    credentials: Arc<dyn CredentialStore>,
    io: Arc<dyn TargetIo>,
    runner: Arc<dyn CommandRunner>,
    backups: BackupManager,
}

impl AkmuxService
{
    pub fn open_default() -> Result<Self>
    {
        let store = ConfigStore::open_default()?;
        let credentials: Arc<dyn CredentialStore> = Arc::new(OsCredentialStore::new());
        let io: Arc<dyn TargetIo> = Arc::new(LocalTargetIo);
        let runner: Arc<dyn CommandRunner> = Arc::new(LocalCommandRunner);
        Ok(Self::new(store, credentials, io, runner))
    }

    pub fn new(store: ConfigStore, credentials: Arc<dyn CredentialStore>, io: Arc<dyn TargetIo>, runner: Arc<dyn CommandRunner>) -> Self
    {
        let backups = BackupManager::new(store.backups_dir(), credentials.clone());
        Self {
            store,
            credentials,
            io,
            runner,
            backups,
        }
    }

    pub fn store(&self) -> &ConfigStore
    {
        &self.store
    }

    pub fn config_path(&self) -> PathBuf
    {
        self.store.config_path()
    }

    pub fn credentials(&self) -> &dyn CredentialStore
    {
        self.credentials.as_ref()
    }

    pub fn backups(&self) -> &BackupManager
    {
        &self.backups
    }

    pub fn load(&self) -> Result<AppConfig>
    {
        self.store.load()
    }

    pub fn save(&self, config: &AppConfig) -> Result<()>
    {
        self.store.save(config)
    }

    pub fn collect_target_refresh(&self, config: &AppConfig, options: discovery::RefreshOptions) -> discovery::DiscoveryResult
    {
        discovery::collect_target_refresh(config, options, self.runner.clone(), self.io.as_ref())
    }

    pub fn apply_target_refresh(&self, config: &mut AppConfig, discovered: discovery::DiscoveryResult) -> Result<Vec<String>>
    {
        let warnings = discovery::apply_target_refresh(config, discovered);
        self.store.save(config)?;
        Ok(warnings)
    }

    pub fn refresh_targets(&self, config: &mut AppConfig) -> Result<Vec<String>>
    {
        let discovered = self.collect_target_refresh(config, discovery::RefreshOptions::default());
        self.apply_target_refresh(config, discovered)
    }

    pub fn status(&self, config: &AppConfig, target_id: &str, tool: ToolId) -> Result<ToolStatus>
    {
        let target = config.target(target_id)?.clone();
        let tool_state = target.tool(tool).clone();
        let paths = TargetPaths::new(&target);
        let detection = target.detection(tool).cloned();
        let mut warnings = detection.as_ref().map(|detection| detection.warnings.clone()).unwrap_or_default();
        if let Some(reason) = detection.as_ref().and_then(|detection| detection.reason.clone()) {
            if !warnings.iter().any(|warning| warning == &reason) {
                warnings.push(reason);
            }
        }
        let active_profile = tool_state.active_profile().cloned();
        let applied = tool_state.applied.clone();

        let (credential_available, desired_secret_digest) = if let Some(profile) = &active_profile {
            if profile.mode == ProfileMode::ThirdParty {
                if let Some(reference) = profile.credential_reference(target_id, tool) {
                    match self.credentials.get(&reference) {
                        Ok(Some(secret)) if !secret.is_empty() => (Some(true), Some(sha256_hex(secret.expose().as_bytes()))),
                        Ok(Some(_)) | Ok(None) => (Some(false), None),
                        Err(error) => {
                            warnings.push(format!("Credential storage could not be read: {error}"));
                            (None, None)
                        }
                    }
                } else {
                    (Some(false), None)
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let mut auth = None;
        let sync = if target.status != TargetStatus::Ready {
            SyncState::NeedsAttention {
                details: target.status_reason.clone().unwrap_or_else(|| "target is not ready".to_owned()),
            }
        } else {
            match &detection {
                None => SyncState::NeedsAttention {
                    details: "run target refresh to detect this CLI".to_owned(),
                },
                Some(detection) if !detection.installed => SyncState::NotInstalled,
                Some(detection) if detection.below_minimum => SyncState::Unsupported {
                    details: detection.reason.clone().unwrap_or_else(|| "CLI version is too old".to_owned()),
                },
                Some(detection)
                    if tool == ToolId::Antigravity
                        && active_profile.as_ref().is_some_and(|profile| profile.mode == ProfileMode::ThirdParty)
                        && target.is_antigravity_gateway_unsupported() =>
                {
                    SyncState::Unsupported {
                        details: detection
                            .reason
                            .clone()
                            .unwrap_or_else(|| "the Windows-native agy CLI does not support gateways".to_owned()),
                    }
                }
                Some(_) => {
                    let tool_adapter = adapter(tool);
                    match tool_adapter.read_native_state(&target, &paths, self.io.as_ref()) {
                        Ok(native) => match tool_adapter.parse_external_state(&target, &paths, &native) {
                            Ok(external) => {
                                auth = external.auth.clone();
                                for warning in &external.warnings {
                                    if !warnings.iter().any(|existing| existing == warning) {
                                        warnings.push(warning.clone());
                                    }
                                }
                                if let Some(profile) = &active_profile {
                                    if profile.mode == ProfileMode::ThirdParty && credential_available == Some(false) {
                                        warnings.push("This third-party profile has no key in credential storage.".to_owned());
                                    }
                                }
                                evaluate_sync_with_desired(Some(tool), &tool_state, &external, desired_secret_digest.as_deref())
                            }
                            Err(error) => SyncState::Corrupt { details: error.to_string() },
                        },
                        Err(error) => SyncState::Corrupt { details: error.to_string() },
                    }
                }
            }
        };

        Ok(ToolStatus {
            tool,
            detection,
            active_profile,
            applied,
            sync,
            auth,
            warnings,
            config_paths: paths.for_tool(tool).into_iter().map(|path| path.native).collect(),
            credential_available,
        })
    }

    pub fn profile_credential_available(&self, target_id: &str, tool: ToolId, profile: &Profile) -> Option<bool>
    {
        if profile.mode != ProfileMode::ThirdParty {
            return None;
        }
        let reference = profile.credential_reference(target_id, tool)?;
        match self.credentials.get(&reference) {
            Ok(Some(secret)) => Some(!secret.is_empty()),
            Ok(None) => Some(false),
            Err(_) => None,
        }
    }

    pub fn save_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, mut profile: Profile, make_active: bool) -> Result<Profile>
    {
        if profile.id.trim().is_empty() {
            profile.id = new_id();
        }
        profile.name = profile.name.trim().to_owned();
        if profile.name.is_empty() {
            return Err(Error::invalid("profile name must not be empty"));
        }
        profile.credential_ref = match profile.mode {
            ProfileMode::Official => None,
            ProfileMode::ThirdParty => Some(
                profile
                    .credential_ref
                    .clone()
                    .filter(|reference| !reference.trim().is_empty())
                    .unwrap_or_else(|| credential_ref(target_id, tool, &profile.id)),
            ),
        };
        normalize_profile(&mut profile, tool);
        if profile.created_at.is_none() {
            profile.created_at = Some(now_rfc3339());
        }
        profile.updated_at = Some(now_rfc3339());
        profile.validate(tool)?;

        let mut updated = config.clone();
        let old_third_party_ref = if profile.mode == ProfileMode::Official {
            updated
                .target(target_id)?
                .tool(tool)
                .profiles
                .iter()
                .find(|existing| existing.id == profile.id && existing.mode == ProfileMode::ThirdParty)
                .and_then(|existing| existing.credential_reference(target_id, tool))
        } else {
            None
        };
        let target = updated.target_mut(target_id)?;
        let state = target.tool_mut(tool);
        state.upsert_profile(profile.clone())?;
        if make_active {
            state.active_profile_id = Some(profile.id.clone());
        }
        self.store.save(&updated)?;
        *config = updated;
        if let Some(old_ref) = old_third_party_ref {
            let _ = self.credentials.delete(&old_ref);
        }
        Ok(profile)
    }

    pub fn delete_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<()>
    {
        let mut updated = config.clone();
        let target = updated.target_mut(target_id)?;
        let state = target.tool_mut(tool);
        let credential_reference = state
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .and_then(|profile| profile.credential_reference(target_id, tool));
        let original_len = state.profiles.len();
        state.profiles.retain(|profile| profile.id != profile_id);
        if state.profiles.len() == original_len {
            return Err(Error::ProfileNotFound(profile_id.to_owned()));
        }
        if state.active_profile_id.as_deref() == Some(profile_id) {
            state.active_profile_id = None;
        }
        self.store.save(&updated)?;
        *config = updated;
        if let Some(reference) = credential_reference {
            // Best effort after config commit succeeds: a credential left behind
            // is less harmful than a profile that cannot be removed because the keyring is locked.
            let _ = self.credentials.delete(&reference);
        }
        Ok(())
    }

    pub fn set_active_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<()>
    {
        let mut updated = config.clone();
        let target = updated.target_mut(target_id)?;
        let state = target.tool_mut(tool);
        state.profile(profile_id)?;
        state.active_profile_id = Some(profile_id.to_owned());
        self.store.save(&updated)?;
        *config = updated;
        Ok(())
    }

    pub fn set_secret(&self, config: &AppConfig, target_id: &str, tool: ToolId, profile_id: &str, secret: &str) -> Result<String>
    {
        if secret.trim().is_empty() {
            return Err(Error::invalid("key must not be empty"));
        }
        let profile = config.target(target_id)?.tool(tool).profile(profile_id)?;
        if profile.mode != ProfileMode::ThirdParty {
            return Err(Error::invalid("official profiles do not store a key"));
        }
        let reference = profile
            .credential_reference(target_id, tool)
            .ok_or_else(|| Error::MissingCredential(profile_id.to_owned()))?;
        self.credentials.set(&reference, secret)?;
        Ok(reference)
    }

    pub fn delete_secret(&self, config: &AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<()>
    {
        let profile = config.target(target_id)?.tool(tool).profile(profile_id)?;
        if let Some(reference) = profile.credential_reference(target_id, tool) {
            self.credentials.delete(&reference)?;
        }
        Ok(())
    }

    pub fn probe_credentials(&self) -> Result<()>
    {
        self.credentials.probe()?;
        Ok(())
    }

    pub fn preview_profile(&self, config: &AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<ApplyPreview>
    {
        let target = require_ready_target(config, target_id)?;
        let tool_state = target.tool(tool).clone();
        let profile = tool_state.profile(profile_id)?.clone();
        profile.validate(tool)?;
        let paths = TargetPaths::new(&target);
        let tool_adapter = adapter(tool);
        let native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
        let external = tool_adapter.parse_external_state(&target, &paths, &native)?;
        let active_secret_digest = tool_state
            .active_profile()
            .filter(|active| active.mode == ProfileMode::ThirdParty)
            .and_then(|active| active.credential_reference(target_id, tool))
            .and_then(|reference| self.credentials.get(&reference).ok().flatten())
            .map(|secret| sha256_hex(secret.expose().as_bytes()));
        let sync = evaluate_sync_with_desired(Some(tool), &tool_state, &external, active_secret_digest.as_deref());
        let mut warnings = Vec::new();

        let secret = if profile.mode == ProfileMode::ThirdParty {
            let reference = profile
                .credential_reference(target_id, tool)
                .ok_or_else(|| Error::MissingCredential(profile_id.to_owned()))?;
            match self.credentials.get(&reference) {
                Ok(Some(secret)) => Some(secret),
                Ok(None) => {
                    warnings.push("No key is saved for this profile; the preview uses a placeholder key.".to_owned());
                    Some(crate::core::credentials::SecretString::new("akmux-preview-placeholder"))
                }
                Err(error) => {
                    warnings.push(format!("Credential storage could not be read: {error}"));
                    Some(crate::core::credentials::SecretString::new("akmux-preview-placeholder"))
                }
            }
        } else {
            None
        };

        let official_auth_restore = load_official_auth_restore(&self.backups, target_id, tool, &profile, &tool_state, &external)?;

        let context = PlanContext {
            target: &target,
            paths: &paths,
            tool_state: &tool_state,
            native: &native,
            external: &external,
            secret,
            official_auth_restore,
        };
        let plan = tool_adapter.plan(&context, &profile)?;

        let mut files = Vec::new();
        for write in &plan.writes {
            files.push(PreviewFile {
                logical_name: write.logical_name.clone(),
                native_path: write.path.native.clone(),
                action: "write",
            });
        }
        for removal in &plan.removals {
            files.push(PreviewFile {
                logical_name: removal.logical_name.clone(),
                native_path: removal.path.native.clone(),
                action: "remove",
            });
        }

        let mut change_keys: std::collections::BTreeSet<&String> = external.managed.keys().collect();
        change_keys.extend(plan.expected.managed.keys());
        let mut managed_changes = Vec::new();
        for key in change_keys {
            let current = external.value(key);
            let desired = plan.expected.managed.get(key).cloned().unwrap_or(serde_json::Value::Null);
            if current != desired {
                managed_changes.push(PreviewChange {
                    field: key.clone(),
                    current: preview_value(&current),
                    desired: preview_value(&desired),
                });
            }
        }

        let mut secret_keys: std::collections::BTreeSet<&String> = external.secret_presence.keys().collect();
        secret_keys.extend(plan.expected.secret_presence.keys());
        let mut secret_changes = Vec::new();
        for key in secret_keys {
            let current_present = external.secret_presence.get(key).copied().unwrap_or(false);
            let desired_present = plan.expected.secret_presence.get(key).copied().unwrap_or(false);
            if current_present != desired_present {
                secret_changes.push(PreviewSecretChange {
                    field: key.clone(),
                    current_present,
                    desired_present,
                });
            }
        }

        warnings.extend(plan.warnings);
        Ok(ApplyPreview {
            tool,
            profile_id: profile.id,
            files,
            managed_changes,
            secret_changes,
            warnings,
            sync,
        })
    }

    pub fn apply_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, profile_id: &str, options: ApplyOptions) -> Result<ApplyOutcome>
    {
        let target = config.target(target_id)?.clone();
        let tool_state = target.tool(tool).clone();
        let profile = tool_state.profile(profile_id)?.clone();
        let executor = TargetExecutor::for_target(&target, self.runner.clone());
        let applier = Applier {
            io: self.io.as_ref(),
            executor: &executor,
            credentials: self.credentials.as_ref(),
            backups: &self.backups,
        };
        let request = ApplyRequest {
            target: &target,
            tool,
            profile: &profile,
            tool_state: &tool_state,
            options,
        };
        applier.apply(request, |applied| {
            let mut updated = config.clone();
            let target = updated.target_mut(target_id)?;
            let state = target.tool_mut(tool);
            state.active_profile_id = Some(profile_id.to_owned());
            state.applied = Some(applied.clone());
            self.store.save(&updated)?;
            *config = updated;
            Ok(())
        })
    }

    pub fn apply_all_for_target(&self, config: &mut AppConfig, target_id: &str, options: ApplyOptions) -> Vec<ToolApplyResult>
    {
        let target = match config.target(target_id) {
            Ok(target) => target.clone(),
            Err(_) => {
                return ToolId::ALL
                    .into_iter()
                    .map(|tool| ToolApplyResult {
                        tool,
                        result: Err(Error::TargetNotFound(target_id.to_owned())),
                    })
                    .collect()
            }
        };
        let mut results = Vec::new();
        for tool in ToolId::ALL {
            let profile_id = target.tool(tool).active_profile_id.clone();
            let Some(profile_id) = profile_id else {
                continue;
            };
            let result = self.apply_profile(config, target_id, tool, &profile_id, options.clone());
            results.push(ToolApplyResult { tool, result });
        }
        results
    }

    pub fn backup_list(&self, target_id: &str, tool: ToolId) -> Result<Vec<BackupRecord>>
    {
        self.backups.list(target_id, tool)
    }

    pub fn set_backup_locked(&self, target_id: &str, tool: ToolId, id: &str, locked: bool) -> Result<BackupRecord>
    {
        self.backups.set_locked(target_id, tool, id, locked)
    }

    pub fn restore_backup(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, backup_id: &str) -> Result<RestoreOutcome>
    {
        let target = require_ready_target(config, target_id)?;
        let record = self.backups.load(target_id, tool, backup_id)?;
        let paths = TargetPaths::new(&target);
        let allowed_paths: std::collections::BTreeSet<String> = paths.for_tool(tool).into_iter().map(|pair| pair.native).collect();
        for file in &record.files {
            if !allowed_paths.contains(&file.original_path) {
                return Err(Error::BackupMismatch(format!(
                    "backup {} contains unexpected path {} for {}/{}",
                    record.id, file.original_path, target_id, tool
                )));
            }
        }
        let mut restore_files = Vec::new();
        for file in &record.files {
            let contents = self.backups.read_file(&record, &file.logical_name)?;
            restore_files.push((file.clone(), contents));
        }
        if restore_files.is_empty() {
            return Err(Error::Backup("the selected backup contains no files".to_owned()));
        }

        let executor = TargetExecutor::for_target(&target, self.runner.clone());
        let tool_adapter = adapter(tool);
        let current_native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
        let current_external = tool_adapter.parse_external_state(&target, &paths, &current_native)?;

        let mut current_inputs = Vec::new();
        for (file, _) in &restore_files {
            let host = host_path_for_native(&target, &file.original_path);
            if let Some(contents) = self.io.read(&host)? {
                let classification = classify_current_backup_file(tool, &file.logical_name, &current_external);
                let contains_secret = classification.is_some_and(BackupClassification::contains_secret);
                current_inputs.push(BackupFileInput {
                    logical_name: file.logical_name.clone(),
                    original_native_path: file.original_path.clone(),
                    contents,
                    contains_secret,
                    classification: classification.map(|c| c.as_str().to_owned()),
                });
            }
        }
        let new_backup = if current_inputs.is_empty() {
            None
        } else {
            Some(self.backups.create(target_id, tool, "restore", current_inputs)?)
        };

        let mut snapshot: BTreeMap<PathBuf, (PathPair, Option<Vec<u8>>)> = BTreeMap::new();
        for (file, _) in &restore_files {
            let host = host_path_for_native(&target, &file.original_path);
            let pair = PathPair {
                host: host.clone(),
                native: file.original_path.clone(),
            };
            snapshot.insert(host, (pair, self.io.read(&host_path_for_native(&target, &file.original_path))?));
        }

        let write_result = (|| -> Result<()> {
            for (file, contents) in &restore_files {
                let host = host_path_for_native(&target, &file.original_path);
                if target.kind == TargetKind::Wsl {
                    let parent = native_parent(&file.original_path);
                    if !parent.is_empty() {
                        if let Some(dir) = host.parent() {
                            let _ = crate::core::files::ensure_dir(dir, true);
                        }
                        executor.make_private_dir(&parent)?;
                    }
                }
                self.io.write_atomic(&host, contents, true)?;
                if target.kind == TargetKind::Wsl {
                    executor.make_private(&file.original_path)?;
                }
            }
            for (file, contents) in &restore_files {
                let host = host_path_for_native(&target, &file.original_path);
                let current = self.io.read(&host)?.unwrap_or_default();
                if sha256_hex(&current) != sha256_hex(contents) {
                    return Err(Error::Verification {
                        tool: tool.display_name().to_owned(),
                        message: format!("{} did not match the restored snapshot", file.original_path),
                    });
                }
            }
            let native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
            let external = tool_adapter.parse_external_state(&target, &paths, &native)?;
            if !external.parse_errors.is_empty() {
                return Err(Error::Verification {
                    tool: tool.display_name().to_owned(),
                    message: external
                        .parse_errors
                        .into_iter()
                        .map(|(file, error)| format!("{file}: {error}"))
                        .collect::<Vec<_>>()
                        .join("; "),
                });
            }
            Ok(())
        })();

        if let Err(error) = write_result {
            let rollback = restore_snapshot(self.io.as_ref(), &executor, &snapshot);
            return match rollback {
                Ok(()) => Err(Error::RolledBack { message: error.to_string() }),
                Err(rollback_error) => Err(Error::RollbackFailed {
                    message: error.to_string(),
                    rollback_error: rollback_error.to_string(),
                }),
            };
        }

        let native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
        let external = tool_adapter.parse_external_state(&target, &paths, &native)?;
        let fingerprints = external.fingerprints.clone();
        let applied = AppliedState {
            profile_id: format!("restored:{}", record.id),
            applied_at: Some(now_rfc3339()),
            fingerprints,
            managed: external.managed,
            secret_presence: external.secret_presence,
            secret_digests: external.secret_digests,
            generated_files: record
                .files
                .iter()
                .filter(|file| file.classification.as_deref() == Some("generated_catalog"))
                .map(|file| file.original_path.clone())
                .collect(),
            last_backup_id: new_backup.as_ref().map(|backup| backup.id.clone()),
            official_auth_backup_id: None,
            extra: Default::default(),
        };
        let commit = (|| -> Result<()> {
            let mut updated = config.clone();
            let target = updated.target_mut(target_id)?;
            target.tool_mut(tool).applied = Some(applied);
            self.store.save(&updated)?;
            *config = updated;
            Ok(())
        })();
        if let Err(error) = commit {
            let rollback = restore_snapshot(self.io.as_ref(), &executor, &snapshot);
            return match rollback {
                Ok(()) => Err(Error::RolledBack {
                    message: format!("saving Akmux state failed: {error}"),
                }),
                Err(rollback_error) => Err(Error::RollbackFailed {
                    message: format!("saving Akmux state failed: {error}"),
                    rollback_error: rollback_error.to_string(),
                }),
            };
        }

        Ok(RestoreOutcome {
            backup_id: record.id,
            new_backup_id: new_backup.map(|backup| backup.id),
            files_restored: restore_files.into_iter().map(|(file, _)| file.original_path).collect(),
            warnings: Vec::new(),
        })
    }

    pub fn import_preview(&self, config: &AppConfig, target_id: &str, tool: ToolId) -> Result<ImportPreview>
    {
        let target = require_ready_target(config, target_id)?;
        let paths = TargetPaths::new(&target);
        let tool_adapter = adapter(tool);
        let native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
        let external = tool_adapter.parse_external_state(&target, &paths, &native)?;
        import::preview(&target, tool, &native, &external)
    }

    pub fn import_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, name: &str, import_secret: bool) -> Result<Profile>
    {
        let target = require_ready_target(config, target_id)?;
        let paths = TargetPaths::new(&target);
        let tool_adapter = adapter(tool);
        let native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
        let external = tool_adapter.parse_external_state(&target, &paths, &native)?;
        let preview = import::preview(&target, tool, &native, &external)?;
        let id = new_id();
        let cred_ref = if preview.mode == ProfileMode::ThirdParty {
            Some(credential_ref(target_id, tool, &id))
        } else {
            None
        };
        let profile = Profile {
            id: id.clone(),
            name: if name.trim().is_empty() {
                preview.suggested_name.clone()
            } else {
                name.trim().to_owned()
            },
            mode: preview.mode,
            credential_ref: cred_ref.clone(),
            antigravity: if preview.mode == ProfileMode::ThirdParty { preview.antigravity } else { None },
            codex: if preview.mode == ProfileMode::ThirdParty { preview.codex } else { None },
            claude: if preview.mode == ProfileMode::ThirdParty { preview.claude } else { None },
            created_at: Some(now_rfc3339()),
            updated_at: Some(now_rfc3339()),
            extra: Default::default(),
        };
        profile.validate(tool)?;
        let mut stored_secret = false;
        if preview.mode == ProfileMode::ThirdParty && import_secret {
            if let (Some(reference), Some(secret)) = (&cred_ref, import::extract_secret(tool, &native)?) {
                self.credentials.set(reference, secret.expose())?;
                stored_secret = true;
            }
        }
        match self.save_profile(config, target_id, tool, profile, false) {
            Ok(saved) => Ok(saved),
            Err(error) => {
                if stored_secret {
                    if let Some(reference) = &cred_ref {
                        let _ = self.credentials.delete(reference);
                    }
                }
                Err(error)
            }
        }
    }

    pub fn export_diagnostics(&self, config: &AppConfig) -> Result<PathBuf>
    {
        diagnostics::export(&self.store, config)
    }

    pub fn set_ui_preferences(&self, config: &mut AppConfig, ui: crate::core::model::UiSettings) -> Result<()>
    {
        let mut updated = config.clone();
        updated.ui = ui;
        self.store.save(&updated)?;
        *config = updated;
        Ok(())
    }
}

fn require_ready_target(config: &AppConfig, target_id: &str) -> Result<Target>
{
    let target = config.target(target_id)?.clone();
    if target.status != TargetStatus::Ready || target.home.trim().is_empty() {
        return Err(Error::Unsupported {
            target: target.display_name,
            tool: "Akmux".to_owned(),
            reason: target.status_reason.unwrap_or_else(|| "target is not ready".to_owned()),
        });
    }
    Ok(target)
}

fn classify_current_backup_file(tool: ToolId, logical_name: &str, external: &crate::adapters::ExternalState) -> Option<BackupClassification>
{
    match (tool, logical_name) {
        (ToolId::Codex, "auth") => external
            .auth
            .as_ref()
            .and_then(|auth| auth.kind.classification())
            .and_then(|c| BackupClassification::from_str_opt(Some(c))),
        (ToolId::Codex, "config") => Some(BackupClassification::CodexConfig),
        (ToolId::Codex, "catalog") => Some(BackupClassification::GeneratedCatalog),
        (ToolId::Antigravity, "settings") => Some(BackupClassification::AntigravitySettings),
        (ToolId::ClaudeCode, "settings") => Some(BackupClassification::ClaudeSettings),
        _ => None,
    }
}

fn preview_value(value: &serde_json::Value) -> String
{
    match value {
        serde_json::Value::Null => "absent".to_owned(),
        serde_json::Value::String(text) => redact_text(text),
        other => redact_text(&other.to_string()),
    }
}

fn normalize_profile(profile: &mut Profile, tool: ToolId)
{
    match tool {
        ToolId::Antigravity => {
            if let Some(settings) = &mut profile.antigravity {
                settings.url = settings.url.trim().to_owned();
            }
            profile.codex = None;
            profile.claude = None;
        }
        ToolId::Codex => {
            if let Some(settings) = &mut profile.codex {
                settings.base_url = settings.base_url.trim().to_owned();
            }
            profile.antigravity = None;
            profile.claude = None;
        }
        ToolId::ClaudeCode => {
            if let Some(settings) = &mut profile.claude {
                settings.base_url = settings.base_url.trim().to_owned();
                for value in [
                    &mut settings.model,
                    &mut settings.opus_model,
                    &mut settings.sonnet_model,
                    &mut settings.haiku_model,
                    &mut settings.fable_model,
                    &mut settings.subagent_model,
                ] {
                    if let Some(text) = value {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            *value = None;
                        } else {
                            *value = Some(trimmed.to_owned());
                        }
                    }
                }
            }
            profile.antigravity = None;
            profile.codex = None;
        }
    }
}

pub fn new_id() -> String
{
    uuid::Uuid::new_v4().to_string()
}

pub fn blank_profile(tool: ToolId, name: impl Into<String>, mode: ProfileMode) -> Profile
{
    let id = new_id();
    let mut profile = Profile {
        id,
        name: name.into(),
        mode,
        credential_ref: None,
        antigravity: None,
        codex: None,
        claude: None,
        created_at: None,
        updated_at: None,
        extra: Map::new(),
    };
    match tool {
        ToolId::Antigravity => {
            profile.antigravity = Some(crate::core::model::AntigravityProfile {
                url: "https://".to_owned(),
                wire_protocol: Default::default(),
                extra: Map::new(),
            });
        }
        ToolId::Codex => {
            profile.codex = Some(crate::core::model::CodexProfile {
                base_url: "https://".to_owned(),
                catalog: None,
                extra: Map::new(),
            });
        }
        ToolId::ClaudeCode => {
            profile.claude = Some(ClaudeProfile {
                base_url: "https://".to_owned(),
                model: None,
                opus_model: None,
                sonnet_model: None,
                haiku_model: None,
                fable_model: None,
                subagent_model: None,
                extra: Map::new(),
            });
        }
    }
    profile
}

/// Renders a redacted, human-readable status summary used by the GUI and by
/// diagnostic exports.
pub fn status_summary(config: &AppConfig, target_id: &str, tool: ToolId) -> Option<String>
{
    let target = config.target(target_id).ok()?;
    let state = target.tool(tool);
    let active = state.active_profile_id.as_deref().unwrap_or("-");
    let applied = state.applied.as_ref().map(|applied| applied.profile_id.as_str()).unwrap_or("-");
    let detection = target.detection(tool);
    let version = detection.and_then(|detection| detection.version.as_deref()).unwrap_or("-");
    Some(redact_text(&format!(
        "{} | active={} | applied={} | version={} | home={}",
        target.display_name,
        active,
        applied,
        version,
        redact_path(std::path::Path::new(&target.home), dirs::home_dir().as_deref())
    )))
}
