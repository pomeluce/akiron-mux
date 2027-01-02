//! Strictly jailed read-only Workspace File Explorer service (`docs/desktop-ui-spec.md` `IN-01`~`IN-05`).
//!
//! Security & performance invariants:
//! - Every path is canonicalized and verified to stay strictly inside the canonicalized workspace `cwd`.
//! - Never follows symlinks escaping the workspace root.
//! - Caps text/image reads at `max_bytes` (default 512 KiB) and classifies binary/oversized files safely.
//! - Annotates entries with live Git porcelain status (`M`/`A`/`D`/`U`/`R`) when inside a Git repository.

mod documents;
mod host_browse;
mod host_read;
mod meta;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use akmux_protocol::*;
use base64::Engine;

use documents::{document_format_for_ext, parse_document};
use meta::{git_status_map, image_mime_for_ext, infer_language_for_file, lookup_git_status};

pub use host_browse::{browse_host_directories, browse_host_files};
pub use host_read::read_host_file;

pub const DEFAULT_MAX_PREVIEW_BYTES: u64 = 512 * 1024;
pub const DEFAULT_MAX_HOST_PREVIEW_BYTES: u64 = 8 * 1024 * 1024;
/// Raw image byte limit so base64 (+33% ≈ 12 MiB) always fits inside `MAX_FRAME_LEN` (16 MiB).
const MAX_IMAGE_PREVIEW_BYTES: u64 = 9 * 1024 * 1024;
/// Cap inline SVG source alongside base64 so `text + base64` stays safely under `MAX_FRAME_LEN`.
const MAX_SVG_INLINE_TEXT_BYTES: usize = 3 * 1024 * 1024;
const MAX_SEARCH_VISITED: usize = 8_000;
const IGNORED_DIRS: &[&str] = &[".git", "node_modules", "target", ".next", "dist", "build", ".venv", "__pycache__"];

fn resolve_jailed_path(cwd: &str, rel_path: Option<&str>) -> Result<(PathBuf, PathBuf), RpcError>
{
    let root = crate::storage::canonicalize_clean(Path::new(cwd)).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("workspace root `{cwd}` unavailable: {e}")))?;
    if !root.is_dir() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("workspace root `{cwd}` is not a directory")));
    }
    let Some(rel) = rel_path.map(str::trim).filter(|s| !s.is_empty() && *s != ".") else {
        return Ok((root.clone(), root));
    };
    if Path::new(rel).is_absolute() || rel.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("path `{rel}` escapes workspace root")));
    }
    let joined = root.join(rel);
    let canon = crate::storage::canonicalize_clean(&joined).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("path `{rel}` not found: {e}")))?;
    if !canon.starts_with(&root) {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("path `{rel}` escapes workspace root via symlink")));
    }
    Ok((root, canon))
}

pub fn list_workspace_dir(cwd: &str, rel_path: Option<&str>, include_hidden: bool) -> Result<Vec<WorkspaceDirEntry>, RpcError>
{
    let (root, target_dir) = resolve_jailed_path(cwd, rel_path)?;
    if !target_dir.is_dir() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "target path is not a directory"));
    }

    let git_map = git_status_map(&root);
    let mut entries = Vec::new();
    let rd = fs::read_dir(&target_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("read_dir failed: {e}")))?;

    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let path = item.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let is_dir = if meta.file_type().is_symlink() {
            // Skip symlinks escaping workspace root (`L2`)
            let Ok(canon) = crate::storage::canonicalize_clean(&path) else {
                continue;
            };
            if !canon.starts_with(&root) {
                continue;
            }
            canon.is_dir()
        } else {
            meta.is_dir()
        };
        if !include_hidden {
            if name.starts_with('.') {
                continue;
            }
            if is_dir && IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
        }
        let rel = path.strip_prefix(&root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| name.clone());
        let git_status = lookup_git_status(&git_map, &rel, is_dir);
        entries.push(WorkspaceDirEntry {
            name,
            rel_path: rel,
            is_dir,
            size_bytes: if is_dir { 0 } else { meta.len() },
            git_status,
        });
    }

    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(entries)
}

