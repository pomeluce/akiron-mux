//! Managed CEF runtime status, download/removal lifecycle, executable probing, capacity enforcement, and idle reclamation.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use akmux_protocol::*;

use super::state::BrowserSessionRuntime;
use super::types::{sanitize_scope_id, BrowserError, BrowserResult, DEFAULT_IDLE_TTL, DEFAULT_MAX_BROWSER_INSTANCES};
use super::BrowserManager;
use crate::browser_runtime::{
    build_chromium_command, discover_cef_host_binary, download_and_install_cef_runtime, find_cef_runtime_in_dir, validate_chromium_executable_path, CEF_DISPLAY_VERSION,
};

impl BrowserManager
{
    pub fn profile_dir_for_scope(&self, scope_id: &str) -> BrowserResult<PathBuf>
    {
        let safe = sanitize_scope_id(scope_id)?;
        Ok(self.inner.profiles_root.join(safe))
    }

    pub fn is_runtime_enabled(&self) -> bool
    {
        self.inner.runtime_enabled.lock().map(|g| *g).unwrap_or(false)
    }

    pub fn close_all_sessions(&self)
    {
        let sessions: Vec<Arc<Mutex<BrowserSessionRuntime>>> = self.inner.sessions.lock().map(|mut map| map.drain().map(|(_, rt)| rt).collect()).unwrap_or_default();
        for rt in sessions {
            self.reap_runtime(&rt);
        }
    }

