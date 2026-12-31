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

    pub fn toggle_sessions_expanded(&mut self)
    {
        self.sidebar_order.sessions_expanded = !self.sidebar_order.sessions_expanded;
        self.persist_sidebar_collapse_state();
    }

    pub fn toggle_projects_expanded(&mut self)
    {
        self.sidebar_order.projects_expanded = !self.sidebar_order.projects_expanded;
        self.persist_sidebar_collapse_state();
    }

    pub fn set_session_sort(&mut self, mode: crate::state::SessionSortMode)
    {
        self.session_sort = mode;
        if mode == crate::state::SessionSortMode::Manual && self.sidebar_order.manual_session_order.is_empty() {
            self.sidebar_order.manual_session_order = self.threads.iter().filter(|t| !t.archived).map(|t| t.id.clone()).collect();
        }
        self.persist_sidebar_collapse_state();
    }

    pub fn set_project_sort(&mut self, mode: crate::state::ProjectSortMode)
    {
        self.project_sort = mode;
        if mode == crate::state::ProjectSortMode::Manual && self.sidebar_order.manual_project_order.is_empty() {
            self.sidebar_order.manual_project_order = self.projects.iter().map(|p| p.id.clone()).collect();
        }
        self.persist_sidebar_collapse_state();
    }

    pub fn move_session_manual_order(&mut self, thread_id: &str, move_up: bool)
    {
        self.session_sort = crate::state::SessionSortMode::Manual;
        let current_ids: Vec<String> = {
            let proj = self.sidebar_projection();
            let mut ids = Vec::new();
            ids.extend(proj.pinned_sessions.into_iter().map(|t| t.id));
            ids.extend(proj.ungrouped_sessions.into_iter().map(|t| t.id));
            for (_, items) in proj.grouped_sessions {
                ids.extend(items.into_iter().map(|t| t.id));
            }
            for (_, items) in proj.project_buckets {
                ids.extend(items.into_iter().map(|t| t.id));
            }
            ids
        };
        for id in current_ids {
            if !self.sidebar_order.manual_session_order.contains(&id) {
                self.sidebar_order.manual_session_order.push(id);
            }
        }
        if let Some(pos) = self.sidebar_order.manual_session_order.iter().position(|x| x == thread_id) {
            if move_up && pos > 0 {
                self.sidebar_order.manual_session_order.swap(pos, pos - 1);
            } else if !move_up && pos + 1 < self.sidebar_order.manual_session_order.len() {
                self.sidebar_order.manual_session_order.swap(pos, pos + 1);
            }
        }
        self.persist_sidebar_collapse_state();
    }

    pub fn move_project_manual_order(&mut self, project_id: &str, move_up: bool)
    {
        self.project_sort = crate::state::ProjectSortMode::Manual;
        let proj = self.sidebar_projection();
        for (p, _) in proj.project_buckets {
            if !self.sidebar_order.manual_project_order.contains(&p.id) {
                self.sidebar_order.manual_project_order.push(p.id);
            }
        }
        if let Some(pos) = self.sidebar_order.manual_project_order.iter().position(|x| x == project_id) {
            if move_up && pos > 0 {
                self.sidebar_order.manual_project_order.swap(pos, pos - 1);
            } else if !move_up && pos + 1 < self.sidebar_order.manual_project_order.len() {
                self.sidebar_order.manual_project_order.swap(pos, pos + 1);
            }
        }
        self.persist_sidebar_collapse_state();
    }

    /// Reorders a thread directly before `target_id` via drag-and-drop, switching to Manual sort (`#26`).
    pub fn reorder_session_to_target(&mut self, dragged_id: &str, target_id: &str)
    {
        if dragged_id == target_id {
            return;
        }
        let visual_ids: Vec<String> = {
            let proj = self.sidebar_projection();
            let mut ids = Vec::new();
            ids.extend(proj.pinned_sessions.into_iter().map(|t| t.id));
            ids.extend(proj.ungrouped_sessions.into_iter().map(|t| t.id));
            for (_, items) in proj.grouped_sessions {
                ids.extend(items.into_iter().map(|t| t.id));
            }
            for (_, items) in proj.project_buckets {
                ids.extend(items.into_iter().map(|t| t.id));
            }
            ids
        };
        if self.session_sort != crate::state::SessionSortMode::Manual || self.sidebar_order.manual_session_order.is_empty() {
            self.sidebar_order.manual_session_order = visual_ids;
        } else {
            for id in visual_ids {
                if !self.sidebar_order.manual_session_order.contains(&id) {
                    self.sidebar_order.manual_session_order.push(id);
                }
            }
        }
        self.session_sort = crate::state::SessionSortMode::Manual;
        if let Some(from) = self.sidebar_order.manual_session_order.iter().position(|x| x == dragged_id) {
            let moved = self.sidebar_order.manual_session_order.remove(from);
            if let Some(to) = self.sidebar_order.manual_session_order.iter().position(|x| x == target_id) {
                self.sidebar_order.manual_session_order.insert(to, moved);
            } else {
                self.sidebar_order.manual_session_order.push(moved);
            }
        }
        self.persist_sidebar_collapse_state();
    }

    /// Reorders a project directly before `target_id` via drag-and-drop, switching to Manual sort (`#26`).
    pub fn reorder_project_to_target(&mut self, dragged_id: &str, target_id: &str)
    {
        if dragged_id == target_id {
            return;
        }
        let visual_ids: Vec<String> = self.sidebar_projection().project_buckets.into_iter().map(|(p, _)| p.id).collect();
        if self.project_sort != crate::state::ProjectSortMode::Manual || self.sidebar_order.manual_project_order.is_empty() {
            self.sidebar_order.manual_project_order = visual_ids;
        } else {
            for id in visual_ids {
                if !self.sidebar_order.manual_project_order.contains(&id) {
                    self.sidebar_order.manual_project_order.push(id);
                }
            }
        }
        self.project_sort = crate::state::ProjectSortMode::Manual;
        if let Some(from) = self.sidebar_order.manual_project_order.iter().position(|x| x == dragged_id) {
            let moved = self.sidebar_order.manual_project_order.remove(from);
            if let Some(to) = self.sidebar_order.manual_project_order.iter().position(|x| x == target_id) {
                self.sidebar_order.manual_project_order.insert(to, moved);
            } else {
                self.sidebar_order.manual_project_order.push(moved);
            }
        }
        self.persist_sidebar_collapse_state();
    }

    /// Reorders a Session Group directly before `target_id` via drag-and-drop and syncs `sort_order` (`#26`).
    pub fn reorder_session_group_to_target(&mut self, dragged_id: &str, target_id: &str) -> Result<(), RpcError>
    {
        if dragged_id == target_id {
            return Ok(());
        }
        self.session_groups.sort_by_key(|g| g.sort_order);
        let Some(from) = self.session_groups.iter().position(|g| g.id == dragged_id) else {
            return Ok(());
        };
        let moved = self.session_groups.remove(from);
        if let Some(to) = self.session_groups.iter().position(|g| g.id == target_id) {
            self.session_groups.insert(to, moved);
        } else {
            self.session_groups.push(moved);
        }
        let mut updates = Vec::new();
        for (idx, grp) in self.session_groups.iter_mut().enumerate() {
            let next_order = idx as i32;
            if grp.sort_order != next_order {
                grp.sort_order = next_order;
                updates.push((grp.id.clone(), next_order));
            }
        }
        if let Some(client) = self.active_client() {
            for (id, sort_order) in updates {
                let _ = client.call(RpcRequest::UpdateSessionGroup(UpdateSessionGroupParams {
                    id,
                    name: None,
                    collapsed: None,
                    sort_order: Some(sort_order),
                }));
            }
        }
        Ok(())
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
        let sess_open = self.sidebar_order.sessions_expanded;
        let proj_open = self.sidebar_order.projects_expanded;
        let sess_sort = self.session_sort.as_pref_key().to_owned();
        let proj_sort = self.project_sort.as_pref_key().to_owned();
        let manual_sess = self.sidebar_order.manual_session_order.clone();
        let manual_proj = self.sidebar_order.manual_project_order.clone();
        self.update_preferences(|prefs| {
            prefs.sidebar_expanded_projects = expanded_projs;
            prefs.sidebar_sessions_expanded = sess_open;
            prefs.sidebar_projects_expanded = proj_open;
            prefs.sidebar_discovered_expanded = disc_open;
            prefs.sidebar_expanded_discovered_groups = expanded_disc;
            prefs.session_sort_mode = sess_sort;
            prefs.project_sort_mode = proj_sort;
            prefs.manual_session_order = manual_sess;
            prefs.manual_project_order = manual_proj;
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
