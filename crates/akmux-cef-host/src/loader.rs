//! Cross-platform runtime loader for official CEF 158.0.7 C-ABI symbols (`libcef.so` / `.framework` / `libcef.dll`).
//!
//! Zero compile-time linkage against `libcef`: on Linux, `akmuxd` sets `LD_PRELOAD=<cef_dir>/Release/libcef.so`
//! so `ld-linux` allocates static TLS at process startup and we resolve symbols via `dlsym(RTLD_DEFAULT, ...)`,
//! falling back to `dlopen` when launched directly. Immediately performs the mandatory `cef_api_hash(15800, 0)` handshake.

#![allow(non_camel_case_types)]

#[cfg(unix)]
use std::ffi::CStr;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;

use cef_dll_sys::{
    cef_app_t, cef_browser_settings_t, cef_client_t, cef_dictionary_value_t, cef_main_args_t, cef_request_context_t, cef_settings_t, cef_string_t, cef_string_utf16_t,
    cef_string_utf8_t, cef_window_info_t, CEF_API_VERSION_15800,
};

type FnCefApiHash = unsafe extern "C" fn(version: c_int, entry: c_int) -> *const c_char;
type FnCefExecuteProcess = unsafe extern "C" fn(args: *const cef_main_args_t, app: *mut cef_app_t, sandbox_info: *mut c_void) -> c_int;
type FnCefInitialize = unsafe extern "C" fn(args: *const cef_main_args_t, settings: *const cef_settings_t, app: *mut cef_app_t, sandbox_info: *mut c_void) -> c_int;
type FnCefShutdown = unsafe extern "C" fn();
type FnCefDoMessageLoopWork = unsafe extern "C" fn();
type FnCefBrowserHostCreateBrowser = unsafe extern "C" fn(
    window_info: *const cef_window_info_t,
    client: *mut cef_client_t,
    url: *const cef_string_t,
    settings: *const cef_browser_settings_t,
    extra_info: *mut cef_dictionary_value_t,
    request_context: *mut cef_request_context_t,
) -> c_int;
type FnCefStringUtf8ToUtf16 = unsafe extern "C" fn(src: *const c_char, src_len: usize, output: *mut cef_string_utf16_t) -> c_int;
type FnCefStringUtf16ToUtf8 = unsafe extern "C" fn(src: *const u16, src_len: usize, output: *mut cef_string_utf8_t) -> c_int;
type FnCefStringUtf16Clear = unsafe extern "C" fn(s: *mut cef_string_utf16_t);
type FnCefStringUtf8Clear = unsafe extern "C" fn(s: *mut cef_string_utf8_t);

pub struct CefApi
{
    pub cef_api_hash: FnCefApiHash,
    pub cef_execute_process: FnCefExecuteProcess,
    pub cef_initialize: FnCefInitialize,
    pub cef_shutdown: FnCefShutdown,
    pub cef_do_message_loop_work: FnCefDoMessageLoopWork,
    pub cef_browser_host_create_browser: FnCefBrowserHostCreateBrowser,
    pub cef_string_utf8_to_utf16: FnCefStringUtf8ToUtf16,
    pub cef_string_utf16_to_utf8: FnCefStringUtf16ToUtf8,
    pub cef_string_utf16_clear: FnCefStringUtf16Clear,
    pub cef_string_utf8_clear: FnCefStringUtf8Clear,
}

// Function pointers into process-global libcef remain valid for process lifetime.
unsafe impl Send for CefApi {}
unsafe impl Sync for CefApi {}

