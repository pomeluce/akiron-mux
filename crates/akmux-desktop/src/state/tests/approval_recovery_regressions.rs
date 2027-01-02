//! Regression tests for `#48` (stuck approval modal self-healing, finished-turn approval cleanup,
//! and stale background refresh protection) and `#47` (actionable error messaging).

use std::sync::{Arc, Mutex};

use akmux_protocol::*;

use crate::client::{HostClient, InMemoryHostAdapter};
use crate::state::WorkspaceState;
use crate::timeline_model::{find_pending_approval_request, find_pending_question_request};

/// Wraps `InMemoryHostAdapter` so `RespondApproval` can return `RpcErrorCode::Conflict`
/// (reproducing the exact user scenario where an approval already completed on the daemon
/// while the Desktop card remained open).
struct ConflictApprovalClient
{
    inner: Arc<InMemoryHostAdapter>,
    conflict_next: Mutex<bool>,
}

impl HostClient for ConflictApprovalClient
{
    fn host_info(&self) -> HostInfo
    {
        self.inner.host_info()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        if matches!(request, RpcRequest::RespondApproval(_)) && *self.conflict_next.lock().unwrap() {
            return Err(RpcError::new(RpcErrorCode::Conflict, "approval `apr-stuck` already resolved or unknown"));
        }
        self.inner.call(request)
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.inner.drain_events()
    }
}

#[test]
fn finished_turn_never_surfaces_stuck_approval_or_question_cards()
{
    let completed_with_legacy_unresolved = vec![Turn {
        id: "t-done".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::Completed,
        started_at: "2026-12-28T00:00:00Z".into(),
        completed_at: Some("2026-12-28T00:01:00Z".into()),
        items: vec![
            CanonicalTimelineItem::ApprovalRequest {
                id: "apr-old".into(),
                approval_id: "apr-old".into(),
                scope: "command".into(),
                title: "Execute command: echo ok".into(),
                command_or_diff: "echo ok".into(),
                options: vec![],
                resolution: None,
            },
            CanonicalTimelineItem::UserQuestionRequest {
                id: "q-old".into(),
                question_request_id: "q-old".into(),
                title: "Old question".into(),
                questions: vec![UserQuestionItem {
                    id: "q1".into(),
                    header: "H".into(),
                    question: "Q?".into(),
                    options: vec![],
                    is_multi_select: false,
                    allow_other: true,
                    is_secret: false,
                    placeholder: None,
                    prefill: None,
                }],
                resolution: None,
            },
        ],
        error: None,
    }];

    assert!(
        find_pending_approval_request(&completed_with_legacy_unresolved).is_none(),
        "completed/failed/cancelled turns must NEVER resurrect floating approval cards"
    );
    assert!(
        find_pending_question_request(&completed_with_legacy_unresolved).is_none(),
        "completed/failed/cancelled turns must NEVER resurrect floating question cards"
    );
}

#[test]
fn turn_finished_event_clears_pending_approval_card_immediately()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter);
    state.select_thread("thr-welcome").unwrap();
    let tid = "thr-welcome".to_owned();

    let seq = state.last_event_seq + 1;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq,
        timestamp: "2026-12-28T10:00:00Z".into(),
        event: RpcEvent::TurnStarted {
            thread_id: tid.clone(),
            turn: Turn {
                id: "turn-apr-fin".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Running,
                started_at: "2026-12-28T10:00:00Z".into(),
                completed_at: None,
                items: vec![],
                error: None,
            },
        },
    });
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq + 1,
        timestamp: "2026-12-28T10:00:01Z".into(),
        event: RpcEvent::TimelineItemUpserted {
            thread_id: tid.clone(),
            turn_id: "turn-apr-fin".into(),
            item: CanonicalTimelineItem::ApprovalRequest {
                id: "apr-fin-1".into(),
                approval_id: "apr-fin-1".into(),
                scope: "command".into(),
                title: "Run cmd".into(),
                command_or_diff: "echo hi".into(),
                options: vec![],
                resolution: None,
            },
        },
    });
    assert!(find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_some());

    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq + 2,
        timestamp: "2026-12-28T10:00:05Z".into(),
        event: RpcEvent::TurnFinished {
            thread_id: tid,
            turn_id: "turn-apr-fin".into(),
            status: TurnStatus::Completed,
            error: None,
        },
    });
    assert!(
        find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_none(),
        "TurnFinished must close any pending approval card on that turn"
    );
    let apr_item = state
        .active_thread
        .as_ref()
        .unwrap()
        .turns
        .iter()
        .flat_map(|t| &t.items)
        .find(|it| matches!(it, CanonicalTimelineItem::ApprovalRequest { approval_id, .. } if approval_id == "apr-fin-1"))
        .expect("approval item preserved");
    assert!(
        matches!(apr_item, CanonicalTimelineItem::ApprovalRequest { resolution: Some(_), .. }),
        "TurnFinished must mark unresolved ApprovalRequest as resolved"
    );
}

