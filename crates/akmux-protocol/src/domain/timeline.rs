use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::DiagnosticCode;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRef
{
    pub id: String,
    pub file_name: String,
    pub host_path: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserAnnotation
{
    pub url: String,
    pub selector: String,
    pub tag_name: String,
    #[serde(default)]
    pub text_snippet: String,
    #[serde(default)]
    pub screenshot_ref: Option<String>,
    #[serde(default)]
    pub styles: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus
{
    #[default]
    Queued,
    Running,
    WaitingApproval,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallKind
{
    #[default]
    Command,
    FileRead,
    FileWrite,
    Search,
    Mcp,
    Browser,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus
{
    #[default]
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalOptionKind
{
    AllowOnce,
    AllowAlways,
    DenyOnce,
    DenyAlways,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalOption
{
    pub option_id: String,
    pub label: String,
    pub kind: ApprovalOptionKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDecision
{
    pub option_id: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalResolution
{
    pub option_id: String,
    pub resolved_at: String,
    #[serde(default)]
    pub resolved_by: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption
{
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserQuestionItem
{
    pub id: String,
    #[serde(default)]
    pub header: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub is_multi_select: bool,
    #[serde(default)]
    pub allow_other: bool,
    #[serde(default)]
    pub is_secret: bool,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub prefill: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QuestionAnswerEntry
{
    pub question_id: String,
    #[serde(default)]
    pub answers: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionResponse
{
    #[serde(default)]
    pub answers: Vec<QuestionAnswerEntry>,
    #[serde(default)]
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QuestionResolution
{
    #[serde(default)]
    pub answers: Vec<QuestionAnswerEntry>,
    #[serde(default)]
    pub cancelled: bool,
    pub resolved_at: String,
    #[serde(default)]
    pub resolved_by: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel
{
    #[default]
    Info,
    Warning,
    Error,
}

/// All 11 canonical timeline item variants shared across GPUI desktop & Expo mobile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CanonicalTimelineItem
{
    UserMessage
    {
        id: String,
        text: String,
        #[serde(default)]
        attachments: Vec<AttachmentRef>,
        #[serde(default)]
        browser_annotations: Vec<BrowserAnnotation>,
    },
    Reasoning
    {
        id: String,
        #[serde(default)]
        summary: String,
        #[serde(default)]
        content_markdown: String,
        #[serde(default = "default_true")]
        collapsed_by_default: bool,
    },
    AssistantMarkdown
    {
        id: String, markdown: String
    },
    ToolCall
    {
        id: String,
        tool_name: String,
        #[serde(default)]
        tool_kind: ToolCallKind,
        #[serde(default)]
        title: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        output: String,
        #[serde(default)]
        status: ToolCallStatus,
        #[serde(default)]
        duration_ms: Option<u64>,
    },
    FileDiff
    {
        id: String,
        path: String,
        patch_unified: String,
        #[serde(default)]
        additions: u32,
        #[serde(default)]
        deletions: u32,
    },
    ApprovalRequest
    {
        id: String,
        approval_id: String,
        scope: String,
        title: String,
        #[serde(default)]
        command_or_diff: String,
        #[serde(default)]
        options: Vec<ApprovalOption>,
        #[serde(default)]
        resolution: Option<ApprovalResolution>,
    },
    SubagentRun
    {
        id: String,
        subagent_id: String,
        role: String,
        #[serde(default)]
        status: ToolCallStatus,
        #[serde(default)]
        summary: String,
    },
    BrowserSnapshot
    {
        id: String,
        tab_id: String,
        url: String,
        #[serde(default)]
        image_ref: Option<String>,
        #[serde(default)]
        console_errors_count: u32,
    },
    SystemNotice
    {
        id: String,
        #[serde(default)]
        level: NoticeLevel,
        message: String,
        #[serde(default)]
        code: Option<DiagnosticCode>,
    },
    ContextCompaction
    {
        id: String,
        #[serde(default)]
        status: ToolCallStatus,
        #[serde(default)]
        tokens_before: Option<u64>,
        #[serde(default)]
        tokens_after: Option<u64>,
        #[serde(default)]
        error: Option<String>,
    },
    UserQuestionRequest
    {
        id: String,
        question_request_id: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        questions: Vec<UserQuestionItem>,
        #[serde(default)]
        resolution: Option<QuestionResolution>,
    },
}

fn default_true() -> bool
{
    true
}

impl CanonicalTimelineItem
{
    pub fn id(&self) -> &str
    {
        match self {
            Self::UserMessage { id, .. }
            | Self::Reasoning { id, .. }
            | Self::AssistantMarkdown { id, .. }
            | Self::ToolCall { id, .. }
            | Self::FileDiff { id, .. }
            | Self::ApprovalRequest { id, .. }
            | Self::SubagentRun { id, .. }
            | Self::BrowserSnapshot { id, .. }
            | Self::SystemNotice { id, .. }
            | Self::ContextCompaction { id, .. }
            | Self::UserQuestionRequest { id, .. } => id,
        }
    }
}
