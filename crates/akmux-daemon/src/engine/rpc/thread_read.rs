//! RPC handler for `GetThread` plus live native CLI sync, external lock probing,
//! turn sanitization, and context-usage estimation helpers.

use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::super::watch::WatchedThreadState;
use super::super::{map_join_err, map_storage_err, DaemonEngine};
use crate::history::{file_fingerprint, file_mtime_rfc3339, normalize_timestamp_rfc3339};

impl DaemonEngine
{
    pub(super) async fn handle_get_thread_rpc(self: &Arc<Self>, thread_id: ThreadId) -> Result<RpcResponse, RpcError>
    {
        let mut thread = self
            .storage
            .get_thread(&thread_id)
            .map_err(map_storage_err)?
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
        self.require_agent_enabled(thread.summary.agent)?;

        let mut owned_live_session = false;
        let mut active_turn_snapshot: Option<Turn> = None;
        if let Ok(live) = self.live_threads.lock() {
            if let Some(st) = live.get(&thread_id) {
                owned_live_session = st.session.is_some();
                thread.summary.is_live = owned_live_session;
                thread.summary.attention = st.attention.state();
                thread.summary.pending_interaction = st.attention.pending_interaction();
                thread.queued_turn_count = st.queue.queued_len();
                thread.queued_turns = st.queue.queued_previews();
                if st.last_context_usage.is_some() {
                    thread.context_usage = st.last_context_usage.clone();
                }
                if let Some(active) = &st.active_turn {
                    thread.summary.active_turn_status = Some(active.status);
                    active_turn_snapshot = Some(active.clone());
                }
            }
        }

        let mut native_source_path: Option<PathBuf> = None;
        let mut disk_fingerprint: Option<(i64, i64)> = None;

        if let Some(native_id) = thread.summary.native_session_id.clone() {
            let key = NativeSessionKey {
                host_id: self.host_info.host_id.clone(),
                agent: thread.summary.agent,
                native_session_id: native_id.clone(),
            };
            let indexed_row = self.storage.get_native_history_row(&key).ok().flatten();
            if let Some(ref row) = indexed_row {
                if thread.model.is_none() && row.model.is_some() {
                    thread.model = row.model.clone();
                }
                if thread.reasoning_effort.is_none() && row.reasoning_effort.is_some() {
                    thread.reasoning_effort = row.reasoning_effort.clone();
                }
            }

            let scanner = self.scanner.clone();
            let agent = thread.summary.agent;
            let indexed_path = indexed_row.as_ref().map(|r| PathBuf::from(&r.source_path));
            let nid_for_res = native_id.clone();
            let (resolved_path, fp, mtime_rfc) = tokio::task::spawn_blocking(move || {
                let path = indexed_path.filter(|p| p.is_file()).or_else(|| scanner.resolve_native_source_path(agent, &nid_for_res));
                let fp = path.as_deref().and_then(|p| file_fingerprint(p).ok());
                let mtime = path.as_deref().and_then(file_mtime_rfc3339);
                (path, fp, mtime)
            })
            .await
            .map_err(map_join_err)?;

            native_source_path = resolved_path.clone();
            disk_fingerprint = fp;

            if let Some(path) = resolved_path {
                let indexed_fp = indexed_row.as_ref().map(|r| (r.mtime_ns, r.size_bytes));
                let disk_changed = fp.is_some() && fp != indexed_fp;
                // Always consult the LRU-cached native bundle for any non-live native thread
                // (both `read_only_history` and previously resumed threads): startup/watcher scans
                // advance `native_history_index.(mtime_ns, size_bytes)` without syncing `thread_turns`,
                // so `fp == indexed_fp` does NOT mean `thread_turns` is up to date.
                // Never overwrite a branched thread's stored turn tree with flat native turns.
                let is_branched = self.storage.is_thread_branched(&thread_id).unwrap_or(false);
                // Never overwrite SQLite turns from native history while a live session OR an in-flight
                // turn is active (CLI startup may still be in progress before `st.session` is bound, `#34`).
                let need_turns = !owned_live_session && active_turn_snapshot.is_none() && !is_branched;
                let need_usage = thread.context_usage.is_none();
                let need_model = (thread.model.is_none() || thread.reasoning_effort.is_none()) && matches!(agent, AgentKind::Codex | AgentKind::Pi);

                if need_turns || need_usage || need_model {
                    let scanner = self.scanner.clone();
                    let path_for_load = path.clone();
                    let mut bundle = tokio::task::spawn_blocking(move || scanner.load_native_session_bundle(agent, &path_for_load))
                        .await
                        .map_err(map_join_err)?;
                    crate::storage::scope_native_turns_for_thread(&thread.summary.id, &mut bundle.turns);

                    let mut turns_synced_from_native = false;
                    if need_turns && !bundle.turns.is_empty() {
                        thread.summary.updated_at = normalize_timestamp_rfc3339(&thread.summary.updated_at);
                        if thread.summary.read_only_history {
                            thread.turns = bundle.turns;
                            turns_synced_from_native = true;
                            if let Some(ts) = mtime_rfc.as_ref() {
                                if *ts > thread.summary.updated_at {
                                    thread.summary.updated_at = ts.clone();
                                }
                            }
                        } else if native_turns_supersede_stored(&bundle.turns, &thread.turns) {
                            thread.turns = bundle.turns;
                            turns_synced_from_native = true;
                            if let Some(ts) = mtime_rfc.as_ref() {
                                if *ts > thread.summary.updated_at {
                                    thread.summary.updated_at = ts.clone();
                                }
                            }
                            let _ = self.storage.replace_thread_turns(&thread.summary.id, &thread.turns, Some(&thread.summary.updated_at));
                        }
                    }

                    if let Some((mtime_ns, size_bytes)) = fp {
                        if disk_changed {
                            if let Some(mut row) = indexed_row {
                                row.source_path = path.to_string_lossy().into_owned();
                                row.mtime_ns = mtime_ns;
                                row.size_bytes = size_bytes;
                                row.updated_at = normalize_timestamp_rfc3339(&row.updated_at);
                                if let Some(ts) = mtime_rfc {
                                    if ts > row.updated_at {
                                        row.updated_at = ts;
                                    }
                                }
                                let _ = self.storage.upsert_native_history_row(&row);
                            }
                        }
                    }

                    if (thread.context_usage.is_none() || turns_synced_from_native) && bundle.context_usage.is_some() {
                        if let Some(mut next_usage) = bundle.context_usage {
                            if next_usage.context_window.is_none() {
                                next_usage.context_window = thread.context_usage.as_ref().and_then(|u| u.context_window);
                            }
                            if next_usage.used_tokens > 0 || turns_synced_from_native {
                                let _ = self.storage.set_thread_context_usage(&thread.summary.id, &next_usage);
                                thread.context_usage = Some(next_usage);
                            }
                        }
                    }
                    let mut model_changed = false;
                    if thread.model.is_none() && bundle.model.is_some() {
                        thread.model = bundle.model;
                        model_changed = true;
                    }
                    if thread.reasoning_effort.is_none() && bundle.reasoning_effort.is_some() {
                        thread.reasoning_effort = bundle.reasoning_effort;
                        model_changed = true;
                    }
                    if model_changed {
                        let _ = self
                            .storage
                            .backfill_thread_model_if_missing(&thread.summary.id, thread.model.as_deref(), thread.reasoning_effort.as_deref());
                    }
                }
            }
        }

        // Global-scope Agents (e.g. Antigravity) read their active model from the Host's global config (`#8`).
        if let Some(adapter) = self.agents.get(thread.summary.agent).filter(|a| a.global_model().is_some()) {
            if let Ok(Some(cfg)) = tokio::task::spawn_blocking(move || adapter.global_model().map(|gm| gm.read_global_config())).await {
                if cfg.model.is_some() {
                    thread.model = cfg.model;
                    thread.reasoning_effort = cfg.reasoning_effort;
                }
            }
        }

        // Detect if this native session is currently open in another CLI/app (`#1`, `#2`).
        if !owned_live_session {
            if let Some(native_id) = thread.summary.native_session_id.clone() {
                let agent = thread.summary.agent;
                let src_opt = native_source_path.as_ref().map(|p| p.to_string_lossy().into_owned());
                let nid_probe = native_id.clone();
                let adapter_for_lock = self.agents.get(agent);
                let external = tokio::task::spawn_blocking(move || {
                    adapter_for_lock.and_then(|a| a.session_lock().and_then(|lk| lk.detect_external_lock(&nid_probe, src_opt.as_deref(), true)))
                })
                .await
                .ok()
                .flatten();
                if let Some(lock) = external {
                    thread.locked_in_other_app = true;
                    thread.locked_by_app = Some(lock.app_name.clone());
                    if let Ok(mut map) = self.externally_locked_threads.lock() {
                        map.insert(thread_id.clone(), lock.app_name);
                    }
                } else {
                    if let Ok(mut map) = self.externally_locked_threads.lock() {
                        map.remove(&thread_id);
                    }
                    thread.locked_in_other_app = false;
                    thread.locked_by_app = None;
                }
                self.set_watched_thread(WatchedThreadState {
                    thread_id: thread_id.clone(),
                    agent,
                    native_session_id: native_id,
                    source_path: native_source_path,
                    last_fingerprint: disk_fingerprint,
                });
            }
        } else if let Ok(mut map) = self.externally_locked_threads.lock() {
            map.remove(&thread_id);
        }

        // Re-overlay the latest live state AFTER all blocking filesystem/lock probes finish,
        // capturing `snapshot_seq` BEFORE locking `live_threads` so no event published after
        // the returned snapshot can ever be skipped by clients advancing `last_event_seq` (`#48`).
        let had_active_at_start = active_turn_snapshot.is_some();
        let snapshot_seq = self.events.current_seq();
        let mut final_active_turn: Option<Turn> = None;
        if let Ok(live) = self.live_threads.lock() {
            if let Some(st) = live.get(&thread_id) {
                thread.summary.is_live = st.session.is_some();
                thread.summary.attention = st.attention.state();
                thread.summary.pending_interaction = st.attention.pending_interaction();
                thread.queued_turn_count = st.queue.queued_len();
                thread.queued_turns = st.queue.queued_previews();
                if st.last_context_usage.is_some() {
                    thread.context_usage = st.last_context_usage.clone();
                }
                if let Some(active) = &st.active_turn {
                    thread.summary.active_turn_status = Some(active.status);
                    final_active_turn = Some(active.clone());
                } else {
                    thread.summary.active_turn_status = None;
                }
            }
        }
        if had_active_at_start && final_active_turn.is_none() {
            // The active turn finished while `spawn_blocking` ran; reload finalized turns from SQLite.
            if let Ok(Some(fresh)) = self.storage.get_thread(&thread_id) {
                thread.turns = fresh.turns;
            }
        }
        if let Some(mut active) = final_active_turn {
            if let Some(slot) = thread.turns.iter_mut().find(|t| t.id == active.id) {
                if active.parent_turn_id.is_none() {
                    active.parent_turn_id = slot.parent_turn_id.clone();
                }
                if active.branch_info.is_none() {
                    active.branch_info = slot.branch_info.clone();
                }
                *slot = active;
            } else {
                thread.turns.push(active);
            }
        }
        sanitize_turns_in_place(&mut thread.turns);
        if thread.context_usage.is_none() && !thread.turns.is_empty() {
            thread.context_usage = Some(estimate_thread_context_usage(&thread.turns));
        }

        thread.last_event_seq = snapshot_seq;
        Ok(RpcResponse::Thread(Box::new(thread)))
    }
}

