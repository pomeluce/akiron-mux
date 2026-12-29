//! Desktop-owned System Tray (`#1`, `#15b`).
//!
//! Renders a ChatGPT-style localized tray menu:
//! - 最近聊天 / Recent Chats (header)
//! - Up to 4 most recent threads (click to open directly)
//! - 更多 > / More > submenu for remaining threads
//! - 新聊天 / New Chat
//! - 显示界面 / Show Window
//! - 退出程序 / Quit
//!
//! Keeps `akmux` alive in the system tray when closing the main window (`MinimizeToTray`),
//! renders the real bundled 32×32 and 128×128 AkironMux app icons, dynamically pushes
//! DBusMenu `LayoutUpdated` signals when language or recent threads change, and cleanly
//! shuts down both Desktop and Desktop-managed `akmuxd` on `QuitApp`.

#[cfg(target_os = "linux")]
mod linux_sni;
#[cfg(test)]
mod tests;
#[cfg(target_os = "windows")]
mod windows_tray;

#[cfg(target_os = "windows")]
use std::sync::atomic::AtomicIsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use crate::i18n::Language;

const MAX_TOP_RECENT_THREADS: usize = 4;
const MAX_MORE_RECENT_THREADS: usize = 16;
/// Maximum visual column width for tray menu thread titles (CJK/full-width = 2 cols, ASCII = 1 col)
/// so long CJK or English conversation titles never stretch native tray popup menus overly wide.
const MAX_TRAY_TITLE_COLS: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayRecentThread
{
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuSnapshot
{
    pub language: Language,
    pub recent_threads: Vec<TrayRecentThread>,
}

impl Default for TrayMenuSnapshot
{
    fn default() -> Self
    {
        Self {
            language: Language::ZhCn,
            recent_threads: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopTrayEvent
{
    ShowWindow,
    NewChat,
    OpenThread(String),
    QuitApp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuEntry
{
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub is_separator: bool,
    pub thread_id: Option<String>,
    pub children: Vec<TrayMenuEntry>,
}

fn char_display_width(ch: char) -> usize
{
    let cp = ch as u32;
    let is_wide = matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    );
    if is_wide {
        2
    } else {
        1
    }
}

pub(crate) fn truncate_menu_title(raw: &str, max_cols: usize) -> String
{
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let total_cols: usize = clean.chars().map(char_display_width).sum();
    if total_cols <= max_cols {
        return clean;
    }
    let ellipsis = "...";
    let budget = max_cols.saturating_sub(ellipsis.len());
    let mut out = String::new();
    let mut used = 0usize;
    for ch in clean.chars() {
        let w = char_display_width(ch);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    let trimmed = out.trim_end();
    format!("{trimmed}{ellipsis}")
}

/// Builds the localized ChatGPT-style tray menu tree (`#1`). Pure function for unit tests & DBusMenu.
pub fn build_tray_menu_model(snapshot: &TrayMenuSnapshot) -> Vec<TrayMenuEntry>
{
    let (hdr_recent, empty_recent, lbl_more, lbl_new, lbl_show, lbl_quit) = match snapshot.language {
        Language::ZhCn => ("最近聊天", "暂无最近聊天", "更多", "新聊天", "显示界面", "退出程序"),
        Language::English => ("Recent Chats", "No recent chats", "More", "New Chat", "Show Window", "Quit"),
    };

    let mut entries = vec![TrayMenuEntry {
        id: 1,
        label: hdr_recent.into(),
        enabled: false,
        is_separator: false,
        thread_id: None,
        children: Vec::new(),
    }];

    if snapshot.recent_threads.is_empty() {
        entries.push(TrayMenuEntry {
            id: 2,
            label: empty_recent.into(),
            enabled: false,
            is_separator: false,
            thread_id: None,
            children: Vec::new(),
        });
    } else {
        for (idx, t) in snapshot.recent_threads.iter().take(MAX_TOP_RECENT_THREADS).enumerate() {
            entries.push(TrayMenuEntry {
                id: 100 + idx as i32,
                label: truncate_menu_title(&t.title, MAX_TRAY_TITLE_COLS),
                enabled: true,
                is_separator: false,
                thread_id: Some(t.id.clone()),
                children: Vec::new(),
            });
        }
        if snapshot.recent_threads.len() > MAX_TOP_RECENT_THREADS {
            let more_children: Vec<TrayMenuEntry> = snapshot
                .recent_threads
                .iter()
                .skip(MAX_TOP_RECENT_THREADS)
                .take(MAX_MORE_RECENT_THREADS)
                .enumerate()
                .map(|(idx, t)| TrayMenuEntry {
                    id: 201 + idx as i32,
                    label: truncate_menu_title(&t.title, MAX_TRAY_TITLE_COLS),
                    enabled: true,
                    is_separator: false,
                    thread_id: Some(t.id.clone()),
                    children: Vec::new(),
                })
                .collect();
            entries.push(TrayMenuEntry {
                id: 200,
                label: lbl_more.into(),
                enabled: true,
                is_separator: false,
                thread_id: None,
                children: more_children,
            });
        }
    }

    entries.push(TrayMenuEntry {
        id: 10,
        label: String::new(),
        enabled: true,
        is_separator: true,
        thread_id: None,
        children: Vec::new(),
    });
    entries.push(TrayMenuEntry {
        id: 11,
        label: lbl_new.into(),
        enabled: true,
        is_separator: false,
        thread_id: None,
        children: Vec::new(),
    });
    entries.push(TrayMenuEntry {
        id: 12,
        label: lbl_show.into(),
        enabled: true,
        is_separator: false,
        thread_id: None,
        children: Vec::new(),
    });
    entries.push(TrayMenuEntry {
        id: 13,
        label: String::new(),
        enabled: true,
        is_separator: true,
        thread_id: None,
        children: Vec::new(),
    });
    entries.push(TrayMenuEntry {
        id: 14,
        label: lbl_quit.into(),
        enabled: true,
        is_separator: false,
        thread_id: None,
        children: Vec::new(),
    });

    entries
}

/// Resolves a numeric tray menu command ID back into a `DesktopTrayEvent`.
/// Shared by native Win32 popup menus and unit tests.
pub fn resolve_tray_command_event(entries: &[TrayMenuEntry], cmd_id: i32) -> Option<DesktopTrayEvent>
{
    match cmd_id {
        11 => return Some(DesktopTrayEvent::NewChat),
        12 => return Some(DesktopTrayEvent::ShowWindow),
        14 => return Some(DesktopTrayEvent::QuitApp),
        _ => {}
    }
    for entry in entries {
        if entry.id == cmd_id {
            if let Some(tid) = &entry.thread_id {
                return Some(DesktopTrayEvent::OpenThread(tid.clone()));
            }
        }
        if !entry.children.is_empty() {
            if let Some(ev) = resolve_tray_command_event(&entry.children, cmd_id) {
                return Some(ev);
            }
        }
    }
    None
}

pub(super) struct SharedTrayMenuState
{
    pub(super) revision: u32,
    pub(super) snapshot: TrayMenuSnapshot,
}

#[derive(Clone)]
pub struct DesktopTrayHandle
{
    active: Arc<AtomicBool>,
    menu_state: Arc<Mutex<SharedTrayMenuState>>,
    #[cfg(target_os = "linux")]
    shutdown_tx: Option<tokio::sync::watch::Sender<bool>>,
    #[cfg(target_os = "linux")]
    update_tx: Option<tokio::sync::watch::Sender<u32>>,
    #[cfg(target_os = "windows")]
    hwnd_slot: Arc<AtomicIsize>,
}

impl Default for DesktopTrayHandle
{
    fn default() -> Self
    {
        Self {
            active: Arc::new(AtomicBool::new(false)),
            menu_state: Arc::new(Mutex::new(SharedTrayMenuState {
                revision: 1,
                snapshot: TrayMenuSnapshot::default(),
            })),
            #[cfg(target_os = "linux")]
            shutdown_tx: None,
            #[cfg(target_os = "linux")]
            update_tx: None,
            #[cfg(target_os = "windows")]
            hwnd_slot: Arc::new(AtomicIsize::new(0)),
        }
    }
}

impl DesktopTrayHandle
{
    pub fn is_active(&self) -> bool
    {
        self.active.load(Ordering::SeqCst)
    }

    pub fn update_menu(&self, snapshot: TrayMenuSnapshot)
    {
        let next_rev = {
            let Ok(mut st) = self.menu_state.lock() else {
                return;
            };
            if st.snapshot == snapshot {
                return;
            }
            st.snapshot = snapshot;
            st.revision = st.revision.wrapping_add(1).max(1);
            st.revision
        };
        #[cfg(target_os = "linux")]
        if let Some(tx) = &self.update_tx {
            let _ = tx.send(next_rev);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = next_rev;
    }

    pub fn shutdown(&self)
    {
        self.active.store(false, Ordering::SeqCst);
        #[cfg(target_os = "linux")]
        if let Some(tx) = &self.shutdown_tx {
            let _ = tx.send(true);
        }
        #[cfg(target_os = "windows")]
        windows_tray::post_shutdown_to_hwnd(&self.hwnd_slot);
    }
}

pub fn spawn_desktop_tray(initial_snapshot: TrayMenuSnapshot) -> (mpsc::Receiver<DesktopTrayEvent>, DesktopTrayHandle)
{
    let (ev_tx, ev_rx) = mpsc::channel::<DesktopTrayEvent>();
    let active = Arc::new(AtomicBool::new(false));
    let menu_state = Arc::new(Mutex::new(SharedTrayMenuState {
        revision: 1,
        snapshot: initial_snapshot,
    }));

    #[cfg(target_os = "linux")]
    {
        let has_display = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
        let has_dbus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some();
        if !has_display || !has_dbus {
            return (
                ev_rx,
                DesktopTrayHandle {
                    active,
                    menu_state,
                    shutdown_tx: None,
                    update_tx: None,
                },
            );
        }
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let (update_tx, update_rx) = tokio::sync::watch::channel(1u32);
        let active_bg = active.clone();
        let menu_bg = menu_state.clone();
        let _ = std::thread::Builder::new().name("akmux-desktop-tray".into()).spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
                return;
            };
            rt.block_on(async move {
                if let Err(err) = linux_sni::run_desktop_sni_tray(ev_tx, menu_bg, shutdown_rx, update_rx, active_bg.clone()).await {
                    eprintln!("akmux: system tray unavailable ({err})");
                }
                active_bg.store(false, Ordering::SeqCst);
            });
        });
        (
            ev_rx,
            DesktopTrayHandle {
                active,
                menu_state,
                shutdown_tx: Some(shutdown_tx),
                update_tx: Some(update_tx),
            },
        )
    }

    #[cfg(target_os = "windows")]
    {
        let hwnd_slot = Arc::new(AtomicIsize::new(0));
        let active_bg = active.clone();
        let menu_bg = menu_state.clone();
        let hwnd_bg = hwnd_slot.clone();
        let _ = std::thread::Builder::new().name("akmux-desktop-tray".into()).spawn(move || {
            windows_tray::run_windows_tray_loop(ev_tx, menu_bg, active_bg, hwnd_bg);
        });
        (ev_rx, DesktopTrayHandle { active, menu_state, hwnd_slot })
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = ev_tx;
        (ev_rx, DesktopTrayHandle { active, menu_state })
    }
}
