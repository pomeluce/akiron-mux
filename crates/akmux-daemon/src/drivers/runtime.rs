//! Live turn runtime primitives: Attention state machine, per-thread turn queue, and monotonic EventLog.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use tokio::sync::broadcast;

use super::{DriverError, DriverTurnInput};
use crate::storage::now_rfc3339;

/// Exact attention state machine matching `spec.md` §6.3:
/// - `Interaction`: fires immediately when primary OR child subagent awaits approval/question input.
/// - `Completion`: fires ONLY when the primary Turn completes cleanly AND zero child
///   subagent runs remain active. Silent process exits or child completions alone do NOT fire it.
#[derive(Clone, Debug, Default)]
pub struct AttentionTracker
{
    primary_turn_running: bool,
    primary_completed_cleanly: bool,
    active_subagents: HashSet<String>,
    pending_interactions: BTreeMap<String, PendingInteractionKind>,
    state: AttentionState,
}

impl AttentionTracker
{
    pub fn state(&self) -> AttentionState
    {
        self.state
    }

    pub fn pending_interaction(&self) -> Option<PendingInteractionKind>
    {
        if self.pending_interactions.values().any(|k| *k == PendingInteractionKind::Approval) {
            Some(PendingInteractionKind::Approval)
        } else if self.pending_interactions.values().any(|k| *k == PendingInteractionKind::Question) {
            Some(PendingInteractionKind::Question)
        } else {
            None
        }
    }

    pub fn has_active_turn(&self) -> bool
    {
        self.primary_turn_running
    }

    pub fn on_primary_turn_started(&mut self) -> AttentionState
    {
        self.primary_turn_running = true;
        self.primary_completed_cleanly = false;
        if self.pending_interactions.is_empty() {
            self.state = AttentionState::None;
        }
        self.state
    }

    pub fn on_subagent_started(&mut self, subagent_id: impl Into<String>) -> AttentionState
    {
        self.active_subagents.insert(subagent_id.into());
        self.state
    }

    /// Child subagent completion alone NEVER triggers Completion Attention while primary
    /// turn is still active; if primary turn already completed cleanly while waiting for
    /// this last subagent, completing it transitions cleanly to `Completion`.
    pub fn on_subagent_completed(&mut self, subagent_id: &str) -> AttentionState
    {
        self.active_subagents.remove(subagent_id);
        if self.primary_completed_cleanly && !self.primary_turn_running && self.active_subagents.is_empty() && self.pending_interactions.is_empty() {
            self.state = AttentionState::Completion;
        }
        self.state
    }

    pub fn on_approval_requested(&mut self, approval_id: impl Into<String>) -> AttentionState
    {
        self.pending_interactions.insert(approval_id.into(), PendingInteractionKind::Approval);
        self.state = AttentionState::Interaction;
        self.state
    }

    pub fn on_question_requested(&mut self, question_id: impl Into<String>) -> AttentionState
    {
        self.pending_interactions.insert(question_id.into(), PendingInteractionKind::Question);
        self.state = AttentionState::Interaction;
        self.state
    }

    /// Idempotent approval/question resolution guard: returns `Err(ApprovalConflict)` if already resolved.
    pub fn resolve_approval(&mut self, interaction_id: &str) -> Result<AttentionState, DriverError>
    {
        match self.pending_interactions.remove(interaction_id) {
            Some(_) => {
                if self.pending_interactions.is_empty() && self.state == AttentionState::Interaction {
                    self.state = AttentionState::None;
                }
                Ok(self.state)
            }
            None => Err(DriverError::ApprovalConflict(interaction_id.to_owned())),
        }
    }

    pub fn on_primary_turn_finished(&mut self, status: TurnStatus) -> AttentionState
    {
        self.primary_turn_running = false;
        self.pending_interactions.clear();
        match status {
            TurnStatus::Completed => {
                self.primary_completed_cleanly = true;
                self.state = if self.active_subagents.is_empty() {
                    AttentionState::Completion
                } else {
                    AttentionState::None
                };
            }
            _ => {
                self.primary_completed_cleanly = false;
                self.state = AttentionState::None;
            }
        }
        self.state
    }

