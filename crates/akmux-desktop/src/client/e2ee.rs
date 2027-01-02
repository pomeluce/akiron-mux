//! Direct-First with Relay Fallback `Noise_IK_25519_ChaChaPoly_SHA256` WebSocket Host adapter.

use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use akmux_protocol::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use super::rpc_core::RpcSessionCore;
use super::HostClient;

/// Configuration for connecting to a Remote Host over **Direct E2EE** with **Relay Fallback**
/// using `Noise_IK_25519_ChaChaPoly_SHA256` (`PLAN.md` Step 3.2.2–3.2.4).
#[derive(Clone)]
pub struct E2eeRemoteConnectConfig
{
    pub host_id: HostId,
    pub host_static_pubkey_b64url: String,
    pub direct_endpoints: Vec<String>,
    pub relay_url: Option<String>,
    pub device_id: String,
    pub device_name: String,
    pub local_static: StaticKeypair,
    pub pairing_token: Option<String>,
    pub direct_probe_timeout: Duration,
}

/// Full-duplex `Noise_IK` E2EE WebSocket adapter implementing **Direct-First with Relay Fallback**.
pub struct DirectOrRelayE2eeHostAdapter
{
    info: Mutex<HostInfo>,
    outbound_tx: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    core: RpcSessionCore,
    _shutdown_tx: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl DirectOrRelayE2eeHostAdapter
{
    /// Probes all `direct_endpoints` concurrently (Direct-First); if none succeed within
    /// `direct_probe_timeout`, seamlessly falls back to `relay_url/client/<host_id>` (Relay Fallback).
    pub fn connect(cfg: E2eeRemoteConnectConfig) -> Result<Self, RpcError>
    {
        let host_pub_bytes =
            decode_key32_b64url(&cfg.host_static_pubkey_b64url).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid host public key: {e}")))?;

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(TransportMode, u32, tokio::sync::mpsc::UnboundedSender<Vec<u8>>), RpcError>>(1);
        let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let core = RpcSessionCore::new();
        let sink = core.handle();
        let cfg_clone = cfg.clone();

        std::thread::Builder::new()
            .name("akmux-e2ee-client".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, format!("tokio runtime failed: {e}"))));
                        return;
                    }
                };
                rt.block_on(async move {
                    let started = Instant::now();
                    let connected = connect_direct_first_or_relay(&cfg_clone).await;
                    let (mut ws, transport_mode) = match connected {
                        Ok(pair) => pair,
                        Err(err) => {
                            let _ = ready_tx.send(Err(err));
                            return;
                        }
                    };

                    let hello = NoiseClientHelloPayload {
                        device_id: cfg_clone.device_id.clone(),
                        device_name: cfg_clone.device_name.clone(),
                        device_platform: format!("desktop-{}", std::env::consts::OS),
                        pairing_token: cfg_clone.pairing_token.clone(),
                    };
                    let hello_bytes = match serde_json::to_vec(&hello) {
                        Ok(b) => b,
                        Err(e) => {
                            let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, e.to_string())));
                            return;
                        }
                    };
                    let (initiator, msg1) = match NoiseIkInitiator::initiate(cfg_clone.local_static.clone(), *host_pub_bytes, &hello_bytes) {
                        Ok(pair) => pair,
                        Err(e) => {
                            let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, e.to_string())));
                            return;
                        }
                    };
                    if let Err(e) = ws.send(Message::Binary(msg1)).await {
                        let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, format!("send Noise msg1 failed: {e}"))));
                        return;
                    }
                    let msg2 = match tokio::time::timeout(Duration::from_secs(10), ws.next()).await {
                        Ok(Some(Ok(Message::Binary(b)))) => b,
                        other => {
                            let _ = ws.close(None).await;
                            let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Unauthorized, format!("Noise handshake aborted: {other:?}"))));
                            return;
                        }
                    };
                    let (transport, ack_bytes) = match initiator.complete(&msg2) {
                        Ok(pair) => pair,
                        Err(e) => {
                            let _ = ws.close(None).await;
                            let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Unauthorized, format!("Noise handshake failed: {e}"))));
                            return;
                        }
                    };
                    let ack: NoiseServerAckPayload = match serde_json::from_slice(&ack_bytes) {
                        Ok(a) => a,
                        Err(e) => {
                            let _ = ws.close(None).await;
                            let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, format!("invalid Noise ack: {e}"))));
                            return;
                        }
                    };
                    if !ack.accepted {
                        let _ = ws.close(None).await;
                        let _ = ready_tx.send(Err(RpcError::new(
                            RpcErrorCode::Unauthorized,
                            ack.reason.unwrap_or_else(|| "remote host rejected device".into()),
                        )));
                        return;
                    }
                    if ack.protocol_version != PROTOCOL_VERSION {
                        let _ = ws.close(None).await;
                        let _ = ready_tx.send(Err(RpcError::new(
                            RpcErrorCode::Unsupported,
                            format!("protocol version mismatch: remote v{}, local v{}", ack.protocol_version, PROTOCOL_VERSION),
                        )));
                        return;
                    }
                    if ack.host_id != cfg_clone.host_id {
                        let _ = ws.close(None).await;
                        let _ = ready_tx.send(Err(RpcError::new(
                            RpcErrorCode::Unauthorized,
                            format!("remote host_id mismatch: expected `{}`, got `{}`", cfg_clone.host_id, ack.host_id),
                        )));
                        return;
                    }

                    let rtt_ms = started.elapsed().as_millis() as u32;
                    let (mut send_cipher, mut recv_cipher, _, _) = transport.into_split();
                    let (mut ws_write, mut ws_read) = ws.split();
                    let (outbound_tx, mut outbound_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();

                    let _ = ready_tx.send(Ok((transport_mode, rtt_ms, outbound_tx)));

                    let writer = tokio::spawn(async move {
                        while let Some(frame_plain) = outbound_rx.recv().await {
                            let Ok(ct) = send_cipher.encrypt_frame(&frame_plain) else { break };
                            if ws_write.send(Message::Binary(ct)).await.is_err() {
                                break;
                            }
                        }
                        let _ = ws_write.send(Message::Close(None)).await;
                    });

                    loop {
                        tokio::select! {
                            _ = &mut shutdown_rx => break,
                            next = ws_read.next() => {
                                let msg = match next {
                                    Some(Ok(m)) => m,
                                    _ => break,
                                };
                                match msg {
                                    Message::Close(_) => break,
                                    Message::Binary(ct) => {
                                        let Ok(plain) = recv_cipher.decrypt_frame(&ct) else { break };
                                        let Ok((frame, _)) = BridgeFrame::decode(&plain) else { break };
                                        sink.dispatch_frame(frame.channel, frame.payload);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }

                    writer.abort();
                    sink.close_with_error(RpcError::new(RpcErrorCode::Internal, "E2EE connection closed"));
                });
            })
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to spawn E2EE client thread: {e}")))?;

        let (transport_mode, rtt_ms, outbound_tx) = match ready_rx.recv_timeout(Duration::from_secs(20)) {
            Ok(Ok(triple)) => triple,
            Ok(Err(err)) => {
                let _ = shutdown_tx.send(());
                return Err(err);
            }
            Err(_) => {
                let _ = shutdown_tx.send(());
                return Err(RpcError::new(RpcErrorCode::Timeout, "E2EE remote connection timed out"));
            }
        };

        let adapter = Self {
            info: Mutex::new(HostInfo {
                host_id: cfg.host_id.clone(),
                display_name: cfg.host_id.clone(),
                kind: HostKind::Remote,
                status: HostStatus::Online,
                transport: transport_mode,
                os: "linux".into(),
                arch: String::new(),
                home_dir: String::new(),
                general_root_dir: String::new(),
                daemon_version: String::new(),
                protocol_version: 0,
                distribution: None,
                latency_ms: Some(rtt_ms),
                status_reason: None,
                enabled_agents: Vec::new(),
                registered_agents: Vec::new(),
            }),
            outbound_tx,
            core,
            _shutdown_tx: Mutex::new(Some(shutdown_tx)),
        };

        if let Ok(RpcResponse::HostInfo(mut hi)) = adapter.call(RpcRequest::HostGetInfo) {
            hi.kind = HostKind::Remote;
            hi.transport = transport_mode;
            hi.latency_ms = Some(rtt_ms);
            if let Ok(mut g) = adapter.info.lock() {
                *g = *hi;
            }
        }
        Ok(adapter)
    }

    pub fn catch_up_events(&self, since_seq: u64) -> Result<(u64, Vec<RpcEventEnvelope>, bool), RpcError>
    {
        match self.call(RpcRequest::SubscribeEvents { since_seq })? {
            RpcResponse::EventSubscription {
                current_seq,
                missed_events,
                snapshot_required,
            } => Ok((current_seq, missed_events, snapshot_required)),
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected SubscribeEvents response")),
        }
    }
}

