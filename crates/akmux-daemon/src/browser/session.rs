//! Browser session lifecycle: open, close, takeover/agent control, and viewport resizing.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use akmux_protocol::*;
use serde_json::json;

use super::cdp::CdpConnection;
use super::state::BrowserSessionRuntime;
use super::types::{fallback_title_from_url, sanitize_scope_id, BrowserError, BrowserResult};
use super::BrowserManager;
use crate::browser_runtime::{allocate_cef_shm_path, spawn_cef_host_and_discover, spawn_chromium_and_discover_page_ws};

impl BrowserManager
{
    pub async fn open_session(
        &self,
        scope_id: &str,
        initial_url: Option<String>,
        project_id: Option<ProjectId>,
        worktree_id: Option<WorktreeId>,
        thread_id: Option<ThreadId>,
    ) -> BrowserResult<BrowserSessionInfo>
    {
        // Enforce opt-in built-in browser runtime toggle (`#9`)
        if !self.inner.disable_spawn && !self.is_runtime_enabled() {
            return Err(BrowserError::RuntimeDisabled);
        }

        // Resolve URL or search query safely at the BrowserManager interface
        let start_url = match initial_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => self.resolve_input_url(raw)?,
            None => "about:blank".into(),
        };

        // Serialize open_session to prevent TOCTOU capacity bypass & duplicate profile launch
        let _gate = self.inner.open_gate.lock().await;
        self.reclaim_idle_sessions();
        let canonical_scope = sanitize_scope_id(scope_id)?;
        let profile_dir = self.profile_dir_for_scope(&canonical_scope)?;
        std::fs::create_dir_all(&profile_dir)?;

        if let Some(existing) = self.find_session_by_scope(&canonical_scope) {
            let sid = existing
                .lock()
                .map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?
                .info
                .session_id
                .clone();
            if start_url != "about:blank" {
                let _ = self.navigate(&sid, &start_url).await;
            }
            let mut st = existing.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            return Ok(st.info.clone());
        }

        self.ensure_capacity()?;

        let session_id = format!("brw-{}", uuid::Uuid::new_v4());
        let default_vp = self.inner.default_viewport.lock().map(|g| *g).unwrap_or(BrowserViewportPreset::Auto);
        let info = BrowserSessionInfo {
            session_id: session_id.clone(),
            scope_id: canonical_scope,
            project_id,
            worktree_id,
            thread_id,
            tabs: vec![BrowserTabInfo {
                tab_id: "tab-1".into(),
                url: start_url.clone(),
                title: fallback_title_from_url(&start_url),
                active: true,
            }],
            agent_controlled: false,
            human_takeover: false,
            viewport: default_vp,
            local_proxy_url: None,
            shm_path: None,
        };

        let runtime = Arc::new(Mutex::new(BrowserSessionRuntime {
            info: info.clone(),
            last_activity: Instant::now(),
            latest_frame_base64: None,
            frame_count: 0,
            console_entries: Vec::new(),
            network_errors: Vec::new(),
            history: Vec::new(),
            zoom_factor: 1.0,
            viewport_px: (960, 760),
            find_query: String::new(),
            find_index: 0,
            cdp_port: None,
            ctrl_port: None,
            shm_path: None,
            remote_screencast_active: false,
            child: None,
            cdp: None,
            cdp_target_id: None,
            cdp_needs_reattach: false,
            cef_ctrl: None,
            proxy_shutdown: None,
        }));
        if start_url != "about:blank" {
            self.record_global_history(&start_url, None);
            if let Ok(mut st) = runtime.lock() {
                st.record_history(&start_url, None);
            }
        }

