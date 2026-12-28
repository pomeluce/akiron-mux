//! Async Chrome DevTools Protocol (CDP) WebSocket client and event listener.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use akmux_protocol::*;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

use super::state::BrowserSessionRuntime;
use super::types::{fallback_title_from_url, BrowserError, BrowserResult};
use crate::storage::now_rfc3339;

pub(super) struct CdpConnection
{
    tx: mpsc::UnboundedSender<(i64, Value, oneshot::Sender<BrowserResult<Value>>)>,
    next_id: AtomicI64,
    writer_task: JoinHandle<()>,
    reader_task: JoinHandle<()>,
}

impl Drop for CdpConnection
{
    fn drop(&mut self)
    {
        self.writer_task.abort();
        self.reader_task.abort();
    }
}

impl CdpConnection
{
    pub(super) async fn connect(ws_url: &str, state: Weak<Mutex<BrowserSessionRuntime>>, screencast_tx: tokio::sync::broadcast::Sender<Vec<u8>>) -> BrowserResult<Self>
    {
        let (ws_stream, _) = tokio_tungstenite::connect_async(ws_url)
            .await
            .map_err(|e| BrowserError::Cdp(format!("CDP WebSocket connect failed: {e}")))?;
        let (mut ws_write, mut ws_read) = ws_stream.split();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<(i64, Value, oneshot::Sender<BrowserResult<Value>>)>();
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<BrowserResult<Value>>>>> = Arc::new(Mutex::new(HashMap::new()));
        let (ack_tx, mut ack_rx) = mpsc::unbounded_channel::<Value>();

        let pending_writer = pending.clone();
        let writer_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some((id, msg, reply)) = cmd_rx.recv() => {
                        if let Ok(mut map) = pending_writer.lock() {
                            map.insert(id, reply);
                        }
                        if ws_write.send(Message::Text(msg.to_string())).await.is_err() {
                            if let Ok(mut map) = pending_writer.lock() {
                                if let Some(tx) = map.remove(&id) {
                                    let _ = tx.send(Err(BrowserError::Cdp("CDP write failed".into())));
                                }
                            }
                            break;
                        }
                    }
                    Some(ack) = ack_rx.recv() => {
                        if ws_write.send(Message::Text(ack.to_string())).await.is_err() {
                            break;
                        }
                    }
                    else => break,
                }
            }
        });

        let pending_reader = pending.clone();
        let ack_id = Arc::new(AtomicI64::new(1_000_000));
        let reader_task = tokio::spawn(async move {
            while let Some(Ok(msg)) = ws_read.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(val) = serde_json::from_str::<Value>(&text) else { continue };

                if let Some(id) = val.get("id").and_then(Value::as_i64) {
                    let tx = pending_reader.lock().ok().and_then(|mut map| map.remove(&id));
                    if let Some(tx) = tx {
                        if let Some(err) = val.get("error") {
                            let _ = tx.send(Err(BrowserError::Cdp(err.to_string())));
                        } else {
                            let _ = tx.send(Ok(val.get("result").cloned().unwrap_or(Value::Null)));
                        }
                    }
                    continue;
                }

                let Some(rt_arc) = state.upgrade() else { break };
                let method = val.get("method").and_then(Value::as_str).unwrap_or("");
                let params = val.get("params").cloned().unwrap_or(Value::Null);
                match method {
                    "Page.screencastFrame" => {
                        if let Some(data) = params.get("data").and_then(Value::as_str) {
                            if let Ok(mut st) = rt_arc.lock() {
                                st.latest_frame_base64 = Some(data.to_owned());
                                st.frame_count += 1;
                            }
                            if let Ok(raw_bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                                let _ = screencast_tx.send(raw_bytes);
                            }
                        }
                        if let Some(sid) = params.get("sessionId").and_then(Value::as_i64) {
                            let aid = ack_id.fetch_add(1, Ordering::SeqCst);
                            let _ = ack_tx.send(json!({
                                "id": aid,
                                "method": "Page.screencastFrameAck",
                                "params": { "sessionId": sid }
                            }));
                        }
                    }
                    "Runtime.consoleAPICalled" => {
                        let level = match params.get("type").and_then(Value::as_str).unwrap_or("log") {
                            "error" => BrowserConsoleLevel::Error,
                            "warning" | "warn" => BrowserConsoleLevel::Warning,
                            "info" => BrowserConsoleLevel::Info,
                            "debug" => BrowserConsoleLevel::Debug,
                            _ => BrowserConsoleLevel::Log,
                        };
                        let message = params
                            .get("args")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|a| a.get("value").and_then(Value::as_str).or_else(|| a.get("description").and_then(Value::as_str)))
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            })
                            .unwrap_or_default();
                        if !message.is_empty() {
                            if let Ok(mut st) = rt_arc.lock() {
                                st.push_console(BrowserConsoleEntry {
                                    level,
                                    message: akmux_config::core::redaction::redact_text(&message),
                                    timestamp: now_rfc3339(),
                                    source_url: None,
                                });
                            }
                        }
                    }
                    "Runtime.exceptionThrown" => {
                        let msg = params
                            .pointer("/exceptionDetails/exception/description")
                            .or_else(|| params.pointer("/exceptionDetails/text"))
                            .and_then(Value::as_str)
                            .unwrap_or("Uncaught exception");
                        if let Ok(mut st) = rt_arc.lock() {
                            st.push_console(BrowserConsoleEntry {
                                level: BrowserConsoleLevel::Error,
                                message: akmux_config::core::redaction::redact_text(msg),
                                timestamp: now_rfc3339(),
                                source_url: params.pointer("/exceptionDetails/url").and_then(Value::as_str).map(ToOwned::to_owned),
                            });
                        }
                    }
                    "Network.loadingFailed" => {
                        let canceled = params.get("canceled").and_then(Value::as_bool).unwrap_or(false);
                        let err_text = params.get("errorText").and_then(Value::as_str).unwrap_or("network error");
                        let blocked_reason = params.get("blockedReason").and_then(Value::as_str).unwrap_or("");
                        // Filter noisy canceled subresources, beacon aborts, and Chromium-internal cancellations (`#12`)
                        let benign = canceled
                            || err_text.contains("ERR_ABORTED")
                            || err_text.contains("ERR_BLOCKED_BY_CLIENT")
                            || err_text.contains("ERR_CACHE_MISS")
                            || blocked_reason == "inspector";
                        if !benign {
                            let res_type = params.get("type").and_then(Value::as_str).unwrap_or("resource");
                            let msg = format!("{res_type}: {}", akmux_config::core::redaction::redact_text(err_text));
                            if let Ok(mut st) = rt_arc.lock() {
                                st.push_network_error(msg);
                            }
                        }
                    }
                    "Page.frameNavigated" if params.pointer("/frame/parentId").is_none() => {
                        if let Some(url) = params.pointer("/frame/url").and_then(Value::as_str) {
                            if let Ok(mut st) = rt_arc.lock() {
                                let active_idx = st.info.tabs.iter().position(|t| t.active).unwrap_or(0);
                                if let Some(tab) = st.info.tabs.get_mut(active_idx) {
                                    tab.url = url.to_owned();
                                    if tab.title.is_empty() || tab.title == "Browser" || tab.title == "New Tab" {
                                        tab.title = fallback_title_from_url(url);
                                    }
                                }
                                st.record_history(url, None);
                            }
                        }
                    }
                    "Page.navigatedWithinDocument" => {
                        if let Some(url) = params.get("url").and_then(Value::as_str) {
                            if let Ok(mut st) = rt_arc.lock() {
                                let active_idx = st.info.tabs.iter().position(|t| t.active).unwrap_or(0);
                                if let Some(tab) = st.info.tabs.get_mut(active_idx) {
                                    tab.url = url.to_owned();
                                }
                                st.record_history(url, None);
                            }
                        }
                    }
                    "Page.loadEventFired" => {
                        if let Some(cdp_arc) = rt_arc.lock().ok().and_then(|st| st.cdp.clone()) {
                            let rt_weak = Arc::downgrade(&rt_arc);
                            tokio::spawn(async move {
                                if let Ok(res) = cdp_arc.call("Runtime.evaluate", json!({ "expression": "document.title", "returnByValue": true })).await {
                                    if let Some(title) = res.pointer("/result/value").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                                        if let Some(rt) = rt_weak.upgrade() {
                                            if let Ok(mut st) = rt.lock() {
                                                let active_idx = st.info.tabs.iter().position(|t| t.active).unwrap_or(0);
                                                let mut active_url = String::new();
                                                if let Some(tab) = st.info.tabs.get_mut(active_idx) {
                                                    tab.title = title.to_owned();
                                                    active_url = tab.url.clone();
                                                }
                                                if !active_url.is_empty() {
                                                    st.record_history(&active_url, Some(title));
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                        }
                    }
                    _ => {}
                }
            }

            if let Ok(mut map) = pending_reader.lock() {
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(BrowserError::Cdp("CDP WebSocket closed".into())));
                }
            }
        });

        Ok(Self {
            tx: cmd_tx,
            next_id: AtomicI64::new(1),
            writer_task,
            reader_task,
        })
    }

    pub(super) async fn call(&self, method: &str, params: Value) -> BrowserResult<Value>
    {
        self.call_with_timeout(method, params, Duration::from_secs(10)).await
    }

    pub(super) async fn call_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> BrowserResult<Value>
    {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let msg = json!({ "id": id, "method": method, "params": params });
        self.tx.send((id, msg, tx)).map_err(|_| BrowserError::Cdp("CDP channel closed".into()))?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| BrowserError::Cdp(format!("CDP `{method}` timed out")))?
            .map_err(|_| BrowserError::Cdp("CDP response dropped".into()))?
    }
}
