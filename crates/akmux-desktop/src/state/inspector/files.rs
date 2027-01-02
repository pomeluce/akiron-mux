//! Workspace File Explorer controllers: directory tree expansion, file preview, search, and composer citations.

use akmux_protocol::*;

use crate::composer_triggers::{ComposerMentionChip, ComposerMentionKind};
use crate::state::WorkspaceState;

impl WorkspaceState
{
    pub fn refresh_workspace_dir(&mut self, rel_path: Option<String>) -> Result<Vec<WorkspaceDirEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self
            .active_cwd()
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace directory"))?;
        let target_rel = rel_path.unwrap_or_default();
        let res = client.call(RpcRequest::ListWorkspaceDir(ListWorkspaceDirParams {
            cwd: cwd.clone(),
            rel_path: if target_rel.is_empty() { None } else { Some(target_rel.clone()) },
            include_hidden: self.workspace_include_hidden,
        }));
        match self.record_error(res)? {
            RpcResponse::WorkspaceDirEntries(entries) => {
                if target_rel.is_empty() {
                    self.workspace_current_rel.clear();
                    self.workspace_dir_entries = entries.clone();
                    self.workspace_dir_cache.insert(String::new(), entries.clone());
                    // Refresh any currently expanded subdirectories so Git badges & children stay fresh
                    let expanded_snapshot: Vec<String> = self.workspace_expanded_dirs.iter().cloned().collect();
                    for sub in expanded_snapshot {
                        if let Ok(RpcResponse::WorkspaceDirEntries(sub_entries)) = client.call(RpcRequest::ListWorkspaceDir(ListWorkspaceDirParams {
                            cwd: cwd.clone(),
                            rel_path: Some(sub.clone()),
                            include_hidden: self.workspace_include_hidden,
                        })) {
                            self.workspace_dir_cache.insert(sub, sub_entries);
                        }
                    }
                } else {
                    self.workspace_dir_cache.insert(target_rel, entries.clone());
                }
                self.sync_watched_workspace();
                Ok(entries)
            }
            _ => Ok(Vec::new()),
        }
    }

    pub fn toggle_workspace_dir_expand(&mut self, rel_path: &str) -> Result<(), RpcError>
    {
        if self.workspace_expanded_dirs.contains(rel_path) {
            self.workspace_expanded_dirs.remove(rel_path);
            self.sync_watched_workspace();
            return Ok(());
        }
        if !self.workspace_dir_cache.contains_key(rel_path) {
            let _ = self.refresh_workspace_dir(Some(rel_path.to_owned()))?;
        }
        self.workspace_expanded_dirs.insert(rel_path.to_owned());
        self.sync_watched_workspace();
        Ok(())
    }

    /// Produces a flat pre-order list of `(depth, WorkspaceDirEntry)` for expandable IDE-style tree rendering (`#18`).
    pub fn flattened_workspace_tree(&self) -> Vec<(usize, WorkspaceDirEntry)>
    {
        let mut out = Vec::new();
        let root_entries = self.workspace_dir_cache.get("").unwrap_or(&self.workspace_dir_entries);
        self.append_tree_level(root_entries, 0, &mut out);
        out
    }

    fn append_tree_level(&self, entries: &[WorkspaceDirEntry], depth: usize, out: &mut Vec<(usize, WorkspaceDirEntry)>)
    {
        if depth > 16 || out.len() > 2000 {
            return;
        }
        for entry in entries {
            out.push((depth, entry.clone()));
            if entry.is_dir && self.workspace_expanded_dirs.contains(&entry.rel_path) {
                if let Some(children) = self.workspace_dir_cache.get(&entry.rel_path) {
                    self.append_tree_level(children, depth + 1, out);
                }
            }
        }
    }

    pub fn open_workspace_file(&mut self, rel_path: &str) -> Result<WorkspaceFilePreview, RpcError>
    {
        let cwd = self
            .active_cwd()
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active workspace directory"))?;
        self.open_workspace_file_in_cwd(&cwd, rel_path)
    }

    pub fn open_workspace_file_in_cwd(&mut self, cwd: &str, rel_path: &str) -> Result<WorkspaceFilePreview, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams {
            cwd: cwd.to_owned(),
            rel_path: rel_path.to_owned(),
            max_bytes: None,
        }));
        match self.record_error(res)? {
            RpcResponse::WorkspaceFilePreview(preview) => {
                let preview = *preview;
                self.workspace_file_preview = Some(preview.clone());
                self.files_markdown_source_mode = false;
                self.sync_watched_workspace();
                Ok(preview)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ReadWorkspaceFile response")),
        }
    }

    /// Opens an arbitrary readable file on the active host outside the project directory
    /// in the preview pane while keeping the file tree anchored to the active project (`#3`, `#12`).
    pub fn open_external_host_file(&mut self, abs_path: &str) -> Result<WorkspaceFilePreview, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::ReadHostFile {
            path: abs_path.to_owned(),
            max_bytes: None,
        });
        match self.record_error(res)? {
            RpcResponse::WorkspaceFilePreview(preview) => {
                let preview = *preview;
                self.workspace_file_preview = Some(preview.clone());
                self.files_markdown_source_mode = false;
                Ok(preview)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ReadHostFile response")),
        }
    }

    /// Registers the active workspace directory + expanded folders + open file with `akmuxd`
    /// so disk changes emit `RpcEvent::WorkspaceFilesChanged` for automatic refresh (`#15`).
    pub fn sync_watched_workspace(&self)
    {
        let Some(client) = self.active_client() else {
            return;
        };
        let cwd = self.active_cwd();
        let open_rel = self.workspace_file_preview.as_ref().filter(|p| !p.is_external).map(|p| p.rel_path.clone());
        let expanded_dirs: Vec<String> = self.workspace_expanded_dirs.iter().cloned().collect();
        let _ = client.call(RpcRequest::SetWatchedWorkspace {
            cwd,
            open_rel_path: open_rel,
            expanded_dirs,
        });
    }

    /// Refreshes the workspace file tree and currently open preview without resetting
    /// expanded directories or Markdown preview/source toggle (`#15`).
    pub fn refresh_open_workspace_files_preserving_state(&mut self)
    {
        let _ = self.refresh_workspace_dir(None);
        let prev_mode = self.files_markdown_source_mode;
        let prev_visual = self
            .workspace_file_preview
            .as_ref()
            .and_then(|p| (!p.rendered_pages.is_empty()).then(|| (p.rel_path.clone(), p.size_bytes, p.rendered_pages.clone(), p.total_pages, p.renderer_engine.clone())));
        let open_target = self.workspace_file_preview.as_ref().map(|p| (p.is_external, p.rel_path.clone(), p.full_path.clone()));
        if let Some((is_ext, rel, full)) = open_target {
            let mut refreshed = None;
            let mut deleted = false;
            if is_ext {
                if let Some(path) = full.or(Some(rel)) {
                    if let Some(client) = self.active_client() {
                        match client.call(RpcRequest::ReadHostFile { path, max_bytes: None }) {
                            Ok(RpcResponse::WorkspaceFilePreview(preview)) => refreshed = Some(*preview),
                            Err(err) if err.code == RpcErrorCode::NotFound => deleted = true,
                            _ => {}
                        }
                    }
                }
            } else if let Some(cwd) = self.active_cwd() {
                if let Some(client) = self.active_client() {
                    match client.call(RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams {
                        cwd,
                        rel_path: rel,
                        max_bytes: None,
                    })) {
                        Ok(RpcResponse::WorkspaceFilePreview(preview)) => refreshed = Some(*preview),
                        Err(err) if err.code == RpcErrorCode::NotFound => deleted = true,
                        _ => {}
                    }
                }
            }
            if deleted {
                self.workspace_file_preview = None;
            } else if let Some(mut preview) = refreshed {
                if preview.rendered_pages.is_empty() {
                    if let Some((prev_rel, prev_size, pages, total, engine)) = prev_visual {
                        if preview.rel_path == prev_rel && preview.size_bytes == prev_size {
                            preview.rendered_pages = pages;
                            preview.total_pages = total;
                            preview.renderer_engine = engine;
                            preview.base64_data = None;
                        }
                    }
                }
                self.workspace_file_preview = Some(preview);
            }
            self.files_markdown_source_mode = prev_mode;
        }
    }

    pub fn search_workspace_files(&mut self, query: &str) -> Result<Vec<WorkspaceDirEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(cwd) = self.active_cwd() else {
            self.workspace_search_hits.clear();
            return Ok(Vec::new());
        };
        self.workspace_search_query = query.to_owned();
        let res = client.call(RpcRequest::SearchWorkspaceFiles(SearchWorkspaceFilesParams {
            cwd,
            query: query.to_owned(),
            limit: Some(32),
        }));
        match self.record_error(res)? {
            RpcResponse::WorkspaceDirEntries(hits) => {
                self.workspace_search_hits = hits.clone();
                Ok(hits)
            }
            _ => Ok(Vec::new()),
        }
    }

    pub fn cite_file_in_composer(&mut self, rel_path: &str)
    {
        self.add_composer_mention(ComposerMentionChip {
            id: format!("file:{rel_path}"),
            label: format!("@{rel_path}"),
            kind: ComposerMentionKind::WorkspaceFile(rel_path.to_owned()),
        });
    }
}
