//! Pure, headless-testable Desktop Client state projections & controllers.
//!
//! Split by responsibility:
//! - `mod.rs`: `WorkspaceState` struct, constructors, and public re-exports
//! - `types.rs`: UI enums, drafts, sidebar projection types, and layout constants
//! - `identity.rs`: persistent & in-memory X25519 device identity stores
//! - `nav.rs`: floating toasts, preference persistence, and shell/settings navigation
//! - `projection.rs`: sidebar grouping projections & quick search
//! - `hosts.rs`: multi-host switching, SSH/E2EE pairing, QR matrix, authorized devices
//! - `threads/`: threads, session groups, projects, composer drafts, slash/model catalogs
//! - `inspector/`: right-sidebar tabs, side chat, file explorer, git diff, browser, terminal, schedules
//! - `settings/`: enabled agents gate, marketplaces/plugins/skills/MCP, providers/vault, host settings
//! - `events.rs`: live event polling & incremental `RpcEventEnvelope` merging

mod events;
mod host_cache;
mod hosts;
mod identity;
mod inspector;
mod nav;
mod projection;
mod settings;
mod startup_snapshot;
#[cfg(test)]
mod tests;
mod thread_slot;
mod threads;
mod types;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use crate::client::HostClient;
use crate::i18n::Language;
use crate::preferences::DesktopPreferences;
use crate::theme::ThemeMode;

pub use host_cache::{CachedHostSidebarSnapshot, HostSidebarCacheStore};
pub use hosts::encode_qr_matrix;
pub use identity::*;
pub use startup_snapshot::{fetch_startup_deferred_snapshot, fetch_startup_sidebar_snapshot, StartupDeferredSnapshot, StartupSidebarSnapshot};
pub use threads::{format_attachment_size, MAX_COMPOSER_ATTACHMENT_BYTES};
pub use types::*;

/// Delegates to unified bilingual user-facing error formatter (`#4`).
pub(crate) fn format_concise_rpc_error(err: &RpcError, lang: Language) -> String
{
    crate::i18n::format_user_error(err, lang)
}

pub struct WorkspaceState
{
    pub hosts: Vec<HostInfo>,
    pub active_host_id: HostId,
    pub clients: HashMap<HostId, Arc<dyn HostClient>>,
    pub wsl_distros: Vec<crate::client::WslDistroInfo>,
    pub wsl_discovery_loading: bool,
    pub wsl_connecting_distros: HashSet<String>,
    pub ssh_connecting_targets: HashSet<String>,
    pub host_sidebar_cache: HostSidebarCacheStore,
    pub host_cache_path: Option<PathBuf>,
    pub host_loading: bool,
    pub active_host_from_cache: bool,

    pub enabled_agents: Vec<AgentKind>,
    pub session_groups: Vec<SessionGroup>,
    pub projects: Vec<Project>,
    pub threads: Vec<ThreadSummary>,
    pub archived_threads: Vec<ThreadSummary>,
    pub archived_agent_filter: Option<AgentKind>,
    pub active_thread: Option<Thread>,
    pub new_thread_draft: NewThreadDraft,
    pub drafts: HashMap<ThreadId, ComposerDraft>,
    /// Preserves raw composer text + mention chips for locally queued turns so recalling them
    /// restores the exact user-typed prompt rather than expanded context preambles.
    pub queued_draft_overrides: HashMap<TurnId, (String, Vec<crate::composer_triggers::ComposerMentionChip>)>,

