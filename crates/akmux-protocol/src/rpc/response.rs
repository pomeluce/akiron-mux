use serde::{Deserialize, Serialize};

use super::RpcEventEnvelope;
use crate::automation::*;
use crate::domain::*;
use crate::framing::{AuthorizedDeviceInfo, PairingOffer};
use crate::provider::*;
use crate::workspace::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum RpcResponse
{
    Pong
    {
        server_time: String,
    },
    HostInfo(Box<HostInfo>),
    HostDirectoryListing
    {
        current_path: String,
        #[serde(default)]
        parent_path: Option<String>,
        entries: Vec<HostDirEntry>,
    },
    EventSubscription
    {
        current_seq: u64,
        missed_events: Vec<RpcEventEnvelope>,
        snapshot_required: bool,
    },
    SessionGroups(Vec<SessionGroup>),
    SessionGroup(SessionGroup),
    Projects(Vec<Project>),
    Project(Project),
    Threads(Vec<ThreadSummary>),
    Thread(Box<Thread>),
    TurnQueued
    {
        thread_id: ThreadId,
        turn_id: TurnId,
        queued_position: u32,
    },
    QueuedTurnRecalled
    {
        thread_id: ThreadId,
        #[serde(default)]
        recalled: Option<QueuedTurnPreview>,
        #[serde(default)]
        queued_turns: Vec<QueuedTurnPreview>,
    },
    AttachmentStaged(AttachmentRef),
    HostVaultStatus(HostVaultStatus),
    ProviderSnapshots(Vec<AgentProviderSnapshot>),
    OfficialQuotas(Vec<OfficialAccountQuotaDto>),
    ProviderApplyPreview(ProviderApplyPreview),
    ProviderApplyOutcome(ProviderApplyOutcome),
    ProviderBackups(Vec<ProviderBackupRecord>),
    ProviderRestoreOutcome(ProviderRestoreOutcome),
    ProviderImportPreview(ProviderImportPreview),
    Worktrees(Vec<WorktreeInfo>),
    Worktree(WorktreeInfo),
    GitDiff
    {
        patch_unified: String,
        files_changed: u32,
        additions: u32,
        deletions: u32,
        #[serde(default)]
        files: Vec<GitDiffFileSummary>,
    },
    GitCommits(Vec<GitCommitInfo>),
    BrowserSessions(Vec<BrowserSessionInfo>),
    BrowserSession(Box<BrowserSessionInfo>),
    BrowserElementPick(Box<BrowserElementPick>),
    BrowserElementHover(Option<Box<BrowserElementPick>>),
    BrowserDiagnostics
    {
        console_entries: Vec<BrowserConsoleEntry>,
        network_errors: Vec<String>,
        #[serde(default)]
        latest_frame_base64: Option<String>,
        #[serde(default)]
        active_tab_title: Option<String>,
        #[serde(default)]
        active_tab_url: Option<String>,
    },
    BrowserFindResult
    {
        active_match: u32,
        total_matches: u32,
    },
    BrowserDownload(BrowserDownloadEntry),
    BrowserDownloads(Vec<BrowserDownloadEntry>),
    BrowserHistory(Vec<BrowserHistoryEntry>),
    TurnUndoResult
    {
        restored_files: Vec<String>,
        removed_files: Vec<String>,
    },
    LocalProxy
    {
        url: String,
    },
    ScheduledTasks(Vec<ScheduledTask>),
    ScheduledTask(Box<ScheduledTask>),
    ScheduleRuns(Vec<ScheduleRunRecord>),
    AutomationInbox(Vec<AutomationInboxItem>),
    PairingOffer
    {
        offer: PairingOffer,
        uri: String,
    },
    AuthorizedDevices(Vec<AuthorizedDeviceInfo>),
    EnabledAgents(Vec<AgentKind>),
    AgentModels(Vec<AgentModelInfo>),
    AntigravityModelConfig(AntigravityGlobalModelConfig),
    BrowserRuntimeStatus(BrowserRuntimeStatus),
    SlashCommands(Vec<SlashCommandInfo>),
    WorkspaceDirEntries(Vec<WorkspaceDirEntry>),
    WorkspaceFilePreview(Box<WorkspaceFilePreview>),
    Skills(Vec<SkillEntryDto>),
    McpServers(Vec<McpServerDto>),
    Marketplaces(Vec<MarketplaceSourceDto>),
    MarketplaceCatalog(Vec<MarketplaceCatalogItemDto>),
    InstalledPlugins(Vec<InstalledPluginDto>),
    SkillMarkdown
    {
        path: String,
        content: String,
        read_only: bool,
    },
    SkillFiles
    {
        skill_path: String,
        read_only: bool,
        files: Vec<SkillFileEntry>,
    },
    SkillFileContent
    {
        rel_path: String,
        content: String,
        read_only: bool,
    },
    BrowserExtensions(Vec<BrowserExtensionEntry>),
    BrowserPasswords(Vec<BrowserPasswordEntry>),
    BrowserPasswordSecret
    {
        id: String,
        password: String,
    },
    BrowserContacts(Vec<BrowserContactEntry>),
    BrowserProfiles(Vec<BrowserProfileDiskInfo>),
    ChromiumProbe
    {
        found: bool,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        version: Option<String>,
        detail: String,
    },
    HostWorkspaceSettings(Box<HostWorkspaceSettings>),
    PushTestResult
    {
        attempted: u32,
        delivered: u32,
        detail: String,
    },
    TerminalSession
    {
        session_id: String,
        shell_label: String,
        cwd: String,
    },
    Ok,
}