impl CefApi
{
    pub fn load(cef_dir: &Path) -> Result<Self, String>
    {
        let resolver = LibHandle::open(cef_dir)?;
        unsafe {
            let api = Self {
                cef_api_hash: std::mem::transmute::<*mut c_void, FnCefApiHash>(resolver.sym("cef_api_hash")?),
                cef_execute_process: std::mem::transmute::<*mut c_void, FnCefExecuteProcess>(resolver.sym("cef_execute_process")?),
                cef_initialize: std::mem::transmute::<*mut c_void, FnCefInitialize>(resolver.sym("cef_initialize")?),
                cef_shutdown: std::mem::transmute::<*mut c_void, FnCefShutdown>(resolver.sym("cef_shutdown")?),
                cef_do_message_loop_work: std::mem::transmute::<*mut c_void, FnCefDoMessageLoopWork>(resolver.sym("cef_do_message_loop_work")?),
                cef_browser_host_create_browser: std::mem::transmute::<*mut c_void, FnCefBrowserHostCreateBrowser>(resolver.sym("cef_browser_host_create_browser")?),
                cef_string_utf8_to_utf16: std::mem::transmute::<*mut c_void, FnCefStringUtf8ToUtf16>(resolver.sym("cef_string_utf8_to_utf16")?),
                cef_string_utf16_to_utf8: std::mem::transmute::<*mut c_void, FnCefStringUtf16ToUtf8>(resolver.sym("cef_string_utf16_to_utf8")?),
                cef_string_utf16_clear: std::mem::transmute::<*mut c_void, FnCefStringUtf16Clear>(resolver.sym("cef_string_utf16_clear")?),
                cef_string_utf8_clear: std::mem::transmute::<*mut c_void, FnCefStringUtf8Clear>(resolver.sym("cef_string_utf8_clear")?),
            };

            // Mandatory CEF 133+ ABI handshake before ANY other CEF C-API call!
            let hash_ptr = (api.cef_api_hash)(CEF_API_VERSION_15800, 0);
            if hash_ptr.is_null() {
                return Err(format!("cef_api_hash({CEF_API_VERSION_15800}, 0) returned null — incompatible libcef version"));
            }
            Ok(api)
        }
    }

    pub fn make_cef_string(&self, s: &str) -> cef_string_t
    {
        unsafe {
            let mut out: cef_string_utf16_t = std::mem::zeroed();
            if !s.is_empty() {
                (self.cef_string_utf8_to_utf16)(s.as_ptr().cast::<c_char>(), s.len(), &mut out);
            }
            out
        }
    }

    pub fn clear_cef_string(&self, s: &mut cef_string_t)
    {
        unsafe {
            (self.cef_string_utf16_clear)(s);
        }
    }

    pub fn cef_string_to_rust(&self, s: *const cef_string_t) -> String
    {
        if s.is_null() {
            return String::new();
        }
        unsafe {
            let r = &*s;
            if r.str_.is_null() || r.length == 0 {
                return String::new();
            }
            let mut utf8: cef_string_utf8_t = std::mem::zeroed();
            let ok = (self.cef_string_utf16_to_utf8)(r.str_ as *const u16, r.length, &mut utf8);
            if ok == 0 || utf8.str_.is_null() {
                return String::new();
            }
            let slice = std::slice::from_raw_parts(utf8.str_.cast::<u8>(), utf8.length);
            let res = String::from_utf8_lossy(slice).into_owned();
            (self.cef_string_utf8_clear)(&mut utf8);
            res
        }
    }
}

/// RAII wrapper ensuring temporary `cef_string_t` buffers are always cleared.
pub struct OwnedCefString<'a>
{
    api: &'a CefApi,
    inner: cef_string_t,
}

impl<'a> OwnedCefString<'a>
{
    pub fn new(api: &'a CefApi, s: &str) -> Self
    {
        Self {
            api,
            inner: api.make_cef_string(s),
        }
    }

    pub fn as_ptr(&self) -> *const cef_string_t
    {
        &self.inner
    }
}

impl Drop for OwnedCefString<'_>
{
    fn drop(&mut self)
    {
        self.api.clear_cef_string(&mut self.inner);
    }
}

struct LibHandle
{
    raw: *mut c_void,
}

impl LibHandle
{
    #[cfg(target_os = "linux")]
    fn open(cef_dir: &Path) -> Result<Self, String>
    {
        unsafe {
            // If akmuxd preloaded libcef.so via LD_PRELOAD, RTLD_DEFAULT already exposes all symbols
            // with static TLS allocated cleanly by ld-linux at process startup.
            let probe = CString::new("cef_api_hash").unwrap();
            let existing = libc::dlsym(libc::RTLD_DEFAULT, probe.as_ptr());
            if !existing.is_null() {
                return Ok(Self { raw: libc::RTLD_DEFAULT });
            }

            let lib_path = cef_dir.join("Release").join("libcef.so");
            let cpath = CString::new(lib_path.to_string_lossy().as_bytes()).map_err(|_| "invalid libcef.so path")?;
            let handle = libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
            if handle.is_null() {
                let err_ptr = libc::dlerror();
                let msg = if err_ptr.is_null() {
                    "unknown dlopen error".to_owned()
                } else {
                    CStr::from_ptr(err_ptr).to_string_lossy().into_owned()
                };
                return Err(format!("failed to load {}: {msg}", lib_path.display()));
            }
            Ok(Self { raw: handle })
        }
    }

