use std::net::SocketAddr;

use clap::Parser;

#[derive(Parser)]
#[command(name = "akmux-relay", version, about = "Zero-knowledge stateless E2EE blind relay for AkironMux v3")]
struct Cli
{
    /// Address and port to bind the WebSocket blind relay listener.
    #[arg(long, default_value = "0.0.0.0:48292")]
    bind: SocketAddr,
}

#[tokio::main]
async fn main() -> anyhow::Result<()>
{
    let cli = Cli::parse();
    let hub = akmux_relay::RelayHub::new();
    let (addr, handle) = hub.serve(cli.bind).await?;
    eprintln!("akmux-relay listening on ws://{addr} (zero-knowledge blind forwarding)");
    tokio::signal::ctrl_c().await?;
    handle.abort();
    Ok(())
}
