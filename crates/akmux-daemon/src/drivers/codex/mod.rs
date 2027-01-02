//! Codex CLI Driver backed by `codex app-server --listen stdio://`.

mod events;
mod parsers;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::jsonrpc::{format_turn_prompt, JsonRpcIncomingLine, JsonRpcStdioProcess, QUICK_CONFIG_RPC_TIMEOUT, SESSION_BOOTSTRAP_RPC_TIMEOUT};
use super::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput, McpHttpEndpoint, SessionReconfigureOutcome};

pub type CodexIncomingLine = JsonRpcIncomingLine;
pub use events::{dispatch_codex_message, CodexDispatchState, CodexPendingApproval, CodexPendingQuestion};

pub struct CodexAppServerDriver
{
    executable: String,
}

impl Default for CodexAppServerDriver
{
    fn default() -> Self
    {
        Self { executable: "codex".to_owned() }
    }
}

impl CodexAppServerDriver
{
    pub fn new(executable: impl Into<String>) -> Self
    {
        Self { executable: executable.into() }
    }

    async fn spawn_and_init(&self, req: &DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> Result<Arc<CodexSession>, DriverError>
    {
        let approvals: Arc<Mutex<HashMap<String, CodexPendingApproval>>> = Arc::new(Mutex::new(HashMap::new()));
        let questions: Arc<Mutex<HashMap<String, CodexPendingQuestion>>> = Arc::new(Mutex::new(HashMap::new()));
        let active_turn_map: Arc<Mutex<HashMap<String, TurnId>>> = Arc::new(Mutex::new(HashMap::new()));
        let pending_local_turn: Arc<Mutex<Option<TurnId>>> = Arc::new(Mutex::new(None));
        let current_codex_turn_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let last_context_window: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let init_auto_approve = normalize_codex_approval_policy(req.approval_policy.as_deref()) == "never";
        let auto_approve_in_flight = Arc::new(AtomicBool::new(init_auto_approve));
        let (auto_reply_tx, mut auto_reply_rx) = mpsc::unbounded_channel::<(RpcId, Value)>();

        let dispatch_state = Arc::new(CodexDispatchState {
            approvals: approvals.clone(),
            questions: questions.clone(),
            active_turn_map: active_turn_map.clone(),
            pending_local_turn: pending_local_turn.clone(),
            current_codex_turn_id: current_codex_turn_id.clone(),
            last_context_window: last_context_window.clone(),
            auto_approve_in_flight: auto_approve_in_flight.clone(),
            auto_reply_tx: Some(auto_reply_tx.clone()),
        });

        let process = JsonRpcStdioProcess::spawn(
            &self.executable,
            &["app-server", "--listen", "stdio://"],
            &req.cwd,
            "codex app-server",
            events.clone(),
            move |msg, pending, ev_tx| {
                dispatch_codex_message(msg, pending, &dispatch_state, ev_tx);
            },
        )?;

        let reply_proc = process.clone();
        tokio::spawn(async move {
            while let Some((rpc_id, payload)) = auto_reply_rx.recv().await {
                let _ = reply_proc.send_response(rpc_id, payload).await;
            }
        });

        let session = Arc::new(CodexSession {
            process,
            approvals,
            questions,
            active_turn_map,
            pending_local_turn,
            native_thread_id: Mutex::new(None),
            current_codex_turn_id,
            approval_policy: Mutex::new(Some(normalize_codex_approval_policy(req.approval_policy.as_deref()).to_owned())),
            sandbox_mode: Mutex::new(Some(normalize_codex_sandbox_mode(req.sandbox_mode.as_deref()).to_owned())),
            auto_approve_in_flight,
            auto_reply_tx,
            events,
        });

        let _init = session
            .process
            .request_with_timeout(
                "initialize",
                json!({
                    "clientInfo": { "name": "akmuxd", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "experimentalApi": true }
                }),
                SESSION_BOOTSTRAP_RPC_TIMEOUT,
            )
            .await?;
        session.process.notify("initialized", None).await?;
        Ok(session)
    }
}

pub struct CodexSession
{
    process: Arc<JsonRpcStdioProcess>,
    approvals: Arc<Mutex<HashMap<String, CodexPendingApproval>>>,
    questions: Arc<Mutex<HashMap<String, CodexPendingQuestion>>>,
    active_turn_map: Arc<Mutex<HashMap<String, TurnId>>>,
    pending_local_turn: Arc<Mutex<Option<TurnId>>>,
    native_thread_id: Mutex<Option<String>>,
    current_codex_turn_id: Arc<Mutex<Option<String>>>,
    approval_policy: Mutex<Option<String>>,
    sandbox_mode: Mutex<Option<String>>,
    auto_approve_in_flight: Arc<AtomicBool>,
    auto_reply_tx: mpsc::UnboundedSender<(RpcId, Value)>,
    events: mpsc::UnboundedSender<DriverEvent>,
}

/// Validates and normalizes `AskForApproval` against Codex 0.177.4 schema (`untrusted` | `on-request` | `never`).
pub(crate) fn normalize_codex_approval_policy(raw: Option<&str>) -> &'static str
{
    match raw.map(str::trim) {
        Some("untrusted") => "untrusted",
        Some("never") => "never",
        // Legacy `"on-failure"` was removed in Codex 0.177.4; map safely to `"on-request"`.
        _ => "on-request",
    }
}

pub(crate) fn normalize_codex_sandbox_mode(raw: Option<&str>) -> &'static str
{
    match raw.map(str::trim) {
        Some("read-only") => "read-only",
        Some("danger-full-access") => "danger-full-access",
        _ => "workspace-write",
    }
}

fn codex_sandbox_policy_value(sandbox_mode: &str) -> Value
{
    match sandbox_mode {
        "read-only" => json!({ "type": "readOnly" }),
        "danger-full-access" => json!({ "type": "dangerFullAccess" }),
        _ => json!({ "type": "workspaceWrite" }),
    }
}

fn build_codex_mcp_servers(endpoints: &[McpHttpEndpoint]) -> Value
{
    let mut map = serde_json::Map::new();
    for ep in endpoints {
        map.insert(
            ep.name.clone(),
            json!({
                "url": ep.url,
                "http_headers": {
                    "Authorization": format!("Bearer {}", ep.bearer_token)
                }
            }),
        );
    }
    Value::Object(map)
}

impl AgentDriver for CodexAppServerDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Codex
    }

    fn start_session(&self, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        Box::pin(async move {
            let session = self.spawn_and_init(&req, events.clone()).await?;
            let mut params = json!({
                "cwd": req.cwd,
                "approvalPolicy": normalize_codex_approval_policy(req.approval_policy.as_deref()),
                "sandbox": normalize_codex_sandbox_mode(req.sandbox_mode.as_deref()),
            });
            if let Some(m) = req.model {
                params["model"] = Value::String(m);
            }
            if !req.mcp_endpoints.is_empty() {
                params["config"] = json!({ "mcp_servers": build_codex_mcp_servers(&req.mcp_endpoints) });
            }
            let res = session.process.request_with_timeout("thread/start", params, SESSION_BOOTSTRAP_RPC_TIMEOUT).await?;
            let tid = res["thread"]["id"]
                .as_str()
                .or_else(|| res["threadId"].as_str())
                .ok_or_else(|| DriverError::Protocol("codex thread/start missing thread.id".into()))?
                .to_owned();
            if let Ok(mut guard) = session.native_thread_id.lock() {
                *guard = Some(tid.clone());
            }
            let _ = events.send(DriverEvent::NativeSessionBound { native_session_id: tid });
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
            let mut params = json!({
                "threadId": native_session_id,
                "cwd": req.cwd,
                "approvalPolicy": normalize_codex_approval_policy(req.approval_policy.as_deref()),
                "sandbox": normalize_codex_sandbox_mode(req.sandbox_mode.as_deref()),
            });
            if let Some(m) = req.model {
                params["model"] = Value::String(m);
            }
            if !req.mcp_endpoints.is_empty() {
                params["config"] = json!({ "mcp_servers": build_codex_mcp_servers(&req.mcp_endpoints) });
            }
            let _res = session.process.request_with_timeout("thread/resume", params, SESSION_BOOTSTRAP_RPC_TIMEOUT).await?;
            if let Ok(mut guard) = session.native_thread_id.lock() {
                *guard = Some(native_session_id.clone());
            }
            let _ = events.send(DriverEvent::NativeSessionBound { native_session_id });
            Ok(session as Arc<dyn DriverSession>)
        })
    }
}