    // Shell & navigation state (`SH-02`, `SB-01`~`SB-16`)
    pub shell_mode: ShellMode,
    pub sidebar_collapsed: bool,
    pub session_sort: SessionSortMode,
    pub project_sort: ProjectSortMode,
    pub sidebar_order: SidebarOrderState,
    pub official_quota: OfficialQuotaState,
    pub discovered_expanded: bool,
    /// Project IDs explicitly expanded in the left sidebar (empty on first launch => all collapsed, persisted across restarts).
    pub expanded_projects: HashSet<ProjectId>,
    /// Projects expanded past the default 5-thread cap in the left sidebar (`#22`).
    pub expanded_projects_all: HashSet<ProjectId>,
    pub expanded_discovered_groups: HashSet<String>,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub inspector_width_px: f32,
    pub files_tree_width_px: f32,
    pub right_tabs: Vec<RightSidebarTab>,
    pub active_right_tab_id: Option<String>,
    pub(in crate::state) next_right_tab_seq: u64,
    /// Per-thread right-sidebar snapshots so each conversation owns its own sidebar state.
    pub(in crate::state) thread_sidebar_states: HashMap<ThreadId, inspector::ThreadSidebarSnapshot>,
    /// Deferred startup host ID to auto-activate once that saved Host connects (cancelled on manual switch).
    pub(in crate::state) pending_restore_host_id: Option<HostId>,

    // Built-in Cross-Host Folder/File Picker state (`#8`, `#12`, `#17`)
    pub folder_browser_path: String,
    pub folder_browser_parent: Option<String>,
    pub folder_browser_entries: Vec<HostDirEntry>,
    pub folder_browser_selected: Option<String>,
    pub folder_browser_include_hidden: bool,
    pub folder_browser_purpose: HostBrowserPurpose,
    pub folder_browser_file_extensions: Vec<String>,

    // Right Sidebar: Side Chat (`2f`) & Host-native Terminals (`#4`, `#10`)
    pub side_chat_thread: Option<Thread>,
    pub side_chat_pending_scroll_to_bottom: bool,
    pub terminal_sessions: HashMap<String, crate::terminal::HostTerminalSession>,
    /// Buffers early `RpcEvent::TerminalOutput` chunks that arrive before async `OpenTerminalSession` registers.
    pub(in crate::state) pending_terminal_outputs: HashMap<String, Vec<String>>,

    // Timeline scroll & ActivityGroup collapse/expand sets (`TL-08`)
    pub expanded_activity_groups: HashSet<String>,
    pub expanded_activity_steps: HashSet<String>,
    pub pending_scroll_to_bottom: bool,
    pub active_timeline_grew: bool,
    pub side_chat_timeline_grew: bool,

    // Composer dynamic catalogs (`CP-03`, `CP-04`, `CP-09`) + fast switching caches (`#11`)
    pub agent_models: HashMap<AgentKind, Vec<AgentModelInfo>>,
    pub agy_model_config: AntigravityGlobalModelConfig,
    pub slash_commands: Vec<SlashCommandInfo>,
    pub slash_commands_cache: HashMap<(AgentKind, Option<String>), Vec<SlashCommandInfo>>,
    pub thread_cache: HashMap<ThreadId, Thread>,
    /// Threads whose unread `Completion` tag was already acknowledged by opening the thread.
    pub acknowledged_completion_threads: HashSet<ThreadId>,
    /// Set by background daemon events when the active non-live thread's external lock or CLI transcript changed.
    pub active_thread_needs_refresh: bool,
    /// Monotonic counter incremented on local thread mutations (`respond_approval`, `send_turn`, etc.)
    /// so in-flight silent background `GetThread` responses never overwrite fresher user actions (`#48`).
    pub active_thread_mutation_gen: u64,

    // Side Chat independent model & permission controls (`#4`, `#5`: defaults inherit from main thread)
    pub side_chat_agent: Option<AgentKind>,
    pub side_chat_model: Option<String>,
    pub side_chat_thinking: Option<String>,
    pub side_chat_permission: Option<ApprovalPermissionMode>,

