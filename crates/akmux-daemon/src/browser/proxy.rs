//! Loopback-only HTTP reverse proxy and local development server port discovery.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use super::types::{BrowserError, BrowserResult};
use super::BrowserManager;

impl BrowserManager
{
    pub fn discover_listening_ports(worktree_port: Option<u16>) -> Vec<u16>
    {
        let mut candidates = Vec::new();
        if let Some(p) = worktree_port {
            candidates.push(p);
        }
        for p in [3000u16, 4173, 5173, 8000, 8080] {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        candidates
            .into_iter()
            .filter(|&port| {
                let addr = SocketAddr::from(([127, 0, 0, 1], port));
                std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(35)).is_ok()
            })
            .collect()
    }

    /// Starts an HTTP-only local reverse proxy bound **STRICTLY to `127.0.0.1:0`**
    /// (never `0.0.0.0`), rejecting internal daemon/CDP/MCP ports and non-loopback `Host` headers.
    pub async fn open_local_proxy(&self, session_id: &str, target_port: u16) -> BrowserResult<String>
    {
        if target_port == 0 {
            return Err(BrowserError::Invalid("target_port must be non-zero".into()));
        }
        if self.inner.blocked_proxy_ports.lock().is_ok_and(|set| set.contains(&target_port)) {
            return Err(BrowserError::OriginBlocked(format!("refusing to proxy internal daemon/CDP/MCP port {target_port}")));
        }
        let rt = self.get_runtime(session_id)?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let local_addr = listener.local_addr()?;
        debug_assert!(local_addr.ip().is_loopback(), "local proxy MUST bind strictly to 127.0.0.1");

        let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
        let url = format!("http://127.0.0.1:{}/", local_addr.port());

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accept = listener.accept() => {
                        let Ok((inbound, _)) = accept else { break };
                        tokio::spawn(async move {
                            let _ = proxy_loopback_http(inbound, target_port).await;
                        });
                    }
                }
            }
        });

        let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
        if let Some(prev) = st.proxy_shutdown.replace(stop_tx) {
            let _ = prev.send(());
        }
        st.info.local_proxy_url = Some(url.clone());
        Ok(url)
    }
}

/// Validates HTTP request line & loopback `Host` header (mitigates DNS rebinding / non-HTTP protocol smuggling)
/// before relaying traffic to `127.0.0.1:<target_port>`.
async fn proxy_loopback_http(mut inbound: TcpStream, target_port: u16) -> std::io::Result<()>
{
    let mut head_buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = head_buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if head_buf.len() >= 16 * 1024 {
            let _ = inbound.write_all(b"HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n").await;
            return Ok(());
        }
        let n = inbound.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        head_buf.extend_from_slice(&tmp[..n]);
    };

    let header_text = String::from_utf8_lossy(&head_buf[..header_end]);
    let mut lines = header_text.lines();
    let req_line = lines.next().unwrap_or("");
    let valid_method = ["GET ", "POST ", "PUT ", "DELETE ", "PATCH ", "HEAD ", "OPTIONS "].iter().any(|m| req_line.starts_with(m));
    let host_ok = lines.any(|line| {
        let Some((k, v)) = line.split_once(':') else { return false };
        if !k.eq_ignore_ascii_case("host") {
            return false;
        }
        let host_only = v.trim().split(':').next().unwrap_or("").to_ascii_lowercase();
        matches!(host_only.as_str(), "127.0.0.1" | "localhost")
    });
    if !valid_method || !host_ok {
        let _ = inbound.write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n").await;
        return Ok(());
    }

    let mut outbound = TcpStream::connect(("127.0.0.1", target_port)).await?;
    outbound.write_all(&head_buf).await?;
    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
    Ok(())
}
