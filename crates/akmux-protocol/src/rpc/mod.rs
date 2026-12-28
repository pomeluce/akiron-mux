//! Typed JSON-RPC request/response/event protocol shared across Host daemon, Desktop, and Mobile.

mod event;
mod params_session;
mod params_workspace;
mod request;
mod response;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::{DiagnosticCode, HostId};

pub use event::*;
pub use params_session::*;
pub use params_workspace::*;
pub use request::*;
pub use response::*;

pub const PROTOCOL_VERSION: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RpcId
{
    Number(i64),
    String(String),
}

/// Best-effort extraction of `"id"` from a raw JSON RPC request payload when full
/// `RpcRequestEnvelope` deserialization fails (e.g., an unknown method from a newer client),
/// so callers receive an immediate `InvalidRequest` error instead of timing out.
pub fn extract_rpc_id(payload: &[u8]) -> RpcId
{
    serde_json::from_slice::<Value>(payload)
        .ok()
        .and_then(|v| v.get("id").cloned())
        .and_then(|id_val| serde_json::from_value::<RpcId>(id_val).ok())
        .unwrap_or(RpcId::Number(0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RpcErrorCode
{
    InvalidRequest,
    NotFound,
    Conflict,
    Unauthorized,
    VaultLocked,
    Unsupported,
    Timeout,
    Cancelled,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError
{
    pub code: RpcErrorCode,
    pub message: String,
    #[serde(default)]
    pub diagnostic: Option<DiagnosticCode>,
}

impl RpcError
{
    pub fn new(code: RpcErrorCode, message: impl Into<String>) -> Self
    {
        Self {
            code,
            message: message.into(),
            diagnostic: None,
        }
    }

    pub fn with_diagnostic(mut self, diagnostic: DiagnosticCode) -> Self
    {
        self.diagnostic = Some(diagnostic);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcRequestEnvelope
{
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    pub id: RpcId,
    pub request: RpcRequest,
}

fn default_protocol_version() -> u32
{
    PROTOCOL_VERSION
}

pub(super) fn default_true_rpc() -> bool
{
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcResponseEnvelope
{
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    pub id: RpcId,
    #[serde(default)]
    pub result: Option<RpcResponse>,
    #[serde(default)]
    pub error: Option<RpcError>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcEventEnvelope
{
    pub event_seq: u64,
    pub host_id: HostId,
    pub timestamp: String,
    pub event: RpcEvent,
}