    // Inspector: Files (`IN-01`~`IN-05`, `#18` expandable tree)
    pub workspace_current_rel: String,
    pub workspace_include_hidden: bool,
    pub workspace_dir_entries: Vec<WorkspaceDirEntry>,
    pub workspace_expanded_dirs: HashSet<String>,
    pub workspace_dir_cache: HashMap<String, Vec<WorkspaceDirEntry>>,
    pub workspace_search_query: String,
    pub workspace_search_hits: Vec<WorkspaceDirEntry>,
    pub workspace_file_preview: Option<WorkspaceFilePreview>,
    /// Marked true when daemon emits `WorkspaceFilesChanged` for active cwd (`#15`).
    pub workspace_files_dirty: bool,
    /// Markdown file viewer toggle in Right Sidebar → Files (`false` = Rendered Preview, `true` = Source, `#5`).
    pub files_markdown_source_mode: bool,

    // Inspector: Diff (`IN-06`~`IN-09`, `#20` full Codex Changes scopes + commit history)
    pub diff_scope: GitDiffScope,
    pub diff_commits: Vec<GitCommitInfo>,
    pub diff_target_turn_id: Option<String>,
    pub diff_patch: String,
    pub diff_files: Vec<GitDiffFileSummary>,
    pub diff_additions: u32,
    pub diff_deletions: u32,
    pub diff_split_mode: bool,
    pub diff_selected_file: Option<String>,

    // Inspector: Browser (`IN-10`~`IN-16`, `2b`)
    pub browser_session: Option<BrowserSessionInfo>,
    pub browser_console_entries: Vec<BrowserConsoleEntry>,
    pub browser_network_errors: Vec<String>,
    pub browser_latest_frame_base64: Option<String>,
    pub browser_proxy_url: Option<String>,
    pub browser_pick_mode: bool,
    pub browser_hovered_element: Option<BrowserElementPick>,
    pub browser_last_picked_element: Option<(BrowserElementPick, std::time::Instant)>,
    pub browser_console_open: bool,
    pub browser_console_filter: BrowserConsoleFilter,
    pub browser_profiles: Vec<BrowserProfileDiskInfo>,
    pub chromium_probe: Option<ChromiumProbeStatus>,
    pub browser_find_open: bool,
    pub browser_find_query: String,
    pub browser_find_active: u32,
    pub browser_find_total: u32,
    pub browser_zoom_pct: u32,
    pub browser_device_toolbar_open: bool,
    pub browser_drawer: BrowserDrawerKind,
    pub browser_downloads: Vec<BrowserDownloadEntry>,
    pub browser_history: Vec<BrowserHistoryEntry>,
    pub browser_extensions: Vec<BrowserExtensionEntry>,
    pub browser_passwords: Vec<BrowserPasswordEntry>,
    pub browser_contacts: Vec<BrowserContactEntry>,
    pub browser_runtime_status: BrowserRuntimeStatus,
    pub(in crate::state) browser_runtime_poll_failures: u8,
    pub browser_settings_subpage: BrowserSettingsSubpage,
    /// Ephemeral in-memory revealed secrets (cleared whenever leaving Settings or Passwords subpage).
    pub revealed_browser_passwords: HashMap<String, String>,

    // Scheduled Tasks (`SB-05`)
    pub scheduled_tasks: Vec<ScheduledTask>,
    pub automation_inbox: Vec<AutomationInboxItem>,

    // Settings Center (`ST-*`)
    pub settings_section: SettingsSection,
    pub settings_provider_host_id: HostId,
    pub settings_provider_agent: AgentKind,
    pub provider_snapshots: Vec<AgentProviderSnapshot>,
    pub provider_backups: Vec<ProviderBackupRecord>,
    pub pending_apply_preview: Option<ProviderApplyPreview>,
    pub pending_import_preview: Option<ProviderImportPreview>,
    pub vault_status: HostVaultStatus,
    pub provider_draft_dirty: bool,
    pub(crate) local_credentials: Arc<dyn akmux_config::core::credentials::CredentialStore>,