    pub fn on_process_crashed(&mut self) -> AttentionState
    {
        self.primary_turn_running = false;
        self.primary_completed_cleanly = false;
        self.active_subagents.clear();
        self.pending_interactions.clear();
        self.state = AttentionState::None;
        self.state
    }

    pub fn clear_attention(&mut self)
    {
        if self.pending_interactions.is_empty() {
            self.state = AttentionState::None;
        }
    }
}

/// Per-Thread serialized Turn Queue (`spec.md` §6.3) ensuring at most one active
/// Turn executes on a Thread at a time while safely ordering manual and scheduled follow-ups.
#[derive(Clone, Debug, Default)]
pub struct ThreadTurnQueue
{
    active: Option<TurnId>,
    queued: VecDeque<DriverTurnInput>,
}

impl ThreadTurnQueue
{
    /// Enqueues a turn. Returns `Some(input)` immediately if no turn is active (caller starts it now),
    /// or `None` if queued behind an active turn, along with the queue position (0 = running now).
    pub fn enqueue(&mut self, input: DriverTurnInput) -> (Option<DriverTurnInput>, u32)
    {
        if self.active.is_none() {
            self.active = Some(input.turn_id.clone());
            (Some(input), 0)
        } else {
            self.queued.push_back(input);
            (None, self.queued.len() as u32)
        }
    }

    /// Marks the active turn complete and pops the next queued turn if present.
    pub fn finish_active(&mut self) -> Option<DriverTurnInput>
    {
        self.active = None;
        if let Some(next) = self.queued.pop_front() {
            self.active = Some(next.turn_id.clone());
            Some(next)
        } else {
            None
        }
    }

    pub fn active_turn_id(&self) -> Option<&str>
    {
        self.active.as_deref()
    }

    pub fn queued_len(&self) -> u32
    {
        self.queued.len() as u32
    }

    pub fn queued_previews(&self) -> Vec<QueuedTurnPreview>
    {
        self.queued
            .iter()
            .map(|q| QueuedTurnPreview {
                turn_id: q.turn_id.clone(),
                text: q.text.clone(),
                attachments: q.attachments.clone(),
                browser_annotations: q.browser_annotations.clone(),
            })
            .collect()
    }

    /// Atomically removes and returns the most recently queued unconsumed turn (LIFO),
    /// matching Up-arrow recall in Codex / Antigravity / Pi without affecting the active turn.
    pub fn pop_last_queued(&mut self) -> Option<DriverTurnInput>
    {
        self.queued.pop_back()
    }

    /// Atomically removes and returns a specific unconsumed queued turn by ID.
    /// Returns `None` if the turn is already active or already completed/consumed.
    pub fn remove_queued(&mut self, turn_id: &str) -> Option<DriverTurnInput>
    {
        let pos = self.queued.iter().position(|q| q.turn_id == turn_id)?;
        self.queued.remove(pos)
    }

    /// Inserts a prioritized turn at the front of the pending queue so it executes immediately
    /// after the current active turn settles/cancels.
    pub fn push_front_queued(&mut self, input: DriverTurnInput)
    {
        self.queued.push_front(input);
    }

    pub fn is_busy(&self) -> bool
    {
        self.active.is_some()
    }
}

/// Monotonic `event_seq` log with bounded ring buffer + broadcast fanout for `since_seq` reconnects.
#[derive(Clone)]
pub struct EventLog
{
    host_id: HostId,
    seq: Arc<AtomicU64>,
    capacity: usize,
    ring: Arc<Mutex<VecDeque<RpcEventEnvelope>>>,
    tx: broadcast::Sender<RpcEventEnvelope>,
}

impl EventLog
{
    pub fn new(host_id: impl Into<HostId>, capacity: usize) -> Self
    {
        let (tx, _) = broadcast::channel(512);
        Self {
            host_id: host_id.into(),
            seq: Arc::new(AtomicU64::new(0)),
            capacity: capacity.max(16),
            ring: Arc::new(Mutex::new(VecDeque::with_capacity(capacity.max(16)))),
            tx,
        }
    }

