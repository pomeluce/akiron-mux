//! Antigravity CLI Driver backed by `agy acp --stdio --disable-telemetry`.

mod events;
mod permissions;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::jsonrpc::{format_turn_prompt, JsonRpcIncomingLine, JsonRpcStdioProcess};
use super::{redact_driver_error, AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput, SessionReconfigureOutcome};
use crate::agents::shared::acp::{acp_initialize, acp_session_cancel, acp_session_load, acp_session_new};

pub type AgyIncomingLine = JsonRpcIncomingLine;
pub use events::{dispatch_agy_message, format_agy_question_answers, AgyDispatchState, AgyPendingQuestion, AgyTurnQuestionBridge};
pub use permissions::{
    agy_acp_mode_id, evaluate_agy_permission, is_safe_non_destructive_command, parse_agy_permission_mode, resolve_pending_agy_approvals_for_mode, AgyPendingApproval,
    LivePermissionDecision,
};

pub struct AgyAcpDriver
{
    executable: String,
    home_dir: std::path::PathBuf,
}

impl Default for AgyAcpDriver
{
    fn default() -> Self
    {
        Self {
            executable: "agy".to_owned(),
            home_dir: dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")),
        }
    }
}

impl AgyAcpDriver
{
    pub fn new(executable: impl Into<String>) -> Self
    {
        Self {
            executable: executable.into(),
            home_dir: dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")),
        }
    }

    pub fn with_home(home_dir: std::path::PathBuf) -> Self
    {
        Self {
            executable: "agy".to_owned(),
            home_dir,
        }
    }

    async fn spawn_and_init(&self, req: &DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> Result<Arc<AgySession>, DriverError>
    {
        let approvals: Arc<Mutex<HashMap<String, AgyPendingApproval>>> = Arc::new(Mutex::new(HashMap::new()));
        let question_requests: Arc<Mutex<HashMap<String, AgyPendingQuestion>>> = Arc::new(Mutex::new(HashMap::new()));
        let question_bridge: Arc<Mutex<AgyTurnQuestionBridge>> = Arc::new(Mutex::new(AgyTurnQuestionBridge::default()));
        let current_turn_id: Arc<Mutex<Option<TurnId>>> = Arc::new(Mutex::new(None));
        let init_mode = parse_agy_permission_mode(req.approval_policy.as_deref());
        let live_permission_mode = Arc::new(Mutex::new(init_mode));
        let (auto_reply_tx, mut auto_reply_rx) = mpsc::unbounded_channel::<(RpcId, Value)>();

        let dispatch_state = Arc::new(AgyDispatchState {
            approvals: approvals.clone(),
            question_requests: question_requests.clone(),
            question_bridge: question_bridge.clone(),
            current_turn_id: current_turn_id.clone(),
            live_permission_mode: live_permission_mode.clone(),
            auto_reply_tx: Some(auto_reply_tx.clone()),
        });

        let process = JsonRpcStdioProcess::spawn(
            &self.executable,
            &["acp", "--stdio", "--disable-telemetry"],
            &req.cwd,
            "agy acp",
            events.clone(),
            move |msg, pending, ev_tx| {
                dispatch_agy_message(msg, pending, &dispatch_state, ev_tx);
            },
        )?;

        let reply_proc = process.clone();
        tokio::spawn(async move {
            while let Some((rpc_id, payload)) = auto_reply_rx.recv().await {
                let _ = reply_proc.send_response(rpc_id, payload).await;
            }
        });

        let session = Arc::new(AgySession {
            process,
            approvals,
            question_requests,
            question_bridge,
            current_turn_id,
            live_permission_mode,
            auto_reply_tx,
            events,
            native_session_id: Mutex::new(None),
            home_dir: self.home_dir.clone(),
        });

        let _init = acp_initialize(&session.process).await?;
        Ok(session)
    }

    async fn apply_initial_session_config(&self, session: &AgySession, session_id: &str, req: &DriverStartRequest)
    {
        let mode = parse_agy_permission_mode(req.approval_policy.as_deref());
        apply_agy_mode_and_model(&session.process, &self.home_dir, session_id, mode, req.model.as_deref(), req.reasoning_effort.as_deref()).await;
    }
}

async fn apply_agy_mode_and_model(
    process: &JsonRpcStdioProcess,
    home_dir: &std::path::Path,
    session_id: &str,
    mode: ApprovalPermissionMode,
    model: Option<&str>,
    reasoning_effort: Option<&str>,
)
{
    let mode_id = agy_acp_mode_id(mode);
    let _ = process.request("session/set_mode", json!({ "sessionId": session_id, "modeId": mode_id })).await;
    if let Some(model_raw) = model.map(str::trim).filter(|s| !s.is_empty()) {
        let model_owned = model_raw.to_owned();
        let effort_owned = reasoning_effort.map(ToOwned::to_owned);
        let home = home_dir.to_path_buf();
        let native_model =
            tokio::task::spawn_blocking(move || crate::catalog::resolve_agy_native_model_id(&home, Some(&model_owned), effort_owned.as_deref()).unwrap_or(model_owned))
                .await
                .unwrap_or_else(|_| model_raw.to_owned());
        if !native_model.is_empty() {
            let _ = process.request("session/set_model", json!({ "sessionId": session_id, "modelId": native_model })).await;
        }
    }
}

pub struct AgySession
{
    process: Arc<JsonRpcStdioProcess>,
    approvals: Arc<Mutex<HashMap<String, AgyPendingApproval>>>,
    question_requests: Arc<Mutex<HashMap<String, AgyPendingQuestion>>>,
    question_bridge: Arc<Mutex<AgyTurnQuestionBridge>>,
    current_turn_id: Arc<Mutex<Option<TurnId>>>,
    live_permission_mode: Arc<Mutex<ApprovalPermissionMode>>,
    auto_reply_tx: mpsc::UnboundedSender<(RpcId, Value)>,
    events: mpsc::UnboundedSender<DriverEvent>,
    native_session_id: Mutex<Option<String>>,
    home_dir: std::path::PathBuf,
}

impl AgySession
{
    fn cancel_pending_prompt_questions(&self)
    {
        if let Ok(mut bridge) = self.question_bridge.lock() {
            bridge.pending_resume_rx = None;
            bridge.suppress_fallback_chunk = false;
        }
        if let Ok(mut map) = self.question_requests.lock() {
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, v)| matches!(v, AgyPendingQuestion::PromptResume { .. }))
                .map(|(k, _)| k.clone())
                .collect();
            for k in keys {
                if let Some(AgyPendingQuestion::PromptResume { tx, .. }) = map.remove(&k) {
                    let _ = tx.send(None);
                }
            }
        }
    }
}

