//! Antigravity ACP incoming message dispatcher (permissions, interactive questions, streaming thoughts/tools/compactions).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

pub use super::permissions::{evaluate_agy_permission, AgyPendingApproval, LivePermissionDecision};
pub use super::AgyIncomingLine;
use crate::drivers::jsonrpc::{JsonRpcStdioProcess, PendingRpcMap};
use crate::drivers::{redact_driver_error, DriverEvent};

#[derive(Debug)]
pub enum AgyPendingQuestion
{
    Rpc
    {
        rpc_id: RpcId,
        is_permission_wrapper: bool,
        allow_option_id: Option<String>,
    },
    /// Antigravity 1.6.4 ACP `ask_question` tool flow: `agy acp` emits
    /// `tool_call_update(name="ask_question", status="pending")`, sends a plain-text fallback
    /// `agent_message_chunk` (no `messageId`), and returns `session/prompt` with `stopReason="end_turn"`.
    /// Submitting the floating Question Card resumes the same turn by sending the formatted answer
    /// via the next `session/prompt`.
    PromptResume
    {
        questions: Vec<UserQuestionItem>,
        tx: oneshot::Sender<Option<String>>,
    },
}

#[derive(Default)]
pub struct AgyTurnQuestionBridge
{
    pub pending_resume_rx: Option<oneshot::Receiver<Option<String>>>,
    pub suppress_fallback_chunk: bool,
}

