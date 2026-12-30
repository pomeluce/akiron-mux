//! Browser profile disk usage, history/downloads lists, browsing data cleanup, and headed Chrome window opening.

use std::path::PathBuf;
use std::process::Stdio;

use akmux_protocol::*;
use serde_json::json;

use super::types::{dir_size_bytes, fallback_title_from_url, sanitize_scope_id, validate_browser_url, BrowserError, BrowserResult};
use super::BrowserManager;
use crate::browser_runtime::{build_chromium_command, spawn_cef_chrome_window_standalone, validate_extension_dir};
use crate::storage::now_rfc3339;

impl BrowserManager
{
    pub fn list_profiles_disk_usage(&self) -> Vec<BrowserProfileDiskInfo>
    {
        let Ok(entries) = std::fs::read_dir(&self.inner.profiles_root) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let scope_id = entry.file_name().to_string_lossy().into_owned();
            let size_bytes = dir_size_bytes(&path);
            out.push(BrowserProfileDiskInfo {
                scope_id,
                path: path.to_string_lossy().into_owned(),
                size_bytes,
            });
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
        out
    }

    pub fn clear_profile(&self, scope_id: &str) -> BrowserResult<()>
    {
        if let Some(existing) = self.find_session_by_scope(scope_id) {
            let sid = existing.lock().ok().map(|s| s.info.session_id.clone());
            if let Some(sid) = sid {
                let _ = self.close_session(&sid);
            }
        }
        let dir = self.profile_dir_for_scope(scope_id)?;
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }

    pub fn list_history(&self, session_id: Option<&str>) -> Vec<BrowserHistoryEntry>
    {
        if let Some(sid) = session_id {
            if let Ok(rt) = self.get_runtime(sid) {
                if let Ok(st) = rt.lock() {
                    let mut list = st.history.clone();
                    list.reverse();
                    return list;
                }
            }
        }
        let mut list = self.inner.global_history.lock().map(|g| g.clone()).unwrap_or_default();
        list.reverse();
        list
    }

