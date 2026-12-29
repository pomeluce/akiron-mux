//! Provider profile management, atomic apply preview/restore, and Host Vault controllers (`ST-PROV-*`).

use std::sync::Arc;

use akmux_protocol::*;

use crate::client::HostClient;
use crate::state::{ToastLevel, WorkspaceState};

impl WorkspaceState
{
    fn provider_client(&self) -> Result<Arc<dyn HostClient>, RpcError>
    {
        self.clients
            .get(&self.settings_provider_host_id)
            .cloned()
            .or_else(|| self.active_client())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("host {}", self.settings_provider_host_id)))
    }

    pub fn refresh_provider_snapshots(&mut self, refresh_detection: bool) -> Result<(), RpcError>
    {
        let client = self.provider_client()?;
        let host_id = self.settings_provider_host_id.clone();
        let res = client.call(RpcRequest::ListProviderSnapshots { refresh_detection });
        if let RpcResponse::ProviderSnapshots(snaps) = self.record_error(res)? {
            self.set_provider_snapshots_for_host(&host_id, snaps);
        }
        if let Ok(RpcResponse::HostVaultStatus(v)) = client.call(RpcRequest::GetHostVaultStatus) {
            self.vault_status = v;
        }
        Ok(())
    }

    pub fn unlock_host_vault(&mut self, key_base64: String) -> Result<HostVaultStatus, RpcError>
    {
        let client = self.provider_client()?;
        match self.record_error(client.call(RpcRequest::UnlockHostVault { key_base64 }))? {
            RpcResponse::HostVaultStatus(status) => {
                self.vault_status = status.clone();
                Ok(status)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected UnlockHostVault response")),
        }
    }

    pub fn save_provider_profile(&mut self, agent: AgentKind, profile: ProviderProfileDto, secret: Option<TransientSecretPayload>, make_active: bool) -> Result<(), RpcError>
    {
        let client = self.provider_client()?;
        let host_id = self.settings_provider_host_id.clone();
        let profile_id = profile.id.clone();
        let valid_secret = secret.filter(|s| !s.value.trim().is_empty());

        let stored_locally = if let Some(sec) = &valid_secret {
            if self.should_store_provider_secret_locally(&host_id) {
                self.store_local_provider_secret(&host_id, agent, &profile_id, &sec.value)
            } else {
                false
            }
        } else {
            false
        };

        let send_secret_to_host = match &valid_secret {
            Some(_) if stored_locally => self.vault_status.unlocked && self.vault_status.mode != HostVaultMode::Unavailable,
            Some(_) => true,
            None => false,
        };

        let initial_res = client.call(RpcRequest::SaveProviderProfile(Box::new(SaveProviderProfileParams {
            agent,
            profile: profile.clone(),
            secret: if send_secret_to_host { valid_secret.clone() } else { None },
            make_active,
        })));

        match initial_res {
            Ok(_) => {}
            Err(err) if Self::is_host_credential_error(&err) => {
                let fallback_local = stored_locally
                    || valid_secret
                        .as_ref()
                        .is_some_and(|sec| self.store_local_provider_secret(&host_id, agent, &profile_id, &sec.value));
                if fallback_local {
                    self.record_error(client.call(RpcRequest::SaveProviderProfile(Box::new(SaveProviderProfileParams {
                        agent,
                        profile,
                        secret: None,
                        make_active,
                    }))))?;
                } else {
                    return Err(self.record_error::<RpcResponse>(Err(err)).unwrap_err());
                }
            }
            Err(err) => {
                return Err(self.record_error::<RpcResponse>(Err(err)).unwrap_err());
            }
        }

        self.provider_draft_dirty = false;
        let _ = self.refresh_provider_snapshots(false);
        Ok(())
    }

    pub fn clear_provider_secret(&mut self, agent: AgentKind, profile_id: &str) -> Result<(), RpcError>
    {
        let client = self.provider_client()?;
        let host_id = self.settings_provider_host_id.clone();
        let removed_local = self.delete_local_provider_secret(&host_id, agent, profile_id);
        match client.call(RpcRequest::ClearProviderSecret(ProviderProfileKeyParams {
            agent,
            profile_id: profile_id.to_owned(),
        })) {
            Ok(_) => {}
            Err(err) if removed_local && Self::is_host_credential_error(&err) => {}
            Err(err) => return Err(self.record_error::<RpcResponse>(Err(err)).unwrap_err()),
        }
        let _ = self.refresh_provider_snapshots(false);
        Ok(())
    }

    pub fn delete_provider_profile(&mut self, agent: AgentKind, profile_id: &str) -> Result<(), RpcError>
    {
        let client = self.provider_client()?;
        let host_id = self.settings_provider_host_id.clone();
        let _ = self.delete_local_provider_secret(&host_id, agent, profile_id);
        self.record_error(client.call(RpcRequest::DeleteProviderProfile(ProviderProfileKeyParams {
            agent,
            profile_id: profile_id.to_owned(),
        })))?;
        let _ = self.refresh_provider_snapshots(false);
        Ok(())
    }

    pub fn preview_provider_apply(&mut self, agent: AgentKind, profile_id: &str, transient_secret: Option<TransientSecretPayload>) -> Result<ProviderApplyPreview, RpcError>
    {
        let client = self.provider_client()?;
        let host_id = self.settings_provider_host_id.clone();
        let resolved_secret = self.resolve_provider_transient_secret(&host_id, agent, profile_id, transient_secret);
        match self.record_error(client.call(RpcRequest::PreviewProviderApply(PreviewProviderApplyParams {
            agent,
            profile_id: profile_id.to_owned(),
            transient_secret: resolved_secret,
        })))? {
            RpcResponse::ProviderApplyPreview(preview) => {
                self.pending_apply_preview = Some(preview.clone());
                Ok(preview)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected PreviewProviderApply response")),
        }
    }

    pub fn apply_provider_profile(
        &mut self,
        agent: AgentKind,
        profile_id: &str,
        force_override: bool,
        transient_secret: Option<TransientSecretPayload>,
    ) -> Result<ProviderApplyOutcome, RpcError>
    {
        let client = self.provider_client()?;
        let host_id = self.settings_provider_host_id.clone();
        let resolved_secret = self.resolve_provider_transient_secret(&host_id, agent, profile_id, transient_secret);
        match self.record_error(client.call(RpcRequest::ApplyProviderProfile(ApplyProviderProfileParams {
            agent,
            profile_id: profile_id.to_owned(),
            options: ProviderApplyOptions { force_override },
            transient_secret: resolved_secret,
        })))? {
            RpcResponse::ProviderApplyOutcome(outcome) => {
                self.pending_apply_preview = None;
                let _ = self.refresh_provider_snapshots(false);
                let _ = self.refresh_provider_backups(agent);
                if self.enabled_agents.contains(&agent) && self.settings_provider_host_id == self.active_host_id {
                    let _ = self.refresh_agent_models(agent);
                }
                Ok(outcome)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ApplyProviderProfile response")),
        }
    }

    pub fn import_native_provider_preview(&mut self, agent: AgentKind) -> Result<ProviderImportPreview, RpcError>
    {
        let client = self.provider_client()?;
        match self.record_error(client.call(RpcRequest::ImportNativeProviderPreview { agent }))? {
            RpcResponse::ProviderImportPreview(preview) => {
                self.pending_import_preview = Some(preview.clone());
                Ok(preview)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ImportNativeProviderPreview response")),
        }
    }

    pub fn import_native_provider_confirm(&mut self, agent: AgentKind, name: String, make_active: bool) -> Result<(), RpcError>
    {
        let client = self.provider_client()?;
        self.record_error(client.call(RpcRequest::ImportNativeProviderConfirm(ImportNativeProviderConfirmParams { agent, name, make_active })))?;
        self.pending_import_preview = None;
        let _ = self.refresh_provider_snapshots(false);
        Ok(())
    }

    pub fn refresh_provider_backups(&mut self, agent: AgentKind) -> Result<Vec<ProviderBackupRecord>, RpcError>
    {
        let client = self.provider_client()?;
        if let RpcResponse::ProviderBackups(list) = self.record_error(client.call(RpcRequest::ListProviderBackups { agent }))? {
            self.provider_backups = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn restore_provider_backup(&mut self, agent: AgentKind, backup_id: &str) -> Result<ProviderRestoreOutcome, RpcError>
    {
        let client = self.provider_client()?;
        match self.record_error(client.call(RpcRequest::RestoreProviderBackup(RestoreProviderBackupParams {
            agent,
            backup_id: backup_id.to_owned(),
        })))? {
            RpcResponse::ProviderRestoreOutcome(outcome) => {
                let _ = self.refresh_provider_snapshots(false);
                let _ = self.refresh_provider_backups(agent);
                Ok(outcome)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected RestoreProviderBackup response")),
        }
    }

    pub fn select_settings_provider_host(&mut self, host_id: &str, discard_dirty: bool) -> Result<(), RpcError>
    {
        if self.provider_draft_dirty && !discard_dirty {
            let err = RpcError::new(RpcErrorCode::Conflict, "unsaved provider draft exists; save or discard before switching host");
            self.push_toast(
                ToastLevel::Warning,
                crate::i18n::pick(
                    self.language,
                    "存在未保存的供应商配置草稿，请先保存或放弃修改后再切换主机。",
                    "Unsaved provider draft exists. Save or discard changes before switching Host.",
                ),
            );
            return Err(err);
        }
        let client = self
            .clients
            .get(host_id)
            .cloned()
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("host {host_id}")))?;
        let res = client.call(RpcRequest::ListProviderSnapshots { refresh_detection: false });
        let snaps = match self.record_error(res)? {
            RpcResponse::ProviderSnapshots(snaps) => snaps,
            _ => return Err(RpcError::new(RpcErrorCode::Internal, "unexpected ListProviderSnapshots response")),
        };
        let vault = match client.call(RpcRequest::GetHostVaultStatus) {
            Ok(RpcResponse::HostVaultStatus(v)) => v,
            _ => HostVaultStatus::default(),
        };
        self.settings_provider_host_id = host_id.to_owned();
        self.provider_draft_dirty = false;
        self.vault_status = vault;
        self.set_provider_snapshots_for_host(host_id, snaps);
        self.pending_apply_preview = None;
        self.pending_import_preview = None;
        let agent = self.settings_provider_agent;
        let _ = self.refresh_provider_backups(agent);
        Ok(())
    }
}
