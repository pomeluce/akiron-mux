//! Persistent full-duplex framed RPC adapters for Local IPC, WSL stdio bridge, and SSH tunnels.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
#[cfg(unix)]
use std::time::Duration;
use std::time::Instant;

use akmux_protocol::*;

#[cfg(unix)]
use super::spawn_local_daemon_detached;
use super::{read_frame_sync, take_pending_sender, write_frame_sync, HostClient, PendingMap, MAX_BUFFERED_EVENTS, RPC_TIMEOUT};

/// Deep persistent full-duplex RPC + Event connection shared across Local IPC
/// and stdio-bridged (WSL/SSH) transports.
pub(super) struct FramedRpcConnection<W: Write + Send + 'static>
{
    writer: Mutex<W>,
    pending: Arc<Mutex<PendingMap>>,
    events: Arc<Mutex<VecDeque<RpcEventEnvelope>>>,
    latest_binary: Arc<Mutex<Option<Vec<u8>>>>,
    next_id: AtomicI64,
    closed: Arc<AtomicBool>,
}

impl<W: Write + Send + 'static> FramedRpcConnection<W>
{
    pub(super) fn new<R: Read + Send + 'static>(mut reader: R, writer: W) -> Self
    {
        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        let events: Arc<Mutex<VecDeque<RpcEventEnvelope>>> = Arc::new(Mutex::new(VecDeque::new()));
        let latest_binary: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let closed = Arc::new(AtomicBool::new(false));

        let pending_bg = pending.clone();
        let events_bg = events.clone();
        let binary_bg = latest_binary.clone();
        let closed_bg = closed.clone();

        let _ = std::thread::Builder::new().name("akmux-rpc-reader".into()).spawn(move || loop {
            let frame = match read_frame_sync(&mut reader) {
                Ok(frame) => frame,
                Err(err) => {
                    closed_bg.store(true, Ordering::SeqCst);
                    if let Ok(mut map) = pending_bg.lock() {
                        for (_, tx) in map.drain() {
                            let _ = tx.send(Err(err.clone()));
                        }
                    }
                    break;
                }
            };
            match frame.channel {
                FrameChannel::NormalEvent => {
                    if let Ok(ev) = serde_json::from_slice::<RpcEventEnvelope>(&frame.payload) {
                        if let Ok(mut q) = events_bg.lock() {
                            if q.len() >= MAX_BUFFERED_EVENTS {
                                q.pop_front();
                            }
                            q.push_back(ev);
                        }
                    }
                }
                FrameChannel::HighControl => {
                    if let Ok(resp) = serde_json::from_slice::<RpcResponseEnvelope>(&frame.payload) {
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
                        *slot = Some(frame.payload);
                    }
                }
            }
        });

        Self {
            writer: Mutex::new(writer),
            pending,
            events,
            latest_binary,
            next_id: AtomicI64::new(1),
            closed,
        }
    }

    pub(super) fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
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

        let write_res = {
            let mut writer = self.writer.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "writer lock poisoned"))?;
            write_frame_sync(&mut *writer, &BridgeFrame::control(payload))
        };
        if let Err(err) = write_res {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(err);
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

    pub(super) fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.events.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }

    pub(super) fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.latest_binary.lock().ok().and_then(|mut slot| slot.take())
    }
}

#[cfg(unix)]
pub struct LocalIpcHostAdapter
{
    conn: FramedRpcConnection<std::os::unix::net::UnixStream>,
    info: Mutex<HostInfo>,
    spawned_by_desktop: bool,
}

