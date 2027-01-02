//! Shared ACP (Agent Client Protocol) JSON-RPC helpers reusable across Antigravity,
//! OpenCode, Gemini CLI, and future ACP-compliant coding Agents (`ADR-0001`).

use std::sync::Arc;

use akmux_protocol::ApprovalPermissionMode;
use serde_json::{json, Value};

use crate::drivers::jsonrpc::{JsonRpcStdioProcess, SESSION_BOOTSTRAP_RPC_TIMEOUT};
use crate::drivers::{DriverError, McpHttpEndpoint};

/// Maps AkironMux's 4-tier `ApprovalPermissionMode` to the ACP `modeId`.
///
/// Interactive non-Plan modes run ACP in `"default"` so the CLI delegates edits/commands through
/// `session/request_permission` where `agents::shared::permissions` enforces 0ms bidirectional switching.
pub fn acp_mode_id_for_permission(mode: ApprovalPermissionMode) -> &'static str
{
    match mode {
        ApprovalPermissionMode::Plan => "plan",
        ApprovalPermissionMode::Ask | ApprovalPermissionMode::AutoEdit | ApprovalPermissionMode::FullAccess => "default",
    }
}

/// Formats scoped Host MCP HTTP endpoints into the standard ACP `mcpServers` payload.
pub fn build_acp_mcp_servers(endpoints: &[McpHttpEndpoint]) -> Value
{
    Value::Array(
        endpoints
            .iter()
            .map(|ep| {
                json!({
                    "name": ep.name,
                    "type": "http",
                    "url": ep.url,
                    "headers": [{ "name": "Authorization", "value": format!("Bearer {}", ep.bearer_token) }]
                })
            })
            .collect(),
    )
}

/// Performs the standard ACP `initialize` handshake over a spawned `JsonRpcStdioProcess`.
pub async fn acp_initialize(process: &Arc<JsonRpcStdioProcess>) -> Result<Value, DriverError>
{
    process
        .request_with_timeout(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false
                },
                "clientInfo": {
                    "name": "akmux",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
            SESSION_BOOTSTRAP_RPC_TIMEOUT,
        )
        .await
}

/// Creates a new ACP session (`session/new`) and returns its canonical `sessionId`.
pub async fn acp_session_new(process: &Arc<JsonRpcStdioProcess>, cwd: &str, mcp_endpoints: &[McpHttpEndpoint]) -> Result<String, DriverError>
{
    let res = process
        .request_with_timeout(
            "session/new",
            json!({
                "cwd": cwd,
                "mcpServers": build_acp_mcp_servers(mcp_endpoints),
            }),
            SESSION_BOOTSTRAP_RPC_TIMEOUT,
        )
        .await?;
    res["sessionId"]
        .as_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| DriverError::Protocol("ACP session/new missing sessionId".into()))
}

/// Resumes an existing ACP session (`session/load`).
pub async fn acp_session_load(process: &Arc<JsonRpcStdioProcess>, session_id: &str, cwd: &str, mcp_endpoints: &[McpHttpEndpoint]) -> Result<Value, DriverError>
{
    process
        .request_with_timeout(
            "session/load",
            json!({
                "sessionId": session_id,
                "cwd": cwd,
                "mcpServers": build_acp_mcp_servers(mcp_endpoints),
            }),
            SESSION_BOOTSTRAP_RPC_TIMEOUT,
        )
        .await
}

/// Sends an ACP `session/cancel` notification for an active session.
pub async fn acp_session_cancel(process: &Arc<JsonRpcStdioProcess>, session_id: &str) -> Result<(), DriverError>
{
    process.notify("session/cancel", Some(json!({ "sessionId": session_id }))).await
}
