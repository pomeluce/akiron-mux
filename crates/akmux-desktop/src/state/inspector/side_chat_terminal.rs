//! Host-native PTY terminals, cross-host folder/file picker, safe per-turn undo, and Side Chat controllers.

use akmux_protocol::*;

use crate::i18n::Language;
use crate::state::{RightTabKind, ToastLevel, WorkspaceState};

impl WorkspaceState
{
    // ---- Host-Native Interactive Terminal Controllers (`#4`, `#10`) ----

    /// Registers an opened Host PTY session, replaying any early `TerminalOutput` chunks buffered
    /// while the async `OpenTerminalSession` RPC was in flight.
    pub fn register_opened_host_terminal(&mut self, pty_id: &str, host_id: HostId, session_id: String, shell_label: String, cwd: String, size: (u16, u16))
    {
        let (cols, rows) = size;
        let host_suffix = self
            .hosts
            .iter()
            .find(|h| h.host_id == host_id && h.kind != HostKind::Local)
            .map(|h| h.display_name.clone());
        let tab_title = match host_suffix {
            Some(hname) => format!("{shell_label} ({hname})"),
            None => shell_label.clone(),
        };
        let mut session = crate::terminal::HostTerminalSession::new(session_id.clone(), host_id, shell_label, cwd, cols as usize, rows as usize);
        if let Some(early_chunks) = self.pending_terminal_outputs.remove(&session_id) {
            for chunk in early_chunks {
                session.feed_output_base64(&chunk);
            }
        }
        self.terminal_sessions.insert(pty_id.to_owned(), session);
        if let Some(tab) = self
            .right_tabs
            .iter_mut()
            .find(|t| matches!(&t.kind, RightTabKind::Terminal { pty_id: pid } if pid == pty_id))
        {
            tab.title = tab_title;
        }
    }

    pub fn open_host_terminal(&mut self, pty_id: &str, cols: u16, rows: u16) -> Result<(), RpcError>
    {
        if self.terminal_sessions.contains_key(pty_id) {
            return Ok(());
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let cwd = self.active_cwd();
        let res = client.call(RpcRequest::OpenTerminalSession(OpenTerminalSessionParams { cwd, cols, rows }));
        if let RpcResponse::TerminalSession { session_id, shell_label, cwd } = self.record_error(res)? {
            let host_id = self.active_host_id.clone();
            self.register_opened_host_terminal(pty_id, host_id, session_id, shell_label, cwd, (cols, rows));
        }
        Ok(())
    }

    pub fn write_host_terminal(&self, pty_id: &str, bytes: &[u8])
    {
        let Some(sess) = self.terminal_sessions.get(pty_id) else {
            return;
        };
        let Some(client) = self.clients.get(&sess.host_id) else {
            return;
        };
        let data_base64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes);
        let _ = client.call(RpcRequest::TerminalWrite(TerminalWriteParams {
            session_id: sess.session_id.clone(),
            data_base64,
        }));
    }

    /// Updates local VT grid and deduplicates unchanged dimensions; returns `(host_id, session_id)`
    /// when a remote `TerminalResize` RPC should be dispatched.
    pub fn prepare_host_terminal_resize(&mut self, pty_id: &str, cols: usize, rows: usize) -> Option<(HostId, String)>
    {
        let sess = self.terminal_sessions.get_mut(pty_id)?;
        sess.screen.resize(cols, rows);
        if sess.last_sent_size == (cols, rows) {
            return None;
        }
        sess.last_sent_size = (cols, rows);
        Some((sess.host_id.clone(), sess.session_id.clone()))
    }

    pub fn resize_host_terminal(&mut self, pty_id: &str, cols: usize, rows: usize)
    {
        let Some((host_id, session_id)) = self.prepare_host_terminal_resize(pty_id, cols, rows) else {
            return;
        };
        if let Some(client) = self.clients.get(&host_id) {
            let _ = client.call(RpcRequest::TerminalResize(TerminalResizeParams {
                session_id,
                cols: cols.min(u16::MAX as usize) as u16,
                rows: rows.min(u16::MAX as usize) as u16,
            }));
        }
    }

