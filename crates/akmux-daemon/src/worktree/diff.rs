use std::collections::{HashMap, HashSet};
use std::path::Path;

use akmux_protocol::*;

use super::git_ops::{run_git, run_git_bytes, verify_git_rel_path};
use super::{GitDiffSummary, GitWorktreeManager, WorktreeError, WorktreeResult};

const MAX_SYNTHETIC_UNTRACKED_FILE_BYTES: u64 = 256 * 1024;
const MAX_SYNTHETIC_UNTRACKED_TOTAL_BYTES: u64 = 2 * 1024 * 1024;

impl GitWorktreeManager
{
    /// Produces a unified Git diff plus per-file `(+additions, -deletions, status, staged)` statistics
    /// for the requested Codex-aligned `GitDiffScope` (`#15`).
    pub fn git_diff(&self, cwd: &Path) -> WorktreeResult<GitDiffSummary>
    {
        self.git_diff_scoped(cwd, GitDiffScope::Uncommitted)
    }

    pub fn git_list_commits(&self, cwd: &Path, limit: u32) -> WorktreeResult<Vec<GitCommitInfo>>
    {
        let cap = limit.clamp(1, 50).to_string();
        let out = run_git(cwd, &["log", "-n", &cap, "--format=%H%x1f%h%x1f%s%x1f%an%x1f%cI"]).unwrap_or_default();
        let mut commits = Vec::new();
        for line in out.lines() {
            let parts: Vec<&str> = line.split('\x1f').collect();
            if parts.len() >= 5 {
                commits.push(GitCommitInfo {
                    sha: parts[0].to_owned(),
                    short_sha: parts[1].to_owned(),
                    subject: parts[2].to_owned(),
                    author: parts[3].to_owned(),
                    committed_at: parts[4].to_owned(),
                });
            }
        }
        Ok(commits)
    }

    pub fn git_diff_scoped(&self, cwd: &Path, scope: GitDiffScope) -> WorktreeResult<GitDiffSummary>
    {
        match scope {
            GitDiffScope::Staged => {
                let patch_unified = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--cached"]).unwrap_or_default();
                let numstat = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--cached", "--numstat"]).unwrap_or_default();
                let name_status = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--cached", "--name-status"]).unwrap_or_default();
                let status_map = parse_name_status(&name_status);
                let (files, total_add, total_del) = parse_numstat_files(&numstat, &status_map, |_| true);
                return Ok(GitDiffSummary {
                    patch_unified,
                    files_changed: files.len() as u32,
                    additions: total_add,
                    deletions: total_del,
                    files,
                });
            }
            GitDiffScope::Unstaged => {
                let status_bytes = run_git_bytes(cwd, &["status", "--porcelain", "-uall", "-z"])?;
                let mut status_map = HashMap::new();
                let mut untracked_files = Vec::new();
                let mut iter = status_bytes.split(|&b| b == 0).filter(|s| !s.is_empty());
                while let Some(entry) = iter.next() {
                    if entry.len() < 4 {
                        continue;
                    }
                    let y = entry[1] as char;
                    let code = String::from_utf8_lossy(&entry[..2]).trim().to_owned();
                    let path = String::from_utf8_lossy(&entry[3..]).into_owned();
                    if code.starts_with('R') || code.starts_with('C') {
                        let _ = iter.next();
                    }
                    if code == "??" {
                        untracked_files.push(path.clone());
                        status_map.insert(path, "??".into());
                    } else if y != ' ' && y != '?' {
                        status_map.insert(path, y.to_string());
                    }
                }
                let mut patch_unified = run_git(cwd, &["-c", "core.quotepath=false", "diff"]).unwrap_or_default();
                let numstat = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--numstat"]).unwrap_or_default();
                let (mut files, mut total_add, total_del) = parse_numstat_files(&numstat, &status_map, |_| false);
                append_untracked_diffs(cwd, untracked_files, &mut patch_unified, &mut files, &mut total_add);
                return Ok(GitDiffSummary {
                    patch_unified,
                    files_changed: files.len() as u32,
                    additions: total_add,
                    deletions: total_del,
                    files,
                });
            }
            GitDiffScope::Committed { sha } => {
                let clean_sha = sha.trim();
                if clean_sha.len() < 4 || clean_sha.len() > 64 || !clean_sha.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(WorktreeError::Invalid(format!("invalid git commit SHA `{clean_sha}`")));
                }
                let patch_unified = run_git(
                    cwd,
                    &["-c", "core.quotepath=false", "show", "-m", "--first-parent", "--format=", "--patch", clean_sha, "--"],
                )?;
                let numstat = run_git(
                    cwd,
                    &["-c", "core.quotepath=false", "show", "-m", "--first-parent", "--format=", "--numstat", clean_sha, "--"],
                )
                .unwrap_or_default();
                let name_status = run_git(
                    cwd,
                    &["-c", "core.quotepath=false", "show", "-m", "--first-parent", "--format=", "--name-status", clean_sha, "--"],
                )
                .unwrap_or_default();
                let status_map = parse_name_status(&name_status);
                let (files, total_add, total_del) = parse_numstat_files(&numstat, &status_map, |_| false);
                return Ok(GitDiffSummary {
                    patch_unified,
                    files_changed: files.len() as u32,
                    additions: total_add,
                    deletions: total_del,
                    files,
                });
            }
            GitDiffScope::Branch => {
                let base_ref = detect_branch_base_ref(cwd);
                let range = format!("{base_ref}...HEAD");
                let patch_unified = run_git(cwd, &["-c", "core.quotepath=false", "diff", &range]).unwrap_or_default();
                let numstat = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--numstat", &range]).unwrap_or_default();
                let name_status = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--name-status", &range]).unwrap_or_default();
                let status_map = parse_name_status(&name_status);
                let (files, total_add, total_del) = parse_numstat_files(&numstat, &status_map, |_| false);
                return Ok(GitDiffSummary {
                    patch_unified,
                    files_changed: files.len() as u32,
                    additions: total_add,
                    deletions: total_del,
                    files,
                });
            }
            GitDiffScope::Uncommitted | GitDiffScope::LastTurn => {}
        }

