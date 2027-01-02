//! Zero-Knowledge Stateless E2EE Blind Relay & Opaque Push Bridge (`akmux-relay`).
//!
//! Security invariants:
//! - Holds ZERO private/decryption keys; routes strictly opaque binary Noise frames by `host_id`.
//! - Enforces `conn_id` slot ownership (rejects duplicate `/host/<id>` hijack attempts and prevents
//!   stale disconnect clobbering), bounded slot count, bounded WebSocket message size, and idle timeout.
//! - On rate-limit abuse, closes the offending socket cleanly rather than dropping individual encrypted
//!   frames (preserving Noise's strict monotonic nonce invariant).
//! - Serves HTTP `POST /push` accepting ONLY `{ device_push_token, ciphertext_blob }` (`deny_unknown_fields`)
//!   with zero plaintext business content.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex, Semaphore};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

const MAX_FRAMES_PER_SECOND: u32 = 240;
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_RELAY_SLOTS: usize = 2048;
const MAX_CONCURRENT_CONNS: usize = 4096;
const MAX_PUSH_BODY_BYTES: usize = 64 * 1024;
const PUSH_TOTAL_DEADLINE: Duration = Duration::from_secs(10);
const PEER_SEND_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictOpaquePushEnvelope
{
    device_push_token: String,
    ciphertext_blob: String,
}

#[derive(Clone)]
struct PeerEndpoint
{
    conn_id: u64,
    tx: mpsc::Sender<Message>,
}

struct HostSlot
{
    host: Option<PeerEndpoint>,
    client: Option<PeerEndpoint>,
    last_activity: Instant,
}

#[derive(Clone, Default)]
pub struct RelayHub
{
    next_conn_id: Arc<AtomicU64>,
    slots: Arc<StdMutex<HashMap<String, HostSlot>>>,
    forwarded_frames: Arc<AtomicU64>,
    forwarded_push_envelopes: Arc<Mutex<VecDeque<akmux_protocol::OpaquePushEnvelope>>>,
}

impl RelayHub
{
    pub fn new() -> Self
    {
        Self::default()
    }

    pub fn forwarded_frames(&self) -> u64
    {
        self.forwarded_frames.load(Ordering::SeqCst)
    }

    /// Stateless Push Bridge handler: validates the envelope contains ONLY `{ device_push_token, ciphertext_blob }`
    /// and forwards/queues it without ever seeing plaintext.
    pub async fn submit_opaque_push(&self, env: akmux_protocol::OpaquePushEnvelope) -> Result<(), String>
    {
        if env.device_push_token.trim().is_empty() || env.ciphertext_blob.trim().is_empty() {
            return Err("device_push_token and ciphertext_blob are required".into());
        }
        let mut q = self.forwarded_push_envelopes.lock().await;
        if q.len() >= 1000 {
            q.pop_front();
        }
        q.push_back(env);
        Ok(())
    }

    pub async fn drain_recorded_pushes(&self) -> Vec<akmux_protocol::OpaquePushEnvelope>
    {
        let mut q = self.forwarded_push_envelopes.lock().await;
        q.drain(..).collect()
    }