#[cfg(unix)]
impl Drop for LocalIpcHostAdapter
{
    fn drop(&mut self)
    {
        if let Ok(stream) = self.conn.writer.lock() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

#[cfg(unix)]
impl LocalIpcHostAdapter
{
    pub fn connect(socket_path: &Path) -> Result<Self, RpcError>
    {
        use std::os::unix::net::UnixStream;
        let writer = UnixStream::connect(socket_path).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("cannot connect to akmuxd IPC: {e}")))?;
        let reader = writer
            .try_clone()
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("cannot clone IPC socket: {e}")))?;
        let conn = FramedRpcConnection::new(reader, writer);
        let info = match conn.call(RpcRequest::HostGetInfo)? {
            RpcResponse::HostInfo(info) => *info,
            other => {
                return Err(RpcError::new(RpcErrorCode::Internal, format!("unexpected HostGetInfo response: {other:?}")));
            }
        };
        Ok(Self {
            conn,
            info: Mutex::new(info),
            spawned_by_desktop: false,
        })
    }

    pub fn connect_or_spawn(socket_path: PathBuf) -> Result<Self, RpcError>
    {
        if let Ok(adapter) = Self::connect(&socket_path) {
            let remote_proto = adapter.host_info().protocol_version;
            if remote_proto >= PROTOCOL_VERSION {
                // Attached to an existing compatible daemon (e.g. systemd / manual `akmuxd serve`);
                // Desktop does not own its lifecycle (`P0-3`).
                return Ok(adapter);
            }
            // Local daemon is running an older protocol version: request graceful shutdown and respawn
            // the matching sibling `akmuxd` binary so newer RPCs never fail with deserialization errors (`#27`, `#28`).
            let shutdown_accepted = adapter.call(RpcRequest::DaemonShutdown).is_ok();
            drop(adapter);
            if shutdown_accepted {
                for _ in 0..30 {
                    std::thread::sleep(Duration::from_millis(50));
                    if Self::connect(&socket_path).is_err() {
                        break;
                    }
                }
                let _ = spawn_local_daemon_detached(&socket_path);
                for _ in 0..40 {
                    std::thread::sleep(Duration::from_millis(50));
                    if let Ok(mut fresh) = Self::connect(&socket_path) {
                        if fresh.host_info().protocol_version == PROTOCOL_VERSION {
                            fresh.spawned_by_desktop = true;
                            return Ok(fresh);
                        }
                    }
                }
            }
            // Legacy pre-v2 daemon refused DaemonShutdown — reconnect so user still gets a working session + clear warning.
            if let Ok(fallback) = Self::connect(&socket_path) {
                return Ok(fallback);
            }
        }
        let _ = spawn_local_daemon_detached(&socket_path);
        let mut last_err = RpcError::new(RpcErrorCode::Internal, "failed to connect to local akmuxd");
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            match Self::connect(&socket_path) {
                Ok(mut adapter) => {
                    adapter.spawned_by_desktop = true;
                    return Ok(adapter);
                }
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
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

#[cfg(unix)]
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
        self.conn.call(request)
    }

    fn managed_local_daemon(&self) -> bool
    {
        self.spawned_by_desktop
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.conn.drain_events()
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.conn.take_latest_binary_frame()
    }
}

/// Stdio-bridged Host adapter used for **WSL Hosts** (`wsl.exe -d <distro> --exec akmuxd bridge-stdio`)
/// and **SSH Tunnels** (`ssh <host> akmuxd bridge-stdio`).
pub struct StdioBridgeHostAdapter
{
    info: HostInfo,
    conn: FramedRpcConnection<std::process::ChildStdin>,
    child: Mutex<Option<Child>>,
}

impl StdioBridgeHostAdapter
{
    pub fn spawn(program: &str, args: &[String], mut info: HostInfo) -> Result<Self, RpcError>
    {
        let mut cmd = Command::new(program);
        super::configure_background_command(&mut cmd);
        let mut child = cmd
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to launch {program}: {e}")))?;

        let mut stdout = child.stdout.take().ok_or_else(|| RpcError::new(RpcErrorCode::Internal, "missing bridge stdout"))?;
        let stdin = child.stdin.take().ok_or_else(|| RpcError::new(RpcErrorCode::Internal, "missing bridge stdin"))?;
        let stderr_buf: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        let mut stderr_join = child.stderr.take().map(|mut stderr_pipe| {
            let buf_bg = stderr_buf.clone();
            std::thread::Builder::new().name("akmux-bridge-stderr".into()).spawn(move || {
                let mut tmp = [0u8; 1024];
                while let Ok(n) = stderr_pipe.read(&mut tmp) {
                    if n == 0 {
                        break;
                    }
                    if let Ok(mut guard) = buf_bg.lock() {
                        let remaining = 4096usize.saturating_sub(guard.len());
                        if remaining > 0 {
                            guard.extend_from_slice(&tmp[..n.min(remaining)]);
                        }
                    }
                }
            })
        });

        let mut collect_stderr = |child: &mut Child| -> String {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(Ok(handle)) = stderr_join.take() {
                let _ = handle.join();
            }
            stderr_buf.lock().ok().map(|b| String::from_utf8_lossy(&b).trim().to_owned()).unwrap_or_default()
        };

        let mut magic = [0u8; 8];
        if let Err(e) = stdout.read_exact(&mut magic) {
            let stderr_msg = collect_stderr(&mut child);
            let detail = if stderr_msg.is_empty() {
                format!("bridge handshake failed: {e}")
            } else {
                format!("bridge handshake failed: {e} ({stderr_msg})")
            };
            return Err(RpcError::new(RpcErrorCode::Internal, detail));
        }
        if &magic != BRIDGE_MAGIC {
            let stderr_msg = collect_stderr(&mut child);
            let detail = if stderr_msg.is_empty() {
                "invalid bridge magic header".to_owned()
            } else {
                format!("invalid bridge magic header ({stderr_msg})")
            };
            return Err(RpcError::new(RpcErrorCode::Internal, detail));
        }

        let conn = FramedRpcConnection::new(stdout, stdin);
        if let Ok(RpcResponse::HostInfo(remote_info)) = conn.call(RpcRequest::HostGetInfo) {
            info = *remote_info;
        }

        Ok(Self {
            info,
            conn,
            child: Mutex::new(Some(child)),
        })
    }
}

