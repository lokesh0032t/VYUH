//! `vyuh controller` — run the controller.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use vyuh_config::ControllerConfig;
use vyuh_controller::{AgentStatus, Controller};

#[derive(Parser)]
pub struct Args {
    /// Path to the controller TOML configuration.
    #[arg(short, long)]
    config: PathBuf,

    /// Convenience: once an agent connects, open a SOCKS5 proxy on this
    /// address that egresses through it (e.g. 127.0.0.1:1080). Intended for
    /// single-agent labs; multi-agent tunnel control belongs in the TUI.
    #[arg(long)]
    auto_socks5: Option<String>,

    /// Convenience: once an agent connects, open a routed TUN tunnel through
    /// it and install kernel routes for these networks (comma-separated
    /// CIDRs, e.g. 10.10.0.0/16,172.16.5.0/24). Requires CAP_NET_ADMIN.
    #[arg(long, value_delimiter = ',')]
    auto_tun: Vec<String>,

    /// Name of the TUN interface created by --auto-tun.
    #[arg(long, default_value = "vyuh0")]
    tun_name: String,

    /// Convenience: once an agent connects, bind a local port forward through
    /// it. Format `LISTEN=TARGET`, e.g. `127.0.0.1:8080=10.0.0.5:80`. The agent
    /// dials TARGET; the controller listens on LISTEN. Repeatable.
    #[arg(long, value_name = "LISTEN=TARGET")]
    auto_forward: Vec<String>,

    /// Start the operator team server on this address so several operators can
    /// share this controller over mutual TLS (e.g. 0.0.0.0:11701). Overrides
    /// any `operator_listen` in the config file.
    #[arg(long)]
    operator_listen: Option<String>,

    /// Detach into the background (daemonize). Linux only. Standard streams are
    /// redirected to --log-file; a PID file is written if --pid-file is given.
    #[arg(long)]
    daemon: bool,

    /// Log file used when --daemon is set (stdout/stderr are redirected here).
    #[arg(long, default_value = "vyuh-controller.log")]
    log_file: PathBuf,

    /// PID file written (with the daemon's process id) when --daemon is set.
    #[arg(long)]
    pid_file: Option<PathBuf>,
}

impl Args {
    /// Daemonization request, if `--daemon` was given: `(pid_file, log_file)`.
    /// `main` consults this *before* starting the Tokio runtime, because the
    /// fork must happen while the process is still single-threaded.
    pub fn daemonize_opts(&self) -> Option<(Option<&std::path::Path>, &std::path::Path)> {
        if self.daemon {
            Some((self.pid_file.as_deref(), self.log_file.as_path()))
        } else {
            None
        }
    }
}

/// Parse a `LISTEN=TARGET` forward spec into its two address strings.
fn parse_forward(s: &str) -> anyhow::Result<(String, String)> {
    let (listen, target) = s
        .split_once('=')
        .ok_or_else(|| anyhow::anyhow!("'{s}' is not in LISTEN=TARGET form"))?;
    anyhow::ensure!(!listen.trim().is_empty(), "empty listen address in '{s}'");
    anyhow::ensure!(!target.trim().is_empty(), "empty target address in '{s}'");
    Ok((listen.trim().to_string(), target.trim().to_string()))
}

