use std::io::Read;
use std::process::Stdio;

use akmux_protocol::{RpcError, RpcErrorCode};

/// Downloads an HTTPS (or localhost HTTP) binary payload up to `max_bytes` using `curl`
/// with a default 30-second timeout.
pub fn download_https_bytes(raw_url: &str, max_bytes: usize) -> Result<Vec<u8>, RpcError>
{
    download_https_bytes_with_timeout(raw_url, max_bytes, 30)
}

/// Downloads an HTTPS (or localhost HTTP) binary payload up to `max_bytes` using `curl`
/// with an explicit timeout (`timeout_secs`), safely rejecting non-HTTP(S) schemes,
/// HTTPS->HTTP redirect downgrades, shell injection, and unbounded chunked-encoding OOM bombs.
pub fn download_https_bytes_with_timeout(raw_url: &str, max_bytes: usize, timeout_secs: u64) -> Result<Vec<u8>, RpcError>
{
    let timeout_str = timeout_secs.clamp(2, 120).to_string();
    let parsed = url::Url::parse(raw_url.trim()).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid URL: {e}")))?;
    let is_localhost_http = match parsed.scheme() {
        "https" => false,
        "http" => {
            let host = parsed.host_str().unwrap_or("");
            if !matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1") {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "remote downloads require HTTPS"));
            }
            true
        }
        other => {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("unsupported download scheme `{other}`")));
        }
    };
    let mut cmd = crate::process_util::std_background_command("curl");
    if is_localhost_http {
        cmd.args(["-fsS", "--max-time", &timeout_str, "--max-filesize", &max_bytes.to_string(), "--proto", "=http,https", "--"]);
    } else {
        cmd.args([
            "-fsSL",
            "--max-redirs",
            "5",
            "--max-time",
            &timeout_str,
            "--max-filesize",
            &max_bytes.to_string(),
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--",
        ]);
    }
    let mut child = cmd
        .arg(parsed.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to run curl: {e}")))?;

    let mut stdout_buf = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let mut limited = stdout.take((max_bytes as u64).saturating_add(1));
        limited
            .read_to_end(&mut stdout_buf)
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("read download failed: {e}")))?;
        if stdout_buf.len() > max_bytes {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "downloaded file exceeds size limit"));
        }
    }
    let mut stderr_buf = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let _ = stderr.take(16 * 1024).read_to_end(&mut stderr_buf);
    }
    let status = child.wait().map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("curl wait failed: {e}")))?;
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_buf).trim().to_owned();
        return Err(RpcError::new(
            RpcErrorCode::Internal,
            if stderr.is_empty() {
                "download failed".into()
            } else {
                format!("download failed: {stderr}")
            },
        ));
    }
    Ok(stdout_buf)
}