impl Drop for DirectOrRelayE2eeHostAdapter
{
    fn drop(&mut self)
    {
        self.core.mark_closed();
        if let Ok(mut g) = self._shutdown_tx.lock() {
            if let Some(tx) = g.take() {
                let _ = tx.send(());
            }
        }
    }
}

impl HostClient for DirectOrRelayE2eeHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.info.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        let (id, payload, rx) = self.core.begin_request(request, "E2EE connection is closed")?;
        let encoded_frame = BridgeFrame::control(payload).encode().map_err(|e| {
            self.core.cancel_pending(&id);
            RpcError::new(RpcErrorCode::Internal, e.to_string())
        })?;
        if self.outbound_tx.send(encoded_frame).is_err() {
            self.core.cancel_pending(&id);
            return Err(RpcError::new(RpcErrorCode::Internal, "E2EE outbound channel closed"));
        }

        match self.core.wait_response(&id, rx, "E2EE RPC timed out") {
            Ok(RpcResponse::HostInfo(mut info)) => {
                let canonical = self.host_info();
                info.host_id = canonical.host_id;
                info.kind = HostKind::Remote;
                info.transport = canonical.transport;
                if info.latency_ms.is_none() {
                    info.latency_ms = canonical.latency_ms;
                }
                Ok(RpcResponse::HostInfo(info))
            }
            Ok(RpcResponse::ProviderSnapshots(mut snaps)) => {
                let canonical_id = self.host_info().host_id;
                for snap in &mut snaps {
                    snap.host_id = canonical_id.clone();
                }
                Ok(RpcResponse::ProviderSnapshots(snaps))
            }
            other => other,
        }
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        let canonical_id = self.host_info().host_id;
        let mut events = self.core.drain_events();
        if !canonical_id.is_empty() {
            for env in &mut events {
                env.host_id = canonical_id.clone();
            }
        }
        events
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.core.take_latest_binary_frame()
    }
}

