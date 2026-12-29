//! Client-side local OS keyring brokerage for provider API keys across WSL / remote / headless Hosts.
//!
//! Stores provider secrets in the Desktop OS keyring (Windows Credential Manager, macOS Keychain,
//! Linux Secret Service) keyed by `(host_id, agent, profile_id)` and transparently injects them via
//! `transient_secret` (Client-Brokered Apply) whenever previewing or applying profiles on remote
//! or headless Hosts.

use std::sync::Arc;

use akmux_config::core::credentials::CredentialStore;
use akmux_protocol::*;

use crate::state::WorkspaceState;

pub(crate) fn default_local_credentials() -> Arc<dyn CredentialStore>
{
    #[cfg(test)]
    {
        Arc::new(akmux_config::core::credentials::MemoryCredentialStore::new())
    }
    #[cfg(not(test))]
    {
        Arc::new(akmux_config::core::credentials::OsCredentialStore::new())
    }
}

fn local_provider_secret_ref(host_id: &str, agent: AgentKind, profile_id: &str) -> String
{
    format!("credential://akmux-desktop/provider/{}/{}/{}", host_id.trim(), agent.key(), profile_id.trim())
}

impl WorkspaceState
{
    pub(super) fn is_host_credential_error(err: &RpcError) -> bool
    {
        matches!(err.code, RpcErrorCode::VaultLocked) || matches!(err.diagnostic, Some(DiagnosticCode::CredentialStoreUnavailable | DiagnosticCode::HostVaultLocked))
    }

    pub(super) fn should_store_provider_secret_locally(&self, host_id: &str) -> bool
    {
        let non_local = self.hosts.iter().find(|h| h.host_id == host_id).is_some_and(|h| h.kind != HostKind::Local);
        non_local || self.vault_status.mode != HostVaultMode::OsKeyring || !self.vault_status.unlocked
    }

    pub(super) fn store_local_provider_secret(&self, host_id: &str, agent: AgentKind, profile_id: &str, secret: &str) -> bool
    {
        if host_id.trim().is_empty() || profile_id.trim().is_empty() || secret.trim().is_empty() {
            return false;
        }
        let reference = local_provider_secret_ref(host_id, agent, profile_id);
        self.local_credentials.set(&reference, secret).is_ok()
    }

    pub(super) fn load_local_provider_secret(&self, host_id: &str, agent: AgentKind, profile_id: &str) -> Option<TransientSecretPayload>
    {
        if host_id.trim().is_empty() || profile_id.trim().is_empty() {
            return None;
        }
        let reference = local_provider_secret_ref(host_id, agent, profile_id);
        self.local_credentials
            .get(&reference)
            .ok()
            .flatten()
            .filter(|s| !s.is_empty())
            .map(|s| TransientSecretPayload { value: s.expose().to_owned() })
    }

    pub(super) fn delete_local_provider_secret(&self, host_id: &str, agent: AgentKind, profile_id: &str) -> bool
    {
        if host_id.trim().is_empty() || profile_id.trim().is_empty() {
            return false;
        }
        let reference = local_provider_secret_ref(host_id, agent, profile_id);
        let existed = self.local_credentials.get(&reference).ok().flatten().is_some();
        let _ = self.local_credentials.delete(&reference);
        existed
    }

    pub(super) fn resolve_provider_transient_secret(
        &self,
        host_id: &str,
        agent: AgentKind,
        profile_id: &str,
        explicit: Option<TransientSecretPayload>,
    ) -> Option<TransientSecretPayload>
    {
        explicit
            .filter(|s| !s.value.trim().is_empty())
            .or_else(|| self.load_local_provider_secret(host_id, agent, profile_id))
    }

    pub(crate) fn set_provider_snapshots_for_host(&mut self, host_id: &str, mut snaps: Vec<AgentProviderSnapshot>)
    {
        for snap in &mut snaps {
            let mut active_has_local_secret = false;
            for profile in &mut snap.profiles {
                let has_local = self.load_local_provider_secret(host_id, snap.agent, &profile.id).is_some();
                if has_local {
                    profile.has_saved_secret = true;
                    if snap.active_profile_id.as_deref() == Some(profile.id.as_str()) {
                        active_has_local_secret = true;
                    }
                }
            }
            if active_has_local_secret {
                snap.warnings
                    .retain(|w| !w.contains("has no key in credential storage") && !w.starts_with("Credential storage could not be read:"));
            }
        }
        self.provider_snapshots = snaps;
    }
}