        let status_bytes = run_git_bytes(cwd, &["status", "--porcelain", "-uall", "-z"])?;
        let mut status_map = HashMap::new();
        let mut staged_set = HashSet::new();
        let mut untracked_files = Vec::new();

        let mut iter = status_bytes.split(|&b| b == 0).filter(|s| !s.is_empty());
        while let Some(entry) = iter.next() {
            if entry.len() < 4 {
                continue;
            }
            let x = entry[0] as char;
            let code = String::from_utf8_lossy(&entry[..2]).trim().to_owned();
            let path = String::from_utf8_lossy(&entry[3..]).into_owned();
            // Rename/copy entries emit a second NUL-terminated source path we must skip
            if code.starts_with('R') || code.starts_with('C') {
                let _ = iter.next();
            }
            if code == "??" {
                untracked_files.push(path.clone());
            } else if x != ' ' && x != '?' {
                staged_set.insert(path.clone());
            }
            status_map.insert(path, code);
        }

        let mut patch_unified =
            run_git(cwd, &["-c", "core.quotepath=false", "diff", "HEAD"]).unwrap_or_else(|_| run_git(cwd, &["-c", "core.quotepath=false", "diff"]).unwrap_or_default());
        let numstat = run_git(cwd, &["-c", "core.quotepath=false", "diff", "--numstat", "HEAD"])
            .unwrap_or_else(|_| run_git(cwd, &["-c", "core.quotepath=false", "diff", "--numstat"]).unwrap_or_default());

        let (mut files, mut total_add, total_del) = parse_numstat_files(&numstat, &status_map, |p| staged_set.contains(p));
        append_untracked_diffs(cwd, untracked_files, &mut patch_unified, &mut files, &mut total_add);

        Ok(GitDiffSummary {
            patch_unified,
            files_changed: files.len() as u32,
            additions: total_add,
            deletions: total_del,
            files,
        })
    }

    pub fn git_stage_file(&self, cwd: &Path, rel_path: &str) -> WorktreeResult<()>
    {
        let (cwd_canon, _) = verify_git_rel_path(cwd, rel_path)?;
        run_git(&cwd_canon, &["--literal-pathspecs", "add", "--", rel_path])?;
        Ok(())
    }

    pub fn git_unstage_file(&self, cwd: &Path, rel_path: &str) -> WorktreeResult<()>
    {
        let (cwd_canon, _) = verify_git_rel_path(cwd, rel_path)?;
        if run_git(&cwd_canon, &["rev-parse", "--verify", "HEAD"]).is_ok() {
            run_git(&cwd_canon, &["--literal-pathspecs", "reset", "HEAD", "--", rel_path])?;
        } else {
            run_git(&cwd_canon, &["--literal-pathspecs", "rm", "--cached", "-f", "--", rel_path])?;
        }
        Ok(())
    }

    pub fn git_stage_all(&self, cwd: &Path) -> WorktreeResult<()>
    {
        run_git(cwd, &["add", "-A"])?;
        Ok(())
    }

    pub fn git_commit(&self, cwd: &Path, message: &str) -> WorktreeResult<String>
    {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(WorktreeError::Invalid("commit message must not be empty".into()));
        }
        if !self.is_dirty(cwd)? {
            return Err(WorktreeError::Invalid("working tree is clean; nothing to commit".into()));
        }
        // If user already staged specific files, commit staged index; otherwise stage all.
        let staged_names = run_git(cwd, &["diff", "--cached", "--name-only"]).unwrap_or_default();
        if staged_names.trim().is_empty() {
            run_git(cwd, &["add", "-A"])?;
        }
        run_git(cwd, &["commit", "-m", trimmed])
    }

    /// Safely discards uncommitted modifications for ONE relative file path inside a verified Git repo.
    /// Rejects non-Git directories, `.git/*` paths (case-insensitive), pathspec magic, traversal, and symlink escapes.
    pub fn git_discard_file(&self, cwd: &Path, rel_path: &str) -> WorktreeResult<()>
    {
        let (cwd_canon, _) = verify_git_rel_path(cwd, rel_path)?;
        let full = cwd_canon.join(rel_path);

        let exists_in_head = run_git(&cwd_canon, &["cat-file", "-e", &format!("HEAD:{rel_path}")]).is_ok();
        let tracked_in_index = run_git(&cwd_canon, &["--literal-pathspecs", "ls-files", "--error-unmatch", "--", rel_path]).is_ok();

        if exists_in_head {
            let _ = run_git(&cwd_canon, &["--literal-pathspecs", "reset", "HEAD", "--", rel_path]);
            run_git(&cwd_canon, &["--literal-pathspecs", "checkout", "HEAD", "--", rel_path])?;
        } else if tracked_in_index {
            // Newly staged file not yet in HEAD
            run_git(&cwd_canon, &["--literal-pathspecs", "rm", "-f", "--", rel_path])?;
        } else if let Ok(meta) = std::fs::symlink_metadata(&full) {
            if meta.file_type().is_file() || meta.file_type().is_symlink() {
                std::fs::remove_file(&full)?;
            }
        }
        Ok(())
    }
}

