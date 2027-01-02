//! Stdio-bridged Host adapters for WSL2 (`wsl.exe --exec ...`) and SSH tunnels (`ssh <host> akmuxd bridge-stdio`).

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use akmux_protocol::*;

use super::framed_rpc::FramedRpcConnection;
use super::HostClient;

const BRIDGE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Stdio-bridged Host adapter used for **WSL Hosts** (`wsl.exe -d <distro> --exec ...`)
/// and **SSH Tunnels** (`ssh <host> akmuxd bridge-stdio`).
pub struct StdioBridgeHostAdapter
{
    info: HostInfo,
    conn: FramedRpcConnection<std::process::ChildStdin>,
    child: Mutex<Option<Child>>,
}

impl StdioBridgeHostAdapter
{
    pub fn spawn(program: &str, args: &[String], info: HostInfo) -> Result<Self, RpcError>
    {
        Self::spawn_with_timeout(program, args, info, BRIDGE_HANDSHAKE_TIMEOUT)
    }

    pub(super) fn spawn_with_timeout(program: &str, args: &[String], mut info: HostInfo, handshake_timeout: Duration) -> Result<Self, RpcError>
    {
        let mut cmd = Command::new(program);
        super::configure_background_command(&mut cmd);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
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

        let mut collect_stderr = |child: &mut Child, wait_for_pipe: bool| -> String {
            kill_bridge_child(child);
            if wait_for_pipe {
                if let Some(Ok(handle)) = stderr_join.take() {
                    let _ = handle.join();
                }
            }
            stderr_buf.lock().ok().map(|b| String::from_utf8_lossy(&b).trim().to_owned()).unwrap_or_default()
        };

        let (hs_tx, hs_rx) = mpsc::sync_channel(1);
        let hs_join = std::thread::Builder::new()
            .name("akmux-bridge-handshake".into())
            .spawn(move || {
                let mut magic = [0u8; 8];
                let res = stdout.read_exact(&mut magic).map(|()| magic);
                let _ = hs_tx.send((stdout, res));
            })
            .map_err(|e| {
                let _ = collect_stderr(&mut child, true);
                RpcError::new(RpcErrorCode::Internal, format!("failed to spawn bridge handshake thread: {e}"))
            })?;

        let (stdout, magic) = match hs_rx.recv_timeout(handshake_timeout) {
            Ok((stdout, Ok(magic))) => {
                let _ = hs_join.join();
                (stdout, magic)
            }
            Ok((_, Err(e))) => {
                let stderr_msg = collect_stderr(&mut child, true);
                let _ = hs_join.join();
                let detail = if stderr_msg.is_empty() {
                    format!("bridge handshake failed: {e}")
                } else {
                    format!("bridge handshake failed: {e} ({stderr_msg})")
                };
                return Err(RpcError::new(RpcErrorCode::Internal, detail));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                kill_bridge_child(&mut child);
                // Reap handshake reader promptly if killing the process group closed stdout,
                // without hanging indefinitely if an escaped descendant retained the pipe FD.
                let closed_promptly = hs_rx.recv_timeout(Duration::from_millis(250)).is_ok();
                if closed_promptly {
                    let _ = hs_join.join();
                }
                let stderr_msg = collect_stderr(&mut child, closed_promptly);
                let secs = handshake_timeout.as_secs_f32();
                let detail = if stderr_msg.is_empty() {
                    format!("bridge handshake timed out after {secs:.1}s")
                } else {
                    format!("bridge handshake timed out after {secs:.1}s ({stderr_msg})")
                };
                return Err(RpcError::new(RpcErrorCode::Timeout, detail));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let stderr_msg = collect_stderr(&mut child, true);
                let _ = hs_join.join();
                let detail = if stderr_msg.is_empty() {
                    "bridge handshake channel closed unexpectedly".to_owned()
                } else {
                    format!("bridge handshake channel closed unexpectedly ({stderr_msg})")
                };
                return Err(RpcError::new(RpcErrorCode::Internal, detail));
            }
        };
        if &magic != BRIDGE_MAGIC {
            let stderr_msg = collect_stderr(&mut child, true);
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
                kill_bridge_child(&mut child);
            }
        }
    }
}

/// Terminates the bridge child and (on Unix) its entire process group so forked grandchildren
/// (`sh` subcommands, SSH `ProxyCommand`, etc.) never linger holding stdout/stderr pipes open.
fn kill_bridge_child(child: &mut Child)
{
    #[cfg(unix)]
    {
        let pid = child.id();
        if pid > 1 && pid <= libc::pid_t::MAX as u32 {
            // SAFETY: child was spawned in its own process group (`process_group(0)`) and has not been waited yet.
            unsafe {
                libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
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
        "ConnectTimeout=10".into(),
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
        let host_id = format!("ssh:{clean}");
        let placeholder = HostInfo {
            host_id: host_id.clone(),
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
        ssh_info.host_id = host_id;
        if ssh_info.display_name.trim().is_empty() || ssh_info.display_name.eq_ignore_ascii_case("local") {
            ssh_info.display_name = clean.to_owned();
        }
        ssh_info.kind = HostKind::Remote;
        ssh_info.transport = TransportMode::SshTunnel;
        ssh_info.latency_ms = Some(started.elapsed().as_millis() as u32);
        Ok(Self { inner, ssh_info })
    }

    fn normalize_host_info(&self, mut info: HostInfo) -> HostInfo
    {
        info.host_id = self.ssh_info.host_id.clone();
        if info.display_name.trim().is_empty() || info.display_name.eq_ignore_ascii_case("local") {
            info.display_name = self.ssh_info.display_name.clone();
        }
        info.kind = HostKind::Remote;
        info.transport = TransportMode::SshTunnel;
        if info.latency_ms.is_none() {
            info.latency_ms = self.ssh_info.latency_ms;
        }
        info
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
        match self.inner.call(request)? {
            RpcResponse::HostInfo(info) => Ok(RpcResponse::HostInfo(Box::new(self.normalize_host_info(*info)))),
            RpcResponse::ProviderSnapshots(mut snaps) => {
                for snap in &mut snaps {
                    snap.host_id = self.ssh_info.host_id.clone();
                }
                Ok(RpcResponse::ProviderSnapshots(snaps))
            }
            other => Ok(other),
        }
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        let mut events = self.inner.drain_events();
        for env in &mut events {
            env.host_id = self.ssh_info.host_id.clone();
        }
        events
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.inner.take_latest_binary_frame()
    }
}
