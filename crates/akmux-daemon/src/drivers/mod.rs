pub mod agy;
pub mod codex;
pub mod jsonrpc;
pub mod pi;
mod runtime;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use akmux_protocol::*;
use thiserror::Error;
use tokio::sync::mpsc;

pub use runtime::{AttentionTracker, EventLog, ThreadTurnQueue};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Error)]
pub enum DriverError
{
    #[error("agent executable `{0}` not found")]
    NotFound(String),
    #[error("agent protocol error: {0}")]
    Protocol(String),
    #[error("agent process exited unexpectedly: {0}")]
    ProcessExited(String),
    #[error("approval `{0}` already resolved or unknown")]
    ApprovalConflict(String),
    #[error("driver I/O error: {0}")]
    Io(String),
}

#[derive(Clone, Debug)]
pub struct McpHttpEndpoint
{
    pub name: String,
    pub url: String,
    pub bearer_token: String,
}

#[derive(Clone, Debug)]
pub struct DriverStartRequest
{
    pub cwd: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub approval_policy: Option<String>,
    pub sandbox_mode: Option<String>,
    pub mcp_endpoints: Vec<McpHttpEndpoint>,
}

#[derive(Clone, Debug)]
pub struct DriverTurnInput
{
    pub turn_id: TurnId,
    pub text: String,
    /// Optional clean user-authored text stored in the Timeline when `text` carries a hidden branch context preamble.
    pub display_text: Option<String>,
    /// Optional explicit parent turn ID when creating a sibling branch via `EditAndResendTurn`.
    pub parent_turn_id: Option<TurnId>,
    /// Optional explicit branch ID for persisting this turn & its native session binding.
    pub branch_id: Option<String>,
    pub attachments: Vec<AttachmentRef>,
    pub browser_annotations: Vec<BrowserAnnotation>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub permission_mode: ApprovalPermissionMode,
    pub approval_policy: Option<String>,
    pub sandbox_mode: Option<String>,
}

#[derive(Clone, Debug)]
pub enum DriverEvent
{
    NativeSessionBound
    {
        native_session_id: String
    },
    TitleUpdated
    {
        title: String
    },
    ContextUsageUpdated
    {
        usage: ThreadContextUsage
    },
    ItemUpserted
    {
        turn_id: TurnId, item: CanonicalTimelineItem
    },
    TextDelta
    {
        turn_id: TurnId,
        item_id: String,
        is_reasoning: bool,
        delta: String,
    },
    SubagentStarted
    {
        subagent_id: String, role: String
    },
    SubagentCompleted
    {
        subagent_id: String, summary: String
    },
    ApprovalRequested
    {
        turn_id: TurnId, item: CanonicalTimelineItem
    },
    ApprovalResolved
    {
        approval_id: String, option_id: Option<String>
    },
    QuestionRequested
    {
        turn_id: TurnId, item: CanonicalTimelineItem
    },
    QuestionResolved
    {
        question_request_id: String
    },
    TurnCompleted
    {
        turn_id: TurnId, status: TurnStatus, error: Option<String>
    },
    ProcessCrashed
    {
        reason: String
    },
}

/// Result of applying a live runtime reconfiguration (e.g. permission mode change) on an active session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionReconfigureOutcome
{
    #[default]
    Applied,
    /// Session cannot switch this capability live (e.g. Pi Plan read-only toolset); engine should
    /// restart the session immediately if idle, or right after the running turn finishes.
    RestartAfterTurn,
}

/// Live handle to one active Agent session inside `akmuxd`.
pub trait DriverSession: Send + Sync
{
    fn native_session_id(&self) -> Option<String>;
    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>;
    /// Immediately steers/injects a user message into the currently active turn when natively
    /// supported by the agent CLI (e.g. Codex `turn/steer`, Pi `streamingBehavior: "steer"`).
    /// Returns `Ok(true)` if handled natively in-place, or `Ok(false)` to fall back to
    /// interrupt + immediate dispatch of the new turn.
    fn steer_turn(&self, _input: DriverTurnInput) -> BoxFuture<'_, Result<bool, DriverError>>
    {
        Box::pin(async { Ok(false) })
    }
    fn cancel_turn(&self, turn_id: &str) -> BoxFuture<'_, Result<(), DriverError>>;
    fn respond_approval(&self, approval_id: &str, decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>;
    fn respond_question(&self, question_request_id: &str, _response: QuestionResponse) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let qid = question_request_id.to_owned();
        Box::pin(async move { Err(DriverError::ApprovalConflict(qid)) })
    }
    /// Applies a permission mode update immediately on an active live session (`#4`).
    fn set_permission_mode(
        &self,
        _mode: ApprovalPermissionMode,
        _approval_policy: Option<String>,
        _sandbox_mode: Option<String>,
    ) -> BoxFuture<'_, Result<SessionReconfigureOutcome, DriverError>>
    {
        Box::pin(async { Ok(SessionReconfigureOutcome::Applied) })
    }
    /// Renames the active live session natively (e.g. Codex `thread/name/set`, Pi `set_session_name`, `#5`).
    fn rename_session(&self, _title: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async { Ok(()) })
    }
    /// Queries up-to-date context usage from the live agent session when supported (`#3`).
    fn refresh_context_usage(&self) -> BoxFuture<'_, Result<Option<ThreadContextUsage>, DriverError>>
    {
        Box::pin(async { Ok(None) })
    }
    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>;
}

/// Unified asynchronous seam implemented by `CodexAppServerDriver`, `AgyAcpDriver`,
/// and deterministic Fake drivers in tests.
pub trait AgentDriver: Send + Sync
{
    fn agent(&self) -> AgentKind;

    fn start_session(&self, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>;

    fn resume_session(
        &self,
        native_session_id: String,
        req: DriverStartRequest,
        events: mpsc::UnboundedSender<DriverEvent>,
    ) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>;
}

pub fn redact_driver_error(text: &str) -> String
{
    akmux_config::core::redaction::redact_text(text)
}
