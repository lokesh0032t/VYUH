//! `vyuh socks5` — run a standalone SOCKS5 proxy.
//!
//! This runs the SOCKS5 server with the **local-egress** `DirectConnector`:
//! connections exit from the host running this command. It is useful for
//! testing clients and as the degenerate "egress is localhost" case. Egressing
//! through a remote agent over a tunnel is a later milestone; when it lands it
//! will be selectable here without changing the SOCKS5 code.

use std::sync::Arc;

use anyhow::Context;
use clap::Parser;
use vyuh_socks5::{AuthConfig, DirectConnector, Socks5Server};

#[derive(Parser)]
pub struct Args {
    /// Address to listen on for SOCKS5 clients.
    #[arg(short, long, default_value = "127.0.0.1:1080")]
    listen: String,

    /// Require username/password auth (RFC 1929). Use with --pass.
    #[arg(long, requires = "pass")]
    user: Option<String>,

    /// Password for --user.
    #[arg(long, requires = "user")]
    pass: Option<String>,
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    crate::banner::print_startup();

    let auth = match (args.user, args.pass) {
        (Some(u), Some(p)) => {
            let mut m = std::collections::HashMap::new();
            m.insert(u, p);
            AuthConfig::UserPass(m)
        }
        _ => AuthConfig::NoAuth,
    };

    let server = Arc::new(Socks5Server::new(DirectConnector, auth));
    tracing::info!(listen = %args.listen, "starting SOCKS5 proxy (local egress)");
    server
        .run(&args.listen)
        .await
        .context("socks5 server run loop")?;
    Ok(())
}
