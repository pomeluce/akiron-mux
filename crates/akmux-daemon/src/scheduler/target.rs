use std::sync::Arc;
use std::time::Duration;

use akmux_protocol::*;
use chrono::{DateTime, Duration as ChronoDuration, Utc};

use crate::engine::DaemonEngine;

impl DaemonEngine
{
    /// Dual-insurance cross-agent session digest injected before scheduled task execution (`#6`):
    /// collects recent redacted thread summaries across ALL enabled Agents (Codex, Antigravity, Pi)
    /// within the configured lookback window and optional project/group scope.
    pub(super) fn build_cross_agent_session_digest(&self, scope: &WorkspaceInspectionScope) -> String
    {
        use akmux_config::core::redaction::redact_text;

        let enabled = self.enabled_agents_set();
        let Ok(all_threads) = self.storage.list_threads(false) else {
            return String::new();
        };
        let cutoff = if scope.lookback_hours > 0 {
            Some(self.clock.now_utc() - ChronoDuration::hours(i64::from(scope.lookback_hours)))
        } else {
            None
        };
        let unrestricted = scope.project_ids.is_empty() && scope.group_ids.is_empty();

        let mut lines = Vec::new();
        let mut used = 0usize;
        const MAX_DIGEST_CHARS: usize = 6_000;

        for t in all_threads {
            if t.host_id != self.host_info.host_id || !enabled.contains(&t.agent) {
                continue;
            }
            if let Some(min_ts) = cutoff {
                let Ok(ts) = DateTime::parse_from_rfc3339(&t.updated_at) else { continue };
                if ts.with_timezone(&Utc) < min_ts {
                    continue;
                }
            }
            if !unrestricted {
                let in_proj = t.project_id.as_deref().is_some_and(|pid| scope.project_ids.iter().any(|p| p == pid));
                let in_grp = t.group_id.as_deref().is_some_and(|gid| scope.group_ids.iter().any(|g| g == gid));
                if !in_proj && !in_grp {
                    continue;
                }
            }
            let snippet = self
                .storage
                .get_thread(&t.id)
                .ok()
                .flatten()
                .and_then(|full| full.turns.last().map(extract_turn_summary))
                .filter(|s| !s.is_empty())
                .map(|s| redact_text(&s))
                .unwrap_or_default();
            let short_snip: String = snippet.chars().take(200).collect();
            let row = if short_snip.is_empty() {
                format!("- [{}] {} (id={}, updated={})", t.agent.display_name(), redact_text(&t.title), t.id, t.updated_at)
            } else {
                format!(
                    "- [{}] {} (id={}, updated={}): {}",
                    t.agent.display_name(),
                    redact_text(&t.title),
                    t.id,
                    t.updated_at,
                    short_snip
                )
            };
            if used + row.len() > MAX_DIGEST_CHARS {
                break;
            }
            used += row.len();
            lines.push(row);
            if lines.len() >= 25 {
                break;
            }
        }
        if lines.is_empty() {
            return String::new();
        }
        format!(
            "[AkironMux Cross-Agent Session Context (read-only snapshot across enabled agents; full details also available via Workspace Inspection MCP)]\n{}",
            lines.join("\n")
        )
    }