    pub fn list_downloads(&self) -> Vec<BrowserDownloadEntry>
    {
        let mut list = self.inner.downloads.lock().map(|g| g.clone()).unwrap_or_default();
        let dl_root = self
            .inner
            .downloads_root
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| self.inner.profiles_root.join("downloads"));
        // Also discover existing files in downloads_root not yet tracked in memory
        if let Ok(rd) = std::fs::read_dir(&dl_root) {
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let p_str = p.to_string_lossy().into_owned();
                if list.iter().any(|d| d.path == p_str) {
                    continue;
                }
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                list.push(BrowserDownloadEntry {
                    id: format!("disk-{}", entry.file_name().to_string_lossy()),
                    file_name: entry.file_name().to_string_lossy().into_owned(),
                    path: p_str,
                    size_bytes,
                    created_at: now_rfc3339(),
                });
            }
        }
        list.reverse();
        list
    }

    pub async fn clear_data(&self, session_id: Option<&str>, scope_id: Option<&str>, cookies: bool, cache: bool, history: bool) -> BrowserResult<()>
    {
        let mut resolved_scope: Option<String> = None;
        if let Some(sid) = session_id {
            if let Ok(rt) = self.get_runtime(sid) {
                let (cdp, sess_scope) = {
                    let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser lock poisoned".into()))?;
                    if history {
                        st.history.clear();
                    }
                    (st.cdp.clone(), st.info.scope_id.clone())
                };
                if let Some(req_sc) = scope_id.filter(|s| !s.trim().is_empty()) {
                    let norm_req = sanitize_scope_id(req_sc)?;
                    if norm_req != sess_scope {
                        return Err(BrowserError::Invalid("scope_id does not match session_id".into()));
                    }
                }
                resolved_scope = Some(sess_scope);
                if let Some(cdp) = cdp {
                    if cookies {
                        let _ = cdp.call("Network.clearBrowserCookies", json!({})).await;
                    }
                    if cache {
                        let _ = cdp.call("Network.clearBrowserCache", json!({})).await;
                    }
                }
            }
        } else if let Some(req_sc) = scope_id.filter(|s| !s.trim().is_empty()) {
            resolved_scope = Some(sanitize_scope_id(req_sc)?);
        }
        if history {
            if let Ok(mut g) = self.inner.global_history.lock() {
                g.clear();
            }
        }
        if cookies && cache && history {
            if let Some(sc) = resolved_scope {
                let _ = self.clear_profile(&sc);
            } else {
                for prof in self.list_profiles_disk_usage() {
                    let _ = self.clear_profile(&prof.scope_id);
                }
            }
        }
        Ok(())
    }

    /// Opens a full Chrome-Style native window sharing the EXACT same live `CefRequestContext` /
    /// profile so users can manage `chrome://extensions`, `chrome://password-manager/passwords`,
    /// `chrome://settings/importData`, or Chrome Web Store with full native Chrome UI.
    ///
    /// When an active CEF OSR session exists for `scope_id`, it opens directly inside the live
    /// `akmux-cef-host` process (ZERO `SingletonLock` conflict and ZERO disruption to active sidebar tabs!).
    pub async fn open_headed_profile(&self, scope_id: &str, initial_url: Option<&str>) -> BrowserResult<()>
    {
        let safe_scope = sanitize_scope_id(scope_id)?;
        let safe_target = match initial_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(u @ ("chrome://settings/importData" | "chrome://password-manager/passwords" | "chrome://extensions" | "chrome://settings")) => u.to_owned(),
            Some(u) if u.starts_with("chrome-extension://") && !u.chars().any(|c| c.is_control() || c.is_whitespace()) => u.to_owned(),
            Some(other) => validate_browser_url(other)?,
            None => "chrome://settings".into(),
        };

        // 1. Live CEF OSR session for this scope: open Chrome-Style window on the SAME CefRequestContext!
        if let Some(existing) = self.find_session_by_scope(&safe_scope) {
            let cef_ctrl = existing.lock().ok().and_then(|st| st.cef_ctrl.clone());
            if let Some(ctrl) = cef_ctrl {
                ctrl.call(json!({ "op": "open_chrome_window", "url": safe_target })).await?;
                return Ok(());
            }
        }

        let profile_dir = self.profile_dir_for_scope(&safe_scope)?;
        std::fs::create_dir_all(&profile_dir)?;
        let downloads_root = self.effective_downloads_root();
        super::xdg::seed_chromium_download_preferences(&profile_dir, &downloads_root);
        let ext_dirs: Vec<PathBuf> = self
            .inner
            .extensions_dirs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| validate_extension_dir(&p.to_string_lossy()).ok())
            .collect();

        // 2. Managed CEF installed (no active session for this scope yet): launch standalone Chrome-Style CEF window.
        if let Some((cef_dir, _)) = self.discover_managed_cef_runtime() {
            let mut child = spawn_cef_chrome_window_standalone(&cef_dir, &profile_dir, &safe_target, &ext_dirs, &downloads_root)?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }

        // 3. Explicit user-configured Chromium override fallback.
        let exe = self.discover_override_executable().ok_or(BrowserError::ExecutableNotFound)?;
        if let Some(existing) = self.find_session_by_scope(&safe_scope) {
            if let Ok(sid) = existing.lock().map(|s| s.info.session_id.clone()) {
                let _ = self.close_session(&sid);
            }
        }
        let mut cmd = build_chromium_command(&exe);
        cmd.env("CHROMIUM_SKIP_GOOGLE_SECRETS", "1")
            .env("XDG_DOWNLOAD_DIR", &downloads_root)
            .args(["--no-first-run", "--no-default-browser-check"])
            .arg(format!("--user-data-dir={}", profile_dir.display()));
        if !ext_dirs.is_empty() {
            let joined = ext_dirs.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join(",");
            cmd.arg(format!("--load-extension={joined}"));
        }
        cmd.args(["--", &safe_target]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    pub(super) fn record_download(&self, entry: BrowserDownloadEntry)
    {
        if let Ok(mut g) = self.inner.downloads.lock() {
            if g.len() >= 100 {
                g.remove(0);
            }
            g.push(entry);
        }
    }

    pub(super) fn record_global_history(&self, url: &str, title: Option<&str>)
    {
        let u = url.trim();
        if u.is_empty() || u == "about:blank" {
            return;
        }
        if let Ok(mut g) = self.inner.global_history.lock() {
            if let Some(last) = g.last_mut() {
                if last.url == u {
                    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
                        last.title = t.to_owned();
                    }
                    return;
                }
            }
            if g.len() >= 250 {
                g.remove(0);
            }
            g.push(BrowserHistoryEntry {
                url: u.to_owned(),
                title: title.filter(|s| !s.trim().is_empty()).map(ToOwned::to_owned).unwrap_or_else(|| fallback_title_from_url(u)),
                visited_at: now_rfc3339(),
            });
        }
    }
}
