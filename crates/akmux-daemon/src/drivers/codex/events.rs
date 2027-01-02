//! Codex app-server incoming message dispatcher (approvals, questions, streaming, token usage, compaction).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::parsers::{format_codex_approval_title_and_body, map_codex_item, parse_codex_elicitation, parse_codex_user_input_questions, rpc_id_token};
use super::CodexIncomingLine;
use crate::drivers::jsonrpc::{JsonRpcStdioProcess, PendingRpcMap};
use crate::drivers::{redact_driver_error, DriverEvent};

fn resolve_turn_id(codex_turn_id: &str, active_turn_map: &Arc<Mutex<HashMap<String, TurnId>>>, pending_local_turn: &Arc<Mutex<Option<TurnId>>>) -> TurnId
{
    if let Some(mapped) = active_turn_map.lock().ok().and_then(|m| m.get(codex_turn_id).cloned()) {
        return mapped;
    }
    if let Some(fallback) = pending_local_turn.lock().ok().and_then(|g| g.clone()) {
        if !codex_turn_id.is_empty() {
            if let Ok(mut map) = active_turn_map.lock() {
                map.insert(codex_turn_id.to_owned(), fallback.clone());
            }
        }
        return fallback;
    }
    codex_turn_id.to_owned()
}

#[derive(Clone, Debug)]
pub enum CodexPendingApproval
{
    Standard
    {
        rpc_id: RpcId, method: String, item_id: Option<String>
    },
    Permissions
    {
        rpc_id: RpcId, requested_permissions: Value
    },
}

#[derive(Clone, Debug)]
pub enum CodexPendingQuestion
{
    RequestUserInput
    {
        rpc_id: RpcId
    },
    McpElicitation
    {
        rpc_id: RpcId, field_types: HashMap<String, String>
    },
}

pub struct CodexDispatchState
{
    pub approvals: Arc<Mutex<HashMap<String, CodexPendingApproval>>>,
    pub questions: Arc<Mutex<HashMap<String, CodexPendingQuestion>>>,
    pub active_turn_map: Arc<Mutex<HashMap<String, TurnId>>>,
    pub pending_local_turn: Arc<Mutex<Option<TurnId>>>,
    pub current_codex_turn_id: Arc<Mutex<Option<String>>>,
    pub last_context_window: Arc<Mutex<Option<u64>>>,
    pub auto_approve_in_flight: Arc<AtomicBool>,
    pub auto_reply_tx: Option<mpsc::UnboundedSender<(RpcId, Value)>>,
}