    // Plugins: Plugins / Skills / MCP & Marketplaces (`#7`, `#8`, `9e`)
    pub plugins_tab: PluginsTab,
    pub plugins_source_tab: PluginsSourceTab,
    pub marketplaces: Vec<MarketplaceSourceDto>,
    pub marketplace_catalogs: BTreeMap<MarketplaceKind, Vec<MarketplaceCatalogItemDto>>,
    pub installed_plugins: Vec<InstalledPluginDto>,
    pub mcp_servers: Vec<McpServerDto>,
    pub skills_host_id: HostId,
    pub skills: Vec<SkillEntryDto>,
    pub skills_agent_filter: Option<AgentKind>,
    pub skills_scope_filter: SkillScopeFilter,

    // Shortcuts & Worktrees Settings (`9d`, `9j`)
    pub shortcut_category: ShortcutCategory,
    pub managed_worktrees: Vec<WorktreeInfo>,

    // Host Workspace & Notification Settings (`ST-WS-*`, `ST-AUTO-*`)
    pub host_workspace_settings: HostWorkspaceSettings,
    pub last_push_test_result: Option<String>,
    pub last_scan_summary: Option<String>,

    // Pairing Offer QR & Authorized Devices (`ST-HOST-*`)
    pub active_pairing_offer: Option<PairingOffer>,
    pub active_pairing_uri: Option<String>,
    pub pairing_qr_matrix: Option<Vec<Vec<bool>>>,
    pub authorized_devices: Vec<AuthorizedDeviceInfo>,
    pub device_identity_store: Arc<dyn DeviceIdentityStore>,

    // Local Desktop Preferences (`ST-GEN-*`)
    pub preferences: DesktopPreferences,
    pub(in crate::state) prefs_path: Option<PathBuf>,
    pub language: Language,
    pub theme_mode: ThemeMode,
    pub reduce_motion: bool,
    pub stop_daemon_on_quit: bool,

    pub last_event_seq: u64,
    pub status_banner: Option<String>,
    pub toasts: Vec<ToastItem>,
    pub(in crate::state) next_toast_id: u64,
}

impl WorkspaceState
{
    pub fn new(initial_client: Arc<dyn HostClient>) -> Self
    {
        Self::with_preferences(initial_client, DesktopPreferences::default(), None)
    }

    pub fn with_persisted_preferences(initial_client: Arc<dyn HostClient>) -> Self
    {
        let path = DesktopPreferences::default_path();
        let prefs = DesktopPreferences::load_from(&path);
        Self::with_preferences(initial_client, prefs, Some(path))
    }

    /// Creates state without blocking on initial Host RPCs so the GPUI window maps immediately.
    pub fn with_persisted_preferences_deferred(initial_client: Arc<dyn HostClient>) -> Self
    {
        let path = DesktopPreferences::default_path();
        let prefs = DesktopPreferences::load_from(&path);
        Self::build_state(initial_client, prefs, Some(path), false)
    }

    /// Lightweight zero-I/O placeholder used when moving live `WorkspaceState` out during minimize-to-tray (`#27`).
    pub fn empty_placeholder(initial_client: Arc<dyn HostClient>) -> Self
    {
        Self::build_state(initial_client, DesktopPreferences::default(), None, false)
    }

    pub fn with_preferences(initial_client: Arc<dyn HostClient>, preferences: DesktopPreferences, prefs_path: Option<PathBuf>) -> Self
    {
        Self::build_state(initial_client, preferences, prefs_path, true)
    }

