//! Custom client-side window chrome, native caption controls, translucent sidebar tint,
//! and window bounds persistence helpers (`#2`, `#6`, `#7`).

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;

use crate::preferences::{DesktopPreferences, SavedWindowBounds, WindowCloseAction, WindowTitlebarStyle, WindowsBackdropMaterial};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

/// Top-left inset reserved for macOS native traffic light buttons.
pub(in crate::ui) const MACOS_TRAFFIC_LIGHT_INSET_PX: f32 = 76.0;

/// Returns `true` when AkironMux should render integrated top-right Min/Max/Close controls.
/// - Windows: always enabled (native Win32 client-side titlebar)
/// - macOS: always disabled (uses native top-left traffic lights)
/// - Linux: controlled by `WindowTitlebarStyle` preference (defaults to `Native` / SSD)
pub(in crate::ui) fn uses_custom_window_controls(style: WindowTitlebarStyle) -> bool
{
    if cfg!(target_os = "windows") {
        true
    } else if cfg!(target_os = "macos") {
        false
    } else {
        style == WindowTitlebarStyle::Custom
    }
}

/// Resolves the GPUI `WindowBackgroundAppearance` for the current platform and material (`#30`).
/// - Windows: maps `Mica` → `MicaBackdrop`, `MicaAlt` → `MicaAltBackdrop`, `Acrylic` → `Blurred`
/// - macOS / Linux: uses `Blurred` when translucent, `Opaque` when disabled
pub(in crate::ui) fn resolve_window_background_appearance(translucent: bool, material: WindowsBackdropMaterial) -> WindowBackgroundAppearance
{
    if !translucent {
        return WindowBackgroundAppearance::Opaque;
    }
    if cfg!(target_os = "windows") {
        match material {
            WindowsBackdropMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
            WindowsBackdropMaterial::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
            WindowsBackdropMaterial::Acrylic => WindowBackgroundAppearance::Blurred,
        }
    } else {
        WindowBackgroundAppearance::Blurred
    }
}

/// Computes the left sidebar backdrop fill (`#30`).
/// - Windows Mica / Mica Alt: native DWM Mica already supplies rich desktop-wallpaper glass tint,
///   so only a whisper of theme tint (`0x08` dark / `0x10` light) is overlaid.
/// - Windows Acrylic: crisp frosted tint (`0x22` dark / `0x2C` light) over real-time Acrylic blur.
/// - macOS / Linux: frosted tint (`0x5E` dark / `0x72` light) over vibrancy/compositor blur.
pub(in crate::ui) fn translucent_sidebar_bg(p: NeutralPalette, translucent: bool, material: WindowsBackdropMaterial) -> Rgba
{
    if translucent {
        let alpha = if cfg!(target_os = "windows") {
            match material {
                WindowsBackdropMaterial::Mica | WindowsBackdropMaterial::MicaAlt => {
                    if p.is_dark {
                        0x08
                    } else {
                        0x10
                    }
                }
                WindowsBackdropMaterial::Acrylic => {
                    if p.is_dark {
                        0x22
                    } else {
                        0x2C
                    }
                }
            }
        } else if p.is_dark {
            0x5E
        } else {
            0x72
        };
        rgba((p.sidebar_bg << 8) | alpha)
    } else {
        rgb(p.sidebar_bg)
    }
}

/// Synchronizes Windows native DWM backdrop material (`Mica` / `MicaAlt` / `Acrylic`),
/// `DwmExtendFrameIntoClientArea` glass sheet margins, and `DWMWA_USE_IMMERSIVE_DARK_MODE`
/// with the active AkironMux theme and translucent-sidebar setting (`#30`).
#[cfg(target_os = "windows")]
pub(in crate::ui) fn sync_windows_native_backdrop(window: &Window, translucent: bool, material: WindowsBackdropMaterial, is_dark: bool)
{
    use std::ffi::c_void;
    use std::mem::size_of;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    use windows_sys::Win32::UI::Controls::MARGINS;

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as HWND;

    let dark_mode: i32 = if is_dark { 1 } else { 0 };
    let margins = if translucent {
        MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        }
    } else {
        MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 1,
            cyBottomHeight: 0,
        }
    };
    let backdrop = if translucent {
        match material {
            WindowsBackdropMaterial::Mica => DWMSBT_MAINWINDOW,
            WindowsBackdropMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
            WindowsBackdropMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW,
        }
    } else {
        DWMSBT_AUTO
    };

    // SAFETY: `hwnd` is a live top-level Win32 window owned by this GPUI thread; all DWM pointers match `size_of`.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_mode as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        );
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, (&backdrop as *const i32).cast::<c_void>(), size_of::<i32>() as u32);
    }
}

