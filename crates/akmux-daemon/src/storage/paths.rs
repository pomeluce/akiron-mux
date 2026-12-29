//! Timestamp formatting, path normalization, overlap checks, and deterministic three-zone CWD classification.

use std::path::{Path, PathBuf};

use akmux_protocol::*;
use chrono::Utc;

pub fn now_rfc3339() -> String
{
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Strips Windows verbatim device prefixes (`\\?\C:\...` -> `C:\...`, `\\?\UNC\srv\sh` -> `\\srv\sh`)
/// produced by `std::fs::canonicalize`, so paths remain compatible with Git for Windows, `cmd.exe`,
/// Agent CLIs, and prefix matching against non-canonical paths.
pub fn strip_windows_verbatim_prefix(raw: &str) -> String
{
    let rest = if let Some(r) = raw.strip_prefix(r"\\?\") {
        r
    } else if let Some(r) = raw.strip_prefix(r"\??\") {
        r
    } else {
        return raw.to_owned();
    };
    if let Some(unc) = rest.strip_prefix("UNC\\").or_else(|| rest.strip_prefix("unc\\")) {
        return format!(r"\\{unc}");
    }
    let bytes = rest.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return rest.to_owned();
    }
    raw.to_owned()
}

/// Canonicalizes `path` and strips Windows verbatim device prefixes (`\\?\C:\...` -> `C:\...`),
/// guaranteeing every caller comparing or persisting canonical paths gets the exact same format.
pub fn canonicalize_clean(path: &Path) -> std::io::Result<PathBuf>
{
    let canon = std::fs::canonicalize(path)?;
    Ok(PathBuf::from(strip_windows_verbatim_prefix(&canon.to_string_lossy())))
}

/// Canonicalizes a path for deterministic prefix matching. Falls back to lexical
/// normalization when the path does not yet exist on disk (e.g., unit tests or
/// recently deleted directories).
pub fn normalize_path(raw: &str) -> String
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let path = Path::new(trimmed);
    let resolved = canonicalize_clean(path).unwrap_or_else(|_| lexical_normalize(path));
    let mut s = strip_windows_verbatim_prefix(&resolved.to_string_lossy());
    while s.len() > 1 && (s.ends_with('/') || s.ends_with('\\')) {
        // Preserve Windows drive roots like `C:\` so they never decay into drive-relative `C:`.
        if s.len() == 3 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':' {
            break;
        }
        s.pop();
    }
    s
}

fn lexical_normalize(path: &Path) -> PathBuf
{
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Returns true iff `child` equals `parent` or is strictly inside `parent` using
/// component boundaries (preventing `/proj` from falsely matching `/proj-2`).
pub fn path_is_same_or_descendant(child: &str, parent: &str) -> bool
{
    if child.is_empty() || parent.is_empty() {
        return false;
    }
    Path::new(child).starts_with(Path::new(parent))
}

pub fn paths_overlap(a: &str, b: &str) -> bool
{
    path_is_same_or_descendant(a, b) || path_is_same_or_descendant(b, a)
}

/// Deterministic three-zone classification matching `spec.md` §7.5:
/// 1. Managed Worktree root -> owning Project
/// 2. Registered Projects -> longest normalized path prefix (Monorepo-safe)
/// 3. Session Space general root -> Session Space
/// 4. Everything else -> Discovered Inbox
pub fn classify_cwd(cwd: &str, general_root: &str, projects: &[Project], worktrees: &[WorktreeInfo]) -> (ThreadSpace, Option<ProjectId>, Option<WorktreeId>)
{
    let norm_cwd = normalize_path(cwd);
    if norm_cwd.is_empty() {
        return (ThreadSpace::Discovered, None, None);
    }

    // 1. Worktree priority (longest prefix in case of nested paths)
    let mut best_wt: Option<(&WorktreeInfo, usize)> = None;
    for wt in worktrees {
        let wt_norm = normalize_path(&wt.path);
        if path_is_same_or_descendant(&norm_cwd, &wt_norm) {
            let len = wt_norm.len();
            if best_wt.is_none_or(|(_, best)| len > best) {
                best_wt = Some((wt, len));
            }
        }
    }
    if let Some((wt, _)) = best_wt {
        return (ThreadSpace::Project, Some(wt.project_id.clone()), Some(wt.id.clone()));
    }

    // 2. Registered Projects (longest prefix match)
    let mut best_proj: Option<(&Project, usize)> = None;
    for proj in projects {
        let proj_norm = normalize_path(&proj.root_path);
        if path_is_same_or_descendant(&norm_cwd, &proj_norm) {
            let len = proj_norm.len();
            if best_proj.is_none_or(|(_, best)| len > best) {
                best_proj = Some((proj, len));
            }
        }
    }
    if let Some((proj, _)) = best_proj {
        return (ThreadSpace::Project, Some(proj.id.clone()), None);
    }

    // 3. Session Space general root
    let norm_general = normalize_path(general_root);
    if !norm_general.is_empty() && path_is_same_or_descendant(&norm_cwd, &norm_general) {
        return (ThreadSpace::Session, None, None);
    }

    // 4. Discovered Inbox
    (ThreadSpace::Discovered, None, None)
}
