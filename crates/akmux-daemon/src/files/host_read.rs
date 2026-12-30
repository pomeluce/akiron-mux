//! Safe read-only external host file preview (`ReadHostFile`) (`#3`, `#12`, `#13`).
//!
//! Allows the Inspector file viewer to preview readable files referenced in chat output
//! (images, Markdown, code, Office/PDF/HTML documents) even when outside the active project
//! directory, while keeping the workspace File Tree strictly anchored to the active project.

use std::path::{Component, Path, PathBuf};

use akmux_protocol::*;

use super::{build_file_preview, DEFAULT_MAX_HOST_PREVIEW_BYTES};

/// Resolves an external host file path safely (expanding `~/`, rejecting `..`, requiring regular file).
pub fn read_host_file(raw_path: &str, max_bytes: Option<u64>) -> Result<WorkspaceFilePreview, RpcError>
{
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "file path is empty"));
    }
    let expanded = expand_user_path(trimmed)?;
    if !expanded.is_absolute() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("host file path `{trimmed}` must be absolute")));
    }
    if expanded.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("path `{trimmed}` must not contain `..`")));
    }
    let canon = crate::storage::canonicalize_clean(&expanded).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("file `{trimmed}` not found: {e}")))?;
    if !canon.is_file() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("`{trimmed}` is not a regular file")));
    }

    let display_path = canon.to_string_lossy().replace('\\', "/");
    let cap = max_bytes.unwrap_or(DEFAULT_MAX_HOST_PREVIEW_BYTES).min(16 * 1024 * 1024);
    build_file_preview(&canon, display_path, WorkspaceFileGitStatus::None, true, cap)
}

fn expand_user_path(raw: &str) -> Result<PathBuf, RpcError>
{
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        let home = dirs::home_dir().ok_or_else(|| RpcError::new(RpcErrorCode::Internal, "home directory unavailable"))?;
        Ok(home.join(rest))
    } else if raw == "~" {
        dirs::home_dir().ok_or_else(|| RpcError::new(RpcErrorCode::Internal, "home directory unavailable"))
    } else {
        Ok(Path::new(raw).to_path_buf())
    }
}
