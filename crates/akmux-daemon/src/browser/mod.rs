//! Host-managed persistent Chromium + CDP Browser Engine (`spec.md` §8 / PLAN Step 2.3).
//!
//! Security & lifecycle invariants:
//! - Validates all URLs (`http://`, `https://`, `about:blank` only; never passes user URL
//!   as a CLI argv flag — always launches Chromium with `-- about:blank` and navigates via CDP).
//! - Deletes stale `DevToolsActivePort` before launching Chromium on a persistent profile.
//! - Uses `Weak<Mutex<BrowserSessionRuntime>>` in CDP background tasks and aborts task handles
//!   on close/drop so zero zombie Chromium processes or proxy listeners ever leak.
//! - Serializes concurrent `open_session` calls to prevent TOCTOU capacity/profile races.
//! - Local reverse proxy binds strictly to `127.0.0.1:0`, validates HTTP `Host` header against
//!   loopback (blocking DNS rebinding), and refuses tunneling to internal daemon/CDP/MCP ports.

mod cdp;
mod diagnostics;
mod extensions;
mod input;
mod profiles;
mod proxy;
mod runtime_mgmt;
mod session;
mod state;
mod tabs;
#[cfg(test)]
mod tests;
mod types;
pub(crate) mod xdg;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_protocol::*;
use tokio::sync::Mutex as AsyncMutex;

use crate::browser_runtime::RuntimeDownloadState;
pub use crate::browser_runtime::{extract_chrome_web_store_id, validate_browser_proxy_url, validate_chromium_executable_path, validate_extension_dir};
use state::{BrowserManagerInner, BrowserSessionRuntime};
pub use types::{validate_browser_url, BrowserDiagnosticsTuple, BrowserError, BrowserResult, BrowserSecurityPolicy, DEFAULT_IDLE_TTL, DEFAULT_MAX_BROWSER_INSTANCES};

#[derive(Clone)]
pub struct BrowserManager
{
    inner: Arc<BrowserManagerInner>,
}

impl BrowserManager
{
    pub fn new(profiles_root: impl Into<PathBuf>) -> Self
    {
        let profiles_root = profiles_root.into();
        let runtime_root = profiles_root.parent().map(|p| p.join("cef-runtime")).unwrap_or_else(|| profiles_root.join("cef-runtime"));
        let fallback_downloads = profiles_root
            .parent()
            .map(|p| p.join("browser-downloads"))
            .unwrap_or_else(|| profiles_root.join("downloads"));
        let downloads_root = xdg::resolve_default_download_dir(&fallback_downloads);
        let (screencast_tx, _) = tokio::sync::broadcast::channel(16);
        Self {
            inner: Arc::new(BrowserManagerInner {
                profiles_root,
                runtime_root,
                runtime_enabled: Mutex::new(false),
                download_state: Arc::new(Mutex::new(RuntimeDownloadState::default())),
                download_cancel: Arc::new(AtomicBool::new(false)),
                download_generation: Arc::new(AtomicU64::new(0)),
                runtime_install_lock: Arc::new(Mutex::new(())),
                downloads_root: Mutex::new(downloads_root),
                custom_executable: Mutex::new(std::env::var_os("AKMUX_CHROMIUM_BIN").map(PathBuf::from)),
                disable_spawn: false,
                max_instances: Mutex::new(DEFAULT_MAX_BROWSER_INSTANCES),
                idle_ttl: Mutex::new(DEFAULT_IDLE_TTL),
                default_viewport: Mutex::new(BrowserViewportPreset::Auto),
                search_engine: Mutex::new("https://www.bing.com/search?q={query}".into()),
                proxy_url: Mutex::new(None),
                extensions_dirs: Mutex::new(Vec::new()),
                downloads: Mutex::new(Vec::new()),
                global_history: Mutex::new(Vec::new()),
                open_gate: AsyncMutex::new(()),
                sessions: Mutex::new(HashMap::new()),
                blocked_proxy_ports: Mutex::new(HashSet::new()),
                screencast_tx,
            }),
        }
    }

    pub fn default_download_dir(&self) -> PathBuf
    {
        let fallback = self
            .inner
            .profiles_root
            .parent()
            .map(|p| p.join("browser-downloads"))
            .unwrap_or_else(|| self.inner.profiles_root.join("downloads"));
        xdg::resolve_default_download_dir(&fallback)
    }

    pub fn effective_downloads_root(&self) -> PathBuf
    {
        self.inner.downloads_root.lock().map(|g| g.clone()).unwrap_or_else(|_| self.default_download_dir())
    }