#[cfg(test)]
mod tests
{
    use std::sync::{Arc, Mutex};

    use akmux_protocol::*;

    use crate::client::HostClient;
    use crate::state::WorkspaceState;

    struct WslNoKeyringMockClient
    {
        info: HostInfo,
        saved_profiles: Mutex<Vec<ProviderProfileDto>>,
        seen_transient_on_preview: Mutex<Vec<Option<String>>>,
        seen_transient_on_apply: Mutex<Vec<Option<String>>>,
    }

    impl HostClient for WslNoKeyringMockClient
    {
        fn host_info(&self) -> HostInfo
        {
            self.info.clone()
        }

        fn drain_events(&self) -> Vec<RpcEventEnvelope>
        {
            Vec::new()
        }

        fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
        {
            match request {
                RpcRequest::HostGetInfo => Ok(RpcResponse::HostInfo(Box::new(self.info.clone()))),
                RpcRequest::GetEnabledAgents => Ok(RpcResponse::EnabledAgents(vec![AgentKind::Codex])),
                RpcRequest::ListSessionGroups => Ok(RpcResponse::SessionGroups(Vec::new())),
                RpcRequest::ListProjects => Ok(RpcResponse::Projects(Vec::new())),
                RpcRequest::ListThreads { .. } => Ok(RpcResponse::Threads(Vec::new())),
                RpcRequest::ListProviderSnapshots { .. } => {
                    let profiles = self.saved_profiles.lock().unwrap().clone();
                    let active = profiles.first().map(|p| p.id.clone());
                    Ok(RpcResponse::ProviderSnapshots(vec![AgentProviderSnapshot {
                        host_id: self.info.host_id.clone(),
                        agent: AgentKind::Codex,
                        detection: ProviderDetectionDto {
                            installed: true,
                            ..Default::default()
                        },
                        sync: ProviderSyncStateDto::InSync,
                        auth: None,
                        active_profile_id: active,
                        profiles,
                        warnings: vec!["This third-party profile has no key in credential storage.".into()],
                        active_turn_count: 0,
                        enabled: true,
                    }]))
                }
                RpcRequest::GetHostVaultStatus => Ok(RpcResponse::HostVaultStatus(HostVaultStatus {
                    mode: HostVaultMode::OsKeyring,
                    unlocked: true,
                    detail: None,
                })),
                RpcRequest::SaveProviderProfile(params) => {
                    if params.secret.is_some() {
                        return Err(
                            RpcError::new(RpcErrorCode::VaultLocked, "NoStorageAccess: Secret Service unavailable").with_diagnostic(DiagnosticCode::CredentialStoreUnavailable)
                        );
                    }
                    let mut list = self.saved_profiles.lock().unwrap();
                    list.retain(|p| p.id != params.profile.id);
                    let mut saved = params.profile.clone();
                    saved.has_saved_secret = false;
                    list.push(saved);
                    Ok(RpcResponse::Ok)
                }
                RpcRequest::PreviewProviderApply(params) => {
                    self.seen_transient_on_preview.lock().unwrap().push(params.transient_secret.map(|s| s.value));
                    Ok(RpcResponse::ProviderApplyPreview(ProviderApplyPreview {
                        agent: params.agent,
                        profile_id: params.profile_id,
                        files: Vec::new(),
                        managed_changes: Vec::new(),
                        secret_changes: Vec::new(),
                        warnings: Vec::new(),
                        sync: ProviderSyncStateDto::InSync,
                    }))
                }
                RpcRequest::ApplyProviderProfile(params) => {
                    self.seen_transient_on_apply.lock().unwrap().push(params.transient_secret.map(|s| s.value));
                    Ok(RpcResponse::ProviderApplyOutcome(ProviderApplyOutcome {
                        agent: params.agent,
                        profile_id: params.profile_id,
                        backup_id: None,
                        files_written: Vec::new(),
                        warnings: Vec::new(),
                        active_turn_count: 0,
                    }))
                }
                RpcRequest::ClearProviderSecret(_) => Err(RpcError::new(RpcErrorCode::VaultLocked, "NoStorageAccess").with_diagnostic(DiagnosticCode::CredentialStoreUnavailable)),
                RpcRequest::ListProviderBackups { .. } => Ok(RpcResponse::ProviderBackups(Vec::new())),
                RpcRequest::ListAgentModels { .. } => Ok(RpcResponse::AgentModels(Vec::new())),
                RpcRequest::ListSkills { .. } => Ok(RpcResponse::Skills(Vec::new())),
                RpcRequest::ListMcpServers => Ok(RpcResponse::McpServers(Vec::new())),
                RpcRequest::ListMarketplaces => Ok(RpcResponse::Marketplaces(Vec::new())),
                RpcRequest::ListInstalledPlugins => Ok(RpcResponse::InstalledPlugins(Vec::new())),
                RpcRequest::ListScheduledTasks => Ok(RpcResponse::ScheduledTasks(Vec::new())),
                RpcRequest::ListAutomationInbox => Ok(RpcResponse::AutomationInbox(Vec::new())),
                RpcRequest::ListWorktrees { .. } => Ok(RpcResponse::Worktrees(Vec::new())),
                RpcRequest::ListAuthorizedDevices => Ok(RpcResponse::AuthorizedDevices(Vec::new())),
                RpcRequest::GetHostWorkspaceSettings => Ok(RpcResponse::HostWorkspaceSettings(Box::default())),
                _ => Ok(RpcResponse::Ok),
            }
        }
    }

