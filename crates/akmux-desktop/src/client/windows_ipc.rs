//! Full-duplex overlapped Windows Named Pipe `LocalIpcHostAdapter` for connecting Desktop to `akmuxd.exe`.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

use super::rpc_core::{connect_or_spawn_local, offline_local_host_info, RpcSessionCore};
use super::HostClient;

pub struct LocalIpcHostAdapter
{
    outbound_tx: tokio::sync::mpsc::UnboundedSender<BridgeFrame>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    core: RpcSessionCore,
    info: Mutex<HostInfo>,
    spawned_by_desktop: bool,
}

impl Drop for LocalIpcHostAdapter
{
    fn drop(&mut self)
    {
        self.core.mark_closed();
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

        let core = RpcSessionCore::new();
        let sink = core.handle();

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
                            sink.dispatch_frame(channel, payload);
                        }
                    };

                    let close_err = tokio::select! {
                        err = read_loop => err,
                        _ = shutdown_rx => RpcError::new(RpcErrorCode::Internal, "host connection closed"),
                    };
                    write_task.abort();
                    sink.close_with_error(close_err);
                });
            })
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to spawn IPC thread: {e}")))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(err),
            Err(_) => return Err(RpcError::new(RpcErrorCode::Timeout, "timed out opening akmuxd named pipe")),
        }

        let adapter = Self {
            outbound_tx,
            shutdown_tx: Some(shutdown_tx),
            core,
            info: Mutex::new(offline_local_host_info(HostStatus::Connecting)),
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
        connect_or_spawn_local(&pipe_path, Self::connect, |a| a.spawned_by_desktop = true, 60)
    }
}

impl HostClient for LocalIpcHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.info.lock().map(|g| g.clone()).unwrap_or_else(|_| offline_local_host_info(HostStatus::Offline))
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        let (id, payload, rx) = self.core.begin_request(request, "host connection is closed")?;
        if self.outbound_tx.send(BridgeFrame::control(payload)).is_err() {
            self.core.cancel_pending(&id);
            return Err(RpcError::new(RpcErrorCode::Internal, "IPC writer channel closed"));
        }
        self.core.wait_response(&id, rx, "RPC request timed out")
    }

    fn managed_local_daemon(&self) -> bool
    {
        self.spawned_by_desktop
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.core.drain_events()
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.core.take_latest_binary_frame()
    }
}
