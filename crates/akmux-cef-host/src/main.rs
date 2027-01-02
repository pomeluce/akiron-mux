#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Standalone Out-of-Process CEF 158.0.7 Host Binary (`akmux-cef-host`).
//!
//! Architecture (`docs/cef-browser-design.md`):
//! - Runs CEF Chrome Bootstrap (`CefRequestContext` = full Chrome Profile + extensions + passwords)
//! - Creates Alloy-Style OSR tabs (`CEF_RUNTIME_STYLE_ALLOY`, 60 FPS raw BGRA8888 -> SHM ring)
//!   for zero-JPEG embedding inside GPUI's Right Sidebar
//! - Creates Chrome-Style native windows (`CEF_RUNTIME_STYLE_CHROME`) on the EXACT SAME live
//!   `CefRequestContext` for `chrome://extensions`, `chrome://password-manager/passwords`, and Web Store
//! - Exposes a loopback JSON-lines control socket (`ctrl_port`) AND Chromium CDP (`cdp_port`).

mod cli;
mod control;
mod handlers;
mod input;
mod loader;
mod session;
mod shm;

use std::collections::HashMap;
use std::io::Write;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cef_dll_sys::{cef_log_severity_t, cef_main_args_t, cef_settings_t};
use clap::Parser;

use crate::cli::CliArgs;
use crate::control::ControlServer;
use crate::handlers::{AkCefApp, SharedHostState};
use crate::loader::CefApi;
use crate::shm::ShmFrameWriter;

fn main()
{
    // 1. Subprocess & early CEF load BEFORE strict CLI parsing (CEF spawns renderer/GPU/utility
    //    subprocesses using this same binary with Chromium's internal `--type=...` flags).
    let Some(cef_dir) = cli::find_cef_dir_early() else {
        eprintln!("akmux-cef-host: missing --cef-dir or AKMUX_CEF_DIR");
        std::process::exit(2);
    };
    if std::env::var_os("AKMUX_CEF_DIR").is_none() {
        std::env::set_var("AKMUX_CEF_DIR", &cef_dir);
    }
    let api = match CefApi::load(&cef_dir) {
        Ok(api) => Arc::new(api),
        Err(err) => {
            eprintln!("akmux-cef-host: failed to load CEF 158 runtime: {err}");
            std::process::exit(3);
        }
    };

    let (main_args, _cstrings, _argv_ptrs) = cli::build_main_args();

    // If Chromium spawned this binary as a helper subprocess (`--type=...`), execute and exit immediately.
    let is_subprocess = std::env::args().any(|a| a.starts_with("--type="));
    if is_subprocess {
        let sub_app = AkCefApp::into_raw(api.clone(), None, None, true);
        let code = unsafe { (api.cef_execute_process)(&main_args, sub_app, std::ptr::null_mut()) };
        std::process::exit(code.max(0));
    }

    let args = CliArgs::parse();
    let osr_mode = args.chrome_window_url.is_none();
    let app_ptr = AkCefApp::into_raw(api.clone(), args.proxy.clone(), args.extensions.clone(), osr_mode);

    // Give CEF a chance to handle any internal subprocess exit code.
    let early_exit = unsafe { (api.cef_execute_process)(&main_args, app_ptr, std::ptr::null_mut()) };
    if early_exit >= 0 {
        std::process::exit(early_exit);
    }

    if let Err(err) = std::fs::create_dir_all(&args.profile_dir) {
        eprintln!("akmux-cef-host: cannot create profile dir {}: {err}", args.profile_dir.display());
        std::process::exit(4);
    }

    let cdp_port = if osr_mode { cli::allocate_free_loopback_port() } else { 0 };
    if !initialize_cef(&api, &main_args, &args, osr_mode, cdp_port) {
        eprintln!("akmux-cef-host: cef_initialize failed");
        std::process::exit(5);
    }

    let shm_writer = if let Some(shm_p) = &args.shm_path {
        match ShmFrameWriter::create(shm_p) {
            Ok(w) => Some(w),
            Err(err) => {
                eprintln!("akmux-cef-host: failed to create SHM ring {}: {err}", shm_p.display());
                unsafe { (api.cef_shutdown)() };
                std::process::exit(6);
            }
        }
    } else {
        None
    };

    let state = Arc::new(SharedHostState {
        api: api.clone(),
        shm: Mutex::new(shm_writer),
        viewport_w: Mutex::new(args.width.clamp(320, 2560)),
        viewport_h: Mutex::new(args.height.clamp(240, 2160)),
        active_tab_id: Mutex::new("tab-1".to_owned()),
        tabs: Mutex::new(HashMap::new()),
        open_chrome_windows: AtomicUsize::new(0),
        pending_popup_urls: Mutex::new(Vec::new()),
        download_dir: args.download_dir.clone(),
    });

    if let Some(chrome_url) = args.chrome_window_url.as_deref() {
        run_chrome_window_mode(&api, &state, chrome_url);
        return;
    }

    run_osr_host_mode(&api, &state, &args, cdp_port);
}

