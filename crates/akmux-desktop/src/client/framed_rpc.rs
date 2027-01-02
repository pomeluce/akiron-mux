//! Persistent full-duplex framed RPC connection and Unix Local IPC adapter.

use std::io::{Read, Write};
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use akmux_protocol::*;

use super::rpc_core::RpcSessionCore;
#[cfg(unix)]
use super::rpc_core::{connect_or_spawn_local, offline_local_host_info};
#[cfg(unix)]
use super::HostClient;
use super::{read_frame_sync, write_frame_sync};

/// Deep persistent full-duplex RPC + Event connection shared across Local IPC
/// and stdio-bridged (WSL/SSH) transports.
pub(super) struct FramedRpcConnection<W: Write + Send + 'static>
{
    writer: Mutex<W>,
    core: RpcSessionCore,
}

impl<W: Write + Send + 'static> FramedRpcConnection<W>
{
    pub(super) fn new<R: Read + Send + 'static>(mut reader: R, writer: W) -> Self
    {
        let core = RpcSessionCore::new();
        let sink = core.handle();

        let _ = std::thread::Builder::new().name("akmux-rpc-reader".into()).spawn(move || loop {
            match read_frame_sync(&mut reader) {
                Ok(frame) => sink.dispatch_frame(frame.channel, frame.payload),
                Err(err) => {
                    sink.close_with_error(err);
                    break;
                }
            }
        });

        Self { writer: Mutex::new(writer), core }
    }

    pub(super) fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        let (id, payload, rx) = self.core.begin_request(request, "host connection is closed")?;
        let write_res = {
            let mut writer = self.writer.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "writer lock poisoned"))?;
            write_frame_sync(&mut *writer, &BridgeFrame::control(payload))
        };
        if let Err(err) = write_res {
            self.core.cancel_pending(&id);
            return Err(err);
        }
        self.core.wait_response(&id, rx, "RPC request timed out")
    }

    pub(super) fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.core.drain_events()
    }

    pub(super) fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.core.take_latest_binary_frame()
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
        self.conn.core.mark_closed();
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
        connect_or_spawn_local(&socket_path, Self::connect, |a| a.spawned_by_desktop = true, 40)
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
        self.info.lock().map(|g| g.clone()).unwrap_or_else(|_| offline_local_host_info(HostStatus::Offline))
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
