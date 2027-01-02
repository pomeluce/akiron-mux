//! Built-in Browser, Extensions, Passwords, MCP Servers, and Marketplace Plugin handlers for `InMemoryHostAdapter`.

use akmux_protocol::*;

use super::seed::InMemoryHostData;

pub(super) fn handle_browser_and_plugin_request(data: &mut InMemoryHostData, now: String, request: RpcRequest) -> Result<RpcResponse, RpcError>
{
    match request {
        RpcRequest::BrowserResizeViewport(_) => Ok(RpcResponse::Ok),
        RpcRequest::OpenBrowserSession(OpenBrowserSessionParams {
            scope_id,
            initial_url,
            project_id,
            worktree_id,
            thread_id,
        }) => {
            let sess = BrowserSessionInfo {
                session_id: "brw-mem-1".into(),
                scope_id,
                project_id,
                worktree_id,
                thread_id,
                tabs: vec![BrowserTabInfo {
                    tab_id: "tab-1".into(),
                    url: initial_url.unwrap_or_else(|| "http://127.0.0.1:5173".into()),
                    title: "Preview".into(),
                    active: true,
                }],
                agent_controlled: false,
                human_takeover: false,
                viewport: BrowserViewportPreset::Desktop,
                local_proxy_url: None,
                shm_path: None,
            };
            data.browser_session = Some(sess.clone());
            Ok(RpcResponse::BrowserSession(Box::new(sess)))
        }
        RpcRequest::CloseBrowserSession { .. } => {
            data.browser_session = None;
            Ok(RpcResponse::Ok)
        }
        RpcRequest::BrowserPickElement(BrowserPointParams { x, y, .. }) => Ok(RpcResponse::BrowserElementPick(Box::new(BrowserElementPick {
            url: "http://127.0.0.1:5173".into(),
            selector: "button#submit".into(),
            tag_name: "button".into(),
            text: "Submit".into(),
            rect: [x, y, 80.0, 32.0],
            styles: Default::default(),
        }))),
        RpcRequest::BrowserHoverElement(BrowserPointParams { x, y, .. }) => Ok(RpcResponse::BrowserElementHover(Some(Box::new(BrowserElementPick {
            url: "http://127.0.0.1:5173".into(),
            selector: "button#submit".into(),
            tag_name: "button".into(),
            text: "Submit".into(),
            rect: [x, y, 80.0, 32.0],
            styles: Default::default(),
        })))),
        RpcRequest::BrowserGetDiagnostics { session_id, .. } => {
            let Some(sess) = data.browser_session.as_ref().filter(|s| s.session_id == session_id) else {
                return Err(RpcError::new(RpcErrorCode::NotFound, format!("browser session `{session_id}` not found")));
            };
            let active = sess.tabs.iter().find(|t| t.active).or_else(|| sess.tabs.first());
            Ok(RpcResponse::BrowserDiagnostics {
                console_entries: vec![BrowserConsoleEntry {
                    level: BrowserConsoleLevel::Error,
                    message: "TypeError: Cannot read properties of undefined".into(),
                    timestamp: now,
                    source_url: Some("http://127.0.0.1:5173/app.js".into()),
                }],
                network_errors: vec![],
                latest_frame_base64: None,
                active_tab_title: active.map(|t| t.title.clone()),
                active_tab_url: active.map(|t| t.url.clone()),
            })
        }
        RpcRequest::BrowserFindInPage(BrowserFindInPageParams { query, .. }) => Ok(RpcResponse::BrowserFindResult {
            active_match: if query.trim().is_empty() { 0 } else { 1 },
            total_matches: if query.trim().is_empty() { 0 } else { 2 },
        }),
        RpcRequest::BrowserSetZoom(_) | RpcRequest::BrowserClearData(_) | RpcRequest::BrowserOpenHeadedProfile(_) => Ok(RpcResponse::Ok),
        RpcRequest::BrowserPrintToPdf { .. } => Ok(RpcResponse::BrowserDownload(BrowserDownloadEntry {
            id: "dl-pdf-1".into(),
            file_name: "page.pdf".into(),
            path: "/tmp/page.pdf".into(),
            size_bytes: 1024,
            created_at: now,
        })),
        RpcRequest::BrowserCaptureScreenshot(_) => Ok(RpcResponse::BrowserDownload(BrowserDownloadEntry {
            id: "dl-png-1".into(),
            file_name: "screenshot.png".into(),
            path: "/tmp/screenshot.png".into(),
            size_bytes: 2048,
            created_at: now,
        })),
        RpcRequest::BrowserListHistory { .. } => Ok(RpcResponse::BrowserHistory(vec![BrowserHistoryEntry {
            url: "http://127.0.0.1:5173".into(),
            title: "Preview".into(),
            visited_at: now,
        }])),
        RpcRequest::BrowserListDownloads => Ok(RpcResponse::BrowserDownloads(vec![])),
        RpcRequest::BrowserOpenLocalProxy(_) => Ok(RpcResponse::LocalProxy {
            url: "http://127.0.0.1:49152/".into(),
        }),
        RpcRequest::GetBrowserRuntimeStatus | RpcRequest::RemoveBrowserRuntime => Ok(RpcResponse::BrowserRuntimeStatus(BrowserRuntimeStatus {
            enabled: data.workspace_settings.browser_runtime_enabled,
            installed: false,
            downloading: false,
            progress_pct: 0,
            version: None,
            executable_path: None,
            source: None,
            error: None,
            default_download_dir: Some("/home/user/Downloads".into()),
        })),
        RpcRequest::DownloadBrowserRuntime => Ok(RpcResponse::BrowserRuntimeStatus(BrowserRuntimeStatus {
            enabled: true,
            installed: true,
            downloading: false,
            progress_pct: 100,
            version: Some("158.0.7+g8900448+chromium-158.0.8127.108".into()),
            executable_path: Some("/home/user/.local/share/akmux/cef-runtime/current".into()),
            source: Some("managed_cef".into()),
            error: None,
            default_download_dir: Some("/home/user/Downloads".into()),
        })),
        RpcRequest::BrowserNewTab(BrowserNewTabParams { url, .. }) => {
            let mut sess = data.browser_session.clone().unwrap_or(BrowserSessionInfo {
                session_id: "brw-mem-1".into(),
                scope_id: "default".into(),
                project_id: None,
                worktree_id: None,
                thread_id: None,
                tabs: vec![],
                agent_controlled: false,
                human_takeover: false,
                viewport: BrowserViewportPreset::Desktop,
                local_proxy_url: None,
                shm_path: None,
            });
            for t in &mut sess.tabs {
                t.active = false;
            }
            let next = sess.tabs.len() + 1;
            sess.tabs.push(BrowserTabInfo {
                tab_id: format!("tab-{next}"),
                url: url.unwrap_or_else(|| "about:blank".into()),
                title: format!("Tab {next}"),
                active: true,
            });
            data.browser_session = Some(sess.clone());
            Ok(RpcResponse::BrowserSession(Box::new(sess)))
        }
        RpcRequest::BrowserSelectTab(BrowserTabParams { tab_id, .. }) => {
            let mut sess = data.browser_session.clone().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "browser"))?;
            for t in &mut sess.tabs {
                t.active = t.tab_id == tab_id;
            }
            data.browser_session = Some(sess.clone());
            Ok(RpcResponse::BrowserSession(Box::new(sess)))
        }
        RpcRequest::BrowserCloseTab(BrowserTabParams { tab_id, .. }) => {
            let mut sess = data.browser_session.clone().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "browser"))?;
            sess.tabs.retain(|t| t.tab_id != tab_id);
            if let Some(last) = sess.tabs.last_mut() {
                last.active = true;
            }
            data.browser_session = Some(sess.clone());
            Ok(RpcResponse::BrowserSession(Box::new(sess)))
        }
        RpcRequest::BrowserGoBack { .. } | RpcRequest::BrowserGoForward { .. } | RpcRequest::BrowserReload { .. } => {
            let sess = data.browser_session.clone().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "browser"))?;
            Ok(RpcResponse::BrowserSession(Box::new(sess)))
        }
        RpcRequest::ListBrowserProfiles => Ok(RpcResponse::BrowserProfiles(vec![BrowserProfileDiskInfo {
            scope_id: "proj-akmux".into(),
            path: "/home/user/.local/share/akmux/browser-profiles/proj-akmux".into(),
            size_bytes: 2_048_000,
        }])),
        RpcRequest::TestChromiumLaunch => Ok(RpcResponse::ChromiumProbe {
            found: true,
            path: Some("/usr/bin/chromium".into()),
            version: Some("Chromium 159.0".into()),
            detail: "Chromium 159.0".into(),
        }),
        RpcRequest::ListBrowserExtensions => Ok(RpcResponse::BrowserExtensions(data.browser_extensions.clone())),
        RpcRequest::InstallBrowserExtension { source } => {
            let id = format!("ext-mem-{}", data.browser_extensions.len() + 1);
            data.browser_extensions.push(BrowserExtensionEntry {
                id: id.clone(),
                name: format!("Extension ({})", source.chars().take(18).collect::<String>()),
                version: "1.0.0".into(),
                path: format!("/home/user/.local/share/akmux/browser-extensions/{id}"),
                source_url: Some(source),
                enabled: true,
                description: Some("Installed browser extension".into()),
                options_url: Some(format!("chrome-extension://{id}/options.html")),
            });
            data.browser_session = None;
            Ok(RpcResponse::BrowserExtensions(data.browser_extensions.clone()))
        }
        RpcRequest::ToggleBrowserExtension(ToggleBrowserExtensionParams { extension_id, enabled }) => {
            if let Some(ext) = data.browser_extensions.iter_mut().find(|e| e.id == extension_id) {
                ext.enabled = enabled;
            }
            Ok(RpcResponse::BrowserExtensions(data.browser_extensions.clone()))
        }
        RpcRequest::RemoveBrowserExtension { extension_id } => {
            data.browser_extensions.retain(|e| e.id != extension_id);
            Ok(RpcResponse::BrowserExtensions(data.browser_extensions.clone()))
        }
        RpcRequest::PackBrowserExtension { .. } => Ok(RpcResponse::BrowserDownload(BrowserDownloadEntry {
            id: "dl-ext-pack-1".into(),
            file_name: "extension-1.0.0.zip".into(),
            path: "/tmp/extension-1.0.0.zip".into(),
            size_bytes: 4096,
            created_at: now,
        })),
        RpcRequest::UpdateBrowserExtensions => Ok(RpcResponse::BrowserExtensions(data.browser_extensions.clone())),
        RpcRequest::ListBrowserPasswords => Ok(RpcResponse::BrowserPasswords(data.browser_passwords.clone())),
        RpcRequest::SaveBrowserPassword(SaveBrowserPasswordParams { origin, username, password }) => {
            let id = format!("pwd-mem-{}", data.browser_passwords.len() + 1);
            data.browser_passwords.push(BrowserPasswordEntry {
                id: id.clone(),
                origin,
                username,
                updated_at: now,
            });
            data.browser_password_secrets.insert(id, password);
            Ok(RpcResponse::BrowserPasswords(data.browser_passwords.clone()))
        }
        RpcRequest::DeleteBrowserPassword { id } => {
            data.browser_passwords.retain(|p| p.id != id);
            data.browser_password_secrets.remove(&id);
            Ok(RpcResponse::BrowserPasswords(data.browser_passwords.clone()))
        }
        RpcRequest::BrowserRevealPassword { id } => {
            let password = data
                .browser_password_secrets
                .get(&id)
                .cloned()
                .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("password {id} not found")))?;
            Ok(RpcResponse::BrowserPasswordSecret { id, password })
        }
        RpcRequest::ListBrowserContacts | RpcRequest::SaveBrowserContact { .. } | RpcRequest::DeleteBrowserContact { .. } => Ok(RpcResponse::BrowserContacts(vec![])),
        RpcRequest::ListMcpServers => Ok(RpcResponse::McpServers(vec![McpServerDto {
            agent: AgentKind::Codex,
            name: "filesystem".into(),
            transport: McpTransportKind::Stdio,
            command: Some("npx".into()),
            args: vec!["-y".into(), "@modelcontextprotocol/server-filesystem".into()],
            url: None,
            env_keys: vec![],
            enabled: true,
            source_path: "~/.codex/config.toml".into(),
        }])),
        RpcRequest::SaveMcpServer(p) => {
            let SaveMcpServerParams {
                agent,
                name,
                transport,
                command,
                args,
                url,
                enabled,
            } = *p;
            Ok(RpcResponse::McpServers(vec![McpServerDto {
                agent,
                name,
                transport,
                command,
                args,
                url,
                env_keys: vec![],
                enabled,
                source_path: "~/.codex/config.toml".into(),
            }]))
        }
        RpcRequest::ToggleMcpServer(_) | RpcRequest::DeleteMcpServer(_) => Ok(RpcResponse::McpServers(vec![])),
        RpcRequest::ListMarketplaces => Ok(RpcResponse::Marketplaces(data.marketplaces.clone())),
        RpcRequest::AddMarketplace(AddMarketplaceParams { name, kind, url }) => {
            let id = format!("mkt-mem-{}", data.marketplaces.len() + 1);
            data.marketplaces.push(MarketplaceSourceDto {
                id,
                name,
                kind,
                url,
                enabled: true,
                builtin: false,
            });
            Ok(RpcResponse::Marketplaces(data.marketplaces.clone()))
        }
        RpcRequest::RemoveMarketplace { id } => {
            data.marketplaces.retain(|m| m.id != id || m.builtin);
            Ok(RpcResponse::Marketplaces(data.marketplaces.clone()))
        }
        RpcRequest::ToggleMarketplace(ToggleIdParams { id, enabled }) => {
            if let Some(m) = data.marketplaces.iter_mut().find(|m| m.id == id) {
                m.enabled = enabled;
            }
            Ok(RpcResponse::Marketplaces(data.marketplaces.clone()))
        }
        RpcRequest::FetchMarketplaceCatalog { kind } => {
            let mut items = Vec::new();
            let enabled = &data.info.enabled_agents;
            for m in data.marketplaces.iter().filter(|m| m.enabled && m.kind == kind) {
                match m.kind {
                    MarketplaceKind::Plugin => {
                        let agents: Vec<AgentKind> = data
                            .installed_plugins
                            .iter()
                            .filter(|p| p.name == "PR Review Workflow")
                            .flat_map(|p| p.agents.iter().copied())
                            .collect();
                        let global = !enabled.is_empty() && enabled.iter().all(|a| agents.contains(a));
                        items.push(MarketplaceCatalogItemDto {
                            id: format!("{}::pr-review", m.id),
                            source_id: m.id.clone(),
                            source_name: m.name.clone(),
                            kind: MarketplaceKind::Plugin,
                            name: "PR Review Workflow".into(),
                            description: "Automated PR diff summarization and lint checks".into(),
                            version: "1.0.0".into(),
                            author: "Official".into(),
                            install_url: "https://github.com/openai/plugins/tree/main/plugins/linear".into(),
                            mcp_command: None,
                            mcp_args: vec![],
                            mcp_url: None,
                            installed: global || !agents.is_empty(),
                            installed_agents: agents,
                            installed_global: global,
                        });
                    }
                    MarketplaceKind::Mcp => {
                        let agents: Vec<AgentKind> = data.mcp_servers.iter().filter(|s| s.name == "mcp-filesystem").map(|s| s.agent).collect();
                        let global = !enabled.is_empty() && enabled.iter().all(|a| agents.contains(a));
                        items.push(MarketplaceCatalogItemDto {
                            id: "mcp-filesystem".into(),
                            source_id: m.id.clone(),
                            source_name: m.name.clone(),
                            kind: MarketplaceKind::Mcp,
                            name: "Filesystem".into(),
                            description: "Secure file operations MCP server".into(),
                            version: "1.0.0".into(),
                            author: "ModelContextProtocol".into(),
                            install_url: "https://registry.modelcontextprotocol.io/v0/servers?limit=40".into(),
                            mcp_command: Some("npx".into()),
                            mcp_args: vec!["-y".into(), "@modelcontextprotocol/server-filesystem".into(), ".".into()],
                            mcp_url: None,
                            installed: global || !agents.is_empty(),
                            installed_agents: agents,
                            installed_global: global,
                        });
                    }
                    MarketplaceKind::Skill => {
                        let mut agents = Vec::new();
                        let mut global = false;
                        for s in data
                            .skills
                            .iter()
                            .filter(|s| s.name == "release-notes-writer" || s.name.eq_ignore_ascii_case("Release Notes & Changelog"))
                        {
                            if s.scope == SkillScope::SharedGlobal {
                                global = true;
                            }
                            for &ag in &s.enabled_for_agents {
                                if !agents.contains(&ag) {
                                    agents.push(ag);
                                }
                            }
                        }
                        items.push(MarketplaceCatalogItemDto {
                            id: "release-notes-writer".into(),
                            source_id: m.id.clone(),
                            source_name: m.name.clone(),
                            kind: MarketplaceKind::Skill,
                            name: "Release Notes & Changelog".into(),
                            description: "Summarizes commits and PRs into clean release notes".into(),
                            version: "1.0.0".into(),
                            author: "Antigravity Skills".into(),
                            install_url: "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/api-design-principles".into(),
                            mcp_command: None,
                            mcp_args: vec![],
                            mcp_url: None,
                            installed: global || !agents.is_empty(),
                            installed_agents: agents,
                            installed_global: global,
                        });
                    }
                }
            }
            Ok(RpcResponse::MarketplaceCatalog(items))
        }
        RpcRequest::ListInstalledPlugins => Ok(RpcResponse::InstalledPlugins(data.installed_plugins.clone())),
        RpcRequest::InstallMarketplaceItem(InstallMarketplaceItemParams { item, scope, agent, .. }) => {
            let item = *item;
            match item.kind {
                MarketplaceKind::Skill => {
                    let slug = if !item.id.is_empty() { item.id.clone() } else { item.name.clone() };
                    let owner_tag = agent.map(|a| a.key()).unwrap_or("global");
                    let path = format!("/home/user/.agents/skills/{owner_tag}/{slug}");
                    let enabled_agents = match (scope, agent) {
                        (SkillScope::AgentGlobal, Some(a)) => vec![a],
                        _ => data.info.enabled_agents.clone(),
                    };
                    data.skills.retain(|s| s.path != path);
                    data.skills.push(SkillEntryDto {
                        id: path.clone(),
                        name: slug,
                        description: item.description,
                        path,
                        scope,
                        read_only: false,
                        owner_agent: if scope == SkillScope::AgentGlobal { agent } else { None },
                        enabled_for_agents: enabled_agents,
                        validation_warnings: vec![],
                    });
                    Ok(RpcResponse::Skills(data.skills.clone()))
                }
                MarketplaceKind::Mcp => {
                    let targets = agent.map(|a| vec![a]).unwrap_or_else(|| data.info.enabled_agents.clone());
                    for ag in targets {
                        data.mcp_servers.retain(|s| !(s.agent == ag && s.name == item.id));
                        data.mcp_servers.push(McpServerDto {
                            agent: ag,
                            name: item.id.clone(),
                            transport: if item.mcp_url.is_some() { McpTransportKind::Http } else { McpTransportKind::Stdio },
                            command: item.mcp_command.clone(),
                            args: item.mcp_args.clone(),
                            url: item.mcp_url.clone(),
                            env_keys: vec![],
                            enabled: true,
                            source_path: "~/.codex/config.toml".into(),
                        });
                    }
                    Ok(RpcResponse::McpServers(data.mcp_servers.clone()))
                }
                MarketplaceKind::Plugin => {
                    let id = format!("plg-mem-{}", data.installed_plugins.len() + 1);
                    let install_path = format!("/home/user/.local/share/akmux/plugins/{id}");
                    let new_agents = agent.map(|a| vec![a]).unwrap_or_else(|| data.info.enabled_agents.clone());
                    let mut merged = data.installed_plugins.iter().find(|p| p.name == item.name).map(|p| p.agents.clone()).unwrap_or_default();
                    for ag in new_agents {
                        if !merged.contains(&ag) {
                            merged.push(ag);
                        }
                    }
                    data.installed_plugins.retain(|p| p.name != item.name);
                    data.installed_plugins.push(InstalledPluginDto {
                        id,
                        name: item.name,
                        description: item.description,
                        version: if item.version.is_empty() { "1.0.0".into() } else { item.version },
                        source_url: item.install_url,
                        enabled: true,
                        agents: merged,
                        config_summary: item.mcp_command.map(|c| format!("{c} {}", item.mcp_args.join(" "))).unwrap_or_default(),
                        install_path,
                    });
                    Ok(RpcResponse::InstalledPlugins(data.installed_plugins.clone()))
                }
            }
        }
        RpcRequest::ToggleInstalledPlugin(ToggleIdParams { id, enabled }) => {
            if let Some(pl) = data.installed_plugins.iter_mut().find(|p| p.id == id) {
                pl.enabled = enabled;
            }
            Ok(RpcResponse::InstalledPlugins(data.installed_plugins.clone()))
        }
        RpcRequest::RemoveInstalledPlugin { id } => {
            data.installed_plugins.retain(|p| p.id != id);
            Ok(RpcResponse::InstalledPlugins(data.installed_plugins.clone()))
        }
        _ => Ok(RpcResponse::Ok),
    }
}
