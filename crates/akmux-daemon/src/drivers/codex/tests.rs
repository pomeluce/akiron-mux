use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use tokio::sync::mpsc;

use super::*;
use crate::drivers::DriverEvent;

fn mk_state(pending_local: Option<&str>) -> CodexDispatchState
{
    CodexDispatchState {
        approvals: Arc::new(Mutex::new(HashMap::new())),
        questions: Arc::new(Mutex::new(HashMap::new())),
        active_turn_map: Arc::new(Mutex::new(HashMap::new())),
        pending_local_turn: Arc::new(Mutex::new(pending_local.map(ToOwned::to_owned))),
        current_codex_turn_id: Arc::new(Mutex::new(None)),
        last_context_window: Arc::new(Mutex::new(None)),
        auto_approve_in_flight: Arc::new(AtomicBool::new(false)),
        auto_reply_tx: None,
    }
}

#[test]
fn replays_phase0_redacted_codex_capture_through_real_driver_dispatcher()
{
    let raw = include_str!("../../../../../tests/vectors/codex_app_server_capture.jsonl");
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-local-1"));
    let (tx, mut rx) = mpsc::unbounded_channel();

    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let msg: CodexIncomingLine = serde_json::from_str(line).expect("parse real codex capture");
        dispatch_codex_message(msg, &pending, &state, &tx);
    }

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    assert!(events
        .iter()
        .any(|e| matches!(e, DriverEvent::TextDelta { is_reasoning: true, turn_id, .. } if turn_id == "turn-local-1")));
    assert!(events
        .iter()
        .any(|e| matches!(e, DriverEvent::TextDelta { is_reasoning: false, delta, .. } if delta.contains("BLUE-TIGER-42"))));
    assert!(events.iter().any(|e| matches!(e, DriverEvent::ApprovalRequested { .. })));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::TurnCompleted {
            status: TurnStatus::Completed,
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::TurnCompleted {
            status: TurnStatus::Cancelled,
            ..
        }
    )));
    assert_eq!(
        state.approvals.lock().unwrap().len(),
        0,
        "serverRequest/resolved + turn/completed must clear pending approvals"
    );
}

#[test]
fn codex_server_request_filtering_item_completed_and_server_resolved_clean_approvals()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-clean-1"));
    let (tx, mut rx) = mpsc::unbounded_channel();

    // Non-approval server requests (auth refresh / attestation) must NEVER spawn approval cards.
    let auth_req = r#"{"id":7,"method":"account/chatgptAuthTokens/refresh","params":{"reason":"unauthorized"}}"#;
    dispatch_codex_message(serde_json::from_str(auth_req).unwrap(), &pending, &state, &tx);
    assert!(state.approvals.lock().unwrap().is_empty());
    assert!(rx.try_recv().is_err());

    // Command approval auto-clears when `item/completed` arrives for that `itemId` (`#48`).
    let apr = r#"{"id":88,"method":"item/commandExecution/requestApproval","params":{"threadId":"th-1","turnId":"ct-1","itemId":"call-88","command":"cargo check"}}"#;
    dispatch_codex_message(serde_json::from_str(apr).unwrap(), &pending, &state, &tx);
    assert!(state.approvals.lock().unwrap().contains_key("codex-apr-88"));
    let _ = rx.try_recv().unwrap();

    let done = r#"{"method":"item/completed","params":{"threadId":"th-1","turnId":"ct-1","item":{"type":"commandExecution","id":"call-88","command":"cargo check"}}}"#;
    dispatch_codex_message(serde_json::from_str(done).unwrap(), &pending, &state, &tx);
    assert!(!state.approvals.lock().unwrap().contains_key("codex-apr-88"));
    let mut saw_resolved = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, DriverEvent::ApprovalResolved { approval_id, .. } if approval_id == "codex-apr-88") {
            saw_resolved = true;
        }
    }
    assert!(saw_resolved, "item/completed must emit ApprovalResolved for stale pending approval");
}