/// Returns `true` when freshly parsed native CLI turns contain new turns, newer timestamps,
/// compaction markers, or appended message content beyond what SQLite currently stores.
pub(crate) fn native_turns_supersede_stored(native: &[Turn], stored: &[Turn]) -> bool
{
    if stored.is_empty() {
        return !native.is_empty();
    }
    if native.len() > stored.len() {
        return true;
    }
    // Even if SQLite holds extra local turns (e.g. an earlier failed turn), a strictly newer
    // native turn timestamp means the external CLI has progressed past our stored snapshot.
    let latest_native_ts = native.iter().map(|t| normalize_timestamp_rfc3339(&t.started_at)).filter(|s| !s.is_empty()).max();
    let latest_stored_ts = stored.iter().map(|t| normalize_timestamp_rfc3339(&t.started_at)).filter(|s| !s.is_empty()).max();
    if let (Some(nt), Some(st)) = (latest_native_ts, latest_stored_ts) {
        if nt > st {
            return true;
        }
    }
    if native.len() < stored.len() {
        return false;
    }
    let stored_users = count_user_message_items(stored);
    let native_users = count_user_message_items(native);
    if native.len() == stored.len() && native_users < stored_users {
        return false;
    }
    let native_items: usize = native.iter().map(|t| t.items.len()).sum();
    let stored_items: usize = stored.iter().map(|t| t.items.len()).sum();
    if native_items > stored_items {
        return true;
    }
    if turn_text_chars(native.last()) > turn_text_chars(stored.last()) {
        return true;
    }
    native.last().and_then(|t| t.items.last()).map(CanonicalTimelineItem::id) != stored.last().and_then(|t| t.items.last()).map(CanonicalTimelineItem::id)
}

