//! `vyuh http-proxy` — run a standalone HTTP `CONNECT` forward proxy.
//!
//! This runs the HTTP CONNECT proxy with the **local-egress** `DirectConnector`:
//! connections exit from the host running this command. It is the companion of
//! `vyuh socks5` for clients that speak an HTTP proxy rather than SOCKS5.
//! Egressing through a remote agent over a tunnel uses the same `Connector`
//! abstraction and is selected by the controller without changing this code.

use std::sync::Arc;

use anyhow::Context;
use clap::Parser;
use vyuh_http_proxy::{AuthConfig, DirectConnector, HttpProxyServer};

#[derive(Parser)]
pub struct Args {
    /// Address to listen on for HTTP proxy clients.
    #[arg(short, long, default_value = "127.0.0.1:8080")]
    listen: String,

    /// Require HTTP Basic proxy authentication. Use with --pass.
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
            AuthConfig::Basic(m)
        }
        _ => AuthConfig::None,
    };

    let server = Arc::new(HttpProxyServer::new(DirectConnector, auth));
    tracing::info!(listen = %args.listen, "starting HTTP CONNECT proxy (local egress)");
    server
        .run(&args.listen)
        .await
        .context("http proxy server run loop")?;
    Ok(())
}
