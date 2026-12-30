//! Phase 4 RPC handlers: Enabled Agents gate, Models & Slash Commands discovery,
//! Jailed Workspace File Explorer, Multi-Agent Skill Manager, Multi-Tab Browser Navigation,
//! MCP/Marketplace Plugins, Terminal, and Host Workspace Settings (`docs/desktop-ui-spec.md`).

mod agents_files;
mod browser_ext;
mod helpers;
mod plugins_mcp;
mod settings;
mod skills;

use std::sync::Arc;

use akmux_protocol::*;

use super::{DaemonEngine, RpcCallerContext};

impl DaemonEngine
{
    pub(super) async fn handle_workspace_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::GetEnabledAgents
            | RpcRequest::SetEnabledAgents { .. }
            | RpcRequest::ListAgentModels { .. }
            | RpcRequest::GetAntigravityModelConfig
            | RpcRequest::SetAntigravityModelConfig(_)
            | RpcRequest::GetBrowserRuntimeStatus
            | RpcRequest::DownloadBrowserRuntime
            | RpcRequest::RemoveBrowserRuntime
            | RpcRequest::ListSlashCommands(_)
            | RpcRequest::ForkThread { .. }
            | RpcRequest::ListWorkspaceDir(_)
            | RpcRequest::ReadWorkspaceFile(_)
            | RpcRequest::ReadHostFile { .. }
            | RpcRequest::SetWatchedWorkspace { .. }
            | RpcRequest::SearchWorkspaceFiles(_) => self.handle_agents_and_files_rpc(req, caller).await,

            RpcRequest::ListSkills { .. }
            | RpcRequest::ReadSkillMarkdown { .. }
            | RpcRequest::SaveSkill(_)
            | RpcRequest::ListSkillFiles { .. }
            | RpcRequest::ReadSkillFile(_)
            | RpcRequest::SaveSkillFile(_)
            | RpcRequest::DeleteSkillFile(_)
            | RpcRequest::SaveSkillPackage(_)
            | RpcRequest::ImportSkill(_)
            | RpcRequest::DeleteSkill { .. }
            | RpcRequest::SetSkillAgentEnabled(_) => self.handle_skills_rpc(req, caller).await,

            RpcRequest::BrowserNewTab(_)
            | RpcRequest::BrowserSelectTab(_)
            | RpcRequest::BrowserCloseTab(_)
            | RpcRequest::BrowserGoBack { .. }
            | RpcRequest::BrowserGoForward { .. }
            | RpcRequest::BrowserReload { .. }
            | RpcRequest::BrowserFindInPage(_)
            | RpcRequest::BrowserSetZoom(_)
            | RpcRequest::BrowserPrintToPdf { .. }
            | RpcRequest::BrowserCaptureScreenshot(_)
            | RpcRequest::BrowserListHistory { .. }
            | RpcRequest::BrowserListDownloads
            | RpcRequest::BrowserClearData(_)
            | RpcRequest::BrowserOpenHeadedProfile(_)
            | RpcRequest::ListBrowserProfiles
            | RpcRequest::ClearBrowserProfile { .. }
            | RpcRequest::TestChromiumLaunch
            | RpcRequest::ListBrowserExtensions
            | RpcRequest::InstallBrowserExtension { .. }
            | RpcRequest::ToggleBrowserExtension(_)
            | RpcRequest::RemoveBrowserExtension { .. }
            | RpcRequest::PackBrowserExtension { .. }
            | RpcRequest::UpdateBrowserExtensions
            | RpcRequest::ListBrowserPasswords
            | RpcRequest::SaveBrowserPassword(_)
            | RpcRequest::DeleteBrowserPassword { .. }
            | RpcRequest::BrowserRevealPassword { .. }
            | RpcRequest::ListBrowserContacts
            | RpcRequest::SaveBrowserContact { .. }
            | RpcRequest::DeleteBrowserContact { .. } => self.handle_browser_and_ext_rpc(req, caller).await,

            RpcRequest::GetHostWorkspaceSettings | RpcRequest::SaveHostWorkspaceSettings { .. } | RpcRequest::SendTestPush => self.handle_settings_rpc(req, caller).await,

            RpcRequest::ListMcpServers
            | RpcRequest::SaveMcpServer(_)
            | RpcRequest::ToggleMcpServer(_)
            | RpcRequest::DeleteMcpServer(_)
            | RpcRequest::ListMarketplaces
            | RpcRequest::AddMarketplace(_)
            | RpcRequest::RemoveMarketplace { .. }
            | RpcRequest::ToggleMarketplace(_)
            | RpcRequest::FetchMarketplaceCatalog { .. }
            | RpcRequest::ListInstalledPlugins
            | RpcRequest::InstallMarketplaceItem(_)
            | RpcRequest::ToggleInstalledPlugin(_)
            | RpcRequest::RemoveInstalledPlugin { .. }
            | RpcRequest::OpenTerminalSession(_)
            | RpcRequest::TerminalWrite(_)
            | RpcRequest::TerminalResize(_)
            | RpcRequest::CloseTerminalSession { .. } => self.handle_plugins_mcp_terminal_rpc(req, caller).await,

            _ => Err(RpcError::new(RpcErrorCode::Unsupported, "unhandled workspace RPC")),
        }
    }
}
