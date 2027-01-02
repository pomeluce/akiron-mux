//! CEF browser/tab/window lifecycle, navigation, viewport, and zoom FFI operations.

use std::os::raw::c_int;
use std::sync::Arc;
use std::time::Duration;

use cef_dll_sys::{cef_browser_host_t, cef_browser_settings_t, cef_browser_t, cef_paint_element_type_t, cef_runtime_style_t, cef_window_info_t};

use crate::handlers::{release_base, AkClient, SharedHostState};
use crate::loader::{CefApi, OwnedCefString};

pub struct TabSummary
{
    pub tab_id: String,
    pub url: String,
    pub title: String,
    pub active: bool,
}

pub fn create_osr_tab(api: &Arc<CefApi>, state: &Arc<SharedHostState>, tab_id: &str, url: &str)
{
    let (w, h) = state.viewport();
    let mut win_info: cef_window_info_t = unsafe { std::mem::zeroed() };
    win_info.size = std::mem::size_of::<cef_window_info_t>();
    win_info.windowless_rendering_enabled = 1;
    win_info.runtime_style = cef_runtime_style_t::CEF_RUNTIME_STYLE_ALLOY;
    win_info.bounds.width = w as c_int;
    win_info.bounds.height = h as c_int;

    let mut bsettings: cef_browser_settings_t = unsafe { std::mem::zeroed() };
    bsettings.size = std::mem::size_of::<cef_browser_settings_t>();
    bsettings.windowless_frame_rate = 60;
    bsettings.background_color = 0xFFFFFFFF;

    let client = AkClient::into_raw(tab_id.to_owned(), false, state.clone());
    let cef_url = OwnedCefString::new(api, url);
    unsafe {
        // Passing NULL for request_context uses the shared global Chrome CefRequestContext
        // without transferring/double-releasing an extra refcount.
        (api.cef_browser_host_create_browser)(&win_info, client, cef_url.as_ptr(), &bsettings, std::ptr::null_mut(), std::ptr::null_mut());
    }
}

pub fn create_chrome_window(api: &Arc<CefApi>, state: &Arc<SharedHostState>, win_id: &str, url: &str)
{
    let mut win_info: cef_window_info_t = unsafe { std::mem::zeroed() };
    win_info.size = std::mem::size_of::<cef_window_info_t>();
    win_info.windowless_rendering_enabled = 0;
    win_info.runtime_style = cef_runtime_style_t::CEF_RUNTIME_STYLE_CHROME;
    win_info.bounds.width = 1160;
    win_info.bounds.height = 800;
    #[cfg(target_os = "windows")]
    {
        // WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS
        win_info.style = 0x00CF0000 | 0x10000000 | 0x02000000 | 0x04000000;
        win_info.bounds.x = i32::MIN; // CW_USEDEFAULT
        win_info.bounds.y = i32::MIN; // CW_USEDEFAULT
    }

    let mut bsettings: cef_browser_settings_t = unsafe { std::mem::zeroed() };
    bsettings.size = std::mem::size_of::<cef_browser_settings_t>();

    let client = AkClient::into_raw(win_id.to_owned(), true, state.clone());
    let cef_url = OwnedCefString::new(api, url);
    unsafe {
        // NULL request_context reuses the EXACT SAME live global CefRequestContext
        // (Profile + Extensions + Cookies + Passwords) shared with OSR sidebar tabs.
        (api.cef_browser_host_create_browser)(&win_info, client, cef_url.as_ptr(), &bsettings, std::ptr::null_mut(), std::ptr::null_mut());
    }
}

fn navigate_tab(api: &CefApi, state: &SharedHostState, tab_id: &str, url: &str)
{
    let Some(br) = get_tab_browser(state, Some(tab_id)) else {
        return;
    };
    unsafe {
        if let Some(get_main) = (*br).get_main_frame {
            let frame = get_main(br);
            if !frame.is_null() {
                if let Some(load_url) = (*frame).load_url {
                    let s = OwnedCefString::new(api, url);
                    load_url(frame, s.as_ptr());
                }
                release_base(&mut (*frame).base);
            }
        }
    }
}

pub fn navigate_active_or_tab(api: &CefApi, state: &SharedHostState, tab_id: Option<&str>, url: &str)
{
    let tid = tab_id
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| state.active_tab_id.lock().map(|g| g.clone()).unwrap_or_else(|_| "tab-1".into()));
    navigate_tab(api, state, &tid, url);
}

pub fn open_tab(api: &Arc<CefApi>, state: &Arc<SharedHostState>, tab_id: &str, url: &str)
{
    // If replacing an existing tab ID, close the previous browser cleanly before creating the new one (`L7`).
    if let Some(existing_br) = get_tab_browser(state, Some(tab_id)) {
        with_browser_host(existing_br, |host| unsafe {
            if let Some(close_fn) = (*host).close_browser {
                close_fn(host, 1);
            }
        });
    }
    let prev = state.active_tab_id.lock().map(|g| g.clone()).unwrap_or_default();
    if !prev.is_empty() && prev != tab_id {
        set_tab_hidden(state, &prev, true);
    }
    if let Ok(mut g) = state.active_tab_id.lock() {
        *g = tab_id.to_owned();
    }
    create_osr_tab(api, state, tab_id, url);
}

pub fn select_tab(state: &SharedHostState, tab_id: &str)
{
    let prev = state.active_tab_id.lock().map(|g| g.clone()).unwrap_or_default();
    if !prev.is_empty() && prev != tab_id {
        set_tab_hidden(state, &prev, true);
    }
    if let Ok(mut g) = state.active_tab_id.lock() {
        *g = tab_id.to_owned();
    }
    set_tab_hidden(state, tab_id, false);
}

