//! Multi-Host management, SSH/E2EE remote pairing, QR matrix encoding, and authorized device control.

use std::sync::Arc;

use akmux_protocol::*;

use super::{NewThreadDraft, ToastLevel, WorkspaceState};
use crate::client::HostClient;

/// Fast Phase-1 startup snapshot fetched off the UI thread so the left sidebar renders immediately (`#7`).
pub struct StartupSidebarSnapshot
{
    pub host_info: Option<HostInfo>,
    pub enabled_agents: Option<Vec<AgentKind>>,
    pub session_groups: Vec<SessionGroup>,
    pub projects: Vec<Project>,
    pub threads: Vec<ThreadSummary>,
    pub workspace_settings: Option<HostWorkspaceSettings>,
    pub daemon_outdated: bool,
}

/// Deferred Phase-2 background warmup snapshot (providers, automations, skills, models, slash commands, `#7`).
pub struct StartupDeferredSnapshot
{
    pub vault_status: Option<HostVaultStatus>,
    pub provider_snapshots: Option<Vec<AgentProviderSnapshot>>,
    pub authorized_devices: Option<Vec<AuthorizedDeviceInfo>>,
    pub scheduled_tasks: Option<Vec<ScheduledTask>>,
    pub automation_inbox: Option<Vec<AutomationInboxItem>>,
    pub skills: Option<Vec<SkillEntryDto>>,
    pub agy_model_config: Option<AntigravityGlobalModelConfig>,
    pub browser_runtime_status: Option<BrowserRuntimeStatus>,
    pub agent_models: Option<(AgentKind, Vec<AgentModelInfo>)>,
    pub slash_commands: Option<(AgentKind, Option<String>, Vec<SlashCommandInfo>)>,
}

pub fn fetch_startup_sidebar_snapshot(client: &dyn HostClient) -> Result<StartupSidebarSnapshot, RpcError>
{
    let mut host_info = None;
    let mut enabled_agents = None;
    if let Ok(RpcResponse::HostInfo(hi)) = client.call(RpcRequest::HostGetInfo) {
        enabled_agents = Some(hi.enabled_agents.clone());
        host_info = Some(*hi);
    } else if let Ok(RpcResponse::EnabledAgents(agents)) = client.call(RpcRequest::GetEnabledAgents) {
        enabled_agents = Some(agents);
    }
    let session_groups = match client.call(RpcRequest::ListSessionGroups)? {
        RpcResponse::SessionGroups(g) => g,
        _ => Vec::new(),
    };
    let projects = match client.call(RpcRequest::ListProjects)? {
        RpcResponse::Projects(p) => p,
        _ => Vec::new(),
    };
    let threads = match client.call(RpcRequest::ListThreads { include_archived: false })? {
        RpcResponse::Threads(t) => t,
        _ => Vec::new(),
    };
    let mut daemon_outdated = false;
    let workspace_settings = match client.call(RpcRequest::GetHostWorkspaceSettings) {
        Ok(RpcResponse::HostWorkspaceSettings(ws)) => Some(*ws),
        Err(err) if err.code == RpcErrorCode::InvalidRequest => {
            daemon_outdated = true;
            None
        }
        _ => None,
    };
    Ok(StartupSidebarSnapshot {
        host_info,
        enabled_agents,
        session_groups,
        projects,
        threads,
        workspace_settings,
        daemon_outdated,
    })
}

