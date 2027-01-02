//! Pi CLI Driver backed by `pi --mode rpc` (strict LF-delimited JSONL protocol).
//!
//! Protocol invariants (verified against `pi-coding-agent 1.10.0`):
//! - Reads stdout strictly split on LF (`0x0A`) so Unicode `U+2028`/`U+2029` inside JSON
//!   strings are never treated as record boundaries.
//! - Correlates commands and `response` records by unique string `id`.
//! - Waits for `agent_settled` (not low-level `agent_end`) to mark a primary Turn complete,
//!   ensuring automatic retries, overflow recovery, and compaction finish cleanly.

mod events;
mod session;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex};

use super::jsonrpc::SESSION_BOOTSTRAP_RPC_TIMEOUT;
use super::{redact_driver_error, AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest};

pub use events::dispatch_pi_record;
pub(crate) use events::extract_pi_content_text;
pub use session::PiSession;

pub type PiPendingMap = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, DriverError>>>>>;

#[derive(Clone, Debug)]
pub struct PiPendingDialog
{
    pub ext_id: String,
    pub method: String,
}

pub type PiPendingDialogMap = Arc<Mutex<HashMap<String, PiPendingDialog>>>;

pub struct PiRpcDriver
{
    executable: String,
}

impl Default for PiRpcDriver
{
    fn default() -> Self
    {
        Self { executable: "pi".to_owned() }
    }
}

impl PiRpcDriver
{
    pub fn new(executable: impl Into<String>) -> Self
    {
        Self { executable: executable.into() }
    }

    async fn spawn_process(&self, args: &[String], cwd: &str, is_plan_mode: bool, events: mpsc::UnboundedSender<DriverEvent>) -> Result<Arc<PiSession>, DriverError>
    {
        let mut cmd = crate::process_util::tokio_background_command(&self.executable);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                DriverError::NotFound(self.executable.clone())
            } else {
                DriverError::Io(redact_driver_error(&e.to_string()))
            }
        })?;

        let stdin = child.stdin.take().ok_or_else(|| DriverError::Io("missing pi stdin".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| DriverError::Io("missing pi stdout".into()))?;
        let stderr = child.stderr.take();

        let pending: PiPendingMap = Arc::new(Mutex::new(HashMap::new()));
        let pending_dialogs: PiPendingDialogMap = Arc::new(Mutex::new(HashMap::new()));
        let closing = Arc::new(AtomicBool::new(false));
        let current_turn_id: Arc<Mutex<Option<TurnId>>> = Arc::new(Mutex::new(None));
        let is_streaming = Arc::new(AtomicBool::new(false));
        let msg_seq = Arc::new(AtomicU64::new(0));
        let compaction_seq = Arc::new(AtomicU64::new(0));
        let stderr_tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::with_capacity(8)));

        if let Some(err_stream) = stderr {
            let tail_ref = stderr_tail.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err_stream);
                let mut buf = Vec::new();
                while let Ok(n) = reader.read_until(b'\n', &mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let line = String::from_utf8_lossy(&buf);
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        if let Ok(mut q) = tail_ref.lock() {
                            if q.len() >= 8 {
                                q.pop_front();
                            }
                            q.push_back(trimmed.chars().take(240).collect());
                        }
                    }
                    buf.clear();
                }
            });
        }

        let r_pending = pending.clone();
        let r_dialogs = pending_dialogs.clone();
        let r_closing = closing.clone();
        let r_turn = current_turn_id.clone();
        let r_streaming = is_streaming.clone();
        let r_msg_seq = msg_seq.clone();
        let r_compaction_seq = compaction_seq.clone();
        let r_events = events.clone();
        let r_stderr = stderr_tail;
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                let Ok(n) = reader.read_until(b'\n', &mut buf).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                    buf.pop();
                }
                if buf.is_empty() {
                    continue;
                }
                if let Ok(val) = serde_json::from_slice::<Value>(&buf) {
                    dispatch_pi_record(&val, &r_pending, &r_dialogs, &r_turn, &r_streaming, &r_msg_seq, &r_compaction_seq, &r_events);
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let stderr_summary = r_stderr
                .lock()
                .ok()
                .filter(|b| !b.is_empty())
                .map(|b| redact_driver_error(&b.iter().cloned().collect::<Vec<_>>().join(" | ")));
            let exit_msg = match &stderr_summary {
                Some(diag) => format!("pi rpc exited before responding ({diag})"),
                None => "pi rpc exited before responding".into(),
            };
            if let Ok(mut map) = r_pending.lock() {
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(DriverError::ProcessExited(exit_msg.clone())));
                }
            }
            if !r_closing.load(Ordering::SeqCst) {
                let reason = match stderr_summary {
                    Some(diag) => format!("pi rpc closed stdout unexpectedly ({diag})"),
                    None => "pi rpc closed stdout unexpectedly".into(),
                };
                let _ = r_events.send(DriverEvent::ProcessCrashed { reason });
            }
        });

        Ok(Arc::new(PiSession {
            child: AsyncMutex::new(Some(child)),
            stdin: AsyncMutex::new(stdin),
            next_id: AtomicU64::new(1),
            pending,
            pending_dialogs,
            closing,
            current_turn_id,
            is_streaming,
            is_plan_mode: AtomicBool::new(is_plan_mode),
            applied_model_thinking: Mutex::new((None, None)),
            events,
            native_session_id: Mutex::new(None),
        }))
    }
}

