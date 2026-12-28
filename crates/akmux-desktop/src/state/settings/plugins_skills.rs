//! Marketplaces, Installed Plugins, and Skill Manager controllers (`ST-SKL-*`, `#7`, `#8`).

use akmux_protocol::*;

use crate::state::{PluginsSourceTab, PluginsTab, ToastLevel, WorkspaceState};

impl WorkspaceState
{
    // ---- Marketplaces & Installed Plugins (`#7`, `#8`) ----

    pub fn refresh_marketplaces(&mut self) -> Result<Vec<MarketplaceSourceDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::Marketplaces(list) = self.record_error(client.call(RpcRequest::ListMarketplaces))? {
            self.marketplaces = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn active_marketplace_kind(&self) -> MarketplaceKind
    {
        match self.plugins_tab {
            PluginsTab::Plugins => MarketplaceKind::Plugin,
            PluginsTab::Skills => MarketplaceKind::Skill,
            PluginsTab::Mcp => MarketplaceKind::Mcp,
        }
    }

    pub fn marketplace_catalog_for(&self, kind: MarketplaceKind) -> &[MarketplaceCatalogItemDto]
    {
        self.marketplace_catalogs.get(&kind).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn add_marketplace(&mut self, name: String, kind: MarketplaceKind, url: String) -> Result<Vec<MarketplaceSourceDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::Marketplaces(list) = self.record_error(client.call(RpcRequest::AddMarketplace(AddMarketplaceParams { name, kind, url })))? {
            self.marketplaces = list.clone();
            let _ = self.refresh_marketplace_catalog(kind);
            return Ok(list);
        }
        Ok(self.marketplaces.clone())
    }

    pub fn remove_marketplace(&mut self, id: &str) -> Result<Vec<MarketplaceSourceDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::Marketplaces(list) = self.record_error(client.call(RpcRequest::RemoveMarketplace { id: id.to_owned() }))? {
            self.marketplaces = list.clone();
            if self.plugins_source_tab == PluginsSourceTab::Online {
                let kind = self.active_marketplace_kind();
                let _ = self.refresh_marketplace_catalog(kind);
            }
            return Ok(list);
        }
        Ok(self.marketplaces.clone())
    }

