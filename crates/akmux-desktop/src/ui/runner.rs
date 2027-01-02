//! GPUI application entrypoint, system tray lifecycle, and window spawn/close orchestration.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use akmux_protocol::ThreadSpace;
use gpui_kit::*;

use super::types::PreservedDesktopSession;
use super::window_chrome::{
    capture_window_bounds, hide_window_to_tray, persist_window_bounds, resolve_window_background_appearance, restore_hidden_window, restore_window_bounds,
    uses_custom_window_controls,
};
use super::{ActiveOverlay, AkironMuxApp};
use crate::client::HostClient;
use crate::preferences::{DesktopPreferences, WindowCloseAction};
use crate::single_instance::SingleInstanceListener;
use crate::theme;
use crate::tray::{spawn_desktop_tray, DesktopTrayEvent, TrayMenuSnapshot};

pub fn run_desktop(client: Arc<dyn HostClient>)
{
    run_desktop_with_instance(client, None);
}

pub fn run_desktop_with_instance(client: Arc<dyn HostClient>, instance_listener: Option<SingleInstanceListener>)
{
    let init_prefs = DesktopPreferences::load_from(&DesktopPreferences::default_path());
    let (tray_rx, tray_handle) = spawn_desktop_tray(TrayMenuSnapshot {
        language: init_prefs.language,
        recent_threads: Vec::new(),
    });
    let force_quit = Arc::new(AtomicBool::new(false));
    let client_for_quit = client.clone();
    let tray_for_quit = tray_handle.clone();

    gpui_kit::application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::register_bundled_fonts(cx);

            let quit_client = client_for_quit.clone();
            let quit_tray = tray_for_quit.clone();
            cx.on_app_quit(move |cx| {
                quit_tray.shutdown();
                let c = quit_client.clone();
                let bg = cx.background_executor().clone();
                async move {
                    // Only stop a local `akmuxd` spawned & owned by this Desktop session — never kill
                    // an independently launched daemon or block quit indefinitely (`#15b`, `P0-3`).
                    if c.managed_local_daemon() {
                        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);
                        let _ = std::thread::Builder::new().name("akmux-daemon-shutdown".into()).spawn(move || {
                            let _ = c.call(akmux_protocol::RpcRequest::DaemonShutdown);
                            let _ = done_tx.send(());
                        });
                        for _ in 0..15 {
                            if done_rx.try_recv().is_ok() {
                                break;
                            }
                            bg.timer(Duration::from_millis(100)).await;
                        }
                    }
                }
            })
            .detach();

            let active_window: Rc<RefCell<Option<AnyWindowHandle>>> = Rc::new(RefCell::new(None));
            let active_app: Rc<RefCell<Option<WeakEntity<AkironMuxApp>>>> = Rc::new(RefCell::new(None));
            let preserved_session: Rc<RefCell<Option<PreservedDesktopSession>>> = Rc::new(RefCell::new(None));

            let open_main_window = {
                let client = client.clone();
                let active_window = active_window.clone();
                let active_app = active_app.clone();
                let preserved_session = preserved_session.clone();
                let force_quit = force_quit.clone();
                let tray_close_handle = tray_handle.clone();
                move |initial_action: Option<DesktopTrayEvent>, cx: &mut App| {
                    let prefs_now = DesktopPreferences::load_from(&DesktopPreferences::default_path());
                    let use_client_titlebar = cfg!(target_os = "macos") || uses_custom_window_controls(prefs_now.window_titlebar_style);
                    let options = WindowOptions {
                        window_bounds: Some(restore_window_bounds(prefs_now.window_bounds, cx)),
                        titlebar: Some(TitlebarOptions {
                            title: Some("AkironMux".into()),
                            appears_transparent: use_client_titlebar,
                            traffic_light_position: use_client_titlebar.then_some(point(px(12.), px(16.))),
                        }),
                        window_decorations: if use_client_titlebar && !cfg!(target_os = "macos") {
                            Some(WindowDecorations::Client)
                        } else {
                            None
                        },
                        window_background: resolve_window_background_appearance(prefs_now.translucent_sidebar, prefs_now.windows_backdrop_material),
                        app_id: Some("akiron-mux".into()),
                        window_min_size: Some(size(px(900.), px(620.))),
                        ..Default::default()
                    };
                    let win_slot = active_window.clone();
                    let app_slot = active_app.clone();
                    let preserved_slot = preserved_session.clone();
                    let fq = force_quit.clone();
                    let cl = client.clone();
                    let tray_chk = tray_close_handle.clone();
                    let tray_for_app = tray_close_handle.clone();
                    let mut built_entity: Option<Entity<AkironMuxApp>> = None;
                    let init_translucent = prefs_now.translucent_sidebar;
                    match cx.open_window(options, |window, cx| {
                        let slot_close = win_slot.clone();
                        let app_close = app_slot.clone();
                        let fq_close = fq.clone();
                        let tray_inner = tray_chk.clone();
                        window.on_window_should_close(cx, move |window, cx| {
                            let bounds = capture_window_bounds(window);
                            persist_window_bounds(bounds);
                            if let Some(weak) = app_close.borrow().clone() {
                                let _ = weak.update(cx, |app, _| {
                                    app.state.preferences.window_bounds = Some(bounds);
                                });
                            }
                            let prefs = DesktopPreferences::load_from(&DesktopPreferences::default_path());
                            // If tray is unavailable on this OS/compositor, always quit cleanly so no unreachable headless process remains (`P0-3`).
                            let should_quit = fq_close.load(Ordering::SeqCst) || prefs.window_close_action == WindowCloseAction::QuitApp || !tray_inner.is_active();
                            if should_quit {
                                *slot_close.borrow_mut() = None;
                                *app_close.borrow_mut() = None;
                                fq_close.store(true, Ordering::SeqCst);
                                cx.quit();
                                return true;
                            }
                            // On Windows, hide the live native window in-place so reopening from tray is instant with zero reload (`#27`).
                            if hide_window_to_tray(window) {
                                return false;
                            }
                            // On Linux/macOS, preserve full live WorkspaceState + scroll/draft state across native window teardown (`#27`).
                            if let Some(weak) = app_close.borrow().clone() {
                                let _ = weak.update(cx, |app, cx| app.preserve_session_into_slot(cx));
                            }
                            *slot_close.borrow_mut() = None;
                            *app_close.borrow_mut() = None;
                            true
                        });
                        let view = cx.new(|cx| {
                            let mut app = if let Some(preserved) = preserved_slot.borrow_mut().take() {
                                AkironMuxApp::from_preserved_session(preserved, window, cx)
                            } else {
                                AkironMuxApp::new(cl.clone(), window, cx)
                            };
                            app.set_tray_handle(tray_for_app.clone());
                            app.set_preserved_session_slot(preserved_slot.clone());
                            match initial_action {
                                Some(DesktopTrayEvent::NewChat) => {
                                    app.state.enter_new_thread_draft(ThreadSpace::Session, None, None);
                                    app.composer_input.update(cx, |i, cx| {
                                        i.set_value("", window, cx);
                                        i.focus(window, cx);
                                    });
                                }
                                Some(DesktopTrayEvent::OpenThread(ref tid)) => {
                                    let _ = app.state.select_thread(tid);
                                }
                                _ => {}
                            }
                            app
                        });
                        built_entity = Some(view.clone());
                        let root = cx.new(|cx| {
                            let mut r = gpui_kit::base::Root::new(view.clone(), window, cx);
                            // Override `gpui-component`'s opaque Root background so Windows Mica/Acrylic
                            // and Wayland/macOS blur shine cleanly through the translucent sidebar (`#30`).
                            if init_translucent {
                                r.style().background = Some(transparent_black().into());
                            }
                            r
                        });
                        view.update(cx, |app, _| app.set_root_entity(root.downgrade()));
                        root
                    }) {
                        Ok(handle) => {
                            *active_window.borrow_mut() = Some(handle.into());
                            *active_app.borrow_mut() = built_entity.map(|e| e.downgrade());
                        }
                        Err(err) => {
                            eprintln!("akmux: failed to open desktop window: {err:#}");
                        }
                    }
                }
            };

            open_main_window(None, cx);

            // Listen for Desktop Tray events (`ShowWindow` / `NewChat` / `OpenThread` / `QuitApp`)
            // and secondary single-instance activation signals on the foreground App loop (`#1`, `#4`, `#15b`, `P0-3`).
            let win_slot_tray = active_window.clone();
            let app_slot_tray = active_app.clone();
            let fq_tray = force_quit.clone();
            cx.spawn(async move |cx| loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let mut pending_events = Vec::new();
                if instance_listener.as_ref().is_some_and(SingleInstanceListener::try_recv_activate) {
                    pending_events.push(DesktopTrayEvent::ShowWindow);
                }
                loop {
                    match tray_rx.try_recv() {
                        Ok(ev) => pending_events.push(ev),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            if pending_events.is_empty() && instance_listener.is_none() {
                                return;
                            }
                            break;
                        }
                    }
                }
                for ev in pending_events {
                    match ev {
                        ev @ (DesktopTrayEvent::ShowWindow | DesktopTrayEvent::NewChat | DesktopTrayEvent::OpenThread(_)) => {
                            cx.update(|cx| {
                                let existing_win = *win_slot_tray.borrow();
                                let existing_app = app_slot_tray.borrow().clone();
                                if let Some(handle) = existing_win {
                                    let activated = handle
                                        .update(cx, |_, window, cx| {
                                            restore_hidden_window(window);
                                            window.activate_window();
                                            if let Some(weak) = &existing_app {
                                                let _ = weak.update(cx, |app, cx| {
                                                    match &ev {
                                                        DesktopTrayEvent::NewChat => {
                                                            app.state.enter_new_thread_draft(ThreadSpace::Session, None, None);
                                                            app.active_overlay = ActiveOverlay::None;
                                                            app.composer_input.update(cx, |i, cx| {
                                                                i.set_value("", window, cx);
                                                                i.focus(window, cx);
                                                            });
                                                        }
                                                        DesktopTrayEvent::OpenThread(tid) => {
                                                            app.active_overlay = ActiveOverlay::None;
                                                            app.switch_to_thread(tid, window, cx);
                                                        }
                                                        DesktopTrayEvent::ShowWindow | DesktopTrayEvent::QuitApp => {}
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .is_ok();
                                    if activated {
                                        return;
                                    }
                                    *win_slot_tray.borrow_mut() = None;
                                    *app_slot_tray.borrow_mut() = None;
                                }
                                open_main_window(Some(ev), cx);
                            });
                        }
                        DesktopTrayEvent::QuitApp => {
                            fq_tray.store(true, Ordering::SeqCst);
                            cx.update(|cx| {
                                if let Some(handle) = *win_slot_tray.borrow() {
                                    let _ = handle.update(cx, |_, window, _| {
                                        persist_window_bounds(capture_window_bounds(window));
                                    });
                                }
                                cx.quit();
                            });
                            return;
                        }
                    }
                }
            })
            .detach();
        });
}
