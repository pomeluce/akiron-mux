//! Shared deep RPC session core (`A2`) deduplicating pending request correlation,
//! bounded event ring buffering, binary screencast slot storage, and local daemon
//! connect-or-spawn lifecycle across Unix IPC, Windows Named Pipes, Stdio, and E2EE.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;

use super::{spawn_local_daemon_detached, take_pending_sender, HostClient, PendingMap, MAX_BUFFERED_EVENTS, RPC_TIMEOUT};

pub(super) type PreparedRpcCall = (RpcId, Vec<u8>, mpsc::Receiver<Result<RpcResponse, RpcError>>);

pub(super) struct RpcSessionCore
{
    pending: Arc<Mutex<PendingMap>>,
    events: Arc<Mutex<VecDeque<RpcEventEnvelope>>>,
    latest_binary: Arc<Mutex<Option<Vec<u8>>>>,
    next_id: AtomicI64,
    closed: Arc<AtomicBool>,
}

impl RpcSessionCore
{
    pub(super) fn new() -> Self
    {
        Self {
            pending: Arc::new(Mutex::new(HashMap::new())),
            events: Arc::new(Mutex::new(VecDeque::new())),
            latest_binary: Arc::new(Mutex::new(None)),
            next_id: AtomicI64::new(1),
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn handle(&self) -> RpcSessionSink
    {
        RpcSessionSink {
            pending: self.pending.clone(),
            events: self.events.clone(),
            latest_binary: self.latest_binary.clone(),
            closed: self.closed.clone(),
        }
    }

    pub(super) fn mark_closed(&self)
    {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Allocates a request ID, serializes `RpcRequestEnvelope`, and registers the waiter
    /// before the caller writes the encoded frame onto its transport.
    pub(super) fn begin_request(&self, request: RpcRequest, closed_msg: &str) -> Result<PreparedRpcCall, RpcError>
    {
        if self.closed.load(Ordering::SeqCst) {
            return Err(RpcError::new(RpcErrorCode::Internal, closed_msg));
        }
        let id = RpcId::Number(self.next_id.fetch_add(1, Ordering::SeqCst));
        let env = RpcRequestEnvelope {
            protocol_version: PROTOCOL_VERSION,
            id: id.clone(),
            request,
        };
        let payload = serde_json::to_vec(&env).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut map = self.pending.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "pending lock poisoned"))?;
            if self.closed.load(Ordering::SeqCst) {
                return Err(RpcError::new(RpcErrorCode::Internal, closed_msg));
            }
            map.insert(id.clone(), tx);
        }
        Ok((id, payload, rx))
    }

    pub(super) fn cancel_pending(&self, id: &RpcId)
    {
        if let Ok(mut map) = self.pending.lock() {
            map.remove(id);
        }
    }

    pub(super) fn wait_response(&self, id: &RpcId, rx: mpsc::Receiver<Result<RpcResponse, RpcError>>, timeout_msg: &str) -> Result<RpcResponse, RpcError>
    {
        match rx.recv_timeout(RPC_TIMEOUT) {
            Ok(outcome) => outcome,
            Err(_) => {
                self.cancel_pending(id);
                Err(RpcError::new(RpcErrorCode::Timeout, timeout_msg))
            }
        }
    }

    pub(super) fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.events.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }

    pub(super) fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.latest_binary.lock().ok().and_then(|mut slot| slot.take())
    }
}

/// Thread-safe inbound frame dispatcher held by transport reader tasks.
#[derive(Clone)]
pub(super) struct RpcSessionSink
{
    pending: Arc<Mutex<PendingMap>>,
    events: Arc<Mutex<VecDeque<RpcEventEnvelope>>>,
    latest_binary: Arc<Mutex<Option<Vec<u8>>>>,
    closed: Arc<AtomicBool>,
}