pub fn format_agy_question_answers(questions: &[UserQuestionItem], response: &QuestionResponse) -> String
{
    let mut lines = Vec::new();
    for (idx, q) in questions.iter().enumerate() {
        let joined = response
            .answers
            .iter()
            .find(|a| a.question_id == q.id)
            .map(|a| a.answers.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        if joined.is_empty() {
            continue;
        }
        if questions.len() == 1 {
            return joined;
        }
        let label = if q.question.trim().is_empty() { &q.header } else { &q.question };
        lines.push(format!("{}. {}: {joined}", idx + 1, label.trim()));
    }
    if lines.is_empty() {
        response
            .answers
            .iter()
            .flat_map(|a| a.answers.iter().map(|s| s.trim()).filter(|s| !s.is_empty()))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        lines.join("\n")
    }
}

fn rpc_id_token(id: &RpcId) -> String
{
    match id {
        RpcId::Number(n) => n.to_string(),
        RpcId::String(s) => s.clone(),
    }
}

pub struct AgyDispatchState
{
    pub approvals: Arc<Mutex<HashMap<String, AgyPendingApproval>>>,
    pub question_requests: Arc<Mutex<HashMap<String, AgyPendingQuestion>>>,
    pub question_bridge: Arc<Mutex<AgyTurnQuestionBridge>>,
    pub current_turn_id: Arc<Mutex<Option<TurnId>>>,
    pub live_permission_mode: Arc<Mutex<ApprovalPermissionMode>>,
    pub auto_reply_tx: Option<mpsc::UnboundedSender<(RpcId, Value)>>,
}

pub fn dispatch_agy_message(msg: AgyIncomingLine, pending: &PendingRpcMap, state: &AgyDispatchState, events: &mpsc::UnboundedSender<DriverEvent>)
{
    let turn_id = state.current_turn_id.lock().ok().and_then(|g| g.clone()).unwrap_or_else(|| "turn-unknown".to_owned());

    match (msg.id, msg.method) {
        (Some(req_id), Some(method)) if matches!(method.as_str(), "session/ask_question" | "session/request_user_input" | "ask_question" | "session/elicit") => {
            let params = msg.params.unwrap_or(Value::Null);
            let qid = format!("agy-q-{}", rpc_id_token(&req_id));
            let questions = parse_agy_questions(params.get("questions").unwrap_or(&Value::Null));
            if !questions.is_empty() {
                if let Ok(mut map) = state.question_requests.lock() {
                    map.insert(
                        qid.clone(),
                        AgyPendingQuestion::Rpc {
                            rpc_id: req_id,
                            is_permission_wrapper: false,
                            allow_option_id: None,
                        },
                    );
                }
                let title = params["title"]
                    .as_str()
                    .map(redact_driver_error)
                    .or_else(|| questions.first().map(|q| if q.header.is_empty() { q.question.clone() } else { q.header.clone() }))
                    .unwrap_or_else(|| "Question".into());
                let _ = events.send(DriverEvent::QuestionRequested {
                    turn_id,
                    item: CanonicalTimelineItem::UserQuestionRequest {
                        id: qid.clone(),
                        question_request_id: qid,
                        title,
                        questions,
                        resolution: None,
                    },
                });
            }
        }
        (Some(req_id), Some(method)) if method == "session/request_permission" => {
            let params = msg.params.unwrap_or(Value::Null);
            let tool_call = &params["toolCall"];
            let tool_args = if !tool_call["args"].is_null() { &tool_call["args"] } else { &tool_call["rawInput"] };
            let tool_name = tool_call["name"].as_str().unwrap_or("");
            let embedded_q = tool_args.get("questions").or_else(|| params.get("questions"));
            if tool_name == "ask_question" || embedded_q.and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
                let questions = parse_agy_questions(embedded_q.unwrap_or(&Value::Null));
                if !questions.is_empty() {
                    let qid = format!("agy-q-{}", rpc_id_token(&req_id));
                    let allow_opt = params["options"]
                        .as_array()
                        .and_then(|arr| arr.iter().find(|o| o["kind"].as_str().unwrap_or("").starts_with("allow")))
                        .and_then(|o| o["optionId"].as_str())
                        .map(ToOwned::to_owned);
                    if let Ok(mut map) = state.question_requests.lock() {
                        map.insert(
                            qid.clone(),
                            AgyPendingQuestion::Rpc {
                                rpc_id: req_id,
                                is_permission_wrapper: true,
                                allow_option_id: allow_opt,
                            },
                        );
                    }
                    let title = questions
                        .first()
                        .map(|q| if q.header.is_empty() { q.question.clone() } else { q.header.clone() })
                        .unwrap_or_else(|| "Question".into());
                    let _ = events.send(DriverEvent::QuestionRequested {
                        turn_id,
                        item: CanonicalTimelineItem::UserQuestionRequest {
                            id: qid.clone(),
                            question_request_id: qid,
                            title,
                            questions,
                            resolution: None,
                        },
                    });
                    return;
                }
            }

            let title = tool_call["title"]
                .as_str()
                .or_else(|| tool_call["name"].as_str())
                .unwrap_or("Permission required")
                .to_owned();
            let tool_kind = tool_call["kind"].as_str().unwrap_or("tool").to_owned();
            let command_or_diff = tool_args["CommandLine"]
                .as_str()
                .or_else(|| tool_args["command"].as_str())
                .or_else(|| tool_args["Path"].as_str())
                .or_else(|| tool_args["path"].as_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| {
                    if tool_args.is_null() {
                        String::new()
                    } else {
                        serde_json::to_string_pretty(tool_args).unwrap_or_else(|_| tool_args.to_string())
                    }
                });
            let options: Vec<ApprovalOption> = params["options"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|opt| ApprovalOption {
                            option_id: opt["optionId"].as_str().unwrap_or("allow").to_owned(),
                            label: opt["name"].as_str().unwrap_or("Allow").to_owned(),
                            kind: match opt["kind"].as_str().unwrap_or("") {
                                "allow_once" => ApprovalOptionKind::AllowOnce,
                                "allow_always" => ApprovalOptionKind::AllowAlways,
                                "reject_once" => ApprovalOptionKind::DenyOnce,
                                "reject_always" => ApprovalOptionKind::DenyAlways,
                                _ => ApprovalOptionKind::Custom,
                            },
                        })
                        .collect()
                })
                .unwrap_or_default();

            // Enforce live `ApprovalPermissionMode` immediately (both pre-turn and mid-turn, `#3`).
            let cur_mode = state.live_permission_mode.lock().map(|g| *g).unwrap_or(ApprovalPermissionMode::Ask);
            let cmd_for_policy = if command_or_diff.is_empty() { title.as_str() } else { command_or_diff.as_str() };
            match evaluate_agy_permission(cur_mode, tool_name, &tool_kind, cmd_for_policy, &options) {
                LivePermissionDecision::AutoAllow(opt_id) | LivePermissionDecision::AutoDeny(opt_id) => {
                    if let Some(reply_tx) = &state.auto_reply_tx {
                        let _ = reply_tx.send((
                            req_id,
                            json!({
                                "outcome": {
                                    "outcome": "selected",
                                    "optionId": opt_id
                                }
                            }),
                        ));
                        return;
                    }
                }
                LivePermissionDecision::PromptUser => {}
            }

            let approval_id = format!("agy-apr-{}", rpc_id_token(&req_id));
            if let Ok(mut map) = state.approvals.lock() {
                map.insert(
                    approval_id.clone(),
                    AgyPendingApproval {
                        rpc_id: req_id,
                        tool_name: tool_name.to_owned(),
                        tool_kind: tool_kind.clone(),
                        command_line: cmd_for_policy.to_owned(),
                        options: options.clone(),
                    },
                );
            }

            let item = CanonicalTimelineItem::ApprovalRequest {
                id: approval_id.clone(),
                approval_id,
                scope: tool_kind,
                title: redact_driver_error(&title),
                command_or_diff: redact_driver_error(&command_or_diff),
                options,
                resolution: None,
            };
            let _ = events.send(DriverEvent::ApprovalRequested { turn_id, item });
        }
        (Some(RpcId::Number(id)), None) => JsonRpcStdioProcess::resolve_response(pending, id, msg.result, msg.error),
        (None, Some(method)) if method == "session/update" => {
            let update = msg.params.as_ref().map(|p| &p["update"]).unwrap_or(&Value::Null);
            let kind = update["sessionUpdate"].as_str().unwrap_or("");
            match kind {
                "session_info_update" => {
                    if let Some(title) = update["title"].as_str() {
                        let _ = events.send(DriverEvent::TitleUpdated { title: title.to_owned() });
                    }
                }
                "agent_thought_chunk" => {
                    if let Some(text) = update["content"]["text"].as_str() {
                        let _ = events.send(DriverEvent::TextDelta {
                            turn_id,
                            item_id: "agy-reasoning".into(),
                            is_reasoning: true,
                            delta: text.to_owned(),
                        });
                    }
                }
                "agent_message_chunk" => {
                    let has_msg_id = update["messageId"].as_str().is_some_and(|s| !s.is_empty());
                    if let Ok(mut bridge) = state.question_bridge.lock() {
                        if bridge.suppress_fallback_chunk {
                            bridge.suppress_fallback_chunk = false;
                            if !has_msg_id {
                                return;
                            }
                        }
                    }
                    if let Some(text) = update["content"]["text"].as_str() {
                        let item_id = update["messageId"].as_str().unwrap_or("agy-msg").to_owned();
                        let _ = events.send(DriverEvent::TextDelta {
                            turn_id,
                            item_id,
                            is_reasoning: false,
                            delta: text.to_owned(),
                        });
                    }
                }
                "tool_call" | "tool_call_update" => {
                    let id = update["toolCallId"].as_str().unwrap_or("call").to_owned();
                    let name = update["name"].as_str().unwrap_or("tool").to_owned();
                    let args = if !update["args"].is_null() {
                        update["args"].clone()
                    } else {
                        update["rawInput"].clone()
                    };
                    if name == "ask_question" {
                        let status_raw = update["status"].as_str().unwrap_or("in_progress");
                        if status_raw == "pending" {
                            let qid = format!("agy-q-{id}");
                            let already_registered = state.question_requests.lock().ok().is_some_and(|m| m.contains_key(&qid));
                            let questions = if already_registered {
                                Vec::new()
                            } else {
                                parse_agy_questions(args.get("questions").unwrap_or(&Value::Null))
                            };
                            if !questions.is_empty() {
                                let (ans_tx, ans_rx) = oneshot::channel();
                                if let Ok(mut map) = state.question_requests.lock() {
                                    map.insert(
                                        qid.clone(),
                                        AgyPendingQuestion::PromptResume {
                                            questions: questions.clone(),
                                            tx: ans_tx,
                                        },
                                    );
                                }
                                if let Ok(mut bridge) = state.question_bridge.lock() {
                                    bridge.pending_resume_rx = Some(ans_rx);
                                    bridge.suppress_fallback_chunk = true;
                                }
                                let title = questions
                                    .first()
                                    .map(|q| if q.header.is_empty() { q.question.clone() } else { q.header.clone() })
                                    .unwrap_or_else(|| "Question".into());
                                let _ = events.send(DriverEvent::QuestionRequested {
                                    turn_id,
                                    item: CanonicalTimelineItem::UserQuestionRequest {
                                        id: qid.clone(),
                                        question_request_id: qid,
                                        title,
                                        questions,
                                        resolution: None,
                                    },
                                });
                            }
                        }
                        return;
                    }
                    let tool_kind = match update["kind"].as_str().unwrap_or("") {
                        "execute" => ToolCallKind::Command,
                        "edit" => ToolCallKind::FileWrite,
                        "read" => ToolCallKind::FileRead,
                        "search" => ToolCallKind::Search,
                        _ => ToolCallKind::Other,
                    };
                    let status = match update["status"].as_str().unwrap_or("in_progress") {
                        "completed" => ToolCallStatus::Completed,
                        "failed" | "error" => ToolCallStatus::Failed,
                        "cancelled" | "canceled" => ToolCallStatus::Cancelled,
                        "pending" => ToolCallStatus::Pending,
                        _ => ToolCallStatus::Running,
                    };
                    let item = CanonicalTimelineItem::ToolCall {
                        id,
                        tool_name: name.clone(),
                        tool_kind,
                        title: update["title"].as_str().unwrap_or(&name).to_owned(),
                        args,
                        output: redact_driver_error(update["output"].as_str().unwrap_or("")),
                        status,
                        duration_ms: None,
                    };
                    let _ = events.send(DriverEvent::ItemUpserted { turn_id, item });
                }
                "usage_update" => {
                    let used = update["used"].as_u64().filter(|&u| u > 0);
                    let size = update["size"].as_u64().filter(|&w| w > 0);
                    let turn_usage = update.pointer("/_meta/antigravity/turnUsage");
                    let input_t = turn_usage.and_then(|u| u["inputTokens"].as_u64());
                    let output_t = turn_usage.and_then(|u| u["outputTokens"].as_u64());
                    let cached_t = turn_usage.and_then(|u| u["cachedReadTokens"].as_u64());
                    let total_fallback = turn_usage.and_then(|u| u["totalTokens"].as_u64()).filter(|&t| t > 0);
                    if let Some(used_tokens) = used.or(total_fallback) {
                        let _ = events.send(DriverEvent::ContextUsageUpdated {
                            usage: ThreadContextUsage {
                                used_tokens,
                                context_window: size,
                                input_tokens: input_t,
                                output_tokens: output_t,
                                cached_tokens: cached_t,
                                estimated: false,
                            },
                        });
                    }
                }
                "context_compaction" | "compaction_update" => {
                    let status = match update["status"].as_str().unwrap_or("in_progress") {
                        "completed" | "done" => ToolCallStatus::Completed,
                        "failed" | "error" => ToolCallStatus::Failed,
                        "cancelled" | "canceled" | "aborted" => ToolCallStatus::Cancelled,
                        "pending" => ToolCallStatus::Pending,
                        _ => ToolCallStatus::Running,
                    };
                    let tokens_before = update["tokensBefore"].as_u64();
                    let tokens_after = update["tokensAfter"].as_u64();
                    let err = update["error"].as_str().map(redact_driver_error);
                    let _ = events.send(DriverEvent::ItemUpserted {
                        turn_id: turn_id.clone(),
                        item: CanonicalTimelineItem::ContextCompaction {
                            id: update["id"].as_str().map(ToOwned::to_owned).unwrap_or_else(|| format!("cmp-{turn_id}")),
                            status,
                            tokens_before,
                            tokens_after,
                            error: err,
                        },
                    });
                    if status == ToolCallStatus::Completed {
                        if let Some(used_tokens) = tokens_after {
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
                _ => {}
            }
        }
        _ => {}
    }
}

fn parse_agy_questions(raw: &Value) -> Vec<UserQuestionItem>
{
    let owned_parsed: Option<Value> = raw.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
    let effective = owned_parsed.as_ref().unwrap_or(raw);
    let Some(arr) = effective.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .enumerate()
        .map(|(idx, q)| {
            let id = q["id"].as_str().map(ToOwned::to_owned).unwrap_or_else(|| format!("q{}", idx + 1));
            let header = redact_driver_error(q["header"].as_str().unwrap_or(""));
            let question = redact_driver_error(q["question"].as_str().unwrap_or(""));
            let is_multi_select = q["is_multi_select"].as_bool().or_else(|| q["isMultiSelect"].as_bool()).unwrap_or(false);
            let options = q["options"]
                .as_array()
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| {
                            let label = o.as_str().or_else(|| o["label"].as_str())?.trim();
                            if label.is_empty() {
                                return None;
                            }
                            Some(QuestionOption {
                                label: redact_driver_error(label),
                                description: redact_driver_error(o["description"].as_str().unwrap_or("")),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            UserQuestionItem {
                id,
                header,
                question,
                options,
                is_multi_select,
                allow_other: q["allow_other"].as_bool().or_else(|| q["isOther"].as_bool()).unwrap_or(true),
                is_secret: q["is_secret"].as_bool().or_else(|| q["isSecret"].as_bool()).unwrap_or(false),
                placeholder: q["placeholder"].as_str().map(ToOwned::to_owned),
                prefill: q["prefill"].as_str().map(ToOwned::to_owned),
            }
        })
        .collect()
}
