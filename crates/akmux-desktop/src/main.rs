use std::sync::Arc;

use akmux_desktop::client::{default_local_socket_path, HostClient, InMemoryHostAdapter};
use akmux_protocol::HostKind;

fn main()
{
    let client: Arc<dyn HostClient> = {
        #[cfg(unix)]
        {
            match akmux_desktop::client::LocalIpcHostAdapter::connect_or_spawn(default_local_socket_path()) {
                Ok(adapter) => Arc::new(adapter),
                Err(_) => Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local)),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = default_local_socket_path();
            Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local))
        }
    };
    akmux_desktop::ui::run_desktop(client);
}
