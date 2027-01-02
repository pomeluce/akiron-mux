use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::Value;
use tokio::sync::mpsc;

use super::events::{dispatch_agy_message, format_agy_question_answers, AgyDispatchState, AgyIncomingLine, AgyPendingQuestion, AgyTurnQuestionBridge};
use super::permissions::{evaluate_agy_permission, is_safe_non_destructive_command, resolve_pending_agy_approvals_for_mode, LivePermissionDecision};
use crate::drivers::DriverEvent;

fn mk_state(turn_id: Option<&str>, mode: ApprovalPermissionMode, auto_reply_tx: Option<mpsc::UnboundedSender<(RpcId, Value)>>) -> AgyDispatchState
{
    AgyDispatchState {
        approvals: Arc::new(Mutex::new(HashMap::new())),
        question_requests: Arc::new(Mutex::new(HashMap::new())),
        question_bridge: Arc::new(Mutex::new(AgyTurnQuestionBridge::default())),
        current_turn_id: Arc::new(Mutex::new(turn_id.map(ToOwned::to_owned))),
        live_permission_mode: Arc::new(Mutex::new(mode)),
        loading_history: Arc::new(AtomicBool::new(false)),
        auto_reply_tx,
    }
}

#[test]
fn replays_phase0_redacted_agy_capture_through_real_driver_dispatcher()
{
    let raw = include_str!("../../../../../tests/vectors/agy_acp_capture.jsonl");
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-agy-1"), ApprovalPermissionMode::Ask, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let msg: AgyIncomingLine = serde_json::from_str(line).expect("parse real agy acp capture");
        dispatch_agy_message(msg, &pending, &state, &tx);
    }

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    assert!(events
        .iter()
        .any(|e| matches!(e, DriverEvent::TitleUpdated { title } if title == "Create hello.txt with hi")));
    assert!(events.iter().any(|e| matches!(e, DriverEvent::TextDelta { is_reasoning: true, .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, DriverEvent::TextDelta { is_reasoning: false, delta, .. } if delta.contains("GREEN-FALCON-99"))));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ItemUpserted {
            item: CanonicalTimelineItem::ToolCall { .. },
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(e, DriverEvent::ApprovalRequested { .. })));
    assert_eq!(state.approvals.lock().unwrap().get("agy-apr-1").map(|p| &p.rpc_id), Some(&RpcId::String("1".into())));
}

#[test]
fn dispatches_agy_ask_question_request_with_multi_select_and_other()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-agy-q"), ApprovalPermissionMode::Ask, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let raw = r#"{"jsonrpc":"2.0","id":"q7","method":"session/ask_question","params":{"questions":[{"question":"Target platforms?","is_multi_select":true,"options":["Linux","macOS","Windows"]}]}}"#;
    let msg: AgyIncomingLine = serde_json::from_str(raw).unwrap();
    dispatch_agy_message(msg, &pending, &state, &tx);

    assert!(state.question_requests.lock().unwrap().contains_key("agy-q-q7"));
    let ev = rx.try_recv().unwrap();
    assert!(matches!(
        ev,
        DriverEvent::QuestionRequested {
            item: CanonicalTimelineItem::UserQuestionRequest {
                question_request_id,
                questions,
                ..
            },
            ..
        } if question_request_id == "agy-q-q7" && questions.len() == 1 && questions[0].is_multi_select && questions[0].options.len() == 3
    ));
}

#[test]
fn dispatches_agy_usage_update_and_raw_input_permission_request()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-agy-u"), ApprovalPermissionMode::Ask, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let zero_init_raw = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"usage_update","used":0,"size":1048576}}}"#;
    dispatch_agy_message(serde_json::from_str(zero_init_raw).unwrap(), &pending, &state, &tx);
    assert!(rx.try_recv().is_err(), "zero-used init usage_update must not wipe context usage");

    let usage_raw = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"usage_update","used":13712,"size":1048576,"_meta":{"antigravity":{"turnUsage":{"inputTokens":13476,"outputTokens":236,"cachedReadTokens":0,"totalTokens":13712}}}}}}"#;
    dispatch_agy_message(serde_json::from_str(usage_raw).unwrap(), &pending, &state, &tx);

    let perm_raw = r#"{"jsonrpc":"2.0","id":"p9","method":"session/request_permission","params":{"toolCall":{"name":"run_command","kind":"execute","title":"Run tests","rawInput":{"CommandLine":"cargo test --workspace"}},"options":[{"optionId":"allow_once","name":"Allow once","kind":"allow_once"}]}}"#;
    dispatch_agy_message(serde_json::from_str(perm_raw).unwrap(), &pending, &state, &tx);

    let ev1 = rx.try_recv().unwrap();
    assert!(matches!(
        ev1,
        DriverEvent::ContextUsageUpdated {
            usage: ThreadContextUsage {
                used_tokens: 13_712,
                context_window: Some(1_048_576),
                estimated: false,
                ..
            }
        }
    ));
    let ev2 = rx.try_recv().unwrap();
    assert!(matches!(
        ev2,
        DriverEvent::ApprovalRequested {
            item: CanonicalTimelineItem::ApprovalRequest {
                command_or_diff,
                ..
            },
            ..
        } if command_or_diff == "cargo test --workspace"
    ));
}

