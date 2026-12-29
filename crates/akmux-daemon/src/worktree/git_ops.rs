use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

use super::{WorktreeError, WorktreeResult};

/// Unified deep path validator for all single-file Git mutations (`stage`, `unstage`, `discard`).
/// Blocks pathspec magic (`:(glob)*`), case-insensitive `.git` access, traversal, control chars, and symlink escapes.
pub(super) fn verify_git_rel_path(cwd: &Path, rel_path: &str) -> WorktreeResult<(PathBuf, PathBuf)>
{
    let toplevel_raw = run_git(cwd, &["rev-parse", "--show-toplevel"])?;
    let repo_root = crate::storage::canonicalize_clean(Path::new(toplevel_raw.trim())).map_err(|e| WorktreeError::Invalid(format!("cannot canonicalize git root: {e}")))?;
    let cwd_canon = crate::storage::canonicalize_clean(cwd).map_err(|e| WorktreeError::Invalid(format!("invalid cwd: {e}")))?;
    if !cwd_canon.starts_with(&repo_root) {
        return Err(WorktreeError::Invalid("cwd is outside verified git repository".into()));
    }
    if rel_path.trim().is_empty() || rel_path.starts_with(':') || rel_path.chars().any(|c| c.is_control()) {
        return Err(WorktreeError::Invalid(format!("unsafe git pathspec: {rel_path}")));
    }
    let p = Path::new(rel_path);
    if p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
        return Err(WorktreeError::Invalid(format!("unsafe relative path: {rel_path}")));
    }
    if p.components()
        .any(|c| matches!(c, Component::Normal(seg) if seg.to_string_lossy().eq_ignore_ascii_case(".git")))
    {
        return Err(WorktreeError::Invalid("cannot mutate files inside .git".into()));
    }
    let full = cwd_canon.join(p);
    if let Some(parent) = full.parent() {
        if parent.exists() {
            let canon_parent = crate::storage::canonicalize_clean(parent)?;
            if !canon_parent.starts_with(&repo_root) {
                return Err(WorktreeError::Invalid("symlink escape outside git repository blocked".into()));
            }
        }
    }
    Ok((cwd_canon, repo_root))
}

pub(super) fn list_untracked_files(cwd: &Path) -> WorktreeResult<Vec<String>>
{
    let bytes = run_git_bytes(cwd, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    Ok(bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect())
}

pub(super) fn copy_relative_file(src_root: &Path, dst_root: &Path, rel: &str) -> WorktreeResult<()>
{
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() || rel_path.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
        return Err(WorktreeError::Invalid(format!("unsafe relative path during handoff: {rel}")));
    }
    let src = src_root.join(rel_path);
    let meta = std::fs::symlink_metadata(&src)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        // Never dereference symlinks during worktree handoff (`E4`)
        return Ok(());
    }
    let dst = dst_root.join(rel_path);
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(src, dst)?;
    Ok(())
}

pub(super) fn sanitize_slug(raw: &str) -> String
{
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

pub(super) fn run_git_bytes(cwd: &Path, args: &[&str]) -> WorktreeResult<Vec<u8>>
{
    let clean_cwd = crate::storage::strip_windows_verbatim_prefix(&cwd.to_string_lossy());
    let output = crate::process_util::std_background_command("git")
        .args(args)
        .current_dir(&clean_cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| WorktreeError::Git(format!("failed to invoke git: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let detail = if stderr.is_empty() { stdout } else { stderr };
        return Err(WorktreeError::Git(akmux_config::core::redaction::redact_text(&detail)));
    }
    Ok(output.stdout)
}

pub(super) fn run_git(cwd: &Path, args: &[&str]) -> WorktreeResult<String>
{
    let bytes = run_git_bytes(cwd, args)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn apply_patch_stdin(cwd: &Path, patch: &str) -> WorktreeResult<()>
{
    let clean_cwd = crate::storage::strip_windows_verbatim_prefix(&cwd.to_string_lossy());
    let mut child = crate::process_util::std_background_command("git")
        .args(["apply", "--3way", "--whitespace=nowarn"])
        .current_dir(&clean_cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(patch.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(WorktreeError::Git(format!("git apply failed: {err}")));
    }
    Ok(())
}