pub fn read_workspace_file(cwd: &str, rel_path: &str, max_bytes: Option<u64>) -> Result<WorkspaceFilePreview, RpcError>
{
    let (root, target) = resolve_jailed_path(cwd, Some(rel_path))?;
    if !target.is_file() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("`{rel_path}` is not a regular file")));
    }
    let norm_rel = target
        .strip_prefix(&root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| rel_path.to_owned());
    let git_map = git_status_map(&root);
    let git_status = lookup_git_status(&git_map, &norm_rel, false);
    let ext = target.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let default_cap = if image_mime_for_ext(&ext).is_some() || document_format_for_ext(&ext).is_some() {
        DEFAULT_MAX_HOST_PREVIEW_BYTES
    } else {
        DEFAULT_MAX_PREVIEW_BYTES
    };
    let cap = max_bytes.unwrap_or(default_cap).min(16 * 1024 * 1024);
    build_file_preview(&target, norm_rel, git_status, false, cap)
}

pub(super) fn build_file_preview(target: &Path, norm_rel: String, git_status: WorkspaceFileGitStatus, is_external: bool, cap: u64) -> Result<WorkspaceFilePreview, RpcError>
{
    let meta = fs::metadata(target).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let size_bytes = meta.len();
    let full_path = Some(target.to_string_lossy().replace('\\', "/"));
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ext = target.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let detected_lang = infer_language_for_file(file_name, &ext);
    let doc_fmt = document_format_for_ext(&ext);
    let effective_cap = if image_mime_for_ext(&ext).is_some() { cap.min(MAX_IMAGE_PREVIEW_BYTES) } else { cap };

    if size_bytes > effective_cap {
        return Ok(WorkspaceFilePreview {
            rel_path: norm_rel,
            kind: WorkspaceFileContentKind::TooLarge,
            size_bytes,
            line_count: 0,
            language: detected_lang,
            text: None,
            base64_data: None,
            mime_type: None,
            git_status,
            is_external,
            full_path,
            document_format: doc_fmt.map(ToOwned::to_owned),
            rendered_pages: Vec::new(),
            total_pages: None,
            renderer_engine: None,
            structured_doc: None,
        });
    }

    let file = fs::File::open(target).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, effective_cap + 1), &mut raw).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    if raw.len() as u64 > effective_cap {
        return Ok(WorkspaceFilePreview {
            rel_path: norm_rel,
            kind: WorkspaceFileContentKind::TooLarge,
            size_bytes: raw.len() as u64,
            line_count: 0,
            language: detected_lang,
            text: None,
            base64_data: None,
            mime_type: None,
            git_status,
            is_external,
            full_path,
            document_format: doc_fmt.map(ToOwned::to_owned),
            rendered_pages: Vec::new(),
            total_pages: None,
            renderer_engine: None,
            structured_doc: None,
        });
    }

    if let Some(mime) = image_mime_for_ext(&ext) {
        let svg_text = (ext == "svg" && raw.len() <= MAX_SVG_INLINE_TEXT_BYTES).then(|| String::from_utf8_lossy(&raw).into_owned());
        let svg_lines = svg_text.as_deref().map(|s| s.lines().count() as u32).unwrap_or(0);
        return Ok(WorkspaceFilePreview {
            rel_path: norm_rel,
            kind: WorkspaceFileContentKind::Image,
            size_bytes,
            line_count: svg_lines,
            language: if svg_text.is_some() { Some("xml".into()) } else { None },
            text: svg_text,
            base64_data: Some(base64::engine::general_purpose::STANDARD.encode(&raw)),
            mime_type: Some(mime.to_owned()),
            git_status,
            is_external,
            full_path,
            document_format: None,
            rendered_pages: Vec::new(),
            total_pages: None,
            renderer_engine: None,
            structured_doc: None,
        });
    }

    if let Some(fmt) = doc_fmt {
        if let Some(parsed) = parse_document(fmt, &raw) {
            return Ok(WorkspaceFilePreview {
                rel_path: norm_rel,
                kind: WorkspaceFileContentKind::Document,
                size_bytes,
                line_count: parsed.line_count,
                language: Some("markdown".into()),
                text: Some(parsed.markdown),
                base64_data: None,
                mime_type: Some(format!("application/{fmt}")),
                git_status,
                is_external,
                full_path,
                document_format: Some(fmt.to_owned()),
                rendered_pages: parsed.rendered_pages,
                total_pages: parsed.total_pages,
                renderer_engine: parsed.renderer_engine,
                structured_doc: parsed.structured_doc,
            });
        }
    }

    let sample = &raw[..raw.len().min(8192)];
    if sample.contains(&0u8) {
        return Ok(WorkspaceFilePreview {
            rel_path: norm_rel,
            kind: WorkspaceFileContentKind::Binary,
            size_bytes,
            line_count: 0,
            language: None,
            text: None,
            base64_data: None,
            mime_type: Some("application/octet-stream".into()),
            git_status,
            is_external,
            full_path,
            document_format: None,
            rendered_pages: Vec::new(),
            total_pages: None,
            renderer_engine: None,
            structured_doc: None,
        });
    }

    let text = String::from_utf8_lossy(&raw).into_owned();
    let line_count = text.lines().count().max(usize::from(!text.is_empty())) as u32;
    Ok(WorkspaceFilePreview {
        rel_path: norm_rel,
        kind: WorkspaceFileContentKind::Text,
        size_bytes,
        line_count,
        language: detected_lang,
        text: Some(text),
        base64_data: None,
        mime_type: Some("text/plain".into()),
        git_status,
        is_external,
        full_path,
        document_format: None,
        rendered_pages: Vec::new(),
        total_pages: None,
        renderer_engine: None,
        structured_doc: None,
    })
}

