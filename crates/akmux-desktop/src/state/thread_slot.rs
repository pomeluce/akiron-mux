//! Unified `Thread Viewport` state-folding module shared by both the primary workspace
//! Thread and the right-sidebar Side-Chat Thread (`C2`).
//!
//! Centralizes live event folding, interaction/attention transitions, queue updates, and
//! context-usage preservation so Main Chat and Side Chat can never drift apart.

use akmux_protocol::*;

/// Applies `TurnStarted` to a single Thread Viewport slot.
pub(in crate::state) fn apply_turn_started(slot: &mut Option<Thread>, thread_id: &str, turn: Turn, pending_scroll: &mut bool, timeline_grew: &mut bool)
{
    let Some(thr) = slot.as_mut() else {
        return;
    };
    if thr.summary.id != thread_id {
        return;
    }
    thr.summary.active_turn_status = Some(TurnStatus::Running);
    thr.summary.attention = AttentionState::None;
    thr.summary.pending_interaction = None;
    thr.queued_turns.retain(|q| q.turn_id != turn.id);
    thr.queued_turn_count = thr.queued_turns.len() as u32;
    if let Some(existing) = thr.turns.iter_mut().find(|t| t.id == turn.id) {
        if existing.parent_turn_id.is_none() {
            existing.parent_turn_id = turn.parent_turn_id;
        }
        if existing.branch_info.is_none() {
            existing.branch_info = turn.branch_info;
        }
        existing.status = turn.status;
        // Ensure a server-emitted UserMessage is never lost if an empty turn stub existed (`#34`).
        let has_user_msg = existing.items.iter().any(|it| matches!(it, CanonicalTimelineItem::UserMessage { .. }));
        if !has_user_msg {
            if let Some(user_item) = turn.items.into_iter().find(|it| matches!(it, CanonicalTimelineItem::UserMessage { .. })) {
                existing.items.insert(0, user_item);
                *timeline_grew = true;
            }
        }
    } else {
        thr.turns.push(turn);
        *pending_scroll = true;
        *timeline_grew = true;
    }
}

/// Applies `TimelineItemUpserted` to a single Thread Viewport slot, keeping pending
/// approval/question indicators and turn status consistent across Main and Side Chat.
pub(in crate::state) fn apply_item_upserted(slot: &mut Option<Thread>, thread_id: &str, turn_id: &str, item: CanonicalTimelineItem, timeline_grew: &mut bool)
{
    let Some(thr) = slot.as_mut() else {
        return;
    };
    if thr.summary.id != thread_id {
        return;
    }
    match &item {
        CanonicalTimelineItem::ApprovalRequest { resolution: None, .. } => {
            thr.summary.pending_interaction = Some(PendingInteractionKind::Approval);
            thr.summary.active_turn_status = Some(TurnStatus::WaitingApproval);
            thr.summary.attention = AttentionState::Interaction;
        }
        CanonicalTimelineItem::UserQuestionRequest { resolution: None, .. } => {
            if thr.summary.pending_interaction != Some(PendingInteractionKind::Approval) {
                thr.summary.pending_interaction = Some(PendingInteractionKind::Question);
            }
            thr.summary.active_turn_status = Some(TurnStatus::WaitingApproval);
            thr.summary.attention = AttentionState::Interaction;
        }
        _ => {}
    }
    let waiting_interaction = matches!(
        &item,
        CanonicalTimelineItem::UserQuestionRequest { resolution: None, .. } | CanonicalTimelineItem::ApprovalRequest { resolution: None, .. }
    );
    if let Some(turn) = thr.turns.iter_mut().find(|t| t.id == turn_id) {
        turn.upsert_item(item);
        *timeline_grew = true;
        if waiting_interaction {
            turn.status = TurnStatus::WaitingApproval;
        }
    }
}

/// Applies `TimelineTextDelta` to a single Thread Viewport slot.
pub(in crate::state) fn apply_text_delta(slot: &mut Option<Thread>, thread_id: &str, turn_id: &str, item_id: &str, is_reasoning: bool, delta: &str, timeline_grew: &mut bool)
{
    let Some(thr) = slot.as_mut() else {
        return;
    };
    if thr.summary.id != thread_id {
        return;
    }
    if let Some(turn) = thr.turns.iter_mut().find(|t| t.id == turn_id) {
        turn.append_text_delta(item_id, is_reasoning, delta);
        *timeline_grew = true;
    }
}

