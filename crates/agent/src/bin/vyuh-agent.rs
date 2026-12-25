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
//!
//! ## Embedded (config-less) builds
//!
//! The controller address and TLS material can be baked into the binary at
//! compile time via the `VYUH_EMBED_*` environment variables (this is what the
//! desktop app's "Build standalone agent" button and `vyuh build-agent` set).
//! When a complete embedded config is present the binary needs no `--config`
//! file at all — you ship one self-contained executable and just run it. The
//! embedding is still an ordinary, inspectable binary: no packing, no evasion.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use vyuh_agent::{identity_from_config, Agent};
use vyuh_config::{AgentConfig, TlsInline};

// Compile-time embedded configuration. `option_env!` resolves to `None` for an
// ordinary build (the normal `--config` path) and to the baked-in value when
// the binary was built with these set. `crates/agent/build.rs` declares them as
// rebuild triggers so changing them always produces a fresh binary.
const EMBED_CONTROLLER: Option<&str> = option_env!("VYUH_EMBED_CONTROLLER");
const EMBED_SERVER_NAME: Option<&str> = option_env!("VYUH_EMBED_SERVER_NAME");
const EMBED_CA: Option<&str> = option_env!("VYUH_EMBED_CA");
const EMBED_CERT: Option<&str> = option_env!("VYUH_EMBED_CERT");
const EMBED_KEY: Option<&str> = option_env!("VYUH_EMBED_KEY");

/// Build an [`AgentConfig`] from the compile-time embedded values, if a complete
/// set (controller + CA + cert + key) was baked in.
fn nonempty(o: Option<&str>) -> Option<&str> {
    o.filter(|s| !s.is_empty())
}

fn embedded_config() -> Option<AgentConfig> {
    let controller = nonempty(EMBED_CONTROLLER)?;
    let ca = nonempty(EMBED_CA)?;
    let cert = nonempty(EMBED_CERT)?;
    let key = nonempty(EMBED_KEY)?;
    Some(AgentConfig {
        controller: controller.to_string(),
        server_name: nonempty(EMBED_SERVER_NAME).unwrap_or("localhost").to_string(),
        tls: Default::default(),
        tls_inline: Some(TlsInline {
            ca_cert_pem: ca.to_string(),
            cert_pem: cert.to_string(),
            key_pem: key.to_string(),
        }),
        reconnect_base_secs: 2,
        reconnect_max_secs: 60,
    })
}

#[derive(Parser)]
#[command(name = "vyuh-agent", about = "Vyuh standalone agent (cross-platform)")]
struct Cli {
    /// Path to the agent TOML config (file paths or an inline `gen-agent`
    /// bundle). Optional for a binary built with embedded configuration.
    #[arg(short, long)]
    config: Option<PathBuf>,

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

    let config: AgentConfig = match (embedded_config(), &cli.config) {
        // An explicit --config always wins, so an embedded binary can still be
        // repointed for testing.
        (_, Some(path)) => vyuh_config::load(path).context("loading agent config")?,
        (Some(embedded), None) => {
            tracing::info!("using embedded configuration (no config file)");
            embedded
        }
        (None, None) => anyhow::bail!(
            "no configuration: this binary has no embedded config — pass --config <file>"
        ),
    };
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
