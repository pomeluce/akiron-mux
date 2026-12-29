//! Two-phase Host startup snapshot fetchers executed off the GPUI UI thread (`#7`).

use akmux_protocol::*;

use crate::client::HostClient;

/// Fast Phase-1 startup snapshot fetched off the UI thread so the left sidebar renders immediately (`#7`).
pub struct StartupSidebarSnapshot
{
    pub host_info: Option<HostInfo>,
    pub enabled_agents: Option<Vec<AgentKind>>,
    pub session_groups: Vec<SessionGroup>,
    pub projects: Vec<Project>,
    pub threads: Vec<ThreadSummary>,
    pub workspace_settings: Option<HostWorkspaceSettings>,
    pub daemon_outdated: bool,
}

/// Deferred Phase-2 background warmup snapshot (providers, automations, skills, models, slash commands, `#7`).
pub struct StartupDeferredSnapshot
{
    pub vault_status: Option<HostVaultStatus>,
    pub provider_snapshots: Option<Vec<AgentProviderSnapshot>>,
    pub authorized_devices: Option<Vec<AuthorizedDeviceInfo>>,
    pub scheduled_tasks: Option<Vec<ScheduledTask>>,
    pub automation_inbox: Option<Vec<AutomationInboxItem>>,
    pub skills: Option<Vec<SkillEntryDto>>,
    pub agy_model_config: Option<AntigravityGlobalModelConfig>,
    pub browser_runtime_status: Option<BrowserRuntimeStatus>,
    pub agent_models: Option<(AgentKind, Vec<AgentModelInfo>)>,
    pub slash_commands: Option<(AgentKind, Option<String>, Vec<SlashCommandInfo>)>,
}

pub fn fetch_startup_sidebar_snapshot(client: &dyn HostClient) -> Result<StartupSidebarSnapshot, RpcError>
{
    let mut host_info = None;
    let mut enabled_agents = None;
    if let Ok(RpcResponse::HostInfo(hi)) = client.call(RpcRequest::HostGetInfo) {
        enabled_agents = Some(hi.enabled_agents.clone());
        host_info = Some(*hi);
    } else if let Ok(RpcResponse::EnabledAgents(agents)) = client.call(RpcRequest::GetEnabledAgents) {
        enabled_agents = Some(agents);
    }
    let session_groups = match client.call(RpcRequest::ListSessionGroups)? {
        RpcResponse::SessionGroups(g) => g,
        _ => Vec::new(),
    };
    let projects = match client.call(RpcRequest::ListProjects)? {
        RpcResponse::Projects(p) => p,
        _ => Vec::new(),
    };
    let threads = match client.call(RpcRequest::ListThreads { include_archived: false })? {
        RpcResponse::Threads(t) => t,
        _ => Vec::new(),
    };
    let mut daemon_outdated = false;
    let workspace_settings = match client.call(RpcRequest::GetHostWorkspaceSettings) {
        Ok(RpcResponse::HostWorkspaceSettings(ws)) => Some(*ws),
        Err(err) if err.code == RpcErrorCode::InvalidRequest => {
            daemon_outdated = true;
            None
        }
        _ => None,
    };
    Ok(StartupSidebarSnapshot {
        host_info,
        enabled_agents,
        session_groups,
        projects,
        threads,
        workspace_settings,
        daemon_outdated,
    })
}

pub fn fetch_startup_deferred_snapshot(
    client: &dyn HostClient,
    enabled_agents: &[AgentKind],
    active_agent: Option<AgentKind>,
    cwd: Option<String>,
    daemon_outdated: bool,
) -> StartupDeferredSnapshot
{
    let vault_status = match client.call(RpcRequest::GetHostVaultStatus) {
        Ok(RpcResponse::HostVaultStatus(v)) => Some(v),
        _ => None,
    };
    let provider_snapshots = match client.call(RpcRequest::ListProviderSnapshots { refresh_detection: false }) {
        Ok(RpcResponse::ProviderSnapshots(s)) => Some(s),
        _ => None,
    };
    let authorized_devices = match client.call(RpcRequest::ListAuthorizedDevices) {
        Ok(RpcResponse::AuthorizedDevices(d)) => Some(d),
        _ => None,
    };
    let scheduled_tasks = match client.call(RpcRequest::ListScheduledTasks) {
        Ok(RpcResponse::ScheduledTasks(t)) => Some(t),
        _ => None,
    };
    let automation_inbox = match client.call(RpcRequest::ListAutomationInbox) {
        Ok(RpcResponse::AutomationInbox(i)) => Some(i),
        _ => None,
    };
    let mut skills = None;
    let mut agy_model_config = None;
    let mut browser_runtime_status = None;
    let mut agent_models = None;
    let mut slash_commands = None;
    if !daemon_outdated {
        if let Ok(RpcResponse::Skills(list)) = client.call(RpcRequest::ListSkills { cwd: cwd.clone() }) {
            skills = Some(list);
        }
        if enabled_agents.contains(&AgentKind::Antigravity) {
            if let Ok(RpcResponse::AntigravityModelConfig(cfg)) = client.call(RpcRequest::GetAntigravityModelConfig) {
                agy_model_config = Some(cfg);
            }
        }
        if let Ok(RpcResponse::BrowserRuntimeStatus(st)) = client.call(RpcRequest::GetBrowserRuntimeStatus) {
            browser_runtime_status = Some(st);
        }
        if let Some(agent) = active_agent.filter(|a| enabled_agents.contains(a)) {
            if let Ok(RpcResponse::AgentModels(m)) = client.call(RpcRequest::ListAgentModels { agent }) {
                agent_models = Some((agent, m));
            }
            if let Ok(RpcResponse::SlashCommands(cmds)) = client.call(RpcRequest::ListSlashCommands(ListSlashCommandsParams { agent, cwd: cwd.clone() })) {
                slash_commands = Some((agent, cwd, cmds));
            }
        }
    }
    StartupDeferredSnapshot {
        vault_status,
        provider_snapshots,
        authorized_devices,
        scheduled_tasks,
        automation_inbox,
        skills,
        agy_model_config,
        browser_runtime_status,
        agent_models,
        slash_commands,
    }
}
