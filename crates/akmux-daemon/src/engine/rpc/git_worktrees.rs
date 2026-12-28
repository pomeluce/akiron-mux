//! RPC handlers for Git Worktrees, Diff inspection, Commits, Staging, Merging, and Turn Undo.

use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_join_err, map_storage_err, map_worktree_err, DaemonEngine};

impl DaemonEngine
{
    pub(super) async fn handle_git_worktrees_rpc(self: &Arc<Self>, req: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::ListWorktrees { project_id } => {
                let mut list = self.storage.list_worktrees(Some(&project_id)).map_err(map_storage_err)?;
                let wt_mgr = self.worktrees.clone();
                list = tokio::task::spawn_blocking(move || {
                    wt_mgr.refresh_worktree_statuses(&mut list);
                    list
                })
                .await
                .map_err(map_join_err)?;
                Ok(RpcResponse::Worktrees(list))
            }
            RpcRequest::ListAllWorktrees => {
                let mut list = self.storage.list_worktrees(None).map_err(map_storage_err)?;
                let wt_mgr = self.worktrees.clone();
                list = tokio::task::spawn_blocking(move || {
                    wt_mgr.refresh_worktree_statuses(&mut list);
                    list
                })
                .await
                .map_err(map_join_err)?;
                Ok(RpcResponse::Worktrees(list))
            }
            RpcRequest::CreateWorktree(ProjectBranchParams { project_id, branch }) => {
                let proj = self.find_project(&project_id)?;
                let existing = self.storage.list_worktrees(None).map_err(map_storage_err)?;
                let wt_mgr = self.worktrees.clone();
                let wt = tokio::task::spawn_blocking(move || wt_mgr.create_worktree(&proj, branch.as_deref(), &existing))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                self.storage.insert_worktree(&wt).map_err(map_storage_err)?;
                Ok(RpcResponse::Worktree(wt))
            }
            RpcRequest::RemoveWorktree(RemoveWorktreeParams { worktree_id, force }) => {
                let wt = self.find_worktree(&worktree_id)?;
                let proj = self.find_project(&wt.project_id)?;
                let wt_mgr = self.worktrees.clone();
                let wt_clone = wt.clone();
                tokio::task::spawn_blocking(move || wt_mgr.remove_worktree(&proj, &wt_clone, force))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                let _ = self.storage.delete_worktree(&worktree_id).map_err(map_storage_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::HandoffWorktreeToLocal { worktree_id } => {
                let wt = self.find_worktree(&worktree_id)?;
                let proj = self.find_project(&wt.project_id)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.handoff_worktree_to_local(&proj, &wt))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::HandoffLocalToWorktree(ProjectBranchParams { project_id, branch }) => {
                let proj = self.find_project(&project_id)?;
                let existing = self.storage.list_worktrees(None).map_err(map_storage_err)?;
                let wt_mgr = self.worktrees.clone();
                let wt = tokio::task::spawn_blocking(move || wt_mgr.handoff_local_to_worktree(&proj, branch.as_deref(), &existing))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                self.storage.insert_worktree(&wt).map_err(map_storage_err)?;
                Ok(RpcResponse::Worktree(wt))
            }
            RpcRequest::GetGitDiff(GetGitDiffParams { cwd, scope, thread_id, turn_id }) => {
                if scope == GitDiffScope::LastTurn {
                    if let Some(tid) = thread_id.as_deref() {
                        if let Ok(Some(thread)) = self.storage.get_thread(tid) {
                            self.require_agent_enabled(thread.summary.agent)?;
                            let selected_turn = match turn_id.as_deref() {
                                Some(target_turn) => thread.turns.iter().find(|t| t.id == target_turn),
                                None => thread
                                    .turns
                                    .iter()
                                    .rev()
                                    .find(|t| t.items.iter().any(|i| matches!(i, CanonicalTimelineItem::FileDiff { .. }))),
                            };
                            if let Some(turn) = selected_turn {
                                // Deduplicate by normalized path (keeping latest) and normalize/synthesize patches
                                // so newly added, modified, and deleted files all render cleanly in LastTurn.
                                let verified_cwd = self.validate_git_cwd(&cwd).ok().map(PathBuf::from);
                                let mut dedup: Vec<(String, String, u32, u32)> = Vec::new();
                                for item in &turn.items {
                                    if let CanonicalTimelineItem::FileDiff {
                                        path,
                                        patch_unified,
                                        additions,
                                        deletions,
                                        ..
                                    } = item
                                    {
                                        let norm_path = path.replace('\\', "/").trim_start_matches("./").to_owned();
                                        if let Some(existing) = dedup.iter_mut().find(|(p, _, _, _)| p == &norm_path) {
                                            existing.2 = *additions;
                                            existing.3 = *deletions;
                                            if !patch_unified.trim().is_empty() {
                                                existing.1 = patch_unified.clone();
                                            }
                                        } else {
                                            dedup.push((norm_path, patch_unified.clone(), *additions, *deletions));
                                        }
                                    }
                                }
                                let (patch, files, total_add, total_del) = tokio::task::spawn_blocking(move || {
                                    let mut patch = String::new();
                                    let mut files = Vec::new();
                                    let mut total_add = 0u32;
                                    let mut total_del = 0u32;
                                    for (path, raw_patch, mut add, mut del) in dedup {
                                        let mut norm_patch = crate::turn_undo::git_helpers::normalize_stored_file_patch(&path, &raw_patch);
                                        let mut status = crate::turn_undo::git_helpers::infer_diff_status_from_patch(&norm_patch);
                                        if norm_patch.trim().is_empty() {
                                            if let Some(ref cwd_path) = verified_cwd {
                                                if let Some((synth, s_add, s_del, s_status)) = crate::turn_undo::git_helpers::synthesize_working_tree_file_patch(cwd_path, &path) {
                                                    norm_patch = synth;
                                                    if add == 0 && del == 0 {
                                                        add = s_add;
                                                        del = s_del;
                                                    }
                                                    status = s_status;
                                                }
                                            }
                                        }
                                        if !norm_patch.trim().is_empty() {
                                            if !patch.is_empty() && !patch.ends_with('\n') {
                                                patch.push('\n');
                                            }
                                            patch.push_str(&norm_patch);
                                        }
                                        total_add = total_add.saturating_add(add);
                                        total_del = total_del.saturating_add(del);
                                        files.push(GitDiffFileSummary {
                                            path,
                                            additions: add,
                                            deletions: del,
                                            status: status.into(),
                                            staged: false,
                                        });
                                    }
                                    (patch, files, total_add, total_del)
                                })
                                .await
                                .map_err(map_join_err)?;
                                return Ok(RpcResponse::GitDiff {
                                    patch_unified: patch,
                                    files_changed: files.len() as u32,
                                    additions: total_add,
                                    deletions: total_del,
                                    files,
                                });
                            }
                        }
                    }
                    return Ok(RpcResponse::GitDiff {
                        patch_unified: String::new(),
                        files_changed: 0,
                        additions: 0,
                        deletions: 0,
                        files: Vec::new(),
                    });
                }
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                let summary = tokio::task::spawn_blocking(move || wt_mgr.git_diff_scoped(std::path::Path::new(&verified_cwd), scope))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::GitDiff {
                    patch_unified: summary.patch_unified,
                    files_changed: summary.files_changed,
                    additions: summary.additions,
                    deletions: summary.deletions,
                    files: summary.files,
                })
            }
            RpcRequest::ListGitCommits(ListGitCommitsParams { cwd, limit }) => {
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                let cap = limit.unwrap_or(25);
                let commits = tokio::task::spawn_blocking(move || wt_mgr.git_list_commits(std::path::Path::new(&verified_cwd), cap))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::GitCommits(commits))
            }
            RpcRequest::GitStageFile(GitPathParams { cwd, path }) => {
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.git_stage_file(std::path::Path::new(&verified_cwd), &path))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GitUnstageFile(GitPathParams { cwd, path }) => {
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.git_unstage_file(std::path::Path::new(&verified_cwd), &path))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GitStageAll { cwd } => {
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.git_stage_all(std::path::Path::new(&verified_cwd)))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GitCommit(GitCommitParams { cwd, message }) => {
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.git_commit(std::path::Path::new(&verified_cwd), &message))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GitMergeWorktree { worktree_id } => {
                let wt = self.find_worktree(&worktree_id)?;
                let proj = self.find_project(&wt.project_id)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.merge_worktree(&proj, &wt))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GitDiscardFile(GitPathParams { cwd, path }) => {
                let verified_cwd = self.validate_git_cwd(&cwd)?;
                let wt_mgr = self.worktrees.clone();
                tokio::task::spawn_blocking(move || wt_mgr.git_discard_file(std::path::Path::new(&verified_cwd), &path))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_worktree_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::UndoTurnEdits(UndoTurnEditsParams { thread_id, turn_id }) => {
                let thread = self
                    .storage
                    .get_thread(&thread_id)
                    .map_err(map_storage_err)?
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
                let verified_cwd = PathBuf::from(self.validate_workspace_cwd(&thread.summary.cwd)?);
                let undo = self.turn_undo.clone();
                let tid = thread_id.clone();
                let turn = turn_id.clone();
                let (restored_files, removed_files) = tokio::task::spawn_blocking(move || undo.undo_turn(&tid, &turn, Some(&verified_cwd)))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::TurnUndoResult { restored_files, removed_files })
            }
            _ => unreachable!("routed exclusively from handle_rpc_inner"),
        }
    }
}
