//! Shared workspace RPC helpers: AGY session invalidation, extension syncing, cwd jailing, and manifest enrichment.

use std::path::PathBuf;

use akmux_protocol::*;

use super::super::{map_storage_err, DaemonEngine};

impl DaemonEngine
{
    pub(in crate::engine) async fn invalidate_idle_global_model_sessions(&self)
    {
        // Respect strict `storage.conn -> live_threads` lock ordering (`P0-4`):
        // never call `self.storage.*` while holding `self.live_threads`.
        let candidate_ids: Vec<String> = self
            .live_threads
            .lock()
            .map(|live| {
                live.iter()
                    .filter(|(_, st)| st.session.is_some() && st.active_turn.is_none() && st.queue.queued_len() == 0)
                    .map(|(id, _)| id.clone())
                    .collect()
            })
            .unwrap_or_default();

        let mut global_ids = Vec::new();
        for tid in candidate_ids {
            if self
                .storage
                .get_thread(&tid)
                .ok()
                .flatten()
                .is_some_and(|t| self.agents.get(t.summary.agent).is_some_and(|a| a.descriptor().model_scope == AgentModelScope::Global))
            {
                global_ids.push(tid);
            }
        }

        let mut to_close = Vec::new();
        if !global_ids.is_empty() {
            if let Ok(mut live) = self.live_threads.lock() {
                for tid in global_ids {
                    if let Some(st) = live.get_mut(&tid) {
                        if st.active_turn.is_none() && st.queue.queued_len() == 0 {
                            if let Some(sess) = st.session.take() {
                                to_close.push(sess);
                            }
                        }
                    }
                }
            }
        }
        for sess in to_close {
            let _ = sess.close().await;
        }
    }

    pub(super) fn sync_browser_extension_dirs(&self)
    {
        let mut dirs: Vec<PathBuf> = self
            .storage
            .list_browser_extensions()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.enabled)
            .map(|e| PathBuf::from(e.path))
            .filter(|p| p.is_dir())
            .collect();
        if let Ok(ws) = self.workspace_settings.lock() {
            for raw in &ws.browser_extensions_dirs {
                let pb = PathBuf::from(raw);
                if pb.is_dir() && !dirs.contains(&pb) {
                    dirs.push(pb);
                }
            }
        }
        self.browser.sync_extension_dirs(dirs);
    }

    pub(in crate::engine) fn list_enabled_threads(&self, include_archived: bool) -> Result<Vec<ThreadSummary>, RpcError>
    {
        let enabled = self.enabled_agents_set();
        let mut threads: Vec<ThreadSummary> = self
            .storage
            .list_threads(include_archived)
            .map_err(map_storage_err)?
            .into_iter()
            .filter(|t| enabled.contains(&t.agent))
            .collect();
        self.decorate_live_summaries(&mut threads);
        Ok(threads)
    }

    pub(in crate::engine) fn validate_workspace_cwd(&self, cwd: &str) -> Result<String, RpcError>
    {
        let norm = crate::storage::normalize_path(cwd);
        if norm.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "cwd must not be empty"));
        }
        let enabled = self.enabled_agents_set();
        let general = crate::storage::normalize_path(&self.host_info().general_root_dir);
        let in_general = !general.is_empty() && crate::storage::path_is_same_or_descendant(&norm, &general);
        let in_projects = self
            .storage
            .list_projects()
            .unwrap_or_default()
            .iter()
            .any(|p| crate::storage::path_is_same_or_descendant(&norm, &crate::storage::normalize_path(&p.root_path)));
        let in_worktrees = self
            .storage
            .list_worktrees(None)
            .unwrap_or_default()
            .iter()
            .any(|w| crate::storage::path_is_same_or_descendant(&norm, &crate::storage::normalize_path(&w.path)));
        let in_threads = self
            .storage
            .list_threads(true)
            .unwrap_or_default()
            .iter()
            .any(|t| enabled.contains(&t.agent) && crate::storage::normalize_path(&t.cwd) == norm);
        if in_general || in_projects || in_worktrees || in_threads {
            Ok(norm)
        } else {
            Err(RpcError::new(
                RpcErrorCode::Unauthorized,
                "cwd is outside registered Projects, managed Worktrees, Session Space, and enabled Agent Threads",
            ))
        }
    }
}

pub(super) fn enrich_browser_extensions(mut list: Vec<BrowserExtensionEntry>) -> Vec<BrowserExtensionEntry>
{
    for ext in &mut list {
        if let Some(meta) = crate::browser_runtime::read_extension_manifest_meta(std::path::Path::new(&ext.path)) {
            if ext.description.is_none() {
                ext.description = meta.description;
            }
            if ext.options_url.is_none() {
                ext.options_url = meta.options_page.map(|pg| {
                    if ext.id.len() == 32 && ext.id.bytes().all(|b| (b'a'..=b'p').contains(&b)) {
                        format!("chrome-extension://{}/{pg}", ext.id)
                    } else {
                        pg
                    }
                });
            }
        }
    }
    list
}
