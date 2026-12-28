use std::path::Path;

use akmux_protocol::*;

use super::git_ops::{apply_patch_stdin, copy_relative_file, list_untracked_files, run_git, sanitize_slug};
use super::{GitWorktreeManager, WorktreeError, WorktreeResult};
use crate::storage::{normalize_path, now_rfc3339};

impl GitWorktreeManager
{
    /// Creates an isolated Git worktree under `<worktrees_root>/<project-id>/<slug>`,
    /// runs the optional project `setup_hook` with `AKMUX_PORT` injected, and rolls back
    /// cleanly (removing directory, branch, and port reservation) if setup fails or times out.
    pub fn create_worktree(&self, project: &Project, branch_opt: Option<&str>, existing: &[WorktreeInfo]) -> WorktreeResult<WorktreeInfo>
    {
        let repo_root = Path::new(&project.root_path);
        let raw_head = run_git(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_owned();
        let base_branch = if raw_head == "HEAD" {
            // Detached HEAD: pin to exact commit SHA so worktree add succeeds reliably
            run_git(repo_root, &["rev-parse", "HEAD"])?.trim().to_owned()
        } else {
            raw_head
        };

        let prefix = self.branch_prefix.lock().map(|g| g.clone()).unwrap_or_else(|_| "akmux/".to_owned());
        let short_id = &uuid::Uuid::new_v4().to_string()[..8];
        let (slug, branch) = match branch_opt.map(str::trim).filter(|s| !s.is_empty()) {
            Some(b) => {
                if b.starts_with('-')
                    || b.chars().any(|c| c.is_control() || c.is_whitespace())
                    || b.contains("..")
                    || b.contains("@{")
                    || run_git(repo_root, &["check-ref-format", "--branch", b]).is_err()
                {
                    return Err(WorktreeError::Invalid(format!("invalid git branch name: {b}")));
                }
                let safe_slug = sanitize_slug(b);
                if safe_slug.is_empty() {
                    return Err(WorktreeError::Invalid(format!("invalid branch name: {b}")));
                }
                (format!("{safe_slug}-{short_id}"), b.to_owned())
            }
            None => (format!("wt-{short_id}"), format!("{prefix}wt-{short_id}")),
        };

        let proj_dir = self.worktrees_root.join(sanitize_slug(&project.id));
        std::fs::create_dir_all(&proj_dir)?;
        let wt_path = proj_dir.join(&slug);
        let wt_path_str = wt_path.to_string_lossy().into_owned();

        let branch_exists = run_git(repo_root, &["show-ref", "--verify", &format!("refs/heads/{branch}")]).is_ok();
        let created_new_branch = !branch_exists;
        if created_new_branch {
            run_git(repo_root, &["worktree", "add", "-b", &branch, &wt_path_str, &base_branch])?;
        } else {
            run_git(repo_root, &["worktree", "add", &wt_path_str, &branch])?;
        }

        let allocated_port = self.allocate_port(existing);

        let run_hooks = self.auto_setup_hook.lock().map(|g| *g).unwrap_or(true);
        if run_hooks {
            if let Some(hook) = project.setup_hook.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
                if let Err(err) = self.run_setup_hook(hook, &wt_path, repo_root, &branch, allocated_port) {
                    self.release_port(allocated_port);
                    let _ = run_git(repo_root, &["worktree", "remove", "--force", &wt_path_str]);
                    let _ = run_git(repo_root, &["worktree", "prune"]);
                    if created_new_branch {
                        let _ = run_git(repo_root, &["branch", "-D", &branch]);
                    }
                    let _ = std::fs::remove_dir_all(&wt_path);
                    return Err(err);
                }
            }
        }

        Ok(WorktreeInfo {
            id: format!("wt-{}", uuid::Uuid::new_v4()),
            project_id: project.id.clone(),
            slug,
            branch,
            base_branch,
            path: normalize_path(&wt_path_str),
            is_dirty: false,
            allocated_port,
            created_at: now_rfc3339(),
        })
    }