    pub fn current_seq(&self) -> u64
    {
        self.seq.load(Ordering::SeqCst)
    }

    pub fn publish(&self, event: RpcEvent) -> RpcEventEnvelope
    {
        // Increment `seq` and push into `ring` atomically under `ring.lock()` so `catch_up()`
        // never observes a higher `current_seq` before an earlier sequence number is buffered (`D4`).
        let env = if let Ok(mut ring) = self.ring.lock() {
            let event_seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            let env = RpcEventEnvelope {
                event_seq,
                host_id: self.host_id.clone(),
                timestamp: now_rfc3339(),
                event,
            };
            if ring.len() >= self.capacity {
                ring.pop_front();
            }
            ring.push_back(env.clone());
            env
        } else {
            let event_seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            RpcEventEnvelope {
                event_seq,
                host_id: self.host_id.clone(),
                timestamp: now_rfc3339(),
                event,
            }
        };
        let _ = self.tx.send(env.clone());
        env
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RpcEventEnvelope>
    {
        self.tx.subscribe()
    }

    /// Returns `(current_seq, missed_events, snapshot_required)` for a reconnecting client.
    pub fn catch_up(&self, since_seq: u64) -> (u64, Vec<RpcEventEnvelope>, bool)
    {
        let Ok(ring) = self.ring.lock() else {
            return (self.current_seq(), Vec::new(), true);
        };
        let current = self.current_seq();
        if since_seq >= current {
            return (current, Vec::new(), false);
        }
        let Some(oldest) = ring.front() else {
            return (current, Vec::new(), since_seq < current);
        };
        if since_seq + 1 < oldest.event_seq {
            // Client fell behind ring buffer window -> signal snapshot fallback
            return (current, Vec::new(), true);
        }
        let missed = ring.iter().filter(|e| e.event_seq > since_seq).cloned().collect();
        (current, missed, false)
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn attention_tracker_prevents_false_completion_and_distinguishes_approval_vs_question()
    {
        let mut tracker = AttentionTracker::default();
        tracker.on_primary_turn_started();
        assert_eq!(tracker.state(), AttentionState::None);
        assert_eq!(tracker.pending_interaction(), None);

        // Subagent running + completing while primary is active does NOT emit Completion
        tracker.on_subagent_started("sub-1");
        assert_eq!(tracker.on_subagent_completed("sub-1"), AttentionState::None);

        // Approval emits Interaction(Approval); duplicate resolution returns ApprovalConflict
        assert_eq!(tracker.on_approval_requested("apr-1"), AttentionState::Interaction);
        assert_eq!(tracker.pending_interaction(), Some(PendingInteractionKind::Approval));
        assert_eq!(tracker.resolve_approval("apr-1").unwrap(), AttentionState::None);
        assert_eq!(tracker.pending_interaction(), None);
        assert!(matches!(tracker.resolve_approval("apr-1"), Err(DriverError::ApprovalConflict(_))));

        // Question emits Interaction(Question) and clears cleanly upon resolution
        assert_eq!(tracker.on_question_requested("q-1"), AttentionState::Interaction);
        assert_eq!(tracker.pending_interaction(), Some(PendingInteractionKind::Question));
        assert_eq!(tracker.resolve_approval("q-1").unwrap(), AttentionState::None);
        assert_eq!(tracker.pending_interaction(), None);

        // Active subagent suppresses Completion when primary ends, then fires Completion once last subagent finishes!
        tracker.on_subagent_started("sub-2");
        assert_eq!(tracker.on_primary_turn_finished(TurnStatus::Completed), AttentionState::None);
        assert_eq!(tracker.on_subagent_completed("sub-2"), AttentionState::Completion);

        // Clean primary turn with zero active subagents emits Completion immediately
        tracker.on_primary_turn_started();
        assert_eq!(tracker.on_primary_turn_finished(TurnStatus::Completed), AttentionState::Completion);

        // Silent process crash never emits Completion
        tracker.on_primary_turn_started();
        assert_eq!(tracker.on_process_crashed(), AttentionState::None);
    }

    #[test]
    fn turn_queue_serializes_concurrent_turns()
    {
        let mut q = ThreadTurnQueue::default();
        let make = |id: &str| DriverTurnInput {
            turn_id: id.into(),
            text: id.into(),
            display_text: None,
            parent_turn_id: None,
            branch_id: None,
            attachments: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: ApprovalPermissionMode::AutoEdit,
            approval_policy: None,
            sandbox_mode: None,
        };
        let (now, pos0) = q.enqueue(make("t1"));
        assert!(now.is_some());
        assert_eq!(pos0, 0);
        let (later, pos1) = q.enqueue(make("t2"));
        assert!(later.is_none());
        assert_eq!(pos1, 1);
        assert_eq!(q.queued_len(), 1);

        let next = q.finish_active().unwrap();
        assert_eq!(next.turn_id, "t2");
        assert!(q.finish_active().is_none());
    }

    #[test]
    fn turn_queue_recalls_only_unconsumed_entries_in_lifo_order()
    {
        let mut q = ThreadTurnQueue::default();
        let make = |id: &str, text: &str| DriverTurnInput {
            turn_id: id.into(),
            text: text.into(),
            display_text: None,
            parent_turn_id: None,
            branch_id: None,
            attachments: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: ApprovalPermissionMode::AutoEdit,
            approval_policy: None,
            sandbox_mode: None,
        };
        assert!(q.enqueue(make("t1", "active")).0.is_some());
        assert!(q.enqueue(make("t2", "first queued")).0.is_none());
        assert!(q.enqueue(make("t3", "second queued")).0.is_none());
        assert_eq!(q.queued_previews().len(), 2);

        // Cannot remove active turn via queued recall.
        assert!(q.remove_queued("t1").is_none());

        // LIFO recall removes most recently queued ("t3") first.
        let popped = q.pop_last_queued().unwrap();
        assert_eq!(popped.turn_id, "t3");
        assert_eq!(popped.text, "second queued");
        assert_eq!(q.queued_len(), 1);

        // Once active finishes and consumes "t2", "t2" can no longer be recalled.
        let started = q.finish_active().unwrap();
        assert_eq!(started.turn_id, "t2");
        assert!(q.pop_last_queued().is_none());
        assert!(q.remove_queued("t2").is_none());
    }

    #[test]
    fn event_log_replays_since_seq_and_falls_back_to_snapshot_when_overflowed()
    {
        let log = EventLog::new("host-1", 16);
        for i in 0..20 {
            log.publish(RpcEvent::ThreadDeleted { thread_id: format!("t-{i}") });
        }
        let (cur, missed, snap) = log.catch_up(17);
        assert_eq!(cur, 20);
        assert!(!snap);
        assert_eq!(missed.len(), 3);
        assert_eq!(missed[0].event_seq, 18);

        // Too old -> snapshot fallback
        let (cur2, missed2, snap2) = log.catch_up(1);
        assert_eq!(cur2, 20);
        assert!(snap2);
        assert!(missed2.is_empty());
    }

    #[test]
    fn event_log_concurrent_publish_and_catch_up_never_loses_or_reorders_events()
    {
        let log = EventLog::new("host-1", 512);
        let mut handles = Vec::new();
        for w in 0..4 {
            let l = log.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..50 {
                    l.publish(RpcEvent::ThreadDeleted { thread_id: format!("w{w}-{i}") });
                }
            }));
        }
        let reader = {
            let l = log.clone();
            std::thread::spawn(move || {
                for _ in 0..100 {
                    let (cur, missed, snap) = l.catch_up(0);
                    assert!(!snap);
                    assert_eq!(missed.len() as u64, cur);
                    for (idx, env) in missed.iter().enumerate() {
                        assert_eq!(env.event_seq, (idx + 1) as u64);
                    }
                }
            })
        };
        for h in handles {
            h.join().unwrap();
        }
        reader.join().unwrap();
        let (cur, missed, snap) = log.catch_up(0);
        assert!(!snap);
        assert_eq!(cur, 200);
        assert_eq!(missed.len(), 200);
    }
}
