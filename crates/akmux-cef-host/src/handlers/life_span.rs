//! `CefLifeSpanHandler` implementation — tracks OSR tabs & shared-Profile Chrome-Style windows.

use std::os::raw::c_int;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use cef_dll_sys::{
    cef_base_ref_counted_t, cef_browser_settings_t, cef_browser_t, cef_client_t, cef_dictionary_value_t, cef_frame_t, cef_life_span_handler_t, cef_popup_features_t, cef_string_t,
    cef_window_info_t, cef_window_open_disposition_t,
};

use super::{add_ref_base, release_base, SharedHostState, TabBrowserSlot};

#[repr(C)]
pub(super) struct AkLifeSpanHandler
{
    cef: cef_life_span_handler_t,
    ref_count: AtomicUsize,
    tab_id: String,
    is_chrome_window: bool,
    state: Arc<SharedHostState>,
}

impl_cef_refcount!(AkLifeSpanHandler, ls_add_ref, ls_release, ls_has_one, ls_has_any);

impl AkLifeSpanHandler
{
    pub(super) fn new_raw(tab_id: String, is_chrome_window: bool, state: Arc<SharedHostState>) -> *mut cef_life_span_handler_t
    {
        let mut cef: cef_life_span_handler_t = unsafe { std::mem::zeroed() };
        cef.base = cef_base_ref_counted_t {
            size: std::mem::size_of::<cef_life_span_handler_t>(),
            add_ref: Some(ls_add_ref),
            release: Some(ls_release),
            has_one_ref: Some(ls_has_one),
            has_at_least_one_ref: Some(ls_has_any),
        };
        cef.on_before_popup = Some(ls_on_before_popup);
        cef.on_after_created = Some(ls_on_after_created);
        cef.on_before_close = Some(ls_on_before_close);
        Box::into_raw(Box::new(Self {
            cef,
            ref_count: AtomicUsize::new(1),
            tab_id,
            is_chrome_window,
            state,
        })) as *mut cef_life_span_handler_t
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn ls_on_before_popup(
    self_: *mut cef_life_span_handler_t,
    _browser: *mut cef_browser_t,
    _frame: *mut cef_frame_t,
    _popup_id: c_int,
    target_url: *const cef_string_t,
    _target_frame_name: *const cef_string_t,
    _target_disposition: cef_window_open_disposition_t,
    _user_gesture: c_int,
    _popup_features: *const cef_popup_features_t,
    _window_info: *mut cef_window_info_t,
    _client: *mut *mut cef_client_t,
    _settings: *mut cef_browser_settings_t,
    _extra_info: *mut *mut cef_dictionary_value_t,
    _no_javascript_access: *mut c_int,
) -> c_int
{
    if self_.is_null() {
        return 0;
    }
    let ls = unsafe { &*(self_ as *const AkLifeSpanHandler) };
    // Native Chrome-Style windows allow native popups (OAuth / extension options).
    if ls.is_chrome_window {
        return 0;
    }
    // Alloy OSR sidebar tabs cancel native popup windows and redirect target_url internally.
    let url = ls.state.api.cef_string_to_rust(target_url);
    if !url.is_empty() {
        if let Ok(mut q) = ls.state.pending_popup_urls.lock() {
            q.push(url);
        }
    }
    1
}

unsafe extern "C" fn ls_on_after_created(self_: *mut cef_life_span_handler_t, browser: *mut cef_browser_t)
{
    if self_.is_null() || browser.is_null() {
        return;
    }
    let ls = unsafe { &*(self_ as *const AkLifeSpanHandler) };
    unsafe { add_ref_base(&mut (*browser).base) };
    if ls.is_chrome_window {
        ls.state.open_chrome_windows.fetch_add(1, Ordering::SeqCst);
    }
    if let Ok(mut tabs) = ls.state.tabs.lock() {
        let entry = tabs.entry(ls.tab_id.clone()).or_insert_with(|| TabBrowserSlot {
            tab_id: ls.tab_id.clone(),
            browser: std::ptr::null_mut(),
            url: String::new(),
            title: String::new(),
            is_chrome_window: ls.is_chrome_window,
        });
        if !entry.browser.is_null() {
            unsafe { release_base(&mut (*entry.browser).base) };
        }
        entry.browser = browser;
    }
}

unsafe extern "C" fn ls_on_before_close(self_: *mut cef_life_span_handler_t, _browser: *mut cef_browser_t)
{
    if self_.is_null() {
        return;
    }
    let ls = unsafe { &*(self_ as *const AkLifeSpanHandler) };
    if ls.is_chrome_window {
        let mut cur = ls.state.open_chrome_windows.load(Ordering::SeqCst);
        while cur > 0 {
            match ls.state.open_chrome_windows.compare_exchange_weak(cur, cur - 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
    }
    if let Ok(mut tabs) = ls.state.tabs.lock() {
        if let Some(removed) = tabs.remove(&ls.tab_id) {
            if !removed.browser.is_null() {
                unsafe { release_base(&mut (*removed.browser).base) };
            }
        }
    }
}
