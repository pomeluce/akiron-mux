//! RPC handlers for Provider Configuration and Host Vault management.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_join_err, DaemonEngine};

impl DaemonEngine
{
    pub(super) async fn handle_providers_rpc(self: &Arc<Self>, req: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::GetHostVaultStatus => {
                let status = self.providers.as_ref().map(|p| p.vault_status()).unwrap_or_else(|| HostVaultStatus {
                    mode: HostVaultMode::Unavailable,
                    unlocked: false,
                    detail: Some(self.provider_init_error.clone().unwrap_or_else(|| "provider manager not configured".into())),
                });
                Ok(RpcResponse::HostVaultStatus(status))
            }
            RpcRequest::UnlockHostVault { key_base64 } => {
                let providers = self.require_providers()?;
                let status = tokio::task::spawn_blocking(move || providers.unlock_vault(&key_base64)).await.map_err(map_join_err)??;
                Ok(RpcResponse::HostVaultStatus(status))
            }
            RpcRequest::ListProviderSnapshots { refresh_detection } => {
                let providers = self.require_providers()?;
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let snaps =
                    tokio::task::spawn_blocking(move || providers.list_snapshots(refresh_detection, |agent| counts.get(&agent).copied().unwrap_or(0), |a| enabled.contains(&a)))
                        .await
                        .map_err(map_join_err)??;
                Ok(RpcResponse::ProviderSnapshots(snaps))
            }
            RpcRequest::QueryOfficialQuotas { force_refresh } => {
                let Some(providers) = self.providers.clone() else {
                    return Ok(RpcResponse::OfficialQuotas(Vec::new()));
                };
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let enabled_for_snaps = enabled.clone();
                let snaps =
                    tokio::task::spawn_blocking(move || providers.list_snapshots(false, |agent| counts.get(&agent).copied().unwrap_or(0), |a| enabled_for_snaps.contains(&a)))
                        .await
                        .map_err(map_join_err)??;
                let quotas = crate::providers::query_official_quotas(&enabled, &snaps, &self.quota_cache, force_refresh).await;
                Ok(RpcResponse::OfficialQuotas(quotas))
            }
            RpcRequest::SaveProviderProfile(params) => {
                let SaveProviderProfileParams {
                    agent,
                    profile,
                    secret,
                    make_active,
                } = *params;
                let providers = self.require_providers()?;
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let snaps = tokio::task::spawn_blocking(move || {
                    providers.save_profile(agent, profile, secret, make_active)?;
                    providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled.contains(&a))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::ProviderSnapshotsUpdated { snapshots: snaps });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::DeleteProviderProfile(ProviderProfileKeyParams { agent, profile_id }) => {
                let providers = self.require_providers()?;
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let snaps = tokio::task::spawn_blocking(move || {
                    providers.delete_profile(agent, &profile_id)?;
                    providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled.contains(&a))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::ProviderSnapshotsUpdated { snapshots: snaps });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::ClearProviderSecret(ProviderProfileKeyParams { agent, profile_id }) => {
                let providers = self.require_providers()?;
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let snaps = tokio::task::spawn_blocking(move || {
                    providers.clear_secret(agent, &profile_id)?;
                    providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled.contains(&a))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::ProviderSnapshotsUpdated { snapshots: snaps });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::PreviewProviderApply(PreviewProviderApplyParams {
                agent,
                profile_id,
                transient_secret,
            }) => {
                let providers = self.require_providers()?;
                let preview = tokio::task::spawn_blocking(move || providers.preview_apply(agent, &profile_id, transient_secret))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::ProviderApplyPreview(preview))
            }
            RpcRequest::ApplyProviderProfile(ApplyProviderProfileParams {
                agent,
                profile_id,
                options,
                transient_secret,
            }) => {
                let providers = self.require_providers()?;
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let active = counts.get(&agent).copied().unwrap_or(0);
                let (out, snaps) = tokio::task::spawn_blocking(move || {
                    let out = providers.apply_profile(agent, &profile_id, options, transient_secret, active)?;
                    let snaps = providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled.contains(&a))?;
                    Ok::<_, RpcError>((out, snaps))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::ProviderSnapshotsUpdated { snapshots: snaps });
                Ok(RpcResponse::ProviderApplyOutcome(out))
            }
            RpcRequest::ImportNativeProviderPreview { agent } => {
                let providers = self.require_providers()?;
                let preview = tokio::task::spawn_blocking(move || providers.import_preview(agent)).await.map_err(map_join_err)??;
                Ok(RpcResponse::ProviderImportPreview(preview))
            }
            RpcRequest::ImportNativeProviderConfirm(ImportNativeProviderConfirmParams { agent, name, make_active }) => {
                let providers = self.require_providers()?;
                let counts = self.active_turn_counts_by_agent();
                let enabled = self.enabled_agents_set();
                let snaps = tokio::task::spawn_blocking(move || {
                    providers.import_confirm(agent, &name, make_active)?;
                    providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled.contains(&a))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::ProviderSnapshotsUpdated { snapshots: snaps });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::ListProviderBackups { agent } => {
                let providers = self.require_providers()?;
                let list = tokio::task::spawn_blocking(move || providers.list_backups(agent)).await.map_err(map_join_err)??;
                Ok(RpcResponse::ProviderBackups(list))
            }
            RpcRequest::RestoreProviderBackup(RestoreProviderBackupParams { agent, backup_id }) => {
                let providers = self.require_providers()?;
                let out = tokio::task::spawn_blocking(move || providers.restore_backup(agent, &backup_id))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::ProviderRestoreOutcome(out))
            }
            _ => unreachable!("routed exclusively from handle_rpc_inner"),
        }
    }
}