        let ext_dirs = self.inner.extensions_dirs.lock().map(|g| g.clone()).unwrap_or_default();
        let proxy_url = self.inner.proxy_url.lock().ok().and_then(|g| g.clone());
        let downloads_root = self.effective_downloads_root();
        let downloads_root_str = downloads_root.to_string_lossy().into_owned();
        if !self.inner.disable_spawn {
            super::xdg::seed_chromium_download_preferences(&profile_dir, &downloads_root);
            let (init_w, init_h, init_mobile) = match default_vp {
                BrowserViewportPreset::Auto => (960, 760, false),
                BrowserViewportPreset::Desktop => (1280, 800, false),
                BrowserViewportPreset::Tablet => (820, 1180, true),
                BrowserViewportPreset::Mobile => (390, 844, true),
            };
            if let Some(override_exe) = self.discover_override_executable() {
                match spawn_chromium_and_discover_page_ws(&override_exe, &profile_dir, &ext_dirs, proxy_url.as_deref(), &downloads_root).await {
                    Ok((child, cdp_port, page_ws)) => {
                        self.register_internal_port(cdp_port);
                        match CdpConnection::connect(&page_ws, Arc::downgrade(&runtime), self.inner.screencast_tx.clone()).await {
                            Ok(cdp) => {
                                let cdp = Arc::new(cdp);
                                let _ = cdp.call("Page.enable", json!({})).await;
                                let _ = cdp.call("Runtime.enable", json!({})).await;
                                let _ = cdp.call("Network.enable", json!({})).await;
                                let _ = cdp
                                    .call("Browser.setDownloadBehavior", json!({ "behavior": "allow", "downloadPath": downloads_root_str }))
                                    .await;
                                let _ = cdp
                                    .call(
                                        "Emulation.setDeviceMetricsOverride",
                                        json!({ "width": init_w, "height": init_h, "deviceScaleFactor": 2.0, "mobile": init_mobile }),
                                    )
                                    .await;
                                let _ = cdp
                                    .call(
                                        "Page.startScreencast",
                                        json!({ "format": "jpeg", "quality": 85, "maxWidth": init_w * 2, "maxHeight": init_h * 2, "everyNthFrame": 1 }),
                                    )
                                    .await;
                                if start_url != "about:blank" {
                                    let _ = cdp.call("Page.navigate", json!({ "url": start_url })).await;
                                }
                                if let Ok(mut st) = runtime.lock() {
                                    st.cdp_port = Some(cdp_port);
                                    st.remote_screencast_active = true;
                                    st.child = Some(child);
                                    st.cdp = Some(cdp);
                                }
                            }
                            Err(err) => {
                                self.unregister_internal_port(cdp_port);
                                let mut c = child;
                                let _ = c.kill();
                                let _ = c.wait();
                                return Err(err);
                            }
                        }
                    }
                    Err(err) => return Err(err),
                }
            } else {
                let (cef_dir, _) = self.discover_managed_cef_runtime().ok_or(BrowserError::ExecutableNotFound)?;
                let shm_path = allocate_cef_shm_path(&session_id);
                let spawned = spawn_cef_host_and_discover(
                    &cef_dir,
                    &profile_dir,
                    &shm_path,
                    &start_url,
                    init_w,
                    init_h,
                    &ext_dirs,
                    proxy_url.as_deref(),
                    &downloads_root,
                )
                .await?;
                self.register_internal_port(spawned.ctrl_port);
                if spawned.cdp_port > 0 {
                    self.register_internal_port(spawned.cdp_port);
                }
                let cdp_conn = if let Some(ws) = spawned.page_ws.as_deref() {
                    if let Ok(cdp) = CdpConnection::connect(ws, Arc::downgrade(&runtime), self.inner.screencast_tx.clone()).await {
                        let cdp = Arc::new(cdp);
                        let _ = cdp.call("Page.enable", json!({})).await;
                        let _ = cdp.call("Runtime.enable", json!({})).await;
                        let _ = cdp.call("Network.enable", json!({})).await;
                        let _ = cdp
                            .call("Browser.setDownloadBehavior", json!({ "behavior": "allow", "downloadPath": downloads_root_str }))
                            .await;
                        Some(cdp)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Ok(mut st) = runtime.lock() {
                    st.ctrl_port = Some(spawned.ctrl_port);
                    st.cdp_port = (spawned.cdp_port > 0).then_some(spawned.cdp_port);
                    st.shm_path = Some(shm_path.clone());
                    st.info.shm_path = Some(shm_path.to_string_lossy().into_owned());
                    st.viewport_px = (init_w, init_h);
                    st.child = Some(spawned.child);
                    st.cef_ctrl = Some(spawned.ctrl);
                    st.cdp_target_id = if cdp_conn.is_some() { spawned.page_target_id } else { None };
                    st.cdp_needs_reattach = cdp_conn.is_none();
                    st.cdp = cdp_conn;
                }
            }
        }

        if let Ok(mut map) = self.inner.sessions.lock() {
            map.insert(session_id, runtime.clone());
        }
        let result = runtime.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(result)
    }

    pub fn close_session(&self, session_id: &str) -> BrowserResult<()>
    {
        let removed = self.inner.sessions.lock().ok().and_then(|mut map| map.remove(session_id));
        let Some(rt) = removed else {
            return Err(BrowserError::SessionNotFound(session_id.to_owned()));
        };
        self.reap_runtime(&rt);
        Ok(())
    }

    pub fn get_session_info(&self, session_id: &str) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    pub fn set_takeover(&self, session_id: &str, human_takeover: bool) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
        st.last_activity = Instant::now();
        st.info.human_takeover = human_takeover;
        Ok(st.info.clone())
    }

