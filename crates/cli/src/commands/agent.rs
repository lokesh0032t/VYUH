//! `vyuh agent` — run an agent.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use uuid::Uuid;
use vyuh_agent::Agent;
use vyuh_config::AgentConfig;
use vyuh_core::AgentId;

#[derive(Parser)]
pub struct Args {
    /// Path to the agent TOML configuration.
    #[arg(short, long)]
    config: PathBuf,

    /// Agent identity (UUID). Optional: by default the identity is read from
    /// the agent certificate's Common Name, because the controller only
    /// accepts an agent whose claimed ID matches its certificate. If given, it
    /// must match the certificate.
    #[arg(long)]
    id: Option<Uuid>,

    /// Attempt a single connection and exit instead of reconnecting forever.
    #[arg(long)]
    once: bool,
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    crate::banner::print_startup();
    let config: AgentConfig = vyuh_config::load(&args.config).context("loading agent config")?;
    let agent_id = resolve_identity(&config, args.id)?;
    tracing::info!(agent = %agent_id, "starting agent");

    let agent = Agent::new(config, agent_id).context("initialising agent")?;
    if args.once {
        agent.connect_once().await.context("agent connection")?;
    } else {
        agent.run_forever().await;
    }
    Ok(())
}

/// Determine the agent identity from its certificate (the source of truth the
/// controller enforces), optionally cross-checked against an explicit `--id`.
/// Works for both file-path and inline-bundle configs.
fn resolve_identity(config: &AgentConfig, explicit: Option<Uuid>) -> anyhow::Result<AgentId> {
    let from_cert = vyuh_agent::identity_from_config(config)
        .context("determining agent identity from its certificate")?;
    if let Some(id) = explicit {
        anyhow::ensure!(
            AgentId::from(id) == from_cert,
            "--id {id} does not match the agent certificate identity {from_cert}; \
             the controller would reject this agent"
        );
    }
    Ok(from_cert)
}
