//! Deep shared stdio JSON-RPC process module used by both `CodexAppServerDriver`
//! and `AgyAcpDriver`.
//!
//! Guarantees:
//! - Drains all pending `oneshot` callers immediately on stdout EOF (no crash deadlock).
//! - Suppresses spurious `ProcessCrashed` events during graceful `close()`.
//! - Removes `pending` map entries on write failure or timeout.
//! - Applies configurable RPC timeout and shared prompt attachment/annotation formatting.

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex};

use super::{redact_driver_error, DriverError, DriverEvent, DriverTurnInput};

pub const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(120);
pub const SESSION_BOOTSTRAP_RPC_TIMEOUT: Duration = Duration::from_secs(180);
pub const QUICK_CONFIG_RPC_TIMEOUT: Duration = Duration::from_secs(15);

pub type PendingRpcMap = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, DriverError>>>>>;

#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcIncomingLine
{
    #[serde(default)]
    pub id: Option<RpcId>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<Value>,
}

pub struct JsonRpcStdioProcess
{
    child: AsyncMutex<Option<Child>>,
    stdin: AsyncMutex<ChildStdin>,
    next_id: AtomicI64,
    pending: PendingRpcMap,
    closing: Arc<AtomicBool>,
    label: String,
}

impl JsonRpcStdioProcess
{
    pub fn spawn<F>(executable: &str, args: &[&str], cwd: &str, label: impl Into<String>, events: mpsc::UnboundedSender<DriverEvent>, on_line: F) -> Result<Arc<Self>, DriverError>
    where
        F: Fn(JsonRpcIncomingLine, &PendingRpcMap, &mpsc::UnboundedSender<DriverEvent>) + Send + Sync + 'static,
    {
        let label = label.into();
        let mut cmd = crate::process_util::tokio_background_command(executable);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                DriverError::NotFound(executable.to_owned())
            } else {
                DriverError::Io(redact_driver_error(&e.to_string()))
            }
        })?;

        let stdin = child.stdin.take().ok_or_else(|| DriverError::Io("missing stdin".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| DriverError::Io("missing stdout".into()))?;
        let stderr = child.stderr.take();

        let pending: PendingRpcMap = Arc::new(Mutex::new(HashMap::new()));
        let closing = Arc::new(AtomicBool::new(false));
        let stderr_tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::with_capacity(8)));

        if let Some(err_stream) = stderr {
            let tail_ref = stderr_tail.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err_stream).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(mut buf) = tail_ref.lock() {
                        if buf.len() >= 8 {
                            buf.pop_front();
                        }
                        buf.push_back(trimmed.chars().take(240).collect());
                    }
                }
            });
        }

        let reader_pending = pending.clone();
        let reader_closing = closing.clone();
        let reader_label = label.clone();
        let reader_stderr = stderr_tail;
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
                let parsed = serde_json::from_slice::<JsonRpcIncomingLine>(&buf).or_else(|_| {
                    let lossy = String::from_utf8_lossy(&buf);
                    serde_json::from_str::<JsonRpcIncomingLine>(lossy.trim())
                });
                if let Ok(msg) = parsed {
                    on_line(msg, &reader_pending, &events);
                }
            }
            // Give stderr pump a brief moment to flush the final exit diagnostic line.
            tokio::time::sleep(Duration::from_millis(20)).await;
            let stderr_summary = reader_stderr
                .lock()
                .ok()
                .filter(|b| !b.is_empty())
                .map(|b| redact_driver_error(&b.iter().cloned().collect::<Vec<_>>().join(" | ")));
            if let Some(ref diag) = stderr_summary {
                if !reader_closing.load(Ordering::SeqCst) {
                    eprintln!("akmuxd: {reader_label} exited with stderr: {diag}");
                }
            }
            let exit_msg = match &stderr_summary {
                Some(diag) => format!("{reader_label} exited before responding ({diag})"),
                None => format!("{reader_label} exited before responding"),
            };
            // Drain every pending caller immediately so no `request().await` ever deadlocks on crash.
            if let Ok(mut map) = reader_pending.lock() {
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(DriverError::ProcessExited(exit_msg.clone())));
                }
            }
            if !reader_closing.load(Ordering::SeqCst) {
                let reason = match stderr_summary {
                    Some(diag) => format!("{reader_label} closed stdout unexpectedly ({diag})"),
                    None => format!("{reader_label} closed stdout unexpectedly"),
                };
                let _ = events.send(DriverEvent::ProcessCrashed { reason });
            }
        });

        Ok(Arc::new(Self {
            child: AsyncMutex::new(Some(child)),
            stdin: AsyncMutex::new(stdin),
            next_id: AtomicI64::new(1),
            pending,
            closing,
            label,
        }))
    }

    pub fn resolve_rpc_id(pending: &PendingRpcMap, id: &RpcId, result: Option<Value>, error: Option<Value>)
    {
        let numeric = match id {
            RpcId::Number(n) => Some(*n),
            RpcId::String(s) => s.trim().parse::<i64>().ok(),
        };
        if let Some(num) = numeric {
            Self::resolve_response(pending, num, result, error);
        }
    }

    pub fn resolve_response(pending: &PendingRpcMap, id: i64, result: Option<Value>, error: Option<Value>)
    {
        if let Some(tx) = pending.lock().ok().and_then(|mut m| m.remove(&id)) {
            if let Some(err) = error {
                let _ = tx.send(Err(DriverError::Protocol(redact_driver_error(&err.to_string()))));
            } else {
                let _ = tx.send(Ok(result.unwrap_or(Value::Null)));
            }
        }
    }

    pub async fn write_json(&self, value: &Value) -> Result<(), DriverError>
    {
        let mut line = serde_json::to_vec(value).map_err(|e| DriverError::Protocol(e.to_string()))?;
        line.push(b'\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(&line).await.map_err(|e| DriverError::Io(e.to_string()))?;
        stdin.flush().await.map_err(|e| DriverError::Io(e.to_string()))?;
        Ok(())
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, DriverError>
    {
        self.request_with_timeout(method, params, DEFAULT_RPC_TIMEOUT).await
    }

    /// Sends a JSON-RPC request and awaits the response for as long as the child process stays alive
    /// (used for long-running turn executions such as ACP `session/prompt` or compaction so active
    /// turns match native CLI behavior without artificial wall-clock timeouts, `#47`).
    /// Immediately unblocks with `DriverError::ProcessExited` if the child exits or `close()` runs.
    pub async fn request_until_closed(&self, method: &str, params: Value) -> Result<Value, DriverError>
    {
        let (id, rx) = self.send_request_frame(method, params).await?;
        match rx.await {
            Ok(res) => res,
            Err(_) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                Err(DriverError::ProcessExited(format!("{} terminated before response", self.label)))
            }
        }
    }

    pub async fn request_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, DriverError>
    {
        let (id, rx) = self.send_request_frame(method, params).await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(DriverError::ProcessExited(format!("{} terminated before response", self.label))),
            Err(_) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                Err(DriverError::Io(format!("{} RPC `{method}` timed out after {}s", self.label, timeout.as_secs())))
            }
        }
    }

    async fn send_request_frame(&self, method: &str, params: Value) -> Result<(i64, oneshot::Receiver<Result<Value, DriverError>>), DriverError>
    {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().map_err(|_| DriverError::Io("pending lock poisoned".into()))?.insert(id, tx);
        let payload = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(err) = self.write_json(&payload).await {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(err);
        }
        Ok((id, rx))
    }

    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), DriverError>
    {
        let payload = match params {
            Some(p) => json!({ "jsonrpc": "2.0", "method": method, "params": p }),
            None => json!({ "jsonrpc": "2.0", "method": method }),
        };
        self.write_json(&payload).await
    }

    pub async fn send_response(&self, id: RpcId, result: Value) -> Result<(), DriverError>
    {
        self.write_json(&json!({ "jsonrpc": "2.0", "id": id, "result": result })).await
    }

    pub async fn close(&self) -> Result<(), DriverError>
    {
        self.closing.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
        }
        if let Ok(mut map) = self.pending.lock() {
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(DriverError::ProcessExited(format!("{} closed", self.label))));
            }
        }
        Ok(())
    }
}

