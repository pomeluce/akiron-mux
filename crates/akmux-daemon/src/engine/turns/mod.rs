//! Turn execution lifecycle: queue advancement, turn completion, undo snapshots, and completion notifications.

mod events;
mod start;

use std::sync::Arc;

use akmux_protocol::*;

use super::DaemonEngine;
use crate::drivers::DriverTurnInput;
use crate::storage::now_rfc3339;

impl DaemonEngine
{
    pub(super) async fn advance_queued_turns(self: &Arc<Self>, thread_id: ThreadId, first_next: DriverTurnInput)
    {
        let mut pending = Some(first_next);
        while let Some(next_input) = pending.take() {
            let next_tid = next_input.turn_id.clone();
            if let Err(err) = self.try_start_turn_once(&thread_id, next_input).await {
                pending = self.handle_turn_finished(&thread_id, &next_tid, TurnStatus::Failed, Some(err.message)).await;
            }
        }
    }

    pub(super) async fn finish_turn_and_advance(self: &Arc<Self>, thread_id: &str, turn_id: &str, status: TurnStatus, error: Option<String>)
    {
        if let Some(next) = self.handle_turn_finished(thread_id, turn_id, status, error).await {
            self.advance_queued_turns(thread_id.to_owned(), next).await;
        }
    }

