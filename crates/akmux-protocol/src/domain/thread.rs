use serde::{Deserialize, Serialize};

use super::{
    AgentKind, AttachmentRef, AttentionState, BrowserAnnotation, CanonicalTimelineItem, HostId, PendingInteractionKind, ProjectId, SessionGroupId, ThreadId, ThreadSpace, TurnId,
    TurnStatus, WorktreeId,
};

/// ChatGPT-style sibling branch metadata attached to a `Turn` at a fork point.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnBranchInfo
{
    /// 1-based ordinal of this turn among its sibling branches (e.g. `2` in `2 / 3`).
    pub sibling_index: usize,
    /// Total number of sibling branches at this fork point (`>= 2`).
    pub sibling_count: usize,
    #[serde(default)]
    pub prev_turn_id: Option<TurnId>,
    #[serde(default)]
    pub next_turn_id: Option<TurnId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn
{
    pub id: TurnId,
    #[serde(default)]
    pub parent_turn_id: Option<TurnId>,
    #[serde(default)]
    pub branch_info: Option<TurnBranchInfo>,
    #[serde(default)]
    pub status: TurnStatus,
    pub started_at: String,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub items: Vec<CanonicalTimelineItem>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Turn
{
    /// Single source of truth for upserting a timeline item (shared by daemon & clients).
    pub fn upsert_item(&mut self, item: CanonicalTimelineItem)
    {
        if let Some(existing) = self.items.iter_mut().find(|i| i.id() == item.id()) {
            *existing = item;
        } else {
            self.items.push(item);
        }
    }

    /// Single source of truth for appending streaming reasoning/markdown text deltas.
    pub fn append_text_delta(&mut self, item_id: &str, is_reasoning: bool, delta: &str)
    {
        if let Some(existing) = self.items.iter_mut().find(|i| i.id() == item_id) {
            match existing {
                CanonicalTimelineItem::Reasoning { content_markdown, .. } if is_reasoning => {
                    content_markdown.push_str(delta);
                    return;
                }
                CanonicalTimelineItem::AssistantMarkdown { markdown, .. } if !is_reasoning => {
                    markdown.push_str(delta);
                    return;
                }
                _ => {}
            }
        }
        if is_reasoning {
            self.items.push(CanonicalTimelineItem::Reasoning {
                id: item_id.to_owned(),
                summary: String::new(),
                content_markdown: delta.to_owned(),
                collapsed_by_default: true,
            });
        } else {
            self.items.push(CanonicalTimelineItem::AssistantMarkdown {
                id: item_id.to_owned(),
                markdown: delta.to_owned(),
            });
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadSummary
{
    pub id: ThreadId,
    pub host_id: HostId,
    pub agent: AgentKind,
    #[serde(default)]
    pub native_session_id: Option<String>,
    pub title: String,
    pub cwd: String,
    #[serde(default)]
    pub space: ThreadSpace,
    #[serde(default)]
    pub group_id: Option<SessionGroupId>,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub worktree_id: Option<WorktreeId>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub read_only_history: bool,
    #[serde(default)]
    pub is_live: bool,
    #[serde(default)]
    pub active_turn_status: Option<TurnStatus>,
    #[serde(default)]
    pub attention: AttentionState,
    #[serde(default)]
    pub pending_interaction: Option<PendingInteractionKind>,
    #[serde(default)]
    pub scheduled_task_count: u32,
    #[serde(default)]
    pub next_schedule_run_at: Option<String>,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadContextUsage
{
    #[serde(default)]
    pub used_tokens: u64,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub cached_tokens: Option<u64>,
    #[serde(default)]
    pub estimated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalPermissionMode
{
    /// Read-only / planning mode — prevents edits and unsafe commands.
    Plan,
    /// Interactive mode — asks approval before edits and risky commands.
    Ask,
    /// Default auto mode — automatically approves file edits inside the workspace while asking for external/destructive actions.
    #[default]
    AutoEdit,
    /// Full autonomous access without interactive approval prompts.
    FullAccess,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueuedTurnPreview
{
    pub turn_id: TurnId,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
    #[serde(default)]
    pub browser_annotations: Vec<BrowserAnnotation>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thread
{
    pub summary: ThreadSummary,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub permission_mode: ApprovalPermissionMode,
    #[serde(default)]
    pub turns: Vec<Turn>,
    #[serde(default)]
    pub queued_turn_count: u32,
    #[serde(default)]
    pub queued_turns: Vec<QueuedTurnPreview>,
    #[serde(default)]
    pub last_event_seq: u64,
    #[serde(default)]
    pub context_usage: Option<ThreadContextUsage>,
    #[serde(default)]
    pub locked_in_other_app: bool,
    #[serde(default)]
    pub locked_by_app: Option<String>,
}
