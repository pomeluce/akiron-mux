use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::Value;
use tokio::sync::mpsc;

use super::{PiPendingDialog, PiPendingDialogMap, PiPendingMap};
use crate::drivers::{redact_driver_error, DriverError, DriverEvent};

#[allow(clippy::too_many_arguments)]
pub fn dispatch_pi_record(
    val: &Value,
    pending: &PiPendingMap,
    pending_dialogs: &PiPendingDialogMap,
    current_turn_id: &Arc<Mutex<Option<TurnId>>>,
    is_streaming: &Arc<AtomicBool>,
    msg_seq: &Arc<AtomicU64>,
    compaction_seq: &Arc<AtomicU64>,
    events: &mpsc::UnboundedSender<DriverEvent>,
)
{
    let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
    if kind == "response" {
        if let Some(id) = val.get("id").and_then(Value::as_str) {
            if let Some(tx) = pending.lock().ok().and_then(|mut m| m.remove(id)) {
                let ok = val.get("success").and_then(Value::as_bool).unwrap_or(false);
                if ok {
                    let _ = tx.send(Ok(val.get("data").cloned().unwrap_or(Value::Null)));
                } else {
                    let err = val.get("error").and_then(Value::as_str).unwrap_or("pi command failed");
                    let _ = tx.send(Err(DriverError::Protocol(redact_driver_error(err))));
                }
            }
        }
        return;
    }

    let turn_id = current_turn_id.lock().ok().and_then(|g| g.clone()).unwrap_or_else(|| "pi-turn".to_owned());

    match kind {
        "agent_start" => {
            is_streaming.store(true, Ordering::SeqCst);
            msg_seq.fetch_add(1, Ordering::SeqCst);
        }
        "turn_start" | "message_start" => {
            msg_seq.fetch_add(1, Ordering::SeqCst);
        }
        "message_update" => {
            let ev = val.get("assistantMessageEvent").unwrap_or(&Value::Null);
            let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
            let idx = ev.get("contentIndex").and_then(Value::as_u64).unwrap_or(0);
            let seq = msg_seq.load(Ordering::SeqCst);
            match ev_type {
                "text_delta" => {
                    if let Some(delta) = ev.get("delta").and_then(Value::as_str) {
                        let _ = events.send(DriverEvent::TextDelta {
                            turn_id,
                            item_id: format!("pi-msg-{seq}-{idx}"),
                            is_reasoning: false,
                            delta: delta.to_owned(),
                        });
                    }
                }
                "thinking_delta" => {
                    if let Some(delta) = ev.get("delta").and_then(Value::as_str) {
                        let _ = events.send(DriverEvent::TextDelta {
                            turn_id,
                            item_id: format!("pi-think-{seq}-{idx}"),
                            is_reasoning: true,
                            delta: delta.to_owned(),
                        });
                    }
                }
                _ => {}
            }
        }
        "tool_execution_start" | "tool_execution_update" | "tool_execution_end" => {
            let call_id = val.get("toolCallId").and_then(Value::as_str).unwrap_or("pi-tool").to_owned();
            let tool_name = val.get("toolName").and_then(Value::as_str).unwrap_or("tool").to_owned();
            let tool_kind = match tool_name.as_str() {
                "bash" | "powershell" => ToolCallKind::Command,
                "read" | "ls" => ToolCallKind::FileRead,
                "edit" | "write" => ToolCallKind::FileWrite,
                "grep" | "find" => ToolCallKind::Search,
                _ if tool_name.starts_with("mcp__") => ToolCallKind::Mcp,
                _ => ToolCallKind::Other,
            };
            let is_err = val.get("isError").and_then(Value::as_bool).unwrap_or(false);
            let status = match kind {
                "tool_execution_end" if is_err => ToolCallStatus::Failed,
                "tool_execution_end" => ToolCallStatus::Completed,
                _ => ToolCallStatus::Running,
            };
            let raw_output = val.get("result").or_else(|| val.get("partialResult")).map(extract_pi_content_text).unwrap_or_default();
            let args = val.get("args").cloned().unwrap_or(Value::Null);
            let title = summarize_pi_tool_title(&tool_name, &args);
            let _ = events.send(DriverEvent::ItemUpserted {
                turn_id,
                item: CanonicalTimelineItem::ToolCall {
                    id: call_id,
                    tool_name,
                    tool_kind,
                    title,
                    args,
                    output: redact_driver_error(&raw_output),
                    status,
                    duration_ms: val.get("durationMs").and_then(Value::as_u64),
                },
            });
        }
        "compaction_start" => {
            let seq = compaction_seq.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = events.send(DriverEvent::ItemUpserted {
                turn_id,
                item: CanonicalTimelineItem::ContextCompaction {
                    id: format!("pi-compact-{seq}"),
                    status: ToolCallStatus::Running,
                    tokens_before: None,
                    tokens_after: None,
                    error: None,
                },
            });
        }
        "compaction_end" => {
            let seq = compaction_seq.load(Ordering::SeqCst).max(1);
            let aborted = val.get("aborted").and_then(Value::as_bool).unwrap_or(false);
            let error_msg = val
                .get("errorMessage")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(redact_driver_error);
            let result = val.get("result").filter(|v| v.is_object());
            let tokens_before = result.and_then(|r| r.get("tokensBefore")).and_then(Value::as_u64);
            let tokens_after = result.and_then(|r| r.get("estimatedTokensAfter")).and_then(Value::as_u64);
            let status = if aborted {
                ToolCallStatus::Cancelled
            } else if result.is_none() || error_msg.is_some() {
                ToolCallStatus::Failed
            } else {
                ToolCallStatus::Completed
            };
            let _ = events.send(DriverEvent::ItemUpserted {
                turn_id,
                item: CanonicalTimelineItem::ContextCompaction {
                    id: format!("pi-compact-{seq}"),
                    status,
                    tokens_before,
                    tokens_after,
                    error: error_msg,
                },
            });
            if status == ToolCallStatus::Completed {
                if let Some(used_tokens) = tokens_after.filter(|&t| t > 0) {
                    let _ = events.send(DriverEvent::ContextUsageUpdated {
                        usage: ThreadContextUsage {
                            used_tokens,
                            context_window: None,
                            input_tokens: Some(used_tokens),
                            output_tokens: None,
                            cached_tokens: None,
                            estimated: true,
                        },
                    });
                }
            }
        }
        "session_info_changed" => {
            if let Some(name) = val.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                let _ = events.send(DriverEvent::TitleUpdated { title: name.to_owned() });
            }
        }
        "extension_ui_request" => {
            let ext_id = val.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
            let method = val.get("method").and_then(Value::as_str).unwrap_or("");
            match method {
                "select" | "confirm" | "input" | "editor" if !ext_id.is_empty() => {
                    let qid = format!("pi-q-{ext_id}");
                    let title = redact_driver_error(val.get("title").and_then(Value::as_str).unwrap_or("Input required"));
                    let question = match method {
                        "select" => {
                            let options = val
                                .get("options")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(Value::as_str)
                                        .map(|s| QuestionOption {
                                            label: redact_driver_error(s),
                                            description: String::new(),
                                        })
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default();
                            UserQuestionItem {
                                id: "value".into(),
                                header: String::new(),
                                question: title.clone(),
                                allow_other: options.is_empty(),
                                options,
                                is_multi_select: false,
                                is_secret: false,
                                placeholder: None,
                                prefill: None,
                            }
                        }
                        "confirm" => {
                            let body = val
                                .get("message")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                                .map(redact_driver_error)
                                .unwrap_or_else(|| title.clone());
                            UserQuestionItem {
                                id: "confirmed".into(),
                                header: title.clone(),
                                question: body,
                                options: vec![
                                    QuestionOption {
                                        label: "Confirm".into(),
                                        description: String::new(),
                                    },
                                    QuestionOption {
                                        label: "Cancel".into(),
                                        description: String::new(),
                                    },
                                ],
                                is_multi_select: false,
                                allow_other: false,
                                is_secret: false,
                                placeholder: None,
                                prefill: None,
                            }
                        }
                        _ => UserQuestionItem {
                            id: "value".into(),
                            header: String::new(),
                            question: title.clone(),
                            options: Vec::new(),
                            is_multi_select: false,
                            allow_other: true,
                            is_secret: false,
                            placeholder: val.get("placeholder").and_then(Value::as_str).map(ToOwned::to_owned),
                            prefill: val.get("prefill").and_then(Value::as_str).map(ToOwned::to_owned),
                        },
                    };
                    if let Ok(mut map) = pending_dialogs.lock() {
                        map.insert(
                            qid.clone(),
                            PiPendingDialog {
                                ext_id,
                                method: method.to_owned(),
                            },
                        );
                    }
                    let _ = events.send(DriverEvent::QuestionRequested {
                        turn_id,
                        item: CanonicalTimelineItem::UserQuestionRequest {
                            id: qid.clone(),
                            question_request_id: qid,
                            title,
                            questions: vec![question],
                            resolution: None,
                        },
                    });
                }
                "notify" => {
                    let msg = val.get("message").and_then(Value::as_str).unwrap_or("");
                    if !msg.trim().is_empty() {
                        let level = match val.get("notifyType").and_then(Value::as_str).unwrap_or("info") {
                            "error" => NoticeLevel::Error,
                            "warning" => NoticeLevel::Warning,
                            _ => NoticeLevel::Info,
                        };
                        let _ = events.send(DriverEvent::ItemUpserted {
                            turn_id,
                            item: CanonicalTimelineItem::SystemNotice {
                                id: format!("pi-notify-{}", uuid::Uuid::new_v4()),
                                level,
                                message: redact_driver_error(msg),
                                code: None,
                            },
                        });
                    }
                }
                "setTitle" => {
                    if let Some(t) = val.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                        let _ = events.send(DriverEvent::TitleUpdated { title: t.to_owned() });
                    }
                }
                _ => {}
            }
        }
        "extension_error" => {
            let msg = val.get("error").and_then(Value::as_str).unwrap_or("Pi extension error");
            let _ = events.send(DriverEvent::ItemUpserted {
                turn_id,
                item: CanonicalTimelineItem::SystemNotice {
                    id: format!("pi-ext-err-{}", uuid::Uuid::new_v4()),
                    level: NoticeLevel::Warning,
                    message: redact_driver_error(msg),
                    code: None,
                },
            });
        }
        "agent_settled" => {
            is_streaming.store(false, Ordering::SeqCst);
            let aborted = val.get("aborted").and_then(Value::as_bool).unwrap_or(false);
            let status = if aborted { TurnStatus::Cancelled } else { TurnStatus::Completed };
            let _ = events.send(DriverEvent::TurnCompleted { turn_id, status, error: None });
        }
        _ => {}
    }
}

fn summarize_pi_tool_title(tool_name: &str, args: &Value) -> String
{
    if let Some(cmd) = args.get("command").and_then(Value::as_str) {
        return cmd.to_owned();
    }
    if let Some(path) = args.get("path").and_then(Value::as_str) {
        return path.to_owned();
    }
    tool_name.to_owned()
}

pub(crate) fn extract_pi_content_text(val: &Value) -> String
{
    if let Some(s) = val.as_str() {
        return s.to_owned();
    }
    let arr = val.get("content").and_then(Value::as_array).or_else(|| val.as_array());
    arr.map(|items| {
        items
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str).or_else(|| item.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    })
    .unwrap_or_default()
}
