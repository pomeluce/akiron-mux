//! Settings controllers: Enabled Agents gate, MCP servers, Managed Worktrees, Host Workspace & Push Test.

mod local_secrets;
mod plugins_skills;
mod providers;

pub(crate) use local_secrets::default_local_credentials;

use std::sync::Arc;

use akmux_protocol::*;

use crate::client::HostClient;
use crate::state::WorkspaceState;

impl WorkspaceState
{
    // ---- Enabled Agents Gate (`ST-PROV-04`) ----

    pub fn is_agent_enabled(&self, agent: AgentKind) -> bool
    {
        self.enabled_agents.contains(&agent)
    }

    pub fn set_enabled_agents(&mut self, agents: Vec<AgentKind>) -> Result<Vec<AgentKind>, RpcError>
    {
        let client = self
            .clients
            .get(&self.settings_provider_host_id)
            .cloned()
            .or_else(|| self.active_client())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no target host"))?;
        let res = client.call(RpcRequest::SetEnabledAgents { agents });
        match self.record_error(res)? {
            RpcResponse::EnabledAgents(updated) => {
                let is_active_host = self.settings_provider_host_id == self.active_host_id;
                if let Some(h) = self.hosts.iter_mut().find(|h| h.host_id == self.settings_provider_host_id) {
                    h.enabled_agents = updated.clone();
                }
                for snap in &mut self.provider_snapshots {
                    snap.enabled = updated.contains(&snap.agent);
                }
                if is_active_host {
                    self.enabled_agents = updated.clone();
                    if let Ok(RpcResponse::Threads(threads)) = client.call(RpcRequest::ListThreads { include_archived: false }) {
                        self.threads = threads;
                    }
                    if let Some(active) = &self.active_thread {
                        if !self.enabled_agents.contains(&active.summary.agent) {
                            self.active_thread = None;
                            self.close_active_sidebar_and_reset();
                        }
                    }
                    if let Some(side) = &self.side_chat_thread {
                        if !self.enabled_agents.contains(&side.summary.agent) {
                            self.side_chat_thread = None;
                        }
                    }
                    self.reconcile_draft_agent_and_model();
                    let _ = self.refresh_skills();
                    let _ = self.refresh_mcp_servers();
                    let _ = self.refresh_automations();
                    if let Some(agent) = self.selected_composer_agent() {
                        let _ = self.refresh_agent_models(agent);
                        let _ = self.refresh_slash_commands(agent);
                    } else {
                        self.slash_commands.clear();
                    }
                }
                Ok(updated)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected SetEnabledAgents response")),
        }
    }

    pub fn toggle_agent_enabled(&mut self, agent: AgentKind, enabled: bool) -> Result<Vec<AgentKind>, RpcError>
    {
        let mut next: Vec<AgentKind> = self
            .hosts
            .iter()
            .find(|h| h.host_id == self.settings_provider_host_id)
            .map(|h| h.enabled_agents.clone())
            .unwrap_or_else(|| self.enabled_agents.clone());
        if enabled {
            if !next.contains(&agent) {
                next.push(agent);
            }
        } else {
            next.retain(|a| *a != agent);
        }
        self.set_enabled_agents(next)
    }

    pub(super) fn plugins_client(&self) -> Result<Arc<dyn HostClient>, RpcError>
    {
        self.clients
            .get(&self.skills_host_id)
            .cloned()
            .or_else(|| self.active_client())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no target host"))
    }

    // ---- MCP Servers & Managed Worktrees (`9e`, `9j`) ----

    pub fn refresh_mcp_servers(&mut self) -> Result<Vec<McpServerDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::McpServers(list) = self.record_error(client.call(RpcRequest::ListMcpServers))? {
            self.mcp_servers = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_mcp_server(
        &mut self,
        agent: AgentKind,
        name: String,
        transport: McpTransportKind,
        command: Option<String>,
        args: Vec<String>,
        url: Option<String>,
        enabled: bool,
    ) -> Result<Vec<McpServerDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::McpServers(list) = self.record_error(client.call(RpcRequest::SaveMcpServer(Box::new(SaveMcpServerParams {
            agent,
            name,
            transport,
            command,
            args,
            url,
            enabled,
        }))))? {
            self.mcp_servers = list.clone();
            return Ok(list);
        }
        Ok(self.mcp_servers.clone())
    }

    pub fn toggle_mcp_server(&mut self, agent: AgentKind, name: &str, enabled: bool) -> Result<Vec<McpServerDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::McpServers(list) = self.record_error(client.call(RpcRequest::ToggleMcpServer(ToggleMcpServerParams {
            agent,
            name: name.to_owned(),
            enabled,
        })))? {
            self.mcp_servers = list.clone();
            return Ok(list);
        }
        Ok(self.mcp_servers.clone())
    }