type WsStream = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect_direct_first_or_relay(cfg: &E2eeRemoteConnectConfig) -> Result<(WsStream, TransportMode), RpcError>
{
    let timeout = if cfg.direct_probe_timeout.is_zero() {
        Duration::from_millis(1500)
    } else {
        cfg.direct_probe_timeout
    };

    if !cfg.direct_endpoints.is_empty() {
        let mut set = tokio::task::JoinSet::new();
        for ep in &cfg.direct_endpoints {
            let url = if ep.starts_with("ws://") || ep.starts_with("wss://") {
                ep.clone()
            } else {
                format!("ws://{ep}")
            };
            set.spawn(async move { tokio::time::timeout(timeout, tokio_tungstenite::connect_async(&url)).await });
        }
        while let Some(res) = set.join_next().await {
            if let Ok(Ok(Ok((ws, _)))) = res {
                set.abort_all();
                return Ok((ws, TransportMode::DirectE2ee));
            }
        }
    }

    if let Some(relay) = cfg.relay_url.as_deref().filter(|s| !s.trim().is_empty()) {
        let base = relay.trim_end_matches('/');
        let relay_endpoint = format!("{base}/client/{}", cfg.host_id);
        let (ws, _) = tokio::time::timeout(Duration::from_secs(5), tokio_tungstenite::connect_async(&relay_endpoint))
            .await
            .map_err(|_| RpcError::new(RpcErrorCode::Timeout, "relay connect timed out"))?
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("relay connect failed: {e}")))?;
        return Ok((ws, TransportMode::E2eeRelay));
    }

    Err(RpcError::new(RpcErrorCode::Timeout, "all direct endpoints unreachable and no relay configured"))
}
