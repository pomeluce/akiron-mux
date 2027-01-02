//! `CefClient` implementation — bundles RenderHandler (OSR only) + LifeSpanHandler + DisplayHandler.

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cef_dll_sys::{cef_base_ref_counted_t, cef_client_t, cef_display_handler_t, cef_download_handler_t, cef_life_span_handler_t, cef_render_handler_t};

use super::display::AkDisplayHandler;
use super::download::AkDownloadHandler;
use super::life_span::AkLifeSpanHandler;
use super::render::AkRenderHandler;
use super::{add_ref_base, release_base, SharedHostState};

#[repr(C)]
pub struct AkClient
{
    pub cef: cef_client_t,
    ref_count: AtomicUsize,
    render_handler: *mut cef_render_handler_t,
    life_span_handler: *mut cef_life_span_handler_t,
    display_handler: *mut cef_display_handler_t,
    download_handler: *mut cef_download_handler_t,
}

impl Drop for AkClient
{
    fn drop(&mut self)
    {
        unsafe {
            if !self.render_handler.is_null() {
                release_base(&mut (*self.render_handler).base);
            }
            if !self.life_span_handler.is_null() {
                release_base(&mut (*self.life_span_handler).base);
            }
            if !self.display_handler.is_null() {
                release_base(&mut (*self.display_handler).base);
            }
            if !self.download_handler.is_null() {
                release_base(&mut (*self.download_handler).base);
            }
        }
    }
}

impl_cef_refcount!(AkClient, cl_add_ref, cl_release, cl_has_one, cl_has_any);

impl AkClient
{
    pub fn into_raw(tab_id: String, is_chrome_window: bool, state: Arc<SharedHostState>) -> *mut cef_client_t
    {
        let render_handler = if is_chrome_window {
            std::ptr::null_mut()
        } else {
            AkRenderHandler::new_raw(tab_id.clone(), state.clone())
        };
        let life_span_handler = AkLifeSpanHandler::new_raw(tab_id.clone(), is_chrome_window, state.clone());
        let display_handler = AkDisplayHandler::new_raw(tab_id, state.clone());
        let download_handler = if state.download_dir.is_some() {
            AkDownloadHandler::new_raw(state)
        } else {
            std::ptr::null_mut()
        };

        let mut cef: cef_client_t = unsafe { std::mem::zeroed() };
        cef.base = cef_base_ref_counted_t {
            size: std::mem::size_of::<cef_client_t>(),
            add_ref: Some(cl_add_ref),
            release: Some(cl_release),
            has_one_ref: Some(cl_has_one),
            has_at_least_one_ref: Some(cl_has_any),
        };
        cef.get_render_handler = Some(cl_get_render_handler);
        cef.get_life_span_handler = Some(cl_get_life_span_handler);
        cef.get_display_handler = Some(cl_get_display_handler);
        cef.get_download_handler = Some(cl_get_download_handler);

        Box::into_raw(Box::new(Self {
            cef,
            ref_count: AtomicUsize::new(1),
            render_handler,
            life_span_handler,
            display_handler,
            download_handler,
        })) as *mut cef_client_t
    }
}

unsafe extern "C" fn cl_get_render_handler(self_: *mut cef_client_t) -> *mut cef_render_handler_t
{
    if self_.is_null() {
        return std::ptr::null_mut();
    }
    let cl = unsafe { &*(self_ as *const AkClient) };
    if !cl.render_handler.is_null() {
        unsafe { add_ref_base(&mut (*cl.render_handler).base) };
    }
    cl.render_handler
}

unsafe extern "C" fn cl_get_life_span_handler(self_: *mut cef_client_t) -> *mut cef_life_span_handler_t
{
    if self_.is_null() {
        return std::ptr::null_mut();
    }
    let cl = unsafe { &*(self_ as *const AkClient) };
    if !cl.life_span_handler.is_null() {
        unsafe { add_ref_base(&mut (*cl.life_span_handler).base) };
    }
    cl.life_span_handler
}

unsafe extern "C" fn cl_get_display_handler(self_: *mut cef_client_t) -> *mut cef_display_handler_t
{
    if self_.is_null() {
        return std::ptr::null_mut();
    }
    let cl = unsafe { &*(self_ as *const AkClient) };
    if !cl.display_handler.is_null() {
        unsafe { add_ref_base(&mut (*cl.display_handler).base) };
    }
    cl.display_handler
}

unsafe extern "C" fn cl_get_download_handler(self_: *mut cef_client_t) -> *mut cef_download_handler_t
{
    if self_.is_null() {
        return std::ptr::null_mut();
    }
    let cl = unsafe { &*(self_ as *const AkClient) };
    if !cl.download_handler.is_null() {
        unsafe { add_ref_base(&mut (*cl.download_handler).base) };
    }
    cl.download_handler
}
