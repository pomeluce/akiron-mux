use std::path::Path;

use akmux_config::core::redaction::redact_text;
use akmux_protocol::*;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::WorkspaceInspectionMcpServer;

impl WorkspaceInspectionMcpServer
{
    pub(super) fn handle_list_threads(&self, args: Value) -> Result<Value, (i64, String)>
    {
        self.require_enabled()?;
        let since_hours = args.get("since_hours").and_then(Value::as_u64);
        let space_filter = args.get("space").and_then(Value::as_str);
        let group_filter = args.get("group_id").and_then(Value::as_str);
        let project_filter = args.get("project_id").and_then(Value::as_str);
        let agent_filter = args.get("agent").and_then(Value::as_str);
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25).min(100) as usize;

        let cutoff = self.effective_cutoff(since_hours);
        let all = self.storage.list_threads(false).map_err(|e| (-32000, e.to_string()))?;

        let filtered: Vec<ThreadSummary> = all
            .into_iter()
            .filter(|t| self.thread_in_scope(t, cutoff))
            .filter(|t| space_filter.is_none_or(|s| format!("{:?}", t.space).eq_ignore_ascii_case(s)))
            .filter(|t| group_filter.is_none_or(|g| t.group_id.as_deref() == Some(g)))
            .filter(|t| project_filter.is_none_or(|p| t.project_id.as_deref() == Some(p)))
            .filter(|t| agent_filter.is_none_or(|a| t.agent.key().eq_ignore_ascii_case(a)))
            .collect();

        let total = filtered.len();
        let mut items = Vec::new();
        let mut used_chars = 0usize;
        let mut truncated = false;

        for t in filtered.into_iter().skip(offset).take(limit) {
            let entry = json!({
                "id": t.id,
                "agent": t.agent.key(),
                "space": t.space,
                "title": redact_text(&t.title),
                "group_id": t.group_id,
                "project_id": t.project_id,
                "worktree_id": t.worktree_id,
                "updated_at": t.updated_at
            });
            let est = entry.to_string().len();
            if !items.is_empty() && used_chars + est > self.budget_chars {
                truncated = true;
                break;
            }
            used_chars += est;
            items.push(entry);
        }

