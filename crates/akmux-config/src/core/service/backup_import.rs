use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{new_id, require_ready_target, AkmuxService, RestoreOutcome};
use crate::adapters::{adapter, BackupClassification};
use crate::core::apply::restore_snapshot;
use crate::core::backup::{BackupFileInput, BackupRecord};
use crate::core::error::{Error, Result};
use crate::core::fingerprint::sha256_hex;
use crate::core::import::{self, ImportPreview};
use crate::core::model::{credential_ref, now_rfc3339, AppConfig, AppliedState, Profile, ProfileMode, TargetKind, ToolId};
use crate::targets::exec::TargetExecutor;
use crate::targets::paths::{host_path_for_native, native_parent, PathPair, TargetPaths};

impl AkmuxService
{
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
            pi: if preview.mode == ProfileMode::ThirdParty { preview.pi } else { None },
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
        (ToolId::Pi, "models") => Some(BackupClassification::PiModels),
        (ToolId::Pi, "settings") => Some(BackupClassification::PiSettings),
        (ToolId::Pi, "auth") => Some(BackupClassification::ThirdPartyAuth),
        _ => None,
    }
}
