use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use akmux_protocol::*;

use super::fs_ops::{
    collect_skill_package_files, read_confined_skill_md, validate_skill_name, validate_skill_rel_file, write_atomic_bytes, MAX_SKILL_COPY_FILES, MAX_SKILL_MD_BYTES,
};
use super::SkillManager;

impl SkillManager
{
    pub fn read_skill_markdown(&self, skill_path: &str, extra_cwds: &[PathBuf]) -> Result<(String, String, bool), RpcError>
    {
        let (dir, read_only) = self.resolve_confined_skill_dir(skill_path, extra_cwds, false)?;
        let (md, content) = read_confined_skill_md(&dir)?;
        Ok((md.to_string_lossy().into_owned(), content, read_only))
    }

    /// Lists all confined files inside a Skill package (`SKILL.md`, `scripts/`, `references/`, `assets/`, `#17`).
    pub fn list_skill_files(&self, skill_path: &str, extra_cwds: &[PathBuf]) -> Result<(String, bool, Vec<SkillFileEntry>), RpcError>
    {
        let (dir, read_only) = self.resolve_confined_skill_dir(skill_path, extra_cwds, false)?;
        let mut entries = Vec::new();
        collect_skill_package_files(&dir, &dir, 0, &mut entries);
        entries.sort_by(|a, b| {
            let a_md = a.rel_path == "SKILL.md";
            let b_md = b.rel_path == "SKILL.md";
            b_md.cmp(&a_md).then_with(|| a.rel_path.cmp(&b.rel_path))
        });
        Ok((dir.to_string_lossy().into_owned(), read_only, entries))
    }