    /// Discovers a managed CEF 158 Minimal runtime installed under `<data_dir>/cef-runtime/current/`.
    pub fn discover_managed_cef_runtime(&self) -> Option<(PathBuf, Option<String>)>
    {
        let current = self.inner.runtime_root.join("current");
        if !current.is_dir() {
            return None;
        }
        let version = std::fs::read_to_string(current.join("version.txt"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let cef_dir = find_cef_runtime_in_dir(&current)?;
        Some((cef_dir, version))
    }

    pub fn runtime_status(&self) -> BrowserRuntimeStatus
    {
        let enabled = self.is_runtime_enabled();
        let dl = self.inner.download_state.lock().map(|g| g.clone()).unwrap_or_default();
        let default_download_dir = Some(self.default_download_dir().to_string_lossy().into_owned());

        if let Some((cef_dir, ver)) = self.discover_managed_cef_runtime() {
            return BrowserRuntimeStatus {
                enabled,
                installed: true,
                downloading: dl.downloading,
                progress_pct: if dl.downloading { dl.progress_pct } else { 100 },
                version: ver.or_else(|| Some(CEF_DISPLAY_VERSION.into())),
                executable_path: Some(cef_dir.to_string_lossy().into_owned()),
                source: Some("managed_cef".into()),
                error: dl.error,
                default_download_dir,
            };
        }
        if let Some(custom) = self.inner.custom_executable.lock().ok().and_then(|g| g.clone()).filter(|p| p.is_file()) {
            return BrowserRuntimeStatus {
                enabled,
                installed: true,
                downloading: dl.downloading,
                progress_pct: if dl.downloading { dl.progress_pct } else { 100 },
                version: Some("Custom Chromium".into()),
                executable_path: Some(custom.to_string_lossy().into_owned()),
                source: Some("override".into()),
                error: dl.error,
                default_download_dir,
            };
        }
        BrowserRuntimeStatus {
            enabled,
            installed: false,
            downloading: dl.downloading,
            progress_pct: dl.progress_pct,
            version: None,
            executable_path: None,
            source: None,
            error: dl.error,
            default_download_dir,
        }
    }

    /// Starts an asynchronous background download of the official CEF 158.0.7 Minimal
    /// runtime for this platform into `<data_dir>/cef-runtime/` (`#9`).
    pub fn start_runtime_download(&self) -> BrowserResult<BrowserRuntimeStatus>
    {
        let gen = {
            let mut st = self
                .inner
                .download_state
                .lock()
                .map_err(|_| BrowserError::Io(std::io::Error::other("browser download state lock poisoned")))?;
            if st.downloading {
                return Ok(self.runtime_status());
            }
            self.inner.download_cancel.store(false, Ordering::SeqCst);
            let next_gen = self.inner.download_generation.fetch_add(1, Ordering::SeqCst) + 1;
            st.downloading = true;
            st.progress_pct = 5;
            st.error = None;
            next_gen
        };
        let runtime_root = self.inner.runtime_root.clone();
        let dl_state = self.inner.download_state.clone();
        let cancel = self.inner.download_cancel.clone();
        let gen_counter = self.inner.download_generation.clone();
        let install_lock = self.inner.runtime_install_lock.clone();
        std::thread::spawn(move || {
            let res = download_and_install_cef_runtime(&runtime_root, &dl_state, &cancel, &install_lock);
            if gen_counter.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Ok(mut st) = dl_state.lock() {
                match res {
                    Ok(()) => {
                        st.downloading = false;
                        st.progress_pct = 100;
                        st.error = None;
                    }
                    Err(err) => {
                        st.downloading = false;
                        st.progress_pct = 0;
                        st.error = if cancel.load(Ordering::SeqCst) { None } else { Some(err) };
                    }
                }
            }
        });
        Ok(self.runtime_status())
    }

    pub fn remove_managed_runtime(&self) -> BrowserResult<BrowserRuntimeStatus>
    {
        self.inner.download_cancel.store(true, Ordering::SeqCst);
        self.inner.download_generation.fetch_add(1, Ordering::SeqCst);
        self.close_all_sessions();
        let _guard = self
            .inner
            .runtime_install_lock
            .lock()
            .map_err(|_| BrowserError::Io(std::io::Error::other("runtime install lock poisoned")))?;
        if self.inner.runtime_root.exists() {
            std::fs::remove_dir_all(&self.inner.runtime_root)?;
        }
        if let Ok(mut st) = self.inner.download_state.lock() {
            st.downloading = false;
            st.progress_pct = 0;
            st.error = None;
        }
        Ok(self.runtime_status())
    }

    /// Resolves an explicit user-configured Chromium binary override (never auto-discovers OS system browsers).
    pub fn discover_override_executable(&self) -> Option<PathBuf>
    {
        if self.inner.disable_spawn {
            return None;
        }
        self.inner.custom_executable.lock().ok().and_then(|g| g.clone()).filter(|p| p.is_file())
    }

    pub fn list_sessions(&self) -> Vec<BrowserSessionInfo>
    {
        let Ok(map) = self.inner.sessions.lock() else {
            return Vec::new();
        };
        map.values().filter_map(|rt| rt.lock().ok().map(|s| s.info.clone())).collect()
    }

    /// Reclaims idle Chromium instances exceeding `idle_ttl` while keeping persistent disk profiles intact.
    /// Reaps child processes outside mutex locks.
    pub fn reclaim_idle_sessions(&self) -> usize
    {
        let now = Instant::now();
        let idle_ttl = self.inner.idle_ttl.lock().map(|g| *g).unwrap_or(DEFAULT_IDLE_TTL);
        let evicted: Vec<Arc<Mutex<BrowserSessionRuntime>>> = {
            let Ok(mut map) = self.inner.sessions.lock() else {
                return 0;
            };
            let to_evict: Vec<String> = map
                .iter()
                .filter_map(|(id, rt)| {
                    let st = rt.lock().ok()?;
                    if !st.info.agent_controlled && now.duration_since(st.last_activity) >= idle_ttl {
                        Some(id.clone())
                    } else {
                        None
                    }
                })
                .collect();
            to_evict.into_iter().filter_map(|id| map.remove(&id)).collect()
        };

        let count = evicted.len();
        for rt in evicted {
            self.reap_runtime(&rt);
        }
        count
    }

    pub fn probe_chromium(&self, override_path: Option<&str>) -> (bool, Option<String>, Option<String>, String)
    {
        let override_exe = override_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| validate_chromium_executable_path(s).ok())
            .or_else(|| self.discover_override_executable());
        if let Some(exe) = override_exe {
            let ver = build_chromium_command(&exe)
                .env("CHROMIUM_SKIP_GOOGLE_SECRETS", "1")
                .arg("--version")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .filter(|s| !s.is_empty());
            let path_str = exe.to_string_lossy().into_owned();
            let detail = ver.clone().unwrap_or_else(|| "Custom Chromium binary found".into());
            return (true, Some(path_str), ver, detail);
        }
        if let Some((cef_dir, ver)) = self.discover_managed_cef_runtime() {
            let host_ok = discover_cef_host_binary().is_some();
            let version = ver.unwrap_or_else(|| CEF_DISPLAY_VERSION.into());
            let detail = if host_ok {
                format!("{version} · akmux-cef-host ready")
            } else {
                format!("{version} · akmux-cef-host binary missing")
            };
            return (host_ok, Some(cef_dir.to_string_lossy().into_owned()), Some(version), detail);
        }
        (false, None, None, "No standalone Embedded Chromium (CEF) runtime installed on this Host".into())
    }

    pub(super) fn ensure_capacity(&self) -> BrowserResult<()>
    {
        let max_instances = self.inner.max_instances.lock().map(|g| *g).unwrap_or(DEFAULT_MAX_BROWSER_INSTANCES);
        let evicted = {
            let mut map = self.inner.sessions.lock().map_err(|_| BrowserError::Invalid("browser lock poisoned".into()))?;
            if map.len() < max_instances {
                return Ok(());
            }
            let victim = map
                .iter()
                .filter_map(|(id, rt)| {
                    let st = rt.lock().ok()?;
                    if st.info.agent_controlled {
                        None
                    } else {
                        Some((id.clone(), st.last_activity))
                    }
                })
                .min_by_key(|(_, ts)| *ts)
                .map(|(id, _)| id);

            match victim {
                Some(vid) => map.remove(&vid),
                None => return Err(BrowserError::CapacityExceeded(max_instances)),
            }
        };
        if let Some(rt) = evicted {
            self.reap_runtime(&rt);
        }
        Ok(())
    }
}