    pub fn delete_mcp_server(&mut self, agent: AgentKind, name: &str) -> Result<Vec<McpServerDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::McpServers(list) = self.record_error(client.call(RpcRequest::DeleteMcpServer(DeleteMcpServerParams { agent, name: name.to_owned() })))? {
            self.mcp_servers = list.clone();
            return Ok(list);
        }
        Ok(self.mcp_servers.clone())
    }

    pub fn refresh_all_worktrees(&mut self) -> Result<Vec<WorktreeInfo>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::Worktrees(list) = self.record_error(client.call(RpcRequest::ListAllWorktrees))? {
            self.managed_worktrees = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn merge_managed_worktree(&mut self, worktree_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.record_error(client.call(RpcRequest::GitMergeWorktree {
            worktree_id: worktree_id.to_owned(),
        }))?;
        let _ = self.refresh_all_worktrees();
        Ok(())
    }

    pub fn handoff_managed_worktree(&mut self, worktree_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.record_error(client.call(RpcRequest::HandoffWorktreeToLocal {
            worktree_id: worktree_id.to_owned(),
        }))?;
        let _ = self.refresh_all_worktrees();
        Ok(())
    }

    pub fn remove_managed_worktree(&mut self, worktree_id: &str, force: bool) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.record_error(client.call(RpcRequest::RemoveWorktree(RemoveWorktreeParams {
            worktree_id: worktree_id.to_owned(),
            force,
        })))?;
        let _ = self.refresh_all_worktrees();
        Ok(())
    }

    // ---- Host Workspace Settings & Push Test (`ST-WS-*`, `ST-AUTO-*`) ----

    pub fn refresh_host_workspace_settings(&mut self) -> Result<HostWorkspaceSettings, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::HostWorkspaceSettings(ws) = self.record_error(client.call(RpcRequest::GetHostWorkspaceSettings))? {
            self.host_workspace_settings = (*ws).clone();
            return Ok(*ws);
        }
        Ok(self.host_workspace_settings.clone())
    }

    pub fn save_host_workspace_settings(&mut self, settings: HostWorkspaceSettings) -> Result<HostWorkspaceSettings, RpcError>
    {
        let prev_default_agent = self.host_workspace_settings.default_agent;
        let prev_default_perm = self.host_workspace_settings.default_permission_mode;
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::HostWorkspaceSettings(saved) = self.record_error(client.call(RpcRequest::SaveHostWorkspaceSettings { settings: Box::new(settings) }))? {
            self.host_workspace_settings = (*saved).clone();
            if self.host_workspace_settings.default_permission_mode != prev_default_perm {
                self.new_thread_draft.permission_mode = self.host_workspace_settings.default_permission_mode;
            }
            if self.host_workspace_settings.default_agent != prev_default_agent && self.new_thread_draft.text.is_empty() {
                self.reset_new_thread_draft_to_default_agent();
                if let Some(agent) = self.new_thread_draft.agent {
                    if !self.agent_models.contains_key(&agent) {
                        let _ = self.refresh_agent_models(agent);
                    }
                    let _ = self.ensure_slash_commands_loaded(agent);
                }
            }
            return Ok(*saved);
        }
        Ok(self.host_workspace_settings.clone())
    }

    pub fn send_test_push(&mut self) -> Result<String, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        match self.record_error(client.call(RpcRequest::SendTestPush))? {
            RpcResponse::PushTestResult { detail, .. } => {
                self.last_push_test_result = Some(detail.clone());
                Ok(detail)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected SendTestPush response")),
        }
    }
}