/// Applies `TurnFinished` to a single Thread Viewport slot.
pub(in crate::state) fn apply_turn_finished(slot: &mut Option<Thread>, thread_id: &str, turn_id: &str, status: TurnStatus, error: Option<String>, timeline_grew: &mut bool)
{
    let Some(thr) = slot.as_mut() else {
        return;
    };
    if thr.summary.id != thread_id {
        return;
    }
    thr.summary.active_turn_status = Some(status);
    thr.summary.pending_interaction = None;
    if let Some(turn) = thr.turns.iter_mut().find(|t| t.id == turn_id) {
        turn.status = status;
        turn.error = error;
        let now = chrono::Utc::now().to_rfc3339();
        for item in &mut turn.items {
            match item {
                CanonicalTimelineItem::ApprovalRequest { resolution, .. } if resolution.is_none() => {
                    *resolution = Some(ApprovalResolution {
                        option_id: if status == TurnStatus::Completed { "allow_once".into() } else { "cancel".into() },
                        resolved_at: now.clone(),
                        resolved_by: Some("system".into()),
                        note: None,
                    });
                }
                CanonicalTimelineItem::UserQuestionRequest { resolution, .. } if resolution.is_none() => {
                    *resolution = Some(QuestionResolution {
                        answers: Vec::new(),
                        cancelled: true,
                        resolved_at: now.clone(),
                        resolved_by: Some("system".into()),
                    });
                }
                _ => {}
            }
        }
    }
    *timeline_grew = true;
}

/// Applies `ThreadQueueUpdated` to a single Thread Viewport slot.
pub(in crate::state) fn apply_queue_updated(slot: &mut Option<Thread>, thread_id: &str, queued_turns: Vec<QueuedTurnPreview>)
{
    let Some(thr) = slot.as_mut() else {
        return;
    };
    if thr.summary.id != thread_id {
        return;
    }
    thr.queued_turn_count = queued_turns.len() as u32;
    thr.queued_turns = queued_turns;
}

/// Applies `AttentionChanged` to a single Thread Viewport slot.
pub(in crate::state) fn apply_attention_changed(slot: &mut Option<Thread>, thread_id: &str, attention: AttentionState)
{
    let Some(thr) = slot.as_mut() else {
        return;
    };
    if thr.summary.id != thread_id {
        return;
    }
    thr.summary.attention = attention;
    if attention != AttentionState::Interaction {
        thr.summary.pending_interaction = None;
        if thr.summary.active_turn_status == Some(TurnStatus::WaitingApproval) {
            thr.summary.active_turn_status = Some(TurnStatus::Running);
        }
        for turn in &mut thr.turns {
            if turn.status == TurnStatus::WaitingApproval {
                turn.status = TurnStatus::Running;
            }
        }
    }
}

/// Applies an incoming `ThreadContextUsage` update while preserving the known context window and
/// refusing to let non-compaction zero-token telemetry frames wipe out valid non-zero occupancy.
pub(in crate::state) fn merge_live_context_usage(slot: &mut Option<ThreadContextUsage>, mut incoming: ThreadContextUsage)
{
    if incoming.context_window.is_none() {
        incoming.context_window = slot.as_ref().and_then(|u| u.context_window);
    }
    if incoming.used_tokens == 0 && !incoming.estimated {
        if let Some(prev) = slot.as_mut().filter(|u| u.used_tokens > 0) {
            if incoming.context_window.is_some() {
                prev.context_window = incoming.context_window;
            }
            return;
        }
    }
    *slot = Some(incoming);
}

fn completed_compaction_count(turns: &[Turn]) -> usize
{
    turns
        .iter()
        .flat_map(|t| t.items.iter())
        .filter(|it| {
            matches!(
                it,
                CanonicalTimelineItem::ContextCompaction {
                    status: ToolCallStatus::Completed,
                    ..
                }
            )
        })
        .count()
}

