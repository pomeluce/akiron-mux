//! Multi-Host management, SSH/E2EE remote pairing, QR matrix encoding, and authorized device control.

use std::sync::Arc;

use akmux_protocol::*;

use super::{fetch_startup_deferred_snapshot, fetch_startup_sidebar_snapshot, NewThreadDraft, StartupDeferredSnapshot, StartupSidebarSnapshot, ToastLevel, WorkspaceState};
use crate::client::HostClient;

impl WorkspaceState
{
    pub fn add_host(&mut self, client: Arc<dyn HostClient>)
    {
        let info = client.host_info();
        if let Some(slot) = self.hosts.iter_mut().find(|h| h.host_id == info.host_id) {
            *slot = info.clone();
        } else {
            self.hosts.push(info.clone());
        }
        self.clients.insert(info.host_id, client);
    }

    pub fn mark_host_offline(&mut self, host_id: &str)
    {
        if let Some(slot) = self.hosts.iter_mut().find(|h| h.host_id == host_id) {
            slot.status = HostStatus::Offline;
        }
        if self.active_host_id == host_id {
            self.host_loading = false;
        }
    }

    pub fn ensure_connecting_host_placeholder(&mut self, host_id: &str)
    {
        if let Some(slot) = self.hosts.iter_mut().find(|h| h.host_id == host_id) {
            if !self.clients.contains_key(host_id) {
                slot.status = HostStatus::Connecting;
            }
        } else if let Some(info) = super::host_cache::synthesize_connecting_host_info(host_id, self.host_sidebar_cache.hosts.get(host_id)) {
            self.hosts.push(info);
        }
    }