    pub(super) async fn resolve_schedule_target(self: &Arc<Self>, task: &mut ScheduledTask) -> Result<(Option<ThreadId>, Option<WorktreeId>, Option<String>), RpcError>
    {
        let now_str = self.clock.now_utc().to_rfc3339();
        match task.target.clone() {
            ScheduleExecutionTarget::FreshRun {
                project_id,
                group_id,
                use_isolated_worktree,
            } => {
                if let Some(pid) = &project_id {
                    let exists = self.storage.list_projects().map_err(crate::engine::map_storage_err)?.iter().any(|p| &p.id == pid);
                    if !exists {
                        task.enabled = false;
                        task.paused_reason = Some("Associated project was removed".into());
                        task.updated_at = now_str;
                        let _ = self.storage.save_scheduled_task(task);
                        return Err(RpcError::new(RpcErrorCode::NotFound, "associated project removed; task paused").with_diagnostic(DiagnosticCode::SchedulePausedOrphan));
                    }
                }
                let space = if project_id.is_some() { ThreadSpace::Project } else { ThreadSpace::Session };
                let use_wt = project_id.is_some() && (use_isolated_worktree || task.unattended == UnattendedPolicy::WorktreeSandbox);
                let created = self
                    .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
                        agent: task.agent,
                        title: Some(format!("[Auto] {}", task.title)),
                        space,
                        group_id,
                        project_id,
                        create_subdir: false,
                        use_worktree: use_wt,
                        worktree_branch: None,
                        model: task.model.clone(),
                        reasoning_effort: task.reasoning_effort.clone(),
                        permission_mode: None,
                    })))
                    .await?;
                match created {
                    RpcResponse::Thread(t) => Ok((Some(t.summary.id), t.summary.worktree_id, None)),
                    _ => Err(RpcError::new(RpcErrorCode::Internal, "failed to create scheduled thread")),
                }
            }
            ScheduleExecutionTarget::ThreadBound { thread_id, rollover } => {
                let bound = self.storage.get_thread(&thread_id).map_err(crate::engine::map_storage_err)?;
                let Some(thread) = bound else {
                    task.enabled = false;
                    task.paused_reason = Some("Bound thread was deleted".into());
                    task.updated_at = now_str;
                    let _ = self.storage.save_scheduled_task(task);
                    return Err(RpcError::new(RpcErrorCode::NotFound, "bound thread deleted; task paused").with_diagnostic(DiagnosticCode::SchedulePausedOrphan));
                };
                if thread.summary.archived {
                    task.enabled = false;
                    task.paused_reason = Some("Bound thread was archived".into());
                    task.updated_at = now_str;
                    let _ = self.storage.save_scheduled_task(task);
                    return Err(RpcError::new(RpcErrorCode::Conflict, "bound thread archived; task paused").with_diagnostic(DiagnosticCode::SchedulePausedOrphan));
                }

                if let ContextRolloverPolicy::PeriodicRollover { max_turns } = rollover {
                    if max_turns > 0 && thread.turns.len() as u32 >= max_turns {
                        let seed = thread
                            .turns
                            .last()
                            .map(extract_turn_summary)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| format!("Previous thread `{}` ({} turns)", thread.summary.title, thread.turns.len()));
                        let created = self
                            .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
                                agent: thread.summary.agent,
                                title: Some(format!("{} (Rollover)", thread.summary.title)),
                                space: thread.summary.space,
                                group_id: thread.summary.group_id.clone(),
                                project_id: thread.summary.project_id.clone(),
                                create_subdir: false,
                                use_worktree: thread.summary.worktree_id.is_some(),
                                worktree_branch: None,
                                model: thread.model.clone(),
                                reasoning_effort: thread.reasoning_effort.clone(),
                                permission_mode: Some(thread.permission_mode),
                            })))
                            .await?;
                        if let RpcResponse::Thread(new_thr) = created {
                            let seed_turn = Turn {
                                id: format!("seed-{}", uuid::Uuid::new_v4()),
                                parent_turn_id: None,
                                branch_info: None,
                                status: TurnStatus::Completed,
                                started_at: now_str.clone(),
                                completed_at: Some(now_str.clone()),
                                items: vec![CanonicalTimelineItem::SystemNotice {
                                    id: format!("notice-{}", uuid::Uuid::new_v4()),
                                    level: NoticeLevel::Info,
                                    message: format!("Rolled over from thread `{}` ({} turns). Previous summary: {}", thread.summary.id, thread.turns.len(), seed),
                                    code: None,
                                }],
                                error: None,
                            };
                            let _ = self.storage.save_turn(&new_thr.summary.id, &seed_turn);
                            task.target = ScheduleExecutionTarget::ThreadBound {
                                thread_id: new_thr.summary.id.clone(),
                                rollover,
                            };
                            task.updated_at = now_str;
                            let _ = self.storage.save_scheduled_task(task);
                            // Also pass `Some(seed)` so the new Agent session receives the prior summary directly in its first prompt!
                            return Ok((Some(new_thr.summary.id), new_thr.summary.worktree_id, Some(seed)));
                        }
                    }
                }

                Ok((Some(thread.summary.id), thread.summary.worktree_id, None))
            }
        }
    }

    pub(super) async fn wait_for_turn_completion(&self, thread_id: &str, turn_id: &str, timeout: Duration) -> Result<(TurnStatus, Option<String>, String), RpcError>
    {
        let mut rx = self.events.subscribe();
        let deadline = tokio::time::Instant::now() + timeout;

        if let Some(done) = self.check_turn_finished_in_storage(thread_id, turn_id) {
            return Ok(done);
        }

        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(RpcError::new(RpcErrorCode::Timeout, format!("turn `{turn_id}` timed out after {timeout:?}")));
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Ok(env)) => {
                    if let RpcEvent::TurnFinished {
                        thread_id: tid,
                        turn_id: finished_tid,
                        status,
                        error,
                    } = env.event
                    {
                        if tid == thread_id && finished_tid == turn_id {
                            let summary = self
                                .storage
                                .get_thread(thread_id)
                                .ok()
                                .flatten()
                                .and_then(|t| t.turns.into_iter().find(|x| x.id == turn_id))
                                .map(|t| extract_turn_summary(&t))
                                .unwrap_or_default();
                            return Ok((status, error, summary));
                        }
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {
                    if let Some(done) = self.check_turn_finished_in_storage(thread_id, turn_id) {
                        return Ok(done);
                    }
                }
                Err(_) => {
                    return Err(RpcError::new(RpcErrorCode::Timeout, format!("turn `{turn_id}` timed out after {timeout:?}")));
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                    return Err(RpcError::new(RpcErrorCode::Internal, "event stream closed"));
                }
            }
        }
    }

    fn check_turn_finished_in_storage(&self, thread_id: &str, turn_id: &str) -> Option<(TurnStatus, Option<String>, String)>
    {
        let thr = self.storage.get_thread(thread_id).ok()??;
        let turn = thr.turns.iter().find(|t| t.id == turn_id)?;
        if matches!(turn.status, TurnStatus::Completed | TurnStatus::Failed | TurnStatus::Cancelled) {
            Some((turn.status, turn.error.clone(), extract_turn_summary(turn)))
        } else {
            None
        }
    }
}

pub(crate) fn extract_turn_summary(turn: &Turn) -> String
{
    let mut parts = Vec::new();
    for item in &turn.items {
        if let CanonicalTimelineItem::AssistantMarkdown { markdown, .. } = item {
            if !markdown.trim().is_empty() {
                parts.push(markdown.trim().to_owned());
            }
        }
    }
    parts.join("\n\n")
}
