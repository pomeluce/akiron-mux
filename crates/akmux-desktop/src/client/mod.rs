//! `HostClient` port at the Desktop Client ↔ Host Daemon seam.
//!
//! Real adapters:
//! - `LocalIpcHostAdapter`: persistent full-duplex connection to local `akmuxd`
//!   Unix Domain Socket (`0600`) with automatic detached `akmuxd serve` bootstrap.
//! - `StdioBridgeHostAdapter`: persistent full-duplex bridge for WSL2
//!   (`wsl.exe --exec ... bridge-stdio`) and SSH tunnels (`ssh <host> akmuxd bridge-stdio`)
//!   verifying the `AKMXBRG1` magic header.
//! - `SshTunnelHostAdapter`: SSH-specific launcher reusing `~/.ssh/config` & `ssh-agent`.
//! - `DirectOrRelayE2eeHostAdapter`: `Noise_IK_25519_ChaChaPoly_SHA256` WebSocket adapter
//!   implementing **Direct-First with Relay Fallback**, `since_seq` reconnect & latency tracking.
//! - `InMemoryHostAdapter`: deterministic adapter for headless Desktop UI/state tests.

mod e2ee;
mod framed_rpc;
mod in_memory;
#[cfg(all(test, unix))]
mod tests;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use akmux_protocol::*;

pub use e2ee::{DirectOrRelayE2eeHostAdapter, E2eeRemoteConnectConfig};
#[cfg(unix)]
pub use framed_rpc::LocalIpcHostAdapter;
pub use framed_rpc::{build_ssh_bridge_args, SshTunnelHostAdapter, StdioBridgeHostAdapter};
pub use in_memory::InMemoryHostAdapter;

pub(super) const MAX_BUFFERED_EVENTS: usize = 4096;
pub(super) const RPC_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) type PendingMap = HashMap<RpcId, mpsc::SyncSender<Result<RpcResponse, RpcError>>>;

pub trait HostClient: Send + Sync
{
    fn host_info(&self) -> HostInfo;
    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>;
    fn drain_events(&self) -> Vec<RpcEventEnvelope>;
    /// Optional live `LowBinary` browser screencast frame bytes (latest frame only).
    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        None
    }
    /// Returns `true` ONLY when this client is connected to a local `akmuxd`
    /// instance spawned and owned by this Desktop session (`P0-3`).
    fn managed_local_daemon(&self) -> bool
    {
        false
    }
}

pub(super) fn write_frame_sync<W: Write>(writer: &mut W, frame: &BridgeFrame) -> Result<(), RpcError>
{
    let encoded = frame.encode().map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    writer
        .write_all(&encoded)
        .and_then(|_| writer.flush())
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("IPC write failed: {e}")))
}

pub(super) fn read_frame_sync<R: Read>(reader: &mut R) -> Result<BridgeFrame, RpcError>
{
    let mut header = [0u8; 8];
    reader
        .read_exact(&mut header)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("IPC read header failed: {e}")))?;
    let (channel, flags, len) = BridgeFrame::decode_header(header).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("IPC read payload failed: {e}")))?;
    Ok(BridgeFrame { channel, flags, payload })
}

/// Resolves the pending caller for an incoming `RpcResponseEnvelope`.
/// Includes a defensive fallback for legacy pre-v3.1 daemons that echoed `id: 0` on
/// request-deserialization errors so a newer Desktop client fails fast instead of waiting 30s.
pub(super) fn take_pending_sender(map: &mut PendingMap, resp: &RpcResponseEnvelope) -> Option<mpsc::SyncSender<Result<RpcResponse, RpcError>>>
{
    if let Some(tx) = map.remove(&resp.id) {
        return Some(tx);
    }
    if resp.id == RpcId::Number(0) && resp.error.is_some() && map.len() == 1 {
        if let Some(only_key) = map.keys().next().cloned() {
            return map.remove(&only_key);
        }
    }
    None
}

/// Resolves the default local `akmuxd` Unix Domain Socket path matching `akmux-daemon`.
pub fn default_local_socket_path() -> PathBuf
{
    #[cfg(unix)]
    {
        if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
            return PathBuf::from(runtime_dir).join("akmux").join("akmuxd.sock");
        }
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        dirs::data_local_dir().unwrap_or_else(|| home.join(".local/share")).join("akmux").join("akmuxd.sock")
    }
    #[cfg(windows)]
    {
        PathBuf::from(r"\\.\pipe\akmuxd-local")
    }
}

/// Locates a sibling `akmuxd` binary next to `akmux` or on `$PATH` and launches it detached.
pub fn spawn_local_daemon_detached(socket_path: &Path) -> Result<(), RpcError>
{
    let daemon_bin = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(if cfg!(windows) { "akmuxd.exe" } else { "akmuxd" })))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "akmuxd.exe" } else { "akmuxd" }));

    let mut cmd = Command::new(&daemon_bin);
    cmd.args(["serve", "--no-tray", "--socket"])
        .arg(socket_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to spawn {}: {e}", daemon_bin.display())))?;
    Ok(())
}