impl Drop for StdioBridgeHostAdapter
{
    fn drop(&mut self)
    {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

impl HostClient for StdioBridgeHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.info.clone()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        self.conn.call(request)
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.conn.drain_events()
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.conn.take_latest_binary_frame()
    }
}

/// Builds clean `ssh` arguments reusing `~/.ssh/config` and `ssh-agent` to invoke `akmuxd bridge-stdio`.
pub fn build_ssh_bridge_args(target: &str, remote_bin: Option<&str>) -> Vec<String>
{
    let bin = remote_bin.filter(|b| !b.trim().is_empty()).unwrap_or("akmuxd");
    vec![
        "-T".into(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ServerAliveInterval=15".into(),
        "-o".into(),
        "ServerAliveCountMax=3".into(),
        "--".into(),
        target.trim().to_owned(),
        bin.to_owned(),
        "bridge-stdio".into(),
    ]
}

/// SSH Tunnel Host adapter (`ssh -T <host> akmuxd bridge-stdio`, `PLAN.md` Step 3.2.1).
pub struct SshTunnelHostAdapter
{
    inner: StdioBridgeHostAdapter,
    ssh_info: HostInfo,
}

impl SshTunnelHostAdapter
{
    pub fn connect(target: &str, remote_bin: Option<&str>) -> Result<Self, RpcError>
    {
        let clean = target.trim();
        if clean.is_empty() || clean.starts_with('-') || clean.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                "SSH target must be a valid host alias or user@host without leading `-` or whitespace",
            ));
        }
        if let Some(bin) = remote_bin.map(str::trim).filter(|s| !s.is_empty()) {
            if bin.starts_with('-') || bin.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "remote akmuxd binary path is invalid"));
            }
        }
        let started = Instant::now();
        let placeholder = HostInfo {
            host_id: format!("ssh:{clean}"),
            display_name: clean.to_owned(),
            kind: HostKind::Remote,
            status: HostStatus::Connecting,
            transport: TransportMode::SshTunnel,
            os: "linux".into(),
            arch: String::new(),
            home_dir: String::new(),
            general_root_dir: String::new(),
            daemon_version: String::new(),
            protocol_version: 0,
            distribution: None,
            latency_ms: None,
            status_reason: None,
            enabled_agents: Vec::new(),
            registered_agents: Vec::new(),
        };
        let args = build_ssh_bridge_args(clean, remote_bin);
        let inner = StdioBridgeHostAdapter::spawn("ssh", &args, placeholder)?;
        let mut ssh_info = inner.host_info();
        ssh_info.kind = HostKind::Remote;
        ssh_info.transport = TransportMode::SshTunnel;
        ssh_info.latency_ms = Some(started.elapsed().as_millis() as u32);
        Ok(Self { inner, ssh_info })
    }
}

impl HostClient for SshTunnelHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.ssh_info.clone()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        self.inner.call(request)
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.inner.drain_events()
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.inner.take_latest_binary_frame()
    }
}
