use serde::{Deserialize, Serialize};

use super::{params_session::*, params_workspace::*};
use crate::automation::ScheduledTask;
use crate::domain::*;
use crate::workspace::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum RpcRequest
{
    // ---- Host & Subscriptions ----
    HostPing,
    HostGetInfo,
    /// Local-only graceful shutdown so an upgraded Desktop client can restart an older local `akmuxd`.
    DaemonShutdown,
    BrowseHostDirectories(BrowseHostDirectoriesParams),
    BrowseHostFiles(BrowseHostFilesParams),
    SubscribeEvents
    {
        #[serde(default)]
        since_seq: u64,
    },

    // ---- Session Groups (Session Space) ----
    ListSessionGroups,
    CreateSessionGroup
    {
        name: String,
    },
    UpdateSessionGroup(UpdateSessionGroupParams),
    DeleteSessionGroup
    {
        id: SessionGroupId,
    },

    // ---- Projects (Project Space) ----
    ListProjects,
    RegisterProject(RegisterProjectParams),
    UpdateProject(UpdateProjectParams),
    RemoveProject
    {
        id: ProjectId,
    },

    // ---- Threads & Native History ----
    ListThreads
    {
        #[serde(default)]
        include_archived: bool,
    },
    GetThread
    {
        thread_id: ThreadId,
    },
    CreateThread(Box<CreateThreadParams>),
    MoveThreadToGroup(MoveThreadToGroupParams),
    PromoteDiscoveredToProject(PromoteDiscoveredParams),
    UpdateThreadMeta(Box<UpdateThreadMetaParams>),
    UpdateThreadMcpPolicy(UpdateThreadMcpPolicyParams),
    DeleteThread(DeleteThreadParams),
    RestoreHiddenNativeSessions,
    ScanNativeHistory,

    // ---- Turns, Approvals & Attachments ----
    SendTurn(Box<SendTurnParams>),
    EditAndResendTurn(Box<EditAndResendTurnParams>),
    SwitchTurnBranch(SwitchTurnBranchParams),
    RecallQueuedTurn
    {
        thread_id: ThreadId,
        /// Optional specific queued turn ID to remove/recall; when `None`, pops the most recently
        /// queued unconsumed turn (LIFO, matching Codex / Antigravity / Pi Up-arrow recall).
        #[serde(default)]
        turn_id: Option<TurnId>,
    },
    /// Immediately steers / dispatches a queued turn into the currently running session instead
    /// of waiting for the active turn to complete.
    SendQueuedTurnNow
    {
        thread_id: ThreadId,
        #[serde(default)]
        turn_id: Option<TurnId>,
    },
    CancelTurn
    {
        thread_id: ThreadId,
    },
    RespondApproval(RespondApprovalParams),
    RespondQuestion(RespondQuestionParams),
    StageAttachmentChunk(Box<StageAttachmentChunkParams>),

    // ---- Provider Config & Host Vault ----
    GetHostVaultStatus,
    UnlockHostVault
    {
        key_base64: String,
    },
    ListProviderSnapshots
    {
        #[serde(default)]
        refresh_detection: bool,
    },
    QueryOfficialQuotas
    {
        #[serde(default)]
        force_refresh: bool,
    },
    SaveProviderProfile(Box<SaveProviderProfileParams>),
    DeleteProviderProfile(ProviderProfileKeyParams),
    ClearProviderSecret(ProviderProfileKeyParams),
    PreviewProviderApply(PreviewProviderApplyParams),
    ApplyProviderProfile(ApplyProviderProfileParams),
    ImportNativeProviderPreview
    {
        agent: AgentKind,
    },
    ImportNativeProviderConfirm(ImportNativeProviderConfirmParams),
    ListProviderBackups
    {
        agent: AgentKind,
    },
    RestoreProviderBackup(RestoreProviderBackupParams),

    // ---- Worktrees & Diff ----
    ListWorktrees
    {
        project_id: ProjectId,
    },
    ListAllWorktrees,
    CreateWorktree(ProjectBranchParams),
    RemoveWorktree(RemoveWorktreeParams),
    HandoffWorktreeToLocal
    {
        worktree_id: WorktreeId,
    },
    HandoffLocalToWorktree(ProjectBranchParams),
    GetGitDiff(GetGitDiffParams),
    ListGitCommits(ListGitCommitsParams),
    GitStageFile(GitPathParams),
    GitUnstageFile(GitPathParams),
    GitStageAll
    {
        cwd: String,
    },
    GitCommit(GitCommitParams),
    GitMergeWorktree
    {
        worktree_id: WorktreeId,
    },
    GitDiscardFile(GitPathParams),
    UndoTurnEdits(UndoTurnEditsParams),

    // ---- Built-in Browser ----
    ListBrowserSessions,
    OpenBrowserSession(OpenBrowserSessionParams),
    CloseBrowserSession
    {
        session_id: String,
    },
    BrowserNavigate(BrowserNavigateParams),
    BrowserSetTakeover(BrowserSetTakeoverParams),
    BrowserSetViewport(BrowserSetViewportParams),
    BrowserResizeViewport(BrowserResizeViewportParams),
    BrowserDispatchInput(BrowserDispatchInputParams),
    BrowserPickElement(BrowserPointParams),
    BrowserHoverElement(BrowserPointParams),
    BrowserClearHover
    {
        session_id: String,
    },
    BrowserGetDiagnostics
    {
        session_id: String,
        /// Requests CDP JPEG screencast streaming even on local-context transports (e.g. WSL / SSH stdio bridge)
        /// where the client runs on a different OS/filesystem and cannot read `shm_path` directly.
        #[serde(default)]
        require_screencast: bool,
    },
    BrowserOpenLocalProxy(BrowserOpenLocalProxyParams),

    // ---- Scheduled Tasks ----
    ListScheduledTasks,
    SaveScheduledTask
    {
        task: Box<ScheduledTask>,
    },
    DeleteScheduledTask
    {
        task_id: ScheduledTaskId,
    },
    RunScheduledTaskNow
    {
        task_id: ScheduledTaskId,
    },
    ListScheduleRuns(ListScheduleRunsParams),
    ListAutomationInbox,

    // ---- Pairing, Devices & Encrypted Push ----
    CreatePairingOffer
    {
        #[serde(default)]
        relay_url: Option<String>,
    },
    ListAuthorizedDevices,
    RevokeAuthorizedDevice
    {
        device_id: String,
    },
    RegisterDevicePushToken(RegisterDevicePushTokenParams),
    UnregisterDevicePushToken
    {
        device_id: String,
    },

    // ---- Agents, Models, Workspace Files, Skills, Browser & Settings ----
    GetEnabledAgents,
    SetEnabledAgents
    {
        agents: Vec<AgentKind>,
    },
    ListAgentModels
    {
        agent: AgentKind,
    },
    GetAntigravityModelConfig,
    SetAntigravityModelConfig(SetAntigravityModelConfigParams),
    GetBrowserRuntimeStatus,
    DownloadBrowserRuntime,
    RemoveBrowserRuntime,
    ListSlashCommands(ListSlashCommandsParams),
    ForkThread
    {
        thread_id: ThreadId,
    },
    ListWorkspaceDir(ListWorkspaceDirParams),
    ReadWorkspaceFile(ReadWorkspaceFileParams),
    ReadHostFile
    {
        path: String,
        #[serde(default)]
        max_bytes: Option<u64>,
    },
    SetWatchedWorkspace
    {
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        open_rel_path: Option<String>,
        #[serde(default)]
        expanded_dirs: Vec<String>,
    },
    SearchWorkspaceFiles(SearchWorkspaceFilesParams),
    ListSkills
    {
        #[serde(default)]
        cwd: Option<String>,
    },
    ReadSkillMarkdown
    {
        skill_path: String,
    },
    SaveSkill(Box<SaveSkillParams>),
    ListSkillFiles
    {
        skill_path: String,
    },
    ReadSkillFile(SkillFileKeyParams),
    SaveSkillFile(SaveSkillFileParams),
    DeleteSkillFile(SkillFileKeyParams),
    SaveSkillPackage(Box<SaveSkillPackageParams>),
    ImportSkill(ImportSkillParams),
    DeleteSkill
    {
        skill_path: String,
    },
    SetSkillAgentEnabled(SetSkillAgentEnabledParams),
    BrowserNewTab(BrowserNewTabParams),
    BrowserSelectTab(BrowserTabParams),
    BrowserCloseTab(BrowserTabParams),
    BrowserGoBack
    {
        session_id: String,
    },
    BrowserGoForward
    {
        session_id: String,
    },
    BrowserReload
    {
        session_id: String,
    },
    BrowserFindInPage(BrowserFindInPageParams),
    BrowserSetZoom(BrowserSetZoomParams),
    BrowserPrintToPdf
    {
        session_id: String,
    },
    BrowserCaptureScreenshot(BrowserCaptureScreenshotParams),
    BrowserListHistory
    {
        #[serde(default)]
        session_id: Option<String>,
    },
    BrowserListDownloads,
    BrowserClearData(BrowserClearDataParams),
    BrowserOpenHeadedProfile(BrowserOpenHeadedProfileParams),
    ListBrowserProfiles,
    ClearBrowserProfile
    {
        scope_id: String,
    },
    TestChromiumLaunch,
    ListBrowserExtensions,
    InstallBrowserExtension
    {
        source: String,
    },
    ToggleBrowserExtension(ToggleBrowserExtensionParams),
    RemoveBrowserExtension
    {
        extension_id: String,
    },
    PackBrowserExtension
    {
        source_dir: String,
    },
    UpdateBrowserExtensions,
    ListBrowserPasswords,
    SaveBrowserPassword(SaveBrowserPasswordParams),
    DeleteBrowserPassword
    {
        id: String,
    },
    BrowserRevealPassword
    {
        id: String,
    },
    ListBrowserContacts,
    SaveBrowserContact
    {
        contact: BrowserContactEntry,
    },
    DeleteBrowserContact
    {
        id: String,
    },
    GetHostWorkspaceSettings,
    SaveHostWorkspaceSettings
    {
        settings: Box<HostWorkspaceSettings>,
    },
    SendTestPush,
    ListMcpServers,
    SaveMcpServer(Box<SaveMcpServerParams>),
    ToggleMcpServer(ToggleMcpServerParams),
    DeleteMcpServer(DeleteMcpServerParams),

    // ---- Plugins & Skills Marketplaces ----
    ListMarketplaces,
    AddMarketplace(AddMarketplaceParams),
    RemoveMarketplace
    {
        id: String,
    },
    ToggleMarketplace(ToggleIdParams),
    FetchMarketplaceCatalog
    {
        kind: MarketplaceKind,
    },
    ListInstalledPlugins,
    InstallMarketplaceItem(InstallMarketplaceItemParams),
    ToggleInstalledPlugin(ToggleIdParams),
    RemoveInstalledPlugin
    {
        id: String,
    },

    // ---- Host-Native PTY Terminal ----
    OpenTerminalSession(OpenTerminalSessionParams),
    TerminalWrite(TerminalWriteParams),
    TerminalResize(TerminalResizeParams),
    CloseTerminalSession
    {
        session_id: String,
    },
}
