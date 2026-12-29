//! Full-duplex overlapped Windows Named Pipe `LocalIpcHostAdapter` for connecting Desktop to `akmuxd.exe`.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

use super::{spawn_local_daemon_detached, take_pending_sender, HostClient, PendingMap, MAX_BUFFERED_EVENTS, RPC_TIMEOUT};

pub struct LocalIpcHostAdapter
{
    outbound_tx: tokio::sync::mpsc::UnboundedSender<BridgeFrame>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    pending: Arc<Mutex<PendingMap>>,
    events: Arc<Mutex<VecDeque<RpcEventEnvelope>>>,
    latest_binary: Arc<Mutex<Option<Vec<u8>>>>,
    next_id: AtomicI64,
    closed: Arc<AtomicBool>,
    info: Mutex<HostInfo>,
    spawned_by_desktop: bool,
}

impl Drop for LocalIpcHostAdapter
{
    fn drop(&mut self)
    {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl LocalIpcHostAdapter
{
    pub fn connect(pipe_path: &Path) -> Result<Self, RpcError>
    {
        let pipe_name = pipe_path.to_string_lossy().into_owned();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), RpcError>>(1);
        let (outbound_tx, mut outbound_rx) = tokio::sync::mpsc::unbounded_channel::<BridgeFrame>();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        let events: Arc<Mutex<VecDeque<RpcEventEnvelope>>> = Arc::new(Mutex::new(VecDeque::new()));
        let latest_binary: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let closed = Arc::new(AtomicBool::new(false));

        let pending_bg = pending.clone();
        let events_bg = events.clone();
        let binary_bg = latest_binary.clone();
        let closed_bg = closed.clone();

        std::thread::Builder::new()
            .name("akmux-win-ipc".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, format!("IPC runtime failed: {err}"))));
                        return;
                    }
                };
                rt.block_on(async move {
                    let mut attempts = 0u32;
                    let client = loop {
                        match ClientOptions::new().open(&pipe_name) {
                            Ok(client) => break client,
                            Err(err) if err.raw_os_error() == Some(231) && attempts < 40 => {
                                attempts += 1;
                                tokio::time::sleep(Duration::from_millis(25)).await;
                            }
                            Err(err) => {
                                let _ = ready_tx.send(Err(RpcError::new(RpcErrorCode::Internal, format!("cannot connect to akmuxd named pipe: {err}"))));
                                return;
                            }
                        }
                    };
                    let _ = ready_tx.send(Ok(()));

                    let (mut reader, mut writer) = tokio::io::split(client);
                    let write_task = tokio::spawn(async move {
                        while let Some(frame) = outbound_rx.recv().await {
                            let Ok(encoded) = frame.encode() else {
                                break;
                            };
                            if writer.write_all(&encoded).await.is_err() || writer.flush().await.is_err() {
                                break;
                            }
                        }
                    });

                    let read_loop = async {
                        loop {
                            let mut header = [0u8; 8];
                            if let Err(err) = reader.read_exact(&mut header).await {
                                return RpcError::new(RpcErrorCode::Internal, format!("IPC read header failed: {err}"));
                            }
                            let (channel, _flags, len) = match BridgeFrame::decode_header(header) {
                                Ok(v) => v,
                                Err(err) => return RpcError::new(RpcErrorCode::Internal, err.to_string()),
                            };
                            let mut payload = vec![0u8; len];
                            if let Err(err) = reader.read_exact(&mut payload).await {
                                return RpcError::new(RpcErrorCode::Internal, format!("IPC read payload failed: {err}"));
                            }
                            match channel {
                                FrameChannel::NormalEvent => {
                                    if let Ok(ev) = serde_json::from_slice::<RpcEventEnvelope>(&payload) {
                                        if let Ok(mut q) = events_bg.lock() {
                                            if q.len() >= MAX_BUFFERED_EVENTS {
                                                q.pop_front();
                                            }
                                            q.push_back(ev);
                                        }
                                    }
                                }
                                FrameChannel::HighControl => {
                                    if let Ok(resp) = serde_json::from_slice::<RpcResponseEnvelope>(&payload) {
                                        let sender = pending_bg.lock().ok().and_then(|mut map| take_pending_sender(&mut map, &resp));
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
                                    if let Ok(mut slot) = binary_bg.lock() {
                                        *slot = Some(payload);
                                    }
                                }
                            }
                        }
                    };

                    let close_err = tokio::select! {
                        err = read_loop => err,
                        _ = shutdown_rx => RpcError::new(RpcErrorCode::Internal, "host connection closed"),
                    };
                    closed_bg.store(true, Ordering::SeqCst);
                    write_task.abort();
                    if let Ok(mut map) = pending_bg.lock() {
                        for (_, tx) in map.drain() {
                            let _ = tx.send(Err(close_err.clone()));
                        }
                    }
                });
            })
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to spawn IPC thread: {e}")))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(err),
            Err(_) => return Err(RpcError::new(RpcErrorCode::Timeout, "timed out opening akmuxd named pipe")),
        }

        let placeholder = HostInfo {
            host_id: "local".into(),
            display_name: "Local".into(),
            kind: HostKind::Local,
            status: HostStatus::Connecting,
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
        };

        let adapter = Self {
            outbound_tx,
            shutdown_tx: Some(shutdown_tx),
            pending,
            events,
            latest_binary,
            next_id: AtomicI64::new(1),
            closed,
            info: Mutex::new(placeholder),
            spawned_by_desktop: false,
        };

        let info = match adapter.call(RpcRequest::HostGetInfo)? {
            RpcResponse::HostInfo(info) => *info,
            other => {
                return Err(RpcError::new(RpcErrorCode::Internal, format!("unexpected HostGetInfo response: {other:?}")));
            }
        };
        if let Ok(mut guard) = adapter.info.lock() {
            *guard = info;
        }
        Ok(adapter)
    }

    pub fn connect_or_spawn(pipe_path: PathBuf) -> Result<Self, RpcError>
    {
        if let Ok(adapter) = Self::connect(&pipe_path) {
            let remote_proto = adapter.host_info().protocol_version;
            if remote_proto >= PROTOCOL_VERSION {
                return Ok(adapter);
            }
            let shutdown_accepted = adapter.call(RpcRequest::DaemonShutdown).is_ok();
            drop(adapter);
            if shutdown_accepted {
                for _ in 0..30 {
                    std::thread::sleep(Duration::from_millis(50));
                    if Self::connect(&pipe_path).is_err() {
                        break;
                    }
                }
                let _ = spawn_local_daemon_detached(&pipe_path);
                for _ in 0..60 {
                    std::thread::sleep(Duration::from_millis(50));
                    if let Ok(mut fresh) = Self::connect(&pipe_path) {
                        if fresh.host_info().protocol_version == PROTOCOL_VERSION {
                            fresh.spawned_by_desktop = true;
                            return Ok(fresh);
                        }
                    }
                }
            }
            if let Ok(fallback) = Self::connect(&pipe_path) {
                return Ok(fallback);
            }
        }
        if let Err(spawn_err) = spawn_local_daemon_detached(&pipe_path) {
            return match Self::connect(&pipe_path) {
                Ok(adapter) => Ok(adapter),
                Err(_) => Err(spawn_err),
            };
        }
        let mut last_err = RpcError::new(RpcErrorCode::Internal, "failed to connect to local akmuxd");
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(50));
            match Self::connect(&pipe_path) {
                Ok(mut adapter) => {
                    adapter.spawned_by_desktop = true;
                    return Ok(adapter);
                }
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }
}

impl HostClient for LocalIpcHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.info.lock().map(|g| g.clone()).unwrap_or_else(|_| HostInfo {
            host_id: "local".into(),
            display_name: "Local".into(),
            kind: HostKind::Local,
            status: HostStatus::Offline,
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
        })
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        if self.closed.load(Ordering::SeqCst) {
            return Err(RpcError::new(RpcErrorCode::Internal, "host connection is closed"));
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
                return Err(RpcError::new(RpcErrorCode::Internal, "host connection is closed"));
            }
            map.insert(id.clone(), tx);
        }

        if self.outbound_tx.send(BridgeFrame::control(payload)).is_err() {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(RpcError::new(RpcErrorCode::Internal, "IPC writer channel closed"));
        }

        match rx.recv_timeout(RPC_TIMEOUT) {
            Ok(outcome) => outcome,
            Err(_) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                Err(RpcError::new(RpcErrorCode::Timeout, "RPC request timed out"))
            }
        }
    }

    fn managed_local_daemon(&self) -> bool
    {
        self.spawned_by_desktop
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.events.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.latest_binary.lock().ok().and_then(|mut slot| slot.take())
    }
}
