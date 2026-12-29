//! Native Windows System Tray (`Shell_NotifyIconW` + Win32 popup menu).
//!
//! Runs a dedicated hidden Win32 message-pump thread that:
//! - Registers the embedded AkironMux application icon (`akiron-mux.rc`, resource ID `1`) in the taskbar notification area.
//! - Re-adds the icon automatically if `explorer.exe` restarts (`TaskbarCreated`).
//! - Opens the main window on left-click / double-click and shows the localized ChatGPT-style
//!   recent-chats menu on right-click (`TrackPopupMenuEx`).
//! - Cleanly removes the tray icon (`NIM_DELETE`) and exits the pump thread on `DesktopTrayHandle::shutdown`.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenuEx, TranslateMessage, CW_USEDEFAULT, HICON, HMENU, IDI_APPLICATION, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WNDCLASSW,
};

use super::{build_tray_menu_model, resolve_tray_command_event, DesktopTrayEvent, SharedTrayMenuState, TrayMenuEntry};

const TRAY_ICON_ID: u32 = 1;
const APP_ICON_RESOURCE_ID: usize = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
pub(super) const WM_TRAY_SHUTDOWN: u32 = WM_APP + 2;

struct WinTrayContext
{
    ev_tx: mpsc::Sender<DesktopTrayEvent>,
    menu_state: Arc<Mutex<SharedTrayMenuState>>,
    taskbar_created_msg: u32,
    icon: HICON,
}

thread_local! {
    static WIN_TRAY_CTX: RefCell<Option<WinTrayContext>> = const { RefCell::new(None) };
}

fn to_wide_null(text: &str) -> Vec<u16>
{
    OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
}

fn build_notify_icon_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW
{
    // SAFETY: `NOTIFYICONDATAW` is a plain C-ABI struct where all-zero is a valid initial representation.
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = icon;

    let tip = to_wide_null("AkironMux");
    let max_copy = tip.len().min(nid.szTip.len().saturating_sub(1));
    nid.szTip[..max_copy].copy_from_slice(&tip[..max_copy]);
    nid
}

fn add_tray_icon(hwnd: HWND, icon: HICON) -> bool
{
    let nid = build_notify_icon_data(hwnd, icon);
    // SAFETY: `nid` is fully initialized with valid `cbSize` and `hwnd`.
    unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 }
}