#[test]
fn captures_agy_acp_164_pending_ask_question_tool_call_and_suppresses_plain_text_fallback()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-agy-live-q"), ApprovalPermissionMode::Ask, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let lines = [
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"call_123","name":"ask_question","args":{"questions":[{"is_multi_select":false,"options":["Red","Blue"],"question":"Pick a color?"},{"is_multi_select":true,"options":["Apple","Banana"],"question":"Pick fruits?"}]},"status":"in_progress","kind":"other","title":"Run ask_question"}}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"call_123","name":"ask_question","args":{"questions":[{"is_multi_select":false,"options":["Red","Blue"],"question":"Pick a color?"},{"is_multi_select":true,"options":["Apple","Banana"],"question":"Pick fruits?"}]},"status":"pending","kind":"other","title":"Run ask_question"}}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"\nPick a color?\n- [1] Red\n- [2] Blue\n"}}}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","messageId":"step-3","content":{"type":"text","text":"Thanks for choosing Blue!"}}}}"#,
    ];
    for line in lines {
        dispatch_agy_message(serde_json::from_str(line).unwrap(), &pending, &state, &tx);
    }

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    assert_eq!(events.len(), 2, "expected ONLY QuestionRequested + real step-3 prose, got: {events:?}");
    let DriverEvent::QuestionRequested {
        item: CanonicalTimelineItem::UserQuestionRequest {
            question_request_id, questions, ..
        },
        ..
    } = &events[0]
    else {
        panic!("expected QuestionRequested first, got {:?}", events[0]);
    };
    assert_eq!(question_request_id, "agy-q-call_123");
    assert_eq!(questions.len(), 2);
    assert!(!questions[0].is_multi_select);
    assert!(questions[1].is_multi_select);
    assert!(matches!(&events[1], DriverEvent::TextDelta { delta, is_reasoning: false, .. } if delta == "Thanks for choosing Blue!"));

    let mut rx_opt = state.question_bridge.lock().unwrap().pending_resume_rx.take();
    assert!(rx_opt.is_some());
    let pending_entry = state.question_requests.lock().unwrap().remove("agy-q-call_123").expect("pending question");
    let AgyPendingQuestion::PromptResume { questions: qs, tx: answer_tx } = pending_entry else {
        panic!("expected PromptResume variant");
    };
    let formatted = format_agy_question_answers(
        &qs,
        &QuestionResponse {
            cancelled: false,
            answers: vec![
                QuestionAnswerEntry {
                    question_id: qs[0].id.clone(),
                    answers: vec!["Blue".into()],
                },
                QuestionAnswerEntry {
                    question_id: qs[1].id.clone(),
                    answers: vec!["Apple".into(), "Banana".into()],
                },
            ],
        },
    );
    assert_eq!(formatted, "1. Pick a color?: Blue\n2. Pick fruits?: Apple, Banana");
    answer_tx.send(Some(formatted.clone())).unwrap();
    let received = rx_opt.take().unwrap().try_recv().unwrap();
    assert_eq!(received.as_deref(), Some("1. Pick a color?: Blue\n2. Pick fruits?: Apple, Banana"));
}

