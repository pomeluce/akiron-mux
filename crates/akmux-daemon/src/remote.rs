//! Remote E2EE WebSocket transports (`Direct E2EE` listener & `E2EE Relay` outbound host connector)
//! plus the 3-priority outbound frame multiplexer (`PriorityFrameMux`).

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore};
use tokio_tungstenite::tungstenite::Message;

use crate::engine::{DaemonEngine, RpcCallerContext};

const MAX_NORMAL_EVENTS: usize = 512;
const MAX_LOW_BINARY_FRAMES: usize = 4;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_INFLIGHT_RPCS: usize = 32;

struct MuxQueues
{
    high_control: VecDeque<BridgeFrame>,
    normal_event: VecDeque<BridgeFrame>,
    low_binary: VecDeque<BridgeFrame>,
    closed: bool,
    dropped_low_frames: u64,
}

/// 3-priority outbound frame multiplexer (`PLAN.md` Step 3.2.5):
/// - `HighControl` (RPC responses, approvals, cancellations) ALWAYS preempts everything and is never dropped.
/// - `NormalEvent` (Timeline deltas, attention changes) preempts `LowBinary`.
/// - `LowBinary` (Browser screencast frames) is bounded to 4 frames (drop-oldest), guaranteeing
///   weak links shed stale video frames instead of starving control/approval messages.
#[derive(Clone)]
pub struct PriorityFrameMux
{
    inner: Arc<Mutex<MuxQueues>>,
    notify: Arc<Notify>,
}

impl Default for PriorityFrameMux
{
    fn default() -> Self
    {
        Self::new()
    }
}

impl PriorityFrameMux
{
    pub fn new() -> Self
    {
        Self {
            inner: Arc::new(Mutex::new(MuxQueues {
                high_control: VecDeque::new(),
                normal_event: VecDeque::new(),
                low_binary: VecDeque::new(),
                closed: false,
                dropped_low_frames: 0,
            })),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn push(&self, frame: BridgeFrame)
    {
        if let Ok(mut q) = self.inner.lock() {
            if q.closed {
                return;
            }
            match frame.channel {
                FrameChannel::HighControl => q.high_control.push_back(frame),
                FrameChannel::NormalEvent => {
                    if q.normal_event.len() >= MAX_NORMAL_EVENTS {
                        q.normal_event.pop_front();
                    }
                    q.normal_event.push_back(frame);
                }
                FrameChannel::LowBinary => {
                    if q.low_binary.len() >= MAX_LOW_BINARY_FRAMES {
                        q.low_binary.pop_front();
                        q.dropped_low_frames += 1;
                    }
                    q.low_binary.push_back(frame);
                }
            }
        }
        self.notify.notify_one();
    }

    pub fn close(&self)
    {
        if let Ok(mut q) = self.inner.lock() {
            q.closed = true;
        }
        self.notify.notify_waiters();
    }

    pub fn dropped_low_frames(&self) -> u64
    {
        self.inner.lock().map(|q| q.dropped_low_frames).unwrap_or(0)
    }

    /// Pops the highest-priority pending frame, waiting asynchronously until one arrives or mux closes.
    pub async fn pop(&self) -> Option<BridgeFrame>
    {
        loop {
            let notified = self.notify.notified();
            {
                let mut q = self.inner.lock().ok()?;
                if let Some(frame) = q.high_control.pop_front() {
                    return Some(frame);
                }
                if let Some(frame) = q.normal_event.pop_front() {
                    return Some(frame);
                }
                if let Some(frame) = q.low_binary.pop_front() {
                    return Some(frame);
                }
                if q.closed {
                    return None;
                }
            }
            notified.await;
        }
    }
}

/// Starts the Direct E2EE WebSocket listener (`Noise_IK_25519_ChaChaPoly_SHA256`) on `bind_addr`.
pub async fn serve_direct_e2ee(bind_addr: SocketAddr, engine: Arc<DaemonEngine>) -> std::io::Result<(SocketAddr, tokio::task::JoinHandle<()>)>
{
    let listener = TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { break };
            let eng = engine.clone();
            tokio::spawn(async move {
                if let Ok(Ok(ws)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, tokio_tungstenite::accept_async(stream)).await {
                    let _ = serve_e2ee_ws_session(ws, eng).await;
                }
            });
        }
    });
    Ok((local_addr, handle))
}

