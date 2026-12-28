use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::model::{ProfileMode, ToolId};
use akmux_protocol::*;

use super::mapping::{dto_to_profile, map_config_err, sync_to_dto};
use super::ProviderManager;

impl ProviderManager
{
    pub fn save_profile(&self, agent: AgentKind, dto: ProviderProfileDto, secret: Option<TransientSecretPayload>, make_active: bool) -> Result<(), RpcError>
    {
        let tool = ToolId::from(agent);
        if let Some(sec) = &secret {
            if sec.value.contains('•') || sec.value.trim() == "••••••••••••" {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "refusing to persist masked secret placeholder; leave key empty to keep existing key or enter a real key",
                ));
            }
        }
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        let profile = dto_to_profile(dto, &self.target_id, tool);
        let saved = self.service.save_profile(&mut cfg, &self.target_id, tool, profile, make_active).map_err(map_config_err)?;
        self.persist_config_to_db(&cfg)?;
        if let Some(sec) = secret {
            if !sec.value.trim().is_empty() {
                self.service.set_secret(&cfg, &self.target_id, tool, &saved.id, &sec.value).map_err(map_config_err)?;
            }
        }
        Ok(())
    }

    pub fn clear_secret(&self, agent: AgentKind, profile_id: &str) -> Result<(), RpcError>
    {
        let tool = ToolId::from(agent);
        let cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        self.service.delete_secret(&cfg, &self.target_id, tool, profile_id).map_err(map_config_err)
    }

    pub fn delete_profile(&self, agent: AgentKind, profile_id: &str) -> Result<(), RpcError>
    {
        let tool = ToolId::from(agent);
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        self.service.delete_profile(&mut cfg, &self.target_id, tool, profile_id).map_err(map_config_err)?;
        self.persist_config_to_db(&cfg)
    }

    pub fn preview_apply(&self, agent: AgentKind, profile_id: &str, transient_secret: Option<TransientSecretPayload>) -> Result<ProviderApplyPreview, RpcError>
    {
        let tool = ToolId::from(agent);
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        self.ensure_tool_detected(&mut cfg, tool);
        let svc = self.service_for_secret(&cfg, tool, profile_id, transient_secret)?;
        let preview = svc.preview_profile(&cfg, &self.target_id, tool, profile_id).map_err(map_config_err)?;
        Ok(ProviderApplyPreview {
            agent,
            profile_id: preview.profile_id,
            files: preview
                .files
                .into_iter()
                .map(|f| ProviderPreviewFile {
                    logical_name: f.logical_name,
                    native_path: f.native_path,
                    action: f.action.to_owned(),
                })
                .collect(),
            managed_changes: preview
                .managed_changes
                .into_iter()
                .map(|c| ProviderPreviewChange {
                    field: c.field,
                    current: c.current,
                    desired: c.desired,
                })
                .collect(),
            secret_changes: preview
                .secret_changes
                .into_iter()
                .map(|s| ProviderPreviewSecretChange {
                    field: s.field,
                    current_present: s.current_present,
                    desired_present: s.desired_present,
                })
                .collect(),
            warnings: preview.warnings,
            sync: sync_to_dto(&preview.sync),
        })
    }

    pub fn apply_profile(
        &self,
        agent: AgentKind,
        profile_id: &str,
        options: ProviderApplyOptions,
        transient_secret: Option<TransientSecretPayload>,
        active_turn_count: u32,
    ) -> Result<ProviderApplyOutcome, RpcError>
    {
        let tool = ToolId::from(agent);
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        self.ensure_tool_detected(&mut cfg, tool);
        let svc = self.service_for_secret(&cfg, tool, profile_id, transient_secret)?;
        let outcome = svc
            .apply_profile(
                &mut cfg,
                &self.target_id,
                tool,
                profile_id,
                ApplyOptions {
                    force_override: options.force_override,
                },
            )
            .map_err(map_config_err)?;
        self.persist_config_to_db(&cfg)?;
        let mut warnings = outcome.warnings;
        if active_turn_count > 0 {
            warnings.push(format!(
                "{active_turn_count} active turn(s) continue on previous process settings; new/restarted sessions will use the applied provider."
            ));
        }
        Ok(ProviderApplyOutcome {
            agent,
            profile_id: profile_id.to_owned(),
            backup_id: outcome.backup.map(|b| b.id),
            files_written: outcome.changed_files,
            warnings,
            active_turn_count,
        })
    }

    pub fn import_preview(&self, agent: AgentKind) -> Result<ProviderImportPreview, RpcError>
    {
        let tool = ToolId::from(agent);
        let cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        let preview = self.service.import_preview(&cfg, &self.target_id, tool).map_err(map_config_err)?;
        Ok(ProviderImportPreview {
            agent,
            mode: match preview.mode {
                ProfileMode::Official => ProviderMode::Official,
                ProfileMode::ThirdParty => ProviderMode::ThirdParty,
            },
            suggested_name: preview.suggested_name.clone(),
            summary: preview.summary(),
            has_secret: preview.has_secret,
            source_files: preview.source_files,
            fields: preview.fields,
            warnings: preview.warnings,
        })
    }

    pub fn import_confirm(&self, agent: AgentKind, name: &str, make_active: bool) -> Result<(), RpcError>
    {
        let tool = ToolId::from(agent);
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        let imported = self.service.import_profile(&mut cfg, &self.target_id, tool, name, true).map_err(map_config_err)?;
        if make_active {
            self.service.set_active_profile(&mut cfg, &self.target_id, tool, &imported.id).map_err(map_config_err)?;
        }
        self.persist_config_to_db(&cfg)?;
        Ok(())
    }

    pub fn list_backups(&self, agent: AgentKind) -> Result<Vec<ProviderBackupRecord>, RpcError>
    {
        let tool = ToolId::from(agent);
        let list = self.service.backup_list(&self.target_id, tool).map_err(map_config_err)?;
        Ok(list
            .into_iter()
            .map(|b| ProviderBackupRecord {
                id: b.id,
                agent,
                created_at: b.created_at,
                reason: b.reason,
                contains_secrets: b.contains_secrets,
                locked: b.locked,
                file_count: b.files.len(),
            })
            .collect())
    }

    pub fn restore_backup(&self, agent: AgentKind, backup_id: &str) -> Result<ProviderRestoreOutcome, RpcError>
    {
        let tool = ToolId::from(agent);
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        let out = self.service.restore_backup(&mut cfg, &self.target_id, tool, backup_id).map_err(map_config_err)?;
        self.persist_config_to_db(&cfg)?;
        Ok(ProviderRestoreOutcome {
            backup_id: out.backup_id,
            new_backup_id: out.new_backup_id,
            files_restored: out.files_restored,
            warnings: out.warnings,
        })
    }
}
