//! Process launching for `akmux-cef-host` (OSR + standalone Chrome window) and fallback Chromium CDP.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::cef_client::{discover_cef_host_binary, CefControlClient};
use super::elf_patch::{build_chromium_command, ensure_linux_cef_resources_linked, ensure_linux_elf_runtime_patched, spawn_stderr_collector, summarize_stderr};
use super::validation::{validate_browser_proxy_url, validate_extension_dir};
use crate::browser::{BrowserError, BrowserResult};

pub(crate) struct SpawnedCefHost
{
    pub child: Child,
    pub ctrl_port: u16,
    pub cdp_port: u16,
    pub page_ws: Option<String>,
    pub page_target_id: Option<String>,
    pub ctrl: Arc<CefControlClient>,
}

/// Spawns `akmux-cef-host` against AkironMux's managed CEF 158 runtime, using `LD_PRELOAD` on Linux
/// to avoid static TLS block exhaustion, waits for `AKMUX_CEF_READY`, connects the JSON-lines control
/// socket, and discovers the loopback CDP page WebSocket for DOM/MCP inspection.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn spawn_cef_host_and_discover(
    cef_dir: &Path,
    profile_dir: &Path,
    shm_path: &Path,
    initial_url: &str,
    width: u32,
    height: u32,
    ext_dirs: &[PathBuf],
    proxy_override: Option<&str>,
    download_dir: &Path,
) -> BrowserResult<SpawnedCefHost>
{
    let host_bin = discover_cef_host_binary().ok_or_else(|| BrowserError::Cdp("akmux-cef-host helper binary not found next to akmuxd or in PATH".into()))?;
    let release_dir = cef_dir.join("Release");
    ensure_linux_cef_resources_linked(cef_dir).map_err(BrowserError::Cdp)?;
    ensure_linux_elf_runtime_patched(&release_dir).map_err(BrowserError::Cdp)?;

    let mut cmd = build_cef_host_command(&host_bin, cef_dir);
    cmd.env("XDG_DOWNLOAD_DIR", download_dir);
    cmd.args([
        "--cef-dir",
        &cef_dir.to_string_lossy(),
        "--profile-dir",
        &profile_dir.to_string_lossy(),
        "--shm-path",
        &shm_path.to_string_lossy(),
        "--initial-url",
        initial_url,
        "--width",
        &width.to_string(),
        "--height",
        &height.to_string(),
        "--download-dir",
        &download_dir.to_string_lossy(),
    ]);

    let effective_proxy = resolve_effective_proxy(proxy_override);
    if let Some(proxy) = effective_proxy {
        cmd.args(["--proxy", &proxy]);
    }
    if !ext_dirs.is_empty() {
        let joined = ext_dirs
            .iter()
            .filter_map(|p| validate_extension_dir(&p.to_string_lossy()).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            cmd.args(["--extensions", &joined]);
        }
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(BrowserError::Io)?;
    let stderr_buf = child.stderr.take().map(spawn_stderr_collector).unwrap_or_else(|| Arc::new(Mutex::new(String::new())));
    let stdout = child.stdout.take().ok_or_else(|| BrowserError::Cdp("akmux-cef-host stdout pipe missing".into()))?;

    let ready_slot: Arc<Mutex<Option<(u16, u16)>>> = Arc::new(Mutex::new(None));
    let ready_writer = ready_slot.clone();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(rest) = line.trim().strip_prefix("AKMUX_CEF_READY ") {
                let mut ctrl_p: Option<u16> = None;
                let mut cdp_p: Option<u16> = None;
                for tok in rest.split_whitespace() {
                    if let Some(v) = tok.strip_prefix("ctrl_port=") {
                        ctrl_p = v.parse().ok();
                    } else if let Some(v) = tok.strip_prefix("cdp_port=") {
                        cdp_p = v.parse().ok();
                    }
                }
                if let (Some(cp), Some(dp)) = (ctrl_p, cdp_p) {
                    if let Ok(mut g) = ready_writer.lock() {
                        *g = Some((cp, dp));
                    }
                }
            }
        }
    });

    let mut ports: Option<(u16, u16)> = None;
    for _ in 0..300 {
        if let Ok(Some(status)) = child.try_wait() {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let detail = summarize_stderr(&stderr_buf);
            if detail.is_empty() {
                return Err(BrowserError::Cdp(format!("akmux-cef-host exited early with {status}")));
            }
            return Err(BrowserError::Cdp(format!("akmux-cef-host exited early with {status}: {detail}")));
        }
        if let Ok(g) = ready_slot.lock() {
            if let Some(p) = *g {
                ports = Some(p);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let Some((ctrl_port, cdp_port)) = ports else {
        let _ = child.kill();
        let _ = child.wait();
        let detail = summarize_stderr(&stderr_buf);
        if detail.is_empty() {
            return Err(BrowserError::Cdp("akmux-cef-host did not emit AKMUX_CEF_READY within 15s".into()));
        }
        return Err(BrowserError::Cdp(format!("akmux-cef-host startup timed out: {detail}")));
    };

    let ctrl = match CefControlClient::connect(ctrl_port).await {
        Ok(c) => Arc::new(c),
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };

    // Wait briefly for the embedded CDP target list to become ready (non-fatal if CEF is still initializing first page).
    let mut page_ws = None;
    let mut page_target_id = None;
    if cdp_port > 0 {
        for _ in 0..50 {
            if let Ok(body) = http_get_loopback(cdp_port, "/json/list").await {
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&body) {
                    if let Some(page) = items.iter().find(|i| i.get("type").and_then(Value::as_str) == Some("page")) {
                        if let Some(ws) = page.get("webSocketDebuggerUrl").and_then(Value::as_str) {
                            page_ws = Some(ws.to_owned());
                            page_target_id = page.get("id").and_then(Value::as_str).map(ToOwned::to_owned);
                            break;
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }

    Ok(SpawnedCefHost {
        child,
        ctrl_port,
        cdp_port,
        page_ws,
        page_target_id,
        ctrl,
    })
}

/// Builds a `Command` for `akmux-cef-host` with proper CEF library preloading & RPATH.
pub(crate) fn build_cef_host_command(host_bin: &Path, cef_dir: &Path) -> Command
{
    let release_dir = cef_dir.join("Release");
    let mut cmd = Command::new(host_bin);
    crate::process_util::configure_std_background(&mut cmd);
    if release_dir.is_dir() {
        cmd.current_dir(&release_dir);
    }
    cmd.env("AKMUX_CEF_DIR", cef_dir);
    cmd.env("CHROMIUM_SKIP_GOOGLE_SECRETS", "1");

    #[cfg(target_os = "linux")]
    {
        let libcef = release_dir.join("libcef.so");
        if libcef.is_file() {
            let preload = match std::env::var("LD_PRELOAD") {
                Ok(existing) if !existing.trim().is_empty() => format!("{}:{}", libcef.display(), existing.trim()),
                _ => libcef.to_string_lossy().into_owned(),
            };
            cmd.env("LD_PRELOAD", preload);
        }
        let mut ld_parts = vec![release_dir.to_string_lossy().into_owned()];
        if let Ok(extra_rpath) = std::env::var("AKMUX_CHROMIUM_RPATH") {
            let trimmed = extra_rpath.trim();
            if !trimmed.is_empty() {
                ld_parts.push(trimmed.to_owned());
            }
        }
        if let Ok(existing) = std::env::var("LD_LIBRARY_PATH") {
            if !existing.trim().is_empty() {
                ld_parts.push(existing);
            }
        }
        cmd.env("LD_LIBRARY_PATH", ld_parts.join(":"));
        if let Some(fc_conf) = super::fonts::ensure_linux_browser_fontconfig() {
            cmd.env("FONTCONFIG_FILE", fc_conf);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = release_dir;
    }
    cmd
}

/// Launches a standalone Chrome-Style CEF window (used when opening `chrome://extensions` or
/// `chrome://password-manager/passwords` before an OSR sidebar session is active).
pub(crate) fn spawn_cef_chrome_window_standalone(cef_dir: &Path, profile_dir: &Path, url: &str, ext_dirs: &[PathBuf], download_dir: &Path) -> BrowserResult<Child>
{
    let host_bin = discover_cef_host_binary().ok_or_else(|| BrowserError::Cdp("akmux-cef-host helper binary not found next to akmuxd or in PATH".into()))?;
    ensure_linux_cef_resources_linked(cef_dir).map_err(BrowserError::Cdp)?;
    ensure_linux_elf_runtime_patched(&cef_dir.join("Release")).map_err(BrowserError::Cdp)?;
    let mut cmd = build_cef_host_command(&host_bin, cef_dir);
    cmd.env("XDG_DOWNLOAD_DIR", download_dir);
    cmd.args([
        "--cef-dir",
        &cef_dir.to_string_lossy(),
        "--profile-dir",
        &profile_dir.to_string_lossy(),
        "--download-dir",
        &download_dir.to_string_lossy(),
        "--chrome-window-url",
        url,
    ]);
    if !ext_dirs.is_empty() {
        let joined = ext_dirs
            .iter()
            .filter_map(|p| validate_extension_dir(&p.to_string_lossy()).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            cmd.args(["--extensions", &joined]);
        }
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map_err(BrowserError::Io)
}

fn resolve_effective_proxy(proxy_override: Option<&str>) -> Option<String>
{
    proxy_override
        .map(str::trim)
        .filter(|s| !s.is_empty() && validate_browser_proxy_url(s))
        .map(ToOwned::to_owned)
        .or_else(|| {
            ["AKMUX_BROWSER_PROXY", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
                .into_iter()
                .find_map(|k| std::env::var(k).ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| validate_browser_proxy_url(s))
        })
}

/// Fallback CDP launcher used ONLY when the user explicitly configured `chromium_path_override`.
pub(crate) async fn spawn_chromium_and_discover_page_ws(
    exe: &Path,
    profile_dir: &Path,
    ext_dirs: &[PathBuf],
    proxy_override: Option<&str>,
    download_dir: &Path,
) -> BrowserResult<(Child, u16, String)>
{
    let active_port_file = profile_dir.join("DevToolsActivePort");
    let _ = std::fs::remove_file(&active_port_file);

    if let Some(parent) = exe.parent() {
        ensure_linux_elf_runtime_patched(parent).map_err(BrowserError::Cdp)?;
    }

    let mut cmd = build_chromium_command(exe);
    cmd.env("XDG_DOWNLOAD_DIR", download_dir);
    #[cfg(target_os = "linux")]
    if let Some(fc_conf) = super::fonts::ensure_linux_browser_fontconfig() {
        cmd.env("FONTCONFIG_FILE", fc_conf);
    }
    cmd.env("CHROMIUM_SKIP_GOOGLE_SECRETS", "1")
        .args([
            "--headless=new",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu",
            "--disable-dev-shm-usage",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-component-update",
            "--disable-default-apps",
            "--disable-breakpad",
            "--disable-domain-reliability",
            "--no-pings",
            "--disable-features=OptimizationHints,MediaRouter,DialMediaRouteProvider,Translate",
            "--remote-debugging-port=0",
        ])
        .arg(format!("--user-data-dir={}", profile_dir.display()));
    if let Some(proxy) = resolve_effective_proxy(proxy_override) {
        cmd.arg(format!("--proxy-server={proxy}"));
    }
    if !ext_dirs.is_empty() {
        let joined = ext_dirs
            .iter()
            .filter_map(|p| validate_extension_dir(&p.to_string_lossy()).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            cmd.arg(format!("--load-extension={joined}"));
        }
    }
    cmd.args(["--", "about:blank"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(BrowserError::Io)?;
    let stderr_buf = child.stderr.take().map(spawn_stderr_collector).unwrap_or_else(|| Arc::new(Mutex::new(String::new())));

    let mut debug_port: Option<u16> = None;
    for _ in 0..160 {
        if let Ok(Some(status)) = child.try_wait() {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let detail = summarize_stderr(&stderr_buf);
            if detail.is_empty() {
                return Err(BrowserError::Cdp(format!("Chromium exited early with {status}")));
            }
            return Err(BrowserError::Cdp(format!("Chromium exited early with {status}: {detail}")));
        }
        if let Ok(contents) = std::fs::read_to_string(&active_port_file) {
            if let Some(first_line) = contents.lines().next() {
                if let Ok(port) = first_line.trim().parse::<u16>() {
                    debug_port = Some(port);
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let Some(port) = debug_port else {
        let _ = child.kill();
        let _ = child.wait();
        let detail = summarize_stderr(&stderr_buf);
        if detail.is_empty() {
            return Err(BrowserError::Cdp("Chromium did not write DevToolsActivePort".into()));
        }
        return Err(BrowserError::Cdp(format!("Chromium did not write DevToolsActivePort: {detail}")));
    };

    for _ in 0..40 {
        if let Ok(body) = http_get_loopback(port, "/json/list").await {
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&body) {
                if let Some(ws) = items
                    .iter()
                    .find(|i| i.get("type").and_then(Value::as_str) == Some("page"))
                    .and_then(|i| i.get("webSocketDebuggerUrl").and_then(Value::as_str))
                {
                    return Ok((child, port, ws.to_owned()));
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let _ = child.kill();
    let _ = child.wait();
    let detail = summarize_stderr(&stderr_buf);
    if detail.is_empty() {
        Err(BrowserError::Cdp("no page target found in Chromium /json/list".into()))
    } else {
        Err(BrowserError::Cdp(format!("no page target found in Chromium /json/list: {detail}")))
    }
}

pub(crate) async fn http_get_loopback(port: u16, path: &str) -> BrowserResult<String>
{
    let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    let mut stream = tokio::time::timeout_at(deadline, TcpStream::connect(("127.0.0.1", port)))
        .await
        .map_err(|_| BrowserError::Cdp("loopback HTTP connect timed out".into()))??;
    let _ = stream.set_nodelay(true);
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    tokio::time::timeout_at(deadline, stream.write_all(req.as_bytes()))
        .await
        .map_err(|_| BrowserError::Cdp("loopback HTTP write timed out".into()))??;

    // Parse HTTP/1.1 framing (`Content-Length` / `Transfer-Encoding: chunked`) so keep-alive
    // servers like Chromium/CEF DevTools return in <1ms instead of stalling until timeout (`#2`).
    let mut raw = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if raw.len() > 64 * 1024 {
            return Err(BrowserError::Cdp("loopback HTTP header exceeded limit".into()));
        }
        let n = tokio::time::timeout_at(deadline, stream.read(&mut tmp))
            .await
            .map_err(|_| BrowserError::Cdp("loopback HTTP header read timed out".into()))??;
        if n == 0 {
            let text = String::from_utf8_lossy(&raw);
            let body = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or(&text);
            return Ok(body.to_owned());
        }
        raw.extend_from_slice(&tmp[..n]);
    };

    let header_str = String::from_utf8_lossy(&raw[..header_end]);
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in header_str.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().ok();
            } else if k.trim().eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
    }

    if let Some(len) = content_length {
        let target_total = header_end.saturating_add(len.min(4 * 1024 * 1024));
        while raw.len() < target_total {
            let n = match tokio::time::timeout_at(deadline, stream.read(&mut tmp)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => n,
                Ok(Err(e)) => return Err(BrowserError::Io(e)),
            };
            raw.extend_from_slice(&tmp[..n]);
        }
        let end = target_total.min(raw.len());
        return Ok(String::from_utf8_lossy(&raw[header_end..end]).into_owned());
    }

    if chunked {
        while !raw[header_end..].windows(5).any(|w| w == b"0\r\n\r\n") && raw.len() < 4 * 1024 * 1024 {
            let n = match tokio::time::timeout_at(deadline, stream.read(&mut tmp)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => n,
                Ok(Err(e)) => return Err(BrowserError::Io(e)),
            };
            raw.extend_from_slice(&tmp[..n]);
        }
        return Ok(decode_http_chunked(&raw[header_end..]));
    }

    let _ = tokio::time::timeout_at(deadline, stream.read_to_end(&mut raw)).await;
    Ok(String::from_utf8_lossy(&raw[header_end..]).into_owned())
}

fn decode_http_chunked(mut data: &[u8]) -> String
{
    let mut out = Vec::new();
    while let Some(pos) = data.windows(2).position(|w| w == b"\r\n") {
        let size_str = String::from_utf8_lossy(&data[..pos]);
        let hex = size_str.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(hex, 16) else { break };
        data = &data[pos + 2..];
        if len == 0 || data.len() < len {
            break;
        }
        out.extend_from_slice(&data[..len]);
        data = &data[len..];
        if data.starts_with(b"\r\n") {
            data = &data[2..];
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
