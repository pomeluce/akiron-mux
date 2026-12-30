//! DaemonEngine initialization, test harness constructors, and persisted settings bootstrap.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;

use super::{map_storage_err, DaemonConfig, DaemonEngine, SETTINGS_KEY_ENABLED_AGENTS, SETTINGS_KEY_HOST_WORKSPACE};
use crate::agents::AgentRegistry;
use crate::attachments::AttachmentStore;
use crate::browser::BrowserManager;
use crate::drivers::{AgentDriver, EventLog};
use crate::e2ee::{load_or_create_host_keypair, ActiveSessionRegistry, PairingManager, PushNotifier};
use crate::history::{NativeHistoryRoots, NativeHistoryScanner};
use crate::providers::ProviderManager;
use crate::scheduler::{Clock, SchedulerRuntime, SystemClock};
use crate::skills::{SkillManager, SkillRoots};
use crate::storage::{normalize_path, DaemonStorage};
use crate::terminal::HostTerminalManager;
use crate::turn_undo::TurnUndoStore;
use crate::worktree::GitWorktreeManager;

impl DaemonEngine
{
    pub fn open(cfg: DaemonConfig) -> Result<Arc<Self>, RpcError>
    {
        let _ = std::fs::create_dir_all(&cfg.data_dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&cfg.data_dir, std::fs::Permissions::from_mode(0o700));
        }
        let host_keypair = load_or_create_host_keypair(&cfg.data_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("host keypair init failed: {e}")))?;
        let effective_host_id = if cfg.host_id == "local" {
            let fp: String = host_keypair.public_key_b64url().chars().take(12).collect();
            format!("host-{fp}")
        } else {
            cfg.host_id.clone()
        };

        let storage = DaemonStorage::open(&cfg.data_dir.join("akmuxd.db")).map_err(map_storage_err)?;
        let _ = storage.prune_empty_unstarted_threads();
        let attachments = AttachmentStore::new(cfg.data_dir.join("attachments"));
        let provider_runtime_dir = cfg.data_dir.join("provider-store");
        let (providers, provider_init_error) =
            match ProviderManager::open_for_host_with_storage(effective_host_id.clone(), provider_runtime_dir.clone(), storage.clone(), cfg.use_host_vault) {
                Ok(pm) => (Some(Arc::new(pm)), None),
                Err(err) => {
                    let msg = format!("failed to open provider store at {}: {}", provider_runtime_dir.display(), err.message);
                    eprintln!("akmuxd: {msg}");
                    (None, Some(msg))
                }
            };
        let general_root = normalize_path(&cfg.general_root_dir.to_string_lossy());
        let _ = storage.reclassify_discovered_and_orphaned_threads(&general_root);
        let scanner = NativeHistoryScanner::new(effective_host_id.clone(), general_root.clone(), cfg.history_roots.clone());

        let home_pb = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let agents = Arc::new(AgentRegistry::default_for_host(home_pb.clone(), cfg.history_roots));

        let skills = Arc::new(SkillManager::new(SkillRoots::for_home(&home_pb)));
        let worktrees = GitWorktreeManager::default_for_home(&home_pb);
        let turn_undo = TurnUndoStore::new(cfg.data_dir.join("turn-snapshots"));
        let browser = BrowserManager::new(cfg.data_dir.join("browser-profiles"));
        let home = home_pb.to_string_lossy().into_owned();

        let initial_enabled = load_or_detect_enabled_agents(&storage, &agents);
        let mut initial_ws_settings = load_host_workspace_settings(&storage, &general_root, &home_pb);
        if initial_ws_settings.general_root_dir.is_empty() {
            initial_ws_settings.general_root_dir = general_root.clone();
        }
        let push = Arc::new(PushNotifier::default());
        if let Some(url) = initial_ws_settings.push_bridge_url.clone().filter(|s| !s.trim().is_empty()) {
            push.set_http_bridge(url);
        }
        browser.apply_settings(&initial_ws_settings);
        if let Ok(exts) = storage.list_browser_extensions() {
            let mut dirs: Vec<PathBuf> = exts.into_iter().filter(|e| e.enabled).map(|e| PathBuf::from(e.path)).filter(|p| p.is_dir()).collect();
            for raw in &initial_ws_settings.browser_extensions_dirs {
                let pb = PathBuf::from(raw);
                if pb.is_dir() && !dirs.contains(&pb) {
                    dirs.push(pb);
                }
            }
            browser.sync_extension_dirs(dirs);
        }
        worktrees.apply_settings(&initial_ws_settings);

        let host_info = HostInfo {
            host_id: effective_host_id.clone(),
            display_name: cfg.display_name,
            kind: cfg.kind,
            status: HostStatus::Online,
            transport: TransportMode::LocalIpc,
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            home_dir: home,
            general_root_dir: general_root,
            daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol_version: PROTOCOL_VERSION,
            distribution: std::env::var("WSL_DISTRO_NAME").ok(),
            latency_ms: Some(0),
            status_reason: None,
            enabled_agents: initial_enabled.iter().copied().collect(),
            registered_agents: agents.descriptors(),
        };

        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        let events = EventLog::new(effective_host_id, 2048);
        let terminals = HostTerminalManager::new(events.clone());

        let engine = Arc::new(Self {
            host_info,
            home_dir: home_pb,
            storage,
            attachments,
            providers,
            provider_init_error,
            scanner,
            skills,
            enabled_agents: Arc::new(Mutex::new(initial_enabled.clone())),
            workspace_settings: Arc::new(Mutex::new(initial_ws_settings)),
            agents,
            worktrees,
            turn_undo,
            browser,
            clock: Arc::new(SystemClock),
            scheduler: Arc::new(Mutex::new(SchedulerRuntime::default())),
            thread_mcp_policies: Arc::new(Mutex::new(HashMap::new())),
            active_mcp_servers: Arc::new(Mutex::new(HashMap::new())),
            live_threads: Arc::new(Mutex::new(HashMap::new())),
            externally_locked_threads: Arc::new(Mutex::new(HashMap::new())),
            watched_thread: Arc::new(Mutex::new(None)),
            watched_workspace: Arc::new(Mutex::new(None)),
            quota_cache: Arc::new(crate::providers::OfficialQuotaCache::default()),
            terminals,
            events,
            host_keypair,
            pairing: Arc::new(PairingManager::new()),
            e2ee_sessions: Arc::new(ActiveSessionRegistry::new()),
            push,
            direct_endpoints: Arc::new(Mutex::new(Vec::new())),
            shutdown_tx,
        });
        Ok(engine)
    }

    /// Launches non-blocking post-bind background tasks (incremental native history scan,
    /// Antigravity model catalog warmup, and live external CLI lock/transcript watcher) (`#1`, `#7`).
    pub fn spawn_background_startup_tasks(self: &Arc<Self>)
    {
        self.spawn_native_sync_watcher();
        let eng = self.clone();
        tokio::spawn(async move {
            let enabled = eng.enabled_agents.lock().map(|g| g.clone()).unwrap_or_default();
            let enabled_for_scan = enabled.clone();
            let scanner = eng.scanner.clone();
            let storage = eng.storage.clone();
            if let Ok(Ok(report)) = tokio::task::spawn_blocking(move || scanner.scan_for_agents(&storage, &enabled_for_scan)).await {
                if report.threads_upserted > 0 {
                    if let Ok(threads) = eng.list_enabled_threads(false) {
                        eng.events.publish(RpcEvent::ThreadsSnapshotReplaced { threads });
                    }
                }
            }
            let agents = eng.agents.clone();
            let _ = tokio::task::spawn_blocking(move || {
                agents.warm_enabled_caches(&enabled);
            })
            .await;
        });
    }

    pub fn with_drivers_for_test(
        host_id: impl Into<HostId>,
        general_root: PathBuf,
        history_roots: NativeHistoryRoots,
        providers: Option<Arc<ProviderManager>>,
        drivers: HashMap<AgentKind, Arc<dyn AgentDriver>>,
    ) -> Arc<Self>
    {
        Self::with_test_harness(host_id, general_root, history_roots, providers, drivers, Arc::new(SystemClock))
    }

    pub fn with_test_harness(
        host_id: impl Into<HostId>,
        general_root: PathBuf,
        history_roots: NativeHistoryRoots,
        providers: Option<Arc<ProviderManager>>,
        drivers: HashMap<AgentKind, Arc<dyn AgentDriver>>,
        clock: Arc<dyn Clock>,
    ) -> Arc<Self>
    {
        let host_id = host_id.into();
        let _ = std::fs::create_dir_all(&general_root);
        let general_norm = normalize_path(&general_root.to_string_lossy());
        let storage = DaemonStorage::open_in_memory().expect("in-memory sqlite");
        let attachments = AttachmentStore::new(general_root.join(".attachments"));
        let skills = Arc::new(SkillManager::new(SkillRoots {
            shared_global: general_root.join(".agents/skills"),
            codex_home: history_roots.codex_home.clone(),
            agy_home: history_roots.agy_home.clone(),
            pi_home: history_roots.pi_home.clone(),
        }));
        let scanner = NativeHistoryScanner::new(host_id.clone(), general_norm.clone(), history_roots.clone());
        let agents = Arc::new(AgentRegistry::with_driver_overrides(general_root.clone(), history_roots, drivers));
        let worktrees = GitWorktreeManager::new(general_root.join(".worktrees"));
        let turn_undo = TurnUndoStore::new(general_root.join(".turn-snapshots"));
        let browser = BrowserManager::new(general_root.join(".browser-profiles"));
        let initial_enabled: BTreeSet<AgentKind> = AgentKind::ALL.into_iter().collect();

        let host_info = HostInfo {
            host_id: host_id.clone(),
            display_name: "Test Host".into(),
            kind: HostKind::Local,
            status: HostStatus::Online,
            transport: TransportMode::LocalIpc,
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            home_dir: general_norm.clone(),
            general_root_dir: general_norm.clone(),
            daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol_version: PROTOCOL_VERSION,
            distribution: None,
            latency_ms: Some(0),
            status_reason: None,
            enabled_agents: initial_enabled.iter().copied().collect(),
            registered_agents: agents.descriptors(),
        };

        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        let events = EventLog::new(host_id, 256);
        let terminals = HostTerminalManager::new(events.clone());

        Arc::new(Self {
            host_info,
            home_dir: general_root,
            storage,
            attachments,
            providers,
            provider_init_error: None,
            scanner,
            skills,
            enabled_agents: Arc::new(Mutex::new(initial_enabled)),
            workspace_settings: Arc::new(Mutex::new(HostWorkspaceSettings {
                general_root_dir: general_norm,
                ..Default::default()
            })),
            agents,
            worktrees,
            turn_undo,
            browser,
            clock,
            scheduler: Arc::new(Mutex::new(SchedulerRuntime::default())),
            thread_mcp_policies: Arc::new(Mutex::new(HashMap::new())),
            active_mcp_servers: Arc::new(Mutex::new(HashMap::new())),
            live_threads: Arc::new(Mutex::new(HashMap::new())),
            externally_locked_threads: Arc::new(Mutex::new(HashMap::new())),
            watched_thread: Arc::new(Mutex::new(None)),
            watched_workspace: Arc::new(Mutex::new(None)),
            quota_cache: Arc::new(crate::providers::OfficialQuotaCache::default()),
            terminals,
            events,
            host_keypair: StaticKeypair::generate().expect("test host keypair"),
            pairing: Arc::new(PairingManager::new()),
            e2ee_sessions: Arc::new(ActiveSessionRegistry::new()),
            push: Arc::new(PushNotifier::default()),
            direct_endpoints: Arc::new(Mutex::new(Vec::new())),
            shutdown_tx,
        })
    }
}