    #[cfg(target_os = "macos")]
    fn open(cef_dir: &Path) -> Result<Self, String>
    {
        unsafe {
            let lib_path = cef_dir.join("Release").join("Chromium Embedded Framework.framework").join("Chromium Embedded Framework");
            let cpath = CString::new(lib_path.to_string_lossy().as_bytes()).map_err(|_| "invalid CEF framework path")?;
            let handle = libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
            if handle.is_null() {
                let err_ptr = libc::dlerror();
                let msg = if err_ptr.is_null() {
                    "unknown dlopen error".to_owned()
                } else {
                    CStr::from_ptr(err_ptr).to_string_lossy().into_owned()
                };
                return Err(format!("failed to load {}: {msg}", lib_path.display()));
            }
            Ok(Self { raw: handle })
        }
    }

    #[cfg(target_os = "windows")]
    fn open(cef_dir: &Path) -> Result<Self, String>
    {
        use std::os::windows::ffi::OsStrExt;
        const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetDllDirectoryW(lpPathName: *const u16) -> c_int;
            fn LoadLibraryExW(lpLibFileName: *const u16, hFile: *mut c_void, dwFlags: u32) -> *mut c_void;
        }
        let clean_cef = strip_windows_verbatim_prefix(&cef_dir.to_string_lossy());
        let release_dir = Path::new(&clean_cef).join("Release");
        let dir_wide: Vec<u16> = release_dir.as_os_str().encode_wide().chain(Some(0)).collect();
        let dll_path = release_dir.join("libcef.dll");
        let dll_wide: Vec<u16> = dll_path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let _ = SetDllDirectoryW(dir_wide.as_ptr());
            let handle = LoadLibraryExW(dll_wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
            if handle.is_null() {
                let os_err = std::io::Error::last_os_error();
                return Err(format!("LoadLibraryExW failed for {}: {os_err}", dll_path.display()));
            }
            Ok(Self { raw: handle })
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    fn open(_cef_dir: &Path) -> Result<Self, String>
    {
        Err("unsupported platform for CEF runtime".into())
    }

    unsafe fn sym(&self, name: &str) -> Result<*mut c_void, String>
    {
        let cname = CString::new(name).map_err(|_| format!("invalid symbol name `{name}`"))?;
        #[cfg(unix)]
        {
            let ptr = unsafe { libc::dlsym(self.raw, cname.as_ptr()) };
            if ptr.is_null() {
                return Err(format!("missing CEF symbol `{name}`"));
            }
            Ok(ptr)
        }
        #[cfg(target_os = "windows")]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetProcAddress(hModule: *mut c_void, lpProcName: *const c_char) -> *mut c_void;
            }
            let ptr = unsafe { GetProcAddress(self.raw, cname.as_ptr()) };
            if ptr.is_null() {
                return Err(format!("missing CEF symbol `{name}`"));
            }
            Ok(ptr)
        }
    }
}

/// Strips Windows verbatim device prefixes (`\\?\C:\...` -> `C:\...`, `\\?\UNC\...` -> `\\...`)
/// so CEF / `LoadLibraryExW` receive standard Win32 paths.
pub(crate) fn strip_windows_verbatim_prefix(raw: &str) -> String
{
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\").or_else(|| raw.strip_prefix(r"\\?\unc\")) {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return rest.to_owned();
        }
    }
    raw.to_owned()
}
