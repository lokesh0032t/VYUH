//! `vyuh ctl` — a thin operator client for a running controller.
//!
//! Connects to a controller's operator team-server channel over mutual TLS and
//! issues operator requests: list agents and tunnels, gracefully disconnect an
//! agent, or close a tunnel. Every request maps onto an existing controller
//! operation — the CLI adds no privilege the operator channel does not already
//! grant.
//!
//! Agents and tunnels may be named either by their full id or by the short id
//! shown in `vyuh ctl agents` / `vyuh ctl tunnels`.

use std::path::PathBuf;

use anyhow::{bail, Context};
use clap::{Parser, Subcommand};
use vyuh_controller::OperatorClient;
use vyuh_protocol::{OperatorRequest, OperatorResponse};

#[derive(Parser)]
pub struct Args {
    /// Operator team-server address of the running controller, e.g.
    /// 127.0.0.1:11701 (the controller's `operator_listen`).
    #[arg(long)]
    connect: String,

    /// CA certificate (PEM) the controller is trusted under.
    #[arg(long)]
    ca: PathBuf,

    /// Operator client certificate (PEM), signed by the CA.
    #[arg(long)]
    cert: PathBuf,

    /// Operator client private key (PEM).
    #[arg(long)]
    key: PathBuf,

    /// TLS server name to verify against the controller certificate SAN.
    #[arg(long, default_value = "localhost")]
    server_name: String,

    /// Operator display name sent in the handshake (a label only; the
    /// authenticated certificate CN is the real identity).
    #[arg(long, default_value = "vyuh-ctl")]
    name: String,

    #[command(subcommand)]
    command: CtlCommand,
}

#[derive(Subcommand)]
enum CtlCommand {
    /// List the agents currently known to the controller.
    Agents,
    /// List the tunnels the controller currently has open.
    Tunnels,
    /// Gracefully disconnect an agent's control channel. The controller sends
    /// the agent a Goodbye so it tears down cleanly and stays down.
    Disconnect {
        /// Agent id (full UUID or the short id from `vyuh ctl agents`).
        agent: String,
    },
    /// Close a single tunnel by id.
    Close {
        /// Tunnel id (full UUID or the short id from `vyuh ctl tunnels`).
        tunnel: String,
    },
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    let ca = std::fs::read(&args.ca).with_context(|| format!("reading {}", args.ca.display()))?;
    let cert =
        std::fs::read(&args.cert).with_context(|| format!("reading {}", args.cert.display()))?;
    let key = std::fs::read(&args.key).with_context(|| format!("reading {}", args.key.display()))?;

    let mut client = OperatorClient::connect(
        &args.connect,
        &args.server_name,
        &ca,
        &cert,
        &key,
        &args.name,
    )
    .await
    .with_context(|| format!("connecting to operator channel at {}", args.connect))?;
    tracing::debug!(operator = %client.operator_id, "operator session established");

    match args.command {
        CtlCommand::Agents => {
            let agents = match client.request(OperatorRequest::ListAgents).await? {
                OperatorResponse::Agents(a) => a,
                other => bail!("unexpected response: {other:?}"),
            };
            if agents.is_empty() {
                println!("no agents connected");
            } else {
                println!(
                    "{:<14}  {:<18}  {:<10}  {:<12}  {:<21}  TUNNELS",
                    "AGENT", "HOSTNAME", "OS", "STATUS", "ADDRESS"
                );
                for a in &agents {
                    println!(
                        "{:<14}  {:<18}  {:<10}  {:<12}  {:<21}  {}",
                        a.agent_id.short(),
                        truncate(&a.hostname, 18),
                        truncate(&a.os, 10),
                        a.status,
                        a.address,
                        a.tunnels,
                    );
                }
            }
        }
        CtlCommand::Tunnels => {
            let tunnels = match client.request(OperatorRequest::ListTunnels).await? {
                OperatorResponse::Tunnels(t) => t,
                other => bail!("unexpected response: {other:?}"),
            };
            if tunnels.is_empty() {
                println!("no tunnels open");
            } else {
                println!("{:<14}  {:<14}  {:<10}  LOCAL ENDPOINT", "TUNNEL", "AGENT", "KIND");
                for t in &tunnels {
                    println!(
                        "{:<14}  {:<14}  {:<10}  {}",
                        t.tunnel_id.short(),
                        t.agent_id.short(),
                        t.kind,
                        t.local_endpoint,
                    );
                }
            }
        }
        CtlCommand::Disconnect { agent } => {
            // Resolve the short/full id against the live agent list.
            let agents = match client.request(OperatorRequest::ListAgents).await? {
                OperatorResponse::Agents(a) => a,
                other => bail!("unexpected response: {other:?}"),
            };
            let target = agents
                .iter()
                .find(|a| a.agent_id.to_string() == agent || a.agent_id.short() == agent)
                .map(|a| a.agent_id)
                .with_context(|| format!("no connected agent matches '{agent}'"))?;
            match client
                .request(OperatorRequest::DisconnectAgent { agent: target })
                .await?
            {
                OperatorResponse::Ok => println!("disconnected agent {}", target.short()),
                OperatorResponse::Error { message } => bail!("controller error: {message}"),
                other => bail!("unexpected response: {other:?}"),
            }
        }
        CtlCommand::Close { tunnel } => {
            let tunnels = match client.request(OperatorRequest::ListTunnels).await? {
                OperatorResponse::Tunnels(t) => t,
                other => bail!("unexpected response: {other:?}"),
            };
            let target = tunnels
                .iter()
                .find(|t| t.tunnel_id.to_string() == tunnel || t.tunnel_id.short() == tunnel)
                .map(|t| t.tunnel_id)
                .with_context(|| format!("no open tunnel matches '{tunnel}'"))?;
            match client
                .request(OperatorRequest::CloseTunnel { tunnel: target })
                .await?
            {
                OperatorResponse::Ok => println!("closed tunnel {}", target.short()),
                OperatorResponse::Error { message } => bail!("controller error: {message}"),
                other => bail!("unexpected response: {other:?}"),
            }
        }
    }
    Ok(())
}

/// Clip a string to `max` characters for column display.
fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
