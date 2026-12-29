//! CEF helper binary/runtime discovery, SHM allocation, and loopback JSON-lines control client.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::TcpStream;
use tokio::sync::Mutex as AsyncMutex;

use super::validation::ensure_private_dir;
use crate::browser::{BrowserError, BrowserResult};

fn is_executable_cef_host_file(path: &Path) -> bool
{
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).map(|m| (m.permissions().mode() & 0o111) != 0).unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Discovers the `akmux-cef-host` helper binary next to the current executable, on `PATH`,
/// or in standard AkironMux install directories (`~/.local/share/akmux/bin`, NixOS profiles, `wsl-bin`).
pub fn discover_cef_host_binary() -> Option<PathBuf>
{
    if let Ok(raw) = std::env::var("AKMUX_CEF_HOST_BIN") {
        let p = PathBuf::from(raw.trim());
        if is_executable_cef_host_file(&p) {
            return Some(p);
        }
    }
    let bin_name = if cfg!(windows) { "akmux-cef-host.exe" } else { "akmux-cef-host" };
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(bin_name);
            if is_executable_cef_host_file(&sibling) {
                return Some(sibling);
            }
            // In cargo test binaries (`target/debug/deps/<test-bin>`), check parent `target/debug/akmux-cef-host`.
            if let Some(parent_dir) = dir.parent() {
                let target_bin = parent_dir.join(bin_name);
                if is_executable_cef_host_file(&target_bin) {
                    return Some(target_bin);
                }
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(bin_name);
            if is_executable_cef_host_file(&cand) {
                return Some(cand);
            }
        }
    }
    #[cfg(unix)]
    {
        let mut fallback_dirs: Vec<PathBuf> = Vec::new();
        if let Some(home) = dirs::home_dir() {
            fallback_dirs.push(home.join(".local/share/akmux/bin"));
            fallback_dirs.push(home.join(".local/bin"));
            fallback_dirs.push(home.join(".cargo/bin"));
            fallback_dirs.push(home.join(".nix-profile/bin"));
        }
        if let Ok(user) = std::env::var("USER") {
            let trimmed = user.trim();
            if !trimmed.is_empty() && !trimmed.contains(['/', '\\']) {
                fallback_dirs.push(PathBuf::from(format!("/etc/profiles/per-user/{trimmed}/bin")));
            }
        }
        fallback_dirs.push(PathBuf::from("/run/current-system/sw/bin"));
        fallback_dirs.push(PathBuf::from("/usr/local/bin"));
        fallback_dirs.push(PathBuf::from("/usr/bin"));
        if let Some(home) = dirs::home_dir() {
            fallback_dirs.push(home.join(".local/share/akmux/wsl-bin"));
        }
        for dir in fallback_dirs {
            let cand = dir.join(bin_name);
            if is_executable_cef_host_file(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

/// Checks whether a directory contains a complete extracted CEF Minimal runtime (`Release/` + `Resources/`).
pub fn find_cef_runtime_in_dir(dir: &Path) -> Option<PathBuf>
{
    if is_valid_cef_runtime_dir(dir) {
        return Some(dir.to_path_buf());
    }
    let rd = std::fs::read_dir(dir).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() && is_valid_cef_runtime_dir(&p) {
            return Some(p);
        }
    }
    None
}

fn is_valid_cef_runtime_dir(dir: &Path) -> bool
{
    #[cfg(target_os = "linux")]
    {
        dir.join("Release").join("libcef.so").is_file() && dir.join("Resources").join("icudtl.dat").is_file()
    }
    #[cfg(target_os = "macos")]
    {
        dir.join("Release").join("Chromium Embedded Framework.framework").is_dir()
    }
    #[cfg(target_os = "windows")]
    {
        dir.join("Release").join("libcef.dll").is_file() && dir.join("Resources").join("icudtl.dat").is_file()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = dir;
        false
    }
}

/// Loopback JSON-lines client talking to a live out-of-process `akmux-cef-host` instance.
pub(crate) struct CefControlClient
{
    stream: AsyncMutex<TokioBufReader<TcpStream>>,
}

impl CefControlClient
{
    pub(crate) async fn connect(port: u16) -> BrowserResult<Self>
    {
        let stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| BrowserError::Cdp(format!("failed to connect to akmux-cef-host control port {port}: {e}")))?;
        let _ = stream.set_nodelay(true);
        Ok(Self {
            stream: AsyncMutex::new(TokioBufReader::new(stream)),
        })
    }

    pub(crate) async fn call(&self, payload: Value) -> BrowserResult<Value>
    {
        let mut reader = self.stream.lock().await;
        let mut line = serde_json::to_string(&payload).map_err(|e| BrowserError::Cdp(e.to_string()))?;
        line.push('\n');
        tokio::time::timeout(Duration::from_secs(10), reader.get_mut().write_all(line.as_bytes()))
            .await
            .map_err(|_| BrowserError::Cdp("akmux-cef-host control write timed out".into()))?
            .map_err(|e| BrowserError::Cdp(format!("akmux-cef-host control write failed: {e}")))?;

        let mut resp_line = String::new();
        let n = tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut resp_line))
            .await
            .map_err(|_| BrowserError::Cdp("akmux-cef-host control read timed out".into()))?
            .map_err(|e| BrowserError::Cdp(format!("akmux-cef-host control read failed: {e}")))?;
        if n == 0 {
            return Err(BrowserError::Cdp("akmux-cef-host control connection closed".into()));
        }
        let val: Value = serde_json::from_str(resp_line.trim()).map_err(|e| BrowserError::Cdp(format!("invalid akmux-cef-host JSON reply: {e}")))?;
        if val.get("ok").and_then(Value::as_bool) == Some(false) {
            let msg = val.get("error").and_then(Value::as_str).unwrap_or("CEF host error");
            return Err(BrowserError::Cdp(msg.to_owned()));
        }
        Ok(val)
    }
}

/// Allocates a private per-session shared-memory path for zero-JPEG BGRA8888 OSR frames.
pub(crate) fn allocate_cef_shm_path(session_id: &str) -> PathBuf
{
    let safe_id: String = session_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    let filename = format!("akmux-cef-{safe_id}.shm");
    #[cfg(target_os = "linux")]
    {
        if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
            let p = PathBuf::from(runtime_dir).join("akmux");
            if ensure_private_dir(&p).is_ok() {
                return p.join(&filename);
            }
        }
        let shm_dir = Path::new("/dev/shm");
        if shm_dir.is_dir() {
            return shm_dir.join(&filename);
        }
    }
    let dir = std::env::temp_dir().join("akmux-cef-shm");
    let _ = ensure_private_dir(&dir);
    dir.join(filename)
}
