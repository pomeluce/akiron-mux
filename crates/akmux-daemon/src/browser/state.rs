//! Internal session runtime state and `BrowserManagerInner` shared ownership + drop cleanup.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use akmux_protocol::*;
use tokio::sync::{oneshot, Mutex as AsyncMutex};

use super::cdp::CdpConnection;
use super::types::fallback_title_from_url;
use crate::browser_runtime::{CefControlClient, RuntimeDownloadState};
use crate::storage::now_rfc3339;

pub(super) struct BrowserSessionRuntime
{
    pub(super) info: BrowserSessionInfo,
    pub(super) last_activity: Instant,
    pub(super) latest_frame_base64: Option<String>,
    pub(super) frame_count: u64,
    pub(super) console_entries: Vec<BrowserConsoleEntry>,
    pub(super) network_errors: Vec<String>,
    pub(super) history: Vec<BrowserHistoryEntry>,
    pub(super) zoom_factor: f64,
    pub(super) viewport_px: (u32, u32),
    pub(super) find_query: String,
    pub(super) find_index: usize,
    pub(super) cdp_port: Option<u16>,
    pub(super) ctrl_port: Option<u16>,
    pub(super) shm_path: Option<PathBuf>,
    pub(super) remote_screencast_active: bool,
    pub(super) child: Option<Child>,
    pub(super) cdp: Option<Arc<CdpConnection>>,
    pub(super) cdp_target_id: Option<String>,
    pub(super) cdp_needs_reattach: bool,
    pub(super) cef_ctrl: Option<Arc<CefControlClient>>,
    pub(super) proxy_shutdown: Option<oneshot::Sender<()>>,
}

impl BrowserSessionRuntime
{
    pub(super) fn push_console(&mut self, entry: BrowserConsoleEntry)
    {
        if self.console_entries.len() >= 200 {
            self.console_entries.remove(0);
        }
        self.console_entries.push(entry);
    }

    pub(super) fn push_network_error(&mut self, err: String)
    {
        if self.network_errors.last().is_some_and(|prev| prev == &err) {
            return;
        }
        if self.network_errors.len() >= 100 {
            self.network_errors.remove(0);
        }
        self.network_errors.push(err);
    }

    pub(super) fn record_history(&mut self, url: &str, title: Option<&str>)
    {
        let u = url.trim();
        if u.is_empty() || u == "about:blank" {
            return;
        }
        if let Some(last) = self.history.last_mut() {
            if last.url == u {
                if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
                    last.title = t.to_owned();
                }
                return;
            }
        }
        if self.history.len() >= 250 {
            self.history.remove(0);
        }
        self.history.push(BrowserHistoryEntry {
            url: u.to_owned(),
            title: title.filter(|s| !s.trim().is_empty()).map(ToOwned::to_owned).unwrap_or_else(|| fallback_title_from_url(u)),
            visited_at: now_rfc3339(),
        });
    }

    pub(super) fn detach_resources(&mut self) -> (Option<Child>, Option<u16>, Option<u16>, Option<PathBuf>)
    {
        self.cdp = None;
        self.cdp_target_id = None;
        self.cdp_needs_reattach = false;
        self.cef_ctrl = None;
        if let Some(stop) = self.proxy_shutdown.take() {
            let _ = stop.send(());
        }
        (self.child.take(), self.cdp_port.take(), self.ctrl_port.take(), self.shm_path.take())
    }
}

impl Drop for BrowserSessionRuntime
{
    fn drop(&mut self)
    {
        let (child, _, _, shm_path) = self.detach_resources();
        if let Some(mut c) = child {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = shm_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub(super) struct BrowserManagerInner
{
    pub(super) profiles_root: PathBuf,
    pub(super) runtime_root: PathBuf,
    pub(super) runtime_enabled: Mutex<bool>,
    pub(super) download_state: Arc<Mutex<RuntimeDownloadState>>,
    pub(super) download_cancel: Arc<AtomicBool>,
    pub(super) download_generation: Arc<AtomicU64>,
    pub(super) runtime_install_lock: Arc<Mutex<()>>,
    pub(super) downloads_root: Mutex<PathBuf>,
    pub(super) custom_executable: Mutex<Option<PathBuf>>,
    pub(super) disable_spawn: bool,
    pub(super) max_instances: Mutex<usize>,
    pub(super) idle_ttl: Mutex<Duration>,
    pub(super) default_viewport: Mutex<BrowserViewportPreset>,
    pub(super) search_engine: Mutex<String>,
    pub(super) proxy_url: Mutex<Option<String>>,
    pub(super) extensions_dirs: Mutex<Vec<PathBuf>>,
    pub(super) downloads: Mutex<Vec<BrowserDownloadEntry>>,
    pub(super) global_history: Mutex<Vec<BrowserHistoryEntry>>,
    pub(super) open_gate: AsyncMutex<()>,
    pub(super) sessions: Mutex<HashMap<String, Arc<Mutex<BrowserSessionRuntime>>>>,
    pub(super) blocked_proxy_ports: Mutex<HashSet<u16>>,
    pub(super) screencast_tx: tokio::sync::broadcast::Sender<Vec<u8>>,
}

impl Drop for BrowserManagerInner
{
    fn drop(&mut self)
    {
        if let Ok(mut map) = self.sessions.lock() {
            for (_, rt) in map.drain() {
                if let Ok(mut st) = rt.lock() {
                    let (child, _, _, shm_path) = st.detach_resources();
                    if let Some(mut c) = child {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    if let Some(p) = shm_path {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
        }
    }
}
