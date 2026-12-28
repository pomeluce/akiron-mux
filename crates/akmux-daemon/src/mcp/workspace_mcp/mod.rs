//! Built-in strictly Read-Only **Workspace Inspection MCP Server** (`spec.md` §9.3 / PLAN Step 2.5).
//!
//! Security & scope invariants:
//! - Strictly read-only (ONLY 3 inspection tools; zero write/delete/exec tools)
//! - Explicitly opt-in per Thread / ScheduledTask (`WorkspaceInspectionScope.enabled == true`)
//! - Current Host scope ONLY (`host_id`) — never queries other Hosts implicitly
//! - Strict project/group scope enforcement on Threads, Projects, AND Schedule Runs
//! - Fail-closed RFC3339 timestamp filtering & lookback clamping
//! - Every returned string passes through `redact_text` + user-path redaction
//! - Blocking Git queries offloaded via `tokio::task::spawn_blocking`

mod handlers;
#[cfg(test)]
mod tests;

use akmux_protocol::*;
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};

use crate::drivers::BoxFuture;
use crate::mcp::McpToolHandler;
use crate::storage::DaemonStorage;

pub const DEFAULT_TOKEN_BUDGET_CHARS: usize = 12_000;

#[derive(Clone)]
pub struct WorkspaceInspectionMcpServer
{
    pub(super) host_id: HostId,
    pub(super) storage: DaemonStorage,
    pub(super) scope: WorkspaceInspectionScope,
    pub(super) enabled_agents: std::collections::BTreeSet<AgentKind>,
    pub(super) budget_chars: usize,
}

impl WorkspaceInspectionMcpServer
{
    pub fn new(host_id: impl Into<HostId>, storage: DaemonStorage, scope: WorkspaceInspectionScope) -> Self
    {
        Self {
            host_id: host_id.into(),
            storage,
            scope,
            enabled_agents: AgentKind::ALL.into_iter().collect(),
            budget_chars: DEFAULT_TOKEN_BUDGET_CHARS,
        }
    }

    pub fn with_enabled_agents(mut self, agents: std::collections::BTreeSet<AgentKind>) -> Self
    {
        self.enabled_agents = agents;
        self
    }

    pub fn with_budget_chars(mut self, budget_chars: usize) -> Self
    {
        self.budget_chars = budget_chars.max(256);
        self
    }

    pub(super) fn require_enabled(&self) -> Result<(), (i64, String)>
    {
        if !self.scope.enabled {
            return Err((-32001, "Workspace Inspection MCP is not authorized for this thread or scheduled task".into()));
        }
        Ok(())
    }

    pub(super) fn is_unrestricted(&self) -> bool
    {
        self.scope.project_ids.is_empty() && self.scope.group_ids.is_empty()
    }

    pub(super) fn project_in_scope(&self, project_id: &str) -> bool
    {
        if self.is_unrestricted() {
            return true;
        }
        // If caller is scoped ONLY to Session Groups (group_ids non-empty, project_ids empty),
        // Projects are explicitly out of scope!
        self.scope.project_ids.iter().any(|pid| pid == project_id)
    }

    pub(super) fn group_in_scope(&self, group_id: &str) -> bool
    {
        if self.is_unrestricted() {
            return true;
        }
        self.scope.group_ids.iter().any(|gid| gid == group_id)
    }

    pub(super) fn thread_in_scope(&self, t: &ThreadSummary, cutoff: Option<DateTime<Utc>>) -> bool
    {
        if t.host_id != self.host_id || !self.enabled_agents.contains(&t.agent) {
            return false;
        }
        if let Some(min_ts) = cutoff {
            // Fail closed on unparseable timestamps
            let Ok(ts) = DateTime::parse_from_rfc3339(&t.updated_at) else {
                return false;
            };
            if ts.with_timezone(&Utc) < min_ts {
                return false;
            }
        }
        if self.is_unrestricted() {
            return true;
        }
        let matches_proj = t.project_id.as_deref().is_some_and(|pid| self.project_in_scope(pid));
        let matches_grp = t.group_id.as_deref().is_some_and(|gid| self.group_in_scope(gid));
        matches_proj || matches_grp
    }

    pub(super) fn effective_hours(&self, requested_hours: Option<u64>) -> Option<u64>
    {
        let scope_hours = if self.scope.lookback_hours > 0 {
            Some(u64::from(self.scope.lookback_hours))
        } else {
            None
        };
        match (scope_hours, requested_hours) {
            (Some(s), Some(r)) => Some(s.min(r)),
            (Some(s), None) => Some(s),
            (None, Some(r)) => Some(r),
            (None, None) => None,
        }
    }

    pub(super) fn effective_cutoff(&self, requested_hours: Option<u64>) -> Option<DateTime<Utc>>
    {
        self.effective_hours(requested_hours).map(|h| Utc::now() - Duration::hours(h as i64))
    }
}

impl McpToolHandler for WorkspaceInspectionMcpServer
{
    fn server_name(&self) -> &'static str
    {
        "akmux-workspace-inspection-mcp"
    }

    fn list_tools(&self) -> Vec<Value>
    {
        vec![
            json!({
                "name": "akmux_list_threads",
                "description": "Read-only listing of threads on the current Host filtered by time window, space, group, project, or agent",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "since_hours": { "type": "integer" },
                        "space": { "type": "string" },
                        "group_id": { "type": "string" },
                        "project_id": { "type": "string" },
                        "agent": { "type": "string" },
                        "offset": { "type": "integer" },
                        "limit": { "type": "integer" }
                    }
                }
            }),
            json!({
                "name": "akmux_get_thread_summary",
                "description": "Read-only redacted summary of a thread (title, modified files, turn excerpts)",
                "inputSchema": {
                    "type": "object",
                    "required": ["thread_id"],
                    "properties": { "thread_id": { "type": "string" } }
                }
            }),
            json!({
                "name": "akmux_list_project_activity",
                "description": "Read-only summary of recent Git commits, worktrees, and automation runs on the current Host",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "since_hours": { "type": "integer" },
                        "project_id": { "type": "string" }
                    }
                }
            }),
        ]
    }

    fn call_tool(&self, name: &str, args: Value) -> BoxFuture<'_, Result<Value, (i64, String)>>
    {
        let tool_name = name.to_owned();
        let this = self.clone();
        Box::pin(async move {
            match tool_name.as_str() {
                "akmux_list_threads" => this.handle_list_threads(args),
                "akmux_get_thread_summary" => this.handle_get_thread_summary(args),
                "akmux_list_project_activity" => tokio::task::spawn_blocking(move || this.handle_list_project_activity_sync(args))
                    .await
                    .map_err(|e| (-32000, format!("blocking task failed: {e}")))?,
                other => Err((-32601, format!("unknown read-only workspace inspection tool: {other}"))),
            }
        })
    }
}
