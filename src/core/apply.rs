use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::adapters::{adapter, AuthKind, ExternalState, NativeState, PlanContext, VerificationResult};
use crate::core::backup::{BackupManager, BackupRecord};
use crate::core::credentials::{require_secret, CredentialStore, SecretString};
use crate::core::error::{Error, Result};
use crate::core::fingerprint::{sha256_hex, MISSING};
use crate::core::model::{
    codex_provider_name, now_rfc3339, AppliedState, Profile, ProfileMode, SyncState, Target, TargetKind, TargetStatus, ToolId, ToolState, WireProtocol, CLAUDE_MODEL_ENV_KEYS,
    MANAGED_CODEX_PROVIDER_ID, OFFICIAL_CODEX_BASE_URL,
};
use crate::targets::exec::TargetExecutor;
use crate::targets::io::TargetIo;
use crate::targets::paths::{native_parent, PathPair, TargetPaths};

#[derive(Clone, Debug, Default)]
pub struct ApplyOptions
{
    /// Continue even when another process changed a field Akmux owns.
    pub force_override: bool,
}

pub struct ApplyRequest<'a>
{
    pub target: &'a Target,
    pub tool: ToolId,
    pub profile: &'a Profile,
    pub tool_state: &'a ToolState,
    pub options: ApplyOptions,
}

#[derive(Clone, Debug)]
pub struct ApplyOutcome
{
    pub applied: AppliedState,
    pub backup: Option<BackupRecord>,
    pub verification: VerificationResult,
    pub warnings: Vec<String>,
    pub changed_files: Vec<String>,
}

pub struct Applier<'a>
{
    pub io: &'a dyn TargetIo,
    pub executor: &'a TargetExecutor,
    pub credentials: &'a dyn CredentialStore,
    pub backups: &'a BackupManager,
}

