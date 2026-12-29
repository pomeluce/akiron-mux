//! Built-in Multi-Tab Browser session, navigation, tab control, input dispatch, viewport, and diagnostics controllers.

use akmux_protocol::*;

use crate::state::{RightSidebarTab, RightTabKind, ShellMode, WorkspaceState};

impl WorkspaceState
{
    pub fn open_active_browser(&mut self, initial_url: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let (scope_id, project_id, worktree_id, thread_id) = match &self.active_thread {
            Some(t) => (
                t.summary
                    .worktree_id
                    .clone()
                    .or_else(|| t.summary.project_id.clone())
                    .unwrap_or_else(|| t.summary.id.clone()),
                t.summary.project_id.clone(),
                t.summary.worktree_id.clone(),
                Some(t.summary.id.clone()),
            ),
            None => (
                self.new_thread_draft.project_id.clone().unwrap_or_else(|| "default-browser".into()),
                self.new_thread_draft.project_id.clone(),
                None,
                None,
            ),
        };
        let res = client.call(RpcRequest::OpenBrowserSession(OpenBrowserSessionParams {
            scope_id,
            initial_url,
            project_id,
            worktree_id,
            thread_id,
        }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
            self.bind_active_daemon_tab_to_active_right_tab();
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn open_browser_from_query(&mut self, query_or_url: String) -> Result<(), RpcError>
    {
        let trimmed = query_or_url.trim();
        let resolved = if trimmed.is_empty() {
            "http://127.0.0.1:5173".to_owned()
        } else {
            akmux_protocol::resolve_browser_target(trimmed, &self.host_workspace_settings.browser_search_engine)
        };
        self.transform_active_right_tab(RightTabKind::Browser {
            url: resolved,
            page_title: String::new(),
            browser_tab_id: None,
        });
        self.sync_active_browser_tab_meta();
        Ok(())
    }

    /// Always opens `url` inside a fresh Right Sidebar Browser tab with its own bound daemon `tab_id` (`#1`, `#9`, `#12`).
    pub fn open_browser_in_new_tab(&mut self, url: String) -> Result<(), RpcError>
    {
        self.shell_mode = ShellMode::Workspace;
        self.inspector_open = true;
        let normalized = akmux_protocol::resolve_browser_target(&url, &self.host_workspace_settings.browser_search_engine);
        let id = format!("rtab-{}", self.next_right_tab_seq);
        self.next_right_tab_seq += 1;
        let kind = RightTabKind::Browser {
            url: normalized.clone(),
            page_title: String::new(),
            browser_tab_id: None,
        };
        let title = self.right_tab_default_title(&kind);
        self.right_tabs.push(RightSidebarTab { id: id.clone(), kind, title });
        self.active_right_tab_id = Some(id);
        self.sync_inspector_tab_from_active_right_tab();
        if self.browser_session.is_none() {
            let _ = self.open_active_browser(Some(normalized));
        } else {
            let _ = self.browser_new_tab(Some(normalized));
        }
        self.bind_active_daemon_tab_to_active_right_tab();
        self.sync_active_browser_tab_meta();
        Ok(())
    }

    /// Ensures the currently active `RightTabKind::Browser` is mapped 1:1 to its own daemon tab (`#1`).
    pub(super) fn activate_active_browser_right_tab(&mut self)
    {
        let Some((saved_url, bound_tid)) = self.active_right_tab().and_then(|t| match &t.kind {
            RightTabKind::Browser { url, browser_tab_id, .. } => Some((url.clone(), browser_tab_id.clone())),
            _ => None,
        }) else {
            return;
        };
        let target_url = (!saved_url.trim().is_empty()).then_some(saved_url);
        let already_exists = bound_tid
            .as_deref()
            .is_some_and(|btid| self.browser_session.as_ref().is_some_and(|s| s.tabs.iter().any(|t| t.tab_id == btid)));
        if already_exists {
            if let Some(btid) = bound_tid.as_deref() {
                let is_already_active = self
                    .browser_session
                    .as_ref()
                    .and_then(|s| s.tabs.iter().find(|t| t.active))
                    .is_some_and(|t| t.tab_id == btid);
                if !is_already_active {
                    let _ = self.browser_select_tab(btid);
                } else {
                    let _ = self.refresh_browser_diagnostics();
                }
            }
        } else if self.browser_session.is_none() {
            let _ = self.open_active_browser(target_url);
        } else {
            let _ = self.browser_new_tab(target_url);
        }
        self.bind_active_daemon_tab_to_active_right_tab();
        self.sync_active_browser_tab_meta();
    }

    /// Closes removed daemon browser tabs and re-activates the newly focused browser right-tab (if any) (`#1`).
    pub(super) fn cleanup_closed_daemon_browser_tabs(&mut self, closed_tab_ids: Vec<String>)
    {
        let any_browser_left = self.right_tabs.iter().any(|t| matches!(t.kind, RightTabKind::Browser { .. }));
        if !any_browser_left {
            if let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) {
                if let Some(client) = self.active_client() {
                    let _ = client.call(RpcRequest::CloseBrowserSession { session_id: sid });
                }
            }
            self.browser_session = None;
            self.browser_latest_frame_base64 = None;
            self.browser_hovered_element = None;
            return;
        }
        for btid in closed_tab_ids {
            if self.browser_session.as_ref().is_some_and(|s| s.tabs.iter().any(|t| t.tab_id == btid)) {
                let _ = self.browser_close_tab(&btid);
            }
        }
        if self.active_right_tab().is_some_and(|t| matches!(t.kind, RightTabKind::Browser { .. })) {
            self.activate_active_browser_right_tab();
        }
    }

    pub(super) fn bind_active_daemon_tab_to_active_right_tab(&mut self)
    {
        let Some(daemon_tid) = self
            .browser_session
            .as_ref()
            .and_then(|s| s.tabs.iter().find(|t| t.active).or_else(|| s.tabs.first()))
            .map(|t| t.tab_id.clone())
        else {
            return;
        };
        if let Some(rtab) = self.active_right_tab_mut() {
            if let RightTabKind::Browser { browser_tab_id, .. } = &mut rtab.kind {
                *browser_tab_id = Some(daemon_tid);
            }
        }
    }

    pub fn hover_browser_element(&mut self, x: f64, y: f64)
    {
        let Some(client) = self.active_client() else {
            return;
        };
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        if let Ok(RpcResponse::BrowserElementHover(hovered)) = client.call(RpcRequest::BrowserHoverElement(BrowserPointParams { session_id: sid, x, y })) {
            self.browser_hovered_element = hovered.map(|b| *b);
        }
    }

    pub fn clear_browser_hover(&mut self)
    {
        self.browser_hovered_element = None;
        let Some(client) = self.active_client() else {
            return;
        };
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        let _ = client.call(RpcRequest::BrowserClearHover { session_id: sid });
    }

    pub fn navigate_browser(&mut self, url_or_query: String) -> Result<(), RpcError>
    {
        let normalized = akmux_protocol::resolve_browser_target(&url_or_query, &self.host_workspace_settings.browser_search_engine);
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            let res = self.open_active_browser(Some(normalized));
            self.sync_active_browser_tab_meta();
            return res;
        };
        let res = client.call(RpcRequest::BrowserNavigate(BrowserNavigateParams { session_id: sid, url: normalized }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
            self.sync_active_browser_tab_meta();
        }
        Ok(())
    }

    pub fn sync_active_browser_tab_meta(&mut self)
    {
        let Some(active_tab) = self.browser_session.as_ref().and_then(|s| s.tabs.iter().find(|t| t.active).or_else(|| s.tabs.first())) else {
            return;
        };
        let daemon_tid = active_tab.tab_id.clone();
        let url = active_tab.url.clone();
        let title = if active_tab.title.trim().is_empty() || active_tab.title == "Browser" {
            url.clone()
        } else {
            active_tab.title.clone()
        };
        if let Some(rtab) = self.active_right_tab_mut() {
            if let RightTabKind::Browser {
                url: u,
                page_title,
                browser_tab_id,
            } = &mut rtab.kind
            {
                // Guard against cross-tab clobbering: only sync when bound to this exact daemon tab (`#1`).
                if browser_tab_id.as_deref().is_some_and(|btid| btid != daemon_tid.as_str()) {
                    return;
                }
                if browser_tab_id.is_none() {
                    *browser_tab_id = Some(daemon_tid);
                }
                if !url.trim().is_empty() && url != "about:blank" {
                    *u = url;
                }
                *page_title = title.clone();
                if !title.trim().is_empty() && title != "about:blank" {
                    rtab.title = title;
                }
            }
        }
    }

    pub fn browser_new_tab(&mut self, url: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return self.open_active_browser(url);
        };
        let res = client.call(RpcRequest::BrowserNewTab(BrowserNewTabParams { session_id: sid, url }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn browser_select_tab(&mut self, tab_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserSelectTab(BrowserTabParams {
            session_id: sid,
            tab_id: tab_id.to_owned(),
        }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn browser_close_tab(&mut self, tab_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserCloseTab(BrowserTabParams {
            session_id: sid,
            tab_id: tab_id.to_owned(),
        }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn browser_go_back(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        if let RpcResponse::BrowserSession(sess) = self.record_error(client.call(RpcRequest::BrowserGoBack { session_id: sid }))? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn browser_go_forward(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        if let RpcResponse::BrowserSession(sess) = self.record_error(client.call(RpcRequest::BrowserGoForward { session_id: sid }))? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn browser_reload(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        if let RpcResponse::BrowserSession(sess) = self.record_error(client.call(RpcRequest::BrowserReload { session_id: sid }))? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    pub fn dispatch_browser_input(&mut self, input: BrowserInputEvent) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserDispatchInput(BrowserDispatchInputParams { session_id: sid, input }));
        self.record_error(res)?;
        let _ = self.refresh_browser_diagnostics();
        Ok(())
    }

    pub fn toggle_browser_takeover(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let (sid, next_takeover) = self
            .browser_session
            .as_ref()
            .map(|s| (s.session_id.clone(), !s.human_takeover))
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserSetTakeover(BrowserSetTakeoverParams {
            session_id: sid,
            human_takeover: next_takeover,
        }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
        }
        Ok(())
    }

    pub fn set_browser_viewport(&mut self, viewport: BrowserViewportPreset) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserSetViewport(BrowserSetViewportParams { session_id: sid, viewport }));
        if let RpcResponse::BrowserSession(sess) = self.record_error(res)? {
            self.browser_session = Some(*sess);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(())
    }

    /// Synchronizes Chromium viewport to the live right-sidebar pixel dimensions in `Auto` mode (`#11`).
    pub fn resize_browser_viewport(&mut self, width: u32, height: u32) -> Result<(), RpcError>
    {
        let Some(client) = self.active_client() else {
            return Ok(());
        };
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return Ok(());
        };
        let _ = client.call(RpcRequest::BrowserResizeViewport(BrowserResizeViewportParams { session_id: sid, width, height }));
        Ok(())
    }

    pub fn browser_requires_remote_screencast(&self) -> bool
    {
        if self.active_host_info().is_some_and(|h| h.kind != HostKind::Local) {
            return true;
        }
        match self.browser_session.as_ref().and_then(|s| s.shm_path.as_deref()) {
            Some(p) => !std::path::Path::new(p).is_file(),
            None => true,
        }
    }

    pub fn refresh_browser_diagnostics(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return Ok(());
        };
        let require_screencast = self.browser_requires_remote_screencast();
        let res = client.call(RpcRequest::BrowserGetDiagnostics {
            session_id: sid,
            require_screencast,
        });
        self.apply_browser_diagnostics_result(res);
        Ok(())
    }

    pub fn apply_browser_diagnostics_result(&mut self, res: Result<RpcResponse, RpcError>)
    {
        match res {
            Ok(RpcResponse::BrowserDiagnostics {
                console_entries,
                network_errors,
                latest_frame_base64,
                active_tab_title,
                active_tab_url,
            }) => {
                self.browser_console_entries = console_entries;
                self.browser_network_errors = network_errors;
                if latest_frame_base64.is_some() {
                    self.browser_latest_frame_base64 = latest_frame_base64;
                }
                if let Some(sess) = &mut self.browser_session {
                    let idx = sess.tabs.iter().position(|t| t.active).unwrap_or(0);
                    if let Some(tab) = sess.tabs.get_mut(idx) {
                        if let Some(t) = active_tab_title.filter(|s| !s.trim().is_empty()) {
                            tab.title = t;
                        }
                        if let Some(u) = active_tab_url.filter(|s| !s.trim().is_empty()) {
                            tab.url = u;
                        }
                    }
                }
                self.sync_active_browser_tab_meta();
            }
            Err(err) if err.code == RpcErrorCode::NotFound => {
                // Daemon reclaimed or restarted the browser session (e.g. idle TTL or extension reload):
                // clear local stale handle silently so the background poller stops spamming errors (`#1`).
                self.detach_stale_browser_session();
            }
            Err(err) => {
                let _ = self.record_error::<()>(Err(err));
            }
            _ => {}
        }
    }

    pub(super) fn detach_stale_browser_session(&mut self)
    {
        self.browser_session = None;
        self.browser_latest_frame_base64 = None;
        self.browser_hovered_element = None;
        for tab in &mut self.right_tabs {
            if let RightTabKind::Browser { browser_tab_id, .. } = &mut tab.kind {
                *browser_tab_id = None;
            }
        }
    }
}
