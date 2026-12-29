use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use akmux_daemon::engine::{DaemonConfig, DaemonEngine};
use akmux_daemon::{remote, transport};

#[derive(Parser)]
#[command(name = "akmuxd", version, about = "AkironMux v3 Host Daemon")]
struct Cli
{
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands
{
    /// Run persistent Host Daemon serving Local IPC and optional E2EE Direct/Relay listeners.
    Serve
    {
        #[arg(long)]
        socket: Option<PathBuf>,
        /// Optional TCP bind address for Direct E2EE WebSocket listener (e.g. 0.0.0.0:48291).
        #[arg(long)]
        listen_e2ee: Option<SocketAddr>,
        /// Optional advertised direct endpoints included in Pairing Offers.
        #[arg(long)]
        advertise_endpoint: Vec<String>,
        /// Optional zero-knowledge `akmux-relay` WebSocket URL (e.g. wss://relay.example.com).
        #[arg(long)]
        relay_url: Option<String>,
        /// Optional stateless HTTP Push Bridge URL (e.g. http://127.0.0.1:48292/push).
        #[arg(long)]
        push_bridge_url: Option<String>,
        /// Disable daemon-hosted system tray (used when Desktop hosts the tray icon itself).
        #[arg(long)]
        no_tray: bool,
    },
    /// Serve framed RPC traffic over stdin/stdout (used by WSL Bridge & SSH Tunnel).
    BridgeStdio,
    /// Print local daemon status and IPC socket location.
    Status,
    /// Print daemon version and protocol version.
    Version,
    /// Generate a fresh 32-byte base64 key file (0600) for headless Host Vault.
    VaultInit
    {
        #[arg(long)]
        key_file: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()>
{
    let cli = Cli::parse();
    let cfg = DaemonConfig::default_local();

    match cli.command.unwrap_or(Commands::Serve {
        socket: None,
        listen_e2ee: None,
        advertise_endpoint: Vec::new(),
        relay_url: None,
        push_bridge_url: None,
        no_tray: false,
    }) {
        Commands::Version => {
            println!("akmuxd {} (protocol v{})", akmux_daemon::daemon_version(), akmux_protocol::PROTOCOL_VERSION);
        }
        Commands::Status => {
            let endpoint = transport::default_ipc_endpoint(&cfg.data_dir);
            println!("host_id={}", cfg.host_id);
            println!("endpoint={}", endpoint.display());
            #[cfg(unix)]
            let running = endpoint.exists();
            #[cfg(windows)]
            let running = transport::is_windows_ipc_running(&endpoint);
            println!("running={running}");
        }
        Commands::VaultInit { key_file } => {
            let key = akmux_config::core::credentials::random_key()?;
            let encoded = akmux_config::core::credentials::encode_key(&key);
            akmux_config::core::files::write_atomic_internal(&key_file, encoded.as_bytes(), true)?;
            eprintln!("Created 0600 Host Vault key file at {}", key_file.display());
        }
        Commands::BridgeStdio => {
            #[cfg(unix)]
            if transport::try_proxy_bridge_stdio_to_existing_unix_ipc(&cfg.data_dir).await? {
                return Ok(());
            }
            let engine = DaemonEngine::open(cfg).map_err(|e| anyhow::anyhow!(e.message))?;
            engine.spawn_scheduler_ticker();
            engine.spawn_background_startup_tasks();
            transport::serve_bridge_stdio(engine).await?;
        }
        Commands::Serve {
            socket,
            listen_e2ee,
            advertise_endpoint,
            relay_url,
            push_bridge_url,
            no_tray,
        } => {
            let endpoint = socket.unwrap_or_else(|| transport::default_ipc_endpoint(&cfg.data_dir));
            let engine = DaemonEngine::open(cfg).map_err(|e| anyhow::anyhow!(e.message))?;
            engine.spawn_scheduler_ticker();
            engine.spawn_background_startup_tasks();
            if !no_tray {
                akmux_daemon::tray::spawn_daemon_tray(engine.clone());
            }

            if let Some(push_url) = push_bridge_url {
                eprintln!("akmuxd zero-plaintext Push Bridge enabled -> {push_url}");
                engine.push_notifier().set_http_bridge(push_url);
            }

            let mut advertised = advertise_endpoint;
            if let Some(bind_addr) = listen_e2ee {
                let (bound, _handle) = remote::serve_direct_e2ee(bind_addr, engine.clone()).await?;
                engine.browser().register_internal_port(bound.port());
                if advertised.is_empty() {
                    advertised.push(format!("ws://{bound}"));
                }
                eprintln!("akmuxd Direct E2EE listening on ws://{bound}");
            }
            if !advertised.is_empty() {
                engine.set_direct_endpoints(advertised);
            }
            if let Some(relay) = relay_url {
                eprintln!("akmuxd connecting outbound to E2EE relay {relay}");
                let _relay_handle = remote::spawn_relay_host_connector(relay, engine.clone());
            }

            #[cfg(unix)]
            {
                eprintln!("akmuxd listening on unix://{}", endpoint.display());
                transport::serve_unix_ipc(&endpoint, engine).await?;
            }
            #[cfg(windows)]
            {
                eprintln!("akmuxd listening on {}", endpoint.display());
                transport::serve_windows_ipc(&endpoint, engine).await?;
            }
        }
    }
    Ok(())
}