/// Connects `akmuxd` outbound to a stateless `akmux-relay` server (`/host/<host_id>`)
/// and serves Noise_IK E2EE sessions transparently through the blind relay.
pub fn spawn_relay_host_connector(relay_ws_url: String, engine: Arc<DaemonEngine>) -> tokio::task::JoinHandle<()>
{
    tokio::spawn(async move {
        let base = relay_ws_url.trim_end_matches('/');
        let endpoint = format!("{base}/host/{}", engine.host_info().host_id);
        loop {
            match tokio_tungstenite::connect_async(&endpoint).await {
                Ok((ws, _)) => {
                    // Outbound relay standby connections wait indefinitely for a client to send
                    // Noise msg1 instead of churning every HANDSHAKE_TIMEOUT seconds.
                    if serve_e2ee_ws_session_with_timeout(ws, engine.clone(), None).await.is_err() {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        }
    })
}

async fn read_noise_msg1<S>(ws_read: &mut futures_util::stream::SplitStream<tokio_tungstenite::WebSocketStream<S>>) -> Result<Vec<u8>, String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    loop {
        match ws_read.next().await {
            Some(Ok(Message::Binary(bytes))) => return Ok(bytes),
            Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
            _ => return Err("closed before Noise msg1".to_owned()),
        }
    }
}

/// Serves one full Noise_IK E2EE session over any WebSocket stream (Direct TCP/WS or Relay).
pub async fn serve_e2ee_ws_session<S>(ws: tokio_tungstenite::WebSocketStream<S>, engine: Arc<DaemonEngine>) -> Result<(), String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    serve_e2ee_ws_session_with_timeout(ws, engine, Some(HANDSHAKE_TIMEOUT)).await
}

async fn serve_e2ee_ws_session_with_timeout<S>(ws: tokio_tungstenite::WebSocketStream<S>, engine: Arc<DaemonEngine>, msg1_timeout: Option<Duration>) -> Result<(), String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut ws_write, mut ws_read) = ws.split();

    // 1. Read Noise_IK Message 1 (binary WebSocket frame); direct inbound connections enforce a
    // strict handshake timeout (anti-Slowloris), while outbound relay standby waits for a client.
    let msg1 = match msg1_timeout {
        Some(timeout) => tokio::time::timeout(timeout, read_noise_msg1(&mut ws_read))
            .await
            .map_err(|_| "Noise msg1 handshake timed out".to_owned())??,
        None => read_noise_msg1(&mut ws_read).await?,
    };

    let (responder, hello_bytes) = NoiseIkResponder::read_message1(engine.host_keypair().clone(), &msg1).map_err(|e| e.to_string())?;
    let hello: NoiseClientHelloPayload = serde_json::from_slice(&hello_bytes).map_err(|e| format!("invalid client hello: {e}"))?;
    let remote_pub_bytes = *responder.remote_static_pubkey();
    let remote_pub_b64 = responder.remote_static_pubkey_b64url();
    let now_dt = engine.clock.now_utc();
    let now_str = now_dt.to_rfc3339();

    // 2. Authorize device by static pubkey OR consume one-time 60s pairing token
    let auth_result: Result<String, String> = match engine.storage().find_device_by_pubkey(&remote_pub_b64) {
        Ok(Some(existing)) => {
            let _ = engine.storage().touch_device_last_seen(&existing.device_id, &now_str);
            Ok(existing.device_id)
        }
        Ok(None) => match hello.pairing_token.as_deref() {
            Some(tok) if !tok.trim().is_empty() => match engine.pairing().consume_token(tok, now_dt) {
                Ok(()) => {
                    let dev_id = if hello.device_id.trim().is_empty() {
                        format!("dev-{}", uuid::Uuid::new_v4())
                    } else {
                        hello.device_id.clone()
                    };
                    let push_key = derive_push_encryption_key(engine.host_keypair(), &remote_pub_bytes, &dev_id).map_err(|e| e.to_string())?;
                    let push_key_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(*push_key);
                    let dev_info = AuthorizedDeviceInfo {
                        device_id: dev_id.clone(),
                        device_name: if hello.device_name.trim().is_empty() {
                            "Remote Client".into()
                        } else {
                            hello.device_name.clone()
                        },
                        device_platform: if hello.device_platform.trim().is_empty() {
                            "unknown".into()
                        } else {
                            hello.device_platform.clone()
                        },
                        device_static_pubkey: remote_pub_b64.clone(),
                        paired_at: now_str.clone(),
                        last_seen_at: Some(now_str.clone()),
                        push_registered: false,
                    };
                    match engine.storage().register_authorized_device(&dev_info, Some(&push_key_b64)) {
                        Ok(()) => Ok(dev_id),
                        Err(e) => Err(e.to_string()),
                    }
                }
                Err(reason) => Err(reason),
            },
            _ => Err("device is not authorized; pairing required".into()),
        },
        Err(e) => Err(e.to_string()),
    };

    let (accepted, device_id, reject_reason) = match auth_result {
        Ok(did) => (true, Some(did), None),
        Err(reason) => (false, None, Some(reason)),
    };

    let ack = NoiseServerAckPayload {
        host_id: engine.host_info().host_id,
        protocol_version: PROTOCOL_VERSION,
        accepted,
        reason: reject_reason.clone(),
    };
    let ack_bytes = serde_json::to_vec(&ack).map_err(|e| e.to_string())?;
    let (transport, msg2) = responder.write_message2(&ack_bytes).map_err(|e| e.to_string())?;
    ws_write.send(Message::Binary(msg2)).await.map_err(|e| format!("failed to send Noise msg2: {e}"))?;

    if !accepted {
        let _ = ws_write.send(Message::Close(None)).await;
        return Err(reject_reason.unwrap_or_else(|| "unauthorized".into()));
    }
    let device_id = device_id.expect("accepted implies device_id");
    let (mut send_cipher, mut recv_cipher, _, _) = transport.into_split();

    // 3. Register active session so RevokeAuthorizedDevice immediately kicks it!
    let (session_reg_id, mut kick_rx) = engine.e2ee_sessions().register(&device_id);

    let mux = PriorityFrameMux::new();
    let mux_writer = mux.clone();
    let writer_task = tokio::spawn(async move {
        while let Some(frame) = mux_writer.pop().await {
            let Ok(plain) = frame.encode() else { continue };
            let Ok(ct) = send_cipher.encrypt_frame(&plain) else { break };
            if ws_write.send(Message::Binary(ct)).await.is_err() {
                break;
            }
        }
        let _ = ws_write.send(Message::Close(None)).await;
    });

    // Forward live daemon events on NormalEvent lane
    let mut event_rx = engine.events().subscribe();
    let mux_events = mux.clone();
    let event_task = tokio::spawn(async move {
        loop {
            match event_rx.recv().await {
                Ok(env) => match serde_json::to_vec(&env) {
                    Ok(payload) => mux_events.push(BridgeFrame::event(payload)),
                    Err(err) => eprintln!("akmuxd: failed to serialize RpcEventEnvelope: {err}"),
                },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    // Forward live Host Chromium screencast frames on LowBinary lane (bounded cap 4 drop-oldest)
    let mut frame_rx = engine.browser().subscribe_screencast();
    let mux_binary = mux.clone();
    let binary_task = tokio::spawn(async move {
        loop {
            match frame_rx.recv().await {
                Ok(bytes) => mux_binary.push(BridgeFrame::binary(bytes)),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    // 4. Concurrent bounded RPC dispatch loop so slow RPCs NEVER block CancelTurn,
    //    RespondApproval, or immediate RevokeAuthorizedDevice kicks!
    let rpc_sem = Arc::new(Semaphore::new(MAX_INFLIGHT_RPCS));
    let mut rpc_tasks = tokio::task::JoinSet::new();
    let caller = RpcCallerContext::RemoteDevice { device_id: device_id.clone() };

    loop {
        tokio::select! {
            _ = &mut kick_rx => {
                break;
            }
            next = ws_read.next() => {
                let msg = match next {
                    Some(Ok(m)) => m,
                    _ => break,
                };
                match msg {
                    Message::Close(_) => break,
                    Message::Binary(ct) => {
                        let Ok(plain) = recv_cipher.decrypt_frame(&ct) else {
                            // Tampered or replayed frame -> close connection immediately!
                            break;
                        };
                        let Ok((frame, _)) = BridgeFrame::decode(&plain) else {
                            break;
                        };
                        if frame.channel != FrameChannel::HighControl {
                            continue;
                        }
                        let permit = match rpc_sem.clone().acquire_owned().await {
                            Ok(p) => p,
                            Err(_) => break,
                        };
                        let eng = engine.clone();
                        let mux_tx = mux.clone();
                        let caller_ctx = caller.clone();
                        rpc_tasks.spawn(async move {
                            let _permit = permit;
                            let response_env = match serde_json::from_slice::<RpcRequestEnvelope>(&frame.payload) {
                                Ok(req_env) => match eng.handle_rpc_with_context(req_env.request, caller_ctx).await {
                                    Ok(result) => RpcResponseEnvelope {
                                        protocol_version: PROTOCOL_VERSION,
                                        id: req_env.id,
                                        result: Some(result),
                                        error: None,
                                    },
                                    Err(error) => RpcResponseEnvelope {
                                        protocol_version: PROTOCOL_VERSION,
                                        id: req_env.id,
                                        result: None,
                                        error: Some(error),
                                    },
                                },
                                Err(err) => RpcResponseEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    id: extract_rpc_id(&frame.payload),
                                    result: None,
                                    error: Some(RpcError::new(RpcErrorCode::InvalidRequest, err.to_string())),
                                },
                            };
                            match serde_json::to_vec(&response_env) {
                                Ok(resp_bytes) => mux_tx.push(BridgeFrame::control(resp_bytes)),
                                Err(err) => eprintln!("akmuxd: failed to serialize RpcResponseEnvelope: {err}"),
                            }
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    rpc_tasks.abort_all();
    engine.e2ee_sessions().unregister(&device_id, session_reg_id);
    event_task.abort();
    binary_task.abort();
    mux.close();
    let _ = tokio::time::timeout(Duration::from_millis(200), writer_task).await;
    Ok(())
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[tokio::test]
    async fn priority_frame_mux_never_starves_high_control_behind_low_binary_flood()
    {
        let mux = PriorityFrameMux::new();

        // Flood 100 LowBinary browser frames (simulating 10Mbps screencast saturation)
        for i in 0u8..100 {
            mux.push(BridgeFrame::binary(vec![i; 1024]));
        }
        // Only the 4 freshest LowBinary frames are retained; 96 stale frames shed
        assert_eq!(mux.dropped_low_frames(), 96);

        // Push one NormalEvent and one HighControl approval decision AFTER the flood
        mux.push(BridgeFrame::event(b"delta".to_vec()));
        mux.push(BridgeFrame::control(b"approve-now".to_vec()));

        // HighControl MUST dequeue first!
        let f1 = mux.pop().await.unwrap();
        assert_eq!(f1.channel, FrameChannel::HighControl);
        assert_eq!(f1.payload, b"approve-now");

        // NormalEvent MUST dequeue second!
        let f2 = mux.pop().await.unwrap();
        assert_eq!(f2.channel, FrameChannel::NormalEvent);
        assert_eq!(f2.payload, b"delta");

        // Remaining 4 LowBinary frames are the newest (96, 97, 98, 99)
        let f3 = mux.pop().await.unwrap();
        assert_eq!(f3.channel, FrameChannel::LowBinary);
        assert_eq!(f3.payload[0], 96);
    }
}
