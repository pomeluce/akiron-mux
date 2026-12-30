//! Deep `DaemonEngine` coordinating storage, Agent drivers, Turn Queue,
//! Native History scanning, Attachment Staging, Provider Config RPCs,
//! Worktrees, Built-in Browser, MCP servers, and Scheduled Tasks.

mod bootstrap;
mod rpc;
mod state;
mod turns;
mod watch;
mod workspace_rpc;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;

use crate::agents::AgentRegistry;
use crate::attachments::AttachmentStore;
use crate::browser::{BrowserError, BrowserManager};
use crate::drivers::{AttentionTracker, DriverSession, EventLog, ThreadTurnQueue};
use crate::e2ee::{ActiveSessionRegistry, PairingManager, PushNotifier};
use crate::history::{NativeHistoryRoots, NativeHistoryScanner};
use crate::mcp::LocalMcpHttpServer;
use crate::providers::ProviderManager;
use crate::scheduler::{Clock, SchedulerRuntime};
use crate::skills::SkillManager;
use crate::storage::{DaemonStorage, StorageError};
use crate::terminal::HostTerminalManager;
use crate::turn_undo::{PreTurnSnapshot, TurnUndoStore};
use crate::worktree::{GitWorktreeManager, WorktreeError};

pub(crate) const SETTINGS_KEY_ENABLED_AGENTS: &str = "enabled_agents";
pub(crate) const SETTINGS_KEY_HOST_WORKSPACE: &str = "host_workspace_settings";

/// Identity of the caller invoking an RPC on `DaemonEngine`.
/// Local IPC / WSL / SSH sessions run as `Local`; E2EE WebSocket sessions are bound
/// to their cryptographically authenticated `device_id` so push-token RPCs cannot spoof other devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RpcCallerContext
{
    Local,
    RemoteDevice
    {
        device_id: String,
    },
}

pub struct DaemonConfig
{
    pub host_id: HostId,
    pub display_name: String,
    pub kind: HostKind,
    pub data_dir: PathBuf,
    pub config_dir: PathBuf,
    pub general_root_dir: PathBuf,
    pub history_roots: NativeHistoryRoots,
    pub use_host_vault: bool,
}

impl DaemonConfig
{
    pub fn default_local() -> Self
    {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let data_dir = dirs::data_local_dir().unwrap_or_else(|| home.join(".local/share")).join("akmux");
        let config_dir = dirs::config_dir().unwrap_or_else(|| home.join(".config")).join("akmux");
        // Follow XDG / OS standard app data directory instead of creating a visible folder in `$HOME`.
        let general_root_dir = data_dir.join("sessions");
        let host_name = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Local".into());
        Self {
            host_id: "local".into(),
            display_name: host_name,
            kind: HostKind::Local,
            data_dir,
            config_dir,
            general_root_dir,
            history_roots: NativeHistoryRoots::for_home(&home),
            use_host_vault: detect_use_host_vault(),
        }
    }
}

/// Decides whether `akmuxd` should use the built-in AES-256-GCM Host Vault instead of the OS
/// keyring. Explicit `AKMUX_HOST_VAULT` / `AKMUX_VAULT_KEY_FILE` override auto-detection; on
/// Linux, WSL (even with systemd/WSLg setting `DBUS_SESSION_BUS_ADDRESS`) and headless sessions
/// without a graphical Secret Service automatically fall back to Host Vault.
pub(crate) fn detect_use_host_vault() -> bool
{
    if let Ok(raw) = std::env::var("AKMUX_HOST_VAULT") {
        let trimmed = raw.trim();
        if matches!(trimmed, "1" | "true" | "TRUE" | "yes" | "YES" | "on" | "ON") {
            return true;
        }
        if matches!(trimmed, "0" | "false" | "FALSE" | "no" | "NO" | "off" | "OFF") {
            return false;
        }
    }
    if std::env::var("AKMUX_VAULT_KEY_FILE").ok().is_some_and(|v| !v.trim().is_empty()) {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if is_wsl_linux_environment() {
            return true;
        }
        let has_dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().is_some_and(|v| !v.trim().is_empty());
        let has_gui = std::env::var("DISPLAY").ok().is_some_and(|v| !v.trim().is_empty()) || std::env::var("WAYLAND_DISPLAY").ok().is_some_and(|v| !v.trim().is_empty());
        !has_dbus || !has_gui
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn is_wsl_linux_environment() -> bool
{
    if std::env::var("WSL_DISTRO_NAME").ok().is_some_and(|v| !v.trim().is_empty()) || std::env::var("WSL_INTEROP").ok().is_some_and(|v| !v.trim().is_empty()) {
        return true;
    }
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            lower.contains("microsoft") || lower.contains("wsl")
        })
        .unwrap_or(false)
}

