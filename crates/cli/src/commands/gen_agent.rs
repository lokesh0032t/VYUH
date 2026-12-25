//! `vyuh gen-agent` — dynamic agent generation.
//!
//! Issues a fresh agent identity signed by an existing CA and writes a
//! self-contained agent bundle: a single TOML with the controller address and
//! the CA cert + agent cert + agent key embedded inline. Drop that one file on
//! a target and run `vyuh agent --config <bundle>.toml` — no separate cert
//! files to carry.
//!
//! No obfuscation, packing, or anti-detection is performed. The generated agent
//! is an ordinary, inspectable binary input: it announces itself to the
//! controller over mutual TLS exactly like any other agent.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use vyuh_transport::issue_agent_cert;

#[derive(Parser)]
pub struct Args {
    /// CA certificate PEM (from `vyuh gen-pki`, the `ca.pem` file).
    #[arg(long)]
    ca_cert: PathBuf,

    /// CA private key PEM (the `ca.key` file). Required to sign the new agent.
    #[arg(long)]
    ca_key: PathBuf,

    /// Controller address the generated agent will connect to,
    /// e.g. `10.0.0.1:11601`.
    #[arg(long)]
    controller: String,

    /// TLS server name the agent verifies (must match a controller cert SAN).
    #[arg(long, default_value = "localhost")]
    server_name: String,

    /// Output path for the self-contained agent bundle TOML.
    #[arg(short, long, default_value = "./agent-bundle.toml")]
    out: PathBuf,
}

pub fn run(args: Args) -> anyhow::Result<()> {
    let ca_cert_pem = std::fs::read_to_string(&args.ca_cert)
        .with_context(|| format!("reading CA cert {}", args.ca_cert.display()))?;
    let ca_key_pem = std::fs::read_to_string(&args.ca_key)
        .with_context(|| format!("reading CA key {}", args.ca_key.display()))?;

    let issued = issue_agent_cert(&ca_cert_pem, &ca_key_pem)
        .context("issuing agent certificate from the CA")?;

    // A self-contained bundle: inline PEM, no external cert files.
    let bundle = format!(
        "# Vyuh self-contained agent bundle\n\
         # Agent identity (certificate CN): {id}\n\
         controller = \"{controller}\"\n\
         server_name = \"{server_name}\"\n\
         reconnect_base_secs = 2\n\
         reconnect_max_secs = 60\n\n\
         [tls_inline]\n\
         ca_cert_pem = '''\n{ca}'''\n\
         cert_pem = '''\n{cert}'''\n\
         key_pem = '''\n{key}'''\n",
        id = issued.agent_id,
        controller = args.controller,
        server_name = args.server_name,
        ca = ca_cert_pem,
        cert = issued.cert_pem,
        key = issued.key_pem,
    );

    std::fs::write(&args.out, bundle.as_bytes())
        .with_context(|| format!("writing agent bundle {}", args.out.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&args.out)?.permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(&args.out, perms)?;
    }

    println!("Generated agent bundle: {}", args.out.display());
    println!("  agent identity (CN): {}", issued.agent_id);
    println!("  controller:          {}", args.controller);
    println!();
    println!("Deploy: copy the bundle to the target and run");
    println!("  vyuh agent --config {}", args.out.display());
    Ok(())
}
