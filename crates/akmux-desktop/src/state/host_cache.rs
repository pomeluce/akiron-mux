//! Per-host sidebar snapshot cache for instant startup & seamless WSL/Remote reconnection (`#32`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use akmux_protocol::*;
use serde::{Deserialize, Serialize};

use super::WorkspaceState;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CachedHostSidebarSnapshot
{
    pub host_info: HostInfo,
    #[serde(default)]
    pub enabled_agents: Vec<AgentKind>,
    #[serde(default)]
    pub session_groups: Vec<SessionGroup>,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub threads: Vec<ThreadSummary>,
    #[serde(default)]
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HostSidebarCacheStore
{
    #[serde(default)]
    pub hosts: HashMap<HostId, CachedHostSidebarSnapshot>,
}

impl HostSidebarCacheStore
{
    pub fn default_path() -> PathBuf
    {
        dirs::cache_dir()
            .or_else(dirs::config_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("akmux")
            .join("host-sidebar-cache.json")
    }

    pub fn load_from(path: &Path) -> Self
    {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()>
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        std::fs::write(path, bytes)
    }
}

pub(crate) fn synthesize_connecting_host_info(host_id: &str, cached: Option<&CachedHostSidebarSnapshot>) -> Option<HostInfo>
{
    if let Some(snap) = cached {
        let mut info = snap.host_info.clone();
        info.host_id = host_id.to_owned();
        info.status = HostStatus::Connecting;
        return Some(info);
    }
    if let Some(distro) = host_id.strip_prefix("wsl:").filter(|d| !d.trim().is_empty()) {
        return Some(HostInfo {
            host_id: host_id.to_owned(),
            display_name: format!("WSL · {distro}"),
            kind: HostKind::Wsl,
            status: HostStatus::Connecting,
            transport: TransportMode::WslBridge,
            os: "linux".into(),
            arch: String::new(),
            home_dir: String::new(),
            general_root_dir: String::new(),
            daemon_version: String::new(),
            protocol_version: PROTOCOL_VERSION,
            distribution: Some(distro.to_owned()),
            latency_ms: None,
            status_reason: None,
            enabled_agents: Vec::new(),
            registered_agents: Vec::new(),
        });
    }
    if let Some(target) = host_id.strip_prefix("ssh:").filter(|t| !t.trim().is_empty()) {
        return Some(HostInfo {
            host_id: host_id.to_owned(),
            display_name: target.to_owned(),
            kind: HostKind::Remote,
            status: HostStatus::Connecting,
            transport: TransportMode::SshTunnel,
            os: "linux".into(),
            arch: String::new(),
            home_dir: String::new(),
            general_root_dir: String::new(),
            daemon_version: String::new(),
            protocol_version: PROTOCOL_VERSION,
            distribution: None,
            latency_ms: None,
            status_reason: None,
            enabled_agents: Vec::new(),
            registered_agents: Vec::new(),
        });
    }
    None
}

impl WorkspaceState
{
    /// Hydrates cached sidebar items and connecting placeholders immediately on startup (`#32`).
    pub(in crate::state) fn hydrate_startup_host_cache(&mut self, local_host_id: &str)
    {
        // Pre-register Connecting placeholders for auto-reconnecting saved SSH & WSL hosts.
        for ssh in &self.preferences.saved_ssh_hosts {
            let hid = format!("ssh:{}", ssh.target.trim());
            if !self.hosts.iter().any(|h| h.host_id == hid) {
                if let Some(info) = synthesize_connecting_host_info(&hid, self.host_sidebar_cache.hosts.get(&hid)) {
                    self.hosts.push(info);
                }
            }
        }
        if cfg!(windows) || cfg!(test) {
            for distro in &self.preferences.enabled_wsl_distros {
                let hid = crate::client::wsl_host_id_for_distro(distro);
                if !self.hosts.iter().any(|h| h.host_id == hid) {
                    if let Some(info) = synthesize_connecting_host_info(&hid, self.host_sidebar_cache.hosts.get(&hid)) {
                        self.hosts.push(info);
                    }
                }
            }
        }

        // If the last active host is an auto-reconnecting WSL or saved SSH host, activate its
        // cached placeholder immediately so the sidebar never flashes Local Host while connecting.
        if let Some(target_hid) = self.pending_restore_host_id.clone() {
            let is_auto_wsl = target_hid.starts_with("wsl:") && (cfg!(windows) || cfg!(test));
            let is_auto_ssh = target_hid
                .strip_prefix("ssh:")
                .is_some_and(|t| self.preferences.saved_ssh_hosts.iter().any(|s| s.target == t));
            if is_auto_wsl || is_auto_ssh {
                if !self.hosts.iter().any(|h| h.host_id == target_hid) {
                    if let Some(info) = synthesize_connecting_host_info(&target_hid, self.host_sidebar_cache.hosts.get(&target_hid)) {
                        self.hosts.push(info);
                    }
                }
                self.active_host_id = target_hid.clone();
                self.settings_provider_host_id = target_hid.clone();
                self.skills_host_id = target_hid.clone();
                self.host_loading = true;
                self.apply_cached_sidebar_for_host(&target_hid);
                return;
            }
        }

        // Otherwise pre-populate local host's last sidebar snapshot to eliminate blank-sidebar flash.
        self.apply_cached_sidebar_for_host(local_host_id);
    }

    pub(in crate::state) fn apply_cached_sidebar_for_host(&mut self, host_id: &str) -> bool
    {
        let Some(cached) = self.host_sidebar_cache.hosts.get(host_id).cloned() else {
            return false;
        };
        if !cached.enabled_agents.is_empty() {
            self.enabled_agents = cached.enabled_agents;
        }
        self.session_groups = cached.session_groups;
        self.projects = cached.projects;
        self.threads = cached.threads;
        self.active_host_from_cache = true;
        true
    }

    pub(in crate::state) fn save_active_host_sidebar_cache(&mut self)
    {
        let Some(host_info) = self.active_host_info().cloned() else {
            return;
        };
        if !self.clients.contains_key(&self.active_host_id) {
            return;
        }
        let snap = CachedHostSidebarSnapshot {
            host_info,
            enabled_agents: self.enabled_agents.clone(),
            session_groups: self.session_groups.clone(),
            projects: self.projects.clone(),
            threads: self.threads.clone(),
            updated_at_ms: chrono::Utc::now().timestamp_millis(),
        };
        self.host_sidebar_cache.hosts.insert(self.active_host_id.clone(), snap);
        if let Some(path) = &self.host_cache_path {
            let _ = self.host_sidebar_cache.save_to(path);
        }
    }

    pub(in crate::state) fn remove_host_sidebar_cache(&mut self, host_id: &str)
    {
        if self.host_sidebar_cache.hosts.remove(host_id).is_some() {
            if let Some(path) = &self.host_cache_path {
                let _ = self.host_sidebar_cache.save_to(path);
            }
        }
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn host_sidebar_cache_roundtrip_and_connecting_placeholder()
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("host-sidebar-cache.json");

        let info = synthesize_connecting_host_info("wsl:Ubuntu", None).expect("wsl placeholder");
        assert_eq!(info.kind, HostKind::Wsl);
        assert_eq!(info.status, HostStatus::Connecting);
        assert_eq!(info.distribution.as_deref(), Some("Ubuntu"));

        let mut store = HostSidebarCacheStore::default();
        store.hosts.insert(
            "wsl:Ubuntu".into(),
            CachedHostSidebarSnapshot {
                host_info: HostInfo {
                    status: HostStatus::Online,
                    ..info
                },
                enabled_agents: vec![AgentKind::Codex],
                session_groups: Vec::new(),
                projects: Vec::new(),
                threads: Vec::new(),
                updated_at_ms: 1_700_000_000_000,
            },
        );
        store.save_to(&path).expect("save cache");
        let loaded = HostSidebarCacheStore::load_from(&path);
        let snap = loaded.hosts.get("wsl:Ubuntu").expect("loaded wsl snap");
        assert_eq!(snap.enabled_agents, vec![AgentKind::Codex]);
        let ph = synthesize_connecting_host_info("wsl:Ubuntu", Some(snap)).expect("cached placeholder");
        assert_eq!(ph.status, HostStatus::Connecting);
        assert_eq!(ph.display_name, "WSL · Ubuntu");
    }
}
