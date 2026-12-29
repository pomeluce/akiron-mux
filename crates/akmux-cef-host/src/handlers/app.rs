//! `CefApp` implementation — appends safe Chromium OSR/extension/proxy flags before startup.

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cef_dll_sys::{cef_app_t, cef_base_ref_counted_t, cef_command_line_t, cef_string_t};

use crate::loader::{CefApi, OwnedCefString};

#[repr(C)]
pub struct AkCefApp
{
    pub cef: cef_app_t,
    ref_count: AtomicUsize,
    api: Arc<CefApi>,
    proxy_url: Option<String>,
    extensions_csv: Option<String>,
    osr_mode: bool,
}

impl_cef_refcount!(AkCefApp, app_add_ref, app_release, app_has_one, app_has_any);

impl AkCefApp
{
    pub fn into_raw(api: Arc<CefApi>, proxy_url: Option<String>, extensions_csv: Option<String>, osr_mode: bool) -> *mut cef_app_t
    {
        let mut cef: cef_app_t = unsafe { std::mem::zeroed() };
        cef.base = cef_base_ref_counted_t {
            size: std::mem::size_of::<cef_app_t>(),
            add_ref: Some(app_add_ref),
            release: Some(app_release),
            has_one_ref: Some(app_has_one),
            has_at_least_one_ref: Some(app_has_any),
        };
        cef.on_before_command_line_processing = Some(app_on_before_command_line_processing);
        let boxed = Box::new(Self {
            cef,
            ref_count: AtomicUsize::new(1),
            api,
            proxy_url,
            extensions_csv,
            osr_mode,
        });
        Box::into_raw(boxed) as *mut cef_app_t
    }
}

unsafe extern "C" fn app_on_before_command_line_processing(self_: *mut cef_app_t, process_type: *const cef_string_t, command_line: *mut cef_command_line_t)
{
    if self_.is_null() || command_line.is_null() {
        return;
    }
    let app = unsafe { &*(self_ as *const AkCefApp) };
    // Only adjust switches for the main browser process (`process_type` is null/empty).
    if !process_type.is_null() && !app.api.cef_string_to_rust(process_type).is_empty() {
        return;
    }
    let cmd = unsafe { &*command_line };
    let append_switch = |name: &str| {
        if let Some(f) = cmd.append_switch {
            let s = OwnedCefString::new(&app.api, name);
            unsafe { f(command_line, s.as_ptr()) };
        }
    };
    let append_kv = |name: &str, val: &str| {
        if let Some(f) = cmd.append_switch_with_value {
            let k = OwnedCefString::new(&app.api, name);
            let v = OwnedCefString::new(&app.api, val);
            unsafe { f(command_line, k.as_ptr(), v.as_ptr()) };
        }
    };

    append_switch("no-first-run");
    append_switch("no-default-browser-check");
    append_switch("disable-dev-shm-usage");
    append_switch("disable-background-networking");
    append_switch("disable-sync");
    append_switch("disable-component-update");
    append_switch("disable-breakpad");
    append_switch("no-pings");
    append_kv("remote-allow-origins", "*");
    // In OSR mode, software compositing guarantees reliable BGRA OnPaint across Wayland/Niri/hybrid GPUs.
    if app.osr_mode && std::env::var("AKMUX_CEF_ENABLE_GPU").ok().as_deref() != Some("1") {
        append_switch("disable-gpu");
        append_switch("disable-gpu-compositing");
    }
    // On headless Linux / WSL without an active X11 or Wayland display, force Ozone headless platform
    // so `cef_initialize` succeeds without requiring a graphical display server.
    #[cfg(target_os = "linux")]
    if app.osr_mode && std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        append_kv("ozone-platform", "headless");
    }
    if let Some(proxy) = app.proxy_url.as_deref().filter(|s| !s.trim().is_empty()) {
        append_kv("proxy-server", proxy);
    }
    if let Some(exts) = app.extensions_csv.as_deref().filter(|s| !s.trim().is_empty()) {
        append_kv("load-extension", exts);
    }
}
