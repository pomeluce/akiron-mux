//! `CefRenderHandler` implementation — Alloy-Style 60 FPS OSR -> raw BGRA8888 SHM writer.

use std::os::raw::{c_int, c_void};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cef_dll_sys::{cef_base_ref_counted_t, cef_browser_t, cef_paint_element_type_t, cef_rect_t, cef_render_handler_t, cef_screen_info_t};

use super::SharedHostState;

#[repr(C)]
pub(super) struct AkRenderHandler
{
    cef: cef_render_handler_t,
    ref_count: AtomicUsize,
    tab_id: String,
    state: Arc<SharedHostState>,
}

impl_cef_refcount!(AkRenderHandler, rh_add_ref, rh_release, rh_has_one, rh_has_any);

impl AkRenderHandler
{
    pub(super) fn new_raw(tab_id: String, state: Arc<SharedHostState>) -> *mut cef_render_handler_t
    {
        let mut cef: cef_render_handler_t = unsafe { std::mem::zeroed() };
        cef.base = cef_base_ref_counted_t {
            size: std::mem::size_of::<cef_render_handler_t>(),
            add_ref: Some(rh_add_ref),
            release: Some(rh_release),
            has_one_ref: Some(rh_has_one),
            has_at_least_one_ref: Some(rh_has_any),
        };
        cef.get_view_rect = Some(rh_get_view_rect);
        cef.get_screen_info = Some(rh_get_screen_info);
        cef.on_paint = Some(rh_on_paint);
        Box::into_raw(Box::new(Self {
            cef,
            ref_count: AtomicUsize::new(1),
            tab_id,
            state,
        })) as *mut cef_render_handler_t
    }
}

unsafe extern "C" fn rh_get_view_rect(self_: *mut cef_render_handler_t, _browser: *mut cef_browser_t, rect: *mut cef_rect_t)
{
    if self_.is_null() || rect.is_null() {
        return;
    }
    let rh = unsafe { &*(self_ as *const AkRenderHandler) };
    let (w, h) = rh.state.viewport();
    unsafe {
        (*rect).x = 0;
        (*rect).y = 0;
        (*rect).width = w as c_int;
        (*rect).height = h as c_int;
    }
}

unsafe extern "C" fn rh_get_screen_info(self_: *mut cef_render_handler_t, _browser: *mut cef_browser_t, screen_info: *mut cef_screen_info_t) -> c_int
{
    if self_.is_null() || screen_info.is_null() {
        return 0;
    }
    let rh = unsafe { &*(self_ as *const AkRenderHandler) };
    let (w, h) = rh.state.viewport();
    let dsf = rh.state.device_scale_factor();
    let rect = cef_rect_t {
        x: 0,
        y: 0,
        width: w as c_int,
        height: h as c_int,
    };
    unsafe {
        (*screen_info).size = std::mem::size_of::<cef_screen_info_t>();
        (*screen_info).device_scale_factor = dsf;
        (*screen_info).depth = 24;
        (*screen_info).depth_per_component = 8;
        (*screen_info).is_monochrome = 0;
        (*screen_info).rect = rect;
        (*screen_info).available_rect = rect;
    }
    1
}

unsafe extern "C" fn rh_on_paint(
    self_: *mut cef_render_handler_t,
    _browser: *mut cef_browser_t,
    type_: cef_paint_element_type_t,
    _dirty_rects_count: usize,
    _dirty_rects: *const cef_rect_t,
    buffer: *const c_void,
    width: c_int,
    height: c_int,
)
{
    if self_.is_null() || buffer.is_null() || width <= 0 || height <= 0 {
        return;
    }
    if type_ != cef_paint_element_type_t::PET_VIEW {
        return;
    }
    let rh = unsafe { &*(self_ as *const AkRenderHandler) };
    let is_active = rh.state.active_tab_id.lock().is_ok_and(|g| *g == rh.tab_id);
    if !is_active {
        return;
    }
    let byte_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    let pixels = unsafe { std::slice::from_raw_parts(buffer as *const u8, byte_len) };
    if let Ok(mut guard) = rh.state.shm.lock() {
        if let Some(writer) = guard.as_mut() {
            let _ = writer.write_bgra_frame(width as u32, height as u32, pixels);
        }
    }
}
