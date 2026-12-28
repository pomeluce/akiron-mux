use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::domain::{AgentKind, ProjectId, ScheduledTaskId, SessionGroupId, ThreadId, WorktreeId};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GitDiffScope
{
    #[default]
    Uncommitted,
    Unstaged,
    Staged,
    LastTurn,
    Committed
    {
        sha: String,
    },
    Branch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommitInfo
{
    pub sha: String,
    pub short_sha: String,
    pub subject: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub committed_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffFileSummary
{
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
    pub status: String,
    #[serde(default)]
    pub staged: bool,
}

/// Formats an inline diff review comment into a deterministic structured Agent prompt
/// shared identically across GPUI Desktop and Expo Mobile (`spec.md` §7.2 / Step 2.2.3).
pub fn format_inline_review_prompt(file_path: &str, line_start: u32, line_end: u32, code_snippet: &str, comment: &str) -> String
{
    let range = if line_start == line_end {
        format!("L{line_start}")
    } else {
        format!("L{line_start}-L{line_end}")
    };
    let mut out = format!("Inline diff review comment on `{file_path}` ({range}):\n");
    if !code_snippet.trim().is_empty() {
        out.push_str("```\n");
        out.push_str(code_snippet.trim_end());
        out.push_str("\n```\n");
    }
    out.push_str("Requested change:\n");
    out.push_str(comment.trim());
    out
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserInputEvent
{
    MouseClick
    {
        x: f64,
        y: f64,
        #[serde(default)]
        button: Option<String>,
    },
    MouseMove
    {
        x: f64, y: f64
    },
    MouseWheel
    {
        x: f64, y: f64, delta_x: f64, delta_y: f64
    },
    KeyDown
    {
        key: String,
        #[serde(default)]
        text: Option<String>,
    },
    InsertText
    {
        text: String
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserViewportPreset
{
    #[default]
    Auto,
    Desktop,
    Tablet,
    Mobile,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserTabInfo
{
    pub tab_id: String,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSessionInfo
{
    pub session_id: String,
    pub scope_id: String,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub worktree_id: Option<WorktreeId>,
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub tabs: Vec<BrowserTabInfo>,
    #[serde(default)]
    pub agent_controlled: bool,
    #[serde(default)]
    pub human_takeover: bool,
    #[serde(default)]
    pub viewport: BrowserViewportPreset,
    #[serde(default)]
    pub local_proxy_url: Option<String>,
    /// Local shared-memory BGRA8888 frame path when powered by `akmux-cef-host` OSR (`60 FPS`, zero JPEG).
    #[serde(default)]
    pub shm_path: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserConsoleLevel
{
    #[default]
    Log,
    Info,
    Warning,
    Error,
    Debug,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserConsoleEntry
{
    pub level: BrowserConsoleLevel,
    pub message: String,
    pub timestamp: String,
    #[serde(default)]
    pub source_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserElementPick
{
    pub url: String,
    pub selector: String,
    pub tag_name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub rect: [f64; 4],
    #[serde(default)]
    pub styles: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserHistoryEntry
{
    pub url: String,
    #[serde(default)]
    pub title: String,
    pub visited_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserDownloadEntry
{
    pub id: String,
    pub file_name: String,
    pub path: String,
    #[serde(default)]
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleRunStatus
{
    #[default]
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScheduleRecurrence
{
    OneShot
    {
        run_at: String
    },
    Daily
    {
        hour: u8, minute: u8
    },
    Weekly
    {
        /// 1 = Monday .. 7 = Sunday
        weekdays: Vec<u8>,
        hour: u8,
        minute: u8,
    },
    Monthly
    {
        day_of_month: u8, hour: u8, minute: u8
    },
    Interval
    {
        every_seconds: u64
    },
    Cron
    {
        expression: String
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextRolloverPolicy
{
    #[default]
    KeepContinuous,
    PeriodicRollover
    {
        max_turns: u32
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ScheduleExecutionTarget
{
    FreshRun
    {
        #[serde(default)]
        project_id: Option<ProjectId>,
        #[serde(default)]
        group_id: Option<SessionGroupId>,
        #[serde(default = "default_true")]
        use_isolated_worktree: bool,
    },
    ThreadBound
    {
        thread_id: ThreadId,
        #[serde(default)]
        rollover: ContextRolloverPolicy,
    },
}

fn default_true() -> bool
{
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConcurrencyPolicy
{
    #[default]
    Skip,
    Queue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissedRunPolicy
{
    #[default]
    Skip,
    RunOnceOnWake,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnattendedPolicy
{
    #[default]
    ReadOnly,
    WorktreeSandbox,
    PauseOnApproval,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleNotificationPolicy
{
    #[default]
    Important,
    FailuresOnly,
    Silent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInspectionScope
{
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub lookback_hours: u32,
    #[serde(default)]
    pub project_ids: Vec<ProjectId>,
    #[serde(default)]
    pub group_ids: Vec<SessionGroupId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTask
{
    pub id: ScheduledTaskId,
    pub title: String,
    pub prompt_or_goal: String,
    pub agent: AgentKind,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    pub recurrence: ScheduleRecurrence,
    #[serde(default)]
    pub repeat_enabled: bool,
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub start_at: Option<String>,
    #[serde(default)]
    pub end_at: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub paused_reason: Option<String>,
    pub target: ScheduleExecutionTarget,
    #[serde(default)]
    pub concurrency: ConcurrencyPolicy,
    #[serde(default)]
    pub missed_run: MissedRunPolicy,
    #[serde(default)]
    pub unattended: UnattendedPolicy,
    #[serde(default)]
    pub notification_policy: ScheduleNotificationPolicy,
    #[serde(default)]
    pub max_duration_secs: u64,
    #[serde(default)]
    pub workspace_inspection: WorkspaceInspectionScope,
    #[serde(default)]
    pub enable_browser_mcp: bool,
    #[serde(default)]
    pub next_run_at: Option<String>,
    #[serde(default)]
    pub last_run_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleRunRecord
{
    pub id: String,
    pub task_id: ScheduledTaskId,
    pub task_title: String,
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub worktree_id: Option<WorktreeId>,
    pub status: ScheduleRunStatus,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    pub triggered_at: String,
    #[serde(default)]
    pub completed_at: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationInboxKind
{
    #[default]
    ScheduleRun,
    ScheduledTaskPaused,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationInboxItem
{
    pub id: String,
    pub kind: AutomationInboxKind,
    pub title: String,
    pub status: ScheduleRunStatus,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub task_id: Option<ScheduledTaskId>,
    #[serde(default)]
    pub needs_attention: bool,
    pub updated_at: String,
}
