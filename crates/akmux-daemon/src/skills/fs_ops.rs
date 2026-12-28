use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use akmux_protocol::*;

pub(super) const MAX_SKILL_MD_BYTES: usize = 512 * 1024;
const MAX_SKILL_COPY_DEPTH: usize = 8;
pub(super) const MAX_SKILL_COPY_FILES: usize = 256;
const MAX_SKILL_COPY_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct CopyBudget
{
    pub files: usize,
    pub bytes: u64,
}

pub(super) fn is_readonly_skill_path(canon: &Path) -> bool
{
    canon.components().any(|c| matches!(c.as_os_str().to_str(), Some(".system" | "builtin")))
}

pub(super) fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), RpcError>
{
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("create dir failed: {e}")))?;
    }
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
    let tmp_path = path.with_file_name(format!(".{file_name}.akmux-{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&tmp_path, bytes).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("write temp file failed: {e}")))?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(RpcError::new(RpcErrorCode::Internal, format!("atomic rename failed: {err}")));
    }
    Ok(())
}

pub(super) fn validate_skill_rel_file(raw: &str) -> Result<PathBuf, RpcError>
{
    let cleaned = raw.trim().replace('\\', "/");
    let cleaned = cleaned.trim_start_matches("./").trim_matches('/');
    if cleaned.is_empty() || cleaned.chars().any(char::is_control) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill relative file path cannot be empty"));
    }
    let mut out = PathBuf::new();
    let mut depth = 0usize;
    for comp in Path::new(cleaned).components() {
        match comp {
            std::path::Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s.contains(':') || s == ".git" {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("invalid skill file path `{raw}`")));
                }
                depth += 1;
                if depth > 6 {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill file nesting exceeds limit"));
                }
                out.push(seg);
            }
            _ => return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("skill file path escapes directory: `{raw}`"))),
        }
    }
    Ok(out)
}

pub(super) fn collect_skill_package_files(root: &Path, dir: &Path, depth: usize, out: &mut Vec<SkillFileEntry>)
{
    if depth > 6 || out.len() >= MAX_SKILL_COPY_FILES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Ok(rel_pb) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel_pb.to_string_lossy().replace('\\', "/");
        if rel.starts_with(".git") {
            continue;
        }
        if meta.is_dir() {
            collect_skill_package_files(root, &path, depth + 1, out);
        } else if meta.is_file() {
            out.push(SkillFileEntry {
                rel_path: rel,
                is_dir: false,
                size_bytes: meta.len(),
            });
            if out.len() >= MAX_SKILL_COPY_FILES {
                break;
            }
        }
    }
}

pub(super) fn validate_skill_name(name: &str) -> Result<(), RpcError>
{
    if name.is_empty() || name.len() > 64 {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill name must be 1..=64 characters"));
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "skill name must use lowercase letters, digits, and single hyphens only",
        ));
    }
    Ok(())
}

pub(super) fn sanitize_dir_name(raw: &str) -> String
{
    let cleaned: String = raw
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' { c } else { '-' })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "imported-skill".into()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn read_confined_skill_md(skill_dir: &Path) -> Result<(PathBuf, String), RpcError>
{
    let canon_dir = crate::storage::canonicalize_clean(skill_dir).map_err(|e| RpcError::new(RpcErrorCode::NotFound, e.to_string()))?;
    let md = canon_dir.join("SKILL.md");
    let meta = fs::symlink_metadata(&md).map_err(|_| RpcError::new(RpcErrorCode::NotFound, format!("SKILL.md not found in `{}`", skill_dir.display())))?;
    let resolved = if meta.file_type().is_symlink() {
        let target = crate::storage::canonicalize_clean(&md).map_err(|_| RpcError::new(RpcErrorCode::Unauthorized, "broken SKILL.md symlink"))?;
        if !target.starts_with(&canon_dir) || !target.is_file() {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "SKILL.md symlink escapes skill directory"));
        }
        target
    } else if meta.is_file() {
        md
    } else {
        return Err(RpcError::new(RpcErrorCode::NotFound, "SKILL.md is not a regular file"));
    };
    let file = fs::File::open(&resolved).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let mut buf = Vec::new();
    std::io::Read::take(file, (MAX_SKILL_MD_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    if buf.len() > MAX_SKILL_MD_BYTES {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "SKILL.md exceeds 512 KB size limit"));
    }
    let content = String::from_utf8(buf).map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, "SKILL.md is not valid UTF-8"))?;
    Ok((resolved, content))
}

pub(super) fn strip_escaping_symlinks(root: &Path, dir: &Path, depth: usize)
{
    if depth > MAX_SKILL_COPY_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            let escaped = crate::storage::canonicalize_clean(&path).map(|c| !c.starts_with(root)).unwrap_or(true);
            if escaped {
                let _ = fs::remove_file(&path);
            }
        } else if meta.is_dir() {
            strip_escaping_symlinks(root, &path, depth + 1);
        }
    }
}

pub(super) fn collect_skill_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>)
{
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            // Allow symlinked top-level skill directories (e.g., `~/.agents/skills/<name>`),
            // but only when pointing to a directory containing a confined SKILL.md — never recurse deeply into arbitrary symlinks.
            if let Ok(canon) = crate::storage::canonicalize_clean(&path) {
                if canon.is_dir() && read_confined_skill_md(&canon).is_ok() {
                    out.push(path);
                }
            }
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        if path.join("SKILL.md").is_file() {
            out.push(path);
        } else {
            collect_skill_dirs(&path, depth + 1, out);
        }
    }
}

pub fn parse_skill_frontmatter(raw: &str) -> (Option<String>, String, Vec<String>)
{
    let mut name = None;
    let mut description = String::new();
    let mut warnings = Vec::new();
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some((fm, _body)) = rest.split_once("\n---") {
            for line in fm.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim();
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    match key {
                        "name" if !val.is_empty() => name = Some(val.to_owned()),
                        "description" if !val.is_empty() => description = val.to_owned(),
                        _ => {}
                    }
                }
            }
        }
    }
    if description.is_empty() {
        warnings.push("SKILL.md frontmatter is missing `description`".into());
    }
    (name, description, warnings)
}

pub(super) fn copy_dir_recursive_confined(src_root: &Path, src: &Path, dst: &Path, depth: usize, budget: &mut CopyBudget) -> std::io::Result<()>
{
    if depth > MAX_SKILL_COPY_DEPTH {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "skill directory nesting exceeds limit"));
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            let Ok(canon) = crate::storage::canonicalize_clean(&path) else {
                continue;
            };
            if !canon.starts_with(src_root) {
                continue;
            }
            if canon.is_file() {
                let len = fs::metadata(&canon)?.len();
                budget.files += 1;
                budget.bytes = budget.bytes.saturating_add(len);
                if budget.files > MAX_SKILL_COPY_FILES || budget.bytes > MAX_SKILL_COPY_BYTES {
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "imported skill exceeds file or size budget"));
                }
                fs::copy(&canon, dst.join(entry.file_name()))?;
            }
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive_confined(src_root, &path, &target, depth + 1, budget)?;
        } else {
            budget.files += 1;
            budget.bytes = budget.bytes.saturating_add(meta.len());
            if budget.files > MAX_SKILL_COPY_FILES || budget.bytes > MAX_SKILL_COPY_BYTES {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "imported skill exceeds file or size budget"));
            }
            fs::copy(&path, target)?;
        }
    }
    Ok(())
}
