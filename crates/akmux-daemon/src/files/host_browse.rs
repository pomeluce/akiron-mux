use std::fs;
use std::path::{Path, PathBuf};

use akmux_protocol::*;

/// Lists child directories at `path` (defaulting to `home_dir`) on the Host so Desktop/Mobile
/// share a uniform built-in folder picker across Local, WSL, SSH, and Remote E2EE Hosts (`#8`).
pub fn browse_host_directories(path: Option<&str>, home_dir: &Path, include_hidden: bool) -> Result<(String, Option<String>, Vec<HostDirEntry>), RpcError>
{
    browse_host_fs(path, home_dir, include_hidden, false, &[])
}

/// Lists directories and optionally extension-filtered files at `path` (defaulting to `home_dir`)
/// so Desktop/Mobile share one unified Cross-Host File & Folder Browser (`#8`, `#12`, `#17`).
pub fn browse_host_files(path: Option<&str>, home_dir: &Path, include_hidden: bool, extensions: &[String]) -> Result<(String, Option<String>, Vec<HostDirEntry>), RpcError>
{
    browse_host_fs(path, home_dir, include_hidden, true, extensions)
}

fn browse_host_fs(
    path: Option<&str>,
    home_dir: &Path,
    include_hidden: bool,
    include_files: bool,
    extensions: &[String],
) -> Result<(String, Option<String>, Vec<HostDirEntry>), RpcError>
{
    let raw = path.map(str::trim).filter(|s| !s.is_empty());
    let target = match raw {
        Some("~") => home_dir.to_path_buf(),
        Some(p) if p.starts_with("~/") => home_dir.join(&p[2..]),
        Some(p) => {
            let pb = PathBuf::from(p);
            if pb.is_absolute() {
                pb
            } else {
                home_dir.join(pb)
            }
        }
        None => home_dir.to_path_buf(),
    };
    let canon = fs::canonicalize(&target).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("directory `{}` unavailable: {e}", target.display())))?;
    if !canon.is_dir() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("`{}` is not a directory", canon.display())));
    }
    let clean_canon = PathBuf::from(crate::storage::strip_windows_verbatim_prefix(&canon.to_string_lossy()));
    let parent_path = clean_canon.parent().map(|p| p.to_string_lossy().replace('\\', "/"));
    let current_path = clean_canon.to_string_lossy().replace('\\', "/");

    let ext_filters: Vec<String> = extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();

    const MAX_BROWSE_ENTRIES: usize = 500;
    let mut entries = Vec::new();
    let rd = fs::read_dir(&canon).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("read_dir failed: {e}")))?;
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        let child_path = item.path();
        let Ok(meta) = fs::metadata(&child_path) else {
            continue;
        };
        let is_dir = meta.is_dir();
        if !is_dir {
            if !include_files || !meta.is_file() {
                continue;
            }
            if !ext_filters.is_empty() {
                let ext = child_path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if !ext_filters.iter().any(|allowed| allowed == &ext) {
                    continue;
                }
            }
        }
        let is_git_repo = is_dir && child_path.join(".git").exists();
        entries.push(HostDirEntry {
            name,
            path: crate::storage::strip_windows_verbatim_prefix(&child_path.to_string_lossy()).replace('\\', "/"),
            is_git_repo,
            is_dir,
            size_bytes: if is_dir { 0 } else { meta.len() },
        });
        if entries.len() >= MAX_BROWSE_ENTRIES {
            break;
        }
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok((current_path, parent_path, entries))
}
