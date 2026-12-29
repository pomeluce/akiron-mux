#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use akmux_desktop::client::{default_local_socket_path, DisconnectedHostAdapter, HostClient, LocalIpcHostAdapter};

fn main()
{
    let client: Arc<dyn HostClient> = match LocalIpcHostAdapter::connect_or_spawn(default_local_socket_path()) {
        Ok(adapter) => Arc::new(adapter),
        Err(err) => {
            eprintln!("akmux: local akmuxd unavailable ({}), starting offline", err.message);
            Arc::new(DisconnectedHostAdapter::local_offline(err.message))
        }
    };
    akmux_desktop::ui::run_desktop(client);
}