/// Prevents a same-thread `GetThread` reload from clearing or downgrading real live `context_usage`
/// back to `None`, `0`, or a coarse fallback estimate unless a new compaction actually occurred.
pub(in crate::state) fn preserve_authoritative_context_usage(prev: &Thread, next: &mut Thread)
{
    let Some(prev_u) = prev.context_usage.as_ref().filter(|u| u.used_tokens > 0) else {
        return;
    };
    let has_new_compaction = completed_compaction_count(&next.turns) > completed_compaction_count(&prev.turns);
    match next.context_usage.as_mut() {
        None => {
            next.context_usage = Some(prev_u.clone());
        }
        Some(next_u) => {
            if next_u.context_window.is_none() {
                next_u.context_window = prev_u.context_window;
            }
            let downgraded_to_zero = next_u.used_tokens == 0 && !has_new_compaction;
            let downgraded_to_estimate = !prev_u.estimated && next_u.estimated && !has_new_compaction;
            if downgraded_to_zero || downgraded_to_estimate {
                *next_u = prev_u.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    fn mk_thread(id: &str) -> Thread
    {
        Thread {
            summary: ThreadSummary {
                id: id.into(),
                host_id: "local".into(),
                agent: AgentKind::Codex,
                native_session_id: None,
                title: "Side".into(),
                cwd: "/tmp".into(),
                space: ThreadSpace::Session,
                group_id: None,
                project_id: None,
                worktree_id: None,
                pinned: false,
                archived: false,
                read_only_history: false,
                is_live: true,
                active_turn_status: None,
                attention: AttentionState::None,
                pending_interaction: None,
                scheduled_task_count: 0,
                next_schedule_run_at: None,
                additions: 0,
                deletions: 0,
                updated_at: "2026-12-28T00:00:00Z".into(),
            },
            model: None,
            reasoning_effort: None,
            permission_mode: ApprovalPermissionMode::Ask,
            turns: vec![],
            queued_turn_count: 0,
            queued_turns: vec![],
            last_event_seq: 1,
            context_usage: None,
            locked_in_other_app: false,
            locked_by_app: None,
        }
    }

    #[test]
    fn thread_slot_folds_turn_approval_attention_and_usage_identically()
    {
        let mut slot = Some(mk_thread("thr-side"));
        let mut scroll = false;
        let mut grew = false;

        apply_turn_started(
            &mut slot,
            "thr-side",
            Turn {
                id: "t1".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Running,
                started_at: "2026-12-28T00:00:00Z".into(),
                completed_at: None,
                items: vec![],
                error: None,
            },
            &mut scroll,
            &mut grew,
        );
        assert!(scroll && grew);

        grew = false;
        apply_item_upserted(
            &mut slot,
            "thr-side",
            "t1",
            CanonicalTimelineItem::ApprovalRequest {
                id: "a1".into(),
                approval_id: "a1".into(),
                scope: "exec".into(),
                title: "Run tests".into(),
                command_or_diff: "cargo test".into(),
                options: vec![],
                resolution: None,
            },
            &mut grew,
        );
        let t = slot.as_ref().unwrap();
        assert_eq!(t.summary.pending_interaction, Some(PendingInteractionKind::Approval));
        assert_eq!(t.summary.active_turn_status, Some(TurnStatus::WaitingApproval));
        assert_eq!(t.turns[0].status, TurnStatus::WaitingApproval);

        apply_attention_changed(&mut slot, "thr-side", AttentionState::None);
        let t = slot.as_ref().unwrap();
        assert_eq!(t.summary.pending_interaction, None);
        assert_eq!(t.summary.active_turn_status, Some(TurnStatus::Running));
        assert_eq!(t.turns[0].status, TurnStatus::Running);

        merge_live_context_usage(
            &mut slot.as_mut().unwrap().context_usage,
            ThreadContextUsage {
                used_tokens: 95_000,
                context_window: Some(200_000),
                input_tokens: Some(95_000),
                output_tokens: None,
                cached_tokens: None,
                estimated: false,
            },
        );
        let mut reloaded = mk_thread("thr-side");
        reloaded.context_usage = None;
        preserve_authoritative_context_usage(slot.as_ref().unwrap(), &mut reloaded);
        assert_eq!(reloaded.context_usage.as_ref().unwrap().used_tokens, 95_000);
    }
}
