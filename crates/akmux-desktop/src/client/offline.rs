//! Honest empty offline `HostClient` fallback when local `akmuxd` cannot be reached.
//!
//! Guarantees production builds NEVER silently display seeded test/demo data (`v3 架构讨论与日常总结`,
//! fake projects, or fake paired devices) when the local daemon fails to start.

use akmux_protocol::*;

use super::HostClient;

pub struct DisconnectedHostAdapter
{
    info: HostInfo,
    reason: String,
}

impl DisconnectedHostAdapter
{
    pub fn local_offline(reason: impl Into<String>) -> Self
    {
        let reason = reason.into();
        let info = HostInfo {
            host_id: "local".into(),
            display_name: "Local".into(),
            kind: HostKind::Local,
            status: HostStatus::Offline,
            transport: TransportMode::LocalIpc,
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            home_dir: dirs::home_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            general_root_dir: String::new(),
            daemon_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: PROTOCOL_VERSION,
            distribution: None,
            latency_ms: None,
            status_reason: Some(reason.clone()),
            enabled_agents: Vec::new(),
            registered_agents: AgentDescriptor::builtin_all(),
        };
        Self { info, reason }
    }
}

impl HostClient for DisconnectedHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.info.clone()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        match request {
            RpcRequest::HostGetInfo => Ok(RpcResponse::HostInfo(Box::new(self.info.clone()))),
            RpcRequest::GetEnabledAgents => Ok(RpcResponse::EnabledAgents(Vec::new())),
            RpcRequest::ListSessionGroups => Ok(RpcResponse::SessionGroups(Vec::new())),
            RpcRequest::ListProjects => Ok(RpcResponse::Projects(Vec::new())),
            RpcRequest::ListThreads { .. } => Ok(RpcResponse::Threads(Vec::new())),
            RpcRequest::ListAuthorizedDevices => Ok(RpcResponse::AuthorizedDevices(Vec::new())),
            RpcRequest::ListScheduledTasks => Ok(RpcResponse::ScheduledTasks(Vec::new())),
            RpcRequest::ListAutomationInbox => Ok(RpcResponse::AutomationInbox(Vec::new())),
            RpcRequest::ListProviderSnapshots { .. } => Ok(RpcResponse::ProviderSnapshots(Vec::new())),
            RpcRequest::ListSkills { .. } => Ok(RpcResponse::Skills(Vec::new())),
            RpcRequest::DaemonShutdown => Ok(RpcResponse::Ok),
            _ => Err(RpcError::new(RpcErrorCode::Internal, format!("local akmuxd offline: {}", self.reason))),
        }
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        Vec::new()
    }
}