impl DriverSession for CodexSession
{
    fn native_session_id(&self) -> Option<String>
    {
        self.native_thread_id.lock().ok().and_then(|g| g.clone())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            let thread_id = self.native_session_id().ok_or_else(|| DriverError::Protocol("codex session has no threadId".into()))?;
            if let Ok(mut guard) = self.pending_local_turn.lock() {
                *guard = Some(input.turn_id.clone());
            }
            if let Ok(mut cur) = self.current_codex_turn_id.lock() {
                *cur = None;
            }
            if akmux_protocol::extract_compact_instructions(&input.text).is_some() && input.attachments.is_empty() && input.browser_annotations.is_empty() {
                let _ = self.process.request_until_closed("thread/compact/start", json!({ "threadId": thread_id })).await?;
                return Ok(());
            }
            let effective_approval = input
                .approval_policy
                .as_deref()
                .map(|s| normalize_codex_approval_policy(Some(s)))
                .or_else(|| {
                    self.approval_policy
                        .lock()
                        .ok()
                        .and_then(|g| g.as_deref().map(|s| normalize_codex_approval_policy(Some(s))))
                })
                .unwrap_or("on-request");
            let effective_sandbox = input
                .sandbox_mode
                .as_deref()
                .map(|s| normalize_codex_sandbox_mode(Some(s)))
                .or_else(|| self.sandbox_mode.lock().ok().and_then(|g| g.as_deref().map(|s| normalize_codex_sandbox_mode(Some(s)))))
                .unwrap_or("workspace-write");
            self.auto_approve_in_flight.store(effective_approval == "never", Ordering::SeqCst);

            let prompt_text = format_turn_prompt(&input);
            let mut params = json!({
                "threadId": thread_id,
                "input": [{ "type": "text", "text": prompt_text }],
                "approvalPolicy": effective_approval,
                "sandboxPolicy": codex_sandbox_policy_value(effective_sandbox),
            });
            if let Some(m) = input.model {
                params["model"] = Value::String(m);
            }
            if let Some(effort) = input.reasoning_effort {
                params["effort"] = Value::String(effort);
            }
            let res = self.process.request_with_timeout("turn/start", params, SESSION_BOOTSTRAP_RPC_TIMEOUT).await?;
            if let Some(codex_tid) = res["turn"]["id"].as_str().or_else(|| res["turnId"].as_str()) {
                if let Ok(mut map) = self.active_turn_map.lock() {
                    map.insert(codex_tid.to_owned(), input.turn_id);
                }
                if let Ok(mut cur) = self.current_codex_turn_id.lock() {
                    *cur = Some(codex_tid.to_owned());
                }
            }
            Ok(())
        })
    }

    fn cancel_turn(&self, _turn_id: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move {
            let thread_id = self.native_session_id().ok_or_else(|| DriverError::Protocol("codex session has no threadId".into()))?;
            let codex_turn_id = self.current_codex_turn_id.lock().ok().and_then(|g| g.clone());
            if let Some(tid) = codex_turn_id {
                let _ = self
                    .process
                    .request_with_timeout("turn/interrupt", json!({ "threadId": thread_id, "turnId": tid }), QUICK_CONFIG_RPC_TIMEOUT)
                    .await?;
            }
            Ok(())
        })
    }

    fn steer_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<bool, DriverError>>
    {
        Box::pin(async move {
            let Some(thread_id) = self.native_session_id() else { return Ok(false) };
            let Some(expected_tid) = self.current_codex_turn_id.lock().ok().and_then(|g| g.clone()) else {
                return Ok(false);
            };
            let prompt_text = format_turn_prompt(&input);
            let params = json!({ "threadId": thread_id, "expectedTurnId": expected_tid, "input": [{ "type": "text", "text": prompt_text }] });
            Ok(self.process.request_with_timeout("turn/steer", params, QUICK_CONFIG_RPC_TIMEOUT).await.is_ok())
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
            match pending {
                CodexPendingApproval::Standard { rpc_id, method, .. } => {
                    let is_legacy = matches!(method.as_str(), "execCommandApproval" | "applyPatchApproval");
                    let codex_decision = if is_legacy {
                        match decision.option_id.as_str() {
                            "allow" | "allow_once" | "accept" => json!("approved"),
                            "allow_always" | "acceptForSession" => json!("approved_for_session"),
                            "cancel" => json!("abort"),
                            _ => json!({ "denied": { "rejection": "User declined" } }),
                        }
                    } else {
                        match decision.option_id.as_str() {
                            "allow" | "allow_once" | "accept" => json!("accept"),
                            "allow_always" | "acceptForSession" => json!("acceptForSession"),
                            "cancel" => json!("cancel"),
                            _ => json!("decline"),
                        }
                    };
                    self.process.send_response(rpc_id, json!({ "decision": codex_decision })).await
                }
                CodexPendingApproval::Permissions { rpc_id, requested_permissions } => {
                    let payload = match decision.option_id.as_str() {
                        "allow" | "allow_once" | "accept" => json!({ "permissions": requested_permissions, "scope": "turn" }),
                        "allow_always" | "acceptForSession" => json!({ "permissions": requested_permissions, "scope": "session" }),
                        _ => json!({ "permissions": {}, "scope": "turn" }),
                    };
                    self.process.send_response(rpc_id, payload).await
                }
            }
        })
    }

    fn respond_question(&self, question_request_id: &str, response: QuestionResponse) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let qid = question_request_id.to_owned();
        Box::pin(async move {
            let pending = self
                .questions
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&qid))
                .ok_or_else(|| DriverError::ApprovalConflict(qid.clone()))?;
            match pending {
                CodexPendingQuestion::RequestUserInput { rpc_id } => {
                    let mut answers_map = serde_json::Map::new();
                    if !response.cancelled {
                        for entry in response.answers {
                            answers_map.insert(entry.question_id, json!({ "answers": entry.answers }));
                        }
                    }
                    self.process.send_response(rpc_id, json!({ "answers": answers_map })).await
                }
                CodexPendingQuestion::McpElicitation { rpc_id, field_types } => {
                    let payload = parsers::build_codex_elicitation_response(response, &field_types);
                    self.process.send_response(rpc_id, payload).await
                }
            }
        })
    }

    fn set_permission_mode(
        &self,
        mode: ApprovalPermissionMode,
        approval_policy: Option<String>,
        sandbox_mode: Option<String>,
    ) -> BoxFuture<'_, Result<SessionReconfigureOutcome, DriverError>>
    {
        let next_ap = normalize_codex_approval_policy(approval_policy.as_deref()).to_owned();
        let next_sb = normalize_codex_sandbox_mode(sandbox_mode.as_deref()).to_owned();
        if let Ok(mut ap) = self.approval_policy.lock() {
            *ap = Some(next_ap.clone());
        }
        if let Ok(mut sb) = self.sandbox_mode.lock() {
            *sb = Some(next_sb);
        }
        let auto_all = mode == ApprovalPermissionMode::FullAccess || next_ap == "never";
        self.auto_approve_in_flight.store(auto_all, Ordering::SeqCst);

        // Immediately resolve any already-pending approval requests satisfied by the new mode (`#3`).
        let drained: Vec<(String, CodexPendingApproval)> = self
            .approvals
            .lock()
            .map(|mut map| {
                let keys: Vec<String> = map
                    .iter()
                    .filter(|(_, p)| {
                        auto_all
                            || (mode == ApprovalPermissionMode::AutoEdit && matches!(p, CodexPendingApproval::Standard { method, .. } if method.contains("fileChange")))
                            || mode == ApprovalPermissionMode::Plan
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                keys.into_iter().filter_map(|k| map.remove(&k).map(|v| (k, v))).collect()
            })
            .unwrap_or_default();
        for (aid, entry) in drained {
            let (payload, opt_id) = match (mode == ApprovalPermissionMode::Plan, entry) {
                (true, CodexPendingApproval::Standard { rpc_id, .. }) => {
                    let _ = self.auto_reply_tx.send((rpc_id, json!({ "decision": "decline" })));
                    (true, "decline")
                }
                (true, CodexPendingApproval::Permissions { rpc_id, .. }) => {
                    let _ = self.auto_reply_tx.send((rpc_id, json!({ "permissions": {}, "scope": "turn" })));
                    (true, "decline")
                }
                (false, CodexPendingApproval::Standard { rpc_id, .. }) => {
                    let _ = self.auto_reply_tx.send((rpc_id, json!({ "decision": "acceptForSession" })));
                    (true, "acceptForSession")
                }
                (false, CodexPendingApproval::Permissions { rpc_id, requested_permissions }) => {
                    let _ = self.auto_reply_tx.send((rpc_id, json!({ "permissions": requested_permissions, "scope": "session" })));
                    (true, "acceptForSession")
                }
            };
            if payload {
                let _ = self.events.send(DriverEvent::ApprovalResolved {
                    approval_id: aid,
                    option_id: Some(opt_id.into()),
                });
            }
        }
        Box::pin(async { Ok(SessionReconfigureOutcome::Applied) })
    }

    fn rename_session(&self, title: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let name = title.trim().to_owned();
        Box::pin(async move {
            let Some(thread_id) = self.native_session_id() else {
                return Ok(());
            };
            if name.is_empty() {
                return Ok(());
            }
            self.process
                .request_with_timeout("thread/name/set", json!({ "threadId": thread_id, "name": name }), QUICK_CONFIG_RPC_TIMEOUT)
                .await
                .map(|_| ())
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async move { self.process.close().await })
    }
}
