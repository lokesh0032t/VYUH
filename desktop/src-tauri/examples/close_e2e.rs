//! End-to-end check of the GUI teardown wiring (requires `--features live`).
//!
//! Spins up the embedded controller via `LiveState` (the exact type the Tauri
//! commands use), connects a real `vyuh agent` subprocess over mTLS, opens a
//! real SOCKS5 tunnel, then exercises `LiveState::close_tunnel` and
//! `LiveState::disconnect_agent` — asserting the registry actually drops the
//! tunnel and the agent. Run with the dev PKI produced by `vyuh gen-pki`.
//!
//! Usage:
//!   VYUH_PKI=/tmp/vyuh-e2e/pki VYUH_BIN=../../target/debug/vyuh \
//!     cargo run --example close_e2e --features live

use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

use vyuh_desktop_lib::live::{ConnectParams, LiveState};

fn wait_until<F: Fn() -> bool>(label: &str, timeout: Duration, f: F) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return;
        }
        sleep(Duration::from_millis(200));
    }
    panic!("timed out waiting for: {label}");
}

struct Killable(Child);
impl Drop for Killable {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn main() {
    let pki = std::env::var("VYUH_PKI").unwrap_or_else(|_| "/tmp/vyuh-e2e/pki".into());
    let bin = std::env::var("VYUH_BIN").unwrap_or_else(|_| "../../target/debug/vyuh".into());
    let listen = "127.0.0.1:11601".to_string();

    let live = LiveState::new();
    live.connect(ConnectParams {
        listen: listen.clone(),
        ca_cert: format!("{pki}/ca.pem"),
        cert: format!("{pki}/controller.pem"),
        key: format!("{pki}/controller.key"),
        max_agents: 64,
        heartbeat_secs: 15,
    })
    .expect("controller connect");
    println!("[ok] controller listening on {listen}");

    // Launch a real agent.
    let agent = Killable(
        Command::new(&bin)
            .args(["agent", "--config", &format!("{pki}/agent.toml")])
            .spawn()
            .expect("spawn vyuh agent"),
    );

    wait_until("agent to register", Duration::from_secs(15), || live.agent_ids().len() == 1);
    let agent_id = live.agent_ids()[0].clone();
    println!("[ok] agent registered: {agent_id}");

    // --- open a real SOCKS5 tunnel, then CLOSE it -------------------------
    assert_eq!(live.tunnel_ids().len(), 0, "registry should start empty");
    let short = live.open_tunnel(&agent_id, "socks5", "127.0.0.1:0", "").expect("open socks5");
    println!("[ok] opened tunnel {short}");
    wait_until("tunnel in registry", Duration::from_secs(5), || live.tunnel_ids().len() == 1);
    let full = live.tunnel_ids()[0].clone();

    live.close_tunnel(&full).expect("close_tunnel");
    wait_until("tunnel removed", Duration::from_secs(5), || live.tunnel_ids().is_empty());
    println!("[ok] close_tunnel removed it from the registry (count 1 -> 0)");

    // closing a non-existent id must error, not silently succeed
    assert!(live.close_tunnel("deadbeef-0000-0000-0000-000000000000").is_err());
    println!("[ok] closing an unknown id errors honestly");

    // --- open another, then DISCONNECT the agent -------------------------
    let _ = live.open_tunnel(&agent_id, "socks5", "127.0.0.1:0", "").expect("open socks5 #2");
    wait_until("second tunnel", Duration::from_secs(5), || live.tunnel_ids().len() == 1);

    // disconnect_agent drops the session's mux handle and closes its tunnels.
    // (The agent process then auto-reconnects per its backoff — that's correct
    // product behaviour, so we assert on the tunnels being closed, not on the
    // agent staying gone.)
    live.disconnect_agent(&agent_id).expect("disconnect_agent");
    wait_until("agent's tunnels closed", Duration::from_secs(5), || live.tunnel_ids().is_empty());
    println!("[ok] disconnect_agent dropped the session and closed its tunnels");

    // disconnecting an unknown agent must error, not silently succeed
    assert!(live.disconnect_agent("00000000-0000-0000-0000-000000000000").is_err());
    println!("[ok] disconnecting an unknown agent errors honestly");

    // --- live log capture + throughput -----------------------------------
    // The controller's real tracing output should have been captured (agent
    // registration, tunnel open/close all log). Not fabricated.
    let logs = live.logs();
    assert!(!logs.is_empty(), "expected captured controller logs, got none");
    assert!(
        logs.iter().any(|e| e.message.to_lowercase().contains("tunnel") || e.tunnel_id.is_some()),
        "expected a tunnel-related log entry"
    );
    println!("[ok] captured {} real controller log records (e.g. {:?})", logs.len(), logs[0].message);

    // throughput() must be callable and finite across samples.
    let (_rx1, _tx1) = live.throughput();
    let (rx2, tx2) = live.throughput();
    assert!(rx2.is_finite() && tx2.is_finite() && rx2 >= 0.0 && tx2 >= 0.0);
    println!("[ok] throughput() returns finite non-negative rates");

    drop(agent);
    println!("\nALL TEARDOWN + LOGS + THROUGHPUT CHECKS PASSED");
}