#[cfg(not(target_os = "windows"))]
pub(in crate::ui) fn sync_windows_native_backdrop(_window: &Window, _translucent: bool, _material: WindowsBackdropMaterial, _is_dark: bool) {}

/// Hides the live native window in-place on Windows (`SW_HIDE`) so tray restore is instantaneous
/// and preserves 100% of app state with zero reload (`#27`). Returns `false` on non-Windows.
#[cfg(target_os = "windows")]
pub(in crate::ui) fn hide_window_to_tray(window: &Window) -> bool
{
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = win32.hwnd.get() as HWND;
    // SAFETY: `hwnd` is a live top-level Win32 window owned by this GPUI thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    true
}

#[cfg(not(target_os = "windows"))]
pub(in crate::ui) fn hide_window_to_tray(_window: &Window) -> bool
{
    false
}

/// Restores a previously hidden/minimized Windows native window and brings it to the foreground (`#27`).
#[cfg(target_os = "windows")]
pub(in crate::ui) fn restore_hidden_window(window: &Window)
{
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as HWND;
    // SAFETY: `hwnd` is a live top-level Win32 window owned by this GPUI thread.
    unsafe {
        let cmd = if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW };
        let _ = ShowWindow(hwnd, cmd);
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(target_os = "windows"))]
pub(in crate::ui) fn restore_hidden_window(_window: &Window) {}

/// Captures current window geometry & maximized state for persistence across restarts (`#2`).
pub(in crate::ui) fn capture_window_bounds(window: &Window) -> SavedWindowBounds
{
    let wb = window.window_bounds();
    let b = wb.get_bounds();
    let maximized = matches!(wb, WindowBounds::Maximized(_) | WindowBounds::Fullscreen(_)) || window.is_maximized();
    SavedWindowBounds {
        x: f32::from(b.origin.x).round() as i32,
        y: f32::from(b.origin.y).round() as i32,
        width: (f32::from(b.size.width).round() as u32).clamp(900, 7680),
        height: (f32::from(b.size.height).round() as u32).clamp(620, 4320),
        maximized,
    }
}

/// Persists `SavedWindowBounds` to the default `DesktopPreferences` file without clobbering other fields.
pub(in crate::ui) fn persist_window_bounds(saved: SavedWindowBounds)
{
    let path = DesktopPreferences::default_path();
    let mut prefs = DesktopPreferences::load_from(&path);
    if prefs.window_bounds == Some(saved) {
        return;
    }
    prefs.window_bounds = Some(saved);
    let _ = prefs.save_to(&path);
}

/// Restores `WindowBounds` from persisted preferences, falling back to centered `1280×820` if absent or off-screen.
pub(in crate::ui) fn restore_window_bounds(saved: Option<SavedWindowBounds>, cx: &App) -> WindowBounds
{
    let Some(s) = saved else {
        return WindowBounds::centered(None, size(px(1280.), px(820.)), cx);
    };
    if s.width < 900 || s.width > 7680 || s.height < 620 || s.height > 4320 {
        return WindowBounds::centered(None, size(px(1280.), px(820.)), cx);
    }
    let sz = size(px(s.width as f32), px(s.height as f32));
    let candidate = Bounds::new(point(px(s.x as f32), px(s.y as f32)), sz);
    let visible_on_display = cx.displays().into_iter().any(|d| {
        let db = d.bounds();
        let cx_pt = f32::from(candidate.origin.x) + f32::from(candidate.size.width) * 0.5;
        let cy_pt = f32::from(candidate.origin.y) + 24.0;
        let dx0 = f32::from(db.origin.x);
        let dy0 = f32::from(db.origin.y);
        let dx1 = dx0 + f32::from(db.size.width);
        let dy1 = dy0 + f32::from(db.size.height);
        cx_pt >= dx0 && cx_pt <= dx1 && cy_pt >= dy0 && cy_pt <= dy1
    });
    let final_bounds = if visible_on_display { candidate } else { Bounds::centered(None, sz, cx) };
    if s.maximized {
        WindowBounds::Maximized(final_bounds)
    } else {
        WindowBounds::Windowed(final_bounds)
    }
}