    pub(super) async fn handle_turn_finished(self: &Arc<Self>, thread_id: &str, turn_id: &str, status: TurnStatus, error: Option<String>) -> Option<DriverTurnInput>
    {
        let (finished_turn, finalized_items, pre_snap, attention, next_queued, remaining_queued, session_to_restart, live_session_for_usage) = {
            let mut live = self.live_threads.lock().ok()?;
            let st = live.get_mut(thread_id)?;
            let mut finalized = Vec::new();
            let turn = st.active_turn.take().map(|mut t| {
                t.status = status;
                t.completed_at = Some(now_rfc3339());
                t.error = error.clone();
                finalized = finalize_turn_items(&mut t, status, error.as_deref());
                t
            });
            let snap = st.pre_turn_snapshot.take();
            let att = st.attention.on_primary_turn_finished(status);
            let next = st.queue.finish_active();
            let remaining = if next.is_some() { Some(st.queue.queued_previews()) } else { None };
            let restart_sess = if st.restart_session_after_turn {
                st.restart_session_after_turn = false;
                st.session.take()
            } else {
                None
            };
            let usage_sess = st.session.clone();
            (turn, finalized, snap, att, next, remaining, restart_sess, usage_sess)
        };
        if let Some(queued_turns) = remaining_queued {
            self.events.publish(RpcEvent::ThreadQueueUpdated {
                thread_id: thread_id.to_owned(),
                queued_turns,
            });
        }
        if let Some(old_sess) = session_to_restart {
            let _ = old_sess.close().await;
        }
        for item in finalized_items {
            self.events.publish(RpcEvent::TimelineItemUpserted {
                thread_id: thread_id.to_owned(),
                turn_id: turn_id.to_owned(),
                item,
            });
        }
        if let Some(ref turn) = finished_turn {
            self.save_turn_logged(thread_id, turn);
        }
        // Publish TurnFinished + AttentionChanged + ThreadUpdated IMMEDIATELY so sidebar badges
        // never lag behind slow post-turn context usage RPCs or git diff snapshotting (`#6`).
        self.events.publish(RpcEvent::TurnFinished {
            thread_id: thread_id.to_owned(),
            turn_id: turn_id.to_owned(),
            status,
            error,
        });
        self.events.publish(RpcEvent::AttentionChanged {
            thread_id: thread_id.to_owned(),
            attention,
        });
        if let Ok(Some(mut thr)) = self.storage.get_thread(thread_id) {
            self.decorate_live_summaries(std::slice::from_mut(&mut thr.summary));
            self.events.publish(RpcEvent::ThreadUpdated(thr.summary));
        }
        if attention == AttentionState::Completion && status == TurnStatus::Completed {
            self.notify_completion_push(thread_id);
        }

        // Run post-turn usage refresh, git diff undo finalization, and native fingerprint sync asynchronously.
        let eng = self.clone();
        let tid_bg = thread_id.to_owned();
        let turn_id_bg = turn_id.to_owned();
        tokio::spawn(async move {
            if status == TurnStatus::Completed {
                if let Some(sess) = live_session_for_usage {
                    if let Ok(Some(mut fresh_usage)) = sess.refresh_context_usage().await {
                        if fresh_usage.used_tokens > 0 {
                            if let Ok(mut live) = eng.live_threads.lock() {
                                if let Some(st) = live.get_mut(&tid_bg) {
                                    if fresh_usage.context_window.is_none() {
                                        fresh_usage.context_window = st.last_context_usage.as_ref().and_then(|u| u.context_window);
                                    }
                                    st.last_context_usage = Some(fresh_usage.clone());
                                }
                            }
                            let _ = eng.storage.set_thread_context_usage(&tid_bg, &fresh_usage);
                            eng.events.publish(RpcEvent::ThreadUsageUpdated {
                                thread_id: tid_bg.clone(),
                                usage: fresh_usage,
                            });
                        }
                    }
                }
            }
            if let (Some(mut turn), Some(pre)) = (finished_turn, pre_snap) {
                let undo_store = eng.turn_undo.clone();
                let tid_for_undo = tid_bg.clone();
                let turn_id_for_undo = turn_id_bg.clone();
                let diff_items = tokio::task::spawn_blocking(move || undo_store.finalize_turn(&tid_for_undo, &turn_id_for_undo, &pre))
                    .await
                    .unwrap_or_default();
                if !diff_items.is_empty() {
                    let mut added_total = 0u32;
                    let mut deleted_total = 0u32;
                    for item in diff_items {
                        if let CanonicalTimelineItem::FileDiff { additions, deletions, .. } = &item {
                            added_total = added_total.saturating_add(*additions);
                            deleted_total = deleted_total.saturating_add(*deletions);
                        }
                        turn.upsert_item(item.clone());
                        eng.events.publish(RpcEvent::TimelineItemUpserted {
                            thread_id: tid_bg.clone(),
                            turn_id: turn_id_bg.clone(),
                            item,
                        });
                    }
                    eng.save_turn_logged(&tid_bg, &turn);
                    if let Ok(Some(mut thr)) = eng.storage.get_thread(&tid_bg) {
                        if added_total > 0 || deleted_total > 0 {
                            thr.summary.additions = thr.summary.additions.saturating_add(added_total);
                            thr.summary.deletions = thr.summary.deletions.saturating_add(deleted_total);
                            let _ = eng.storage.upsert_thread(&thr.summary, thr.model.as_deref(), thr.reasoning_effort.as_deref());
                        }
                        let cwd = thr.summary.cwd.clone();
                        eng.decorate_live_summaries(std::slice::from_mut(&mut thr.summary));
                        eng.events.publish(RpcEvent::ThreadUpdated(thr.summary));
                        eng.events.publish(RpcEvent::WorkspaceFilesChanged { cwd });
                    }
                }
            }
            eng.sync_native_fingerprint_after_own_turn(&tid_bg).await;
        });
        next_queued
    }