pub fn search_workspace_files(cwd: &str, query: &str, limit: Option<u32>) -> Result<Vec<WorkspaceDirEntry>, RpcError>
{
    let (root, _) = resolve_jailed_path(cwd, None)?;
    let max_results = limit.unwrap_or(40).clamp(1, 200) as usize;
    let q = query.trim().to_ascii_lowercase();
    let git_map = git_status_map(&root);

    let mut stack = vec![root.clone()];
    let mut visited = 0usize;
    let mut scored: Vec<(i32, WorkspaceDirEntry)> = Vec::new();

    while let Some(dir) = stack.pop() {
        if visited >= MAX_SEARCH_VISITED {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            visited += 1;
            if visited >= MAX_SEARCH_VISITED {
                break;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let path = item.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if !name.starts_with('.') && !IGNORED_DIRS.contains(&name.as_str()) {
                    stack.push(path);
                }
                continue;
            }
            let Ok(rel_pb) = path.strip_prefix(&root) else {
                continue;
            };
            let rel = rel_pb.to_string_lossy().replace('\\', "/");
            let rel_lower = rel.to_ascii_lowercase();
            let name_lower = name.to_ascii_lowercase();
            let git_status = lookup_git_status(&git_map, &rel, false);

            let mut score = if q.is_empty() {
                10
            } else if name_lower == q {
                1000
            } else if name_lower.starts_with(&q) {
                700
            } else if name_lower.contains(&q) {
                450
            } else if rel_lower.contains(&q) {
                250
            } else if is_subsequence(&q, &rel_lower) {
                100
            } else {
                continue;
            };
            if git_status != WorkspaceFileGitStatus::None {
                score += 120;
            }
            score -= (rel.len().min(200) as i32) / 4;

            scored.push((
                score,
                WorkspaceDirEntry {
                    name,
                    rel_path: rel,
                    is_dir: false,
                    size_bytes: meta.len(),
                    git_status,
                },
            ));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.rel_path.cmp(&b.1.rel_path)));
    Ok(scored.into_iter().take(max_results).map(|(_, e)| e).collect())
}

fn is_subsequence(needle: &str, haystack: &str) -> bool
{
    let mut h = haystack.chars();
    for c in needle.chars() {
        if !h.any(|hc| hc == c) {
            return false;
        }
    }
    true
}