    #[test]
    fn desktop_local_keyring_brokers_wsl_provider_secrets_when_wsl_has_no_keyring()
    {
        let mock = Arc::new(WslNoKeyringMockClient {
            info: HostInfo {
                host_id: "wsl:NixOS".into(),
                display_name: "WSL NixOS".into(),
                kind: HostKind::Wsl,
                transport: TransportMode::WslBridge,
                status: HostStatus::Online,
                os: "linux".into(),
                arch: "x86_64".into(),
                home_dir: "/home/nixos".into(),
                general_root_dir: "/home/nixos/.local/share/akmux/sessions".into(),
                distribution: Some("NixOS".into()),
                daemon_version: "3.0.16".into(),
                protocol_version: PROTOCOL_VERSION,
                latency_ms: Some(1),
                status_reason: None,
                enabled_agents: vec![AgentKind::Codex],
                registered_agents: Vec::new(),
            },
            saved_profiles: Mutex::new(Vec::new()),
            seen_transient_on_preview: Mutex::new(Vec::new()),
            seen_transient_on_apply: Mutex::new(Vec::new()),
        });

        let mut state = WorkspaceState::new(mock.clone());
        let profile = ProviderProfileDto {
            id: "prof-wsl-1".into(),
            name: "Gateway".into(),
            mode: ProviderMode::ThirdParty,
            has_saved_secret: false,
            codex: Some(CodexProfileDto {
                base_url: "https://gw.example.com/v1".into(),
                catalog: None,
            }),
            antigravity: None,
            pi: None,
            updated_at: None,
        };

        // Saving to WSL host without Secret Service succeeds by storing key in Desktop local keyring.
        state
            .save_provider_profile(AgentKind::Codex, profile, Some(TransientSecretPayload { value: "sk-wsl-local-key".into() }), true)
            .unwrap();

        let snap = state.provider_snapshots.iter().find(|s| s.agent == AgentKind::Codex).unwrap();
        assert!(snap.profiles[0].has_saved_secret, "local keyring secret must mark profile as having saved secret");
        assert!(
            snap.warnings.is_empty(),
            "host missing-secret warning should be suppressed when Desktop keyring holds secret"
        );

        // Preview & Apply automatically broker the saved local key via transient_secret.
        state.preview_provider_apply(AgentKind::Codex, "prof-wsl-1", None).unwrap();
        state.apply_provider_profile(AgentKind::Codex, "prof-wsl-1", false, None).unwrap();
        assert_eq!(mock.seen_transient_on_preview.lock().unwrap().as_slice(), &[Some("sk-wsl-local-key".into())]);
        assert_eq!(mock.seen_transient_on_apply.lock().unwrap().as_slice(), &[Some("sk-wsl-local-key".into())]);

        // Clearing secret removes Desktop local keyring entry cleanly even if WSL keyring is unavailable.
        state.clear_provider_secret(AgentKind::Codex, "prof-wsl-1").unwrap();
        let snap_after = state.provider_snapshots.iter().find(|s| s.agent == AgentKind::Codex).unwrap();
        assert!(!snap_after.profiles[0].has_saved_secret);
    }
}