fn count_user_message_items(turns: &[Turn]) -> usize
{
    turns
        .iter()
        .flat_map(|t| t.items.iter())
        .filter(|it| matches!(it, CanonicalTimelineItem::UserMessage { .. }))
        .count()
}

fn turn_text_chars(turn: Option<&Turn>) -> usize
{
    let Some(turn) = turn else {
        return 0;
    };
    turn.items
        .iter()
        .map(|it| match it {
            CanonicalTimelineItem::UserMessage { text, .. } => text.len(),
            CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => markdown.len(),
            CanonicalTimelineItem::Reasoning { content_markdown, .. } => content_markdown.len(),
            CanonicalTimelineItem::ToolCall { output, .. } => output.len(),
            CanonicalTimelineItem::SystemNotice { message, .. } => message.len(),
            CanonicalTimelineItem::ContextCompaction { error, .. } => error.as_ref().map_or(8, |e| e.len() + 8),
            CanonicalTimelineItem::UserQuestionRequest { title, questions, resolution, .. } => title.len() + questions.len() * 16 + usize::from(resolution.is_some()),
            _ => 0,
        })
        .sum()
}

/// Estimates current context-window occupancy strictly from items AFTER the latest completed
/// compaction boundary so compacted threads never remain stuck at pre-compaction 100% fullness (`#3`).
pub(crate) fn estimate_thread_context_usage(turns: &[Turn]) -> ThreadContextUsage
{
    // Locate the latest completed compaction marker across all turns.
    let mut last_compact_pos: Option<(usize, usize, Option<u64>)> = None;
    for (t_idx, turn) in turns.iter().enumerate() {
        for (i_idx, item) in turn.items.iter().enumerate() {
            match item {
                CanonicalTimelineItem::ContextCompaction {
                    status: ToolCallStatus::Completed,
                    tokens_after,
                    ..
                } => {
                    last_compact_pos = Some((t_idx, i_idx, *tokens_after));
                }
                CanonicalTimelineItem::UserMessage { text, .. }
                    if turn.status == TurnStatus::Completed && akmux_protocol::classify_ephemeral_control_command(text) == Some(EphemeralCommandKind::Compact) =>
                {
                    last_compact_pos = Some((t_idx, i_idx, None));
                }
                _ => {}
            }
        }
    }

    let mut input_chars = 0usize;
    let mut output_chars = 0usize;
    let base_after_compact = last_compact_pos.and_then(|(_, _, after)| after).unwrap_or(0);
    for (t_idx, turn) in turns.iter().enumerate() {
        for (i_idx, item) in turn.items.iter().enumerate() {
            if let Some((ct, ci, _)) = last_compact_pos {
                if t_idx < ct || (t_idx == ct && i_idx <= ci) {
                    continue;
                }
            }
            match item {
                CanonicalTimelineItem::UserMessage { text, .. } => input_chars += text.chars().count(),
                CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => output_chars += markdown.chars().count(),
                CanonicalTimelineItem::Reasoning { content_markdown, .. } => output_chars += content_markdown.chars().count(),
                CanonicalTimelineItem::ToolCall { args, output, .. } => {
                    output_chars += args.to_string().chars().count().min(2000);
                    input_chars += output.chars().count().min(6000);
                }
                CanonicalTimelineItem::FileDiff { patch_unified, .. } => output_chars += patch_unified.chars().count().min(4000),
                _ => {}
            }
        }
    }
    let in_tok = base_after_compact.saturating_add((input_chars / 3) as u64);
    let out_tok = (output_chars / 3) as u64;
    ThreadContextUsage {
        used_tokens: in_tok.saturating_add(out_tok),
        context_window: None,
        input_tokens: Some(in_tok),
        output_tokens: Some(out_tok),
        cached_tokens: None,
        estimated: true,
    }
}

fn sanitize_turns_in_place(turns: &mut [Turn])
{
    for turn in turns {
        turn.items.retain_mut(|item| {
            if let CanonicalTimelineItem::UserMessage {
                text,
                attachments,
                browser_annotations,
                ..
            } = item
            {
                match crate::history::sanitize_user_message(text) {
                    Some(clean) => {
                        *text = clean;
                        true
                    }
                    None => !attachments.is_empty() || !browser_annotations.is_empty(),
                }
            } else {
                true
            }
        });
    }
}