fn remove_tray_icon(hwnd: HWND)
{
    let nid = build_notify_icon_data(hwnd, null_mut());
    // SAFETY: `nid` carries `hWnd` and `uID` identifying the registered icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe fn populate_popup_menu(hmenu: HMENU, entries: &[TrayMenuEntry])
{
    for entry in entries {
        if entry.is_separator {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
            continue;
        }
        // Escape `&` as `&&` so Win32 `AppendMenuW` renders ampersands literally instead of mnemonics.
        let escaped = entry.label.replace('&', "&&");
        let label_wide = to_wide_null(&escaped);
        if !entry.children.is_empty() {
            let submenu = CreatePopupMenu();
            if !submenu.is_null() {
                populate_popup_menu(submenu, &entry.children);
                let flags = MF_POPUP | if entry.enabled { 0 } else { MF_GRAYED };
                if AppendMenuW(hmenu, flags, submenu as usize, label_wide.as_ptr()) == 0 {
                    let _ = DestroyMenu(submenu);
                }
            }
        } else {
            let flags = MF_STRING | if entry.enabled { 0 } else { MF_GRAYED };
            let _ = AppendMenuW(hmenu, flags, entry.id as usize, label_wide.as_ptr());
        }
    }
}

fn show_context_menu(hwnd: HWND, ev_tx: &mpsc::Sender<DesktopTrayEvent>, menu_state: &Arc<Mutex<SharedTrayMenuState>>)
{
    let snapshot = menu_state.lock().map(|s| s.snapshot.clone()).unwrap_or_default();
    let entries = build_tray_menu_model(&snapshot);

    // SAFETY: Win32 popup menu creation, display, and cleanup on the owning window thread.
    let selected_cmd = unsafe {
        let hmenu = CreatePopupMenu();
        if hmenu.is_null() {
            return;
        }
        populate_popup_menu(hmenu, &entries);
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(hmenu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, hwnd, null());
        let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
        let _ = DestroyMenu(hmenu);
        cmd
    };

    if selected_cmd > 0 {
        if let Some(ev) = resolve_tray_command_event(&entries, selected_cmd) {
            let _ = ev_tx.send(ev);
        }
    }
}

unsafe extern "system" fn tray_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT
{
    if msg == WM_TRAY_SHUTDOWN {
        remove_tray_icon(hwnd);
        let _ = DestroyWindow(hwnd);
        return 0;
    }
    if msg == WM_DESTROY {
        remove_tray_icon(hwnd);
        PostQuitMessage(0);
        return 0;
    }

    if msg == WM_TRAY_CALLBACK {
        let mouse_msg = (lparam as u32) & 0xFFFF;
        // Clone handles before leaving the `RefCell` borrow because `TrackPopupMenuEx` runs a nested
        // Win32 message loop that can re-enter `tray_wnd_proc` (e.g. on `WM_TRAY_SHUTDOWN`).
        let ctx_handles = WIN_TRAY_CTX.with(|slot| slot.borrow().as_ref().map(|ctx| (ctx.ev_tx.clone(), ctx.menu_state.clone())));
        if let Some((ev_tx, menu_state)) = ctx_handles {
            match mouse_msg {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    let _ = ev_tx.send(DesktopTrayEvent::ShowWindow);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    show_context_menu(hwnd, &ev_tx, &menu_state);
                }
                _ => {}
            }
        }
        return 0;
    }

    let mut readd_icon = None;
    WIN_TRAY_CTX.with(|slot| {
        if let Some(ctx) = slot.borrow().as_ref() {
            if ctx.taskbar_created_msg != 0 && msg == ctx.taskbar_created_msg {
                readd_icon = Some(ctx.icon);
            }
        }
    });
    if let Some(icon) = readd_icon {
        let _ = add_tray_icon(hwnd, icon);
        return 0;
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub(super) fn post_shutdown_to_hwnd(hwnd_slot: &AtomicIsize)
{
    let raw = hwnd_slot.swap(0, Ordering::SeqCst);
    if raw != 0 {
        // SAFETY: `raw` is a live tray window handle owned by our tray thread until it processes `WM_TRAY_SHUTDOWN`.
        unsafe {
            let _ = PostMessageW(raw as HWND, WM_TRAY_SHUTDOWN, 0, 0);
        }
    }
}

pub(super) fn run_windows_tray_loop(ev_tx: mpsc::Sender<DesktopTrayEvent>, menu_state: Arc<Mutex<SharedTrayMenuState>>, active: Arc<AtomicBool>, hwnd_slot: Arc<AtomicIsize>)
{
    // SAFETY: Standard single-threaded Win32 hidden window registration and message loop.
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(null());
        let class_name = to_wide_null("AkironMuxTrayWindowClass");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        let _ = RegisterClassW(&wc);

        let window_title = to_wide_null("AkironMuxTray");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_title.as_ptr(),
            0,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            eprintln!("akmux: failed to create Windows tray message window");
            return;
        }

        let mut icon = LoadIconW(hinstance, APP_ICON_RESOURCE_ID as *const u16);
        if icon.is_null() {
            icon = LoadIconW(null_mut(), IDI_APPLICATION);
        }

        let taskbar_msg_name = to_wide_null("TaskbarCreated");
        let taskbar_created_msg = RegisterWindowMessageW(taskbar_msg_name.as_ptr());

        WIN_TRAY_CTX.with(|slot| {
            *slot.borrow_mut() = Some(WinTrayContext {
                ev_tx,
                menu_state,
                taskbar_created_msg,
                icon,
            });
        });

        hwnd_slot.store(hwnd as isize, Ordering::SeqCst);
        if add_tray_icon(hwnd, icon) {
            active.store(true, Ordering::SeqCst);
        } else {
            eprintln!("akmux: Shell_NotifyIconW(NIM_ADD) failed");
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        hwnd_slot.store(0, Ordering::SeqCst);
        active.store(false, Ordering::SeqCst);
        remove_tray_icon(hwnd);
        WIN_TRAY_CTX.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }
}