pub fn close_tab(state: &SharedHostState, tab_id: &str, next_tab_id: Option<&str>)
{
    if let Some(br) = get_tab_browser(state, Some(tab_id)) {
        with_browser_host(br, |host| unsafe {
            if let Some(close_fn) = (*host).close_browser {
                close_fn(host, 1);
            }
        });
    }
    if let Some(next_id) = next_tab_id {
        if let Ok(mut g) = state.active_tab_id.lock() {
            *g = next_id.to_owned();
        }
        set_tab_hidden(state, next_id, false);
    }
}

pub fn go_back(state: &SharedHostState, tab_id: Option<&str>)
{
    if let Some(br) = get_tab_browser(state, tab_id) {
        unsafe {
            if let Some(f) = (*br).go_back {
                f(br);
            }
        }
    }
}

pub fn go_forward(state: &SharedHostState, tab_id: Option<&str>)
{
    if let Some(br) = get_tab_browser(state, tab_id) {
        unsafe {
            if let Some(f) = (*br).go_forward {
                f(br);
            }
        }
    }
}

pub fn reload(state: &SharedHostState, tab_id: Option<&str>)
{
    if let Some(br) = get_tab_browser(state, tab_id) {
        unsafe {
            if let Some(f) = (*br).reload {
                f(br);
            }
        }
    }
}

pub fn resize_viewport(state: &SharedHostState, width: u32, height: u32)
{
    if let Ok(mut g) = state.viewport_w.lock() {
        *g = width;
    }
    if let Ok(mut g) = state.viewport_h.lock() {
        *g = height;
    }
    let browsers: Vec<*mut cef_browser_t> = state
        .tabs
        .lock()
        .map(|m| m.values().filter(|s| !s.is_chrome_window && !s.browser.is_null()).map(|s| s.browser).collect())
        .unwrap_or_default();
    for br in browsers {
        with_browser_host(br, |host| unsafe {
            if let Some(was_resized) = (*host).was_resized {
                was_resized(host);
            }
        });
    }
}

pub fn set_zoom_factor(state: &SharedHostState, zoom_factor: f64)
{
    let zoom_level = zoom_factor.ln() / 1.2_f64.ln();
    with_active_browser_host(state, |host| unsafe {
        if let Some(set_z) = (*host).set_zoom_level {
            set_z(host, zoom_level);
        }
    });
}

pub fn list_osr_tabs(state: &SharedHostState) -> Vec<TabSummary>
{
    let active_id = state.active_tab_id.lock().map(|g| g.clone()).unwrap_or_default();
    state
        .tabs
        .lock()
        .map(|m| {
            m.values()
                .filter(|s| !s.is_chrome_window)
                .map(|s| TabSummary {
                    tab_id: s.tab_id.clone(),
                    url: s.url.clone(),
                    title: s.title.clone(),
                    active: s.tab_id == active_id,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn redirect_pending_popups(api: &CefApi, state: &SharedHostState)
{
    let popups: Vec<String> = state.pending_popup_urls.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
    for url in popups {
        let active_id = state.active_tab_id.lock().map(|g| g.clone()).unwrap_or_else(|_| "tab-1".into());
        navigate_tab(api, state, &active_id, &url);
    }
}

pub fn shutdown_all_browsers(api: &CefApi, state: &SharedHostState)
{
    let all_browsers: Vec<*mut cef_browser_t> = state
        .tabs
        .lock()
        .map(|m| m.values().filter(|s| !s.browser.is_null()).map(|s| s.browser).collect())
        .unwrap_or_default();
    for br in all_browsers {
        with_browser_host(br, |host| unsafe {
            if let Some(close_fn) = (*host).close_browser {
                close_fn(host, 1);
            }
        });
    }
    for _ in 0..10 {
        unsafe { (api.cef_do_message_loop_work)() };
        std::thread::sleep(Duration::from_millis(16));
    }
    if let Ok(mut tabs) = state.tabs.lock() {
        for (_, slot) in tabs.drain() {
            if !slot.browser.is_null() {
                unsafe { release_base(&mut (*slot.browser).base) };
            }
        }
    }
}

pub fn with_active_browser_host(state: &SharedHostState, f: impl FnOnce(*mut cef_browser_host_t))
{
    if let Some(br) = get_tab_browser(state, None) {
        with_browser_host(br, f);
    }
}

fn get_tab_browser(state: &SharedHostState, tab_id: Option<&str>) -> Option<*mut cef_browser_t>
{
    let tabs = state.tabs.lock().ok()?;
    let slot = match tab_id {
        Some(explicit) => tabs.get(explicit)?,
        None => {
            let active = state.active_tab_id.lock().ok().map(|g| g.clone())?;
            tabs.get(&active).or_else(|| tabs.values().find(|s| !s.is_chrome_window))?
        }
    };
    let br = slot.browser;
    (!br.is_null()).then_some(br)
}

fn with_browser_host(br: *mut cef_browser_t, f: impl FnOnce(*mut cef_browser_host_t))
{
    unsafe {
        if let Some(get_host) = (*br).get_host {
            let host = get_host(br);
            if !host.is_null() {
                f(host);
                release_base(&mut (*host).base);
            }
        }
    }
}

fn set_tab_hidden(state: &SharedHostState, tab_id: &str, hidden: bool)
{
    let Some(br) = get_tab_browser(state, Some(tab_id)) else {
        return;
    };
    with_browser_host(br, |host| unsafe {
        if let Some(was_hidden) = (*host).was_hidden {
            was_hidden(host, i32::from(hidden));
        }
        if !hidden {
            if let Some(was_resized) = (*host).was_resized {
                was_resized(host);
            }
            if let Some(invalidate) = (*host).invalidate {
                invalidate(host, cef_paint_element_type_t::PET_VIEW);
            }
        }
    });
}
