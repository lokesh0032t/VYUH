//! Standalone, cross-platform Vyuh agent.
//!
//! This is a minimal agent-only executable that depends on neither the
//! controller nor the Linux-only TUN/routing crates, so it cross-compiles to
//! Windows and macOS. It loads an agent config (file paths or a self-contained
//! inline bundle from `vyuh gen-agent`), derives its identity from the
//! certificate, and connects to the controller.
//!
//! No obfuscation or persistence: it is an ordinary foreground process that
//! logs what it does and exits when stopped.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use vyuh_agent::{identity_from_config, Agent};
use vyuh_config::AgentConfig;

#[derive(Parser)]
#[command(name = "vyuh-agent", about = "Vyuh standalone agent (cross-platform)")]
struct Cli {
    /// Path to the agent TOML config (file paths or an inline `gen-agent` bundle).
    #[arg(short, long)]
    config: PathBuf,

    /// Attempt a single connection and exit instead of reconnecting forever.
    #[arg(long)]
    once: bool,

    /// Increase log verbosity (-v debug, -vv trace).
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    init_tracing(cli.verbose);

    let config: AgentConfig = vyuh_config::load(&cli.config).context("loading agent config")?;
    let agent_id = identity_from_config(&config).context("determining agent identity")?;
    tracing::info!(agent = %agent_id, controller = %config.controller, "starting vyuh agent");

    let agent = Agent::new(config, agent_id).context("initialising agent")?;
    if cli.once {
        agent.connect_once().await.context("agent connection")?;
    } else {
        // Returns when the controller deliberately disconnects this agent.
        agent.run_forever().await;
    }
    Ok(())
}

fn init_tracing(verbose: u8) {
    use tracing_subscriber::EnvFilter;
    let default = match verbose {
        0 => "info",
        1 => "debug",
        _ => "trace",
    };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("vyuh={default},info")));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
