//! Composer Agent/Model/Thinking/Permission selection, Antigravity global config, and Slash Command catalogs.

use akmux_protocol::*;

use crate::state::WorkspaceState;

impl WorkspaceState
{
    /// Returns Host-published `AgentDescriptor`s (falling back to built-in defaults on older daemons, `ADR-0001`).
    pub fn registered_agent_descriptors(&self) -> Vec<AgentDescriptor>
    {
        let published = self
            .hosts
            .iter()
            .find(|h| h.host_id == self.active_host_id)
            .map(|h| h.registered_agents.as_slice())
            .unwrap_or(&[]);
        if published.is_empty() {
            AgentDescriptor::builtin_all()
        } else {
            published.to_vec()
        }
    }

    pub fn agent_descriptor(&self, agent: AgentKind) -> AgentDescriptor
    {
        self.registered_agent_descriptors()
            .into_iter()
            .find(|d| d.id == agent)
            .unwrap_or_else(|| AgentDescriptor::builtin_for(agent))
    }

    pub fn is_global_model_agent(&self, agent: AgentKind) -> bool
    {
        self.agent_descriptor(agent).model_scope == AgentModelScope::Global
    }

    pub fn agent_default_context_window(&self, agent: Option<AgentKind>, model: Option<&str>) -> u64
    {
        if model.is_some_and(|m| m.to_ascii_lowercase().contains("claude")) {
            return 200_000;
        }
        agent.map(|a| self.agent_descriptor(a).default_context_window).filter(|&w| w > 0).unwrap_or(200_000)
    }

    /// Resolves the Host's configured default Agent for new threads (falling back to the first enabled Agent).
    pub fn resolved_default_new_thread_agent(&self) -> Option<AgentKind>
    {
        self.host_workspace_settings
            .default_agent
            .filter(|a| self.enabled_agents.contains(a))
            .or_else(|| self.enabled_agents.first().copied())
    }

    /// Resets `new_thread_draft` to follow the Host's configured default Agent and reconciles its model/thinking.
    pub(in crate::state) fn reset_new_thread_draft_to_default_agent(&mut self)
    {
        let target = self.resolved_default_new_thread_agent();
        if self.new_thread_draft.agent != target {
            self.new_thread_draft.agent = target;
            self.new_thread_draft.model = None;
            self.new_thread_draft.thinking = None;
        }
        self.reconcile_draft_agent_and_model();
    }

    pub(in crate::state) fn reconcile_draft_agent_and_model(&mut self)
    {
        let chosen = self
            .new_thread_draft
            .agent
            .filter(|a| self.enabled_agents.contains(a))
            .or_else(|| self.resolved_default_new_thread_agent());
        if self.new_thread_draft.agent != chosen {
            self.new_thread_draft.agent = chosen;
            self.new_thread_draft.model = None;
            self.new_thread_draft.thinking = None;
        }
        if let Some(agent) = chosen {
            if let Some(models) = self.agent_models.get(&agent) {
                let model_valid = self.new_thread_draft.model.as_deref().is_some_and(|mid| models.iter().any(|m| m.id == mid));
                if !model_valid {
                    if let Some(def) = models.iter().find(|m| m.is_default).or_else(|| models.first()) {
                        self.new_thread_draft.model = Some(def.id.clone());
                        self.new_thread_draft.thinking = def.default_thinking.clone();
                    }
                }
            }
        }
    }

    pub fn selected_composer_agent(&self) -> Option<AgentKind>
    {
        if let Some(active) = &self.active_thread {
            if self.enabled_agents.contains(&active.summary.agent) {
                return Some(active.summary.agent);
            }
        }
        self.new_thread_draft
            .agent
            .filter(|a| self.enabled_agents.contains(a))
            .or_else(|| self.resolved_default_new_thread_agent())
    }

    pub fn selected_composer_model(&self) -> Option<String>
    {
        if let Some(active) = &self.active_thread {
            return self.drafts.get(&active.summary.id).and_then(|d| d.model.clone()).or_else(|| active.model.clone());
        }
        self.new_thread_draft.model.clone()
    }

    pub fn selected_composer_thinking(&self) -> Option<String>
    {
        if let Some(active) = &self.active_thread {
            return self
                .drafts
                .get(&active.summary.id)
                .and_then(|d| d.reasoning_effort.clone())
                .or_else(|| active.reasoning_effort.clone());
        }
        self.new_thread_draft.thinking.clone()
    }

    pub fn selected_composer_permission(&self) -> ApprovalPermissionMode
    {
        if let Some(active) = &self.active_thread {
            return self.drafts.get(&active.summary.id).and_then(|d| d.permission_mode).unwrap_or(active.permission_mode);
        }
        self.new_thread_draft.permission_mode
    }

