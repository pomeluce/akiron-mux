use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin};
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex};

use super::{PiPendingDialogMap, PiPendingMap};
use crate::drivers::jsonrpc::{format_turn_prompt, DEFAULT_RPC_TIMEOUT};
use crate::drivers::{BoxFuture, DriverError, DriverEvent, DriverSession, DriverTurnInput, SessionReconfigureOutcome};

pub struct PiSession
{
    pub(super) child: AsyncMutex<Option<Child>>,
    pub(super) stdin: AsyncMutex<ChildStdin>,
    pub(super) next_id: AtomicU64,
    pub(super) pending: PiPendingMap,
    pub(super) pending_dialogs: PiPendingDialogMap,
    pub(super) closing: Arc<AtomicBool>,
    pub(super) current_turn_id: Arc<Mutex<Option<TurnId>>>,
    pub(super) is_streaming: Arc<AtomicBool>,
    pub(super) is_plan_mode: AtomicBool,
    pub(super) events: mpsc::UnboundedSender<DriverEvent>,
    pub(super) native_session_id: Mutex<Option<String>>,
}

impl PiSession
{
    pub(super) async fn command(&self, mut payload: serde_json::Map<String, Value>, timeout: Duration) -> Result<Value, DriverError>
    {
        let id = format!("pi-req-{}", self.next_id.fetch_add(1, Ordering::SeqCst));
        payload.insert("id".into(), Value::String(id.clone()));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().map_err(|_| DriverError::Io("pi pending lock poisoned".into()))?.insert(id.clone(), tx);

        let mut bytes = serde_json::to_vec(&Value::Object(payload)).map_err(|e| DriverError::Protocol(e.to_string()))?;
        bytes.push(b'\n');
        {
            let mut stdin = self.stdin.lock().await;
            if let Err(err) = stdin.write_all(&bytes).await {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                return Err(DriverError::Io(err.to_string()));
            }
            if let Err(err) = stdin.flush().await {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                return Err(DriverError::Io(err.to_string()));
            }
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(DriverError::ProcessExited("pi rpc terminated before response".into())),
            Err(_) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                Err(DriverError::Io(format!("pi rpc command timed out after {}s", timeout.as_secs())))
            }
        }
    }

    async fn apply_model_and_thinking(&self, model: Option<&str>, thinking: Option<&str>)
    {
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            if let Some((provider, model_id)) = m.split_once('/') {
                let mut cmd = serde_json::Map::new();
                cmd.insert("type".into(), Value::String("set_model".into()));
                cmd.insert("provider".into(), Value::String(provider.to_owned()));
                cmd.insert("modelId".into(), Value::String(model_id.to_owned()));
                let _ = self.command(cmd, DEFAULT_RPC_TIMEOUT).await;
            }
        }
        if let Some(level) = thinking.filter(|s| !s.trim().is_empty()) {
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("set_thinking_level".into()));
            cmd.insert("level".into(), Value::String(level.to_owned()));
            let _ = self.command(cmd, DEFAULT_RPC_TIMEOUT).await;
        }
    }
}

impl DriverSession for PiSession
{
    fn native_session_id(&self) -> Option<String>
    {
        self.native_session_id.lock().ok().and_then(|g| g.clone())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            if let Ok(mut cur) = self.current_turn_id.lock() {
                *cur = Some(input.turn_id.clone());
            }
            self.apply_model_and_thinking(input.model.as_deref(), input.reasoning_effort.as_deref()).await;
            let turn_id = input.turn_id.clone();
            if input.attachments.is_empty() && input.browser_annotations.is_empty() {
                if let Some(custom_instructions) = akmux_protocol::extract_compact_instructions(&input.text) {
                    let mut cmd = serde_json::Map::new();
                    cmd.insert("type".into(), Value::String("compact".into()));
                    if let Some(instr) = custom_instructions {
                        cmd.insert("customInstructions".into(), Value::String(instr));
                    }
                    match self.command(cmd, Duration::from_secs(300)).await {
                        Ok(data) => {
                            let tokens_before = data.get("tokensBefore").and_then(Value::as_u64);
                            let tokens_after = data.get("estimatedTokensAfter").and_then(Value::as_u64);
                            let _ = self.events.send(DriverEvent::ItemUpserted {
                                turn_id: turn_id.clone(),
                                item: CanonicalTimelineItem::ContextCompaction {
                                    id: format!("cmp-{turn_id}"),
                                    status: ToolCallStatus::Completed,
                                    tokens_before,
                                    tokens_after,
                                    error: None,
                                },
                            });
                            if let Some(used_tokens) = tokens_after.filter(|&t| t > 0) {
                                let _ = self.events.send(DriverEvent::ContextUsageUpdated {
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
                            let _ = self.events.send(DriverEvent::TurnCompleted {
                                turn_id,
                                status: TurnStatus::Completed,
                                error: None,
                            });
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            let lower = msg.to_ascii_lowercase();
                            let is_cancelled = lower.contains("abort") || lower.contains("cancel");
                            let (item_status, turn_status, item_err) = if is_cancelled {
                                (ToolCallStatus::Cancelled, TurnStatus::Cancelled, None)
                            } else {
                                (ToolCallStatus::Failed, TurnStatus::Failed, Some(msg.clone()))
                            };
                            let _ = self.events.send(DriverEvent::ItemUpserted {
                                turn_id: turn_id.clone(),
                                item: CanonicalTimelineItem::ContextCompaction {
                                    id: format!("cmp-{turn_id}"),
                                    status: item_status,
                                    tokens_before: None,
                                    tokens_after: None,
                                    error: item_err.clone(),
                                },
                            });
                            let _ = self.events.send(DriverEvent::TurnCompleted {
                                turn_id,
                                status: turn_status,
                                error: item_err,
                            });
                        }
                    }
                    return Ok(());
                }
            }
            let prompt_text = format_turn_prompt(&input);
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("prompt".into()));
            cmd.insert("message".into(), Value::String(prompt_text));
            if self.is_streaming.load(Ordering::SeqCst) {
                cmd.insert("streamingBehavior".into(), Value::String("followUp".into()));
            }
            let data = self.command(cmd, DEFAULT_RPC_TIMEOUT).await?;
            if data.get("disposition").and_then(Value::as_str) == Some("handled") {
                // Extension command handled synchronously without emitting `agent_settled` (`H4`).
                let _ = self
                    .command(serde_json::from_value(json!({"type": "get_state"})).unwrap_or_default(), Duration::from_secs(5))
                    .await;
                let _ = self.events.send(DriverEvent::TurnCompleted {
                    turn_id,
                    status: TurnStatus::Completed,
                    error: None,
                });
            }
            Ok(())
        })
    }