    fn build_state(initial_client: Arc<dyn HostClient>, preferences: DesktopPreferences, prefs_path: Option<PathBuf>, initial_refresh: bool) -> Self
    {
        let info = initial_client.host_info();
        let host_id = info.host_id.clone();
        let initial_enabled = info.enabled_agents.clone();
        let default_agent = initial_enabled.first().copied();
        let mut clients = HashMap::new();
        clients.insert(host_id.clone(), initial_client);
        let initial_width = (preferences.inspector_width_px as f32).clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH);
        let initial_files_tree_w = (preferences.files_tree_width_px as f32).clamp(160.0, 460.0);
        let initial_discovered_expanded = preferences.sidebar_discovered_expanded;
        let initial_expanded_projects: HashSet<ProjectId> = preferences.sidebar_expanded_projects.iter().cloned().collect();
        let initial_expanded_discovered: HashSet<String> = preferences.sidebar_expanded_discovered_groups.iter().cloned().collect();
        let initial_session_sort = SessionSortMode::from_pref_key(&preferences.session_sort_mode);
        let initial_project_sort = ProjectSortMode::from_pref_key(&preferences.project_sort_mode);
        let initial_sidebar_order = SidebarOrderState {
            sessions_expanded: preferences.sidebar_sessions_expanded,
            projects_expanded: preferences.sidebar_projects_expanded,
            manual_session_order: preferences.manual_session_order.clone(),
            manual_project_order: preferences.manual_project_order.clone(),
        };
        let host_cache_path = prefs_path.as_ref().map(|_| HostSidebarCacheStore::default_path());
        let host_sidebar_cache = host_cache_path.as_deref().map(HostSidebarCacheStore::load_from).unwrap_or_default();
        let pending_restore_host_id = preferences.last_active_host_id.clone().filter(|id| !id.trim().is_empty() && id != &host_id);