    pub fn remove_host(&mut self, host_id: &str) -> Result<(), RpcError>
    {
        let is_local = self.hosts.iter().find(|h| h.host_id == host_id).is_some_and(|h| h.kind == HostKind::Local);
        if is_local {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "cannot remove the local host"));
        }
        self.hosts.retain(|h| h.host_id != host_id);
        self.clients.remove(host_id);
        self.remove_host_sidebar_cache(host_id);
        if let Some(distro) = host_id.strip_prefix("wsl:") {
            self.update_preferences(|p| p.enabled_wsl_distros.retain(|d| d != distro));
        } else if let Some(target) = host_id.strip_prefix("ssh:") {
            self.update_preferences(|p| p.saved_ssh_hosts.retain(|s| s.target != target));
        }
        if self.pending_restore_host_id.as_deref() == Some(host_id) {
            self.pending_restore_host_id = None;
        }
        if self.active_host_id == host_id {
            if let Some(first) = self.hosts.first().map(|h| h.host_id.clone()) {
                let _ = self.switch_host(&first);
            }
        } else if self.preferences.last_active_host_id.as_deref() == Some(host_id) {
            let cur = self.active_host_id.clone();
            self.update_preferences(|p| p.last_active_host_id = Some(cur));
        }
        Ok(())
    }

    /// Returns WSL distros to reconnect on startup, placing the remembered active WSL distro first.
    pub fn startup_wsl_distros_to_connect(&self) -> Vec<String>
    {
        let mut ordered = Vec::new();
        if let Some(distro) = self.pending_restore_host_id.as_deref().and_then(|id| id.strip_prefix("wsl:")) {
            if !distro.trim().is_empty() {
                ordered.push(distro.to_owned());
            }
        }
        for distro in &self.preferences.enabled_wsl_distros {
            if !distro.trim().is_empty() && !ordered.iter().any(|d| d == distro) {
                ordered.push(distro.clone());
            }
        }
        ordered
    }

    /// Returns saved SSH hosts to auto-reconnect on startup, placing the remembered active SSH host first (`#32`).
    pub fn startup_ssh_hosts_to_connect(&self) -> Vec<crate::preferences::SavedSshHost>
    {
        let mut ordered = Vec::new();
        if let Some(target) = self.pending_restore_host_id.as_deref().and_then(|id| id.strip_prefix("ssh:")) {
            if let Some(saved) = self.preferences.saved_ssh_hosts.iter().find(|s| s.target == target) {
                ordered.push(saved.clone());
            }
        }
        for saved in &self.preferences.saved_ssh_hosts {
            if !saved.target.trim().is_empty() && !ordered.iter().any(|x| x.target == saved.target) {
                ordered.push(saved.clone());
            }
        }
        ordered
    }

    pub fn register_connected_ssh_host(&mut self, target: &str, remote_bin: Option<String>, client: Arc<dyn HostClient>) -> bool
    {
        self.ssh_connecting_targets.remove(target);
        let hid = client.host_info().host_id.clone();
        self.add_host(client);
        let t_owned = target.to_owned();
        let bin_owned = remote_bin.filter(|b| !b.trim().is_empty());
        self.update_preferences(|p| {
            if let Some(existing) = p.saved_ssh_hosts.iter_mut().find(|s| s.target == t_owned) {
                existing.remote_bin = bin_owned.clone();
            } else {
                p.saved_ssh_hosts.push(crate::preferences::SavedSshHost {
                    target: t_owned.clone(),
                    remote_bin: bin_owned.clone(),
                });
            }
        });
        self.pending_restore_host_id.as_deref() == Some(hid.as_str()) || self.active_host_id == hid
    }

    pub fn clear_pending_restore_host_if(&mut self, host_id: &str)
    {
        if self.pending_restore_host_id.as_deref() == Some(host_id) {
            self.pending_restore_host_id = None;
        }
    }

    pub fn is_wsl_distro_connected(&self, distro: &str) -> bool
    {
        let hid = crate::client::wsl_host_id_for_distro(distro);
        self.clients.contains_key(&hid)
    }

    /// Registers a newly connected WSL host and returns `true` if it matches the remembered startup host.
    pub fn register_connected_wsl_host(&mut self, distro: &str, client: Arc<dyn HostClient>) -> bool
    {
        self.wsl_connecting_distros.remove(distro);
        let hid = client.host_info().host_id.clone();
        self.add_host(client);
        let d_owned = distro.to_owned();
        self.update_preferences(|p| {
            if !p.enabled_wsl_distros.iter().any(|existing| existing == &d_owned) {
                p.enabled_wsl_distros.push(d_owned.clone());
            }
        });
        self.pending_restore_host_id.as_deref() == Some(hid.as_str()) || self.active_host_id == hid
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

    /// Switches active host state & persists `last_active_host_id` without blocking on Host RPCs.
    pub fn switch_host_prepare(&mut self, host_id: &str) -> Result<Arc<dyn HostClient>, RpcError>
    {
        let Some(client) = self.clients.get(host_id).cloned() else {
            let err = RpcError::new(RpcErrorCode::NotFound, format!("host {host_id}"));
            let msg = crate::i18n::format_user_error(&err, self.language);
            self.push_toast(ToastLevel::Error, msg);
            return Err(err);
        };
        let same_host_upgrade = self.active_host_id == host_id;
        if !same_host_upgrade && !self.active_host_from_cache && self.clients.contains_key(&self.active_host_id) {
            self.save_active_host_sidebar_cache();
        }
        self.pending_restore_host_id = None;
        self.cleanup_all_sidebar_states();
        self.close_all_host_terminals();
        self.active_host_id = host_id.to_owned();
        self.settings_provider_host_id = host_id.to_owned();
        self.skills_host_id = host_id.to_owned();
        self.host_loading = true;
        if !same_host_upgrade && !self.apply_cached_sidebar_for_host(host_id) {
            self.session_groups.clear();
            self.projects.clear();
            self.threads.clear();
            self.active_host_from_cache = false;
        }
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
        self.scheduled_tasks.clear();
        self.automation_inbox.clear();
        self.official_quota.loading = false;
        self.official_quota.quotas.clear();
        self.official_quota.fetched_host_id = None;
        self.official_quota.last_fetched_at = None;
        self.official_quota.needs_refresh = false;
        self.workspace_files_dirty = false;
        self.active_pairing_offer = None;
        self.active_pairing_uri = None;
        self.pairing_qr_matrix = None;
        self.authorized_devices.clear();
        self.provider_backups.clear();
        self.pending_apply_preview = None;
        self.pending_import_preview = None;
        self.provider_draft_dirty = false;
        self.last_event_seq = 0;
        let persisted = host_id.to_owned();
        self.update_preferences(|p| p.last_active_host_id = Some(persisted));
        Ok(client)
    }

    pub fn switch_host(&mut self, host_id: &str) -> Result<(), RpcError>
    {
        self.switch_host_prepare(host_id)?;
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
                self.close_active_sidebar_and_reset();
            }
        }
        self.host_loading = false;
        self.active_host_from_cache = false;
        if let Some(slot) = self.hosts.iter_mut().find(|h| h.host_id == self.active_host_id) {
            slot.status = HostStatus::Online;
        }
        self.save_active_host_sidebar_cache();
    }

    pub fn apply_startup_deferred_snapshot(&mut self, snap: StartupDeferredSnapshot)
    {
        if let Some(v) = snap.vault_status {
            self.vault_status = v;
        }
        if let Some(s) = snap.provider_snapshots {
            let host_id = self.settings_provider_host_id.clone();
            self.set_provider_snapshots_for_host(&host_id, s);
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