    pub fn apply_settings(&self, settings: &HostWorkspaceSettings)
    {
        if let Ok(mut g) = self.inner.runtime_enabled.lock() {
            *g = settings.browser_runtime_enabled;
        }
        if !settings.browser_runtime_enabled {
            self.close_all_sessions();
        }
        if let Ok(mut g) = self.inner.custom_executable.lock() {
            *g = settings
                .chromium_path_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|s| validate_chromium_executable_path(s).ok());
        }
        if let Ok(mut g) = self.inner.max_instances.lock() {
            *g = settings.browser_max_instances.clamp(1, 6) as usize;
        }
        if let Ok(mut g) = self.inner.idle_ttl.lock() {
            *g = Duration::from_secs(u64::from(settings.browser_idle_ttl_mins.clamp(5, 120)) * 60);
        }
        if let Ok(mut g) = self.inner.default_viewport.lock() {
            *g = settings.browser_default_viewport;
        }
        if let Ok(mut g) = self.inner.search_engine.lock() {
            let trimmed = settings.browser_search_engine.trim();
            if akmux_protocol::validate_search_engine_template(trimmed) {
                *g = trimmed.to_owned();
            }
        }
        if let Ok(mut g) = self.inner.proxy_url.lock() {
            *g = settings
                .browser_proxy_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && validate_browser_proxy_url(s))
                .map(ToOwned::to_owned);
        }
        if let Ok(mut g) = self.inner.downloads_root.lock() {
            if let Some(custom_dir) = settings.browser_download_dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let pb = PathBuf::from(custom_dir);
                if pb.is_absolute() && !pb.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                    *g = pb;
                }
            } else {
                *g = self.default_download_dir();
            }
        }
        if let Ok(mut g) = self.inner.extensions_dirs.lock() {
            *g = settings.browser_extensions_dirs.iter().filter_map(|s| validate_extension_dir(s).ok()).collect();
        }
    }

    pub fn resolve_input_url(&self, raw: &str) -> BrowserResult<String>
    {
        let trimmed = raw.trim();
        if trimmed.starts_with('-') {
            return Err(BrowserError::OriginBlocked(format!("rejected unsafe URL `{trimmed}`")));
        }
        let tpl = self
            .inner
            .search_engine
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "https://www.google.com/search?q={query}".into());
        let resolved = akmux_protocol::resolve_browser_target(trimmed, &tpl);
        validate_browser_url(&resolved)
    }

    /// Creates a deterministic in-memory-only `BrowserManager` (never spawns real Chromium)
    /// for fast, isolated unit and MCP policy tests.
    pub fn new_headless_stub(profiles_root: impl Into<PathBuf>, max_instances: usize, idle_ttl: Duration) -> Self
    {
        let profiles_root = profiles_root.into();
        let runtime_root = profiles_root.join("runtime");
        let downloads_root = profiles_root.join("downloads");
        let (screencast_tx, _) = tokio::sync::broadcast::channel(16);
        Self {
            inner: Arc::new(BrowserManagerInner {
                profiles_root,
                runtime_root,
                runtime_enabled: Mutex::new(true),
                download_state: Arc::new(Mutex::new(RuntimeDownloadState::default())),
                download_cancel: Arc::new(AtomicBool::new(false)),
                download_generation: Arc::new(AtomicU64::new(0)),
                runtime_install_lock: Arc::new(Mutex::new(())),
                downloads_root: Mutex::new(downloads_root),
                custom_executable: Mutex::new(None),
                disable_spawn: true,
                max_instances: Mutex::new(max_instances.max(1)),
                idle_ttl: Mutex::new(idle_ttl),
                default_viewport: Mutex::new(BrowserViewportPreset::Auto),
                search_engine: Mutex::new("https://www.bing.com/search?q={query}".into()),
                proxy_url: Mutex::new(None),
                extensions_dirs: Mutex::new(Vec::new()),
                downloads: Mutex::new(Vec::new()),
                global_history: Mutex::new(Vec::new()),
                open_gate: AsyncMutex::new(()),
                sessions: Mutex::new(HashMap::new()),
                blocked_proxy_ports: Mutex::new(HashSet::new()),
                screencast_tx,
            }),
        }
    }

    /// Subscribes to compressed live browser screencast frames (JPEG/PNG bytes) for `LowBinary` streaming.
    pub fn subscribe_screencast(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>>
    {
        self.inner.screencast_tx.subscribe()
    }

    /// Broadcasts a raw frame (used by live CDP capture and streaming tests).
    pub fn publish_screencast_frame(&self, bytes: Vec<u8>)
    {
        let _ = self.inner.screencast_tx.send(bytes);
    }

    /// Registers an internal daemon port (e.g., loopback MCP or CDP port) so `open_local_proxy`
    /// refuses to tunnel to it.
    pub fn register_internal_port(&self, port: u16)
    {
        if let Ok(mut set) = self.inner.blocked_proxy_ports.lock() {
            set.insert(port);
        }
    }

    pub fn unregister_internal_port(&self, port: u16)
    {
        if let Ok(mut set) = self.inner.blocked_proxy_ports.lock() {
            set.remove(&port);
        }
    }

    fn reap_runtime(&self, rt: &Arc<Mutex<BrowserSessionRuntime>>)
    {
        let (child, cdp_port, ctrl_port, shm_path) = rt.lock().map(|mut st| st.detach_resources()).unwrap_or((None, None, None, None));
        if let Some(p) = cdp_port {
            self.unregister_internal_port(p);
        }
        if let Some(p) = ctrl_port {
            self.unregister_internal_port(p);
        }
        if let Some(mut c) = child {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = shm_path {
            let _ = std::fs::remove_file(p);
        }
    }

    fn find_session_by_scope(&self, scope_id: &str) -> Option<Arc<Mutex<BrowserSessionRuntime>>>
    {
        let map = self.inner.sessions.lock().ok()?;
        map.values().find(|rt| rt.lock().ok().is_some_and(|s| s.info.scope_id == scope_id)).cloned()
    }

    fn get_runtime(&self, session_id: &str) -> BrowserResult<Arc<Mutex<BrowserSessionRuntime>>>
    {
        self.inner
            .sessions
            .lock()
            .ok()
            .and_then(|map| map.get(session_id).cloned())
            .ok_or_else(|| BrowserError::SessionNotFound(session_id.to_owned()))
    }
}
