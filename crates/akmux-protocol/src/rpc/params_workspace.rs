//! Multi-field RPC request payloads for Worktrees, Git, Browser, Workspace Files, Skills, MCP, Marketplaces, and Terminal.

use serde::{Deserialize, Serialize};

use super::default_true_rpc;
use crate::automation::*;
use crate::domain::*;
use crate::workspace::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBranchParams
{
    pub project_id: ProjectId,
    #[serde(default)]
    pub branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveWorktreeParams
{
    pub worktree_id: WorktreeId,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetGitDiffParams
{
    pub cwd: String,
    #[serde(default)]
    pub scope: GitDiffScope,
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub turn_id: Option<TurnId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListGitCommitsParams
{
    pub cwd: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPathParams
{
    pub cwd: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommitParams
{
    pub cwd: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoTurnEditsParams
{
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenBrowserSessionParams
{
    pub scope_id: String,
    #[serde(default)]
    pub initial_url: Option<String>,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub worktree_id: Option<WorktreeId>,
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserNavigateParams
{
    pub session_id: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSetTakeoverParams
{
    pub session_id: String,
    pub human_takeover: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSetViewportParams
{
    pub session_id: String,
    pub viewport: BrowserViewportPreset,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserResizeViewportParams
{
    pub session_id: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserDispatchInputParams
{
    pub session_id: String,
    pub input: BrowserInputEvent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserPointParams
{
    pub session_id: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserOpenLocalProxyParams
{
    pub session_id: String,
    pub target_port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListWorkspaceDirParams
{
    pub cwd: String,
    #[serde(default)]
    pub rel_path: Option<String>,
    #[serde(default)]
    pub include_hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadWorkspaceFileParams
{
    pub cwd: String,
    pub rel_path: String,
    #[serde(default)]
    pub max_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchWorkspaceFilesParams
{
    pub cwd: String,
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSkillParams
{
    pub name: String,
    pub description: String,
    pub markdown_body: String,
    pub scope: SkillScope,
    #[serde(default)]
    pub owner_agent: Option<AgentKind>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub existing_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillFileKeyParams
{
    pub skill_path: String,
    pub rel_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSkillFileParams
{
    pub skill_path: String,
    pub rel_path: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSkillPackageParams
{
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    #[serde(default)]
    pub owner_agent: Option<AgentKind>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub existing_path: Option<String>,
    pub files: Vec<SkillPackageFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSkillParams
{
    pub source: String,
    pub scope: SkillScope,
    #[serde(default)]
    pub owner_agent: Option<AgentKind>,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetSkillAgentEnabledParams
{
    pub skill_path: String,
    pub agent: AgentKind,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserNewTabParams
{
    pub session_id: String,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserTabParams
{
    pub session_id: String,
    pub tab_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserFindInPageParams
{
    pub session_id: String,
    pub query: String,
    #[serde(default = "default_true_rpc")]
    pub forward: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserSetZoomParams
{
    pub session_id: String,
    pub zoom_factor: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserCaptureScreenshotParams
{
    pub session_id: String,
    #[serde(default)]
    pub full_page: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserClearDataParams
{
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub scope_id: Option<String>,
    #[serde(default = "default_true_rpc")]
    pub cookies: bool,
    #[serde(default = "default_true_rpc")]
    pub cache: bool,
    #[serde(default = "default_true_rpc")]
    pub history: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserOpenHeadedProfileParams
{
    pub scope_id: String,
    #[serde(default)]
    pub initial_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToggleBrowserExtensionParams
{
    pub extension_id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveBrowserPasswordParams
{
    pub origin: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveMcpServerParams
{
    pub agent: AgentKind,
    pub name: String,
    pub transport: McpTransportKind,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "default_true_rpc")]
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToggleMcpServerParams
{
    pub agent: AgentKind,
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteMcpServerParams
{
    pub agent: AgentKind,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddMarketplaceParams
{
    pub kind: MarketplaceKind,
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToggleIdParams
{
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallMarketplaceItemParams
{
    pub item: Box<MarketplaceCatalogItemDto>,
    #[serde(default)]
    pub scope: SkillScope,
    #[serde(default)]
    pub agent: Option<AgentKind>,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTerminalSessionParams
{
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub cols: u16,
    #[serde(default)]
    pub rows: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalWriteParams
{
    pub session_id: String,
    pub data_base64: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalResizeParams
{
    pub session_id: String,
    pub cols: u16,
    pub rows: u16,
}
