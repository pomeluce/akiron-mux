use serde::{Deserialize, Serialize};

use crate::automation::AutomationInboxItem;
use crate::domain::*;
use crate::provider::AgentProviderSnapshot;
use crate::workspace::{AntigravityGlobalModelConfig, SkillEntryDto};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RpcEvent
{
    HostStatusChanged
    {
        status: HostStatus,
        #[serde(default)]
        reason: Option<String>,
    },
    SessionGroupsUpdated
    {
        groups: Vec<SessionGroup>,
    },
    ProjectsUpdated
    {
        projects: Vec<Project>,
    },
    ThreadUpdated(ThreadSummary),
    ThreadDeleted
    {
        thread_id: ThreadId,
    },
    TurnStarted
    {
        thread_id: ThreadId,
        turn: Turn,
    },
    TimelineItemUpserted
    {
        thread_id: ThreadId,
        turn_id: TurnId,
        item: CanonicalTimelineItem,
    },
    TimelineTextDelta
    {
        thread_id: ThreadId,
        turn_id: TurnId,
        item_id: String,
        is_reasoning: bool,
        delta: String,
    },
    TurnFinished
    {
        thread_id: ThreadId,
        turn_id: TurnId,
        status: TurnStatus,
        #[serde(default)]
        error: Option<String>,
    },
    ThreadQueueUpdated
    {
        thread_id: ThreadId,
        #[serde(default)]
        queued_turns: Vec<QueuedTurnPreview>,
    },
    AttentionChanged
    {
        thread_id: ThreadId,
        attention: AttentionState,
    },
    ProviderSnapshotsUpdated
    {
        snapshots: Vec<AgentProviderSnapshot>,
    },
    AutomationInboxUpdated
    {
        items: Vec<AutomationInboxItem>,
    },
    EnabledAgentsUpdated
    {
        agents: Vec<AgentKind>,
    },
    SkillsUpdated
    {
        skills: Vec<SkillEntryDto>,
    },
    ThreadsSnapshotReplaced
    {
        threads: Vec<ThreadSummary>,
    },
    ThreadUsageUpdated
    {
        thread_id: ThreadId,
        usage: ThreadContextUsage,
    },
    AntigravityModelConfigUpdated
    {
        config: AntigravityGlobalModelConfig,
    },
    TerminalOutput
    {
        session_id: String,
        data_base64: String,
    },
    TerminalExited
    {
        session_id: String,
        #[serde(default)]
        exit_code: Option<i32>,
    },
    WorkspaceFilesChanged
    {
        cwd: String,
    },
}
