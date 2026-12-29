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

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

const MAX_FRAMES_PER_SECOND: u32 = 240;
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_RELAY_SLOTS: usize = 2048;
const MAX_PUSH_BODY_BYTES: usize = 64 * 1024;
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
    forwarded_push_envelopes: Arc<Mutex<Vec<akmux_protocol::OpaquePushEnvelope>>>,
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
            q.remove(0);
        }
        q.push(env);
        Ok(())
    }

    pub async fn drain_recorded_pushes(&self) -> Vec<akmux_protocol::OpaquePushEnvelope>
    {
        let mut q = self.forwarded_push_envelopes.lock().await;
        std::mem::take(&mut *q)
    }

    pub async fn serve(self, bind_addr: SocketAddr) -> std::io::Result<(SocketAddr, tokio::task::JoinHandle<()>)>
    {
        let listener = TcpListener::bind(bind_addr).await?;
        let local_addr = listener.local_addr()?;
        let hub = self;
        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let h = hub.clone();
                tokio::spawn(async move {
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
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 2048];
        let header_end = loop {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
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
                let _ = write_http_response(&mut stream, 413, "headers too large").await;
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
            let _ = write_http_response(&mut stream, 400, "invalid content-length").await;
            return Err("invalid push content-length".into());
        }

        while buf.len() < header_end + content_len {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
                .await
                .map_err(|_| "push body timeout".to_owned())?
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let body = &buf[header_end..(header_end + content_len).min(buf.len())];
        match serde_json::from_slice::<StrictOpaquePushEnvelope>(body) {
            Ok(strict) => {
                let env = akmux_protocol::OpaquePushEnvelope {
                    device_push_token: strict.device_push_token,
                    ciphertext_blob: strict.ciphertext_blob,
                };
                match self.submit_opaque_push(env).await {
                    Ok(()) => {
                        let _ = write_http_response(&mut stream, 202, r#"{"accepted":true}"#).await;
                        Ok(())
                    }
                    Err(err) => {
                        let _ = write_http_response(&mut stream, 400, &err).await;
                        Err(err)
                    }
                }
            }
            Err(_) => {
                let _ = write_http_response(&mut stream, 400, "envelope must contain ONLY device_push_token and ciphertext_blob").await;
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
            InvalidRoute(String),
        }
        let mut registration: Option<Registration> = None;

        let ws = tokio_tungstenite::accept_hdr_async_with_config(
            stream,
            |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
                let route_path = req.uri().path().to_owned();
                let parts: Vec<&str> = route_path.trim_matches('/').split('/').collect();
                if parts.len() != 2 || !matches!(parts[0], "host" | "client") || parts[1].is_empty() {
                    registration = Some(Registration::InvalidRoute(format!(
                        "invalid relay route `{route_path}`; expected /host/<id> or /client/<id>"
                    )));
                    return Ok(resp);
                }
                let is_host = parts[0] == "host";
                let host_id = parts[1].to_owned();
                let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                map.retain(|_, s| s.host.is_some() || s.client.is_some());
                if !map.contains_key(&host_id) && map.len() >= MAX_RELAY_SLOTS {
                    registration = Some(Registration::RejectAndClose("relay slot capacity exceeded".into()));
                    return Ok(resp);
                }
                let slot = map.entry(host_id.clone()).or_insert_with(|| HostSlot {
                    host: None,
                    client: None,
                    last_activity: Instant::now(),
                });
                if is_host && slot.host.is_some() {
                    registration = Some(Registration::RejectAndClose(format!("host slot `{host_id}` already occupied")));
                    return Ok(resp);
                }
                slot.last_activity = Instant::now();
                let ep = PeerEndpoint { conn_id, tx: tx.clone() };
                if is_host {
                    slot.host = Some(ep);
                } else {
                    if let Some(prev_client) = slot.client.take() {
                        let _ = prev_client.tx.try_send(Message::Close(None));
                    }
                    slot.client = Some(ep);
                }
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
            Some(Registration::InvalidRoute(reason)) => {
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

        loop {
            let next_msg = tokio::time::timeout(IDLE_TIMEOUT, ws_read.next()).await;
            let msg = match next_msg {
                Ok(Some(Ok(m))) => m,
                _ => break,
            };

            if msg.is_close() {
                break;
            }
            if !msg.is_binary() && !msg.is_text() {
                continue;
            }

            // Per-connection rate limit: close cleanly instead of dropping encrypted Noise frames!
            if window_start.elapsed() >= Duration::from_secs(1) {
                window_start = Instant::now();
                window_count = 0;
            }
            window_count += 1;
            if window_count > MAX_FRAMES_PER_SECOND {
                let _ = tx.try_send(Message::Close(None));
                break;
            }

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

async fn write_http_response(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()>
{
    let reason = match status {
        202 => "Accepted",
        400 => "Bad Request",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[tokio::test]
    async fn blind_relay_forwards_opaque_binary_frames_and_rejects_duplicate_host_hijack()
    {
        let hub = RelayHub::new();
        let (addr, server) = hub.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

        let (mut host_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/host/devbox-1")).await.unwrap();
        let (mut client_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/client/devbox-1")).await.unwrap();

        // Duplicate `/host/devbox-1` hijack attempt MUST be closed cleanly without disrupting active host!
        let (mut attacker_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/host/devbox-1")).await.unwrap();
        let attacker_closed = tokio::time::timeout(Duration::from_secs(2), attacker_ws.next())
            .await
            .map(|opt| matches!(opt, None | Some(Ok(Message::Close(_))) | Some(Err(_))))
            .unwrap_or(false);
        assert!(attacker_closed, "duplicate host slot registration must be rejected");

        // Active legitimate host & client remain connected and continue forwarding!
        let payload = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x42];
        client_ws.send(Message::Binary(payload.clone())).await.unwrap();
        let received = tokio::time::timeout(Duration::from_secs(5), host_ws.next())
            .await
            .expect("host_ws timed out")
            .unwrap()
            .unwrap();
        assert_eq!(received.into_data(), payload);

        let reply = vec![0xCA, 0xFE, 0xBA, 0xBE];
        host_ws.send(Message::Binary(reply.clone())).await.unwrap();
        let client_got = tokio::time::timeout(Duration::from_secs(5), client_ws.next())
            .await
            .expect("client_ws timed out")
            .unwrap()
            .unwrap();
        assert_eq!(client_got.into_data(), reply);
        assert_eq!(hub.forwarded_frames(), 2);

        server.abort();
    }

    #[tokio::test]
    async fn http_push_bridge_accepts_opaque_envelope_and_rejects_extra_plaintext_fields()
    {
        let hub = RelayHub::new();
        let (addr, server) = hub.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

        // Valid opaque push envelope -> 202 Accepted
        let body = r#"{"device_push_token":"apns-1","ciphertext_blob":"QUJDREVGRw"}"#;
        let mut s = TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "POST /push HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 202 Accepted"), "unexpected push response: {resp}");
        assert_eq!(hub.drain_recorded_pushes().await.len(), 1);

        // Plaintext leakage attempt with extra `title` field -> 400 Bad Request
        let bad_body = r#"{"device_push_token":"apns-1","ciphertext_blob":"QUJD","title":"LEAKED"}"#;
        let mut s2 = TcpStream::connect(addr).await.unwrap();
        let bad_req = format!(
            "POST /push HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_body}",
            bad_body.len()
        );
        s2.write_all(bad_req.as_bytes()).await.unwrap();
        let mut bad_resp = String::new();
        s2.read_to_string(&mut bad_resp).await.unwrap();
        assert!(bad_resp.starts_with("HTTP/1.1 400"), "extra plaintext field must be rejected: {bad_resp}");

        server.abort();
    }
}