pub fn fetch_startup_deferred_snapshot(
    client: &dyn HostClient,
    enabled_agents: &[AgentKind],
    active_agent: Option<AgentKind>,
    cwd: Option<String>,
    daemon_outdated: bool,
) -> StartupDeferredSnapshot
{
    let vault_status = match client.call(RpcRequest::GetHostVaultStatus) {
        Ok(RpcResponse::HostVaultStatus(v)) => Some(v),
        _ => None,
    };
    let provider_snapshots = match client.call(RpcRequest::ListProviderSnapshots { refresh_detection: false }) {
        Ok(RpcResponse::ProviderSnapshots(s)) => Some(s),
        _ => None,
    };
    let authorized_devices = match client.call(RpcRequest::ListAuthorizedDevices) {
        Ok(RpcResponse::AuthorizedDevices(d)) => Some(d),
        _ => None,
    };
    let scheduled_tasks = match client.call(RpcRequest::ListScheduledTasks) {
        Ok(RpcResponse::ScheduledTasks(t)) => Some(t),
        _ => None,
    };
    let automation_inbox = match client.call(RpcRequest::ListAutomationInbox) {
        Ok(RpcResponse::AutomationInbox(i)) => Some(i),
        _ => None,
    };
    let mut skills = None;
    let mut agy_model_config = None;
    let mut browser_runtime_status = None;
    let mut agent_models = None;
    let mut slash_commands = None;
    if !daemon_outdated {
        if let Ok(RpcResponse::Skills(list)) = client.call(RpcRequest::ListSkills { cwd: cwd.clone() }) {
            skills = Some(list);
        }
        if enabled_agents.contains(&AgentKind::Antigravity) {
            if let Ok(RpcResponse::AntigravityModelConfig(cfg)) = client.call(RpcRequest::GetAntigravityModelConfig) {
                agy_model_config = Some(cfg);
            }
        }
        if let Ok(RpcResponse::BrowserRuntimeStatus(st)) = client.call(RpcRequest::GetBrowserRuntimeStatus) {
            browser_runtime_status = Some(st);
        }
        if let Some(agent) = active_agent.filter(|a| enabled_agents.contains(a)) {
            if let Ok(RpcResponse::AgentModels(m)) = client.call(RpcRequest::ListAgentModels { agent }) {
                agent_models = Some((agent, m));
            }
            if let Ok(RpcResponse::SlashCommands(cmds)) = client.call(RpcRequest::ListSlashCommands(ListSlashCommandsParams { agent, cwd: cwd.clone() })) {
                slash_commands = Some((agent, cwd, cmds));
            }
        }
    }
    StartupDeferredSnapshot {
        vault_status,
        provider_snapshots,
        authorized_devices,
        scheduled_tasks,
        automation_inbox,
        skills,
        agy_model_config,
        browser_runtime_status,
        agent_models,
        slash_commands,
    }
}

impl WorkspaceState
{
    pub fn add_host(&mut self, client: Arc<dyn HostClient>)
    {
        let info = client.host_info();
        if !self.hosts.iter().any(|h| h.host_id == info.host_id) {
            self.hosts.push(info.clone());
        }
        self.clients.insert(info.host_id, client);
    }