/// Parse "a.b.c.d/len" into a network address and prefix length.
fn parse_cidr(s: &str) -> anyhow::Result<(std::net::Ipv4Addr, u8)> {
    let (ip, len) = s
        .trim()
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("'{s}' is not in a.b.c.d/len form"))?;
    let ip: std::net::Ipv4Addr = ip.parse().with_context(|| format!("bad address in '{s}'"))?;
    let len: u8 = len.parse().with_context(|| format!("bad prefix in '{s}'"))?;
    anyhow::ensure!(len <= 32, "prefix /{len} out of range in '{s}'");
    // Normalise to the network address so the kernel route matches.
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len as u32) };
    Ok((std::net::Ipv4Addr::from(u32::from(ip) & mask), len))
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    crate::banner::print_startup();
    let mut config: ControllerConfig =
        vyuh_config::load(&args.config).context("loading controller config")?;
    if args.operator_listen.is_some() {
        config.operator_listen = args.operator_listen.clone();
    }
    if let Some(op) = &config.operator_listen {
        tracing::info!(operator_listen = %op, "operator team server enabled");
    }
    let controller = Controller::new(config).context("initialising controller")?;

    // Periodically mark agents stale if they miss heartbeats.
    let sweeper = controller.clone();
    tokio::spawn(async move {
        let mut t = tokio::time::interval(Duration::from_secs(10));
        loop {
            t.tick().await;
            let n = sweeper.sweep_stale(Duration::from_secs(45));
            if n > 0 {
                tracing::warn!(count = n, "marked agents stale (missed heartbeats)");
            }
        }
    });

    // Optional single-agent convenience pivot.
    if let Some(listen) = args.auto_socks5.clone() {
        let c = controller.clone();
        tokio::spawn(async move {
            loop {
                if let Some(agent) = c
                    .snapshot()
                    .agents
                    .into_iter()
                    .find(|a| a.status == AgentStatus::Connected)
                {
                    match c.open_socks5_tunnel(agent.agent_id, &listen).await {
                        Ok(id) => tracing::info!(%id, agent = %agent.agent_id.short(),
                            "auto-socks5: tunnel opened"),
                        Err(e) => tracing::warn!(error = %e, "auto-socks5: failed to open tunnel"),
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    // Optional single-agent convenience TUN tunnel.
    if !args.auto_tun.is_empty() {
        let routes = args
            .auto_tun
            .iter()
            .map(|c| parse_cidr(c))
            .collect::<anyhow::Result<Vec<_>>>()?;
        if !vyuh_tun::can_create_tun() {
            anyhow::bail!("--auto-tun: {}", vyuh_tun::privilege_hint());
        }
        let c = controller.clone();
        let name = args.tun_name.clone();
        tokio::spawn(async move {
            loop {
                if let Some(agent) = c
                    .snapshot()
                    .agents
                    .into_iter()
                    .find(|a| a.status == AgentStatus::Connected)
                {
                    match c.open_tun_tunnel(agent.agent_id, &name, &routes).await {
                        Ok(id) => tracing::info!(%id, agent = %agent.agent_id.short(), iface = %name,
                            "auto-tun: tunnel opened; routes installed (reachability not yet verified)"),
                        Err(e) => tracing::warn!(error = %e, "auto-tun: failed to open tunnel"),
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    // Optional single-agent convenience port forwards.
    if !args.auto_forward.is_empty() {
        let forwards = args
            .auto_forward
            .iter()
            .map(|f| parse_forward(f))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let c = controller.clone();
        tokio::spawn(async move {
            loop {
                if let Some(agent) = c
                    .snapshot()
                    .agents
                    .into_iter()
                    .find(|a| a.status == AgentStatus::Connected)
                {
                    for (listen, target) in &forwards {
                        match c.open_forward_tunnel(agent.agent_id, listen, target).await {
                            Ok(id) => tracing::info!(%id, agent = %agent.agent_id.short(),
                                %listen, %target, "auto-forward: tunnel opened"),
                            Err(e) => {
                                tracing::warn!(error = %e, %listen, "auto-forward: failed")
                            }
                        }
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    controller.run().await.context("controller run loop")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{parse_cidr, parse_forward};
    use std::net::Ipv4Addr;

    #[test]
    fn cidr_parsing_normalises_and_validates() {
        assert_eq!(parse_cidr("10.1.2.3/16").unwrap(), (Ipv4Addr::new(10, 1, 0, 0), 16));
        assert_eq!(parse_cidr(" 172.16.5.0/24 ").unwrap(), (Ipv4Addr::new(172, 16, 5, 0), 24));
        assert!(parse_cidr("10.0.0.0").is_err());
        assert!(parse_cidr("10.0.0.0/33").is_err());
        assert!(parse_cidr("nope/8").is_err());
    }

    #[test]
    fn forward_spec_parsing() {
        assert_eq!(
            parse_forward("127.0.0.1:8080=10.0.0.5:80").unwrap(),
            ("127.0.0.1:8080".to_string(), "10.0.0.5:80".to_string())
        );
        assert_eq!(
            parse_forward(" 0.0.0.0:22 = 192.168.1.1:22 ").unwrap(),
            ("0.0.0.0:22".to_string(), "192.168.1.1:22".to_string())
        );
        assert!(parse_forward("127.0.0.1:8080").is_err());
        assert!(parse_forward("=10.0.0.5:80").is_err());
        assert!(parse_forward("127.0.0.1:8080=").is_err());
    }
}
