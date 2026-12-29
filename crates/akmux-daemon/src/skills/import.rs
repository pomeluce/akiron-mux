use std::fs;
use std::path::{Path, PathBuf};

use akmux_protocol::*;

use super::fs_ops::{copy_dir_recursive_confined, parse_skill_frontmatter, read_confined_skill_md, sanitize_dir_name, strip_escaping_symlinks, CopyBudget};
use super::SkillManager;

impl SkillManager
{
    pub fn import_skill(&self, source: &str, scope: SkillScope, owner_agent: Option<AgentKind>, cwd: Option<&Path>) -> Result<PathBuf, RpcError>
    {
        let src = source.trim();
        if src.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill import source cannot be empty"));
        }
        let parent = self.resolve_scope_parent(scope, owner_agent, cwd)?;
        fs::create_dir_all(&parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;

        // 1. Online URL: direct `.zip` archive download OR Git repo URL (`#17`)
        if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("git@") {
            let lower = src.to_ascii_lowercase();
            let is_zip_url = lower.ends_with(".zip") || lower.contains(".zip?") || lower.contains("/archive/") || lower.contains("download=zip");
            if (src.starts_with("http://") || src.starts_with("https://")) && is_zip_url {
                let bytes = crate::archive::download_https_bytes(src, crate::archive::MAX_ARCHIVE_BYTES)?;
                let hint_name = src
                    .split('?')
                    .next()
                    .unwrap_or(src)
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or("imported-skill")
                    .trim_end_matches(".zip");
                return self.install_skill_from_zip_bytes(&bytes, hint_name, &parent);
            }

            if src.starts_with("http://") {
                let parsed = url::Url::parse(src).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid URL: {e}")))?;
                let host = parsed.host_str().unwrap_or("");
                if !matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1") {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "remote git skill imports require HTTPS or SSH"));
                }
            }
            let repo_name = src.trim_end_matches('/').rsplit('/').next().unwrap_or("imported-skill").trim_end_matches(".git");
            let safe_name = sanitize_dir_name(repo_name);
            let dst = parent.join(&safe_name);
            if dst.exists() {
                return Err(RpcError::new(RpcErrorCode::Conflict, format!("skill directory `{}` already exists", dst.display())));
            }
            let hooks_path_cfg = if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" };
            let out = crate::process_util::std_background_command("git")
                .args([
                    "-c",
                    "core.symlinks=false",
                    "-c",
                    hooks_path_cfg,
                    "-c",
                    "protocol.file.allow=never",
                    "clone",
                    "--depth",
                    "1",
                    "--",
                    src,
                ])
                .arg(&dst)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("git clone failed: {e}")))?;
            if !out.status.success() {
                let _ = fs::remove_dir_all(&dst);
                return Err(RpcError::new(
                    RpcErrorCode::Internal,
                    format!("git clone failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
                ));
            }
            let _ = fs::remove_dir_all(dst.join(".git"));
            let canon_dst = crate::storage::canonicalize_clean(&dst).unwrap_or_else(|_| dst.clone());
            strip_escaping_symlinks(&canon_dst, &canon_dst, 0);
            if read_confined_skill_md(&canon_dst).is_err() {
                let _ = fs::remove_dir_all(&dst);
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "cloned repository does not contain a confined regular top-level SKILL.md",
                ));
            }
            return Ok(canon_dst);
        }

        // 2. Local `.zip` file (`#17`)
        let src_path = crate::storage::canonicalize_clean(Path::new(src)).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("source `{src}` not found: {e}")))?;
        if src_path.is_file() {
            let ext = src_path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "zip" {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "skill file import expects a .zip archive or a folder containing SKILL.md",
                ));
            }
            let meta = fs::metadata(&src_path).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            if meta.len() as usize > crate::archive::MAX_ARCHIVE_BYTES {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill zip exceeds 24 MB limit"));
            }
            let bytes = fs::read(&src_path).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            let hint_name = src_path.file_stem().and_then(|s| s.to_str()).unwrap_or("imported-skill");
            return self.install_skill_from_zip_bytes(&bytes, hint_name, &parent);
        }

        // 3. Local folder containing `SKILL.md`
        let (_, md_raw) = read_confined_skill_md(&src_path)?;
        let (fm_name, fm_desc, _) = parse_skill_frontmatter(&md_raw);
        if fm_name.is_none() && fm_desc.is_empty() {
            return Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                "imported SKILL.md is missing valid YAML frontmatter (name / description)",
            ));
        }
        let name = src_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(sanitize_dir_name)
            .unwrap_or_else(|| "imported-skill".into());
        let dst = parent.join(name);
        if dst.exists() {
            return Err(RpcError::new(RpcErrorCode::Conflict, format!("skill directory `{}` already exists", dst.display())));
        }
        let mut budget = CopyBudget::default();
        if let Err(e) = copy_dir_recursive_confined(&src_path, &src_path, &dst, 0, &mut budget) {
            let _ = fs::remove_dir_all(&dst);
            return Err(RpcError::new(RpcErrorCode::Internal, e.to_string()));
        }
        Ok(crate::storage::canonicalize_clean(&dst).unwrap_or(dst))
    }

    fn install_skill_from_zip_bytes(&self, bytes: &[u8], hint_name: &str, parent: &Path) -> Result<PathBuf, RpcError>
    {
        let staging = parent.join(format!(".akmux-zip-stage-{}", uuid::Uuid::new_v4()));
        let extract_res = crate::archive::extract_zip_or_crx_bytes(bytes, &staging);
        if let Err(err) = extract_res {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }

        // Locate SKILL.md either directly at staging root OR inside a single wrapper directory
        let candidate_root = if staging.join("SKILL.md").is_file() {
            staging.clone()
        } else {
            let subdirs: Vec<PathBuf> = fs::read_dir(&staging)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            if subdirs.len() == 1 && subdirs[0].join("SKILL.md").is_file() {
                subdirs[0].clone()
            } else if let Some(found) = subdirs.into_iter().find(|d| d.join("SKILL.md").is_file()) {
                found
            } else {
                let _ = fs::remove_dir_all(&staging);
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "ZIP archive does not contain a top-level SKILL.md"));
            }
        };

        let Ok((_, md_raw)) = read_confined_skill_md(&candidate_root) else {
            let _ = fs::remove_dir_all(&staging);
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "ZIP archive contains an invalid SKILL.md"));
        };
        let (fm_name, _, _) = parse_skill_frontmatter(&md_raw);
        let dir_name = sanitize_dir_name(
            fm_name
                .as_deref()
                .or_else(|| candidate_root.file_name().and_then(|s| s.to_str()).filter(|s| !s.starts_with(".akmux-zip-stage")))
                .unwrap_or(hint_name),
        );
        let dst = parent.join(&dir_name);
        if dst.exists() {
            let _ = fs::remove_dir_all(&staging);
            return Err(RpcError::new(RpcErrorCode::Conflict, format!("skill directory `{}` already exists", dst.display())));
        }
        let mut budget = CopyBudget::default();
        let copy_res = copy_dir_recursive_confined(&candidate_root, &candidate_root, &dst, 0, &mut budget);
        let _ = fs::remove_dir_all(&staging);
        if let Err(err) = copy_res {
            let _ = fs::remove_dir_all(&dst);
            return Err(RpcError::new(RpcErrorCode::Internal, err.to_string()));
        }
        Ok(crate::storage::canonicalize_clean(&dst).unwrap_or(dst))
    }
}
