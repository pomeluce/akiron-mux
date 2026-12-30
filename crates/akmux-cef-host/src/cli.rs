//! CLI argument definition and early process bootstrap helpers for `akmux-cef-host`.

use std::ffi::CString;
use std::net::TcpListener;
use std::os::raw::c_char;
#[cfg(unix)]
use std::os::raw::c_int;
use std::path::PathBuf;

use cef_dll_sys::cef_main_args_t;
use clap::Parser;

#[derive(Parser, Debug)]
#[command(name = "akmux-cef-host", about = "AkironMux standalone CEF 158 OSR & Chrome Runtime host")]
pub struct CliArgs
{
    #[arg(long)]
    pub cef_dir: PathBuf,
    #[arg(long)]
    pub profile_dir: PathBuf,
    #[arg(long)]
    pub shm_path: Option<PathBuf>,
    #[arg(long, default_value = "about:blank")]
    pub initial_url: String,
    #[arg(long, default_value_t = 960)]
    pub width: u32,
    #[arg(long, default_value_t = 760)]
    pub height: u32,
    #[arg(long)]
    pub proxy: Option<String>,
    #[arg(long)]
    pub extensions: Option<String>,
    /// Preferred download directory (honoring XDG_DOWNLOAD_DIR or user preference).
    #[arg(long)]
    pub download_dir: Option<PathBuf>,
    /// Standalone Chrome-Style native window mode (no OSR / no control socket).
    #[arg(long)]
    pub chrome_window_url: Option<String>,
}

pub fn find_cef_dir_early() -> Option<PathBuf>
{
    if let Ok(raw) = std::env::var("AKMUX_CEF_DIR") {
        let p = PathBuf::from(raw.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    let args: Vec<String> = std::env::args().collect();
    for pair in args.windows(2) {
        if pair[0] == "--cef-dir" {
            let p = PathBuf::from(&pair[1]);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    for arg in &args {
        if let Some(rest) = arg.strip_prefix("--cef-dir=") {
            let p = PathBuf::from(rest);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

pub fn build_main_args() -> (cef_main_args_t, Vec<CString>, Vec<*mut c_char>)
{
    #[cfg(unix)]
    {
        let cstrings: Vec<CString> = std::env::args().map(|a| CString::new(a).unwrap_or_else(|_| CString::new("").unwrap())).collect();
        let mut ptrs: Vec<*mut c_char> = cstrings.iter().map(|s| s.as_ptr() as *mut c_char).collect();
        let main_args = cef_main_args_t {
            argc: ptrs.len() as c_int,
            argv: ptrs.as_mut_ptr(),
        };
        (main_args, cstrings, ptrs)
    }
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(lpModuleName: *const u16) -> *mut std::os::raw::c_void;
        }
        let main_args = cef_main_args_t {
            instance: cef_dll_sys::HINSTANCE(unsafe { GetModuleHandleW(std::ptr::null()).cast() }),
        };
        (main_args, Vec::new(), Vec::new())
    }
}

pub fn allocate_free_loopback_port() -> u16
{
    TcpListener::bind(("127.0.0.1", 0)).ok().and_then(|l| l.local_addr().ok()).map(|a| a.port()).unwrap_or(0)
}
