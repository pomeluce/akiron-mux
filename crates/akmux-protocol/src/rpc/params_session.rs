//! Multi-field RPC request payloads for Host browsing, Groups, Projects, Threads, Turns, Providers, Schedules, and Pairing.

use serde::{Deserialize, Serialize};

use crate::automation::WorkspaceInspectionScope;
use crate::domain::*;
use crate::provider::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseHostDirectoriesParams
{
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub include_hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseHostFilesParams
{
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateSessionGroupParams
{
    pub id: SessionGroupId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub collapsed: Option<bool>,
    #[serde(default)]
    pub sort_order: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterProjectParams
{
    pub root_path: String,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProjectParams
{
    pub id: ProjectId,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub setup_hook: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateThreadParams
{
    pub agent: AgentKind,
    #[serde(default)]
    pub title: Option<String>,
    pub space: ThreadSpace,
    #[serde(default)]
    pub group_id: Option<SessionGroupId>,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub create_subdir: bool,
    #[serde(default)]
    pub use_worktree: bool,
    #[serde(default)]
    pub worktree_branch: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<ApprovalPermissionMode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveThreadToGroupParams
{
    pub thread_id: ThreadId,
    #[serde(default)]
    pub group_id: Option<SessionGroupId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromoteDiscoveredParams
{
    pub thread_id: ThreadId,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateThreadMetaParams
{
    pub thread_id: ThreadId,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub permission_mode: Option<ApprovalPermissionMode>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateThreadMcpPolicyParams
{
    pub thread_id: ThreadId,
    #[serde(default)]
    pub workspace_inspection: Option<WorkspaceInspectionScope>,
    #[serde(default)]
    pub enable_browser_mcp: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteThreadParams
{
    pub thread_id: ThreadId,
    /// When `true`, permanently deletes the underlying native CLI session record.
    #[serde(default)]
    pub delete_native: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendTurnParams
{
    pub thread_id: ThreadId,
    pub text: String,
    #[serde(default)]
    pub attachment_ids: Vec<String>,
    #[serde(default)]
    pub browser_annotations: Vec<BrowserAnnotation>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<ApprovalPermissionMode>,
    /// When `true` and a turn is already active on this thread, immediately steer / interrupt-and-send
    /// instead of appending to the pending queue.
    #[serde(default)]
    pub immediate: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditAndResendTurnParams
{
    pub thread_id: ThreadId,
    pub target_turn_id: TurnId,
    pub text: String,
    #[serde(default)]
    pub attachment_ids: Vec<String>,
    #[serde(default)]
    pub browser_annotations: Vec<BrowserAnnotation>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<ApprovalPermissionMode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchTurnBranchParams
{
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondApprovalParams
{
    pub thread_id: ThreadId,
    pub approval_id: String,
    pub decision: ApprovalDecision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondQuestionParams
{
    pub thread_id: ThreadId,
    pub question_request_id: String,
    pub response: QuestionResponse,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageAttachmentChunkParams
{
    pub thread_id: ThreadId,
    pub attachment_id: String,
    pub file_name: String,
    pub mime_type: String,
    pub total_bytes: u64,
    pub offset: u64,
    pub data_base64: String,
    pub final_chunk: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveProviderProfileParams
{
    pub agent: AgentKind,
    pub profile: ProviderProfileDto,
    #[serde(default)]
    pub secret: Option<TransientSecretPayload>,
    #[serde(default)]
    pub make_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderProfileKeyParams
{
    pub agent: AgentKind,
    pub profile_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewProviderApplyParams
{
    pub agent: AgentKind,
    pub profile_id: String,
    #[serde(default)]
    pub transient_secret: Option<TransientSecretPayload>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyProviderProfileParams
{
    pub agent: AgentKind,
    pub profile_id: String,
    #[serde(default)]
    pub options: ProviderApplyOptions,
    #[serde(default)]
    pub transient_secret: Option<TransientSecretPayload>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportNativeProviderConfirmParams
{
    pub agent: AgentKind,
    pub name: String,
    #[serde(default)]
    pub make_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreProviderBackupParams
{
    pub agent: AgentKind,
    pub backup_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListScheduleRunsParams
{
    #[serde(default)]
    pub task_id: Option<ScheduledTaskId>,
    #[serde(default)]
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterDevicePushTokenParams
{
    pub device_id: String,
    pub push_token: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetAntigravityModelConfigParams
{
    pub model: String,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub orchestrator_planner: Option<String>,
    #[serde(default)]
    pub orchestrator_executor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSlashCommandsParams
{
    pub agent: AgentKind,
    #[serde(default)]
    pub cwd: Option<String>,
}