#[derive(Default)]
pub(crate) struct LiveThreadState
{
    pub(crate) session: Option<Arc<dyn DriverSession>>,
    pub(crate) active_branch_id: Option<String>,
    pub(crate) queue: ThreadTurnQueue,
    pub(crate) attention: AttentionTracker,
    pub(crate) active_turn: Option<Turn>,
    pub(crate) pre_turn_snapshot: Option<PreTurnSnapshot>,
    pub(crate) last_context_usage: Option<ThreadContextUsage>,
    /// Set when a Pi session toggles between Plan (read-only tools) and Read-Write while a turn is running.
    pub(crate) restart_session_after_turn: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ThreadMcpPolicy
{
    pub workspace_inspection: Option<WorkspaceInspectionScope>,
    pub enable_browser_mcp: bool,
    pub unattended_policy: Option<UnattendedPolicy>,
}

pub struct DaemonEngine
{
    pub(crate) host_info: HostInfo,
    pub(crate) home_dir: PathBuf,
    pub(crate) storage: DaemonStorage,
    pub(crate) attachments: AttachmentStore,
    pub(crate) providers: Option<Arc<ProviderManager>>,
    pub(crate) provider_init_error: Option<String>,
    pub(crate) scanner: NativeHistoryScanner,
    pub(crate) skills: Arc<SkillManager>,
    pub(crate) enabled_agents: Arc<Mutex<BTreeSet<AgentKind>>>,
    pub(crate) workspace_settings: Arc<Mutex<HostWorkspaceSettings>>,
    pub(crate) agents: Arc<AgentRegistry>,
    pub(crate) worktrees: GitWorktreeManager,
    pub(crate) turn_undo: TurnUndoStore,
    pub(crate) browser: BrowserManager,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) scheduler: Arc<Mutex<SchedulerRuntime>>,
    pub(crate) thread_mcp_policies: Arc<Mutex<HashMap<ThreadId, ThreadMcpPolicy>>>,
    pub(crate) active_mcp_servers: Arc<Mutex<HashMap<ThreadId, Vec<LocalMcpHttpServer>>>>,
    pub(crate) live_threads: Arc<Mutex<HashMap<ThreadId, LiveThreadState>>>,
    pub(crate) externally_locked_threads: Arc<Mutex<HashMap<ThreadId, String>>>,
    pub(crate) watched_thread: Arc<Mutex<Option<watch::WatchedThreadState>>>,
    pub(crate) watched_workspace: Arc<Mutex<Option<watch::WatchedWorkspaceState>>>,
    pub(crate) quota_cache: Arc<crate::providers::OfficialQuotaCache>,
    pub(crate) terminals: HostTerminalManager,
    pub(crate) events: EventLog,
    pub(crate) host_keypair: StaticKeypair,
    pub(crate) pairing: Arc<PairingManager>,
    pub(crate) e2ee_sessions: Arc<ActiveSessionRegistry>,
    pub(crate) push: Arc<PushNotifier>,
    pub(crate) direct_endpoints: Arc<Mutex<Vec<String>>>,
    pub(crate) shutdown_tx: tokio::sync::watch::Sender<bool>,
}