    pub fn remove_host(&mut self, host_id: &str) -> Result<(), RpcError>
    {
        let is_local = self.hosts.iter().find(|h| h.host_id == host_id).is_some_and(|h| h.kind == HostKind::Local);
        if is_local {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "cannot remove the local host"));
        }
        self.hosts.retain(|h| h.host_id != host_id);
        self.clients.remove(host_id);
        if let Some(distro) = host_id.strip_prefix("wsl:") {
            self.update_preferences(|p| p.enabled_wsl_distros.retain(|d| d != distro));
        }
        if self.active_host_id == host_id {
            if let Some(first) = self.hosts.first().map(|h| h.host_id.clone()) {
                let _ = self.switch_host(&first);
            }
        }
        Ok(())
    }

    pub fn is_wsl_distro_connected(&self, distro: &str) -> bool
    {
        let hid = crate::client::wsl_host_id_for_distro(distro);
        self.clients.contains_key(&hid)
    }

    pub fn register_connected_wsl_host(&mut self, distro: &str, client: Arc<dyn HostClient>)
    {
        self.wsl_connecting_distros.remove(distro);
        self.add_host(client);
        let d_owned = distro.to_owned();
        self.update_preferences(|p| {
            if !p.enabled_wsl_distros.iter().any(|existing| existing == &d_owned) {
                p.enabled_wsl_distros.push(d_owned.clone());
            }
        });
    }

    pub fn disconnect_wsl_distro(&mut self, distro: &str)
    {
        self.wsl_connecting_distros.remove(distro);
        let hid = crate::client::wsl_host_id_for_distro(distro);
        let _ = self.remove_host(&hid);
        self.update_preferences(|p| p.enabled_wsl_distros.retain(|d| d != distro));
    }

    pub fn active_client(&self) -> Option<Arc<dyn HostClient>>
    {
        self.clients.get(&self.active_host_id).cloned()
    }

    pub fn active_host_info(&self) -> Option<&HostInfo>
    {
        self.hosts.iter().find(|h| h.host_id == self.active_host_id)
    }

    pub fn active_cwd(&self) -> Option<String>
    {
        if let Some(t) = &self.active_thread {
            return Some(t.summary.cwd.clone());
        }
        if let Some(pid) = &self.new_thread_draft.project_id {
            if let Some(p) = self.projects.iter().find(|p| p.id == *pid) {
                return Some(p.root_path.clone());
            }
        }
        self.active_host_info().map(|h| h.general_root_dir.clone()).filter(|s| !s.is_empty())
    }

    pub fn switch_host(&mut self, host_id: &str) -> Result<(), RpcError>
    {
        if !self.clients.contains_key(host_id) {
            let err = RpcError::new(RpcErrorCode::NotFound, format!("host {host_id}"));
            let msg = crate::i18n::format_user_error(&err, self.language);
            self.push_toast(ToastLevel::Error, msg);
            return Err(err);
        }
        self.close_all_host_terminals();
        self.active_host_id = host_id.to_owned();
        self.settings_provider_host_id = host_id.to_owned();
        self.skills_host_id = host_id.to_owned();
        self.active_thread = None;
        self.archived_threads.clear();
        self.archived_agent_filter = None;
        self.new_thread_draft = NewThreadDraft::default();
        self.drafts.clear();
        self.agent_models.clear();
        self.slash_commands.clear();
        self.slash_commands_cache.clear();
        self.thread_cache.clear();
        self.skills.clear();
        self.reset_thread_inspector_state();
        self.scheduled_tasks.clear();
        self.automation_inbox.clear();
        self.active_pairing_offer = None;
        self.active_pairing_uri = None;
        self.pairing_qr_matrix = None;
        self.authorized_devices.clear();
        self.provider_backups.clear();
        self.pending_apply_preview = None;
        self.pending_import_preview = None;
        self.provider_draft_dirty = false;
        self.last_event_seq = 0;
        let res = self.refresh_active_host();
        self.record_error(res)
    }

    pub fn apply_startup_sidebar_snapshot(&mut self, snap: StartupSidebarSnapshot)
    {
        if let Some(hi) = snap.host_info {
            self.enabled_agents = hi.enabled_agents.clone();
            if let Some(slot) = self.hosts.iter_mut().find(|h| h.host_id == self.active_host_id) {
                // Preserve client-assigned host identity (host_id, kind, transport, WSL distribution & display name)
                // so a bridged daemon inside WSL/SSH reporting its own `"local"` host_id never clobbers the slot.
                let canonical_id = slot.host_id.clone();
                let canonical_kind = slot.kind;
                let canonical_transport = slot.transport;
                let canonical_distro = slot.distribution.clone();
                let canonical_name = slot.display_name.clone();
                let canonical_latency = slot.latency_ms;
                *slot = hi;
                slot.host_id = canonical_id;
                slot.kind = canonical_kind;
                slot.transport = canonical_transport;
                if canonical_kind == HostKind::Wsl {
                    slot.distribution = canonical_distro.or(slot.distribution.take());
                    if !canonical_name.trim().is_empty() {
                        slot.display_name = canonical_name;
                    }
                } else if canonical_kind == HostKind::Remote && (slot.display_name.trim().is_empty() || slot.display_name.eq_ignore_ascii_case("local")) {
                    slot.display_name = canonical_name;
                }
                if slot.latency_ms.is_none() {
                    slot.latency_ms = canonical_latency;
                }
            }
        } else if let Some(agents) = snap.enabled_agents {
            self.enabled_agents = agents;
        }
        self.session_groups = snap.session_groups;
        self.projects = snap.projects;
        self.threads = snap.threads;
        if let Some(ws) = snap.workspace_settings {
            self.new_thread_draft.permission_mode = ws.default_permission_mode;
            self.host_workspace_settings = ws;
            if self.active_thread.is_none() && self.new_thread_draft.text.is_empty() && self.new_thread_draft.mentions.is_empty() {
                self.reset_new_thread_draft_to_default_agent();
            }
        }
        if snap.daemon_outdated {
            if self.enabled_agents.is_empty() {
                self.enabled_agents = vec![AgentKind::Codex, AgentKind::Antigravity];
            }
            self.push_toast(ToastLevel::Warning, crate::i18n::text(self.language, "toast.daemon_outdated"));
        }
        self.reconcile_draft_agent_and_model();
        if let Some(active) = &self.active_thread {
            if !self.enabled_agents.contains(&active.summary.agent) {
                self.active_thread = None;
                self.reset_thread_inspector_state();
            }
        }
    }

    pub fn apply_startup_deferred_snapshot(&mut self, snap: StartupDeferredSnapshot)
    {
        if let Some(v) = snap.vault_status {
            self.vault_status = v;
        }
        if let Some(s) = snap.provider_snapshots {
            self.provider_snapshots = s;
        }
        if let Some(d) = snap.authorized_devices {
            self.authorized_devices = d;
        }
        if let Some(t) = snap.scheduled_tasks {
            self.scheduled_tasks = t;
        }
        if let Some(i) = snap.automation_inbox {
            self.automation_inbox = i;
        }
        if let Some(sk) = snap.skills {
            self.skills = sk;
        }
        if let Some(cfg) = snap.agy_model_config {
            self.apply_agy_global_model_config(cfg);
        }
        if let Some(rt) = snap.browser_runtime_status {
            self.browser_runtime_status = rt;
        }
        if let Some((agent, models)) = snap.agent_models {
            self.agent_models.insert(agent, models);
            self.reconcile_draft_agent_and_model();
        }
        if let Some((agent, cwd, cmds)) = snap.slash_commands {
            self.slash_commands = cmds.clone();
            self.slash_commands_cache.insert((agent, cwd), cmds);
        }
    }

    pub fn refresh_active_host(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sidebar_snap = fetch_startup_sidebar_snapshot(client.as_ref())?;
        let daemon_outdated = sidebar_snap.daemon_outdated;
        self.apply_startup_sidebar_snapshot(sidebar_snap);
        let deferred = fetch_startup_deferred_snapshot(client.as_ref(), &self.enabled_agents, self.selected_composer_agent(), self.active_cwd(), daemon_outdated);
        self.apply_startup_deferred_snapshot(deferred);
        Ok(())
    }

    // ---- Remote Hosts & QR Pairing (`ST-HOST-*`) ----

    pub fn create_pairing_offer(&mut self, relay_url: Option<String>) -> Result<PairingOffer, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::CreatePairingOffer { relay_url });
        match self.record_error(res)? {
            RpcResponse::PairingOffer { offer, uri } => {
                self.pairing_qr_matrix = Some(encode_qr_matrix(&uri));
                self.active_pairing_uri = Some(uri);
                self.active_pairing_offer = Some(offer.clone());
                Ok(offer)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected CreatePairingOffer response")),
        }
    }

    pub fn refresh_authorized_devices(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::ListAuthorizedDevices);
        if let RpcResponse::AuthorizedDevices(devs) = self.record_error(res)? {
            self.authorized_devices = devs;
        }
        Ok(())
    }

    pub fn revoke_authorized_device(&mut self, device_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::RevokeAuthorizedDevice { device_id: device_id.to_owned() });
        self.record_error(res)?;
        self.authorized_devices.retain(|d| d.device_id != device_id);
        Ok(())
    }

    pub fn pairing_seconds_remaining(&self) -> Option<i64>
    {
        let offer = self.active_pairing_offer.as_ref()?;
        let expires = chrono::DateTime::parse_from_rfc3339(&offer.expires_at).ok()?;
        let secs = (expires.with_timezone(&chrono::Utc) - chrono::Utc::now()).num_seconds();
        Some(secs.max(0))
    }

    pub fn add_ssh_host(&mut self, target: &str, remote_bin: Option<&str>) -> Result<HostInfo, RpcError>
    {
        let res = crate::client::SshTunnelHostAdapter::connect(target, remote_bin);
        let adapter = self.record_error(res)?;
        let info = adapter.host_info();
        self.add_host(Arc::new(adapter));
        Ok(info)
    }

    pub fn pair_remote_host_from_uri(&mut self, uri: &str, device_name: &str) -> Result<HostInfo, RpcError>
    {
        let offer = PairingOffer::decode_uri(uri).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, e.to_string()))?;
        let (device_id, local_static) = self.device_identity_store.load_or_create()?;
        let res = crate::client::DirectOrRelayE2eeHostAdapter::connect(crate::client::E2eeRemoteConnectConfig {
            host_id: offer.host_id.clone(),
            host_static_pubkey_b64url: offer.host_static_pubkey,
            direct_endpoints: offer.direct_endpoints,
            relay_url: offer.relay_url,
            device_id,
            device_name: device_name.to_owned(),
            local_static,
            pairing_token: Some(offer.pairing_token),
            direct_probe_timeout: std::time::Duration::from_millis(1500),
        });
        let adapter = self.record_error(res)?;
        let info = adapter.host_info();
        self.add_host(Arc::new(adapter));
        Ok(info)
    }

    /// Generates the official CLI login guidance command for Settings → Models & Providers
    /// without AkironMux ever taking over OAuth (`spec.md` §10.1, `ST-PROV-05`).
    pub fn official_cli_login_command(host: &HostInfo, agent: AgentKind) -> String
    {
        let cli_cmd = match agent {
            AgentKind::Codex => "codex login",
            AgentKind::Antigravity => "agy login",
            AgentKind::Pi => "pi auth login",
        };
        match host.kind {
            HostKind::Local => cli_cmd.to_owned(),
            HostKind::Wsl => {
                let distro = host.distribution.as_deref().unwrap_or("Ubuntu");
                format!("wsl.exe -d {distro} -- {cli_cmd}")
            }
            HostKind::Remote => format!("ssh -t {} '{cli_cmd}'", host.display_name),
        }
    }
}

/// Encodes a URI string into a square boolean QR module matrix (`true` = dark module).
pub fn encode_qr_matrix(data: &str) -> Vec<Vec<bool>>
{
    let Ok(code) = qrcode::QrCode::new(data.as_bytes()) else {
        return Vec::new();
    };
    let width = code.width();
    let mut rows = Vec::with_capacity(width);
    for y in 0..width {
        let mut row = Vec::with_capacity(width);
        for x in 0..width {
            row.push(code[(x, y)] == qrcode::Color::Dark);
        }
        rows.push(row);
    }
    rows
}
