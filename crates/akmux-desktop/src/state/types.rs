//! State enums, drafts, sidebar projections, and inspector layout constants.

use akmux_protocol::*;

use crate::composer_triggers::ComposerMentionChip;

pub const INSPECTOR_MIN_WIDTH: f32 = 320.0;
pub const INSPECTOR_DEFAULT_WIDTH: f32 = 460.0;
pub const INSPECTOR_MAX_WIDTH: f32 = 960.0;

/// Exclusive top-level window view mode (`SH-02`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellMode
{
    #[default]
    Workspace,
    Automations,
    Settings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectSortMode
{
    #[default]
    ByProject,
    ByActivity,
    ByRecent,
    Manual,
}

impl ProjectSortMode
{
    pub fn as_pref_key(self) -> &'static str
    {
        match self {
            Self::ByProject => "by_project",
            Self::ByActivity => "by_activity",
            Self::ByRecent => "by_recent",
            Self::Manual => "manual",
        }
    }

    pub fn from_pref_key(s: &str) -> Self
    {
        match s {
            "by_activity" => Self::ByActivity,
            "by_recent" => Self::ByRecent,
            "manual" => Self::Manual,
            _ => Self::ByProject,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionSortMode
{
    #[default]
    Recent,
    Created,
    Name,
    Manual,
}

impl SessionSortMode
{
    pub fn as_pref_key(self) -> &'static str
    {
        match self {
            Self::Recent => "recent",
            Self::Created => "created",
            Self::Name => "name",
            Self::Manual => "manual",
        }
    }

    pub fn from_pref_key(s: &str) -> Self
    {
        match s {
            "created" => Self::Created,
            "name" => Self::Name,
            "manual" => Self::Manual,
            _ => Self::Recent,
        }
    }
}

/// Official account quota panel state rendered above Settings in the left sidebar (`#1`, `#25`).
#[derive(Clone, Debug, Default)]
pub struct OfficialQuotaState
{
    pub quotas: Vec<OfficialAccountQuotaDto>,
    pub loading: bool,
    pub selected_agent: Option<AgentKind>,
    pub fetched_host_id: Option<String>,
    pub last_fetched_at: Option<std::time::Instant>,
    pub needs_refresh: bool,
}

/// Persisted top-level sidebar folding & manual ordering state (`#5`, `#8`).
#[derive(Clone, Debug)]
pub struct SidebarOrderState
{
    pub sessions_expanded: bool,
    pub projects_expanded: bool,
    pub manual_session_order: Vec<String>,
    pub manual_project_order: Vec<String>,
}

impl Default for SidebarOrderState
{
    fn default() -> Self
    {
        Self {
            sessions_expanded: true,
            projects_expanded: true,
            manual_session_order: Vec::new(),
            manual_project_order: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab
{
    #[default]
    Files,
    Diff,
    Browser,
    SideChat,
    Terminal,
    Home,
}

/// Dynamic ChatGPT-style Right Sidebar Tab kind (`2a`–`2g`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RightTabKind
{
    Home,
    Browser
    {
        url: String,
        page_title: String,
        browser_tab_id: Option<String>,
    },
    Files,
    SideChat
    {
        thread_id: Option<ThreadId>,
    },
    Changes,
    Terminal
    {
        pty_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RightSidebarTab
{
    pub id: String,
    pub kind: RightTabKind,
    pub title: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserDrawerKind
{
    #[default]
    None,
    Console,
    Downloads,
    History,
}

/// Secondary navigation sub-pages inside Settings → Browser (`#7` Chromium-style drill-down).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserSettingsSubpage
{
    #[default]
    Main,
    Extensions,
    Passwords,
    SitePermissions,
}

/// ChatGPT + Orca/Paseo aligned Settings sections (`9a`–`9j`, `#30`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection
{
    #[default]
    General,
    Appearance,
    Agents,
    Notifications,
    KeyboardShortcuts,
    Plugins,
    Browser,
    ModelsAndProviders,
    Connections,
    CodeReview,
    ArchivedChats,
    Worktrees,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PluginsTab
{
    #[default]
    Plugins,
    Skills,
    Mcp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PluginsSourceTab
{
    #[default]
    Installed,
    Online,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShortcutCategory
{
    #[default]
    All,
    Chat,
    Voice,
    Dot,
    Navigation,
    Browser,
    Documents,
    Coding,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserConsoleFilter
{
    #[default]
    All,
    Error,
    Warning,
    Log,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkillScopeFilter
{
    #[default]
    All,
    SharedGlobal,
    AgentGlobal,
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerSubmitOutcome
{
    Empty,
    SentTurn,
    HandledWorkspaceCommand,
    OpenScheduleModal,
    OpenAgentModelPicker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastLevel
{
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastItem
{
    pub id: u64,
    pub level: ToastLevel,
    pub message: String,
    pub created_at_ms: i64,
}

/// Purpose & file-filter configuration for the unified Cross-Host Folder/File Browser modal (`#10`, `#12`, `#17`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HostBrowserPurpose
{
    #[default]
    AddProject,
    SkillImportZip,
    SkillImportFolder,
    BrowserExtensionPackage,
    BrowserExtensionUnpacked,
    BrowserExtensionPackDir,
    BrowserDownloadDir,
}

/// Unpersisted new-conversation draft (`SB-03`, `TL-06`, `CP-06`~`CP-09`).
/// Persisted into a real `Thread` ONLY upon sending the first message.
#[derive(Clone, Debug)]
pub struct NewThreadDraft
{
    pub text: String,
    pub space: ThreadSpace,
    pub group_id: Option<SessionGroupId>,
    pub project_id: Option<ProjectId>,
    pub create_subdir: bool,
    pub use_worktree: bool,
    pub worktree_branch: String,
    pub agent: Option<AgentKind>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub permission_mode: ApprovalPermissionMode,
    pub mentions: Vec<ComposerMentionChip>,
    pub attachments: Vec<AttachmentRef>,
    pub browser_annotations: Vec<BrowserAnnotation>,
}

impl Default for NewThreadDraft
{
    fn default() -> Self
    {
        Self {
            text: String::new(),
            space: ThreadSpace::Session,
            group_id: None,
            project_id: None,
            create_subdir: false,
            use_worktree: false,
            worktree_branch: String::new(),
            agent: None,
            model: None,
            thinking: None,
            permission_mode: ApprovalPermissionMode::AutoEdit,
            mentions: Vec::new(),
            attachments: Vec::new(),
            browser_annotations: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ComposerDraft
{
    pub text: String,
    pub agent: Option<AgentKind>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub permission_mode: Option<ApprovalPermissionMode>,
    pub use_worktree: bool,
    pub create_subdir: bool,
    pub mentions: Vec<ComposerMentionChip>,
    pub attachments: Vec<AttachmentRef>,
    pub browser_annotations: Vec<BrowserAnnotation>,
}

#[derive(Clone, Debug)]
pub struct ChromiumProbeStatus
{
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub detail: String,
}

/// Discovered native CLI threads grouped by their workspace/project folder (`agy resume` / Codex style).
#[derive(Clone, Debug)]
pub struct DiscoveredProjectGroup
{
    pub cwd: String,
    pub folder_name: String,
    pub threads: Vec<ThreadSummary>,
}

#[derive(Clone, Debug)]
pub struct SidebarProjection
{
    pub pinned_sessions: Vec<ThreadSummary>,
    pub grouped_sessions: Vec<(SessionGroup, Vec<ThreadSummary>)>,
    pub ungrouped_sessions: Vec<ThreadSummary>,
    pub project_buckets: Vec<(Project, Vec<ThreadSummary>)>,
    pub recent_project_threads: Vec<ThreadSummary>,
    pub discovered_threads: Vec<ThreadSummary>,
    pub discovered_groups: Vec<DiscoveredProjectGroup>,
    pub attention_count: usize,
}
