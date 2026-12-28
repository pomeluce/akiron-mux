use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::json;
use tokio::sync::mpsc;

use super::*;
use crate::drivers::DriverEvent;

#[test]
fn dispatches_pi_rpc_streaming_events_and_waits_for_agent_settled()
{
    let pending: PiPendingMap = Arc::new(Mutex::new(HashMap::new()));
    let dialogs: PiPendingDialogMap = Arc::new(Mutex::new(HashMap::new()));
    let cur_turn = Arc::new(Mutex::new(Some("turn-pi-1".to_owned())));
    let streaming = Arc::new(AtomicBool::new(false));
    let msg_seq = Arc::new(AtomicU64::new(0));
    let compaction_seq = Arc::new(AtomicU64::new(0));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let records = [
        json!({"type": "agent_start"}),
        json!({"type": "message_start"}),
        json!({"type": "message_update", "assistantMessageEvent": {"type": "thinking_delta", "contentIndex": 0, "delta": "Checking files"}}),
        json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "Step 1"}}),
        json!({"type": "tool_execution_start", "toolCallId": "tc-1", "toolName": "read", "args": {"path": "src/main.rs"}}),
        json!({"type": "tool_execution_end", "toolCallId": "tc-1", "toolName": "read", "args": {"path": "src/main.rs"}, "result": {"content": [{"type": "text", "text": "fn main() {}"}]}, "isError": false, "durationMs": 12}),
        json!({"type": "message_start"}),
        json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "All good!"}}),
        json!({"type": "agent_end", "messages": [], "willRetry": true}),
        json!({"type": "session_info_changed", "name": "Pi Session Title"}),
        json!({"type": "agent_settled", "aborted": false}),
    ];

    for rec in &records {
        dispatch_pi_record(rec, &pending, &dialogs, &cur_turn, &streaming, &msg_seq, &compaction_seq, &tx);
    }

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    let text_item_ids: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            DriverEvent::TextDelta { item_id, is_reasoning: false, .. } => Some(item_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text_item_ids.len(), 2);
    assert_ne!(text_item_ids[0], text_item_ids[1], "multi-step assistant messages must not collide on contentIndex=0");
    assert!(events
        .iter()
        .any(|e| matches!(e, DriverEvent::TextDelta { is_reasoning: true, delta, .. } if delta == "Checking files")));
    assert!(events
        .iter()
        .any(|e| matches!(e, DriverEvent::TextDelta { is_reasoning: false, delta, .. } if delta == "All good!")));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ItemUpserted {
            item: CanonicalTimelineItem::ToolCall {
                tool_kind: ToolCallKind::FileRead,
                status: ToolCallStatus::Completed,
                ..
            },
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(e, DriverEvent::TitleUpdated { title } if title == "Pi Session Title")));
    let completed_count = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                DriverEvent::TurnCompleted {
                    status: TurnStatus::Completed,
                    ..
                }
            )
        })
        .count();
    assert_eq!(completed_count, 1, "must complete strictly on agent_settled, not agent_end");
}

#[test]
fn dispatches_pi_compaction_start_end_for_completed_aborted_and_failed()
{
    let pending: PiPendingMap = Arc::new(Mutex::new(HashMap::new()));
    let dialogs: PiPendingDialogMap = Arc::new(Mutex::new(HashMap::new()));
    let cur_turn = Arc::new(Mutex::new(Some("turn-pi-cmp".to_owned())));
    let streaming = Arc::new(AtomicBool::new(false));
    let msg_seq = Arc::new(AtomicU64::new(0));
    let compaction_seq = Arc::new(AtomicU64::new(0));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let records = [
        json!({"type": "compaction_start", "reason": "threshold"}),
        json!({"type": "compaction_end", "reason": "threshold", "result": {"tokensBefore": 150000, "estimatedTokensAfter": 32000}, "aborted": false}),
        json!({"type": "compaction_start", "reason": "manual"}),
        json!({"type": "compaction_end", "reason": "manual", "aborted": true}),
        json!({"type": "compaction_start", "reason": "overflow"}),
        json!({"type": "compaction_end", "reason": "overflow", "aborted": false, "errorMessage": "rate limit exceeded"}),
    ];
    for rec in &records {
        dispatch_pi_record(rec, &pending, &dialogs, &cur_turn, &streaming, &msg_seq, &compaction_seq, &tx);
    }

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ItemUpserted {
            item: CanonicalTimelineItem::ContextCompaction {
                id,
                status: ToolCallStatus::Completed,
                tokens_before: Some(150_000),
                tokens_after: Some(32_000),
                error: None,
            },
            ..
        } if id == "pi-compact-1"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ContextUsageUpdated {
            usage: ThreadContextUsage { used_tokens: 32_000, .. }
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ItemUpserted {
            item: CanonicalTimelineItem::ContextCompaction {
                id,
                status: ToolCallStatus::Cancelled,
                ..
            },
            ..
        } if id == "pi-compact-2"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        DriverEvent::ItemUpserted {
            item: CanonicalTimelineItem::ContextCompaction {
                id,
                status: ToolCallStatus::Failed,
                error: Some(err),
                ..
            },
            ..
        } if id == "pi-compact-3" && err.contains("rate limit")
    )));
}

#[test]
fn dispatches_pi_extension_ui_select_and_input_dialogs_as_question_requests()
{
    let pending: PiPendingMap = Arc::new(Mutex::new(HashMap::new()));
    let dialogs: PiPendingDialogMap = Arc::new(Mutex::new(HashMap::new()));
    let cur_turn = Arc::new(Mutex::new(Some("turn-pi-q".to_owned())));
    let streaming = Arc::new(AtomicBool::new(false));
    let msg_seq = Arc::new(AtomicU64::new(0));
    let compaction_seq = Arc::new(AtomicU64::new(0));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let records = [
        json!({"type": "extension_ui_request", "id": "u1", "method": "select", "title": "Pick mode", "options": ["Fast", "Safe"]}),
        json!({"type": "extension_ui_request", "id": "u2", "method": "input", "title": "Branch name", "placeholder": "feat/..."}),
    ];
    for rec in &records {
        dispatch_pi_record(rec, &pending, &dialogs, &cur_turn, &streaming, &msg_seq, &compaction_seq, &tx);
    }

    assert!(dialogs.lock().unwrap().contains_key("pi-q-u1"));
    assert!(dialogs.lock().unwrap().contains_key("pi-q-u2"));
    let ev1 = rx.try_recv().unwrap();
    assert!(matches!(
        ev1,
        DriverEvent::QuestionRequested {
            item: CanonicalTimelineItem::UserQuestionRequest {
                question_request_id,
                questions,
                ..
            },
            ..
        } if question_request_id == "pi-q-u1" && questions.len() == 1 && questions[0].options.len() == 2
    ));
    let ev2 = rx.try_recv().unwrap();
    assert!(matches!(
        ev2,
        DriverEvent::QuestionRequested {
            item: CanonicalTimelineItem::UserQuestionRequest {
                question_request_id,
                questions,
                ..
            },
            ..
        } if question_request_id == "pi-q-u2" && questions.len() == 1 && questions[0].allow_other && questions[0].options.is_empty()
    ));
}
