//! Local IPC (`0600` Unix Domain Socket / Windows Named Pipe) and
//! `bridge-stdio` (`AKMXBRG1` 3-channel framing) transport layer for `akmuxd`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use akmux_protocol::*;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::engine::DaemonEngine;

pub fn default_ipc_endpoint(data_dir: &Path) -> PathBuf
{
    #[cfg(unix)]
    {
        if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
            let dir = PathBuf::from(runtime_dir).join("akmux");
            return dir.join("akmuxd.sock");
        }
        data_dir.join("akmuxd.sock")
    }
    #[cfg(windows)]
    {
        let _ = data_dir;
        let user_raw = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        let user_clean: String = user_raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(32).collect();
        let suffix = if user_clean.is_empty() { "user" } else { user_clean.as_str() };
        PathBuf::from(format!(r"\\.\pipe\akmuxd-local-{suffix}"))
    }
}

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &BridgeFrame) -> std::io::Result<()>
{
    let encoded = frame.encode().map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    writer.write_all(&encoded).await?;
    writer.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> std::io::Result<Option<BridgeFrame>>
{
    let mut header = [0u8; 8];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let (channel, flags, len) = BridgeFrame::decode_header(header).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(Some(BridgeFrame { channel, flags, payload }))
}

/// Serves one framed bidirectional RPC + Event + LowBinary screencast stream client connection.
/// Dispatches RPCs concurrently behind a bounded semaphore (32) so slow operations never block
/// `CancelTurn` or `RespondApproval`.
pub async fn serve_framed_connection<S>(stream: S, engine: Arc<DaemonEngine>) -> std::io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mux = crate::remote::PriorityFrameMux::new();

    let mux_writer = mux.clone();
    let writer_task = tokio::spawn(async move {
        while let Some(frame) = mux_writer.pop().await {
            if write_frame(&mut writer, &frame).await.is_err() {
                break;
            }
        }
    });

    // Forward live daemon events over NormalEvent channel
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

    // Forward live browser screencast frames over LowBinary channel (drop-oldest cap 4)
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

    let rpc_sem = Arc::new(tokio::sync::Semaphore::new(32));
    let mut rpc_tasks = tokio::task::JoinSet::new();

    while let Some(frame) = read_frame(&mut reader).await? {
        if frame.channel != FrameChannel::HighControl {
            continue;
        }
        let Ok(permit) = rpc_sem.clone().acquire_owned().await else { break };
        let eng = engine.clone();
        let mux_tx = mux.clone();
        rpc_tasks.spawn(async move {
            let _permit = permit;
            let response_env = match serde_json::from_slice::<RpcRequestEnvelope>(&frame.payload) {
                Ok(req_env) => match eng.handle_rpc(req_env.request).await {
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
                Ok(payload) => mux_tx.push(BridgeFrame::control(payload)),
                Err(err) => eprintln!("akmuxd: failed to serialize RpcResponseEnvelope: {err}"),
            }
        });
    }

    rpc_tasks.abort_all();
    event_task.abort();
    binary_task.abort();
    mux.close();
    let _ = tokio::time::timeout(std::time::Duration::from_millis(200), writer_task).await;
    Ok(())
}

/// Runs the local Unix Domain Socket server with strict `0700` dir & `0600` socket permissions
/// and stops cleanly when `engine.request_shutdown()` fires (so BrowserManager & SQLite WAL drop cleanly).
#[cfg(unix)]
pub async fn serve_unix_ipc(socket_path: &Path, engine: Arc<DaemonEngine>) -> std::io::Result<()>
{
    use std::os::unix::fs::PermissionsExt;

    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }
    if socket_path.exists() {
        let _ = std::fs::remove_file(socket_path);
    }
    let listener = tokio::net::UnixListener::bind(socket_path)?;
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))?;

    let mut shutdown_rx = engine.subscribe_shutdown();
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    while !*shutdown_rx.borrow() {
        tokio::select! {
            accept_res = listener.accept() => {
                let (stream, _) = accept_res?;
                let eng = engine.clone();
                tokio::spawn(async move {
                    let _ = serve_framed_connection(stream, eng).await;
                });
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = tokio::signal::ctrl_c() => {
                engine.request_shutdown();
                break;
            }
            _ = async {
                if let Some(s) = sigterm.as_mut() {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                engine.request_shutdown();
                break;
            }
        }
    }
    let _ = std::fs::remove_file(socket_path);
    Ok(())
}

/// Runs the local Windows Named Pipe server (rejecting remote SMB clients)
/// and stops cleanly when `engine.request_shutdown()` fires.
#[cfg(windows)]
pub async fn serve_windows_ipc(pipe_path: &Path, engine: Arc<DaemonEngine>) -> std::io::Result<()>
{
    use tokio::net::windows::named_pipe::ServerOptions;

    let pipe_name = pipe_path.to_string_lossy().into_owned();
    let mut server = ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).create(&pipe_name)?;

    let mut shutdown_rx = engine.subscribe_shutdown();
    while !*shutdown_rx.borrow() {
        tokio::select! {
            res = server.connect() => {
                res?;
                let connected = server;
                server = ServerOptions::new()
                    .reject_remote_clients(true)
                    .create(&pipe_name)?;
                let eng = engine.clone();
                tokio::spawn(async move {
                    let _ = serve_framed_connection(connected, eng).await;
                });
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = tokio::signal::ctrl_c() => {
                engine.request_shutdown();
                break;
            }
        }
    }
    Ok(())
}

/// Checks whether a local `akmuxd` Windows Named Pipe instance is accepting connections.
#[cfg(windows)]
pub fn is_windows_ipc_running(pipe_path: &Path) -> bool
{
    use tokio::net::windows::named_pipe::ClientOptions;

    let pipe_name = pipe_path.to_string_lossy();
    match ClientOptions::new().open(pipe_name.as_ref()) {
        Ok(_) => true,
        Err(err) => err.raw_os_error() == Some(231), // ERROR_PIPE_BUSY => server exists
    }
}

/// Bridges stdin/stdout (prefixed with `AKMXBRG1`) directly to the local daemon engine.
/// Used by both `wsl.exe --exec akmuxd bridge-stdio` and `ssh <host> akmuxd bridge-stdio`.
pub async fn serve_bridge_stdio(engine: Arc<DaemonEngine>) -> std::io::Result<()>
{
    let mut stdout = tokio::io::stdout();
    stdout.write_all(BRIDGE_MAGIC).await?;
    stdout.flush().await?;

    let stdin = tokio::io::stdin();
    let duplex = StdioDuplex { stdin, stdout };
    serve_framed_connection(duplex, engine).await
}

/// Candidate local Unix socket paths checked by `akmuxd bridge-stdio` when attaching
/// to an already-running `akmuxd serve` daemon (covering both sessions with `XDG_RUNTIME_DIR`
/// set and non-login `wsl.exe` / `ssh` invocations where `XDG_RUNTIME_DIR` may be unset).
#[cfg(unix)]
pub fn candidate_unix_ipc_endpoints(data_dir: &Path) -> Vec<PathBuf>
{
    let mut out = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    push_unique(default_ipc_endpoint(data_dir));
    // SAFETY: `geteuid` is an always-safe POSIX syscall with no preconditions.
    let uid = unsafe { libc::geteuid() };
    push_unique(PathBuf::from(format!("/run/user/{uid}/akmux/akmuxd.sock")));
    push_unique(data_dir.join("akmuxd.sock"));
    out
}

/// If a local `akmuxd serve` daemon is already accepting connections on its Unix socket,
/// emits `BRIDGE_MAGIC` on stdout and bidirectionally relays stdin/stdout to that socket.
/// Returns `Ok(true)` if proxied to an existing daemon, or `Ok(false)` if none was reachable.
#[cfg(unix)]
pub async fn try_proxy_bridge_stdio_to_existing_unix_ipc(data_dir: &Path) -> std::io::Result<bool>
{
    for endpoint in candidate_unix_ipc_endpoints(data_dir) {
        if !endpoint.exists() {
            continue;
        }
        if let Ok(stream) = tokio::net::UnixStream::connect(&endpoint).await {
            proxy_bridge_stream_to_unix_stream(tokio::io::stdin(), tokio::io::stdout(), stream).await?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// Emits `BRIDGE_MAGIC` on `writer` and bidirectionally relays `(reader, writer)` to `stream`.
#[cfg(unix)]
pub async fn proxy_bridge_stream_to_unix_stream<R, W>(mut reader: R, mut writer: W, stream: tokio::net::UnixStream) -> std::io::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    writer.write_all(BRIDGE_MAGIC).await?;
    writer.flush().await?;

    let (mut sock_r, mut sock_w) = stream.into_split();
    let c2s = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut reader, &mut sock_w).await;
        let _ = sock_w.shutdown().await;
    });
    let s2c = tokio::io::copy(&mut sock_r, &mut writer).await;
    let _ = writer.flush().await;
    c2s.abort();
    s2c.map(|_| ())
}