/// Flexible draggable spacer inside custom client-side titlebars.
/// On Windows, `WindowControlArea::Drag` maps to native `HTCAPTION` (drag, double-click maximize, Aero Snap).
/// On Linux, adds `start_window_move()` and double-click `zoom_window()` fallback.
pub(in crate::ui) fn window_drag_spacer(id: &'static str) -> Stateful<Div>
{
    let el = div().id(id).flex_1().h_full().min_w(px(24.)).window_control_area(WindowControlArea::Drag);
    #[cfg(not(target_os = "windows"))]
    let el = el.on_mouse_down(MouseButton::Left, |ev, window, _| {
        if ev.click_count >= 2 {
            window.zoom_window();
        } else {
            window.start_window_move();
        }
    });
    el
}

/// Renders native-style Minimize / Maximize-Restore / Close caption buttons flush to the top-right edge (`#7`).
/// Uses GPUI `WindowControlArea::Min / Max / Close` so Windows gets native Win11 Snap Layouts & `WM_CLOSE`.
pub(in crate::ui) fn render_window_controls(is_maximized: bool, p: NeutralPalette, cx: &mut Context<AkironMuxApp>) -> impl IntoElement
{
    let close_hover_bg = rgb(0xE81123);
    let close_hover_fg = rgb(0xFFFFFF);

    let min_btn = div()
        .id("win-ctrl-min")
        .w(px(42.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(WindowControlArea::Min)
        .hover(|s| s.bg(rgb(p.hover_bg)))
        .child(lucide(IconName::Minus, 13., p.text_secondary));
    #[cfg(not(target_os = "windows"))]
    let min_btn = min_btn.on_click(|_, window, _| window.minimize_window());

    let max_icon = if is_maximized { IconName::Copy } else { IconName::Square };
    let max_btn = div()
        .id("win-ctrl-max")
        .w(px(42.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(WindowControlArea::Max)
        .hover(|s| s.bg(rgb(p.hover_bg)))
        .child(lucide(max_icon, 11.5, p.text_secondary));
    #[cfg(not(target_os = "windows"))]
    let max_btn = max_btn.on_click(|_, window, _| window.zoom_window());

    let close_btn = div()
        .id("win-ctrl-close")
        .w(px(44.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(WindowControlArea::Close)
        .text_color(rgb(p.text_secondary))
        .hover(move |s| s.bg(close_hover_bg).text_color(close_hover_fg))
        .child(Icon::new(IconName::X).size(px(13.5)).flex_shrink_0());
    #[cfg(not(target_os = "windows"))]
    let close_btn = close_btn.on_click(cx.listener(|this, _, window, cx| {
        let saved = capture_window_bounds(window);
        this.state.update_preferences(|pr| pr.window_bounds = Some(saved));
        let should_quit = this.state.preferences.window_close_action == WindowCloseAction::QuitApp || !this.tray_handle.is_active();
        if !should_quit {
            this.preserve_session_into_slot(cx);
        }
        window.remove_window();
        if should_quit {
            cx.quit();
        }
    }));
    #[cfg(target_os = "windows")]
    let _ = (cx, WindowCloseAction::QuitApp);

    div()
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .child(div().w(px(1.)).h(px(16.)).mr_1().bg(rgb(p.border)))
        .child(min_btn)
        .child(max_btn)
        .child(close_btn)
}