#[test]
fn dispatches_codex_context_compaction_lifecycle_and_resets_context_usage()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-cmp-1"));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let lines = [
        r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"th-1","tokenUsage":{"modelContextWindow":272000,"last":{"inputTokens":240000,"outputTokens":10000,"totalTokens":250000}}}}"#,
        r#"{"method":"turn/started","params":{"threadId":"th-1","turn":{"id":"codex-t-9"}}}"#,
        r#"{"method":"item/started","params":{"threadId":"th-1","turnId":"codex-t-9","item":{"id":"cc-1","type":"contextCompaction"}}}"#,
        r#"{"method":"item/completed","params":{"threadId":"th-1","turnId":"codex-t-9","item":{"id":"cc-1","type":"contextCompaction"}}}"#,
        r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"codex-t-9","status":"completed"}}}"#,
    ];
    for (idx, line) in lines.iter().enumerate() {
        let msg: CodexIncomingLine = serde_json::from_str(line).unwrap();
        dispatch_codex_message(msg, &pending, &state, &tx);
        if idx == 1 {
            assert_eq!(state.current_codex_turn_id.lock().unwrap().as_deref(), Some("codex-t-9"));
        }
    }
    assert_eq!(*state.current_codex_turn_id.lock().unwrap(), None);

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ItemUpserted {
            turn_id,
            item: CanonicalTimelineItem::ContextCompaction {
                id,
                status: ToolCallStatus::Completed,
                ..
            }
        } if turn_id == "turn-cmp-1" && id == "cc-1"
    )));
    // Must emit a post-compaction usage reset preserving context_window = 272000 (`#3`).
    let usages: Vec<&ThreadContextUsage> = events
        .iter()
        .filter_map(|e| match e {
            DriverEvent::ContextUsageUpdated { usage } => Some(usage),
            _ => None,
        })
        .collect();
    assert_eq!(usages.len(), 2);
    assert_eq!(usages[0].used_tokens, 250_000);
    assert_eq!(usages[1].used_tokens, 0);
    assert_eq!(usages[1].context_window, Some(272_000));
}

#[test]
fn dispatches_codex_request_user_input_as_question_request()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-q-1"));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let raw = r#"{"id":42,"method":"item/tool/requestUserInput","params":{"threadId":"th-1","turnId":"ct-1","itemId":"it-1","isBlocking":true,"questions":[{"id":"db","header":"Storage","question":"Choose DB","isOther":true,"isSecret":false,"options":[{"label":"SQLite","description":"Local"},{"label":"Postgres","description":"Server"}]}]}}"#;
    let msg: CodexIncomingLine = serde_json::from_str(raw).unwrap();
    dispatch_codex_message(msg, &pending, &state, &tx);

    assert!(state.approvals.lock().unwrap().is_empty(), "must NOT misroute question as approval");
    assert!(state.questions.lock().unwrap().contains_key("codex-q-42"));
    let ev = rx.try_recv().unwrap();
    match ev {
        DriverEvent::QuestionRequested {
            turn_id,
            item: CanonicalTimelineItem::UserQuestionRequest {
                question_request_id, questions, ..
            },
        } => {
            assert_eq!(turn_id, "turn-q-1");
            assert_eq!(question_request_id, "codex-q-42");
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].id, "db");
            assert_eq!(questions[0].options.len(), 2);
            assert!(questions[0].allow_other);
        }
        other => panic!("expected QuestionRequested, got {other:?}"),
    }
}

#[test]
fn codex_approval_policy_never_emits_invalid_on_failure_and_supports_mid_turn_auto_approve()
{
    assert_eq!(normalize_codex_approval_policy(Some("on-failure")), "on-request");
    assert_eq!(normalize_codex_approval_policy(Some("untrusted")), "untrusted");
    assert_eq!(normalize_codex_approval_policy(Some("never")), "never");

    let pending = Arc::new(Mutex::new(HashMap::new()));
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel();
    let mut state = mk_state(Some("turn-auto-1"));
    state.auto_approve_in_flight.store(true, std::sync::atomic::Ordering::SeqCst);
    state.auto_reply_tx = Some(reply_tx);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let raw = r#"{"id":99,"method":"item/commandExecution/requestApproval","params":{"turnId":"ct-1","command":"cargo test"}}"#;
    let msg: CodexIncomingLine = serde_json::from_str(raw).unwrap();
    dispatch_codex_message(msg, &pending, &state, &tx);

    let (rpc_id, payload) = reply_rx.try_recv().expect("must auto-reply when FullAccess is active mid-turn");
    assert_eq!(rpc_id, RpcId::Number(99));
    assert_eq!(payload["decision"], "acceptForSession");
    assert!(rx.try_recv().is_err(), "auto-approved request should not block user");
}