    pub fn close_host_terminal(&mut self, pty_id: &str)
    {
        if let Some(sess) = self.terminal_sessions.remove(pty_id) {
            if let Some(client) = self.clients.get(&sess.host_id) {
                let _ = client.call(RpcRequest::CloseTerminalSession { session_id: sess.session_id });
            }
        }
    }

    pub fn close_all_host_terminals(&mut self)
    {
        let keys: Vec<String> = self.terminal_sessions.keys().cloned().collect();
        for k in keys {
            self.close_host_terminal(&k);
        }
        self.pending_terminal_outputs.clear();
        self.right_tabs.retain(|t| !matches!(t.kind, RightTabKind::Terminal { .. }));
        if let Some(aid) = &self.active_right_tab_id {
            if !self.right_tabs.iter().any(|t| &t.id == aid) {
                self.active_right_tab_id = self.right_tabs.first().map(|t| t.id.clone());
            }
        }
        self.sync_inspector_tab_from_active_right_tab();
    }

    // ---- Built-in Cross-Host Folder & File Picker (`#8`, `#12`, `#17`) ----

    pub fn browse_host_directories(&mut self, path: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::BrowseHostDirectories(BrowseHostDirectoriesParams {
            path,
            include_hidden: self.folder_browser_include_hidden,
        }));
        if let RpcResponse::HostDirectoryListing {
            current_path,
            parent_path,
            entries,
        } = self.record_error(res)?
        {
            self.folder_browser_path = current_path;
            self.folder_browser_parent = parent_path;
            self.folder_browser_entries = entries;
            self.folder_browser_selected = None;
        }
        Ok(())
    }

    pub fn browse_host_files(&mut self, path: Option<String>, extensions: Vec<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.folder_browser_file_extensions = extensions.clone();
        let res = client.call(RpcRequest::BrowseHostFiles(BrowseHostFilesParams {
            path,
            include_hidden: self.folder_browser_include_hidden,
            extensions,
        }));
        if let RpcResponse::HostDirectoryListing {
            current_path,
            parent_path,
            entries,
        } = self.record_error(res)?
        {
            self.folder_browser_path = current_path;
            self.folder_browser_parent = parent_path;
            self.folder_browser_entries = entries;
            self.folder_browser_selected = None;
        }
        Ok(())
    }

    /// Safely reverts ONLY the file edits made in `turn_id` (`2h` / `A2`).
    pub fn undo_turn_edits(&mut self, thread_id: &str, turn_id: &str) -> Result<(Vec<String>, Vec<String>), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::UndoTurnEdits(UndoTurnEditsParams {
            thread_id: thread_id.to_owned(),
            turn_id: turn_id.to_owned(),
        }));
        match self.record_error(res)? {
            RpcResponse::TurnUndoResult { restored_files, removed_files } => {
                let total = restored_files.len() + removed_files.len();
                let msg = match self.language {
                    Language::ZhCn => format!("已安全撤销本轮修改（恢复 {} 个，移除新建 {} 个）", restored_files.len(), removed_files.len()),
                    Language::English => format!("Undid turn edits ({} restored, {} removed)", restored_files.len(), removed_files.len()),
                };
                self.push_toast(if total > 0 { ToastLevel::Success } else { ToastLevel::Info }, msg);
                let _ = self.refresh_active_diff();
                Ok((restored_files, removed_files))
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected UndoTurnEdits response")),
        }
    }

    // ---- Independent Right-Sidebar Side Chat Controllers (`2f`, `#4`, `#5`) ----

    /// Syncs idle Side Chat defaults (Agent, Model, Thinking, Approval Permission) with the
    /// active main conversation whenever no side chat thread has started yet (`#5`).
    pub fn seed_side_chat_defaults_from_composer(&mut self)
    {
        if self.side_chat_thread.is_some() {
            return;
        }
        self.side_chat_agent = self.selected_composer_agent();
        self.side_chat_model = self.selected_composer_model();
        self.side_chat_thinking = self.selected_composer_thinking();
        self.side_chat_permission = Some(self.selected_composer_permission());
    }

    pub fn selected_side_chat_agent(&self) -> Option<AgentKind>
    {
        if let Some(t) = &self.side_chat_thread {
            if self.enabled_agents.contains(&t.summary.agent) {
                return Some(t.summary.agent);
            }
        }
        self.side_chat_agent.filter(|a| self.enabled_agents.contains(a)).or_else(|| self.selected_composer_agent())
    }

    pub fn selected_side_chat_model(&self) -> Option<String>
    {
        if let Some(t) = &self.side_chat_thread {
            if let Some(m) = &t.model {
                return Some(m.clone());
            }
        }
        self.side_chat_model.clone().or_else(|| self.selected_composer_model())
    }

    pub fn selected_side_chat_thinking(&self) -> Option<String>
    {
        if let Some(t) = &self.side_chat_thread {
            if let Some(th) = &t.reasoning_effort {
                return Some(th.clone());
            }
        }
        self.side_chat_thinking.clone().or_else(|| self.selected_composer_thinking())
    }

    pub fn selected_side_chat_permission(&self) -> ApprovalPermissionMode
    {
        if let Some(t) = &self.side_chat_thread {
            return t.permission_mode;
        }
        self.side_chat_permission.unwrap_or_else(|| self.selected_composer_permission())
    }

    pub fn select_side_chat_agent(&mut self, agent: AgentKind)
    {
        if !self.enabled_agents.contains(&agent) {
            return;
        }
        if let Some(side) = &self.side_chat_thread {
            if side.summary.agent != agent {
                self.reset_side_chat();
            }
        }
        self.side_chat_agent = Some(agent);
        let _ = self.refresh_agent_models(agent);
        if let Some(def) = self.agent_models.get(&agent).and_then(|l| l.iter().find(|m| m.is_default).or_else(|| l.first())) {
            self.side_chat_model = Some(def.id.clone());
            self.side_chat_thinking = def.default_thinking.clone();
        }
    }

    pub fn select_side_chat_model_and_thinking(&mut self, model_id: String, thinking: Option<String>)
    {
        let agent = self.selected_side_chat_agent();
        if agent.is_some_and(|a| self.is_global_model_agent(a)) {
            let _ = self.set_antigravity_global_model(model_id, thinking, None, None);
            return;
        }
        self.side_chat_model = Some(model_id.clone());
        self.side_chat_thinking = thinking.clone();
        if let Some(side) = &mut self.side_chat_thread {
            let tid = side.summary.id.clone();
            side.model = Some(model_id.clone());
            side.reasoning_effort = thinking.clone();
            if let Some(client) = self.active_client() {
                let _ = client.call(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                    thread_id: tid,
                    title: None,
                    pinned: None,
                    archived: None,
                    permission_mode: None,
                    model: Some(model_id),
                    reasoning_effort: thinking,
                })));
            }
        }
    }

    pub fn select_side_chat_permission(&mut self, mode: ApprovalPermissionMode)
    {
        self.side_chat_permission = Some(mode);
        if let Some(side) = &mut self.side_chat_thread {
            let tid = side.summary.id.clone();
            side.permission_mode = mode;
            if let Some(client) = self.active_client() {
                let _ = client.call(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                    thread_id: tid,
                    title: None,
                    pinned: None,
                    archived: None,
                    permission_mode: Some(mode),
                    model: None,
                    reasoning_effort: None,
                })));
            }
        }
    }

    pub fn reset_side_chat(&mut self)
    {
        self.side_chat_thread = None;
        self.side_chat_agent = None;
        self.side_chat_model = None;
        self.side_chat_thinking = None;
        self.side_chat_permission = None;
        self.seed_side_chat_defaults_from_composer();
        if let Some(tab) = self.active_right_tab_mut() {
            if let RightTabKind::SideChat { thread_id } = &mut tab.kind {
                *thread_id = None;
            }
        }
    }

    pub fn send_side_chat_turn(&mut self, raw_text: String) -> Result<(), RpcError>
    {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let agent = self.selected_side_chat_agent().ok_or_else(|| {
            let err = RpcError::new(RpcErrorCode::InvalidRequest, "no Agents enabled on this Host");
            let msg = crate::i18n::format_user_error(&err, self.language);
            self.push_toast(ToastLevel::Warning, msg);
            err
        })?;

        let chosen_model = self.selected_side_chat_model();
        let chosen_thinking = self.selected_side_chat_thinking();
        let chosen_perm = self.selected_side_chat_permission();

        let thread_id = if let Some(t) = &self.side_chat_thread {
            t.summary.id.clone()
        } else {
            let (space, group_id, project_id) = match &self.active_thread {
                Some(t) if t.summary.space == ThreadSpace::Project => (ThreadSpace::Project, None, t.summary.project_id.clone()),
                _ => match self.new_thread_draft.project_id.clone() {
                    Some(pid) => (ThreadSpace::Project, None, Some(pid)),
                    None => (ThreadSpace::Session, self.new_thread_draft.group_id.clone(), None),
                },
            };
            let title_prefix = match self.language {
                Language::ZhCn => "侧边聊天",
                Language::English => "Side Chat",
            };
            let snippet: String = trimmed.lines().next().unwrap_or(trimmed).chars().take(40).collect();
            let res = client.call(RpcRequest::CreateThread(Box::new(CreateThreadParams {
                agent,
                title: Some(format!("{title_prefix} · {snippet}")),
                space,
                group_id,
                project_id,
                create_subdir: false,
                use_worktree: false,
                worktree_branch: None,
                model: chosen_model.clone(),
                reasoning_effort: chosen_thinking.clone(),
                permission_mode: Some(chosen_perm),
            })));
            match self.record_error(res)? {
                RpcResponse::Thread(thread) => {
                    let thr = *thread;
                    let tid = thr.summary.id.clone();
                    self.side_chat_thread = Some(thr);
                    if let Some(tab) = self.active_right_tab_mut() {
                        if let RightTabKind::SideChat { thread_id } = &mut tab.kind {
                            *thread_id = Some(tid.clone());
                        }
                    }
                    tid
                }
                _ => return Err(RpcError::new(RpcErrorCode::Internal, "unexpected CreateThread response")),
            }
        };

        let res = client.call(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread_id.clone(),
            text: trimmed.to_owned(),
            attachment_ids: Vec::new(),
            browser_annotations: Vec::new(),
            model: chosen_model,
            reasoning_effort: chosen_thinking,
            permission_mode: Some(chosen_perm),
        })));
        let resp = self.record_error(res)?;
        if let RpcResponse::TurnQueued { turn_id, queued_position, .. } = resp {
            if queued_position > 0 {
                if let Some(side) = self.side_chat_thread.as_mut() {
                    if side.summary.id == thread_id {
                        if !side.queued_turns.iter().any(|q| q.turn_id == turn_id) {
                            side.queued_turns.push(QueuedTurnPreview {
                                turn_id,
                                text: trimmed.to_owned(),
                                attachments: Vec::new(),
                                browser_annotations: Vec::new(),
                            });
                        }
                        side.queued_turn_count = side.queued_turns.len() as u32;
                    }
                }
                return Ok(());
            }
        }
        self.side_chat_pending_scroll_to_bottom = true;
        if let Ok(RpcResponse::Thread(updated)) = client.call(RpcRequest::GetThread { thread_id }) {
            let mut next = *updated;
            self.last_event_seq = self.last_event_seq.max(next.last_event_seq);
            if let Some(prev) = self.side_chat_thread.as_ref().filter(|p| p.summary.id == next.summary.id) {
                crate::state::thread_slot::preserve_authoritative_context_usage(prev, &mut next);
            }
            self.side_chat_thread = Some(next);
        }
        Ok(())
    }

    pub fn cancel_side_chat_turn(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(tid) = self.side_chat_thread.as_ref().map(|t| t.summary.id.clone()) else {
            return Ok(());
        };
        let res = client.call(RpcRequest::CancelTurn { thread_id: tid });
        self.record_error(res)?;
        Ok(())
    }
}
