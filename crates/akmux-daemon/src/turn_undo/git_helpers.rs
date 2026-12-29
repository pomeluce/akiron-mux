use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use akmux_protocol::{RpcError, RpcErrorCode};
use sha2::{Digest, Sha256};
use similar::{ChangeTag, TextDiff};

use super::MAX_SNAPSHOT_FILE_BYTES;

const MAX_PATCH_LINES: usize = 2000;

pub(super) enum HeadFileState
{
    Present(Vec<u8>),
    TooLarge,
    Missing,
    Error,
}

pub(super) fn sanitize_id_segment(raw: &str) -> Result<String, RpcError>
{
    if raw.is_empty() || raw.len() > 128 || raw == "." || raw == ".." || raw.contains("..") || !raw.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid identifier: {raw}")));
    }
    Ok(raw.to_owned())
}

pub(super) fn is_safe_rel_path(rel: &str) -> bool
{
    let p = Path::new(rel);
    if rel.trim().is_empty() || p.is_absolute() {
        return false;
    }
    for comp in p.components() {
        match comp {
            Component::Normal(seg) if !seg.to_string_lossy().eq_ignore_ascii_case(".git") => {}
            _ => return false,
        }
    }
    true
}

/// Walks every path component under `repo_root` via `symlink_metadata`, strictly rejecting
/// any existing symlink (including dangling symlinks) BEFORE any read, mkdir, write, or unlink (`P1-2`).
pub(super) fn verify_no_symlink_components(repo_root: &Path, rel: &str) -> Result<(), RpcError>
{
    let mut current = repo_root.to_path_buf();
    for comp in Path::new(rel).components() {
        let Component::Normal(seg) = comp else {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "undo target escapes repository root"));
        };
        current.push(seg);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("symlink component rejected: {rel}")));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(RpcError::new(RpcErrorCode::Internal, err.to_string())),
        }
    }
    Ok(())
}

pub(super) fn file_mtime_ns(meta: &std::fs::Metadata) -> Option<i128>
{
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(dur.as_nanos() as i128)
}

pub(super) fn resolve_git_toplevel(cwd: &Path) -> Option<PathBuf>
{
    let clean_cwd = crate::storage::strip_windows_verbatim_prefix(&cwd.to_string_lossy());
    let out = crate::process_util::std_background_command("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&clean_cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if raw.is_empty() {
        return None;
    }
    crate::storage::canonicalize_clean(Path::new(&raw)).ok()
}

pub(super) fn list_porcelain_entries(repo_root: &Path) -> Option<Vec<(String, bool)>>
{
    let out = crate::process_util::std_background_command("git")
        .args(["status", "--porcelain", "-uall", "-z"])
        .current_dir(repo_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut paths = Vec::new();
    let mut iter = out.stdout.split(|&b| b == 0).filter(|s| !s.is_empty());
    while let Some(entry) = iter.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = String::from_utf8_lossy(&entry[..2]);
        let is_untracked = code == "??";
        let path = String::from_utf8_lossy(&entry[3..]).into_owned();
        if code.starts_with('R') || code.starts_with('C') {
            if let Some(old_src) = iter.next() {
                paths.push((String::from_utf8_lossy(old_src).into_owned(), false));
            }
        }
        paths.push((path, is_untracked));
    }
    Some(paths)
}