    pub fn select_composer_permission(&mut self, mode: ApprovalPermissionMode)
    {
        if let Some(active) = &mut self.active_thread {
            let tid = active.summary.id.clone();
            active.permission_mode = mode;
            self.drafts.entry(tid.clone()).or_default().permission_mode = Some(mode);
            self.thread_cache.remove(&tid);
            if let Some(client) = self.active_client() {
                let res = client.call(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                    thread_id: tid,
                    title: None,
                    pinned: None,
                    archived: None,
                    permission_mode: Some(mode),
                    model: None,
                    reasoning_effort: None,
                })));
                let _ = self.record_error(res);
            }
        } else {
            self.new_thread_draft.permission_mode = mode;
        }
    }

    pub fn select_composer_agent(&mut self, agent: AgentKind)
    {
        if !self.enabled_agents.contains(&agent) {
            return;
        }
        // Only start a new blank draft when switching to a DIFFERENT agent;
        // switching models within an active thread MUST preserve the historical thread (`#7`).
        if let Some(active) = &self.active_thread {
            if active.summary.agent == agent {
                let _ = self.refresh_agent_models(agent);
                return;
            }
            let (space, gid, pid) = (active.summary.space, active.summary.group_id.clone(), active.summary.project_id.clone());
            self.enter_new_thread_draft(space, gid, pid);
        }
        self.new_thread_draft.agent = Some(agent);
        self.new_thread_draft.model = None;
        self.new_thread_draft.thinking = None;
        let _ = self.refresh_agent_models(agent);
        let _ = self.refresh_slash_commands(agent);
        self.reconcile_draft_agent_and_model();
    }

    pub fn select_composer_model(&mut self, model_id: String)
    {
        let agent = self.selected_composer_agent();
        let default_thinking = agent
            .and_then(|a| self.agent_models.get(&a))
            .and_then(|list| list.iter().find(|m| m.id == model_id))
            .and_then(|m| m.default_thinking.clone());

        self.select_composer_model_and_thinking(model_id, default_thinking);
    }

    pub fn select_composer_model_and_thinking(&mut self, model_id: String, thinking: Option<String>)
    {
        let agent = self.selected_composer_agent();
        if agent == Some(AgentKind::Antigravity) {
            let _ = self.set_antigravity_global_model(model_id, thinking, None, None);
            return;
        }

        if let Some(active) = &mut self.active_thread {
            let tid = active.summary.id.clone();
            active.model = Some(model_id.clone());
            active.reasoning_effort = thinking.clone();
            let d = self.drafts.entry(tid.clone()).or_default();
            d.model = Some(model_id.clone());
            d.reasoning_effort = thinking.clone();
            if let Some(client) = self.active_client() {
                let _ = client.call(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                    thread_id: tid,
                    title: None,
                    pinned: None,
                    archived: None,
                    permission_mode: None,
                    model: Some(model_id),
                    reasoning_effort: thinking,
                })));
            }
        } else {
            self.new_thread_draft.model = Some(model_id);
            if thinking.is_some() {
                self.new_thread_draft.thinking = thinking;
            }
        }
    }

    pub fn select_composer_thinking(&mut self, level: Option<String>)
    {
        let agent = self.selected_composer_agent();
        if agent == Some(AgentKind::Antigravity) {
            if let Some(model_id) = self.selected_composer_model() {
                let _ = self.set_antigravity_global_model(model_id, level, None, None);
                return;
            }
        }

        if let Some(active) = &mut self.active_thread {
            let tid = active.summary.id.clone();
            active.reasoning_effort = level.clone();
            self.drafts.entry(tid.clone()).or_default().reasoning_effort = level.clone();
            if let Some(client) = self.active_client() {
                let _ = client.call(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                    thread_id: tid,
                    title: None,
                    pinned: None,
                    archived: None,
                    permission_mode: None,
                    model: None,
                    reasoning_effort: level,
                })));
            }
        } else {
            self.new_thread_draft.thinking = level;
        }
    }

    /// Synchronizes global Antigravity model + Orchestrator Planner/Executor selection with
    /// `~/.gemini/antigravity-cli/settings.json` via daemon RPC (`#2`, `#8`).
    pub fn set_antigravity_global_model(
        &mut self,
        model: String,
        reasoning_effort: Option<String>,
        orchestrator_planner: Option<String>,
        orchestrator_executor: Option<String>,
    ) -> Result<AntigravityGlobalModelConfig, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::SetAntigravityModelConfig(SetAntigravityModelConfigParams {
            model: model.clone(),
            reasoning_effort: reasoning_effort.clone(),
            orchestrator_planner,
            orchestrator_executor,
        }));
        let cfg = match self.record_error(res)? {
            RpcResponse::AntigravityModelConfig(c) => c,
            _ => AntigravityGlobalModelConfig {
                model: Some(model),
                reasoning_effort,
                native_model: None,
                orchestrator: None,
            },
        };
        self.apply_agy_global_model_config(cfg.clone());
        Ok(cfg)
    }

    pub fn apply_agy_global_model_config(&mut self, cfg: AntigravityGlobalModelConfig)
    {
        self.agy_model_config = cfg.clone();
        if let Some(models) = self.agent_models.get_mut(&AgentKind::Antigravity) {
            if let Some(active_id) = cfg.model.as_deref() {
                for m in models.iter_mut() {
                    m.is_default = m.id == active_id;
                    if m.id == active_id && cfg.reasoning_effort.is_some() {
                        m.default_thinking = cfg.reasoning_effort.clone();
                    }
                    if m.is_orchestrator {
                        if let Some(orch) = &cfg.orchestrator {
                            m.orchestrator_planner = Some(orch.planner.clone());
                            m.orchestrator_executor = Some(orch.executor.clone());
                        }
                    }
                }
            }
        }
        if self.new_thread_draft.agent == Some(AgentKind::Antigravity) && cfg.model.is_some() {
            self.new_thread_draft.model = cfg.model.clone();
            self.new_thread_draft.thinking = cfg.reasoning_effort.clone();
        }
        if let Some(active) = &mut self.active_thread {
            if active.summary.agent == AgentKind::Antigravity && cfg.model.is_some() {
                active.model = cfg.model.clone();
                active.reasoning_effort = cfg.reasoning_effort.clone();
                let d = self.drafts.entry(active.summary.id.clone()).or_default();
                d.model = cfg.model.clone();
                d.reasoning_effort = cfg.reasoning_effort.clone();
            }
        }
        if let Some(side) = &mut self.side_chat_thread {
            if side.summary.agent == AgentKind::Antigravity && cfg.model.is_some() {
                side.model = cfg.model.clone();
                side.reasoning_effort = cfg.reasoning_effort.clone();
            }
        }
        if self.side_chat_agent == Some(AgentKind::Antigravity) && cfg.model.is_some() {
            self.side_chat_model = cfg.model;
            self.side_chat_thinking = cfg.reasoning_effort;
        }
    }

    pub fn refresh_agy_model_config(&mut self)
    {
        if !self.enabled_agents.contains(&AgentKind::Antigravity) {
            return;
        }
        if let Some(client) = self.active_client() {
            if let Ok(RpcResponse::AntigravityModelConfig(cfg)) = client.call(RpcRequest::GetAntigravityModelConfig) {
                self.apply_agy_global_model_config(cfg);
            }
        }
    }

    pub fn refresh_agent_models(&mut self, agent: AgentKind) -> Result<Vec<AgentModelInfo>, RpcError>
    {
        if !self.enabled_agents.contains(&agent) {
            return Ok(Vec::new());
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::ListAgentModels { agent });
        match self.record_error(res)? {
            RpcResponse::AgentModels(models) => {
                self.agent_models.insert(agent, models.clone());
                if agent == AgentKind::Antigravity {
                    if let Some(orch) = models.iter().find(|m| m.is_orchestrator) {
                        if let (Some(p), Some(e)) = (&orch.orchestrator_planner, &orch.orchestrator_executor) {
                            self.agy_model_config.orchestrator = Some(AntigravityOrchestratorConfig {
                                planner: p.clone(),
                                executor: e.clone(),
                            });
                        }
                    }
                    if let Some(def) = models.iter().find(|m| m.is_default) {
                        self.agy_model_config.model = Some(def.id.clone());
                        self.agy_model_config.reasoning_effort = def.default_thinking.clone();
                    }
                }
                self.reconcile_draft_agent_and_model();
                Ok(models)
            }
            _ => Ok(Vec::new()),
        }
    }

    pub fn refresh_slash_commands(&mut self, agent: AgentKind) -> Result<Vec<SlashCommandInfo>, RpcError>
    {
        if !self.enabled_agents.contains(&agent) {
            self.slash_commands.clear();
            return Ok(Vec::new());
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd();
        let res = client.call(RpcRequest::ListSlashCommands(ListSlashCommandsParams { agent, cwd: cwd.clone() }));
        match self.record_error(res)? {
            RpcResponse::SlashCommands(cmds) => {
                self.slash_commands = cmds.clone();
                self.slash_commands_cache.insert((agent, cwd), cmds.clone());
                Ok(cmds)
            }
            _ => Ok(Vec::new()),
        }
    }

    pub fn ensure_slash_commands_loaded(&mut self, agent: AgentKind) -> Result<Vec<SlashCommandInfo>, RpcError>
    {
        let key = (agent, self.active_cwd());
        if let Some(cached) = self.slash_commands_cache.get(&key).cloned() {
            self.slash_commands = cached.clone();
            return Ok(cached);
        }
        self.refresh_slash_commands(agent)
    }
}