    pub fn read_skill_file(&self, skill_path: &str, rel_path: &str, extra_cwds: &[PathBuf]) -> Result<(String, String, bool), RpcError>
    {
        let (dir, read_only) = self.resolve_confined_skill_dir(skill_path, extra_cwds, false)?;
        let rel = validate_skill_rel_file(rel_path)?;
        let target = dir.join(&rel);
        let canon = crate::storage::canonicalize_clean(&target).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("file `{rel_path}` not found: {e}")))?;
        if !canon.starts_with(&dir) || !canon.is_file() {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "skill file escapes skill directory"));
        }
        let file = fs::File::open(&canon).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let mut buf = Vec::new();
        std::io::Read::take(file, (MAX_SKILL_MD_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        if buf.len() > MAX_SKILL_MD_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill file exceeds 512 KB limit"));
        }
        let content = String::from_utf8(buf).map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, "skill file is not UTF-8 text"))?;
        Ok((rel.to_string_lossy().replace('\\', "/"), content, read_only))
    }

    pub fn save_skill_file(&self, skill_path: &str, rel_path: &str, content: &str, extra_cwds: &[PathBuf]) -> Result<(), RpcError>
    {
        if content.len() > MAX_SKILL_MD_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill file exceeds 512 KB limit"));
        }
        let (dir, _) = self.resolve_confined_skill_dir(skill_path, extra_cwds, true)?;
        let rel = validate_skill_rel_file(rel_path)?;
        let target = dir.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            let canon_parent = crate::storage::canonicalize_clean(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            if !canon_parent.starts_with(&dir) {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "skill file path escapes skill directory"));
            }
        }
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to write through symlink"));
            }
        }
        write_atomic_bytes(&target, content.as_bytes())
    }

    pub fn delete_skill_file(&self, skill_path: &str, rel_path: &str, extra_cwds: &[PathBuf]) -> Result<(), RpcError>
    {
        let (dir, _) = self.resolve_confined_skill_dir(skill_path, extra_cwds, true)?;
        let rel = validate_skill_rel_file(rel_path)?;
        let norm = rel.to_string_lossy().replace('\\', "/");
        if norm.eq_ignore_ascii_case("SKILL.md") {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "cannot delete root SKILL.md"));
        }
        let target = dir.join(&rel);
        let meta = fs::symlink_metadata(&target).map_err(|e| RpcError::new(RpcErrorCode::NotFound, e.to_string()))?;
        if meta.file_type().is_symlink() {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to delete through symlink"));
        }
        let canon = crate::storage::canonicalize_clean(&target).map_err(|e| RpcError::new(RpcErrorCode::NotFound, e.to_string()))?;
        if !canon.starts_with(&dir) || !canon.is_file() || canon == dir.join("SKILL.md") {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "file escapes skill directory"));
        }
        fs::remove_file(&canon).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_skill_package(
        &self,
        name: &str,
        description: &str,
        scope: SkillScope,
        owner_agent: Option<AgentKind>,
        cwd: Option<&Path>,
        existing_path: Option<&str>,
        files: &[SkillPackageFile],
        extra_cwds: &[PathBuf],
    ) -> Result<PathBuf, RpcError>
    {
        if files.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill package must contain at least SKILL.md"));
        }
        if files.len() > MAX_SKILL_COPY_FILES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill package exceeds max file count"));
        }
        // Pre-validate every file path and size BEFORE mutating disk so partial packages are never written (`P1-2`).
        for f in files {
            validate_skill_rel_file(&f.rel_path)?;
            if f.content.len() > MAX_SKILL_MD_BYTES {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    format!("skill file `{}` exceeds 512 KB size limit", f.rel_path),
                ));
            }
        }
        let skill_md_body = files
            .iter()
            .find(|f| f.rel_path.trim().eq_ignore_ascii_case("SKILL.md"))
            .map(|f| f.content.as_str())
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "skill package must include SKILL.md"))?;
        let dir = self.save_skill(name, description, skill_md_body, scope, owner_agent, cwd, existing_path, extra_cwds)?;
        let dir_str = dir.to_string_lossy().into_owned();
        for f in files {
            if f.rel_path.trim().eq_ignore_ascii_case("SKILL.md") {
                continue;
            }
            self.save_skill_file(&dir_str, &f.rel_path, &f.content, extra_cwds)?;
        }
        Ok(dir)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_skill(
        &self,
        name: &str,
        description: &str,
        markdown_body: &str,
        scope: SkillScope,
        owner_agent: Option<AgentKind>,
        cwd: Option<&Path>,
        existing_path: Option<&str>,
        extra_cwds: &[PathBuf],
    ) -> Result<PathBuf, RpcError>
    {
        let trimmed_name = name.trim();
        if description.trim().len() > 1024 {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "skill description must be <= 1024 characters"));
        }
        if markdown_body.len() > MAX_SKILL_MD_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "SKILL.md exceeds 512 KB size limit"));
        }

        let target_dir = if let Some(existing) = existing_path.filter(|s| !s.trim().is_empty()) {
            let (confined, _) = self.resolve_confined_skill_dir(existing, extra_cwds, true)?;
            confined
        } else {
            validate_skill_name(trimmed_name)?;
            let parent = self.resolve_scope_parent(scope, owner_agent, cwd)?;
            fs::create_dir_all(&parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("create skill root failed: {e}")))?;
            let canon_parent = crate::storage::canonicalize_clean(&parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("resolve skill root failed: {e}")))?;
            let candidate = canon_parent.join(trimmed_name);
            if let Ok(meta) = fs::symlink_metadata(&candidate) {
                if meta.file_type().is_symlink() {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to write skill through symlink"));
                }
            }
            candidate
        };

        fs::create_dir_all(&target_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("create skill dir failed: {e}")))?;
        let target_md = target_dir.join("SKILL.md");
        if let Ok(meta) = fs::symlink_metadata(&target_md) {
            if meta.file_type().is_symlink() {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to write SKILL.md through symlink"));
            }
        }

        let content = if markdown_body.trim_start().starts_with("---") {
            markdown_body.to_owned()
        } else {
            let desc_clean = description.trim().replace('\n', " ");
            format!("---\nname: {trimmed_name}\ndescription: {desc_clean}\n---\n\n{}\n", markdown_body.trim())
        };

        write_atomic_bytes(&target_md, content.as_bytes())?;
        Ok(crate::storage::canonicalize_clean(&target_dir).unwrap_or(target_dir))
    }

    pub fn delete_skill(&self, skill_path: &str, extra_cwds: &[PathBuf]) -> Result<(), RpcError>
    {
        let (target, _) = self.resolve_confined_skill_dir(skill_path, extra_cwds, true)?;
        let md = target.join("SKILL.md");
        let is_real_skill = fs::symlink_metadata(&md).is_ok_and(|m| m.is_file());
        if !is_real_skill {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "refusing to delete directory without a regular SKILL.md"));
        }
        fs::remove_dir_all(&target).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("delete skill failed: {e}")))?;
        Ok(())
    }
}
