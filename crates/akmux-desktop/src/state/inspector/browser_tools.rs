//! Browser page tools, find/zoom/PDF/screenshot, history/downloads, profile/data management, element pick, local proxy, and CEF runtime lifecycle.

use akmux_protocol::*;

use crate::i18n::Language;
use crate::state::{BrowserDrawerKind, ChromiumProbeStatus, ToastLevel, WorkspaceState};

impl WorkspaceState
{
    pub fn browser_find_in_page(&mut self, query: String, forward: bool) -> Result<(u32, u32), RpcError>
    {
        self.browser_find_query = query.clone();
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let Some(sid) = self.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            self.browser_find_active = 0;
            self.browser_find_total = 0;
            return Ok((0, 0));
        };
        let res = client.call(RpcRequest::BrowserFindInPage(BrowserFindInPageParams { session_id: sid, query, forward }));
        match self.record_error(res)? {
            RpcResponse::BrowserFindResult { active_match, total_matches } => {
                self.browser_find_active = active_match;
                self.browser_find_total = total_matches;
                Ok((active_match, total_matches))
            }
            _ => Ok((0, 0)),
        }
    }

    pub fn browser_adjust_zoom(&mut self, delta_pct: i32) -> Result<u32, RpcError>
    {
        let next = ((self.browser_zoom_pct as i32) + delta_pct).clamp(50, 200) as u32;
        self.browser_zoom_pct = next;
        if let (Some(client), Some(sid)) = (self.active_client(), self.browser_session.as_ref().map(|s| s.session_id.clone())) {
            let res = client.call(RpcRequest::BrowserSetZoom(BrowserSetZoomParams {
                session_id: sid,
                zoom_factor: f64::from(next) / 100.0,
            }));
            let _ = self.record_error(res);
            let _ = self.refresh_browser_diagnostics();
        }
        Ok(next)
    }

    pub fn browser_print_to_pdf(&mut self) -> Result<BrowserDownloadEntry, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        match self.record_error(client.call(RpcRequest::BrowserPrintToPdf { session_id: sid }))? {
            RpcResponse::BrowserDownload(entry) => {
                let msg = match self.language {
                    Language::ZhCn => format!("已保存 PDF：{}", entry.path),
                    Language::English => format!("Saved PDF: {}", entry.path),
                };
                self.push_toast(ToastLevel::Success, msg);
                let _ = self.refresh_browser_downloads();
                Ok(entry)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected BrowserPrintToPdf response")),
        }
    }

    pub fn browser_capture_screenshot(&mut self, full_page: bool) -> Result<BrowserDownloadEntry, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        match self.record_error(client.call(RpcRequest::BrowserCaptureScreenshot(BrowserCaptureScreenshotParams { session_id: sid, full_page })))? {
            RpcResponse::BrowserDownload(entry) => {
                let msg = match self.language {
                    Language::ZhCn => format!("已保存截图：{}", entry.path),
                    Language::English => format!("Saved screenshot: {}", entry.path),
                };
                self.push_toast(ToastLevel::Success, msg);
                let _ = self.refresh_browser_downloads();
                Ok(entry)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected BrowserCaptureScreenshot response")),
        }
    }

    pub fn refresh_browser_history(&mut self) -> Result<Vec<BrowserHistoryEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self.browser_session.as_ref().map(|s| s.session_id.clone());
        if let RpcResponse::BrowserHistory(list) = self.record_error(client.call(RpcRequest::BrowserListHistory { session_id: sid }))? {
            self.browser_history = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn refresh_browser_downloads(&mut self) -> Result<Vec<BrowserDownloadEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserDownloads(list) = self.record_error(client.call(RpcRequest::BrowserListDownloads))? {
            self.browser_downloads = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn browser_clear_data(&mut self, cookies: bool, cache: bool, history: bool) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let session_id = self.browser_session.as_ref().map(|s| s.session_id.clone());
        let scope_id = self.browser_session.as_ref().map(|s| s.scope_id.clone());
        self.record_error(client.call(RpcRequest::BrowserClearData(BrowserClearDataParams {
            session_id,
            scope_id,
            cookies,
            cache,
            history,
        })))?;
        if history {
            self.browser_history.clear();
        }
        // Full profile clear closes the daemon headless session; clear local handle so the poller stops (`P0-7`).
        if cookies && cache && history {
            self.browser_session = None;
            self.browser_latest_frame_base64 = None;
            self.browser_console_entries.clear();
            self.browser_network_errors.clear();
        }
        self.push_toast(
            ToastLevel::Success,
            match self.language {
                Language::ZhCn => "已清除浏览器数据",
                Language::English => "Browsing data cleared",
            },
        );
        Ok(())
    }

    pub fn browser_open_headed_profile(&mut self, scope_id_override: Option<String>, initial_url: Option<String>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let scope_id = scope_id_override
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.browser_session.as_ref().map(|s| s.scope_id.clone()))
            .or_else(|| {
                self.active_thread
                    .as_ref()
                    .and_then(|t| t.summary.worktree_id.clone().or_else(|| t.summary.project_id.clone()))
            })
            .unwrap_or_else(|| "default-browser".into());
        self.record_error(client.call(RpcRequest::BrowserOpenHeadedProfile(BrowserOpenHeadedProfileParams {
            scope_id: scope_id.clone(),
            initial_url,
        })))?;
        // CEF sessions share a live CefRequestContext with the native Chrome-Style window (no need to close sidebar tabs).
        // Legacy override Chromium sessions release SingletonLock by closing the headless instance.
        if self.browser_session.as_ref().is_some_and(|s| s.scope_id == scope_id && s.shm_path.is_none()) {
            self.browser_session = None;
            self.browser_latest_frame_base64 = None;
        }
        self.push_toast(
            ToastLevel::Info,
            match self.language {
                Language::ZhCn => "已在共享 Profile 中打开 Chromium 原生管理窗口",
                Language::English => "Opened native Chromium window sharing this browser profile",
            },
        );
        Ok(())
    }

    pub fn toggle_browser_drawer(&mut self, drawer: BrowserDrawerKind)
    {
        if self.browser_drawer == drawer {
            self.browser_drawer = BrowserDrawerKind::None;
            self.browser_console_open = false;
            return;
        }
        self.browser_drawer = drawer;
        self.browser_console_open = drawer == BrowserDrawerKind::Console;
        match drawer {
            BrowserDrawerKind::Console => {
                let _ = self.refresh_browser_diagnostics();
            }
            BrowserDrawerKind::Downloads => {
                let _ = self.refresh_browser_downloads();
            }
            BrowserDrawerKind::History => {
                let _ = self.refresh_browser_history();
            }
            BrowserDrawerKind::None => {}
        }
    }

    pub fn apply_picked_browser_element(&mut self, pick: BrowserElementPick) -> BrowserElementPick
    {
        let anno = BrowserAnnotation {
            url: pick.url.clone(),
            selector: pick.selector.clone(),
            tag_name: pick.tag_name.clone(),
            text_snippet: pick.text.clone(),
            screenshot_ref: None,
            styles: pick.styles.clone(),
        };
        if let Some(tid) = self.active_thread.as_ref().map(|t| t.summary.id.clone()) {
            self.drafts.entry(tid).or_default().browser_annotations.push(anno);
        } else {
            self.new_thread_draft.browser_annotations.push(anno);
        }
        self.browser_pick_mode = false;
        self.browser_hovered_element = None;
        self.browser_last_picked_element = Some((pick.clone(), std::time::Instant::now()));
        let msg = match self.language {
            Language::ZhCn => format!("已选中元素：{}（已附加到对话输入框）", pick.selector),
            Language::English => format!("Picked element: {} (attached to composer)", pick.selector),
        };
        self.push_toast(ToastLevel::Success, msg);
        pick
    }

    pub fn pick_browser_element(&mut self, x: f64, y: f64) -> Result<BrowserElementPick, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserPickElement(BrowserPointParams { session_id: sid, x, y }));
        match self.record_error(res)? {
            RpcResponse::BrowserElementPick(pick) => Ok(self.apply_picked_browser_element(*pick)),
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected BrowserPickElement response")),
        }
    }

    pub fn send_browser_errors_to_agent(&mut self) -> Result<(), RpcError>
    {
        let _ = self.refresh_browser_diagnostics();
        let mut lines = Vec::new();
        for c in &self.browser_console_entries {
            if matches!(c.level, BrowserConsoleLevel::Error | BrowserConsoleLevel::Warning) {
                lines.push(format!("[console.{:?}] {}", c.level, c.message));
            }
        }
        for n in &self.browser_network_errors {
            lines.push(format!("[network] {n}"));
        }
        if lines.is_empty() {
            return Ok(());
        }
        let prompt = format!("Please investigate and fix these browser console/network errors:\n\n{}", lines.join("\n"));
        let _ = self.submit_composer_input(prompt)?;
        Ok(())
    }

    pub fn open_browser_local_proxy(&mut self, target_port: u16) -> Result<String, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let sid = self
            .browser_session
            .as_ref()
            .map(|s| s.session_id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no open browser session"))?;
        let res = client.call(RpcRequest::BrowserOpenLocalProxy(BrowserOpenLocalProxyParams { session_id: sid, target_port }));
        match self.record_error(res)? {
            RpcResponse::LocalProxy { url } => {
                self.browser_proxy_url = Some(url.clone());
                Ok(url)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected LocalProxy response")),
        }
    }

    pub fn refresh_browser_profiles(&mut self) -> Result<Vec<BrowserProfileDiskInfo>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserProfiles(list) = self.record_error(client.call(RpcRequest::ListBrowserProfiles))? {
            self.browser_profiles = list.clone();
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn clear_browser_profile(&mut self, scope_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.record_error(client.call(RpcRequest::ClearBrowserProfile { scope_id: scope_id.to_owned() }))?;
        let _ = self.refresh_browser_profiles();
        Ok(())
    }

    pub fn refresh_browser_runtime_status(&mut self) -> Result<BrowserRuntimeStatus, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::GetBrowserRuntimeStatus);
        self.apply_browser_runtime_status_result(res)
    }

    pub fn apply_browser_runtime_status_result(&mut self, res: Result<RpcResponse, RpcError>) -> Result<BrowserRuntimeStatus, RpcError>
    {
        let was_downloading = self.browser_runtime_status.downloading;
        match res {
            Ok(RpcResponse::BrowserRuntimeStatus(st)) => {
                self.browser_runtime_poll_failures = 0;
                self.browser_runtime_status = st.clone();
                if was_downloading && !st.downloading {
                    if let Some(err) = st.error.as_deref() {
                        let msg = crate::i18n::format_error_message(err, self.language);
                        self.push_toast(ToastLevel::Error, msg);
                    } else if st.installed {
                        self.push_toast(
                            ToastLevel::Success,
                            match self.language {
                                Language::ZhCn => "内置 Chromium (CEF 158) 运行时已安装就绪",
                                Language::English => "Embedded Chromium (CEF 158) runtime is installed and ready",
                            },
                        );
                    }
                }
                Ok(st)
            }
            Ok(_) => Ok(self.browser_runtime_status.clone()),
            Err(err) => {
                if was_downloading {
                    self.browser_runtime_poll_failures = self.browser_runtime_poll_failures.saturating_add(1);
                    if self.browser_runtime_poll_failures >= 3 {
                        self.browser_runtime_poll_failures = 0;
                        self.browser_runtime_status.downloading = false;
                        self.browser_runtime_status.progress_pct = 0;
                        self.browser_runtime_status.error = Some(err.message.clone());
                        let msg = crate::i18n::format_user_error(&err, self.language);
                        self.push_toast(ToastLevel::Error, msg);
                    }
                }
                Err(err)
            }
        }
    }

    pub fn download_browser_runtime(&mut self) -> Result<BrowserRuntimeStatus, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if !self.host_workspace_settings.browser_runtime_enabled {
            let mut next = self.host_workspace_settings.clone();
            next.browser_runtime_enabled = true;
            let _ = self.save_host_workspace_settings(next);
        }
        self.browser_runtime_poll_failures = 0;
        if let RpcResponse::BrowserRuntimeStatus(st) = self.record_error(client.call(RpcRequest::DownloadBrowserRuntime))? {
            self.browser_runtime_status = st.clone();
            self.push_toast(
                ToastLevel::Info,
                match self.language {
                    Language::ZhCn => "正在后台下载官方内置 Chromium (CEF 158) 运行时…",
                    Language::English => "Downloading official Embedded Chromium (CEF 158) runtime in background…",
                },
            );
            return Ok(st);
        }
        Ok(self.browser_runtime_status.clone())
    }

    pub fn remove_browser_runtime(&mut self) -> Result<BrowserRuntimeStatus, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserRuntimeStatus(st) = self.record_error(client.call(RpcRequest::RemoveBrowserRuntime))? {
            self.browser_runtime_status = st.clone();
            self.browser_session = None;
            self.browser_latest_frame_base64 = None;
            self.push_toast(
                ToastLevel::Success,
                match self.language {
                    Language::ZhCn => "已卸载内置 Chromium (CEF) 运行时",
                    Language::English => "Removed Embedded Chromium (CEF) runtime",
                },
            );
            return Ok(st);
        }
        Ok(self.browser_runtime_status.clone())
    }

    pub fn test_chromium_launch(&mut self) -> Result<ChromiumProbeStatus, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        match self.record_error(client.call(RpcRequest::TestChromiumLaunch))? {
            RpcResponse::ChromiumProbe { found, path, version, detail } => {
                let st = ChromiumProbeStatus { found, path, version, detail };
                self.chromium_probe = Some(st.clone());
                Ok(st)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected TestChromiumLaunch response")),
        }
    }
}