fn initialize_cef(api: &Arc<CefApi>, main_args: &cef_main_args_t, args: &CliArgs, osr_mode: bool, cdp_port: u16) -> bool
{
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("akmux-cef-host"));
    let resources_dir = args.cef_dir.join("Resources");
    let locales_dir = resources_dir.join("locales");
    let clean_cef_path = |p: &Path| crate::loader::strip_windows_verbatim_prefix(&p.to_string_lossy());

    let mut settings: cef_settings_t = unsafe { std::mem::zeroed() };
    settings.size = std::mem::size_of::<cef_settings_t>();
    settings.no_sandbox = 1;
    settings.windowless_rendering_enabled = i32::from(osr_mode);
    settings.multi_threaded_message_loop = 0;
    settings.external_message_pump = 0;
    settings.persist_session_cookies = 1;
    settings.remote_debugging_port = cdp_port as c_int;
    settings.log_severity = cef_log_severity_t::LOGSEVERITY_WARNING;
    settings.background_color = 0xFFFFFFFF;
    settings.browser_subprocess_path = api.make_cef_string(&clean_cef_path(&exe_path));
    settings.cache_path = api.make_cef_string(&clean_cef_path(&args.profile_dir));
    settings.root_cache_path = api.make_cef_string(&clean_cef_path(&args.profile_dir));
    settings.resources_dir_path = api.make_cef_string(&clean_cef_path(&resources_dir));
    settings.locales_dir_path = api.make_cef_string(&clean_cef_path(&locales_dir));
    #[cfg(target_os = "macos")]
    {
        let fw = args.cef_dir.join("Release").join("Chromium Embedded Framework.framework");
        settings.framework_dir_path = api.make_cef_string(&fw.to_string_lossy());
    }

    let app_init = AkCefApp::into_raw(api.clone(), args.proxy.clone(), args.extensions.clone(), osr_mode);
    let init_ok = unsafe { (api.cef_initialize)(main_args, &settings, app_init, std::ptr::null_mut()) };

    api.clear_cef_string(&mut settings.browser_subprocess_path);
    api.clear_cef_string(&mut settings.cache_path);
    api.clear_cef_string(&mut settings.root_cache_path);
    api.clear_cef_string(&mut settings.resources_dir_path);
    api.clear_cef_string(&mut settings.locales_dir_path);
    #[cfg(target_os = "macos")]
    api.clear_cef_string(&mut settings.framework_dir_path);

    init_ok != 0
}

fn run_chrome_window_mode(api: &Arc<CefApi>, state: &Arc<SharedHostState>, chrome_url: &str)
{
    session::create_chrome_window(api, state, "chrome-win-1", chrome_url);
    let started = std::time::Instant::now();
    let mut saw_window = false;
    loop {
        unsafe { (api.cef_do_message_loop_work)() };
        let open = state.open_chrome_windows.load(Ordering::SeqCst);
        if open > 0 {
            saw_window = true;
        } else if saw_window || started.elapsed() > Duration::from_secs(10) {
            break;
        }
        // Windows system timer ticks at 15.625ms, so sleeping 16ms rounds up to ~31ms (32Hz).
        std::thread::sleep(Duration::from_millis(if cfg!(target_os = "windows") { 8 } else { 16 }));
    }
    for _ in 0..5 {
        unsafe { (api.cef_do_message_loop_work)() };
        std::thread::sleep(Duration::from_millis(16));
    }
    unsafe { (api.cef_shutdown)() };
}

fn run_osr_host_mode(api: &Arc<CefApi>, state: &Arc<SharedHostState>, args: &CliArgs, cdp_port: u16)
{
    let shutdown_flag = Arc::new(AtomicBool::new(false));
    let server = match ControlServer::bind(shutdown_flag.clone()) {
        Ok(server) => server,
        Err(err) => {
            eprintln!("akmux-cef-host: cannot bind loopback control socket: {err}");
            unsafe { (api.cef_shutdown)() };
            std::process::exit(7);
        }
    };

    session::create_osr_tab(api, state, "tab-1", &args.initial_url);

    let shm_str = args.shm_path.as_deref().map(Path::to_string_lossy).unwrap_or_default();
    println!("AKMUX_CEF_READY ctrl_port={} cdp_port={cdp_port} shm_path={shm_str}", server.port);
    let _ = std::io::stdout().flush();

    let mut chrome_win_seq: u64 = 1;
    while !shutdown_flag.load(Ordering::SeqCst) {
        unsafe { (api.cef_do_message_loop_work)() };
        session::redirect_pending_popups(api, state);

        while let Ok(req) = server.rx.try_recv() {
            let resp = control::handle_control_command(api, state, &req.payload, &mut chrome_win_seq, &shutdown_flag);
            let _ = req.reply_tx.send(resp);
        }

        // Windows system timer ticks at 15.625ms, so sleeping 16ms rounds up to ~31ms (32Hz).
        std::thread::sleep(Duration::from_millis(if cfg!(target_os = "windows") { 8 } else { 16 }));
    }

    session::shutdown_all_browsers(api, state);
    if let Ok(mut shm_g) = state.shm.lock() {
        *shm_g = None;
    }
    unsafe { (api.cef_shutdown)() };
}