#[test]
fn live_permission_mode_enforces_both_directions_mid_turn_and_resolves_open_approvals()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel();
    let state = mk_state(Some("turn-perm-live"), ApprovalPermissionMode::Ask, Some(reply_tx.clone()));
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();

    // 1. In `Ask` mode, benign `echo ONE` MUST prompt the user.
    let p1 = r#"{"jsonrpc":"2.0","id":"1","method":"session/request_permission","params":{"toolCall":{"name":"run_command","kind":"execute","title":"echo ONE","rawInput":{"CommandLine":"echo ONE"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#;
    dispatch_agy_message(serde_json::from_str(p1).unwrap(), &pending, &state, &ev_tx);
    assert!(matches!(ev_rx.try_recv().unwrap(), DriverEvent::ApprovalRequested { .. }));
    assert!(reply_rx.try_recv().is_err());

    // 2. Switching `Ask -> FullAccess` mid-turn immediately resolves the ALREADY-OPEN approval card!
    *state.live_permission_mode.lock().unwrap() = ApprovalPermissionMode::FullAccess;
    resolve_pending_agy_approvals_for_mode(ApprovalPermissionMode::FullAccess, &state.approvals, &reply_tx, &ev_tx);
    let (rid1, payload1) = reply_rx.try_recv().expect("open approval must be auto-replied immediately");
    assert_eq!(rid1, RpcId::String("1".into()));
    assert_eq!(payload1["outcome"]["optionId"], "allow");
    assert!(matches!(
        ev_rx.try_recv().unwrap(),
        DriverEvent::ApprovalResolved { approval_id, option_id: Some(opt) } if approval_id == "agy-apr-1" && opt == "allow"
    ));

    // 3. While in `FullAccess`, even risky `rm -rf /tmp/x` auto-approves without prompting.
    let p2 = r#"{"jsonrpc":"2.0","id":"2","method":"session/request_permission","params":{"toolCall":{"name":"run_command","kind":"execute","title":"rm -rf /tmp/x","rawInput":{"CommandLine":"rm -rf /tmp/x"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#;
    dispatch_agy_message(serde_json::from_str(p2).unwrap(), &pending, &state, &ev_tx);
    let (rid2, _) = reply_rx.try_recv().expect("FullAccess must auto-approve incoming request");
    assert_eq!(rid2, RpcId::String("2".into()));
    assert!(ev_rx.try_recv().is_err());

    // 4. Switching `FullAccess -> Ask` mid-turn IMMEDIATELY prompts on the very next command!
    *state.live_permission_mode.lock().unwrap() = ApprovalPermissionMode::Ask;
    let p3 = r#"{"jsonrpc":"2.0","id":"3","method":"session/request_permission","params":{"toolCall":{"name":"run_command","kind":"execute","title":"echo THREE","rawInput":{"CommandLine":"echo THREE"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#;
    dispatch_agy_message(serde_json::from_str(p3).unwrap(), &pending, &state, &ev_tx);
    assert!(matches!(ev_rx.try_recv().unwrap(), DriverEvent::ApprovalRequested { .. }));
    assert!(reply_rx.try_recv().is_err());

    // 5. Verify AutoEdit & Plan safety classifier.
    assert!(is_safe_non_destructive_command("cargo test --workspace && echo OK"));
    assert!(!is_safe_non_destructive_command("echo hi && rm -rf /tmp/x"));
    assert!(!is_safe_non_destructive_command("git push --force"));
    let opts = vec![
        ApprovalOption {
            option_id: "allow".into(),
            label: "Allow".into(),
            kind: ApprovalOptionKind::AllowOnce,
        },
        ApprovalOption {
            option_id: "deny".into(),
            label: "Deny".into(),
            kind: ApprovalOptionKind::DenyOnce,
        },
    ];
    assert_eq!(
        evaluate_agy_permission(ApprovalPermissionMode::AutoEdit, "edit_file", "edit", "", &opts),
        LivePermissionDecision::AutoAllow("allow".into())
    );
    assert_eq!(
        evaluate_agy_permission(ApprovalPermissionMode::AutoEdit, "run_command", "execute", "rm -rf /tmp/x", &opts),
        LivePermissionDecision::PromptUser
    );
    assert_eq!(
        evaluate_agy_permission(ApprovalPermissionMode::Plan, "write_file", "edit", "", &opts),
        LivePermissionDecision::AutoDeny("deny".into())
    );
}

#[test]
fn agy_tool_completion_resolves_stale_pending_approval_and_session_load_suppresses_replay()
{
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let state = mk_state(Some("turn-agy-clean"), ApprovalPermissionMode::Ask, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    // During `session/load`, replayed updates must NOT emit ghost question/tool events.
    state.loading_history.store(true, std::sync::atomic::Ordering::SeqCst);
    let replay = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"old_q","name":"ask_question","args":{"questions":[{"question":"Stale?"}]},"status":"pending"}}}"#;
    dispatch_agy_message(serde_json::from_str(replay).unwrap(), &pending, &state, &tx);
    assert!(rx.try_recv().is_err(), "session/load replay must not emit live events");
    state.loading_history.store(false, std::sync::atomic::Ordering::SeqCst);

    // Once a tool call finishes, any still-pending approval for that `toolCallId` auto-resolves (`#48`).
    let perm = r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"toolCall":{"toolCallId":"call_99","name":"run_command","kind":"execute","title":"echo ok"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]}}"#;
    dispatch_agy_message(serde_json::from_str(perm).unwrap(), &pending, &state, &tx);
    assert!(state.approvals.lock().unwrap().contains_key("agy-apr-p1"));
    let _ = rx.try_recv().unwrap();

    let done = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"call_99","name":"run_command","status":"completed","kind":"execute"}}}"#;
    dispatch_agy_message(serde_json::from_str(done).unwrap(), &pending, &state, &tx);
    assert!(!state.approvals.lock().unwrap().contains_key("agy-apr-p1"));
    let mut saw_resolved = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, DriverEvent::ApprovalResolved { approval_id, .. } if approval_id == "agy-apr-p1") {
            saw_resolved = true;
        }
    }
    assert!(saw_resolved, "completing tool_call must emit ApprovalResolved for stale pending approval");
}