#[test]
fn respond_approval_conflict_reconciles_state_and_closes_stale_popup()
{
    let inner = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let client = Arc::new(ConflictApprovalClient {
        inner,
        conflict_next: Mutex::new(true),
    });
    let mut state = WorkspaceState::new(client);
    state.select_thread("thr-welcome").unwrap();
    let tid = "thr-welcome".to_owned();

    // Inject a stale unresolved approval into local UI state (as if a prior event was missed or overwritten).
    state.active_thread.as_mut().unwrap().turns.push(Turn {
        id: "t-stuck".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::WaitingApproval,
        started_at: "2026-12-28T10:00:00Z".into(),
        completed_at: None,
        items: vec![CanonicalTimelineItem::ApprovalRequest {
            id: "apr-stuck".into(),
            approval_id: "apr-stuck".into(),
            scope: "command".into(),
            title: "Run tests".into(),
            command_or_diff: "cargo test".into(),
            options: vec![],
            resolution: None,
        }],
        error: None,
    });
    assert!(find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_some());

    // Clicking Confirm when the daemon returns `Conflict` MUST reconcile and close the zombie popup!
    let _ = state.respond_approval(&tid, "apr-stuck", "accept".into());
    assert!(
        find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_none(),
        "Conflict response from daemon MUST reconcile and close the stale approval popup instead of trapping the user"
    );
}

#[test]
fn stale_background_get_thread_refresh_cannot_resurrect_resolved_approval()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter);
    state.select_thread("thr-welcome").unwrap();
    let tid = "thr-welcome".to_owned();

    // Seed an active turn with pending approval and snapshot it BEFORE the user clicks Approve.
    state.active_thread.as_mut().unwrap().turns.push(Turn {
        id: "t-race".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::WaitingApproval,
        started_at: "2026-12-28T10:00:00Z".into(),
        completed_at: None,
        items: vec![CanonicalTimelineItem::ApprovalRequest {
            id: "apr-race-1".into(),
            approval_id: "apr-race-1".into(),
            scope: "command".into(),
            title: "Run check".into(),
            command_or_diff: "cargo check".into(),
            options: vec![],
            resolution: None,
        }],
        error: None,
    });
    let stale_snapshot = state.active_thread.clone().unwrap();
    let gen_before_click = state.active_thread_mutation_gen;

    // User clicks Approve -> local mutation advances `active_thread_mutation_gen` and resolves card.
    state.respond_approval(&tid, "apr-race-1", "accept".into()).unwrap();
    assert!(find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_none());

    // Now the in-flight pre-click `GetThread` arrives late: MUST be discarded instead of resurrecting the popup!
    assert!(!state.merge_background_thread_refresh_if_fresh(stale_snapshot, true, gen_before_click));
    assert!(
        find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_none(),
        "stale background GetThread must never resurrect an already-approved popup"
    );
}

#[test]
fn formats_session_busy_crash_and_protocol_errors_clearly()
{
    use crate::i18n::{format_error_message, Language};

    let busy = format_error_message("agent protocol error: session busy", Language::ZhCn);
    assert!(busy.contains("进行中"), "unexpected copy: {busy}");
    let crash = format_error_message("agy acp exited before responding", Language::ZhCn);
    assert!(crash.contains("意外退出"), "unexpected copy: {crash}");
    let proto = format_error_message("agent protocol error: invalid params", Language::ZhCn);
    assert!(proto.contains("协议响应异常"), "unexpected copy: {proto}");
}