impl AgentDriver for AgyAcpDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Antigravity
    }

    fn start_session(&self, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        Box::pin(async move {
            let session = self.spawn_and_init(&req, events.clone()).await?;
            let sid = acp_session_new(&session.process, &req.cwd, &req.mcp_endpoints).await?;
            if let Ok(mut guard) = session.native_session_id.lock() {
                *guard = Some(sid.clone());
            }
            self.apply_initial_session_config(&session, &sid, &req).await;
            let _ = events.send(DriverEvent::NativeSessionBound { native_session_id: sid });
            Ok(session as Arc<dyn DriverSession>)
        })
    }

    fn resume_session(
        &self,
        native_session_id: String,
        req: DriverStartRequest,
        events: mpsc::UnboundedSender<DriverEvent>,
    ) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        Box::pin(async move {
            let session = self.spawn_and_init(&req, events.clone()).await?;
            let _res = acp_session_load(&session.process, &native_session_id, &req.cwd, &req.mcp_endpoints).await?;
            if let Ok(mut guard) = session.native_session_id.lock() {
                *guard = Some(native_session_id.clone());
            }
            self.apply_initial_session_config(&session, &native_session_id, &req).await;
            let _ = events.send(DriverEvent::NativeSessionBound { native_session_id });
            Ok(session as Arc<dyn DriverSession>)
        })
    }
}