    fn cancel_turn(&self, _turn_id: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("abort".into()));
            let _ = self.command(cmd, DEFAULT_RPC_TIMEOUT).await?;
            Ok(())
        })
    }

    fn steer_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<bool, DriverError>>
    {
        Box::pin(async move {
            if !self.is_streaming.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let prompt_text = format_turn_prompt(&input);
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("prompt".into()));
            cmd.insert("message".into(), Value::String(prompt_text));
            cmd.insert("streamingBehavior".into(), Value::String("steer".into()));
            self.command(cmd, DEFAULT_RPC_TIMEOUT).await?;
            Ok(true)
        })
    }

    fn respond_approval(&self, approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let aid = approval_id.to_owned();
        Box::pin(async move { Err(DriverError::ApprovalConflict(aid)) })
    }

    fn respond_question(&self, question_request_id: &str, response: QuestionResponse) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let qid = question_request_id.to_owned();
        Box::pin(async move {
            let dialog = self
                .pending_dialogs
                .lock()
                .ok()
                .and_then(|mut m| m.remove(&qid))
                .ok_or_else(|| DriverError::ApprovalConflict(qid.clone()))?;
            let payload = if response.cancelled {
                json!({
                    "type": "extension_ui_response",
                    "id": dialog.ext_id,
                    "cancelled": true,
                })
            } else if dialog.method == "confirm" {
                let val = response.answers.first().and_then(|a| a.answers.first()).map(String::as_str).unwrap_or("");
                let confirmed = !matches!(val.to_ascii_lowercase().as_str(), "cancel" | "no" | "false" | "deny" | "取消" | "否" | "拒绝");
                json!({
                    "type": "extension_ui_response",
                    "id": dialog.ext_id,
                    "confirmed": confirmed,
                })
            } else {
                let value = response.answers.first().and_then(|a| a.answers.first()).cloned().unwrap_or_default();
                json!({
                    "type": "extension_ui_response",
                    "id": dialog.ext_id,
                    "value": value,
                })
            };
            let mut bytes = serde_json::to_vec(&payload).map_err(|e| DriverError::Protocol(e.to_string()))?;
            bytes.push(b'\n');
            let mut stdin = self.stdin.lock().await;
            stdin.write_all(&bytes).await.map_err(|e| DriverError::Io(e.to_string()))?;
            stdin.flush().await.map_err(|e| DriverError::Io(e.to_string()))
        })
    }

    fn set_permission_mode(
        &self,
        mode: ApprovalPermissionMode,
        _approval_policy: Option<String>,
        _sandbox_mode: Option<String>,
    ) -> BoxFuture<'_, Result<SessionReconfigureOutcome, DriverError>>
    {
        let wants_plan = mode == ApprovalPermissionMode::Plan;
        let prev_plan = self.is_plan_mode.swap(wants_plan, Ordering::SeqCst);
        let outcome = if prev_plan != wants_plan {
            SessionReconfigureOutcome::RestartAfterTurn
        } else {
            SessionReconfigureOutcome::Applied
        };
        Box::pin(async move { Ok(outcome) })
    }

    fn rename_session(&self, title: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let name = title.trim().to_owned();
        Box::pin(async move {
            if name.is_empty() {
                return Ok(());
            }
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("set_session_name".into()));
            cmd.insert("name".into(), Value::String(name));
            self.command(cmd, DEFAULT_RPC_TIMEOUT).await.map(|_| ())
        })
    }

    fn refresh_context_usage(&self) -> BoxFuture<'_, Result<Option<ThreadContextUsage>, DriverError>>
    {
        Box::pin(async move {
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("get_session_stats".into()));
            let data = self.command(cmd, Duration::from_secs(5)).await?;
            let Some(cu) = data.get("contextUsage").filter(|v| v.is_object()) else {
                return Ok(None);
            };
            let window = cu.get("contextWindow").and_then(Value::as_u64).filter(|&w| w > 0);
            let Some(used) = cu.get("tokens").and_then(Value::as_u64).filter(|&t| t > 0) else {
                return Ok(None);
            };
            Ok(Some(ThreadContextUsage {
                used_tokens: used,
                context_window: window,
                input_tokens: Some(used),
                output_tokens: None,
                cached_tokens: None,
                estimated: false,
            }))
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            self.closing.store(true, Ordering::SeqCst);
            if let Some(mut child) = self.child.lock().await.take() {
                let _ = child.kill().await;
            }
            if let Ok(mut map) = self.pending.lock() {
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(DriverError::ProcessExited("pi rpc closed".into())));
                }
            }
            Ok(())
        })
    }
}