impl DaemonEngine
{
    pub fn request_shutdown(&self)
    {
        self.terminals.close_all();
        self.browser.close_all_sessions();
        self.cleanup_all_mcp_servers();
        let sessions = self.drain_live_sessions();
        if !sessions.is_empty() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    for sess in sessions {
                        let _ = sess.close().await;
                    }
                });
            }
        }
        let _ = self.shutdown_tx.send(true);
    }

    /// Gracefully shuts down all live agent CLI sessions, MCP servers, terminals, and browser
    /// sessions before stopping the daemon loop (`L1`).
    pub async fn shutdown_gracefully(&self)
    {
        self.terminals.close_all();
        self.browser.close_all_sessions();
        self.cleanup_all_mcp_servers();
        for sess in self.drain_live_sessions() {
            let _ = sess.close().await;
        }
        let _ = self.shutdown_tx.send(true);
    }

    fn drain_live_sessions(&self) -> Vec<Arc<dyn DriverSession>>
    {
        self.live_threads
            .lock()
            .ok()
            .map(|mut map| map.drain().filter_map(|(_, st)| st.session).collect())
            .unwrap_or_default()
    }

    pub fn subscribe_shutdown(&self) -> tokio::sync::watch::Receiver<bool>
    {
        self.shutdown_tx.subscribe()
    }

    pub fn host_keypair(&self) -> &StaticKeypair
    {
        &self.host_keypair
    }

    pub fn pairing(&self) -> &Arc<PairingManager>
    {
        &self.pairing
    }

    pub fn e2ee_sessions(&self) -> &Arc<ActiveSessionRegistry>
    {
        &self.e2ee_sessions
    }

    pub fn push_notifier(&self) -> &Arc<PushNotifier>
    {
        &self.push
    }

    pub fn set_direct_endpoints(&self, endpoints: Vec<String>)
    {
        if let Ok(mut guard) = self.direct_endpoints.lock() {
            *guard = endpoints;
        }
    }

    pub fn direct_endpoints(&self) -> Vec<String>
    {
        self.direct_endpoints.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn storage(&self) -> &DaemonStorage
    {
        &self.storage
    }

    pub fn events(&self) -> &EventLog
    {
        &self.events
    }

    pub fn host_info(&self) -> HostInfo
    {
        let mut info = self.host_info.clone();
        info.enabled_agents = self.enabled_agents_vec();
        info.registered_agents = self.agents.descriptors();
        if let Ok(ws) = self.workspace_settings.lock() {
            if !ws.general_root_dir.is_empty() {
                info.general_root_dir = ws.general_root_dir.clone();
            }
        }
        info
    }

    pub fn enabled_agents_set(&self) -> BTreeSet<AgentKind>
    {
        self.enabled_agents.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn enabled_agents_vec(&self) -> Vec<AgentKind>
    {
        self.enabled_agents_set().into_iter().collect()
    }

    pub fn is_agent_enabled(&self, agent: AgentKind) -> bool
    {
        self.enabled_agents.lock().is_ok_and(|g| g.contains(&agent))
    }

    /// Single enforcement guard for the Orca/Paseo Enabled Agents gate (`ST-PROV-04`, `H2`).
    pub fn require_agent_enabled(&self, agent: AgentKind) -> Result<(), RpcError>
    {
        if self.is_agent_enabled(agent) {
            Ok(())
        } else {
            Err(RpcError::new(
                RpcErrorCode::Unsupported,
                format!("{} is disabled in Settings; enable it under Settings → Models & Providers", agent.display_name()),
            ))
        }
    }

    pub fn worktrees(&self) -> &GitWorktreeManager
    {
        &self.worktrees
    }

    pub fn browser(&self) -> &BrowserManager
    {
        &self.browser
    }
}

pub(crate) fn map_storage_err(err: StorageError) -> RpcError
{
    match err {
        StorageError::NotFound(m) => RpcError::new(RpcErrorCode::NotFound, m),
        StorageError::Invalid(m) => RpcError::new(RpcErrorCode::InvalidRequest, m),
        other => RpcError::new(RpcErrorCode::Internal, other.to_string()),
    }
}

pub(crate) fn map_worktree_err(err: WorktreeError) -> RpcError
{
    match err {
        WorktreeError::DirtyWorktree => RpcError::new(RpcErrorCode::Conflict, err.to_string()),
        WorktreeError::MergeConflict { .. } => RpcError::new(RpcErrorCode::Conflict, err.to_string()),
        WorktreeError::SetupHookTimeout(_) => RpcError::new(RpcErrorCode::Timeout, err.to_string()),
        WorktreeError::Invalid(m) => RpcError::new(RpcErrorCode::InvalidRequest, m),
        other => RpcError::new(RpcErrorCode::Internal, other.to_string()),
    }
}

pub(crate) fn map_browser_err(err: BrowserError) -> RpcError
{
    match err {
        BrowserError::SessionNotFound(m) => RpcError::new(RpcErrorCode::NotFound, m),
        BrowserError::RuntimeDisabled => RpcError::new(RpcErrorCode::Unsupported, err.to_string()).with_diagnostic(DiagnosticCode::BrowserRuntimeDisabled),
        BrowserError::CapacityExceeded(_) | BrowserError::HumanTakeoverActive => RpcError::new(RpcErrorCode::Conflict, err.to_string()),
        BrowserError::OriginBlocked(_) | BrowserError::EvalNotAuthorized => RpcError::new(RpcErrorCode::Unauthorized, err.to_string()),
        BrowserError::Invalid(m) => RpcError::new(RpcErrorCode::InvalidRequest, m),
        other => RpcError::new(RpcErrorCode::Internal, other.to_string()),
    }
}

pub(crate) fn map_join_err(err: tokio::task::JoinError) -> RpcError
{
    RpcError::new(RpcErrorCode::Internal, format!("blocking task failed: {err}"))
}
