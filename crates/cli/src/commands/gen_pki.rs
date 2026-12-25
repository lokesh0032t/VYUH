//! `vyuh gen-pki` — generate a development PKI and sample configs.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use vyuh_transport::{generate_dev_pki, issue_operator_cert};

#[derive(Parser)]
pub struct Args {
    /// Output directory for certificates and sample configs.
    #[arg(short, long, default_value = "./vyuh-pki")]
    out: PathBuf,

    /// Subject-alternative names for the controller certificate (hostnames or
    /// IPs the agent will connect to). Repeatable.
    #[arg(long = "san", default_values_t = [String::from("localhost"), String::from("127.0.0.1")])]
    sans: Vec<String>,
}

pub fn run(args: Args) -> anyhow::Result<()> {
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating output dir {}", args.out.display()))?;

    let pki = generate_dev_pki(&args.sans).context("generating development PKI")?;

    write(&args.out.join("ca.pem"), pki.ca_cert_pem.as_bytes(), false)?;
    // The CA key is saved so `vyuh gen-agent` can issue further agent
    // identities later. Keep it secret.
    write(&args.out.join("ca.key"), pki.ca_key_pem.as_bytes(), true)?;
    write(
        &args.out.join("controller.pem"),
        pki.controller_cert_pem.as_bytes(),
        false,
    )?;
    write(
        &args.out.join("controller.key"),
        pki.controller_key_pem.as_bytes(),
        true,
    )?;
    write(&args.out.join("agent.pem"), pki.agent_cert_pem.as_bytes(), false)?;
    write(&args.out.join("agent.key"), pki.agent_key_pem.as_bytes(), true)?;

    // An operator client certificate so `vyuh ctl` (and the TUI) can drive this
    // controller over the operator team-server channel.
    let operator = issue_operator_cert(&pki.ca_cert_pem, &pki.ca_key_pem, "operator-1")
        .context("issuing operator certificate")?;
    write(&args.out.join("operator.pem"), operator.cert_pem.as_bytes(), false)?;
    write(&args.out.join("operator.key"), operator.key_pem.as_bytes(), true)?;

    let base = args.out.canonicalize().unwrap_or(args.out.clone());
    let controller_toml = format!(
        "listen = \"127.0.0.1:11601\"\n\
         operator_listen = \"127.0.0.1:11701\"\n\
         heartbeat_interval_secs = 15\n\
         max_agents = 256\n\n\
         [tls]\n\
         ca_cert = \"{ca}\"\n\
         cert = \"{cert}\"\n\
         key = \"{key}\"\n",
        ca = base.join("ca.pem").display(),
        cert = base.join("controller.pem").display(),
        key = base.join("controller.key").display(),
    );
    let agent_toml = format!(
        "controller = \"127.0.0.1:11601\"\n\
         server_name = \"localhost\"\n\
         reconnect_base_secs = 2\n\
         reconnect_max_secs = 60\n\n\
         [tls]\n\
         ca_cert = \"{ca}\"\n\
         cert = \"{cert}\"\n\
         key = \"{key}\"\n",
        ca = base.join("ca.pem").display(),
        cert = base.join("agent.pem").display(),
        key = base.join("agent.key").display(),
    );
    write(&args.out.join("controller.toml"), controller_toml.as_bytes(), false)?;
    write(&args.out.join("agent.toml"), agent_toml.as_bytes(), false)?;

    println!("Generated development PKI in {}", base.display());
    println!("  agent identity (CN): {}", pki.agent_id);
    println!();
    println!("Next:");
    println!("  vyuh controller --config {}", base.join("controller.toml").display());
    println!(
        "  vyuh agent --config {}",
        base.join("agent.toml").display()
    );
    println!("  (the agent identity {} is read from its certificate)", pki.agent_id);
    println!();
    println!(
        "  Generate more agents later with:\n    vyuh gen-agent --ca-cert {} --ca-key {} --controller <addr>",
        base.join("ca.pem").display(),
        base.join("ca.key").display(),
    );
    println!();
    println!(
        "  Drive the controller over the operator channel (127.0.0.1:11701) with:\n    \
         vyuh ctl --connect 127.0.0.1:11701 --ca {} --cert {} --key {} agents",
        base.join("ca.pem").display(),
        base.join("operator.pem").display(),
        base.join("operator.key").display(),
    );
    Ok(())
}

fn write(path: &std::path::Path, bytes: &[u8], secret: bool) -> anyhow::Result<()> {
    std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?;
    if secret {
        restrict(path)?;
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(path: &std::path::Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(0o600);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_path: &std::path::Path) -> anyhow::Result<()> {
    Ok(())
}