impl DriverSession for AgySession
{
    fn native_session_id(&self) -> Option<String>
    {
        self.native_session_id.lock().ok().and_then(|g| g.clone())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            let session_id = self.native_session_id().ok_or_else(|| DriverError::Protocol("agy session has no sessionId".into()))?;
            if let Ok(mut cur) = self.current_turn_id.lock() {
                *cur = Some(input.turn_id.clone());
            }
            if let Ok(mut guard) = self.live_permission_mode.lock() {
                *guard = input.permission_mode;
            }
            // Ensure ACP mode (`plan` vs `default`) and model match before sending the turn (`#3`, `#4`).
            apply_agy_mode_and_model(
                &self.process,
                &self.home_dir,
                &session_id,
                input.permission_mode,
                input.model.as_deref(),
                input.reasoning_effort.as_deref(),
            )
            .await;
            let mut prompt_text = format_turn_prompt(&input);
            loop {
                if let Ok(mut bridge) = self.question_bridge.lock() {
                    bridge.pending_resume_rx = None;
                    bridge.suppress_fallback_chunk = false;
                }
                // Prompts can run up to 30 minutes for complex engineering turns.
                let val = self
                    .process
                    .request_with_timeout(
                        "session/prompt",
                        json!({
                            "sessionId": session_id,
                            "prompt": [{ "type": "text", "text": prompt_text }],
                        }),
                        Duration::from_secs(1800),
                    )
                    .await?;
                let explicit_err = val
                    .get("error")
                    .and_then(|e| e.as_str().or_else(|| e.get("message").and_then(Value::as_str)))
                    .map(redact_driver_error);
                let stop_reason = val["stopReason"].as_str().unwrap_or("end_turn");
                let pending_resume = self.question_bridge.lock().ok().and_then(|mut b| b.pending_resume_rx.take());
                if explicit_err.is_none() && stop_reason == "end_turn" {
                    if let Some(ans_rx) = pending_resume {
                        match ans_rx.await {
                            Ok(Some(answer_text)) if !answer_text.trim().is_empty() => {
                                prompt_text = answer_text;
                                continue;
                            }
                            _ => {
                                let _ = self.events.send(DriverEvent::TurnCompleted {
                                    turn_id: input.turn_id,
                                    status: TurnStatus::Cancelled,
                                    error: None,
                                });
                                return Ok(());
                            }
                        }
                    }
                }
                let status = if explicit_err.is_some() {
                    TurnStatus::Failed
                } else {
                    match stop_reason {
                        "cancelled" | "canceled" => TurnStatus::Cancelled,
                        "failed" | "error" => TurnStatus::Failed,
                        _ => TurnStatus::Completed,
                    }
                };
                let _ = self.events.send(DriverEvent::TurnCompleted {
                    turn_id: input.turn_id,
                    status,
                    error: explicit_err,
                });
                return Ok(());
            }
        })
    }

    fn cancel_turn(&self, _turn_id: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            self.cancel_pending_prompt_questions();
            if let Some(session_id) = self.native_session_id() {
                acp_session_cancel(&self.process, &session_id).await?;
            }
            Ok(())
        })
    }

    fn respond_approval(&self, approval_id: &str, decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let approval_id = approval_id.to_owned();
        Box::pin(async move {
            let pending = self
                .approvals
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&approval_id))
                .ok_or_else(|| DriverError::ApprovalConflict(approval_id.clone()))?;
            self.process
                .send_response(
                    pending.rpc_id,
                    json!({
                        "outcome": {
                            "outcome": "selected",
                            "optionId": decision.option_id
                        }
                    }),
                )
                .await
        })
    }

    fn respond_question(&self, question_request_id: &str, response: QuestionResponse) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let qid = question_request_id.to_owned();
        Box::pin(async move {
            let pending = self
                .question_requests
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&qid))
                .ok_or_else(|| DriverError::ApprovalConflict(qid.clone()))?;
            match pending {
                AgyPendingQuestion::PromptResume { questions, tx } => {
                    let answer_opt = if response.cancelled {
                        None
                    } else {
                        Some(format_agy_question_answers(&questions, &response))
                    };
                    let _ = tx.send(answer_opt);
                    Ok(())
                }
                AgyPendingQuestion::Rpc {
                    rpc_id,
                    is_permission_wrapper,
                    allow_option_id,
                } => {
                    let mut answers_map = serde_json::Map::new();
                    if !response.cancelled {
                        for entry in response.answers {
                            answers_map.insert(entry.question_id, json!({ "answers": entry.answers }));
                        }
                    }
                    let payload = if is_permission_wrapper {
                        if response.cancelled {
                            json!({ "outcome": { "outcome": "cancelled" } })
                        } else {
                            json!({
                                "outcome": {
                                    "outcome": "selected",
                                    "optionId": allow_option_id.unwrap_or_else(|| "allow".into()),
                                    "answers": answers_map,
                                }
                            })
                        }
                    } else {
                        json!({
                            "answers": answers_map,
                            "cancelled": response.cancelled,
                        })
                    };
                    self.process.send_response(rpc_id, payload).await
                }
            }
        })
    }

    fn set_permission_mode(
        &self,
        mode: ApprovalPermissionMode,
        _approval_policy: Option<String>,
        _sandbox_mode: Option<String>,
    ) -> BoxFuture<'_, Result<SessionReconfigureOutcome, DriverError>>
    {
        if let Ok(mut guard) = self.live_permission_mode.lock() {
            *guard = mode;
        }
        resolve_pending_agy_approvals_for_mode(mode, &self.approvals, &self.auto_reply_tx, &self.events);
        let session_id = self.native_session_id();
        let proc = self.process.clone();
        let mode_id = agy_acp_mode_id(mode);
        Box::pin(async move {
            if let Some(sid) = session_id {
                tokio::spawn(async move {
                    let _ = proc.request("session/set_mode", json!({ "sessionId": sid, "modeId": mode_id })).await;
                });
            }
            Ok(SessionReconfigureOutcome::Applied)
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            self.cancel_pending_prompt_questions();
            self.process.close().await
        })
    }
}