    pub fn toggle_marketplace(&mut self, id: &str, enabled: bool) -> Result<Vec<MarketplaceSourceDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::Marketplaces(list) = self.record_error(client.call(RpcRequest::ToggleMarketplace(ToggleIdParams { id: id.to_owned(), enabled })))? {
            self.marketplaces = list.clone();
            if self.plugins_source_tab == PluginsSourceTab::Online {
                let kind = self.active_marketplace_kind();
                let _ = self.refresh_marketplace_catalog(kind);
            }
            return Ok(list);
        }
        Ok(self.marketplaces.clone())
    }

    pub fn refresh_marketplace_catalog(&mut self, kind: MarketplaceKind) -> Result<Vec<MarketplaceCatalogItemDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::MarketplaceCatalog(list) = self.record_error(client.call(RpcRequest::FetchMarketplaceCatalog { kind }))? {
            self.marketplace_catalogs.insert(kind, list.clone());
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn refresh_installed_plugins(&mut self) -> Result<Vec<InstalledPluginDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::InstalledPlugins(list) = self.record_error(client.call(RpcRequest::ListInstalledPlugins))? {
            self.installed_plugins = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn install_marketplace_item(&mut self, item: MarketplaceCatalogItemDto) -> Result<Vec<InstalledPluginDto>, RpcError>
    {
        let default_agent = if item.kind == MarketplaceKind::Skill {
            None
        } else {
            self.skills_host_enabled_agents().first().copied()
        };
        self.install_marketplace_item_with_target(item, SkillScope::SharedGlobal, default_agent)
    }

    pub fn install_marketplace_item_with_target(
        &mut self,
        item: MarketplaceCatalogItemDto,
        scope: SkillScope,
        agent: Option<AgentKind>,
    ) -> Result<Vec<InstalledPluginDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let kind = item.kind;
        let has_mcp = item.mcp_command.is_some() || item.mcp_url.is_some();
        let cwd = if scope == SkillScope::Project { self.skills_request_cwd() } else { None };
        let resp = self.record_error(client.call(RpcRequest::InstallMarketplaceItem(InstallMarketplaceItemParams {
            item: Box::new(item),
            scope,
            agent,
            cwd,
        })))?;
        match resp {
            RpcResponse::Skills(skills) => {
                self.skills = skills;
                if let Some(a) = self.selected_composer_agent() {
                    let _ = self.refresh_slash_commands(a);
                }
                let _ = self.refresh_marketplace_catalog(kind);
            }
            RpcResponse::McpServers(servers) => {
                self.mcp_servers = servers;
                let _ = self.refresh_marketplace_catalog(kind);
            }
            RpcResponse::InstalledPlugins(list) => {
                self.installed_plugins = list;
                if has_mcp {
                    let _ = self.refresh_mcp_servers();
                }
                let _ = self.refresh_marketplace_catalog(kind);
            }
            _ => {}
        }
        Ok(self.installed_plugins.clone())
    }

    pub fn toggle_installed_plugin(&mut self, id: &str, enabled: bool) -> Result<Vec<InstalledPluginDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::InstalledPlugins(list) = self.record_error(client.call(RpcRequest::ToggleInstalledPlugin(ToggleIdParams { id: id.to_owned(), enabled })))? {
            self.installed_plugins = list.clone();
            return Ok(list);
        }
        Ok(self.installed_plugins.clone())
    }

    pub fn remove_installed_plugin(&mut self, id: &str) -> Result<Vec<InstalledPluginDto>, RpcError>
    {
        let client = self.plugins_client()?;
        if let RpcResponse::InstalledPlugins(list) = self.record_error(client.call(RpcRequest::RemoveInstalledPlugin { id: id.to_owned() }))? {
            self.installed_plugins = list.clone();
            if self.plugins_source_tab == PluginsSourceTab::Online {
                let kind = self.active_marketplace_kind();
                let _ = self.refresh_marketplace_catalog(kind);
            }
            return Ok(list);
        }
        Ok(self.installed_plugins.clone())
    }

    // ---- Skill Manager (`ST-SKL-01`~`ST-SKL-10`) ----

    pub fn select_skills_host(&mut self, host_id: &str) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        if !self.clients.contains_key(host_id) {
            let err = RpcError::new(RpcErrorCode::NotFound, format!("host {host_id}"));
            let msg = crate::i18n::format_user_error(&err, self.language);
            self.push_toast(ToastLevel::Error, msg);
            return Err(err);
        }
        self.skills_host_id = host_id.to_owned();
        self.skills_agent_filter = None;
        let _ = self.refresh_installed_plugins();
        let _ = self.refresh_marketplaces();
        let _ = self.refresh_mcp_servers();
        if self.plugins_source_tab == PluginsSourceTab::Online {
            let kind = self.active_marketplace_kind();
            let _ = self.refresh_marketplace_catalog(kind);
        }
        self.refresh_skills()
    }

    pub fn skills_host_enabled_agents(&self) -> Vec<AgentKind>
    {
        self.hosts
            .iter()
            .find(|h| h.host_id == self.skills_host_id)
            .map(|h| h.enabled_agents.clone())
            .unwrap_or_else(|| self.enabled_agents.clone())
    }

    fn skills_request_cwd(&self) -> Option<String>
    {
        if self.skills_host_id == self.active_host_id {
            self.active_cwd()
        } else {
            None
        }
    }

    pub fn refresh_skills(&mut self) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let cwd = self.skills_request_cwd();
        let res = client.call(RpcRequest::ListSkills { cwd });
        match self.record_error(res)? {
            RpcResponse::Skills(list) => {
                self.skills = list.clone();
                Ok(list)
            }
            _ => Ok(Vec::new()),
        }
    }

    pub fn read_skill_markdown(&mut self, skill_path: &str) -> Result<(String, String, bool), RpcError>
    {
        let client = self.plugins_client()?;
        let res = client.call(RpcRequest::ReadSkillMarkdown {
            skill_path: skill_path.to_owned(),
        });
        match self.record_error(res)? {
            RpcResponse::SkillMarkdown { path, content, read_only } => Ok((path, content, read_only)),
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ReadSkillMarkdown response")),
        }
    }

    pub fn list_skill_files(&mut self, skill_path: &str) -> Result<(String, bool, Vec<SkillFileEntry>), RpcError>
    {
        let client = self.plugins_client()?;
        match self.record_error(client.call(RpcRequest::ListSkillFiles {
            skill_path: skill_path.to_owned(),
        }))? {
            RpcResponse::SkillFiles { skill_path, read_only, files } => Ok((skill_path, read_only, files)),
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ListSkillFiles response")),
        }
    }

    pub fn read_skill_file(&mut self, skill_path: &str, rel_path: &str) -> Result<(String, String, bool), RpcError>
    {
        let client = self.plugins_client()?;
        match self.record_error(client.call(RpcRequest::ReadSkillFile(SkillFileKeyParams {
            skill_path: skill_path.to_owned(),
            rel_path: rel_path.to_owned(),
        })))? {
            RpcResponse::SkillFileContent { rel_path, content, read_only } => Ok((rel_path, content, read_only)),
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ReadSkillFile response")),
        }
    }

    pub fn save_skill_file(&mut self, skill_path: &str, rel_path: &str, content: String) -> Result<(), RpcError>
    {
        let client = self.plugins_client()?;
        self.record_error(client.call(RpcRequest::SaveSkillFile(SaveSkillFileParams {
            skill_path: skill_path.to_owned(),
            rel_path: rel_path.to_owned(),
            content,
        })))?;
        Ok(())
    }

    pub fn delete_skill_file(&mut self, skill_path: &str, rel_path: &str) -> Result<(), RpcError>
    {
        let client = self.plugins_client()?;
        self.record_error(client.call(RpcRequest::DeleteSkillFile(SkillFileKeyParams {
            skill_path: skill_path.to_owned(),
            rel_path: rel_path.to_owned(),
        })))?;
        Ok(())
    }

    pub fn save_skill_package(
        &mut self,
        name: String,
        description: String,
        scope: SkillScope,
        owner_agent: Option<AgentKind>,
        existing_path: Option<String>,
        files: Vec<SkillPackageFile>,
    ) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let cwd = self.skills_request_cwd();
        let res = client.call(RpcRequest::SaveSkillPackage(Box::new(SaveSkillPackageParams {
            name,
            description,
            scope,
            owner_agent,
            cwd,
            existing_path,
            files,
        })));
        if let RpcResponse::Skills(list) = self.record_error(res)? {
            self.skills = list.clone();
            if let Some(a) = self.selected_composer_agent() {
                let _ = self.refresh_slash_commands(a);
            }
            return Ok(list);
        }
        Ok(self.skills.clone())
    }

    pub fn save_skill(
        &mut self,
        name: String,
        description: String,
        markdown_body: String,
        scope: SkillScope,
        owner_agent: Option<AgentKind>,
        existing_path: Option<String>,
    ) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let cwd = self.skills_request_cwd();
        let res = client.call(RpcRequest::SaveSkill(Box::new(SaveSkillParams {
            name,
            description,
            markdown_body,
            scope,
            owner_agent,
            cwd,
            existing_path,
        })));
        if let RpcResponse::Skills(list) = self.record_error(res)? {
            self.skills = list.clone();
            if let Some(a) = self.selected_composer_agent() {
                let _ = self.refresh_slash_commands(a);
            }
            return Ok(list);
        }
        Ok(self.skills.clone())
    }

    pub fn import_skill(&mut self, source: String, scope: SkillScope, owner_agent: Option<AgentKind>) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let cwd = self.skills_request_cwd();
        let res = client.call(RpcRequest::ImportSkill(ImportSkillParams { source, scope, owner_agent, cwd }));
        if let RpcResponse::Skills(list) = self.record_error(res)? {
            self.skills = list.clone();
            if let Some(a) = self.selected_composer_agent() {
                let _ = self.refresh_slash_commands(a);
            }
            return Ok(list);
        }
        Ok(self.skills.clone())
    }

    pub fn delete_skill(&mut self, skill_path: &str) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let res = client.call(RpcRequest::DeleteSkill {
            skill_path: skill_path.to_owned(),
        });
        if let RpcResponse::Skills(list) = self.record_error(res)? {
            self.skills = list.clone();
            if let Some(a) = self.selected_composer_agent() {
                let _ = self.refresh_slash_commands(a);
            }
            return Ok(list);
        }
        Ok(self.skills.clone())
    }

    pub fn toggle_skill_agent(&mut self, skill_path: &str, agent: AgentKind, enabled: bool) -> Result<Vec<SkillEntryDto>, RpcError>
    {
        let client = self.plugins_client()?;
        let res = client.call(RpcRequest::SetSkillAgentEnabled(SetSkillAgentEnabledParams {
            skill_path: skill_path.to_owned(),
            agent,
            enabled,
        }));
        if let RpcResponse::Skills(list) = self.record_error(res)? {
            self.skills = list.clone();
            if let Some(a) = self.selected_composer_agent() {
                let _ = self.refresh_slash_commands(a);
            }
            return Ok(list);
        }
        Ok(self.skills.clone())
    }
}
