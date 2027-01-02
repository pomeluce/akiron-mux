//! `CefDownloadHandler` implementation — honors `--download-dir` (XDG / user download dir, `L7`).

use std::os::raw::c_int;
use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cef_dll_sys::{cef_base_ref_counted_t, cef_before_download_callback_t, cef_browser_t, cef_download_handler_t, cef_download_item_t, cef_string_t};

use super::SharedHostState;
use crate::loader::OwnedCefString;

#[repr(C)]
pub(super) struct AkDownloadHandler
{
    cef: cef_download_handler_t,
    ref_count: AtomicUsize,
    state: Arc<SharedHostState>,
}

impl_cef_refcount!(AkDownloadHandler, dl_add_ref, dl_release, dl_has_one, dl_has_any);

impl AkDownloadHandler
{
    pub(super) fn new_raw(state: Arc<SharedHostState>) -> *mut cef_download_handler_t
    {
        let mut cef: cef_download_handler_t = unsafe { std::mem::zeroed() };
        cef.base = cef_base_ref_counted_t {
            size: std::mem::size_of::<cef_download_handler_t>(),
            add_ref: Some(dl_add_ref),
            release: Some(dl_release),
            has_one_ref: Some(dl_has_one),
            has_at_least_one_ref: Some(dl_has_any),
        };
        cef.on_before_download = Some(dl_on_before_download);
        Box::into_raw(Box::new(Self {
            cef,
            ref_count: AtomicUsize::new(1),
            state,
        })) as *mut cef_download_handler_t
    }
}

unsafe extern "C" fn dl_on_before_download(
    self_: *mut cef_download_handler_t,
    _browser: *mut cef_browser_t,
    _download_item: *mut cef_download_item_t,
    suggested_name: *const cef_string_t,
    callback: *mut cef_before_download_callback_t,
) -> c_int
{
    if self_.is_null() || callback.is_null() {
        return 0;
    }
    let dl = unsafe { &*(self_ as *const AkDownloadHandler) };
    let Some(dir) = dl.state.download_dir.as_deref() else {
        return 0;
    };
    let raw_name = dl.state.api.cef_string_to_rust(suggested_name);
    let safe_name = Path::new(&raw_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && *n != "." && *n != "..")
        .unwrap_or("download.bin");
    let _ = std::fs::create_dir_all(dir);
    let full_path = dir.join(safe_name);
    let path_str = crate::loader::strip_windows_verbatim_prefix(&full_path.to_string_lossy());
    if let Some(cont) = unsafe { (*callback).cont } {
        let cef_path = OwnedCefString::new(&dl.state.api, &path_str);
        unsafe { cont(callback, cef_path.as_ptr(), 0) };
        return 1;
    }
    0
}
