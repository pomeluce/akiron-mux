//! Ref-counted CEF 158 C-ABI handler implementations (`CefApp`, `CefClient`, `CefRenderHandler`,
//! `CefLifeSpanHandler`, `CefDisplayHandler`) for both Alloy-Style OSR tabs and Chrome-Style native windows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use cef_dll_sys::{cef_base_ref_counted_t, cef_browser_t};

use crate::loader::CefApi;
use crate::shm::ShmFrameWriter;

pub struct TabBrowserSlot
{
    pub tab_id: String,
    pub browser: *mut cef_browser_t,
    pub url: String,
    pub title: String,
    pub is_chrome_window: bool,
}

// CEF browser pointers are only dereferenced on the main CEF UI thread.
unsafe impl Send for TabBrowserSlot {}

pub struct SharedHostState
{
    pub api: Arc<CefApi>,
    pub shm: Mutex<Option<ShmFrameWriter>>,
    pub viewport_w: Mutex<u32>,
    pub viewport_h: Mutex<u32>,
    pub active_tab_id: Mutex<String>,
    pub tabs: Mutex<HashMap<String, TabBrowserSlot>>,
    pub open_chrome_windows: AtomicUsize,
    pub pending_popup_urls: Mutex<Vec<String>>,
    pub download_dir: Option<PathBuf>,
}

impl SharedHostState
{
    pub fn viewport(&self) -> (u32, u32)
    {
        let w = self.viewport_w.lock().map(|g| *g).unwrap_or(960).clamp(320, 2560);
        let h = self.viewport_h.lock().map(|g| *g).unwrap_or(760).clamp(240, 2160);
        (w, h)
    }

    pub fn device_scale_factor(&self) -> f32
    {
        let (w, h) = self.viewport();
        if w * 2 <= 2560 && h * 2 <= 2160 {
            2.0
        } else {
            1.0
        }
    }
}

unsafe fn add_ref_base(base: *mut cef_base_ref_counted_t)
{
    if let Some(b) = unsafe { base.as_ref() } {
        if let Some(f) = b.add_ref {
            unsafe { f(base) };
        }
    }
}

pub unsafe fn release_base(base: *mut cef_base_ref_counted_t)
{
    if let Some(b) = unsafe { base.as_ref() } {
        if let Some(f) = b.release {
            unsafe { f(base) };
        }
    }
}

macro_rules! impl_cef_refcount {
    ($wrapper:ty, $add_fn:ident, $rel_fn:ident, $one_fn:ident, $any_fn:ident) => {
        unsafe extern "C" fn $add_fn(self_: *mut cef_dll_sys::cef_base_ref_counted_t)
        {
            let obj = unsafe { &*(self_ as *mut $wrapper) };
            obj.ref_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }

        unsafe extern "C" fn $rel_fn(self_: *mut cef_dll_sys::cef_base_ref_counted_t) -> std::os::raw::c_int
        {
            let ptr = self_ as *mut $wrapper;
            let prev = unsafe { (*ptr).ref_count.fetch_sub(1, std::sync::atomic::Ordering::Release) };
            if prev == 1 {
                std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
                drop(unsafe { Box::from_raw(ptr) });
                1
            } else {
                0
            }
        }

        unsafe extern "C" fn $one_fn(self_: *mut cef_dll_sys::cef_base_ref_counted_t) -> std::os::raw::c_int
        {
            let obj = unsafe { &*(self_ as *mut $wrapper) };
            i32::from(obj.ref_count.load(std::sync::atomic::Ordering::Acquire) == 1)
        }

        unsafe extern "C" fn $any_fn(self_: *mut cef_dll_sys::cef_base_ref_counted_t) -> std::os::raw::c_int
        {
            let obj = unsafe { &*(self_ as *mut $wrapper) };
            i32::from(obj.ref_count.load(std::sync::atomic::Ordering::Acquire) >= 1)
        }
    };
}

mod app;
mod client;
mod display;
mod download;
mod life_span;
mod render;

pub use app::AkCefApp;
pub use client::AkClient;