pub fn dispatch_codex_message(msg: CodexIncomingLine, pending: &PendingRpcMap, state: &CodexDispatchState, events: &mpsc::UnboundedSender<DriverEvent>)
{
    match (msg.id, msg.method) {
        (Some(req_id), Some(method)) if method == "item/tool/requestUserInput" => {
            let params = msg.params.unwrap_or(Value::Null);
            let codex_turn_id = params["turnId"].as_str().unwrap_or("");
            let turn_id = resolve_turn_id(codex_turn_id, &state.active_turn_map, &state.pending_local_turn);
            let qid = format!("codex-q-{}", rpc_id_token(&req_id));
            if let Ok(mut map) = state.questions.lock() {
                map.insert(qid.clone(), CodexPendingQuestion::RequestUserInput { rpc_id: req_id });
            }
            let questions = parse_codex_user_input_questions(&params["questions"]);
            let title = questions
                .first()
                .map(|q| if q.header.is_empty() { q.question.clone() } else { q.header.clone() })
                .unwrap_or_else(|| "Question".into());
            let item = CanonicalTimelineItem::UserQuestionRequest {
                id: qid.clone(),
                question_request_id: qid,
                title: redact_driver_error(&title),
                questions,
                resolution: None,
            };
            let _ = events.send(DriverEvent::QuestionRequested { turn_id, item });
        }
        (Some(req_id), Some(method)) if method == "mcpServer/elicitation/request" => {
            let params = msg.params.unwrap_or(Value::Null);
            let codex_turn_id = params["turnId"].as_str().unwrap_or("");
            let turn_id = resolve_turn_id(codex_turn_id, &state.active_turn_map, &state.pending_local_turn);
            let qid = format!("codex-q-{}", rpc_id_token(&req_id));
            let (questions, field_types) = parse_codex_elicitation(&params);
            if let Ok(mut map) = state.questions.lock() {
                map.insert(qid.clone(), CodexPendingQuestion::McpElicitation { rpc_id: req_id, field_types });
            }
            let title = params["message"].as_str().unwrap_or("Input required").to_owned();
            let item = CanonicalTimelineItem::UserQuestionRequest {
                id: qid.clone(),
                question_request_id: qid,
                title: redact_driver_error(&title),
                questions,
                resolution: None,
            };
            let _ = events.send(DriverEvent::QuestionRequested { turn_id, item });
        }
        (Some(req_id), Some(method))
            if matches!(
                method.as_str(),
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" | "item/permissions/requestApproval" | "execCommandApproval" | "applyPatchApproval"
            ) =>
        {
            let params = msg.params.unwrap_or(Value::Null);
            let is_permissions = method == "item/permissions/requestApproval";
            let is_legacy = matches!(method.as_str(), "execCommandApproval" | "applyPatchApproval");
            // Live mid-turn switch to `FullAccess` immediately auto-approves subsequent approval requests (`#4`).
            if state.auto_approve_in_flight.load(Ordering::SeqCst) {
                if let Some(reply_tx) = &state.auto_reply_tx {
                    let auto_payload = if is_permissions {
                        json!({ "permissions": params["permissions"].clone(), "scope": "session" })
                    } else if is_legacy {
                        json!({ "decision": "approved_for_session" })
                    } else {
                        json!({ "decision": "acceptForSession" })
                    };
                    let _ = reply_tx.send((req_id, auto_payload));
                    return;
                }
            }
            let codex_turn_id = params["turnId"].as_str().unwrap_or("");
            let turn_id = resolve_turn_id(codex_turn_id, &state.active_turn_map, &state.pending_local_turn);
            let approval_id = format!("codex-apr-{}", rpc_id_token(&req_id));
            let item_id = params["itemId"]
                .as_str()
                .or_else(|| params["callId"].as_str())
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            let pending_entry = if is_permissions {
                CodexPendingApproval::Permissions {
                    rpc_id: req_id,
                    requested_permissions: params["permissions"].clone(),
                }
            } else {
                CodexPendingApproval::Standard {
                    rpc_id: req_id,
                    method: method.clone(),
                    item_id,
                }
            };
            if let Ok(mut ids) = state.approvals.lock() {
                ids.insert(approval_id.clone(), pending_entry);
            }
            let (title, command_or_diff) = format_codex_approval_title_and_body(&method, &params);
            let is_human_only = params["kind"].as_str() == Some("humanCommand");
            let mut options = vec![ApprovalOption {
                option_id: "accept".into(),
                label: "Allow once".into(),
                kind: ApprovalOptionKind::AllowOnce,
            }];
            if !is_human_only {
                options.push(ApprovalOption {
                    option_id: "acceptForSession".into(),
                    label: "Allow for session".into(),
                    kind: ApprovalOptionKind::AllowAlways,
                });
            }
            options.push(ApprovalOption {
                option_id: "decline".into(),
                label: "Deny".into(),
                kind: ApprovalOptionKind::DenyOnce,
            });
            let item = CanonicalTimelineItem::ApprovalRequest {
                id: approval_id.clone(),
                approval_id,
                scope: method,
                title,
                command_or_diff,
                options,
                resolution: None,
            };
            let _ = events.send(DriverEvent::ApprovalRequested { turn_id, item });
        }
        (Some(id), None) => JsonRpcStdioProcess::resolve_rpc_id(pending, &id, msg.result, msg.error),
        (None, Some(method)) => {
            let params = msg.params.unwrap_or(Value::Null);
            let codex_turn_id = params["turnId"].as_str().or_else(|| params["turn"]["id"].as_str()).unwrap_or("");
            let turn_id = resolve_turn_id(codex_turn_id, &state.active_turn_map, &state.pending_local_turn);

            match method.as_str() {
                "turn/started" => {
                    if !codex_turn_id.is_empty() {
                        if let Ok(mut cur) = state.current_codex_turn_id.lock() {
                            *cur = Some(codex_turn_id.to_owned());
                        }
                    }
                }
                "item/agentMessage/delta" => {
                    let _ = events.send(DriverEvent::TextDelta {
                        turn_id,
                        item_id: params["itemId"].as_str().unwrap_or("msg").to_owned(),
                        is_reasoning: false,
                        delta: params["delta"].as_str().unwrap_or("").to_owned(),
                    });
                }
                "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
                    let _ = events.send(DriverEvent::TextDelta {
                        turn_id,
                        item_id: params["itemId"].as_str().unwrap_or("reasoning").to_owned(),
                        is_reasoning: true,
                        delta: params["delta"].as_str().unwrap_or("").to_owned(),
                    });
                }
                "item/started" | "item/completed" => {
                    let completed = method == "item/completed";
                    if completed {
                        if let Some(done_id) = params["item"]["id"].as_str().filter(|s| !s.is_empty()) {
                            let stale: Vec<String> = state
                                .approvals
                                .lock()
                                .map(|mut map| {
                                    let keys: Vec<String> = map
                                        .iter()
                                        .filter(|(_, p)| matches!(p, CodexPendingApproval::Standard { item_id: Some(iid), .. } if iid == done_id))
                                        .map(|(k, _)| k.clone())
                                        .collect();
                                    for k in &keys {
                                        map.remove(k);
                                    }
                                    keys
                                })
                                .unwrap_or_default();
                            for approval_id in stale {
                                let _ = events.send(DriverEvent::ApprovalResolved { approval_id, option_id: None });
                            }
                        }
                    }
                    if let Some(item) = map_codex_item(&params["item"], completed) {
                        let is_completed_compact = matches!(
                            &item,
                            CanonicalTimelineItem::ContextCompaction {
                                status: ToolCallStatus::Completed,
                                ..
                            }
                        );
                        let _ = events.send(DriverEvent::ItemUpserted { turn_id, item });
                        if is_completed_compact {
                            emit_post_compact_usage_reset(&state.last_context_window, events);
                        }
                    }
                }
                // Per-turn FileDiffs are captured authoritatively by `TurnUndoStore` at turn end.
                "turn/diff/updated" | "item/fileChange/patchUpdated" => {}
                "thread/name/updated" => {
                    if let Some(title) = params["name"].as_str().or_else(|| params["title"].as_str()) {
                        let _ = events.send(DriverEvent::TitleUpdated { title: title.to_owned() });
                    }
                }
                "thread/tokenUsage/updated" => {
                    let info = &params["tokenUsage"];
                    let last = if !info["last"].is_null() { &info["last"] } else { &info["total"] };
                    let input = last["inputTokens"].as_u64().or_else(|| last["input_tokens"].as_u64());
                    let output = last["outputTokens"].as_u64().or_else(|| last["output_tokens"].as_u64());
                    let cached = last["cachedInputTokens"].as_u64().or_else(|| last["cached_input_tokens"].as_u64());
                    let total = last["totalTokens"]
                        .as_u64()
                        .or_else(|| last["total_tokens"].as_u64())
                        .or_else(|| Some(input.unwrap_or(0).saturating_add(output.unwrap_or(0))));
                    let window = info["modelContextWindow"].as_u64().or_else(|| info["model_context_window"].as_u64());
                    if let Some(w) = window.filter(|&w| w > 0) {
                        if let Ok(mut guard) = state.last_context_window.lock() {
                            *guard = Some(w);
                        }
                    }
                    if let Some(used_tokens) = total.filter(|&t| t > 0) {
                        let _ = events.send(DriverEvent::ContextUsageUpdated {
                            usage: ThreadContextUsage {
                                used_tokens,
                                context_window: window,
                                input_tokens: input,
                                output_tokens: output,
                                cached_tokens: cached,
                                estimated: false,
                            },
                        });
                    }
                }
                "serverRequest/resolved" => {
                    if let Some(rid) = params.get("requestId") {
                        let tok = rid.to_string();
                        let tok = tok.trim_matches('"');
                        let aid = format!("codex-apr-{tok}");
                        let qid = format!("codex-q-{tok}");
                        if let Ok(mut map) = state.approvals.lock() {
                            map.remove(&aid);
                        }
                        if let Ok(mut map) = state.questions.lock() {
                            map.remove(&qid);
                        }
                        let _ = events.send(DriverEvent::ApprovalResolved {
                            approval_id: aid,
                            option_id: None,
                        });
                        let _ = events.send(DriverEvent::QuestionResolved { question_request_id: qid });
                    }
                }
                "thread/compacted" => {
                    let _ = events.send(DriverEvent::ItemUpserted {
                        turn_id: turn_id.clone(),
                        item: CanonicalTimelineItem::ContextCompaction {
                            id: format!("cmp-{turn_id}"),
                            status: ToolCallStatus::Completed,
                            tokens_before: None,
                            tokens_after: None,
                            error: None,
                        },
                    });
                    emit_post_compact_usage_reset(&state.last_context_window, events);
                }
                "turn/completed" => {
                    if !codex_turn_id.is_empty() {
                        if let Ok(mut cur) = state.current_codex_turn_id.lock() {
                            if cur.as_deref() == Some(codex_turn_id) {
                                *cur = None;
                            }
                        }
                    }
                    if let Ok(mut map) = state.approvals.lock() {
                        map.clear();
                    }
                    if let Ok(mut map) = state.questions.lock() {
                        map.clear();
                    }
                    let status = match params["turn"]["status"].as_str().unwrap_or("completed") {
                        "interrupted" | "cancelled" => TurnStatus::Cancelled,
                        "failed" | "error" => TurnStatus::Failed,
                        _ => TurnStatus::Completed,
                    };
                    let error = params["turn"]["error"]
                        .as_str()
                        .or_else(|| params["turn"]["error"]["message"].as_str())
                        .map(redact_driver_error);
                    let _ = events.send(DriverEvent::TurnCompleted { turn_id, status, error });
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn emit_post_compact_usage_reset(last_window: &Arc<Mutex<Option<u64>>>, events: &mpsc::UnboundedSender<DriverEvent>)
{
    let cw = last_window.lock().ok().and_then(|g| *g);
    let _ = events.send(DriverEvent::ContextUsageUpdated {
        usage: ThreadContextUsage {
            used_tokens: 0,
            context_window: cw,
            input_tokens: Some(0),
            output_tokens: None,
            cached_tokens: None,
            estimated: true,
        },
    });
}
