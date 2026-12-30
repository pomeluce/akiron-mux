#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use akmux_desktop::client::{default_local_socket_path, DisconnectedHostAdapter, HostClient, LocalIpcHostAdapter};
use akmux_desktop::single_instance::{acquire_or_activate, SingleInstanceGuard};

fn main()
{
    // Single-instance guard (`#4`): if another AkironMux desktop process is already running
    // (including minimized in the system tray), activate its window and exit without creating
    // a duplicate tray icon.
    let instance_listener = match acquire_or_activate() {
        SingleInstanceGuard::Primary(listener) => listener,
        SingleInstanceGuard::SecondaryActivated => return,
    };

    let client: Arc<dyn HostClient> = match LocalIpcHostAdapter::connect_or_spawn(default_local_socket_path()) {
        Ok(adapter) => Arc::new(adapter),
        Err(err) => {
            eprintln!("akmux: local akmuxd unavailable ({}), starting offline", err.message);
            Arc::new(DisconnectedHostAdapter::local_offline(err.message))
        }
    };
    akmux_desktop::ui::run_desktop_with_instance(client, Some(instance_listener));
}
