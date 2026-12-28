//! Host-native Git Worktree lifecycle, Local ↔ Worktree handoff, Diff stats,
//! Commit, Merge, and Single-File Discard (`spec.md` §7.2 / PLAN Steps 2.1–2.2).
//!
//! Security & concurrency invariants:
//! - In-process `reserved_ports` guard prevents parallel Worktree `AKMUX_PORT` collisions.
//! - `run_setup_hook` concurrently drains stdout/stderr pipes (no 64 KiB pipe deadlock)
//!   and kills the entire child process group on timeout.
//! - `git_discard_file` verifies `cwd` is a Git repo root, rejects `.git` and symlinks,
//!   and handles both tracked and staged-only files safely.

mod diff;
mod git_ops;
mod hook;
mod lifecycle;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use thiserror::Error;

use git_ops::run_git;

pub const DEFAULT_SETUP_HOOK_TIMEOUT: Duration = Duration::from_secs(120);
pub const DEFAULT_PORT_RANGE_START: u16 = 4100;
pub const DEFAULT_PORT_RANGE_END: u16 = 4999;

#[derive(Debug, Error)]
pub enum WorktreeError
{
    #[error("git command failed: {0}")]
    Git(String),
    #[error("worktree has uncommitted changes; confirm force removal to proceed")]
    DirtyWorktree,
    #[error("merge conflict while merging `{branch}` into `{base}`: {details}")]
    MergeConflict
    {
        branch: String, base: String, details: String
    },
    #[error("setup hook timed out after {0:?}")]
    SetupHookTimeout(Duration),
    #[error("setup hook failed: {0}")]
    SetupHookFailed(String),
    #[error("invalid path or parameter: {0}")]
    Invalid(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type WorktreeResult<T> = Result<T, WorktreeError>;

#[derive(Clone, Debug)]
pub struct GitDiffSummary
{
    pub patch_unified: String,
    pub files_changed: u32,
    pub additions: u32,
    pub deletions: u32,
    pub files: Vec<GitDiffFileSummary>,
}

#[derive(Clone)]
pub struct GitWorktreeManager
{
    pub(super) worktrees_root: PathBuf,
    pub(super) setup_hook_timeout: Duration,
    port_range: (u16, u16),
    reserved_ports: Arc<Mutex<HashSet<u16>>>,
    pub(super) branch_prefix: Arc<Mutex<String>>,
    pub(super) auto_setup_hook: Arc<Mutex<bool>>,
}

impl GitWorktreeManager
{
    pub fn new(worktrees_root: impl Into<PathBuf>) -> Self
    {
        Self {
            worktrees_root: worktrees_root.into(),
            setup_hook_timeout: DEFAULT_SETUP_HOOK_TIMEOUT,
            port_range: (DEFAULT_PORT_RANGE_START, DEFAULT_PORT_RANGE_END),
            reserved_ports: Arc::new(Mutex::new(HashSet::new())),
            branch_prefix: Arc::new(Mutex::new("akmux/".to_owned())),
            auto_setup_hook: Arc::new(Mutex::new(true)),
        }
    }

    pub fn apply_settings(&self, settings: &HostWorkspaceSettings)
    {
        let prefix = settings.worktree_branch_prefix.trim();
        if !prefix.is_empty() {
            if let Ok(mut g) = self.branch_prefix.lock() {
                *g = if prefix.ends_with('/') { prefix.to_owned() } else { format!("{prefix}/") };
            }
        }
        if let Ok(mut g) = self.auto_setup_hook.lock() {
            *g = settings.worktree_auto_setup_hook;
        }
    }

    pub fn default_for_home(home: &Path) -> Self
    {
        Self::new(home.join(".akmux").join("worktrees"))
    }

    pub fn with_setup_hook_timeout(mut self, timeout: Duration) -> Self
    {
        self.setup_hook_timeout = timeout;
        self
    }

    pub fn worktrees_root(&self) -> &Path
    {
        &self.worktrees_root
    }

    pub fn inspect_repo_status(&self, repo_dir: &Path) -> (Option<String>, bool)
    {
        let branch = run_git(repo_dir, &["rev-parse", "--abbrev-ref", "HEAD"])
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let dirty = self.is_dirty(repo_dir).unwrap_or(false);
        (branch, dirty)
    }

    pub fn is_dirty(&self, dir: &Path) -> WorktreeResult<bool>
    {
        let out = run_git(dir, &["status", "--porcelain"])?;
        Ok(!out.trim().is_empty())
    }

    /// Atomically allocates an isolated localhost port avoiding both persisted worktrees
    /// and in-flight parallel worktree creations.
    pub fn allocate_port(&self, existing: &[WorktreeInfo]) -> Option<u16>
    {
        let mut reserved = self.reserved_ports.lock().ok()?;
        let used: HashSet<u16> = existing.iter().filter_map(|w| w.allocated_port).collect();
        for port in self.port_range.0..=self.port_range.1 {
            if used.contains(&port) || reserved.contains(&port) {
                continue;
            }
            if TcpListener::bind(("127.0.0.1", port)).is_ok() {
                reserved.insert(port);
                return Some(port);
            }
        }
        None
    }

    pub fn release_port(&self, port: Option<u16>)
    {
        if let (Some(p), Ok(mut reserved)) = (port, self.reserved_ports.lock()) {
            reserved.remove(&p);
        }
    }

    pub fn refresh_worktree_statuses(&self, worktrees: &mut [WorktreeInfo])
    {
        for wt in worktrees {
            let p = Path::new(&wt.path);
            wt.is_dirty = p.exists() && self.is_dirty(p).unwrap_or(false);
        }
    }
}
