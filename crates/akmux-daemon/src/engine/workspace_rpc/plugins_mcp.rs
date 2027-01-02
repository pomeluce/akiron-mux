//! Workspace RPC handlers for Host MCP Servers, Plugins & Skills Marketplaces, and Host PTY Terminals.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_join_err, DaemonEngine, RpcCallerContext};

impl DaemonEngine
{
    pub(super) async fn handle_plugins_mcp_terminal_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::ListMcpServers => {
                let agents = self.agents.clone();
                let enabled = self.enabled_agents_vec();
                let list = tokio::task::spawn_blocking(move || agents.list_mcp_servers(&enabled)).await.map_err(map_join_err)?;
                Ok(RpcResponse::McpServers(list))
            }
            RpcRequest::SaveMcpServer(params) => {
                let SaveMcpServerParams {
                    agent,
                    name,
                    transport,
                    command,
                    args,
                    url,
                    enabled,
                } = *params;
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "modifying host MCP server definitions requires a local host session",
                    ));
                }
                self.require_agent_enabled(agent)?;
                let agents = self.agents.clone();
                let enabled_agents = self.enabled_agents_vec();
                let list = tokio::task::spawn_blocking(move || {
                    agents.save_mcp_server(agent, &name, transport, command.as_deref(), &args, url.as_deref(), enabled)?;
                    Ok::<_, RpcError>(agents.list_mcp_servers(&enabled_agents))
                })
                .await
                .map_err(map_join_err)??;
                Ok(RpcResponse::McpServers(list))
            }
            RpcRequest::ToggleMcpServer(ToggleMcpServerParams { agent, name, enabled }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "modifying host MCP server definitions requires a local host session",
                    ));
                }
                self.require_agent_enabled(agent)?;
                let agents = self.agents.clone();
                let enabled_agents = self.enabled_agents_vec();
                let list = tokio::task::spawn_blocking(move || {
                    agents.toggle_mcp_server(agent, &name, enabled)?;
                    Ok::<_, RpcError>(agents.list_mcp_servers(&enabled_agents))
                })
                .await
                .map_err(map_join_err)??;
                Ok(RpcResponse::McpServers(list))
            }
            RpcRequest::DeleteMcpServer(DeleteMcpServerParams { agent, name }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "modifying host MCP server definitions requires a local host session",
                    ));
                }
                self.require_agent_enabled(agent)?;
                let agents = self.agents.clone();
                let enabled_agents = self.enabled_agents_vec();
                let list = tokio::task::spawn_blocking(move || {
                    agents.delete_mcp_server(agent, &name)?;
                    Ok::<_, RpcError>(agents.list_mcp_servers(&enabled_agents))
                })
                .await
                .map_err(map_join_err)??;
                Ok(RpcResponse::McpServers(list))
            }
            RpcRequest::ListMarketplaces => Ok(RpcResponse::Marketplaces(crate::marketplace::list_marketplaces(&self.storage))),
            RpcRequest::AddMarketplace(AddMarketplaceParams { kind, name, url }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "managing marketplaces requires a local host session"));
                }
                let list = crate::marketplace::add_marketplace(&self.storage, kind, &name, &url)?;
                Ok(RpcResponse::Marketplaces(list))
            }
            RpcRequest::RemoveMarketplace { id } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "managing marketplaces requires a local host session"));
                }
                let list = crate::marketplace::remove_marketplace(&self.storage, &id)?;
                Ok(RpcResponse::Marketplaces(list))
            }
            RpcRequest::ToggleMarketplace(ToggleIdParams { id, enabled }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "managing marketplaces requires a local host session"));
                }
                let list = crate::marketplace::toggle_marketplace(&self.storage, &id, enabled)?;
                Ok(RpcResponse::Marketplaces(list))
            }
            RpcRequest::FetchMarketplaceCatalog { kind } => {
                let storage = self.storage.clone();
                let enabled_vec = self.enabled_agents_vec();
                let skills_mgr = self.skills.clone();
                let agents = self.agents.clone();
                let items = tokio::task::spawn_blocking(move || {
                    let installed_skills: Vec<SkillEntryDto> = if kind == MarketplaceKind::Skill {
                        skills_mgr.list_skills_with_registry(&agents, &enabled_vec, None)
                    } else {
                        Vec::new()
                    };
                    let installed_mcps: Vec<McpServerDto> = if kind == MarketplaceKind::Mcp {
                        agents.list_mcp_servers(&enabled_vec)
                    } else {
                        Vec::new()
                    };
                    crate::marketplace::fetch_marketplace_catalog(&storage, kind, &installed_skills, &installed_mcps, &enabled_vec)
                })
                .await
                .map_err(map_join_err)?;
                Ok(RpcResponse::MarketplaceCatalog(items))
            }
            RpcRequest::ListInstalledPlugins => Ok(RpcResponse::InstalledPlugins(crate::marketplace::list_installed_plugins(&self.storage))),
            RpcRequest::InstallMarketplaceItem(InstallMarketplaceItemParams { item, scope, agent, cwd }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "installing marketplace items requires a local host session"));
                }
                match item.kind {
                    MarketplaceKind::Skill => {
                        if let Some(a) = agent {
                            self.require_agent_enabled(a)?;
                        }
                        let enabled_vec = self.enabled_agents_vec();
                        let mgr = self.skills.clone();
                        let agents = self.agents.clone();
                        let skill_name = crate::marketplace::marketplace_skill_slug(&item);
                        let desc = item.description.clone();
                        let url = item.install_url.clone();
                        let validated_cwd = match (scope, cwd.as_deref()) {
                            (SkillScope::Project, Some(c)) if !c.trim().is_empty() => Some(std::path::PathBuf::from(self.validate_workspace_cwd(c)?)),
                            _ => None,
                        };
                        let extra_cwds: Vec<std::path::PathBuf> = validated_cwd.iter().cloned().collect();
                        let list = tokio::task::spawn_blocking(move || {
                            if url.ends_with(".zip") {
                                mgr.import_skill(&url, scope, agent, validated_cwd.as_deref())?;
                            } else if let Some((repo, branch_path)) = url.strip_prefix("https://github.com/").and_then(|rest| rest.split_once("/tree/")) {
                                let raw_url = format!("https://raw.githubusercontent.com/{repo}/{branch_path}/SKILL.md");
                                let bytes = crate::archive::download_https_bytes(&raw_url, 512 * 1024)
                                    .map_err(|e| RpcError::new(e.code, format!("failed to download SKILL.md for `{}` from `{raw_url}`: {}", item.name, e.message)))?;
                                let md = String::from_utf8(bytes)
                                    .ok()
                                    .filter(|s| !s.trim().is_empty())
                                    .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, format!("downloaded SKILL.md for `{}` is empty or invalid UTF-8", item.name)))?;
                                mgr.save_skill(&skill_name, &desc, &md, scope, agent, validated_cwd.as_deref(), None, &extra_cwds)?;
                            } else {
                                let md = format!(
                                    "# {}\n\n{}\n\nSource: {}\n",
                                    item.name,
                                    if desc.is_empty() { "Installed from marketplace." } else { &desc },
                                    url
                                );
                                mgr.save_skill(&skill_name, &desc, &md, scope, agent, validated_cwd.as_deref(), None, &extra_cwds)?;
                            }
                            Ok::<_, RpcError>(mgr.list_skills_with_registry(&agents, &enabled_vec, validated_cwd.as_deref()))
                        })
                        .await
                        .map_err(map_join_err)??;
                        self.events.publish(RpcEvent::SkillsUpdated { skills: list.clone() });
                        Ok(RpcResponse::Skills(list))
                    }
                    MarketplaceKind::Mcp => {
                        if let Some(a) = agent {
                            self.require_agent_enabled(a)?;
                        }
                        let target_agents: Vec<AgentKind> = match agent {
                            Some(a) => vec![a],
                            None => self.enabled_agents_vec(),
                        };
                        if target_agents.is_empty() {
                            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "no agents enabled on this host"));
                        }
                        let srv_name = crate::marketplace::marketplace_mcp_server_name(&item);
                        let transport = if item.mcp_url.is_some() { McpTransportKind::Http } else { McpTransportKind::Stdio };
                        let cmd = item.mcp_command.clone();
                        let args = item.mcp_args.clone();
                        let url = item.mcp_url.clone();
                        let agents = self.agents.clone();
                        let enabled_agents = self.enabled_agents_vec();
                        let list = tokio::task::spawn_blocking(move || {
                            for ag in target_agents {
                                agents.save_mcp_server(ag, &srv_name, transport, cmd.as_deref(), &args, url.as_deref(), true)?;
                            }
                            Ok::<_, RpcError>(agents.list_mcp_servers(&enabled_agents))
                        })
                        .await
                        .map_err(map_join_err)??;
                        Ok(RpcResponse::McpServers(list))
                    }
                    MarketplaceKind::Plugin => {
                        if let Some(a) = agent {
                            self.require_agent_enabled(a)?;
                        }
                        let target_agents: Vec<AgentKind> = match agent {
                            Some(a) => vec![a],
                            None => self.enabled_agents_vec(),
                        };
                        if target_agents.is_empty() {
                            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "no agents enabled on this host"));
                        }
                        let srv_name = crate::marketplace::marketplace_mcp_server_name(&item);
                        let cfg_summary = if let Some(cmd) = item.mcp_command.as_deref() {
                            format!("{cmd} {}", item.mcp_args.join(" "))
                        } else if let Some(u) = item.mcp_url.as_deref() {
                            u.to_owned()
                        } else {
                            item.install_url.clone()
                        };
                        if item.mcp_command.is_some() || item.mcp_url.is_some() {
                            let agents = self.agents.clone();
                            let transport = if item.mcp_url.is_some() { McpTransportKind::Http } else { McpTransportKind::Stdio };
                            let cmd = item.mcp_command.clone();
                            let args = item.mcp_args.clone();
                            let url = item.mcp_url.clone();
                            let sn = srv_name.clone();
                            let ags = target_agents.clone();
                            tokio::task::spawn_blocking(move || {
                                for ag in ags {
                                    agents.save_mcp_server(ag, &sn, transport, cmd.as_deref(), &args, url.as_deref(), true)?;
                                }
                                Ok::<_, RpcError>(())
                            })
                            .await
                            .map_err(map_join_err)??;
                        }
                        let mut plugins = crate::marketplace::list_installed_plugins(&self.storage);
                        let mut merged_agents = plugins.iter().find(|p| p.id == item.id).map(|p| p.agents.clone()).unwrap_or_default();
                        for ag in target_agents {
                            if !merged_agents.contains(&ag) {
                                merged_agents.push(ag);
                            }
                        }
                        plugins.retain(|p| p.id != item.id);
                        plugins.insert(
                            0,
                            InstalledPluginDto {
                                id: item.id,
                                name: item.name,
                                description: item.description,
                                version: item.version,
                                source_url: item.install_url,
                                enabled: true,
                                agents: merged_agents,
                                config_summary: cfg_summary,
                                install_path: if item.mcp_command.is_some() || item.mcp_url.is_some() {
                                    format!("mcp:{srv_name}")
                                } else {
                                    format!("plugin:{srv_name}")
                                },
                            },
                        );
                        crate::marketplace::save_installed_plugins(&self.storage, &plugins)?;
                        Ok(RpcResponse::InstalledPlugins(plugins))
                    }
                }
            }
            RpcRequest::ToggleInstalledPlugin(ToggleIdParams { id, enabled }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "managing plugins requires a local host session"));
                }
                let mut plugins = crate::marketplace::list_installed_plugins(&self.storage);
                if let Some(pl) = plugins.iter_mut().find(|p| p.id == id) {
                    if let Some(mcp_name) = pl.install_path.strip_prefix("mcp:").map(ToOwned::to_owned) {
                        let agents = self.agents.clone();
                        let ags = pl.agents.clone();
                        tokio::task::spawn_blocking(move || {
                            for ag in ags {
                                agents.toggle_mcp_server(ag, &mcp_name, enabled)?;
                            }
                            Ok::<_, RpcError>(())
                        })
                        .await
                        .map_err(map_join_err)??;
                    }
                    pl.enabled = enabled;
                }
                crate::marketplace::save_installed_plugins(&self.storage, &plugins)?;
                Ok(RpcResponse::InstalledPlugins(plugins))
            }
            RpcRequest::RemoveInstalledPlugin { id } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "managing plugins requires a local host session"));
                }
                let mut plugins = crate::marketplace::list_installed_plugins(&self.storage);
                if let Some(pos) = plugins.iter().position(|p| p.id == id) {
                    let removed = plugins[pos].clone();
                    if let Some(mcp_name) = removed.install_path.strip_prefix("mcp:").map(ToOwned::to_owned) {
                        let agents = self.agents.clone();
                        let ags = removed.agents;
                        tokio::task::spawn_blocking(move || {
                            for ag in ags {
                                agents.delete_mcp_server(ag, &mcp_name)?;
                            }
                            Ok::<_, RpcError>(())
                        })
                        .await
                        .map_err(map_join_err)??;
                    }
                    plugins.remove(pos);
                }
                crate::marketplace::save_installed_plugins(&self.storage, &plugins)?;
                Ok(RpcResponse::InstalledPlugins(plugins))
            }
            RpcRequest::OpenTerminalSession(OpenTerminalSessionParams { cwd, cols, rows }) => {
                let target_cwd = match cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(c) => self.validate_workspace_cwd(c)?,
                    None => self.host_info.home_dir.clone(),
                };
                let (session_id, shell_label, resolved_cwd) = self.terminals.open(&target_cwd, cols, rows)?;
                Ok(RpcResponse::TerminalSession {
                    session_id,
                    shell_label,
                    cwd: resolved_cwd,
                })
            }
            RpcRequest::TerminalWrite(TerminalWriteParams { session_id, data_base64 }) => {
                self.terminals.write(&session_id, &data_base64)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::TerminalResize(TerminalResizeParams { session_id, cols, rows }) => {
                self.terminals.resize(&session_id, cols, rows)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::CloseTerminalSession { session_id } => {
                self.terminals.close(&session_id)?;
                Ok(RpcResponse::Ok)
            }
            _ => unreachable!("routed exclusively from handle_workspace_rpc"),
        }
    }
}