fn parse_name_status(name_status: &str) -> HashMap<String, String>
{
    let mut status_map = HashMap::new();
    for line in name_status.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 2 {
            let path = parts.last().copied().unwrap_or("").to_owned();
            status_map.insert(path, parts[0].chars().next().map(|c| c.to_string()).unwrap_or_else(|| "M".into()));
        }
    }
    status_map
}

fn append_untracked_diffs(cwd: &Path, untracked_files: Vec<String>, patch_unified: &mut String, files: &mut Vec<GitDiffFileSummary>, total_add: &mut u32)
{
    if untracked_files.is_empty() {
        return;
    }
    let repo_root = run_git(cwd, &["rev-parse", "--show-toplevel"])
        .ok()
        .and_then(|s| crate::storage::canonicalize_clean(Path::new(s.trim())).ok())
        .unwrap_or_else(|| cwd.to_path_buf());
    let mut synthetic_budget = 0u64;
    for rel in untracked_files {
        let full = repo_root.join(&rel);
        let Ok(meta) = std::fs::symlink_metadata(&full) else { continue };
        if !meta.file_type().is_file() {
            continue;
        }
        if meta.len() > MAX_SYNTHETIC_UNTRACKED_FILE_BYTES || synthetic_budget + meta.len() > MAX_SYNTHETIC_UNTRACKED_TOTAL_BYTES {
            files.push(GitDiffFileSummary {
                path: rel,
                additions: 0,
                deletions: 0,
                status: "??".into(),
                staged: false,
            });
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&full) {
            synthetic_budget += meta.len();
            let lines: Vec<&str> = content.lines().collect();
            let count = lines.len() as u32;
            *total_add = total_add.saturating_add(count);
            files.push(GitDiffFileSummary {
                path: rel.clone(),
                additions: count,
                deletions: 0,
                status: "??".into(),
                staged: false,
            });
            if !patch_unified.is_empty() && !patch_unified.ends_with('\n') {
                patch_unified.push('\n');
            }
            patch_unified.push_str(&format!(
                "diff --git a/{rel} b/{rel}\nnew file mode 100644\n--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1,{count} @@\n"
            ));
            for l in lines {
                patch_unified.push('+');
                patch_unified.push_str(l);
                patch_unified.push('\n');
            }
        }
    }
}

fn parse_numstat_files<F: Fn(&str) -> bool>(numstat: &str, status_map: &HashMap<String, String>, is_staged: F) -> (Vec<GitDiffFileSummary>, u32, u32)
{
    let mut files = Vec::new();
    let mut total_add = 0u32;
    let mut total_del = 0u32;
    for line in numstat.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3 {
            let add = parts[0].parse::<u32>().unwrap_or(0);
            let del = parts[1].parse::<u32>().unwrap_or(0);
            let path = parts[2].to_owned();
            let st = status_map.get(&path).cloned().unwrap_or_else(|| "M".into());
            let staged = is_staged(&path);
            total_add = total_add.saturating_add(add);
            total_del = total_del.saturating_add(del);
            files.push(GitDiffFileSummary {
                path,
                additions: add,
                deletions: del,
                status: st,
                staged,
            });
        }
    }
    (files, total_add, total_del)
}

fn detect_branch_base_ref(cwd: &Path) -> String
{
    for candidate in ["origin/HEAD", "main", "master", "develop"] {
        if run_git(cwd, &["rev-parse", "--verify", candidate]).is_ok() {
            if let Ok(mb) = run_git(cwd, &["merge-base", "HEAD", candidate]) {
                let sha = mb.trim();
                if !sha.is_empty() {
                    return sha.to_owned();
                }
            }
            return candidate.to_owned();
        }
    }
    if run_git(cwd, &["rev-parse", "--verify", "HEAD~1"]).is_ok() {
        "HEAD~1".into()
    } else {
        "HEAD".into()
    }
}
