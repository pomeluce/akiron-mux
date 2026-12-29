//! Session Groups, Projects, thread moves, and native CLI history scanning controllers.

use akmux_protocol::*;

use crate::state::WorkspaceState;

impl WorkspaceState
{
    pub fn promote_discovered_to_project(&mut self, thread_id: &str, alias: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::PromoteDiscoveredToProject(PromoteDiscoveredParams {
            thread_id: thread_id.to_owned(),
            alias,
        }));
        self.record_error(res)?;
        let _ = self.refresh_active_host();
        Ok(())
    }

    pub fn scan_native_history(&mut self) -> Result<usize, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::ScanNativeHistory);
        if let RpcResponse::Threads(threads) = self.record_error(res)? {
            let count = threads.len();
            self.threads = threads;
            self.last_scan_summary = Some(match self.language {
                crate::i18n::Language::ZhCn => format!("已同步 {count} 条会话"),
                crate::i18n::Language::English => format!("{count} threads synced"),
            });
            return Ok(count);
        }
        Ok(self.threads.len())
    }

    pub fn restore_hidden_native_sessions(&mut self) -> Result<usize, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::RestoreHiddenNativeSessions);
        if let RpcResponse::Threads(threads) = self.record_error(res)? {
            let count = threads.len();
            self.threads = threads;
            self.last_scan_summary = Some(match self.language {
                crate::i18n::Language::ZhCn => format!("已恢复隐藏会话（共 {count} 条）"),
                crate::i18n::Language::English => format!("Restored hidden sessions ({count} total)"),
            });
            return Ok(count);
        }
        Ok(self.threads.len())
    }

    pub fn create_session_group(&mut self, name: &str) -> Result<SessionGroup, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::CreateSessionGroup { name: name.to_owned() });
        match self.record_error(res)? {
            RpcResponse::SessionGroup(grp) => {
                if !self.session_groups.iter().any(|g| g.id == grp.id) {
                    self.session_groups.push(grp.clone());
                }
                Ok(grp)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected response")),
        }
    }

    pub fn rename_session_group(&mut self, group_id: &str, new_name: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::UpdateSessionGroup(UpdateSessionGroupParams {
            id: group_id.to_owned(),
            name: Some(new_name.to_owned()),
            collapsed: None,
            sort_order: None,
        }));
        self.record_error(res)?;
        if let Some(grp) = self.session_groups.iter_mut().find(|g| g.id == group_id) {
            grp.name = new_name.to_owned();
        }
        Ok(())
    }

    pub fn delete_session_group(&mut self, group_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::DeleteSessionGroup { id: group_id.to_owned() });
        self.record_error(res)?;
        self.session_groups.retain(|g| g.id != group_id);
        for t in &mut self.threads {
            if t.group_id.as_deref() == Some(group_id) {
                t.group_id = None;
            }
        }
        Ok(())
    }

    pub fn toggle_group_collapsed(&mut self, group_id: &str, collapsed: bool) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::UpdateSessionGroup(UpdateSessionGroupParams {
            id: group_id.to_owned(),
            name: None,
            collapsed: Some(collapsed),
            sort_order: None,
        }));
        self.record_error(res)?;
        if let Some(grp) = self.session_groups.iter_mut().find(|g| g.id == group_id) {
            grp.collapsed = collapsed;
        }
        Ok(())
    }

    pub fn register_project(&mut self, root_path: &str, alias: Option<String>) -> Result<Project, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::RegisterProject(RegisterProjectParams {
            root_path: root_path.trim().to_owned(),
            alias: alias.filter(|a| !a.trim().is_empty()),
        }));
        match self.record_error(res)? {
            RpcResponse::Project(proj) => {
                self.projects.retain(|p| p.id != proj.id);
                self.projects.push(proj.clone());
                let _ = self.refresh_active_host();
                Ok(proj)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected RegisterProject response")),
        }
    }

    pub fn update_project(&mut self, id: &str, alias: Option<String>, pinned: Option<bool>, setup_hook: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::UpdateProject(UpdateProjectParams {
            id: id.to_owned(),
            alias,
            pinned,
            setup_hook,
        }));
        if let RpcResponse::Project(mut updated) = self.record_error(res)? {
            if let Some(slot) = self.projects.iter_mut().find(|p| p.id == id) {
                if updated.current_branch.is_none() {
                    updated.current_branch = slot.current_branch.clone();
                    updated.is_dirty = slot.is_dirty;
                }
                *slot = updated;
            }
        }
        Ok(())
    }

    pub fn is_project_collapsed(&self, project_id: &str) -> bool
    {
        !self.expanded_projects.contains(project_id)
    }

    pub fn toggle_project_collapsed(&mut self, project_id: &str)
    {
        if !self.expanded_projects.remove(project_id) {
            self.expanded_projects.insert(project_id.to_owned());
        }
        self.persist_sidebar_collapse_state();
    }

    pub fn set_all_projects_collapsed(&mut self, collapsed: bool)
    {
        if collapsed {
            self.expanded_projects.clear();
        } else {
            for pr in &self.projects {
                self.expanded_projects.insert(pr.id.clone());
            }
        }
        self.persist_sidebar_collapse_state();
    }

    pub fn toggle_discovered_expanded(&mut self)
    {
        self.discovered_expanded = !self.discovered_expanded;
        self.persist_sidebar_collapse_state();
    }

    pub fn toggle_discovered_group_expanded(&mut self, cwd_key: &str)
    {
        if !self.expanded_discovered_groups.remove(cwd_key) {
            self.expanded_discovered_groups.insert(cwd_key.to_owned());
        }
        self.persist_sidebar_collapse_state();
    }

    fn persist_sidebar_collapse_state(&mut self)
    {
        let mut expanded_projs: Vec<String> = self.expanded_projects.iter().cloned().collect();
        expanded_projs.sort();
        let mut expanded_disc: Vec<String> = self.expanded_discovered_groups.iter().cloned().collect();
        expanded_disc.sort();
        let disc_open = self.discovered_expanded;
        self.update_preferences(|prefs| {
            prefs.sidebar_expanded_projects = expanded_projs;
            prefs.sidebar_discovered_expanded = disc_open;
            prefs.sidebar_expanded_discovered_groups = expanded_disc;
        });
    }

    pub fn remove_project(&mut self, id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::RemoveProject { id: id.to_owned() });
        self.record_error(res)?;
        self.projects.retain(|p| p.id != id);
        for t in &mut self.threads {
            if t.project_id.as_deref() == Some(id) {
                t.space = ThreadSpace::Discovered;
                t.project_id = None;
                t.worktree_id = None;
            }
        }
        if let Some(active) = self.active_thread.as_mut() {
            if active.summary.project_id.as_deref() == Some(id) {
                active.summary.space = ThreadSpace::Discovered;
                active.summary.project_id = None;
                active.summary.worktree_id = None;
            }
        }
        if self.expanded_projects.remove(id) {
            self.persist_sidebar_collapse_state();
        }
        if self.new_thread_draft.project_id.as_deref() == Some(id) {
            self.new_thread_draft.project_id = None;
            self.new_thread_draft.space = ThreadSpace::Session;
        }
        if let Ok(RpcResponse::Threads(threads)) = client.call(RpcRequest::ListThreads { include_archived: false }) {
            self.threads = threads;
        }
        Ok(())
    }

    pub fn move_thread_to_group(&mut self, thread_id: &str, group_id: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::MoveThreadToGroup(MoveThreadToGroupParams {
            thread_id: thread_id.to_owned(),
            group_id: group_id.clone(),
        }));
        self.record_error(res)?;
        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            t.space = ThreadSpace::Session;
            t.group_id = group_id.clone();
            t.project_id = None;
        }
        if let Some(active) = &mut self.active_thread {
            if active.summary.id == thread_id {
                active.summary.space = ThreadSpace::Session;
                active.summary.group_id = group_id;
                active.summary.project_id = None;
            }
        }
        Ok(())
    }
}
