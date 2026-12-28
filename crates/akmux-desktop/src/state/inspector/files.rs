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
                Ok(entries)
            }
            _ => Ok(Vec::new()),
        }
    }

    pub fn toggle_workspace_dir_expand(&mut self, rel_path: &str) -> Result<(), RpcError>
    {
        if self.workspace_expanded_dirs.contains(rel_path) {
            self.workspace_expanded_dirs.remove(rel_path);
            return Ok(());
        }
        if !self.workspace_dir_cache.contains_key(rel_path) {
            let _ = self.refresh_workspace_dir(Some(rel_path.to_owned()))?;
        }
        self.workspace_expanded_dirs.insert(rel_path.to_owned());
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
                Ok(preview)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ReadWorkspaceFile response")),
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
