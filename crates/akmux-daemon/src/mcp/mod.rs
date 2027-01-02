//! Local Loopback HTTP JSON-RPC 2.0 MCP Server harness (`127.0.0.1:0` + Bearer token)
//! hosting both the Scoped **Browser MCP Server** (Step 2.4) and the Read-Only
//! **Workspace Inspection MCP Server** (Step 2.5).

pub mod browser_mcp;
pub mod config;
pub mod workspace_mcp;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::drivers::{BoxFuture, McpHttpEndpoint};

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;

pub trait McpToolHandler: Send + Sync
{
    fn server_name(&self) -> &'static str;
    fn list_tools(&self) -> Vec<Value>;
    fn call_tool(&self, name: &str, args: Value) -> BoxFuture<'_, Result<Value, (i64, String)>>;
}

/// Ephemeral loopback-only (`127.0.0.1`) HTTP MCP endpoint with Bearer token authentication.
pub struct LocalMcpHttpServer
{
    name: String,
    url: String,
    token: String,
    port: u16,
    shutdown: Option<oneshot::Sender<()>>,
}

impl LocalMcpHttpServer
{
    pub async fn start(handler: Arc<dyn McpToolHandler>) -> std::io::Result<Self>
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        let token = uuid::Uuid::new_v4().to_string();
        let expected_auth = format!("Bearer {token}");
        let name = handler.server_name().to_owned();
        let url = format!("http://127.0.0.1:{}/mcp", addr.port());
        let (stop_tx, mut stop_rx) = oneshot::channel();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accept = listener.accept() => {
                        let Ok((mut stream, _)) = accept else { break };
                        let h = handler.clone();
                        let auth = expected_auth.clone();
                        tokio::spawn(async move {
                            let _ = tokio::time::timeout(Duration::from_secs(120), handle_http_mcp(&mut stream, h, &auth)).await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            name,
            url,
            token,
            port: addr.port(),
            shutdown: Some(stop_tx),
        })
    }

    pub fn url(&self) -> &str
    {
        &self.url
    }

    pub fn port(&self) -> u16
    {
        self.port
    }

    pub fn bearer_token(&self) -> &str
    {
        &self.token
    }

    pub fn endpoint(&self) -> McpHttpEndpoint
    {
        McpHttpEndpoint {
            name: self.name.clone(),
            url: self.url.clone(),
            bearer_token: self.token.clone(),
        }
    }
}

impl Drop for LocalMcpHttpServer
{
    fn drop(&mut self)
    {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> std::io::Result<Option<(String, Vec<u8>)>>
{
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if raw.len() >= MAX_HTTP_HEADER_BYTES {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "HTTP header exceeds limit"));
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        raw.extend_from_slice(&chunk[..n]);
    };

    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let content_length = head
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    if content_length > MAX_HTTP_BODY_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "HTTP body exceeds 1 MiB limit"));
    }

    let mut body = raw[header_end + 4..].to_vec();
    while body.len() < content_length {
        let to_read = (content_length - body.len()).min(chunk.len());
        let n = stream.read(&mut chunk[..to_read]).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Ok(Some((head, body)))
}

async fn handle_http_mcp(stream: &mut tokio::net::TcpStream, handler: Arc<dyn McpToolHandler>, expected_auth: &str) -> std::io::Result<()>
{
    let Some((head, body_bytes)) = read_http_request(stream).await? else {
        return Ok(());
    };

    // Enforce per-session Bearer token authentication on loopback MCP endpoint
    let authorized = head.lines().any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.eq_ignore_ascii_case("authorization") && v.trim() == expected_auth
        } else {
            false
        }
    });
    if !authorized {
        return write_http_response(stream, 401, r#"{"error":"unauthorized"}"#).await;
    }

    let req: Value = match serde_json::from_slice(&body_bytes) {
        Ok(v) => v,
        Err(e) => {
            let err = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } });
            return write_http_response(stream, 200, &err.to_string()).await;
        }
    };

    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": handler.server_name(), "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "tools": {} }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": handler.list_tools() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match handler.call_tool(name, args).await {
                Ok(result) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": result.to_string() }]
                    }
                }),
                Err((code, message)) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": code, "message": akmux_config::core::redaction::redact_text(&message) }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {other}") }
        }),
    };

    write_http_response(stream, 200, &resp.to_string()).await
}

async fn write_http_response(stream: &mut tokio::net::TcpStream, status: u16, body: &str) -> std::io::Result<()>
{
    let status_text = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await
}