pub fn format_turn_prompt(input: &DriverTurnInput) -> String
{
    let mut prompt = input.text.clone();
    for att in &input.attachments {
        prompt.push_str(&format!("\n[Attached file on Host: {} ({})]", att.host_path, att.mime_type));
    }
    for ann in &input.browser_annotations {
        prompt.push_str(&format!("\n[Browser Element {} on {}: {}]", ann.selector, ann.url, ann.text_snippet));
    }
    prompt
}

#[cfg(all(test, unix))]
mod tests
{
    use super::*;

    #[tokio::test]
    async fn child_crash_unblocks_pending_request_and_graceful_close_suppresses_crash()
    {
        // 1. Process exits immediately without replying -> pending request MUST fail promptly, never hang.
        let (tx, mut rx) = mpsc::unbounded_channel();
        let proc = JsonRpcStdioProcess::spawn("/bin/sh", &["-c", "exit 0"], "/tmp", "test-crash", tx, |_, _, _| {}).unwrap();
        let res = proc.request_with_timeout("ping", json!({}), Duration::from_secs(5)).await;
        assert!(matches!(res, Err(DriverError::ProcessExited(_)) | Err(DriverError::Io(_))));
        let saw_crash = tokio::time::timeout(Duration::from_secs(2), async {
            while let Some(ev) = rx.recv().await {
                if matches!(ev, DriverEvent::ProcessCrashed { .. }) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(saw_crash);

        // 2. Graceful close MUST NOT emit ProcessCrashed
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let proc2 = JsonRpcStdioProcess::spawn("/bin/sh", &["-c", "exec sleep 30"], "/tmp", "test-close", tx2, |_, _, _| {}).unwrap();
        proc2.close().await.unwrap();
        tokio::time::sleep(Duration::from_millis(40)).await;
        while let Ok(ev) = rx2.try_recv() {
            assert!(!matches!(ev, DriverEvent::ProcessCrashed { .. }), "graceful close must not emit crash");
        }
    }

    #[tokio::test]
    async fn non_utf8_stdout_line_does_not_abort_reader_and_request_until_closed_succeeds()
    {
        let (tx, _rx) = mpsc::unbounded_channel();
        // Emit an invalid UTF-8 noise line followed by a valid JSON-RPC response for id 1.
        let script = r#"printf '\377\376non-utf8-noise\n'; read line; printf '{"jsonrpc":"2.0","id":1,"result":{"ok":true}}\n'"#;
        let proc = JsonRpcStdioProcess::spawn("/bin/sh", &["-c", script], "/tmp", "test-utf8", tx, |msg, pending, _| {
            if let (Some(id), None) = (msg.id, msg.method) {
                JsonRpcStdioProcess::resolve_rpc_id(pending, &id, msg.result, msg.error);
            }
        })
        .unwrap();
        let val = proc.request_until_closed("session/prompt", json!({})).await.expect("must survive non-utf8 stdout line");
        assert_eq!(val["ok"], true);
    }
}