struct StdioDuplex
{
    stdin: tokio::io::Stdin,
    stdout: tokio::io::Stdout,
}

impl AsyncRead for StdioDuplex
{
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>>
    {
        std::pin::Pin::new(&mut self.stdin).poll_read(cx, buf)
    }
}

impl AsyncWrite for StdioDuplex
{
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>>
    {
        std::pin::Pin::new(&mut self.stdout).poll_write(cx, buf)
    }

    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>>
    {
        std::pin::Pin::new(&mut self.stdout).poll_flush(cx)
    }

    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>>
    {
        std::pin::Pin::new(&mut self.stdout).poll_shutdown(cx)
    }
}

/// Builds `wsl.exe` arguments for launching `akmuxd bridge-stdio` inside a WSL2 distribution.
pub fn build_wsl_bridge_args(distro: &str, user: Option<&str>, bin_path: &str) -> Vec<String>
{
    let mut args = vec!["-d".to_owned(), distro.to_owned()];
    if let Some(u) = user.filter(|u| !u.trim().is_empty()) {
        args.push("-u".to_owned());
        args.push(u.to_owned());
    }
    args.extend(["--exec".to_owned(), bin_path.to_owned(), "bridge-stdio".to_owned()]);
    args
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WslBridgeState
{
    Disconnected,
    ProbingDistro,
    OfflinePaused,
    EnsuringBinary,
    Handshaking,
    Connected
    {
        last_seq: u64,
    },
    Reconnecting
    {
        attempt: u32,
        backoff_ms: u64,
    },
}

pub fn wsl_reconnect_backoff_ms(attempt: u32) -> u64
{
    match attempt {
        0 | 1 => 500,
        2 => 1_000,
        3 => 2_000,
        4 => 5_000,
        _ => 10_000,
    }
}

/// Generates a POSIX sh script that verifies `~/.local/share/akmux/bin/akmuxd`
/// matches `expected_sha256` before accepting execution (zero unnecessary copy).
pub fn wsl_hash_check_script(bin_path: &str, expected_sha256: &str) -> String
{
    format!(
        "if [ -x '{bin_path}' ]; then \
           actual=$(sha256sum '{bin_path}' 2>/dev/null | awk '{{print $1}}'); \
           if [ \"$actual\" = '{expected_sha256}' ]; then echo MATCH; exit 0; fi; \
         fi; echo MISMATCH"
    )
}