        let mut state = Self {
            hosts: vec![info],
            active_host_id: host_id.clone(),
            clients,
            wsl_distros: Vec::new(),
            wsl_discovery_loading: false,
            wsl_connecting_distros: HashSet::new(),
            ssh_connecting_targets: HashSet::new(),
            host_sidebar_cache,
            host_cache_path,
            host_loading: false,
            active_host_from_cache: false,
            enabled_agents: initial_enabled,
            session_groups: Vec::new(),
            projects: Vec::new(),
            threads: Vec::new(),
            archived_threads: Vec::new(),
            archived_agent_filter: None,
            active_thread: None,
            new_thread_draft: NewThreadDraft {
                agent: None,
                ..Default::default()
            },
            drafts: HashMap::new(),
            queued_draft_overrides: HashMap::new(),
            shell_mode: ShellMode::Workspace,
            sidebar_collapsed: false,
            session_sort: initial_session_sort,
            project_sort: initial_project_sort,
            sidebar_order: initial_sidebar_order,
            official_quota: OfficialQuotaState::default(),
            discovered_expanded: initial_discovered_expanded,
            expanded_projects: initial_expanded_projects,
            expanded_projects_all: HashSet::new(),
            expanded_discovered_groups: initial_expanded_discovered,
            inspector_open: false,
            inspector_tab: InspectorTab::Home,
            inspector_width_px: initial_width,
            files_tree_width_px: initial_files_tree_w,
            right_tabs: Vec::new(),
            active_right_tab_id: None,
            next_right_tab_seq: 1,
            thread_sidebar_states: HashMap::new(),
            pending_restore_host_id,
            folder_browser_path: String::new(),
            folder_browser_parent: None,
            folder_browser_entries: Vec::new(),
            folder_browser_selected: None,
            folder_browser_include_hidden: false,
            folder_browser_purpose: HostBrowserPurpose::AddProject,
            folder_browser_file_extensions: Vec::new(),
            side_chat_thread: None,
            side_chat_pending_scroll_to_bottom: false,
            terminal_sessions: HashMap::new(),
            pending_terminal_outputs: HashMap::new(),
            expanded_activity_groups: HashSet::new(),
            expanded_activity_steps: HashSet::new(),
            pending_scroll_to_bottom: false,
            active_timeline_grew: false,
            side_chat_timeline_grew: false,
            agent_models: HashMap::new(),
            agy_model_config: AntigravityGlobalModelConfig::default(),
            slash_commands: Vec::new(),
            slash_commands_cache: HashMap::new(),
            thread_cache: HashMap::new(),
            acknowledged_completion_threads: HashSet::new(),
            active_thread_needs_refresh: false,
            active_thread_mutation_gen: 0,
            side_chat_agent: None,
            side_chat_model: None,
            side_chat_thinking: None,
            side_chat_permission: None,
            workspace_current_rel: String::new(),
            workspace_include_hidden: false,
            workspace_dir_entries: Vec::new(),
            workspace_expanded_dirs: HashSet::new(),
            workspace_dir_cache: HashMap::new(),
            workspace_search_query: String::new(),
            workspace_search_hits: Vec::new(),
            workspace_file_preview: None,
            workspace_files_dirty: false,
            files_markdown_source_mode: false,
            diff_scope: GitDiffScope::Uncommitted,
            diff_commits: Vec::new(),
            diff_target_turn_id: None,
            diff_patch: String::new(),
            diff_files: Vec::new(),
            diff_additions: 0,
            diff_deletions: 0,
            diff_split_mode: false,
            diff_selected_file: None,
            browser_session: None,
            browser_console_entries: Vec::new(),
            browser_network_errors: Vec::new(),
            browser_latest_frame_base64: None,
            browser_proxy_url: None,
            browser_pick_mode: false,
            browser_hovered_element: None,
            browser_last_picked_element: None,
            browser_console_open: false,
            browser_console_filter: BrowserConsoleFilter::All,
            browser_profiles: Vec::new(),
            chromium_probe: None,
            browser_find_open: false,
            browser_find_query: String::new(),
            browser_find_active: 0,
            browser_find_total: 0,
            browser_zoom_pct: 100,
            browser_device_toolbar_open: false,
            browser_drawer: BrowserDrawerKind::None,
            browser_downloads: Vec::new(),
            browser_history: Vec::new(),
            browser_extensions: Vec::new(),
            browser_passwords: Vec::new(),
            browser_contacts: Vec::new(),
            browser_runtime_status: BrowserRuntimeStatus::default(),
            browser_runtime_poll_failures: 0,
            browser_settings_subpage: BrowserSettingsSubpage::Main,
            revealed_browser_passwords: HashMap::new(),
            scheduled_tasks: Vec::new(),
            automation_inbox: Vec::new(),
            settings_section: SettingsSection::General,
            settings_provider_host_id: host_id.clone(),
            settings_provider_agent: default_agent.unwrap_or(AgentKind::Codex),
            provider_snapshots: Vec::new(),
            provider_backups: Vec::new(),
            pending_apply_preview: None,
            pending_import_preview: None,
            vault_status: HostVaultStatus::default(),
            provider_draft_dirty: false,
            local_credentials: settings::default_local_credentials(),
            plugins_tab: PluginsTab::Plugins,
            plugins_source_tab: PluginsSourceTab::Installed,
            marketplaces: Vec::new(),
            marketplace_catalogs: BTreeMap::new(),
            installed_plugins: Vec::new(),
            mcp_servers: Vec::new(),
            skills_host_id: host_id,
            skills: Vec::new(),
            skills_agent_filter: None,
            skills_scope_filter: SkillScopeFilter::All,
            shortcut_category: ShortcutCategory::All,
            managed_worktrees: Vec::new(),
            host_workspace_settings: HostWorkspaceSettings::default(),
            last_push_test_result: None,
            last_scan_summary: None,
            active_pairing_offer: None,
            active_pairing_uri: None,
            pairing_qr_matrix: None,
            authorized_devices: Vec::new(),
            device_identity_store: Arc::new(FileDeviceIdentityStore::default_location()),
            language: preferences.language,
            theme_mode: preferences.theme_mode,
            reduce_motion: preferences.reduce_motion,
            stop_daemon_on_quit: !preferences.keep_daemon_running_on_quit,
            preferences,
            prefs_path,
            last_event_seq: 0,
            status_banner: None,
            toasts: Vec::new(),
            next_toast_id: 1,
        };
        if !initial_refresh {
            let local_hid = state.hosts.first().map(|h| h.host_id.clone()).unwrap_or_default();
            state.hydrate_startup_host_cache(&local_hid);
        } else if let Err(err) = state.refresh_active_host() {
            let msg = format_concise_rpc_error(&err, state.language);
            state.push_toast(ToastLevel::Warning, msg);
        }
        state
    }
}