    pub async fn serve(self, bind_addr: SocketAddr) -> std::io::Result<(SocketAddr, tokio::task::JoinHandle<()>)>
    {
        let listener = TcpListener::bind(bind_addr).await?;
        let local_addr = listener.local_addr()?;
        let hub = self;
        let conn_limit = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNS));
        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let Ok(permit) = conn_limit.clone().try_acquire_owned() else {
                    drop(stream);
                    continue;
                };
                let h = hub.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = h.dispatch_connection(stream).await;
                });
            }
        });
        Ok((local_addr, handle))
    }

    async fn dispatch_connection(&self, stream: TcpStream) -> Result<(), String>
    {
        // Peek request line to distinguish plain HTTP `POST /push` from WebSocket upgrades.
        let mut peek = [0u8; 256];
        let n = tokio::time::timeout(Duration::from_secs(5), stream.peek(&mut peek))
            .await
            .map_err(|_| "initial request peek timeout".to_owned())?
            .map_err(|e| format!("peek error: {e}"))?;
        let head = String::from_utf8_lossy(&peek[..n]);
        if head.starts_with("POST /push ") {
            return self.handle_http_push(stream).await;
        }
        self.handle_websocket(stream).await
    }

    async fn handle_http_push(&self, mut stream: TcpStream) -> Result<(), String>
    {
        let deadline = tokio::time::Instant::now() + PUSH_TOTAL_DEADLINE;
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 2048];
        let header_end = loop {
            let n = tokio::time::timeout_at(deadline, stream.read(&mut chunk))
                .await
                .map_err(|_| "push read timeout".to_owned())?
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("eof reading push headers".into());
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if buf.len() > 16 * 1024 {
                let _ = write_http_text(&mut stream, 413, "headers too large").await;
                return Err("headers too large".into());
            }
        };

        let headers = String::from_utf8_lossy(&buf[..header_end]);
        let content_len = headers
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok()).flatten()
            })
            .unwrap_or(0);
        if content_len == 0 || content_len > MAX_PUSH_BODY_BYTES {
            let _ = write_http_text(&mut stream, 400, "invalid content-length").await;
            return Err("invalid push content-length".into());
        }

        while buf.len() < header_end + content_len {
            let n = tokio::time::timeout_at(deadline, stream.read(&mut chunk))
                .await
                .map_err(|_| "push body timeout".to_owned())?
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        if buf.len() < header_end + content_len {
            let _ = write_http_text(&mut stream, 400, "incomplete push request body").await;
            return Err("incomplete push body".into());
        }
        let body = &buf[header_end..header_end + content_len];
        match serde_json::from_slice::<StrictOpaquePushEnvelope>(body) {
            Ok(strict) => {
                let env = akmux_protocol::OpaquePushEnvelope {
                    device_push_token: strict.device_push_token,
                    ciphertext_blob: strict.ciphertext_blob,
                };
                match self.submit_opaque_push(env).await {
                    Ok(()) => {
                        let _ = write_http_json(&mut stream, 202, r#"{"accepted":true}"#).await;
                        Ok(())
                    }
                    Err(err) => {
                        let _ = write_http_text(&mut stream, 400, &err).await;
                        Err(err)
                    }
                }
            }
            Err(_) => {
                let _ = write_http_text(&mut stream, 400, "envelope must contain ONLY device_push_token and ciphertext_blob").await;
                Err("invalid push envelope".into())
            }
        }
    }

    #[allow(clippy::result_large_err)]
    async fn handle_websocket(&self, stream: TcpStream) -> Result<(), String>
    {
        let ws_cfg = WebSocketConfig {
            max_message_size: Some(akmux_protocol::MAX_FRAME_LEN + 4096),
            max_frame_size: Some(akmux_protocol::MAX_FRAME_LEN + 4096),
            ..Default::default()
        };
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, mut rx) = mpsc::channel::<Message>(128);

        // Register valid slot synchronously BEFORE HTTP 101 is sent so clients cannot race
        // slot publication after `connect_async` completes.
        enum Registration
        {
            Registered
            {
                is_host: bool,
                host_id: String,
            },
            RejectAndClose(String),
        }
        let mut registration: Option<Registration> = None;

        let ws = tokio_tungstenite::accept_hdr_async_with_config(
            stream,
            |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
                let route_path = req.uri().path().to_owned();
                let parts: Vec<&str> = route_path.trim_matches('/').split('/').collect();
                if parts.len() != 2 || !matches!(parts[0], "host" | "client") || parts[1].is_empty() {
                    let mut err_resp = ErrorResponse::new(Some(format!("invalid relay route `{route_path}`; expected /host/<id> or /client/<id>")));
                    *err_resp.status_mut() = StatusCode::BAD_REQUEST;
                    return Err(err_resp);
                }
                let is_host = parts[0] == "host";
                let host_id = parts[1].to_owned();
                let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                map.retain(|_, s| s.host.is_some() || s.client.is_some());
                if !is_host {
                    let Some(slot) = map.get_mut(&host_id).filter(|s| s.host.is_some()) else {
                        registration = Some(Registration::RejectAndClose(format!("host slot `{host_id}` is offline")));
                        return Ok(resp);
                    };
                    slot.last_activity = Instant::now();
                    if let Some(prev_client) = slot.client.take() {
                        let _ = prev_client.tx.try_send(Message::Close(None));
                    }
                    slot.client = Some(PeerEndpoint { conn_id, tx: tx.clone() });
                    registration = Some(Registration::Registered { is_host, host_id });
                    return Ok(resp);
                }
                if !map.contains_key(&host_id) && map.len() >= MAX_RELAY_SLOTS {
                    registration = Some(Registration::RejectAndClose("relay slot capacity exceeded".into()));
                    return Ok(resp);
                }
                let slot = map.entry(host_id.clone()).or_insert_with(|| HostSlot {
                    host: None,
                    client: None,
                    last_activity: Instant::now(),
                });
                if slot.host.is_some() {
                    registration = Some(Registration::RejectAndClose(format!("host slot `{host_id}` already occupied")));
                    return Ok(resp);
                }
                slot.last_activity = Instant::now();
                slot.host = Some(PeerEndpoint { conn_id, tx: tx.clone() });
                registration = Some(Registration::Registered { is_host, host_id });
                Ok(resp)
            },
            Some(ws_cfg),
        )
        .await;

        let ws = match ws {
            Ok(ws) => ws,
            Err(e) => {
                if let Some(Registration::Registered { is_host, host_id }) = registration {
                    self.unregister_slot(&host_id, is_host, conn_id);
                }
                return Err(format!("ws upgrade failed: {e}"));
            }
        };

        let (mut ws_write, mut ws_read) = ws.split();
        let (is_host, host_id) = match registration {
            Some(Registration::Registered { is_host, host_id }) => (is_host, host_id),
            Some(Registration::RejectAndClose(reason)) => {
                let _ = ws_write.send(Message::Close(None)).await;
                return Err(reason);
            }
            None => return Err("missing websocket route registration".into()),
        };

        let writer = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let is_close = msg.is_close();
                if ws_write.send(msg).await.is_err() || is_close {
                    break;
                }
            }
        });

        let mut window_start = Instant::now();
        let mut window_count = 0u32;
        let mut last_data_at = Instant::now();

        loop {
            let remaining_idle = IDLE_TIMEOUT.saturating_sub(last_data_at.elapsed());
            if remaining_idle.is_zero() {
                break;
            }
            let next_msg = tokio::time::timeout(remaining_idle, ws_read.next()).await;
            let msg = match next_msg {
                Ok(Some(Ok(m))) => m,
                _ => break,
            };

            if msg.is_close() {
                break;
            }

            // Count ALL inbound frames (including Ping/Pong control frames) against the rate limit (`D7`).
            if window_start.elapsed() >= Duration::from_secs(1) {
                window_start = Instant::now();
                window_count = 0;
            }
            window_count += 1;
            if window_count > MAX_FRAMES_PER_SECOND {
                let _ = tx.try_send(Message::Close(None));
                break;
            }

            if !msg.is_binary() && !msg.is_text() {
                continue;
            }
            last_data_at = Instant::now();

            // Forward opaque ciphertext frame directly to peer without inspecting bytes
            let peer_tx = {
                let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                map.get_mut(&host_id).and_then(|slot| {
                    slot.last_activity = Instant::now();
                    if is_host {
                        slot.client.as_ref().map(|p| p.tx.clone())
                    } else {
                        slot.host.as_ref().map(|p| p.tx.clone())
                    }
                })
            };
            if let Some(peer) = peer_tx {
                match tokio::time::timeout(PEER_SEND_TIMEOUT, peer.send(msg)).await {
                    Ok(Ok(())) => {
                        self.forwarded_frames.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => break,
                }
            } else {
                // Never silently drop encrypted Noise frames when the peer is absent;
                // close cleanly so the endpoint fails fast and reconnects cleanly.
                let _ = tx.try_send(Message::Close(None));
                break;
            }
        }

        writer.abort();
        self.unregister_slot(&host_id, is_host, conn_id);
        Ok(())
    }

    fn unregister_slot(&self, host_id: &str, is_host: bool, conn_id: u64)
    {
        // Clean up ONLY our own `conn_id` reference (never clobber a replacement connection!)
        // When a client disconnects, signal the host peer to close so `akmuxd` resets its Noise responder cleanly.
        let mut peer_to_reset: Option<mpsc::Sender<Message>> = None;
        {
            let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(slot) = map.get_mut(host_id) {
                if is_host {
                    if slot.host.as_ref().is_some_and(|p| p.conn_id == conn_id) {
                        slot.host = None;
                        peer_to_reset = slot.client.as_ref().map(|p| p.tx.clone());
                    }
                } else if slot.client.as_ref().is_some_and(|p| p.conn_id == conn_id) {
                    slot.client = None;
                    peer_to_reset = slot.host.as_ref().map(|p| p.tx.clone());
                }
                if slot.host.is_none() && slot.client.is_none() {
                    map.remove(host_id);
                }
            }
        }
        if let Some(peer) = peer_to_reset {
            let _ = peer.try_send(Message::Close(None));
        }
    }
}

async fn write_http_json(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()>
{
    write_http_response(stream, status, "application/json", body).await
}

async fn write_http_text(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()>
{
    write_http_response(stream, status, "text/plain; charset=utf-8", body).await
}

async fn write_http_response(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) -> std::io::Result<()>
{
    let reason = match status {
        202 => "Accepted",
        400 => "Bad Request",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await
}

#[cfg(test)]
mod tests;