impl AgentDriver for PiRpcDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Pi
    }

    fn start_session(&self, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        Box::pin(async move {
            let mut args = vec!["--mode".to_owned(), "rpc".to_owned()];
            let is_plan = req.sandbox_mode.as_deref() == Some("read-only");
            if is_plan {
                args.push("--tools".into());
                args.push("read,grep,find,ls".into());
            }
            if let Some(model) = req.model.as_deref().filter(|s| !s.trim().is_empty()) {
                args.push("--model".into());
                args.push(model.to_owned());
            }
            if let Some(thinking) = req.reasoning_effort.as_deref().filter(|s| !s.trim().is_empty()) {
                args.push("--thinking".into());
                args.push(thinking.to_owned());
            }
            let session = self.spawn_process(&args, &req.cwd, is_plan, events.clone()).await?;
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("get_state".into()));
            if let Ok(state) = session.command(cmd, SESSION_BOOTSTRAP_RPC_TIMEOUT).await {
                if let Some(sid) = state
                    .get("sessionId")
                    .or_else(|| state.get("sessionFile"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if let Ok(mut guard) = session.native_session_id.lock() {
                        *guard = Some(sid.to_owned());
                    }
                    let _ = events.send(DriverEvent::NativeSessionBound {
                        native_session_id: sid.to_owned(),
                    });
                }
            }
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
            let mut args = vec!["--mode".to_owned(), "rpc".to_owned(), "--session".to_owned(), native_session_id.clone()];
            let is_plan = req.sandbox_mode.as_deref() == Some("read-only");
            if is_plan {
                args.push("--tools".into());
                args.push("read,grep,find,ls".into());
            }
            if let Some(model) = req.model.as_deref().filter(|s| !s.trim().is_empty()) {
                args.push("--model".into());
                args.push(model.to_owned());
            }
            if let Some(thinking) = req.reasoning_effort.as_deref().filter(|s| !s.trim().is_empty()) {
                args.push("--thinking".into());
                args.push(thinking.to_owned());
            }
            let session = self.spawn_process(&args, &req.cwd, is_plan, events.clone()).await?;
            // Resolve canonical sessionId from Pi RPC state when `--session <path>` was passed
            let mut resolved_id = native_session_id;
            let mut cmd = serde_json::Map::new();
            cmd.insert("type".into(), Value::String("get_state".into()));
            if let Ok(state) = session.command(cmd, SESSION_BOOTSTRAP_RPC_TIMEOUT).await {
                if let Some(sid) = state.get("sessionId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    resolved_id = sid.to_owned();
                }
            }
            if let Ok(mut guard) = session.native_session_id.lock() {
                *guard = Some(resolved_id.clone());
            }
            let _ = events.send(DriverEvent::NativeSessionBound { native_session_id: resolved_id });
            Ok(session as Arc<dyn DriverSession>)
        })
    }
}