    pub fn set_agent_controlled(&self, session_id: &str, controlled: bool) -> BrowserResult<()>
    {
        let rt = self.get_runtime(session_id)?;
        let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
        st.info.agent_controlled = controlled;
        st.last_activity = Instant::now();
        Ok(())
    }

    pub async fn set_viewport(&self, session_id: &str, viewport: BrowserViewportPreset) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, cur_px) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.info.viewport = viewport;
            st.last_activity = Instant::now();
            (st.cef_ctrl.clone(), st.cdp.clone(), st.viewport_px)
        };
        let (w, h, mobile) = match viewport {
            BrowserViewportPreset::Auto => (cur_px.0.clamp(320, 2560), cur_px.1.clamp(240, 2160), false),
            BrowserViewportPreset::Desktop => (1280, 800, false),
            BrowserViewportPreset::Tablet => (820, 1180, true),
            BrowserViewportPreset::Mobile => (390, 844, true),
        };
        if let Some(ctrl) = cef_ctrl {
            let _ = ctrl.call(json!({ "op": "resize", "width": w, "height": h })).await;
        } else if let Some(cdp) = cdp {
            cdp.call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": w, "height": h, "deviceScaleFactor": 2.0, "mobile": mobile }),
            )
            .await?;
            let _ = cdp.call("Page.stopScreencast", json!({})).await;
            let _ = cdp
                .call(
                    "Page.startScreencast",
                    json!({ "format": "jpeg", "quality": 85, "maxWidth": w * 2, "maxHeight": h * 2, "everyNthFrame": 1 }),
                )
                .await;
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    /// Dynamically adapts the Chromium/CEF viewport to fill the exact Right Sidebar canvas size (`#11`).
    pub async fn resize_viewport(&self, session_id: &str, width: u32, height: u32) -> BrowserResult<()>
    {
        let w = width.clamp(320, 2560);
        let h = height.clamp(240, 2160);
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            if st.viewport_px == (w, h) {
                return Ok(());
            }
            st.viewport_px = (w, h);
            st.last_activity = Instant::now();
            if st.info.viewport != BrowserViewportPreset::Auto {
                return Ok(());
            }
            (st.cef_ctrl.clone(), st.cdp.clone())
        };
        if let Some(ctrl) = cef_ctrl {
            let _ = ctrl.call(json!({ "op": "resize", "width": w, "height": h })).await;
        } else if let Some(cdp) = cdp {
            cdp.call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": w, "height": h, "deviceScaleFactor": 2.0, "mobile": false }),
            )
            .await?;
            let _ = cdp.call("Page.stopScreencast", json!({})).await;
            let _ = cdp
                .call(
                    "Page.startScreencast",
                    json!({ "format": "jpeg", "quality": 85, "maxWidth": w * 2, "maxHeight": h * 2, "everyNthFrame": 1 }),
                )
                .await;
        }
        Ok(())
    }
}
