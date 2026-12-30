//! Core RPC router and shared helpers for `DaemonEngine`.

mod automations;
mod branches_rpc;
mod git_worktrees;
mod projects;
mod providers;
mod thread_read;
mod threads;
mod turns_rpc;

use std::sync::Arc;

use akmux_protocol::*;

use super::{map_join_err, map_storage_err, DaemonEngine, RpcCallerContext};
use crate::drivers::BoxFuture;

impl DaemonEngine
{
    pub fn handle_rpc<'a>(self: &'a Arc<Self>, req: RpcRequest) -> BoxFuture<'a, Result<RpcResponse, RpcError>>
    {
        self.handle_rpc_with_context(req, RpcCallerContext::Local)
    }

    pub fn handle_rpc_with_context<'a>(self: &'a Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> BoxFuture<'a, Result<RpcResponse, RpcError>>
    {
        Box::pin(async move { self.handle_rpc_inner(req, caller).await })
    }

    async fn handle_rpc_inner(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            // ---- Host, Subscriptions, Session Groups & Projects ----
            RpcRequest::HostPing
            | RpcRequest::HostGetInfo
            | RpcRequest::DaemonShutdown
            | RpcRequest::BrowseHostDirectories(_)
            | RpcRequest::BrowseHostFiles(_)
            | RpcRequest::SubscribeEvents { .. }
            | RpcRequest::ListSessionGroups
            | RpcRequest::CreateSessionGroup { .. }
            | RpcRequest::UpdateSessionGroup(_)
            | RpcRequest::DeleteSessionGroup { .. }
            | RpcRequest::ListProjects
            | RpcRequest::RegisterProject(_)
            | RpcRequest::UpdateProject(_)
            | RpcRequest::RemoveProject { .. } => self.handle_host_and_projects_rpc(req, caller).await,

            // ---- Threads & Native History ----
            RpcRequest::ListThreads { .. }
            | RpcRequest::GetThread { .. }
            | RpcRequest::CreateThread(_)
            | RpcRequest::MoveThreadToGroup(_)
            | RpcRequest::PromoteDiscoveredToProject(_)
            | RpcRequest::UpdateThreadMeta(_)
            | RpcRequest::UpdateThreadMcpPolicy(_)
            | RpcRequest::DeleteThread(_)
            | RpcRequest::RestoreHiddenNativeSessions
            | RpcRequest::ScanNativeHistory => self.handle_threads_rpc(req).await,

            // ---- Turns, Approvals, Questions & Attachments ----
            RpcRequest::EditAndResendTurn(params) => self.handle_edit_and_resend_turn(*params).await,
            RpcRequest::SwitchTurnBranch(params) => self.handle_switch_turn_branch(params).await,
            RpcRequest::SendTurn(_)
            | RpcRequest::RecallQueuedTurn { .. }
            | RpcRequest::SendQueuedTurnNow { .. }
            | RpcRequest::CancelTurn { .. }
            | RpcRequest::RespondApproval(_)
            | RpcRequest::RespondQuestion(_)
            | RpcRequest::StageAttachmentChunk(_) => self.handle_turns_rpc(req).await,

            // ---- Provider Config & Host Vault ----
            RpcRequest::GetHostVaultStatus
            | RpcRequest::UnlockHostVault { .. }
            | RpcRequest::ListProviderSnapshots { .. }
            | RpcRequest::QueryOfficialQuotas { .. }
            | RpcRequest::SaveProviderProfile(_)
            | RpcRequest::DeleteProviderProfile(_)
            | RpcRequest::ClearProviderSecret(_)
            | RpcRequest::PreviewProviderApply(_)
            | RpcRequest::ApplyProviderProfile(_)
            | RpcRequest::ImportNativeProviderPreview { .. }
            | RpcRequest::ImportNativeProviderConfirm(_)
            | RpcRequest::ListProviderBackups { .. }
            | RpcRequest::RestoreProviderBackup(_) => self.handle_providers_rpc(req).await,

            // ---- Worktrees & Git Diff / Commit / Merge / Discard ----
            RpcRequest::ListWorktrees { .. }
            | RpcRequest::ListAllWorktrees
            | RpcRequest::CreateWorktree(_)
            | RpcRequest::RemoveWorktree(_)
            | RpcRequest::HandoffWorktreeToLocal { .. }
            | RpcRequest::HandoffLocalToWorktree(_)
            | RpcRequest::GetGitDiff(_)
            | RpcRequest::ListGitCommits(_)
            | RpcRequest::GitStageFile(_)
            | RpcRequest::GitUnstageFile(_)
            | RpcRequest::GitStageAll { .. }
            | RpcRequest::GitCommit(_)
            | RpcRequest::GitMergeWorktree { .. }
            | RpcRequest::GitDiscardFile(_)
            | RpcRequest::UndoTurnEdits(_) => self.handle_git_worktrees_rpc(req).await,

            // ---- Built-in Browser (Phase 2), Scheduled Tasks, Pairing & Push ----
            RpcRequest::ListBrowserSessions
            | RpcRequest::OpenBrowserSession(_)
            | RpcRequest::CloseBrowserSession { .. }
            | RpcRequest::BrowserNavigate(_)
            | RpcRequest::BrowserSetTakeover(_)
            | RpcRequest::BrowserSetViewport(_)
            | RpcRequest::BrowserResizeViewport(_)
            | RpcRequest::BrowserDispatchInput(_)
            | RpcRequest::BrowserPickElement(_)
            | RpcRequest::BrowserHoverElement(_)
            | RpcRequest::BrowserClearHover { .. }
            | RpcRequest::BrowserGetDiagnostics { .. }
            | RpcRequest::BrowserOpenLocalProxy(_)
            | RpcRequest::ListScheduledTasks
            | RpcRequest::SaveScheduledTask { .. }
            | RpcRequest::DeleteScheduledTask { .. }
            | RpcRequest::RunScheduledTaskNow { .. }
            | RpcRequest::ListScheduleRuns(_)
            | RpcRequest::ListAutomationInbox
            | RpcRequest::ListAuthorizedDevices
            | RpcRequest::RevokeAuthorizedDevice { .. }
            | RpcRequest::CreatePairingOffer { .. }
            | RpcRequest::RegisterDevicePushToken(_)
            | RpcRequest::UnregisterDevicePushToken { .. } => self.handle_automations_and_browser_rpc(req, caller).await,

            // ---- Phase 4: Enabled Agents, Models, Slash Commands, Files, Skills, Browser Tabs & Settings ----
            other => self.handle_workspace_rpc(other, caller).await,
        }
    }

    pub(super) fn validate_git_cwd(&self, cwd: &str) -> Result<String, RpcError>
    {
        self.validate_workspace_cwd(cwd)
    }

    pub(super) fn find_project(&self, project_id: &str) -> Result<Project, RpcError>
    {
        self.storage
            .list_projects()
            .map_err(map_storage_err)?
            .into_iter()
            .find(|p| p.id == project_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("project {project_id}")))
    }

    pub(super) fn find_worktree(&self, worktree_id: &str) -> Result<WorktreeInfo, RpcError>
    {
        self.storage
            .list_worktrees(None)
            .map_err(map_storage_err)?
            .into_iter()
            .find(|w| w.id == worktree_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("worktree {worktree_id}")))
    }

    pub(in crate::engine) fn require_providers(&self) -> Result<Arc<crate::providers::ProviderManager>, RpcError>
    {
        self.providers.clone().ok_or_else(|| {
            RpcError::new(
                RpcErrorCode::Unsupported,
                self.provider_init_error.clone().unwrap_or_else(|| "provider manager not configured".into()),
            )
        })
    }

    pub(in crate::engine) async fn run_native_history_scan_blocking(&self) -> Result<(), RpcError>
    {
        let scanner = self.scanner.clone();
        let storage = self.storage.clone();
        let enabled = self.enabled_agents_set();
        tokio::task::spawn_blocking(move || scanner.scan_for_agents(&storage, &enabled))
            .await
            .map_err(map_join_err)?
            .map_err(map_storage_err)?;
        Ok(())
    }
}