impl<'a> Applier<'a>
{
    pub fn apply<F>(&self, request: ApplyRequest<'_>, commit: F) -> Result<ApplyOutcome>
    where
        F: FnOnce(&AppliedState) -> Result<()>,
    {
        if request.target.status != TargetStatus::Ready {
            return Err(Error::Unsupported {
                target: request.target.display_name.clone(),
                tool: request.tool.display_name().to_owned(),
                reason: request.target.status_reason.clone().unwrap_or_else(|| "target is not ready".to_owned()),
            });
        }
        let detection = request.target.detection(request.tool).ok_or_else(|| Error::Unsupported {
            target: request.target.display_name.clone(),
            tool: request.tool.display_name().to_owned(),
            reason: "the tool has not been detected yet".to_owned(),
        })?;
        if !detection.installed {
            return Err(Error::Unsupported {
                target: request.target.display_name.clone(),
                tool: request.tool.display_name().to_owned(),
                reason: detection.reason.clone().unwrap_or_else(|| "CLI is not installed".to_owned()),
            });
        }
        if detection.below_minimum {
            return Err(Error::Unsupported {
                target: request.target.display_name.clone(),
                tool: request.tool.display_name().to_owned(),
                reason: detection.reason.clone().unwrap_or_else(|| "CLI version is below the supported minimum".to_owned()),
            });
        }
        if request.tool == ToolId::Antigravity && request.profile.mode == ProfileMode::ThirdParty && request.target.is_antigravity_gateway_unsupported() {
            return Err(Error::Unsupported {
                target: request.target.display_name.clone(),
                tool: request.tool.display_name().to_owned(),
                reason: detection
                    .reason
                    .clone()
                    .unwrap_or_else(|| "Antigravity enterprise gateway is not supported on this target".to_owned()),
            });
        }

        request.profile.validate(request.tool)?;
        let paths = TargetPaths::new(request.target);
        let tool_adapter = adapter(request.tool);
        let native = tool_adapter.read_native_state(request.target, &paths, self.io)?;
        let external = tool_adapter.parse_external_state(request.target, &paths, &native)?;
        if external.has_parse_error() {
            let (file, reason) = external
                .parse_errors
                .iter()
                .next()
                .map(|(file, reason)| (file.clone(), reason.clone()))
                .unwrap_or_else(|| ("settings".to_owned(), "unknown parse error".to_owned()));
            let path = native.file(&file).map(|native_file| native_file.path.host.clone()).unwrap_or_default();
            return Err(Error::CorruptNativeFile { path, reason });
        }
        let sync = evaluate_sync(request.tool_state, &external);
        if let SyncState::ExternalManagedConflict { details } = &sync {
            if !request.options.force_override {
                return Err(Error::ExternalConflict {
                    tool: request.tool.display_name().to_owned(),
                    details: details.clone(),
                });
            }
        }

        let secret = if request.profile.mode == ProfileMode::ThirdParty {
            let reference = request
                .profile
                .credential_reference(&request.target.id, request.tool)
                .ok_or_else(|| Error::MissingCredential(request.profile.id.clone()))?;
            Some(require_secret(self.credentials, &reference)?)
        } else {
            None
        };

        let official_auth_restore = self.official_auth_restore_for(&request.target.id, request.tool, request.profile, request.tool_state, &external)?;

        let context = PlanContext {
            target: request.target,
            paths: &paths,
            tool_state: request.tool_state,
            native: &native,
            external: &external,
            secret: secret.clone(),
            official_auth_restore,
        };
        let plan = tool_adapter.plan(&context, request.profile)?;

        let affected: Vec<&str> = plan
            .writes
            .iter()
            .map(|write| write.logical_name.as_str())
            .chain(plan.removals.iter().map(|removal| removal.logical_name.as_str()))
            .collect();

        let mut backup = None;
        if (!plan.writes.is_empty() || !plan.removals.is_empty()) && !plan.backups.is_empty() {
            backup = Some(self.backups.create(&request.target.id, request.tool, "apply", plan.backups.clone())?);
        }

        let mut affected_pairs: BTreeMap<PathBuf, PathPair> = BTreeMap::new();
        for write in &plan.writes {
            affected_pairs.entry(write.path.host.clone()).or_insert_with(|| write.path.clone());
        }
        for removal in &plan.removals {
            affected_pairs.entry(removal.path.host.clone()).or_insert_with(|| removal.path.clone());
        }
        let mut snapshot: BTreeMap<PathBuf, (PathPair, Option<Vec<u8>>)> = BTreeMap::new();
        for (host_path, pair) in affected_pairs {
            let contents = self.io.read(&host_path)?;
            snapshot.insert(host_path, (pair, contents));
        }

        let execute = (|| -> Result<VerificationResult> {
            for removal in &plan.removals {
                self.io.remove(&removal.path.host)?;
            }
            for write in &plan.writes {
                if self.executor.target().kind == crate::core::model::TargetKind::Wsl {
                    let parent = native_parent(&write.path.native);
                    if !parent.is_empty() {
                        let host_parent = write.path.host.parent();
                        if let Some(dir) = host_parent {
                            let _ = crate::core::files::ensure_dir(dir, write.private);
                        }
                        self.executor.make_private_dir(&parent)?;
                    }
                }
                self.io.write_atomic(&write.path.host, &write.contents.0, write.private)?;
                if self.executor.target().kind == crate::core::model::TargetKind::Wsl && write.private {
                    self.executor.make_private(&write.path.native)?;
                }
            }
            let verified_native = tool_adapter.read_native_state(request.target, &paths, self.io)?;
            let verification = tool_adapter.verify(request.target, &paths, &verified_native, &plan.expected)?;
            if !verification.ok() {
                return Err(Error::Verification {
                    tool: request.tool.display_name().to_owned(),
                    message: verification.mismatches.join("; "),
                });
            }
            Ok(verification)
        })();

        let verification = match execute {
            Ok(verification) => verification,
            Err(error) => {
                let rollback = restore_snapshot(self.io, self.executor, &snapshot);
                return match rollback {
                    Ok(()) => Err(Error::RolledBack { message: error.to_string() }),
                    Err(rollback_error) => Err(Error::RollbackFailed {
                        message: error.to_string(),
                        rollback_error: rollback_error.to_string(),
                    }),
                };
            }
        };

        let previous = request.tool_state.applied.as_ref();
        let previous_official_backup_id = previous.and_then(|applied| applied.official_auth_backup_id.clone());
        let mut official_auth_backup_id = previous_official_backup_id.clone();
        let mut newly_locked_backup_id = None;
        let auth_kind = external.auth.as_ref().map(|auth| auth.kind);
        if request.profile.mode == ProfileMode::ThirdParty && auth_kind == Some(AuthKind::Official) {
            if let Some(id) = backup
                .as_ref()
                .filter(|record| record.files.iter().any(|f| f.classification.as_deref() == Some("official_auth")))
                .map(|record| record.id.clone())
            {
                official_auth_backup_id = Some(id.clone());
                newly_locked_backup_id = Some(id);
            }
        }
        if request.profile.mode == ProfileMode::Official && auth_kind == Some(AuthKind::AkmuxThirdParty) {
            official_auth_backup_id = None;
        }

        let applied = AppliedState {
            profile_id: request.profile.id.clone(),
            applied_at: Some(now_rfc3339()),
            fingerprints: plan.expected.file_fingerprints.clone(),
            managed: plan.expected.managed.clone(),
            secret_presence: plan.expected.secret_presence.clone(),
            secret_digests: plan.expected.secret_digests.clone(),
            generated_files: plan.generated_files.clone(),
            last_backup_id: backup
                .as_ref()
                .map(|backup| backup.id.clone())
                .or_else(|| previous.and_then(|applied| applied.last_backup_id.clone())),
            official_auth_backup_id: official_auth_backup_id.clone(),
            extra: Default::default(),
        };

        if let Err(error) = commit(&applied) {
            let rollback = restore_snapshot(self.io, self.executor, &snapshot);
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

        if let Some(id) = newly_locked_backup_id {
            let _ = self.backups.set_locked(&request.target.id, request.tool, &id, true);
        } else if official_auth_backup_id.is_none() {
            if let Some(old_id) = previous_official_backup_id {
                let _ = self.backups.set_locked(&request.target.id, request.tool, &old_id, false);
            }
        }

        Ok(ApplyOutcome {
            applied,
            backup,
            verification,
            warnings: plan.warnings,
            changed_files: affected.into_iter().map(ToOwned::to_owned).collect(),
        })
    }

    pub fn official_auth_restore_for(&self, target_id: &str, tool: ToolId, profile: &Profile, tool_state: &ToolState, external: &ExternalState) -> Result<Option<Vec<u8>>>
    {
        load_official_auth_restore(self.backups, target_id, tool, profile, tool_state, external)
    }
}

pub(crate) fn load_official_auth_restore(
    backups: &BackupManager,
    target_id: &str,
    tool: ToolId,
    profile: &Profile,
    tool_state: &ToolState,
    external: &ExternalState,
) -> Result<Option<Vec<u8>>>
{
    if tool != ToolId::Codex || profile.mode != ProfileMode::Official || external.auth.as_ref().map(|auth| &auth.kind) != Some(&AuthKind::AkmuxThirdParty) {
        return Ok(None);
    }
    let Some(backup_id) = tool_state.applied.as_ref().and_then(|applied| applied.official_auth_backup_id.as_deref()) else {
        return Ok(None);
    };
    let record = match backups.load(target_id, tool, backup_id) {
        Ok(record) => record,
        Err(Error::BackupNotFound(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(file) = record.files.iter().find(|file| file.classification.as_deref() == Some("official_auth")) else {
        return Ok(None);
    };
    let bytes = backups.read_file(&record, &file.logical_name)?;
    if crate::adapters::codex::classify_auth_bytes(Some(&bytes)) != AuthKind::Official {
        return Ok(None);
    }
    Ok(Some(bytes))
}

pub(crate) fn restore_snapshot(io: &dyn TargetIo, executor: &TargetExecutor, snapshot: &BTreeMap<PathBuf, (PathPair, Option<Vec<u8>>)>) -> Result<()>
{
    let mut errors = Vec::new();
    for (path, (pair, contents)) in snapshot {
        let result = match contents {
            Some(contents) => {
                let res = io.write_atomic(path, contents, true);
                if res.is_ok() && executor.target().kind == TargetKind::Wsl {
                    let _ = executor.make_private(&pair.native);
                }
                res
            }
            None => io.remove(path),
        };
        if let Err(error) = result {
            errors.push(format!("{}: {error}", path.display()));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Other(errors.join("; ")))
    }
}

pub fn evaluate_sync(tool_state: &ToolState, external: &ExternalState) -> SyncState
{
    evaluate_sync_with_desired(None, tool_state, external, None)
}

pub fn evaluate_sync_with_desired(tool: Option<ToolId>, tool_state: &ToolState, external: &ExternalState, desired_secret_digest: Option<&str>) -> SyncState
{
    if !external.parse_errors.is_empty() {
        return SyncState::Corrupt {
            details: external.parse_errors.iter().map(|(file, error)| format!("{file}: {error}")).collect::<Vec<_>>().join("; "),
        };
    }
    let Some(applied) = &tool_state.applied else {
        return SyncState::NeverApplied;
    };

    let mut managed_changed = false;
    for (key, expected) in &applied.managed {
        let actual = external.managed.get(key).cloned().unwrap_or(serde_json::Value::Null);
        if &actual != expected {
            managed_changed = true;
        }
    }
    let mut secret_changed = false;
    for (key, expected) in &applied.secret_presence {
        let actual = external.secret_presence.get(key).copied().unwrap_or(false);
        if actual != *expected {
            secret_changed = true;
        }
    }
    for (key, expected_digest) in &applied.secret_digests {
        let actual = external.secret_digests.get(key).cloned().unwrap_or_else(|| MISSING.to_owned());
        if &actual != expected_digest {
            secret_changed = true;
        }
    }

    let mut file_changed = false;
    let mut file_missing = false;
    for (logical, expected) in &applied.fingerprints {
        let actual = external.fingerprints.get(logical).cloned().unwrap_or_else(|| MISSING.to_owned());
        if &actual != expected {
            file_changed = true;
            if actual == MISSING && expected != MISSING {
                file_missing = true;
            }
        }
    }

    if file_missing {
        return SyncState::NativeMissing {
            details: "a native file written by Akmux is now missing".to_owned(),
        };
    }
    if managed_changed || secret_changed {
        return SyncState::ExternalManagedConflict {
            details: "fields managed by Akmux were changed outside the app".to_owned(),
        };
    }
    if tool_state.active_profile_id.as_deref() != Some(applied.profile_id.as_str()) {
        return SyncState::OutOfSync {
            details: "the active profile differs from the last applied profile".to_owned(),
        };
    }
    if let (Some(tool), Some(active)) = (tool, tool_state.active_profile()) {
        if let Some(reason) = desired_differs_from_applied(tool, active, applied, desired_secret_digest) {
            return SyncState::OutOfSync { details: reason };
        }
    }
    if file_changed {
        return SyncState::ExternalUnmanagedChange {
            details: "unmanaged fields changed outside the app; they will be preserved".to_owned(),
        };
    }
    SyncState::InSync
}

fn desired_differs_from_applied(tool: ToolId, profile: &Profile, applied: &AppliedState, desired_secret_digest: Option<&str>) -> Option<String>
{
    let drift = || Some("the active profile settings or key changed since the last apply".to_owned());
    let managed_value = |key: &str| applied.managed.get(key).cloned().unwrap_or(serde_json::Value::Null);
    let secret_matches = |key: &str, expect_present: bool| -> bool {
        if applied.secret_presence.get(key).copied().unwrap_or(false) != expect_present {
            return false;
        }
        if expect_present {
            if let Some(desired) = desired_secret_digest {
                return applied.secret_digests.get(key).map(String::as_str) == Some(desired);
            }
        }
        true
    };

    match (tool, profile.mode) {
        (ToolId::Antigravity, ProfileMode::Official) => {
            if managed_value("gateway.enabled") != serde_json::Value::Null
                || managed_value("gateway.url") != serde_json::Value::Null
                || managed_value("gateway.wireProtocol") != serde_json::Value::Null
                || !secret_matches("gateway.apiKey", false)
            {
                return drift();
            }
        }
        (ToolId::Antigravity, ProfileMode::ThirdParty) => {
            let Some(settings) = profile.antigravity.as_ref() else {
                return drift();
            };
            let wire = match settings.wire_protocol {
                WireProtocol::Genai => "genai",
                WireProtocol::Openai => "openai",
            };
            if managed_value("gateway.enabled") != serde_json::Value::Bool(true)
                || managed_value("gateway.url") != serde_json::Value::String(settings.url.clone())
                || managed_value("gateway.wireProtocol") != serde_json::Value::String(wire.to_owned())
                || !secret_matches("gateway.apiKey", true)
            {
                return drift();
            }
        }
        (ToolId::Codex, ProfileMode::Official) => {
            let catalog_fp = applied.fingerprints.get("catalog").map(String::as_str);
            if managed_value("model_provider") != serde_json::Value::String(MANAGED_CODEX_PROVIDER_ID.to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.name")) != serde_json::Value::String("OpenAI".to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.base_url")) != serde_json::Value::String(OFFICIAL_CODEX_BASE_URL.to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.wire_api")) != serde_json::Value::String("responses".to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.requires_openai_auth")) != serde_json::Value::Bool(true)
                || applied.managed.get("model_catalog_json").is_some_and(|v| !v.is_null())
                || catalog_fp.is_some_and(|fp| fp != MISSING)
                || !secret_matches("auth.OPENAI_API_KEY", false)
            {
                return drift();
            }
        }
        (ToolId::Codex, ProfileMode::ThirdParty) => {
            let Some(settings) = profile.codex.as_ref() else {
                return drift();
            };
            if managed_value("model_provider") != serde_json::Value::String(MANAGED_CODEX_PROVIDER_ID.to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.name")) != serde_json::Value::String(codex_provider_name(profile))
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.base_url")) != serde_json::Value::String(settings.base_url.clone())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.wire_api")) != serde_json::Value::String("responses".to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.requires_openai_auth")) != serde_json::Value::Bool(true)
                || !secret_matches("auth.OPENAI_API_KEY", true)
            {
                return drift();
            }
            match &settings.catalog {
                Some(catalog) => {
                    let Some(default) = catalog.default_model() else {
                        return drift();
                    };
                    if managed_value("model_catalog_json") == serde_json::Value::Null
                        || managed_value("model") != serde_json::Value::String(default.slug.clone())
                        || managed_value("model_reasoning_effort") != serde_json::Value::String(default.default_reasoning_effort.clone())
                    {
                        return drift();
                    }
                    let Ok(catalog_json) = catalog.to_codex_json() else {
                        return drift();
                    };
                    let Ok(mut bytes) = serde_json::to_vec_pretty(&catalog_json) else {
                        return drift();
                    };
                    bytes.push(b'\n');
                    let desired_fp = sha256_hex(&bytes);
                    if applied.fingerprints.get("catalog").map(String::as_str) != Some(desired_fp.as_str()) {
                        return drift();
                    }
                }
                None => {
                    let catalog_fp = applied.fingerprints.get("catalog").map(String::as_str);
                    if applied.managed.get("model_catalog_json").is_some_and(|v| !v.is_null()) || catalog_fp.is_some_and(|fp| fp != MISSING) {
                        return drift();
                    }
                }
            }
        }
        (ToolId::ClaudeCode, ProfileMode::Official) => {
            if managed_value("env.ANTHROPIC_BASE_URL") != serde_json::Value::Null || !secret_matches("env.ANTHROPIC_AUTH_TOKEN", false) {
                return drift();
            }
            for key in CLAUDE_MODEL_ENV_KEYS {
                if managed_value(&format!("env.{key}")) != serde_json::Value::Null {
                    return drift();
                }
            }
        }
        (ToolId::ClaudeCode, ProfileMode::ThirdParty) => {
            let Some(settings) = profile.claude.as_ref() else {
                return drift();
            };
            if managed_value("env.ANTHROPIC_BASE_URL") != serde_json::Value::String(settings.base_url.clone()) || !secret_matches("env.ANTHROPIC_AUTH_TOKEN", true) {
                return drift();
            }
            for (key, desired) in settings.model_entries() {
                let desired_val = desired
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(|value| serde_json::Value::String(value.to_owned()))
                    .unwrap_or(serde_json::Value::Null);
                if managed_value(&format!("env.{key}")) != desired_val {
                    return drift();
                }
            }
        }
    }
    None
}

pub fn read_native_for(target: &Target, tool: ToolId, io: &dyn TargetIo) -> Result<(NativeState, ExternalState, TargetPaths)>
{
    let paths = TargetPaths::new(target);
    let tool_adapter = adapter(tool);
    let native = tool_adapter.read_native_state(target, &paths, io)?;
    let external = tool_adapter.parse_external_state(target, &paths, &native)?;
    Ok((native, external, paths))
}

pub fn credential_for_profile(store: &dyn CredentialStore, target_id: &str, tool: ToolId, profile: &Profile) -> Result<Option<SecretString>>
{
    if profile.mode != ProfileMode::ThirdParty {
        return Ok(None);
    }
    let reference = profile.credential_reference(target_id, tool).ok_or_else(|| Error::MissingCredential(profile.id.clone()))?;
    Ok(Some(require_secret(store, &reference)?))
}
