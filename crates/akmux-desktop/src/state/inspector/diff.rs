//! Git Diff & Worktree controllers (`IN-06`~`IN-09`, `#20` Codex Changes + Commit History).

use akmux_protocol::*;

use crate::state::WorkspaceState;

impl WorkspaceState
{
    pub fn set_diff_scope(&mut self, scope: GitDiffScope) -> Result<(), RpcError>
    {
        let is_last_turn = matches!(scope, GitDiffScope::LastTurn);
        self.diff_scope = scope;
        if !is_last_turn {
            self.diff_target_turn_id = None;
        }
        self.diff_selected_file = None;
        self.refresh_active_diff()
    }

    pub fn refresh_git_commits(&mut self) -> Result<Vec<GitCommitInfo>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(cwd) = self.active_cwd() else {
            self.diff_commits.clear();
            return Ok(Vec::new());
        };
        if let Ok(RpcResponse::GitCommits(commits)) = client.call(RpcRequest::ListGitCommits(ListGitCommitsParams { cwd, limit: Some(30) })) {
            self.diff_commits = commits.clone();
            return Ok(commits);
        }
        Ok(self.diff_commits.clone())
    }

    pub fn apply_git_diff_response(&mut self, resp: RpcResponse)
    {
        if let RpcResponse::GitDiff {
            patch_unified,
            additions,
            deletions,
            files,
            ..
        } = resp
        {
            self.diff_patch = patch_unified;
            self.diff_additions = additions;
            self.diff_deletions = deletions;
            self.diff_files = files;
            if let Some(sel) = self.diff_selected_file.as_deref() {
                let norm_sel = sel.replace('\\', "/");
                if let Some(matched) = self.diff_files.iter().find(|f| f.path == sel || f.path.replace('\\', "/") == norm_sel) {
                    self.diff_selected_file = Some(matched.path.clone());
                } else {
                    self.diff_selected_file = None;
                }
            }
        }
    }

    pub fn refresh_active_diff(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd().ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace"))?;
        let thread_id = self.active_thread.as_ref().map(|t| t.summary.id.clone());
        let res = client.call(RpcRequest::GetGitDiff(GetGitDiffParams {
            cwd,
            scope: self.diff_scope.clone(),
            thread_id,
            turn_id: self.diff_target_turn_id.clone(),
        }));
        let resp = self.record_error(res)?;
        self.apply_git_diff_response(resp);
        Ok(())
    }

    pub fn stage_diff_file(&mut self, path: String) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd().ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace"))?;
        let res = client.call(RpcRequest::GitStageFile(GitPathParams { cwd, path }));
        self.record_error(res)?;
        let _ = self.refresh_active_diff();
        Ok(())
    }

    pub fn unstage_diff_file(&mut self, path: String) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd().ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace"))?;
        let res = client.call(RpcRequest::GitUnstageFile(GitPathParams { cwd, path }));
        self.record_error(res)?;
        let _ = self.refresh_active_diff();
        Ok(())
    }

    pub fn stage_all_diff(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd().ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace"))?;
        let res = client.call(RpcRequest::GitStageAll { cwd });
        self.record_error(res)?;
        let _ = self.refresh_active_diff();
        Ok(())
    }

    pub fn commit_active_diff(&mut self, message: String) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd().ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace"))?;
        let res = client.call(RpcRequest::GitCommit(GitCommitParams { cwd, message }));
        self.record_error(res)?;
        let _ = self.refresh_active_diff();
        Ok(())
    }

    pub fn discard_diff_file(&mut self, path: String) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd().ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace"))?;
        let res = client.call(RpcRequest::GitDiscardFile(GitPathParams { cwd, path }));
        self.record_error(res)?;
        let _ = self.refresh_active_diff();
        Ok(())
    }

    pub fn submit_inline_review_comment(&mut self, file_path: &str, line_start: u32, line_end: u32, snippet: &str, comment: &str) -> Result<(), RpcError>
    {
        if comment.trim().is_empty() {
            return Ok(());
        }
        let prompt = format_inline_review_prompt(file_path, line_start, line_end, snippet, comment);
        self.send_turn(prompt)
    }

    pub fn merge_active_worktree(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let worktree_id = self
            .active_thread
            .as_ref()
            .and_then(|t| t.summary.worktree_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "active thread is not bound to a worktree"))?;
        let res = client.call(RpcRequest::GitMergeWorktree { worktree_id });
        self.record_error(res)?;
        let _ = self.refresh_active_diff();
        Ok(())
    }

    pub fn handoff_active_worktree_to_local(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let worktree_id = self
            .active_thread
            .as_ref()
            .and_then(|t| t.summary.worktree_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "active thread is not bound to a worktree"))?;
        let res = client.call(RpcRequest::HandoffWorktreeToLocal { worktree_id });
        self.record_error(res)?;
        Ok(())
    }
}
