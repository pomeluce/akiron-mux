//! Daemon-hosted Cross-Platform System Tray (`#11`).
//!
//! When `akmuxd serve` runs in a graphical desktop session, it registers a lightweight
//! system tray icon so closing the `akmux` desktop window releases GPU/UI memory while
//! keeping a native tray entry to reopen `akmux` or cleanly shut down `akmuxd`.
//!
//! - **Linux (Wayland/Niri/Waybar/Quickshell/KDE/GNOME)**: pure-Rust D-Bus
//!   `org.kde.StatusNotifierItem` + `com.canonical.dbusmenu` over `zbus` (zero GTK/C deps).
//! - **Headless / SSH / WSL / Tests**: detects absence of session bus / graphical display
//!   and exits cleanly without errors or warnings.

#[cfg(target_os = "linux")]
mod linux_sni;
#[cfg(target_os = "linux")]
mod png;

use std::sync::Arc;

use crate::engine::DaemonEngine;

/// Returns whether the Linux daemon-hosted SNI tray should be spawned for the given environment.
/// Skips WSL (including WSLg where display/D-Bus vars may be set without an SNI host),
/// SSH sessions, and headless environments lacking a graphical display or D-Bus session bus.
#[cfg(target_os = "linux")]
pub(crate) fn should_spawn_linux_tray(
    is_wsl: bool,
    ssh_connection: Option<&str>,
    ssh_tty: Option<&str>,
    wayland: Option<&str>,
    display: Option<&str>,
    dbus_addr: Option<&str>,
) -> bool
{
    let non_empty = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    if is_wsl || non_empty(ssh_connection) || non_empty(ssh_tty) {
        return false;
    }
    (non_empty(wayland) || non_empty(display)) && non_empty(dbus_addr)
}

/// Spawns the background system tray task if running in a graphical session.
/// Automatically skips headless SSH/WSL/CI environments.
pub fn spawn_daemon_tray(engine: Arc<DaemonEngine>)
{
    #[cfg(target_os = "linux")]
    {
        let is_wsl = crate::engine::is_wsl_linux_environment();
        let ssh_connection = std::env::var("SSH_CONNECTION").ok();
        let ssh_tty = std::env::var("SSH_TTY").ok();
        let wayland_display = std::env::var("WAYLAND_DISPLAY").ok();
        let display = std::env::var("DISPLAY").ok();
        let dbus_addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        if !should_spawn_linux_tray(
            is_wsl,
            ssh_connection.as_deref(),
            ssh_tty.as_deref(),
            wayland_display.as_deref(),
            display.as_deref(),
            dbus_addr.as_deref(),
        ) {
            return;
        }
        tokio::spawn(async move {
            if let Err(err) = linux_sni::run_sni_tray(engine).await {
                eprintln!("akmuxd: system tray unavailable ({err})");
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = engine;
    }
}

/// Locates and launches the `akmux` desktop binary detached from the daemon process.
pub fn launch_desktop_gui()
{
    let candidate = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            let dir = exe.parent()?;
            let bin_name = if cfg!(windows) { "akmux.exe" } else { "akmux" };
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                Some(sibling)
            } else {
                None
            }
        })
        .unwrap_or_else(|| std::path::PathBuf::from(if cfg!(windows) { "akmux.exe" } else { "akmux" }));

    let mut cmd = std::process::Command::new(candidate);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Ok(mut child) = cmd.spawn() {
        // Reap spawned GUI process on a lightweight thread to prevent Linux `<defunct>` zombies (`P1-6`).
        let _ = std::thread::Builder::new().name("akmux-gui-reap".into()).spawn(move || {
            let _ = child.wait();
        });
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests
{
    use super::should_spawn_linux_tray;

    #[test]
    fn linux_tray_skips_wsl_ssh_and_empty_headless_envs()
    {
        assert!(should_spawn_linux_tray(false, None, None, Some("wayland-0"), None, Some("unix:path=/run/user/1000/bus")));
        assert!(!should_spawn_linux_tray(
            true,
            None,
            None,
            Some("wayland-0"),
            Some(":0"),
            Some("unix:path=/run/user/1000/bus")
        ));
        assert!(!should_spawn_linux_tray(
            false,
            Some("10.0.0.1 54321 10.0.0.2 22"),
            None,
            None,
            Some("localhost:10.0"),
            Some("unix:path=/run/user/1000/bus")
        ));
        assert!(!should_spawn_linux_tray(
            false,
            None,
            Some("/dev/pts/0"),
            Some("wayland-0"),
            None,
            Some("unix:path=/run/user/1000/bus")
        ));
        assert!(!should_spawn_linux_tray(false, None, None, Some("   "), Some(""), Some("unix:path=/run/user/1000/bus")));
        assert!(!should_spawn_linux_tray(false, None, None, Some("wayland-0"), None, Some("")));
    }
}