        let next_offset = if offset + items.len() < total { Some(offset + items.len()) } else { None };
        Ok(json!({
            "host_id": self.host_id,
            "total": total,
            "offset": offset,
            "truncated": truncated || next_offset.is_some(),
            "next_offset": next_offset,
            "threads": items
        }))
    }

    pub(super) fn handle_get_thread_summary(&self, args: Value) -> Result<Value, (i64, String)>
    {
        self.require_enabled()?;
        let thread_id = args
            .get("thread_id")
            .and_then(Value::as_str)
            .ok_or((-32602, "missing required parameter `thread_id`".into()))?;
        let thread = self
            .storage
            .get_thread(thread_id)
            .map_err(|e| (-32000, e.to_string()))?
            .ok_or((-32004, format!("thread `{thread_id}` not found")))?;

        let cutoff = self.effective_cutoff(None);
        if !self.thread_in_scope(&thread.summary, cutoff) {
            return Err((-32003, format!("thread `{thread_id}` is outside authorized inspection scope")));
        }

        let mut modified_files = Vec::new();
        let mut turn_highlights = Vec::new();
        let mut used_chars = 0usize;
        let mut truncated = false;

        for turn in &thread.turns {
            let mut user_msg = String::new();
            let mut assistant_msg = String::new();
            for item in &turn.items {
                match item {
                    CanonicalTimelineItem::UserMessage { text, .. } => {
                        user_msg = redact_text(text);
                    }
                    CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => {
                        assistant_msg.push_str(&redact_text(markdown));
                    }
                    CanonicalTimelineItem::FileDiff { path, .. } => {
                        let safe_p = redact_text(path);
                        if !modified_files.contains(&safe_p) {
                            modified_files.push(safe_p);
                        }
                    }
                    _ => {}
                }
            }
            let entry = json!({
                "turn_id": turn.id,
                "status": turn.status,
                "user": truncate_chars(&user_msg, 300),
                "assistant": truncate_chars(&assistant_msg, 600),
            });
            let est = entry.to_string().len();
            if !turn_highlights.is_empty() && used_chars + est > self.budget_chars {
                truncated = true;
                break;
            }
            used_chars += est;
            turn_highlights.push(entry);
        }

        Ok(json!({
            "host_id": self.host_id,
            "thread_id": thread.summary.id,
            "agent": thread.summary.agent.key(),
            "title": redact_text(&thread.summary.title),
            "space": thread.summary.space,
            "updated_at": thread.summary.updated_at,
            "modified_files": modified_files,
            "turn_count": thread.turns.len(),
            "truncated": truncated,
            "turns": turn_highlights
        }))
    }

    pub(super) fn handle_list_project_activity_sync(&self, args: Value) -> Result<Value, (i64, String)>
    {
        self.require_enabled()?;
        let requested_hours = args.get("since_hours").and_then(Value::as_u64).unwrap_or(24);
        let effective_hours = self.effective_hours(Some(requested_hours)).unwrap_or(requested_hours);
        let project_filter = args.get("project_id").and_then(Value::as_str);
        let cutoff = self.effective_cutoff(Some(requested_hours));

        let projects = self.storage.list_projects().map_err(|e| (-32000, e.to_string()))?;
        let tasks = self.storage.list_scheduled_tasks().unwrap_or_default();
        let runs = self.storage.list_schedule_runs(50).unwrap_or_default();

        let mut activity = Vec::new();
        let mut used_chars = 0usize;
        let mut truncated = false;

        for proj in projects {
            if !self.project_in_scope(&proj.id) {
                continue;
            }
            if project_filter.is_some_and(|pf| pf != proj.id) {
                continue;
            }
            let worktrees = self.storage.list_worktrees(Some(&proj.id)).unwrap_or_default();
            let commits = recent_git_commits(Path::new(&proj.root_path), effective_hours);
            let entry = json!({
                "project_id": proj.id,
                "name": redact_text(&proj.name),
                "worktree_count": worktrees.len(),
                "recent_commits": commits,
            });
            let est = entry.to_string().len();
            if !activity.is_empty() && used_chars + est > self.budget_chars {
                truncated = true;
                break;
            }
            used_chars += est;
            activity.push(entry);
        }

        // Filter schedule runs strictly against enabled Agents AND scope (`H2`)
        let allowed_task_ids: std::collections::HashSet<String> = tasks
            .iter()
            .filter(|t| {
                if !self.enabled_agents.contains(&t.agent) {
                    return false;
                }
                if self.is_unrestricted() {
                    return true;
                }
                match &t.target {
                    ScheduleExecutionTarget::FreshRun { project_id, group_id, .. } => {
                        project_id.as_deref().is_some_and(|pid| self.project_in_scope(pid)) || group_id.as_deref().is_some_and(|gid| self.group_in_scope(gid))
                    }
                    ScheduleExecutionTarget::ThreadBound { thread_id, .. } => self
                        .storage
                        .get_thread(thread_id)
                        .ok()
                        .flatten()
                        .is_some_and(|thr| self.thread_in_scope(&thr.summary, None)),
                }
            })
            .map(|t| t.id.clone())
            .collect();

        let recent_runs: Vec<Value> = runs
            .into_iter()
            .filter(|r| allowed_task_ids.contains(&r.task_id))
            .filter(|r| {
                cutoff.is_none_or(|min_ts| {
                    // Fail closed on unparseable timestamps
                    DateTime::parse_from_rfc3339(&r.triggered_at).map(|ts| ts.with_timezone(&Utc) >= min_ts).unwrap_or(false)
                })
            })
            .take(15)
            .map(|r| {
                json!({
                    "task_id": r.task_id,
                    "title": redact_text(&r.task_title),
                    "status": r.status,
                    "summary": redact_text(&truncate_chars(&r.summary, 240)),
                    "triggered_at": r.triggered_at
                })
            })
            .collect();

        Ok(json!({
            "host_id": self.host_id,
            "since_hours": effective_hours,
            "truncated": truncated,
            "projects": activity,
            "recent_schedule_runs": recent_runs
        }))
    }
}

fn recent_git_commits(repo_dir: &Path, since_hours: u64) -> Vec<String>
{
    if !repo_dir.exists() {
        return Vec::new();
    }
    let since_arg = format!("--since={since_hours} hours ago");
    let Ok(out) = crate::process_util::std_background_command("git")
        .args(["log", &since_arg, "-n", "15", "--pretty=format:%h %s"])
        .current_dir(repo_dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| redact_text(line.trim()))
        .filter(|s| !s.is_empty())
        .collect()
}

fn truncate_chars(s: &str, max_chars: usize) -> String
{
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push('…');
    out
}
