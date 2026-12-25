//! The `vyuh` command-line interface.

mod banner;
mod commands;
mod daemon;

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "vyuh",
    version,
    about = banner::BANNER,
    long_about = banner::BANNER,
    disable_help_subcommand = true
)]
struct Cli {
    /// Increase log verbosity (-v, -vv).
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate a development PKI (CA + controller + agent certificates) and
    /// sample configs into a directory.
    GenPki(commands::gen_pki::Args),
    /// Generate a self-contained agent bundle (fresh identity + embedded PKI)
    /// from an existing CA. No obfuscation; the agent is an ordinary binary.
    GenAgent(commands::gen_agent::Args),
    /// Run the controller.
    Controller(commands::controller::Args),
    /// Run an agent.
    Agent(commands::agent::Args),
    /// Operator client: drive a running controller over its operator channel
    /// (list agents/tunnels, disconnect an agent, close a tunnel).
    Ctl(commands::ctl::Args),
    /// Run the controller with the operator TUI attached.
    Tui(commands::tui::Args),
    /// Run a standalone SOCKS5 proxy (local egress).
    Socks5(commands::socks5::Args),
    /// Run a standalone HTTP CONNECT forward proxy (local egress).
    HttpProxy(commands::http_proxy::Args),
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    // If the controller is asked to daemonize, do it now — before the Tokio
    // runtime is built. `fork(2)` carries only the calling thread into the
    // child, so forking after the runtime's worker threads exist is unsound.
    // After this, stdout/stderr point at the log file, so tracing lands there.
    if let Command::Controller(a) = &cli.command {
        if let Some((pid_file, log_file)) = a.daemonize_opts() {
            daemon::daemonize(pid_file, log_file).context("daemonizing controller")?;
        }
    }

    init_tracing(cli.verbose);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building Tokio runtime")?;
    rt.block_on(async move {
        match cli.command {
            Command::GenPki(a) => commands::gen_pki::run(a),
            Command::GenAgent(a) => commands::gen_agent::run(a),
            Command::Controller(a) => commands::controller::run(a).await,
            Command::Agent(a) => commands::agent::run(a).await,
            Command::Ctl(a) => commands::ctl::run(a).await,
            Command::Tui(a) => commands::tui::run(a).await,
            Command::Socks5(a) => commands::socks5::run(a).await,
            Command::HttpProxy(a) => commands::http_proxy::run(a).await,
        }
    })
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
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .compact()
        .init();
}