pub(super) fn git_head_exists(repo_root: &Path) -> bool
{
    crate::process_util::std_background_command("git")
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .current_dir(repo_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .is_ok_and(|o| o.status.success())
}

pub(super) fn git_read_head_file(repo_root: &Path, rel: &str) -> HeadFileState
{
    let spec = format!("HEAD:{rel}");
    let Ok(size_out) = crate::process_util::std_background_command("git")
        .args(["cat-file", "-s", &spec])
        .current_dir(repo_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
    else {
        return HeadFileState::Error;
    };
    if !size_out.status.success() {
        let stderr = String::from_utf8_lossy(&size_out.stderr).to_ascii_lowercase();
        if stderr.contains("does not exist") || stderr.contains("not a valid object name") || stderr.contains("exists on disk, but not in") {
            return HeadFileState::Missing;
        }
        return HeadFileState::Error;
    }
    let Ok(byte_len) = String::from_utf8_lossy(&size_out.stdout).trim().parse::<u64>() else {
        return HeadFileState::Error;
    };
    if byte_len > MAX_SNAPSHOT_FILE_BYTES {
        return HeadFileState::TooLarge;
    }
    let Ok(out) = crate::process_util::std_background_command("git")
        .args(["show", &spec])
        .current_dir(repo_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
    else {
        return HeadFileState::Error;
    };
    if !out.status.success() {
        return HeadFileState::Error;
    }
    if (out.stdout.len() as u64) > MAX_SNAPSHOT_FILE_BYTES {
        return HeadFileState::TooLarge;
    }
    HeadFileState::Present(out.stdout)
}

fn decode_utf8_text(bytes: &[u8]) -> Option<&str>
{
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// Builds a standards-compliant Git unified diff strictly comparing `before` vs `after`
/// for this single turn, guaranteeing valid `diff --git` headers and exact hunk line counts.
pub(super) fn build_per_turn_unified_patch(rel: &str, before: Option<&[u8]>, after: Option<&[u8]>) -> (String, u32, u32)
{
    match (before, after) {
        (None, Some(after_bytes)) => {
            let Some(after_str) = decode_utf8_text(after_bytes) else {
                return (
                    format!("diff --git a/{rel} b/{rel}\nnew file mode 100644\nBinary files /dev/null and b/{rel} differ\n"),
                    0,
                    0,
                );
            };
            let all_lines: Vec<&str> = after_str.lines().collect();
            let total_add = all_lines.len() as u32;
            if all_lines.is_empty() {
                return (format!("diff --git a/{rel} b/{rel}\nnew file mode 100644\n"), 0, 0);
            }
            let emit_count = all_lines.len().min(MAX_PATCH_LINES);
            let mut patch = format!("diff --git a/{rel} b/{rel}\nnew file mode 100644\n--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1,{emit_count} @@\n");
            for line in &all_lines[..emit_count] {
                patch.push('+');
                patch.push_str(line);
                patch.push('\n');
            }
            (patch, total_add, 0)
        }
        (Some(before_bytes), None) => {
            let Some(before_str) = decode_utf8_text(before_bytes) else {
                return (
                    format!("diff --git a/{rel} b/{rel}\ndeleted file mode 100644\nBinary files a/{rel} and /dev/null differ\n"),
                    0,
                    0,
                );
            };
            let all_lines: Vec<&str> = before_str.lines().collect();
            let total_del = all_lines.len() as u32;
            if all_lines.is_empty() {
                return (format!("diff --git a/{rel} b/{rel}\ndeleted file mode 100644\n"), 0, 0);
            }
            let emit_count = all_lines.len().min(MAX_PATCH_LINES);
            let mut patch = format!("diff --git a/{rel} b/{rel}\ndeleted file mode 100644\n--- a/{rel}\n+++ /dev/null\n@@ -1,{emit_count} +0,0 @@\n");
            for line in &all_lines[..emit_count] {
                patch.push('-');
                patch.push_str(line);
                patch.push('\n');
            }
            (patch, 0, total_del)
        }
        (Some(before_bytes), Some(after_bytes)) => {
            let (Some(before_str), Some(after_str)) = (decode_utf8_text(before_bytes), decode_utf8_text(after_bytes)) else {
                return (format!("diff --git a/{rel} b/{rel}\nBinary files a/{rel} and b/{rel} differ\n"), 0, 0);
            };
            let diff = TextDiff::from_lines(before_str, after_str);
            let mut additions = 0u32;
            let mut deletions = 0u32;
            for change in diff.iter_all_changes() {
                match change.tag() {
                    ChangeTag::Insert => additions = additions.saturating_add(1),
                    ChangeTag::Delete => deletions = deletions.saturating_add(1),
                    ChangeTag::Equal => {}
                }
            }
            let mut udiff = diff.unified_diff();
            udiff.context_radius(3);
            let mut patch = format!("diff --git a/{rel} b/{rel}\n--- a/{rel}\n+++ b/{rel}\n");
            let mut emitted_total = 0usize;
            for hunk in udiff.iter_hunks() {
                if emitted_total >= MAX_PATCH_LINES {
                    break;
                }
                let remaining = MAX_PATCH_LINES - emitted_total;
                let mut body = String::new();
                let mut old_start: Option<usize> = None;
                let mut new_start: Option<usize> = None;
                let mut old_count = 0usize;
                let mut new_count = 0usize;
                let mut hunk_lines = 0usize;

                for change in hunk.iter_changes() {
                    if hunk_lines >= remaining {
                        break;
                    }
                    if let Some(oi) = change.old_index() {
                        old_start.get_or_insert(oi + 1);
                    }
                    if let Some(ni) = change.new_index() {
                        new_start.get_or_insert(ni + 1);
                    }
                    let prefix = match change.tag() {
                        ChangeTag::Equal => {
                            old_count += 1;
                            new_count += 1;
                            ' '
                        }
                        ChangeTag::Delete => {
                            old_count += 1;
                            '-'
                        }
                        ChangeTag::Insert => {
                            new_count += 1;
                            '+'
                        }
                    };
                    let text = change.value().trim_end_matches('\n').trim_end_matches('\r');
                    body.push(prefix);
                    body.push_str(text);
                    body.push('\n');
                    hunk_lines += 1;
                }
                if hunk_lines == 0 {
                    continue;
                }
                let os = if old_count == 0 {
                    hunk.ops().first().map(|op| op.old_range().start).unwrap_or(0)
                } else {
                    old_start.unwrap_or(1)
                };
                let ns = if new_count == 0 {
                    hunk.ops().first().map(|op| op.new_range().start).unwrap_or(0)
                } else {
                    new_start.unwrap_or(1)
                };
                patch.push_str(&format!("@@ -{os},{old_count} +{ns},{new_count} @@\n"));
                patch.push_str(&body);
                emitted_total += hunk_lines;
            }
            if additions == 0 && deletions == 0 && before_str != after_str {
                (patch, 1, 1)
            } else {
                (patch, additions, deletions)
            }
        }
        (None, None) => (String::new(), 0, 0),
    }
}

/// Infers single-file Git status (`"A"`, `"D"`, or `"M"`) from a unified diff patch.
pub(crate) fn infer_diff_status_from_patch(patch: &str) -> &'static str
{
    for line in patch.lines().take(8) {
        if line.starts_with("new file mode ") || line == "--- /dev/null" {
            return "A";
        }
        if line.starts_with("deleted file mode ") || line == "+++ /dev/null" {
            return "D";
        }
    }
    "M"
}

/// Upgrades legacy persisted per-turn patches (missing `diff --git` or using `@@ -1,0 +1,N @@` for new files)
/// into valid Git unified diffs so historical turns also render cleanly in the diff viewer.
pub(crate) fn normalize_stored_file_patch(rel: &str, patch: &str) -> String
{
    let trimmed = patch.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let clean_rel = rel.trim_start_matches("./");
    let mut out = String::new();
    let has_git_header = trimmed.starts_with("diff --git ");
    let is_new = trimmed.lines().take(5).any(|l| l == "--- /dev/null" || l.starts_with("new file mode "));
    let is_del = trimmed.lines().take(5).any(|l| l == "+++ /dev/null" || l.starts_with("deleted file mode "));
    if !has_git_header {
        out.push_str(&format!("diff --git a/{clean_rel} b/{clean_rel}\n"));
        if is_new {
            out.push_str("new file mode 100644\n");
        } else if is_del {
            out.push_str("deleted file mode 100644\n");
        }
    }
    for line in trimmed.lines() {
        if is_new && line.starts_with("@@ -1,0 +") {
            out.push_str(&line.replacen("@@ -1,0 +", "@@ -0,0 +", 1));
        } else if is_del && line.starts_with("@@ -") && line.contains(" +1,0 @@") {
            out.push_str(&line.replacen(" +1,0 @@", " +0,0 @@", 1));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Safe single-file fallback for `LastTurn` when a persisted `FileDiff` had an empty patch
/// (e.g. legacy turn or newly created untracked file on disk).
pub(crate) fn synthesize_working_tree_file_patch(cwd: &Path, rel: &str) -> Option<(String, u32, u32, &'static str)>
{
    let clean_rel = rel.replace('\\', "/");
    let clean_rel = clean_rel.trim_start_matches("./");
    if !is_safe_rel_path(clean_rel) {
        return None;
    }
    let repo_root = resolve_git_toplevel(cwd)?;
    verify_no_symlink_components(&repo_root, clean_rel).ok()?;

    let after_bytes = match std::fs::symlink_metadata(repo_root.join(clean_rel)) {
        Ok(meta) if meta.file_type().is_file() && meta.len() <= MAX_SNAPSHOT_FILE_BYTES => std::fs::read(repo_root.join(clean_rel)).ok(),
        Ok(_) => return None,
        Err(_) => None,
    };
    let before_bytes = if git_head_exists(&repo_root) {
        match git_read_head_file(&repo_root, clean_rel) {
            HeadFileState::Present(b) => Some(b),
            HeadFileState::Missing => None,
            HeadFileState::TooLarge | HeadFileState::Error => return None,
        }
    } else {
        None
    };
    if before_bytes == after_bytes {
        return None;
    }
    let (patch, add, del) = build_per_turn_unified_patch(clean_rel, before_bytes.as_deref(), after_bytes.as_deref());
    if patch.is_empty() {
        return None;
    }
    let status = infer_diff_status_from_patch(&patch);
    Some((patch, add, del, status))
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String
{
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}