    pub fn remove_worktree(&self, project: &Project, wt: &WorktreeInfo, force: bool) -> WorktreeResult<()>
    {
        let wt_path = Path::new(&wt.path);
        if wt_path.exists() && !force && self.is_dirty(wt_path)? {
            return Err(WorktreeError::DirtyWorktree);
        }
        let repo_root = Path::new(&project.root_path);
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&wt.path);
        if wt_path.exists() {
            run_git(repo_root, &args)?;
        }
        let _ = run_git(repo_root, &["worktree", "prune"]);
        self.release_port(wt.allocated_port);
        // Clean up auto-generated ephemeral branches matching configured prefix when removed
        let prefix = self.branch_prefix.lock().map(|g| g.clone()).unwrap_or_else(|_| "akmux/".to_owned());
        if wt.branch.starts_with(&format!("{prefix}wt-")) || wt.branch.starts_with("akmux/wt-") {
            let _ = run_git(repo_root, &["branch", "-D", "--", &wt.branch]);
        }
        Ok(())
    }

    /// Applies tracked + untracked changes from a Worktree back into the main Project working tree.
    pub fn handoff_worktree_to_local(&self, project: &Project, wt: &WorktreeInfo) -> WorktreeResult<String>
    {
        let wt_path = Path::new(&wt.path);
        let repo_root = Path::new(&project.root_path);
        let patch = run_git(wt_path, &["diff", &wt.base_branch])?;
        let untracked = list_untracked_files(wt_path)?;

        if patch.trim().is_empty() && untracked.is_empty() {
            return Ok("No differences to apply from worktree to local workspace.".into());
        }
        if !patch.trim().is_empty() {
            apply_patch_stdin(repo_root, &patch)?;
        }
        for rel in &untracked {
            copy_relative_file(wt_path, repo_root, rel)?;
        }
        Ok(format!(
            "Applied worktree `{}` changes ({} untracked copied) into local workspace.",
            wt.branch,
            untracked.len()
        ))
    }

    /// Moves uncommitted tracked & untracked changes from the main Project working tree into a newly created Worktree.
    pub fn handoff_local_to_worktree(&self, project: &Project, branch_opt: Option<&str>, existing: &[WorktreeInfo]) -> WorktreeResult<WorktreeInfo>
    {
        let repo_root = Path::new(&project.root_path);
        let patch = run_git(repo_root, &["diff", "HEAD"])?;
        let untracked = list_untracked_files(repo_root)?;
        if patch.trim().is_empty() && untracked.is_empty() {
            return Err(WorktreeError::Invalid("main workspace has no uncommitted changes to hand off".into()));
        }
        let wt = self.create_worktree(project, branch_opt, existing)?;
        let wt_path = Path::new(&wt.path);
        let apply_res = (|| -> WorktreeResult<()> {
            if !patch.trim().is_empty() {
                apply_patch_stdin(wt_path, &patch)?;
            }
            for rel in &untracked {
                copy_relative_file(repo_root, wt_path, rel)?;
            }
            Ok(())
        })();

        if let Err(err) = apply_res {
            let _ = self.remove_worktree(project, &wt, true);
            let _ = run_git(repo_root, &["branch", "-D", &wt.branch]);
            return Err(err);
        }

        // Only clear main workspace AFTER all tracked + untracked changes landed safely in new worktree
        if let Err(err) = run_git(repo_root, &["reset", "--hard", "HEAD"]) {
            let _ = self.remove_worktree(project, &wt, true);
            return Err(err);
        }
        for rel in &untracked {
            let _ = std::fs::remove_file(repo_root.join(rel));
        }
        Ok(wt)
    }

    /// Merges the Worktree's branch cleanly into its `base_branch` on the main repo.
    /// Aborts cleanly on conflict without leaving the main working tree broken.
    pub fn merge_worktree(&self, project: &Project, wt: &WorktreeInfo) -> WorktreeResult<String>
    {
        let wt_path = Path::new(&wt.path);
        if wt_path.exists() && self.is_dirty(wt_path)? {
            return Err(WorktreeError::DirtyWorktree);
        }
        let repo_root = Path::new(&project.root_path);
        if self.is_dirty(repo_root)? {
            return Err(WorktreeError::Invalid("main workspace has uncommitted changes; commit or hand off before merging".into()));
        }
        // Verify base_branch is an actual local branch (not a detached SHA)
        if run_git(repo_root, &["show-ref", "--verify", &format!("refs/heads/{}", wt.base_branch)]).is_err() {
            return Err(WorktreeError::Invalid(format!(
                "base ref `{}` is detached; checkout a named branch before merging",
                wt.base_branch
            )));
        }
        let current_branch = run_git(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_owned();
        if current_branch != wt.base_branch {
            run_git(repo_root, &["checkout", &wt.base_branch])?;
        }
        match run_git(repo_root, &["merge", "--no-ff", &wt.branch, "-m", &format!("Merge branch '{}'", wt.branch)]) {
            Ok(out) => Ok(out),
            Err(WorktreeError::Git(details)) => {
                let _ = run_git(repo_root, &["merge", "--abort"]);
                Err(WorktreeError::MergeConflict {
                    branch: wt.branch.clone(),
                    base: wt.base_branch.clone(),
                    details,
                })
            }
            Err(other) => Err(other),
        }
    }
}