    async fn sync_native_fingerprint_after_own_turn(&self, thread_id: &str)
    {
        let Ok(Some(thread)) = self.storage.get_thread(thread_id) else {
            return;
        };
        let Some(native_id) = thread.summary.native_session_id else {
            return;
        };
        let key = NativeSessionKey {
            host_id: self.host_info.host_id.clone(),
            agent: thread.summary.agent,
            native_session_id: native_id.clone(),
        };
        let existing_row = self.storage.get_native_history_row(&key).ok().flatten();
        let scanner = self.scanner.clone();
        let agent = thread.summary.agent;
        let known_path = existing_row.as_ref().map(|r| std::path::PathBuf::from(&r.source_path));
        let probed = tokio::task::spawn_blocking(move || {
            let path = known_path.filter(|p| p.is_file()).or_else(|| scanner.resolve_native_source_path(agent, &native_id));
            let fp = path.as_deref().and_then(|p| crate::history::file_fingerprint(p).ok());
            (path, fp)
        })
        .await
        .ok();
        if let Some((path_opt, fp_opt)) = probed {
            self.refresh_watched_thread_fingerprint(thread_id, fp_opt);
            if let (Some(mut row), Some(path), Some((mtime_ns, size_bytes))) = (existing_row, path_opt, fp_opt) {
                row.source_path = path.to_string_lossy().into_owned();
                row.mtime_ns = mtime_ns;
                row.size_bytes = size_bytes;
                let _ = self.storage.upsert_native_history_row(&row);
            }
        }
    }

    pub(super) fn notify_completion_push(&self, thread_id: &str)
    {
        let title = self
            .storage
            .get_thread(thread_id)
            .ok()
            .flatten()
            .map(|t| t.summary.title)
            .unwrap_or_else(|| "Task completed".into());
        self.push.notify(
            &self.storage,
            self.clock.as_ref(),
            &self.host_info.host_id,
            &self.host_info.display_name,
            PushEventKind::CompletionAttention,
            title,
            Some("Agent turn completed".into()),
            Some(thread_id.to_owned()),
            None,
            None,
        );
    }
}

/// Reconciles any in-progress compaction, tool call, or subagent items when a turn terminates
/// (completed, cancelled, failed, or crashed) so no stale `Running` indicators remain persisted.
pub(super) fn finalize_turn_items(turn: &mut Turn, status: TurnStatus, error: Option<&str>) -> Vec<CanonicalTimelineItem>
{
    let mut updated = Vec::new();
    let target_status = match status {
        TurnStatus::Completed => ToolCallStatus::Completed,
        TurnStatus::Cancelled => ToolCallStatus::Cancelled,
        TurnStatus::Failed => ToolCallStatus::Failed,
        _ => return updated,
    };
    for item in &mut turn.items {
        match item {
            CanonicalTimelineItem::ContextCompaction {
                status: item_status,
                error: item_err,
                ..
            } if matches!(*item_status, ToolCallStatus::Pending | ToolCallStatus::Running) => {
                *item_status = target_status;
                if target_status == ToolCallStatus::Failed && item_err.is_none() {
                    *item_err = error.map(ToOwned::to_owned);
                }
                updated.push(item.clone());
            }
            CanonicalTimelineItem::ToolCall { status: item_status, .. } | CanonicalTimelineItem::SubagentRun { status: item_status, .. }
                if matches!(*item_status, ToolCallStatus::Pending | ToolCallStatus::Running) && matches!(status, TurnStatus::Cancelled | TurnStatus::Failed) =>
            {
                *item_status = target_status;
                updated.push(item.clone());
            }
            CanonicalTimelineItem::ApprovalRequest { resolution, .. } if resolution.is_none() => {
                *resolution = Some(ApprovalResolution {
                    option_id: if status == TurnStatus::Completed { "allow_once".into() } else { "cancel".into() },
                    resolved_at: now_rfc3339(),
                    resolved_by: Some("system".into()),
                    note: None,
                });
                updated.push(item.clone());
            }
            CanonicalTimelineItem::UserQuestionRequest { resolution, .. } if resolution.is_none() => {
                *resolution = Some(QuestionResolution {
                    answers: Vec::new(),
                    cancelled: true,
                    resolved_at: now_rfc3339(),
                    resolved_by: Some("system".into()),
                });
                updated.push(item.clone());
            }
            _ => {}
        }
    }
    updated
}