fn load_or_detect_enabled_agents(storage: &DaemonStorage, agents: &AgentRegistry) -> BTreeSet<AgentKind>
{
    if let Ok(Some(raw)) = storage.get_setting_json(SETTINGS_KEY_ENABLED_AGENTS) {
        if let Ok(list) = serde_json::from_str::<Vec<AgentKind>>(&raw) {
            return list.into_iter().collect();
        }
    }
    // First run on this Host: auto-enable only registered Agents whose CLI executable is on PATH.
    agents.detect_installed_agents()
}

fn load_host_workspace_settings(storage: &DaemonStorage, default_general_root: &str, home_dir: &std::path::Path) -> HostWorkspaceSettings
{
    let legacy_home_dir = normalize_path(&home_dir.join("akmux-sessions").to_string_lossy());
    if let Ok(Some(raw)) = storage.get_setting_json(SETTINGS_KEY_HOST_WORKSPACE) {
        if let Ok(mut parsed) = serde_json::from_str::<HostWorkspaceSettings>(&raw) {
            let norm = normalize_path(&parsed.general_root_dir);
            if norm.is_empty() || (norm == legacy_home_dir && !std::path::Path::new(&norm).exists()) {
                parsed.general_root_dir = default_general_root.to_owned();
                if let Ok(updated) = serde_json::to_string(&parsed) {
                    let _ = storage.set_setting_json(SETTINGS_KEY_HOST_WORKSPACE, &updated);
                }
            }
            return parsed;
        }
    }
    HostWorkspaceSettings {
        general_root_dir: default_general_root.to_owned(),
        ..Default::default()
    }
}
