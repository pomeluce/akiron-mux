//! `CefDisplayHandler` implementation — tracks live page title & URL per tab.

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cef_dll_sys::{cef_base_ref_counted_t, cef_browser_t, cef_display_handler_t, cef_frame_t, cef_string_t};

use super::SharedHostState;

#[repr(C)]
pub(super) struct AkDisplayHandler
{
    cef: cef_display_handler_t,
    ref_count: AtomicUsize,
    tab_id: String,
    state: Arc<SharedHostState>,
}

impl_cef_refcount!(AkDisplayHandler, dh_add_ref, dh_release, dh_has_one, dh_has_any);

impl AkDisplayHandler
{
    pub(super) fn new_raw(tab_id: String, state: Arc<SharedHostState>) -> *mut cef_display_handler_t
    {
        let mut cef: cef_display_handler_t = unsafe { std::mem::zeroed() };
        cef.base = cef_base_ref_counted_t {
            size: std::mem::size_of::<cef_display_handler_t>(),
            add_ref: Some(dh_add_ref),
            release: Some(dh_release),
            has_one_ref: Some(dh_has_one),
            has_at_least_one_ref: Some(dh_has_any),
        };
        cef.on_address_change = Some(dh_on_address_change);
        cef.on_title_change = Some(dh_on_title_change);
        Box::into_raw(Box::new(Self {
            cef,
            ref_count: AtomicUsize::new(1),
            tab_id,
            state,
        })) as *mut cef_display_handler_t
    }
}

unsafe extern "C" fn dh_on_address_change(self_: *mut cef_display_handler_t, _browser: *mut cef_browser_t, frame: *mut cef_frame_t, url: *const cef_string_t)
{
    if self_.is_null() {
        return;
    }
    if !frame.is_null() {
        if let Some(is_main) = unsafe { (*frame).is_main } {
            if unsafe { is_main(frame) } == 0 {
                return;
            }
        }
    }
    let dh = unsafe { &*(self_ as *const AkDisplayHandler) };
    let url_s = dh.state.api.cef_string_to_rust(url);
    if let Ok(mut tabs) = dh.state.tabs.lock() {
        if let Some(slot) = tabs.get_mut(&dh.tab_id) {
            slot.url = url_s;
        }
    }
}

unsafe extern "C" fn dh_on_title_change(self_: *mut cef_display_handler_t, _browser: *mut cef_browser_t, title: *const cef_string_t)
{
    if self_.is_null() {
        return;
    }
    let dh = unsafe { &*(self_ as *const AkDisplayHandler) };
    let title_s = dh.state.api.cef_string_to_rust(title);
    if let Ok(mut tabs) = dh.state.tabs.lock() {
        if let Some(slot) = tabs.get_mut(&dh.tab_id) {
            slot.title = title_s;
        }
    }
}
