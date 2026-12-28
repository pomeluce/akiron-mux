//! Browser tab management, navigation, history stepping, reload, CEF tab metadata sync, and lazy remote screencast.

use std::time::{Duration, Instant};

use akmux_protocol::*;
use serde_json::{json, Value};

use super::cdp::CdpConnection;
use super::types::{fallback_title_from_url, validate_browser_url, BrowserError, BrowserResult};
use super::BrowserManager;
use crate::browser_runtime::http_get_loopback;

impl BrowserManager
{
    pub async fn navigate(&self, session_id: &str, url: &str) -> BrowserResult<BrowserSessionInfo>
    {
        let validated = self.resolve_input_url(url)?;
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, active_tab_id) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            let active_idx = st.info.tabs.iter().position(|t| t.active).unwrap_or(0);
            let mut tid = "tab-1".to_owned();
            if let Some(tab) = st.info.tabs.get_mut(active_idx) {
                tab.url = validated.clone();
                tab.title = fallback_title_from_url(&validated);
                tid = tab.tab_id.clone();
            }
            st.record_history(&validated, None);
            (st.cef_ctrl.clone(), st.cdp.clone(), tid)
        };
        self.record_global_history(&validated, None);
        if let Some(ctrl) = cef_ctrl {
            ctrl.call(json!({ "op": "navigate", "tab_id": active_tab_id, "url": validated })).await?;
            tokio::time::sleep(Duration::from_millis(80)).await;
            let _ = self.sync_cef_tab_metadata(session_id).await;
        } else if let Some(cdp) = cdp {
            cdp.call("Page.navigate", json!({ "url": validated })).await?;
            tokio::time::sleep(Duration::from_millis(120)).await;
            if let Ok(res) = cdp.call("Runtime.evaluate", json!({ "expression": "document.title", "returnByValue": true })).await {
                if let Some(title) = res.pointer("/result/value").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                    if let Ok(mut st) = rt.lock() {
                        let active_idx = st.info.tabs.iter().position(|t| t.active).unwrap_or(0);
                        if let Some(tab) = st.info.tabs.get_mut(active_idx) {
                            tab.title = title.to_owned();
                        }
                        st.record_history(&validated, Some(title));
                    }
                    self.record_global_history(&validated, Some(title));
                }
            }
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    pub async fn new_tab(&self, session_id: &str, url: Option<&str>) -> BrowserResult<BrowserSessionInfo>
    {
        let target_url = validate_browser_url(url.unwrap_or("about:blank"))?;
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, new_tab_id) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            for t in &mut st.info.tabs {
                t.active = false;
            }
            let next_num = st.info.tabs.len() + 1;
            let new_id = format!("tab-{next_num}-{}", &uuid::Uuid::new_v4().to_string()[..6]);
            st.info.tabs.push(BrowserTabInfo {
                tab_id: new_id.clone(),
                url: target_url.clone(),
                title: if target_url == "about:blank" {
                    "New Tab".into()
                } else {
                    fallback_title_from_url(&target_url)
                },
                active: true,
            });
            (st.cef_ctrl.clone(), st.cdp.clone(), new_id)
        };
        if let Some(ctrl) = cef_ctrl {
            if let Ok(mut st) = rt.lock() {
                st.cdp_needs_reattach = true;
            }
            let _ = ctrl.call(json!({ "op": "new_tab", "tab_id": new_tab_id, "url": target_url })).await;
            tokio::time::sleep(Duration::from_millis(120)).await;
            self.reattach_cef_cdp_to_active_tab(session_id, true).await;
        } else if let Some(cdp) = cdp {
            let _ = cdp.call("Page.navigate", json!({ "url": target_url })).await;
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    pub async fn select_tab(&self, session_id: &str, tab_id: &str) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, selected_url) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            if !st.info.tabs.iter().any(|t| t.tab_id == tab_id) {
                return Err(BrowserError::Invalid(format!("tab `{tab_id}` not found")));
            }
            let mut target_url = String::new();
            for t in &mut st.info.tabs {
                t.active = t.tab_id == tab_id;
                if t.active {
                    target_url = t.url.clone();
                }
            }
            st.last_activity = Instant::now();
            (st.cef_ctrl.clone(), st.cdp.clone(), target_url)
        };
        if let Some(ctrl) = cef_ctrl {
            if let Ok(mut st) = rt.lock() {
                st.cdp_needs_reattach = true;
            }
            let _ = ctrl.call(json!({ "op": "select_tab", "tab_id": tab_id })).await;
            self.reattach_cef_cdp_to_active_tab(session_id, true).await;
        } else if let Some(cdp) = cdp {
            if !selected_url.is_empty() {
                let _ = cdp.call("Page.navigate", json!({ "url": selected_url })).await;
            }
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    pub async fn close_tab(&self, session_id: &str, tab_id: &str) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, next_tab_id, next_url) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.info.tabs.retain(|t| t.tab_id != tab_id);
            if st.info.tabs.is_empty() {
                st.info.tabs.push(BrowserTabInfo {
                    tab_id: "tab-1".into(),
                    url: "about:blank".into(),
                    title: "New Tab".into(),
                    active: true,
                });
            } else if !st.info.tabs.iter().any(|t| t.active) {
                if let Some(last) = st.info.tabs.last_mut() {
                    last.active = true;
                }
            }
            let active_tab = st.info.tabs.iter().find(|t| t.active);
            let active_id = active_tab.map(|t| t.tab_id.clone()).unwrap_or_else(|| "tab-1".into());
            let active_url = active_tab.map(|t| t.url.clone()).unwrap_or_default();
            st.last_activity = Instant::now();
            (st.cef_ctrl.clone(), st.cdp.clone(), active_id, active_url)
        };
        if let Some(ctrl) = cef_ctrl {
            if let Ok(mut st) = rt.lock() {
                st.cdp_needs_reattach = true;
            }
            let _ = ctrl.call(json!({ "op": "close_tab", "tab_id": tab_id, "next_tab_id": next_tab_id })).await;
            tokio::time::sleep(Duration::from_millis(60)).await;
            self.reattach_cef_cdp_to_active_tab(session_id, true).await;
        } else if let Some(cdp) = cdp {
            if !next_url.is_empty() {
                let _ = cdp.call("Page.navigate", json!({ "url": next_url })).await;
            }
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    pub async fn go_history(&self, session_id: &str, delta: isize) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, active_tab_id) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            let tid = st.info.tabs.iter().find(|t| t.active).map(|t| t.tab_id.clone()).unwrap_or_else(|| "tab-1".into());
            (st.cef_ctrl.clone(), st.cdp.clone(), tid)
        };
        if let Some(ctrl) = cef_ctrl {
            let op = if delta < 0 { "go_back" } else { "go_forward" };
            let _ = ctrl.call(json!({ "op": op, "tab_id": active_tab_id })).await;
            let _ = self.sync_cef_tab_metadata(session_id).await;
        } else if let Some(cdp) = cdp {
            if let Ok(hist) = cdp.call("Page.getNavigationHistory", json!({})).await {
                let cur = hist.get("currentIndex").and_then(Value::as_i64).unwrap_or(0);
                let target_idx = cur + (delta as i64);
                if target_idx >= 0 {
                    if let Some(entries) = hist.get("entries").and_then(Value::as_array) {
                        if let Some(entry) = entries.get(target_idx as usize) {
                            if let Some(eid) = entry.get("id").and_then(Value::as_i64) {
                                let _ = cdp.call("Page.navigateToHistoryEntry", json!({ "entryId": eid })).await;
                                if let Some(u) = entry.get("url").and_then(Value::as_str) {
                                    if let Ok(mut st) = rt.lock() {
                                        let active_idx = st.info.tabs.iter().position(|t| t.active).unwrap_or(0);
                                        if let Some(tab) = st.info.tabs.get_mut(active_idx) {
                                            tab.url = u.to_owned();
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    pub async fn reload(&self, session_id: &str) -> BrowserResult<BrowserSessionInfo>
    {
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp, active_tab_id) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            let tid = st.info.tabs.iter().find(|t| t.active).map(|t| t.tab_id.clone()).unwrap_or_else(|| "tab-1".into());
            (st.cef_ctrl.clone(), st.cdp.clone(), tid)
        };
        if let Some(ctrl) = cef_ctrl {
            let _ = ctrl.call(json!({ "op": "reload", "tab_id": active_tab_id })).await;
        } else if let Some(cdp) = cdp {
            let _ = cdp.call("Page.reload", json!({})).await;
        }
        let info = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?.info.clone();
        Ok(info)
    }

    /// Synchronizes live tab titles & URLs from `akmux-cef-host` into daemon session metadata.
    pub async fn sync_cef_tab_metadata(&self, session_id: &str) -> BrowserResult<()>
    {
        let rt = self.get_runtime(session_id)?;
        let cef_ctrl = rt.lock().ok().and_then(|st| st.cef_ctrl.clone());
        let Some(ctrl) = cef_ctrl else {
            return Ok(());
        };
        if let Ok(val) = ctrl.call(json!({ "op": "list_tabs" })).await {
            if let Some(arr) = val.get("tabs").and_then(Value::as_array) {
                let mut recorded: Vec<(String, Option<String>)> = Vec::new();
                if let Ok(mut st) = rt.lock() {
                    for item in arr {
                        let Some(tid) = item.get("tab_id").and_then(Value::as_str) else { continue };
                        let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                        let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                        if let Some(tab) = st.info.tabs.iter_mut().find(|t| t.tab_id == tid) {
                            if !url.trim().is_empty() {
                                tab.url = url.to_owned();
                            }
                            if !title.trim().is_empty() {
                                tab.title = title.to_owned();
                            }
                        }
                        if !url.trim().is_empty() && url != "about:blank" {
                            let t_opt = (!title.trim().is_empty()).then(|| title.to_owned());
                            st.record_history(url, t_opt.as_deref());
                            recorded.push((url.to_owned(), t_opt));
                        }
                    }
                }
                for (u, t) in recorded {
                    self.record_global_history(&u, t.as_deref());
                }
            }
        }
        Ok(())
    }

    /// Keeps `st.cdp` attached to the currently active CEF OSR tab's DevTools page target
    /// so DOM hover/pick, find-in-page, screenshots, and eval always operate on the visible tab (`#1`, `#2`, `#5`).
    /// Skips `/json/list` probing when already attached unless `force` or `cdp_needs_reattach` is set.
    pub(super) async fn reattach_cef_cdp_to_active_tab(&self, session_id: &str, force: bool)
    {
        let Ok(rt) = self.get_runtime(session_id) else {
            return;
        };
        let (cdp_port, active_url, cur_target_id, has_cdp) = {
            let Ok(st) = rt.lock() else {
                return;
            };
            if st.cef_ctrl.is_none() {
                return;
            }
            if !force && st.cdp.is_some() && !st.cdp_needs_reattach {
                return;
            }
            let url = st
                .info
                .tabs
                .iter()
                .find(|t| t.active)
                .or_else(|| st.info.tabs.first())
                .map(|t| t.url.clone())
                .unwrap_or_default();
            (st.cdp_port, url, st.cdp_target_id.clone(), st.cdp.is_some())
        };
        let Some(port) = cdp_port.filter(|&p| p > 0) else {
            return;
        };
        let Ok(body) = http_get_loopback(port, "/json/list").await else {
            return;
        };
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&body) else {
            return;
        };
        let pages: Vec<&Value> = items
            .iter()
            .filter(|i| i.get("type").and_then(Value::as_str) == Some("page") && i.get("webSocketDebuggerUrl").and_then(Value::as_str).is_some())
            .collect();
        if pages.is_empty() {
            return;
        }
        let norm_active = active_url.trim_end_matches('/');
        let chosen = pages
            .iter()
            .find(|p| p.get("url").and_then(Value::as_str).map(|u| u.trim_end_matches('/')) == Some(norm_active))
            .or_else(|| {
                if norm_active.is_empty() || norm_active == "about:blank" {
                    None
                } else {
                    pages.iter().find(|p| {
                        p.get("url")
                            .and_then(Value::as_str)
                            .is_some_and(|u| u.starts_with(norm_active) || norm_active.starts_with(u.trim_end_matches('/')))
                    })
                }
            })
            .or_else(|| pages.first())
            .copied();
        let Some(target) = chosen else {
            return;
        };
        let Some(target_id) = target.get("id").and_then(Value::as_str).map(ToOwned::to_owned) else {
            return;
        };
        let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(Value::as_str) else {
            return;
        };
        if has_cdp && cur_target_id.as_deref() == Some(target_id.as_str()) {
            if let Ok(mut st) = rt.lock() {
                st.cdp_needs_reattach = false;
            }
            return;
        }
        if let Ok(cdp) = CdpConnection::connect(ws_url, std::sync::Arc::downgrade(&rt), self.inner.screencast_tx.clone()).await {
            let cdp = std::sync::Arc::new(cdp);
            let _ = cdp.call_with_timeout("Page.enable", json!({}), Duration::from_secs(2)).await;
            let _ = cdp.call_with_timeout("Runtime.enable", json!({}), Duration::from_secs(2)).await;
            let _ = cdp.call_with_timeout("Network.enable", json!({}), Duration::from_secs(2)).await;
            if let Ok(mut st) = rt.lock() {
                st.cdp = Some(cdp);
                st.cdp_target_id = Some(target_id);
                st.cdp_needs_reattach = false;
            }
        }
    }

    /// Lazily activates CDP JPEG screencast on CEF sessions when accessed by Remote / WSL / Mobile clients
    /// (Local Desktop reads 60 FPS raw BGRA8888 directly from `shm_path` with zero JPEG overhead).
    pub async fn ensure_remote_screencast(&self, session_id: &str)
    {
        let Ok(rt) = self.get_runtime(session_id) else {
            return;
        };
        let (cdp, already, (w, h)) = {
            let Ok(mut st) = rt.lock() else {
                return;
            };
            let prev = st.remote_screencast_active;
            if st.cdp.is_some() && !prev {
                st.remote_screencast_active = true;
            }
            (st.cdp.clone(), prev, st.viewport_px)
        };
        if !already {
            if let Some(cdp) = cdp {
                let _ = cdp
                    .call(
                        "Page.startScreencast",
                        json!({ "format": "jpeg", "quality": 80, "maxWidth": w * 2, "maxHeight": h * 2, "everyNthFrame": 2 }),
                    )
                    .await;
            }
        }
    }
}