impl RpcSessionSink
{
    pub(super) fn dispatch_frame(&self, channel: FrameChannel, payload: Vec<u8>)
    {
        match channel {
            FrameChannel::NormalEvent => {
                if let Ok(ev) = serde_json::from_slice::<RpcEventEnvelope>(&payload) {
                    if let Ok(mut q) = self.events.lock() {
                        if q.len() >= MAX_BUFFERED_EVENTS {
                            q.pop_front();
                        }
                        q.push_back(ev);
                    }
                }
            }
            FrameChannel::HighControl => {
                if let Ok(resp) = serde_json::from_slice::<RpcResponseEnvelope>(&payload) {
                    let sender = self.pending.lock().ok().and_then(|mut map| take_pending_sender(&mut map, &resp));
                    if let Some(tx) = sender {
                        let outcome = match (resp.result, resp.error) {
                            (_, Some(err)) => Err(err),
                            (Some(res), None) => Ok(res),
                            (None, None) => Err(RpcError::new(RpcErrorCode::Internal, "empty RPC response")),
                        };
                        let _ = tx.send(outcome);
                    }
                }
            }
            FrameChannel::LowBinary => {
                if let Ok(mut slot) = self.latest_binary.lock() {
                    *slot = Some(payload);
                }
            }
        }
    }

    pub(super) fn close_with_error(&self, err: RpcError)
    {
        self.closed.store(true, Ordering::SeqCst);
        if let Ok(mut map) = self.pending.lock() {
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(err.clone()));
            }
        }
    }
}

pub(super) fn offline_local_host_info(status: HostStatus) -> HostInfo
{
    HostInfo {
        host_id: "local".into(),
        display_name: "Local".into(),
        kind: HostKind::Local,
        status,
        transport: TransportMode::LocalIpc,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        home_dir: String::new(),
        general_root_dir: String::new(),
        daemon_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        distribution: None,
        latency_ms: None,
        status_reason: None,
        enabled_agents: Vec::new(),
        registered_agents: Vec::new(),
    }
}

/// Shared local-daemon attach / version-upgrade / detached-spawn helper across Unix & Windows (`A2`).
pub(super) fn connect_or_spawn_local<T, FConnect, FMark>(endpoint_path: &Path, connect: FConnect, mark_spawned: FMark, max_retries: usize) -> Result<T, RpcError>
where
    T: HostClient,
    FConnect: Fn(&Path) -> Result<T, RpcError>,
    FMark: Fn(&mut T),
{
    if let Ok(adapter) = connect(endpoint_path) {
        if adapter.host_info().protocol_version >= PROTOCOL_VERSION {
            return Ok(adapter);
        }
        let shutdown_accepted = adapter.call(RpcRequest::DaemonShutdown).is_ok();
        drop(adapter);
        if shutdown_accepted {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(50));
                if connect(endpoint_path).is_err() {
                    break;
                }
            }
            let _ = spawn_local_daemon_detached(endpoint_path);
            for _ in 0..max_retries {
                std::thread::sleep(Duration::from_millis(50));
                if let Ok(mut fresh) = connect(endpoint_path) {
                    if fresh.host_info().protocol_version == PROTOCOL_VERSION {
                        mark_spawned(&mut fresh);
                        return Ok(fresh);
                    }
                }
            }
        }
        if let Ok(fallback) = connect(endpoint_path) {
            return Ok(fallback);
        }
    }
    if let Err(spawn_err) = spawn_local_daemon_detached(endpoint_path) {
        return match connect(endpoint_path) {
            Ok(adapter) => Ok(adapter),
            Err(_) => Err(spawn_err),
        };
    }
    let mut last_err = RpcError::new(RpcErrorCode::Internal, "failed to connect to local akmuxd");
    for _ in 0..max_retries {
        std::thread::sleep(Duration::from_millis(50));
        match connect(endpoint_path) {
            Ok(mut adapter) => {
                mark_spawned(&mut adapter);
                return Ok(adapter);
            }
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}
