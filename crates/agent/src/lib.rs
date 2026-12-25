//! `vyuh-agent` — the lightweight agent runtime.
//!
//! The agent establishes a mutually-authenticated TLS connection to the
//! controller and runs the whole session over the [`vyuh_tunnel::Mux`]: it
//! performs the handshake (Hello/HelloAck) on the control plane, answers
//! heartbeats, and serves tunnel egress (dialing targets the controller
//! selects and relaying bytes). On disconnection it reconnects with bounded
//! exponential backoff.
//!
//! The agent is explicitly operator-deployed. It implements no stealth,
//! persistence, injection, or evasion behaviour of any kind, and it performs
//! no target discovery — it only connects where the controller directs.

use std::time::Duration;

use rustls_pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::sync::mpsc::Receiver;
use tokio::time::{interval, sleep, MissedTickBehavior};
use tokio_rustls::TlsConnector;
use tracing::{info, warn};

use vyuh_config::AgentConfig;
use vyuh_core::{AgentId, AgentMetadata, Platform, PROTOCOL_VERSION};
use vyuh_protocol::{ControlMessage, Hello};
use vyuh_transport::client_config;
use vyuh_tunnel::{serve_egress, serve_listeners, Mux, MuxHandle, Role};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("tls error: {0}")]
    Tls(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("rejected by controller: {0}")]
    Rejected(String),
}

/// How a single controller session ended.
///
/// The agent distinguishes a connection that simply dropped (reconnect with
/// backoff) from a deliberate, controller-initiated teardown via
/// [`ControlMessage::Goodbye`] (the operator disconnected this agent; stay
/// down). This is what makes a remote "disconnect agent" meaningful: an
/// operator can tear an agent's control channel down and have it stay down,
/// rather than watch it reconnect two seconds later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionOutcome {
    /// The connection ended without a Goodbye (EOF, reset, etc.). The agent
    /// should reconnect.
    Dropped,
    /// The controller sent a graceful [`ControlMessage::Goodbye`]; the operator
    /// deliberately tore this session down. The agent should not reconnect.
    ShutdownRequested { reason: String },
}

/// A configured agent. Holds its stable identity and TLS material.
pub struct Agent {
    config: AgentConfig,
    agent_id: AgentId,
    connector: TlsConnector,
}

impl Agent {
    /// Build an agent from configuration. `agent_id` is the stable identity
    /// (in a real deployment, derived from the enrolled client certificate).
    pub fn new(config: AgentConfig, agent_id: AgentId) -> Result<Self, AgentError> {
        config
            .validate()
            .map_err(|e| AgentError::Config(e.to_string()))?;
        // Inline PEM (self-contained generated bundle) takes precedence over
        // file paths.
        let (ca, cert, key) = config.resolve_tls()?;
        let tls = client_config(&ca, &cert, &key).map_err(|e| AgentError::Tls(e.to_string()))?;
        Ok(Agent {
            config,
            agent_id,
            connector: TlsConnector::from(tls),
        })
    }

    fn metadata(&self) -> AgentMetadata {
        AgentMetadata {
            hostname: hostname(),
            platform: Platform::detect(),
            agent_version: env!("CARGO_PKG_VERSION").to_string(),
            interfaces: enumerate_interfaces(),
        }
    }

    /// Run: connect, serve, and reconnect with bounded exponential backoff on
    /// any dropped connection. Returns only when the controller deliberately
    /// tears the session down with a [`ControlMessage::Goodbye`] (a remote
    /// operator disconnect) — in that case the agent stays down rather than
    /// reconnecting.
    pub async fn run_forever(&self) {
        let mut backoff = self.config.reconnect_base_secs;
        loop {
            match self.connect_once().await {
                Ok(SessionOutcome::ShutdownRequested { reason }) => {
                    info!(%reason, "controller disconnected this agent; shutting down (no reconnect)");
                    return;
                }
                Ok(SessionOutcome::Dropped) => {
                    info!("controller session ended; reconnecting");
                    backoff = self.config.reconnect_base_secs;
                }
                Err(e) => {
                    warn!(error = %e, backoff_secs = backoff, "connection failed; backing off");
                }
            }
            sleep(Duration::from_secs(backoff)).await;
            backoff = (backoff.saturating_mul(2)).min(self.config.reconnect_max_secs);
        }
    }

    /// Perform a single connection attempt and serve until it ends, reporting
    /// how the session ended.
    pub async fn connect_once(&self) -> Result<SessionOutcome, AgentError> {
        let tcp = TcpStream::connect(&self.config.controller).await?;
        let server_name = ServerName::try_from(self.config.server_name.clone())
            .map_err(|e| AgentError::Tls(format!("invalid server name: {e}")))?;
        let tls = self.connector.connect(server_name, tcp).await?;
        info!(controller = %self.config.controller, "connected; starting handshake");

        let mut mux = Mux::start(tls, Role::Agent);
        let handle = mux.handle();
        let mut control = mux.take_control().expect("control receiver once");
        let incoming = mux.take_incoming().expect("incoming receiver once");
        let listeners = mux.take_listeners().expect("listeners receiver once");

        // Serve tunnel egress and reverse listeners for the life of this connection.
        let egress = tokio::spawn(serve_egress(incoming));
        let listener_task = tokio::spawn(serve_listeners(listeners, handle.clone()));

        // Send Hello.
        let hello = Hello {
            protocol_version: PROTOCOL_VERSION,
            agent_id: self.agent_id,
            metadata: self.metadata(),
            nonce: random_nonce(),
        };
        handle
            .send_control(ControlMessage::Hello(hello))
            .await
            .map_err(|e| AgentError::Transport(e.to_string()))?;

        // Await HelloAck / AuthReject.
        let heartbeat_secs = match control.recv().await {
            Some(ControlMessage::HelloAck(ack)) => {
                info!(session = %ack.session_id, controller_version = %ack.controller_version, "registered");
                ack.heartbeat_interval_secs
            }
            Some(ControlMessage::AuthReject(r)) => {
                listener_task.abort();
                egress.abort();
                return Err(AgentError::Rejected(format!("{:?}: {}", r.reason, r.detail)));
            }
            other => {
                listener_task.abort();
                egress.abort();
                return Err(AgentError::Transport(format!(
                    "unexpected handshake reply: {other:?}"
                )));
            }
        };

        let res = self.serve(&handle, &mut control, heartbeat_secs).await;
        egress.abort();
        listener_task.abort();
        res
    }

    async fn serve(
        &self,
        handle: &MuxHandle,
        control: &mut Receiver<ControlMessage>,
        heartbeat_secs: u64,
    ) -> Result<SessionOutcome, AgentError> {
        let mut hb = interval(Duration::from_secs(heartbeat_secs.max(1)));
        hb.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut token: u64 = 0;

        loop {
            tokio::select! {
                _ = hb.tick() => {
                    token = token.wrapping_add(1);
                    handle.send_control(ControlMessage::Heartbeat { token })
                        .await
                        .map_err(|e| AgentError::Transport(e.to_string()))?;
                }
                msg = control.recv() => {
                    match msg {
                        Some(ControlMessage::Heartbeat { token }) => {
                            handle.send_control(ControlMessage::HeartbeatAck { token })
                                .await
                                .map_err(|e| AgentError::Transport(e.to_string()))?;
                        }
                        Some(ControlMessage::HeartbeatAck { .. }) => {}
                        Some(ControlMessage::RefreshInterfaces) => {
                            handle.send_control(ControlMessage::MetadataUpdate(self.metadata()))
                                .await
                                .map_err(|e| AgentError::Transport(e.to_string()))?;
                        }
                        Some(ControlMessage::Goodbye { reason }) => {
                            info!(%reason, "controller requested graceful shutdown of session");
                            return Ok(SessionOutcome::ShutdownRequested { reason });
                        }
                        Some(_) => {}
                        None => {
                            info!("controller closed the connection");
                            return Ok(SessionOutcome::Dropped);
                        }
                    }
                }
            }
        }
    }
}

fn hostname() -> String {
    // /proc/sys/kernel/hostname reflects the kernel's actual hostname (what
    // `hostname(1)` reports), which is more reliable than the HOSTNAME env
    // var (often unset outside login shells).
    #[cfg(target_os = "linux")]
    if let Ok(s) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        let s = s.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    // Windows exposes the machine name as COMPUTERNAME; Unix shells set
    // HOSTNAME. Try both, in platform-preferred order.
    #[cfg(windows)]
    let vars = ["COMPUTERNAME", "HOSTNAME"];
    #[cfg(not(windows))]
    let vars = ["HOSTNAME", "COMPUTERNAME"];
    for v in vars {
        if let Ok(s) = std::env::var(v) {
            if !s.is_empty() {
                return s;
            }
        }
    }
    "unknown".to_string()
}

/// Resolve the agent's identity from its certificate Common Name, working for
/// both file-path and inline-PEM (generated bundle) configs. This is the
/// identity the controller enforces, so deriving it here keeps a generated
/// bundle self-describing — no separate `--id` needed.
pub fn identity_from_config(config: &AgentConfig) -> Result<AgentId, AgentError> {
    let (_ca, cert, _key) = config.resolve_tls()?;
    let certs =
        vyuh_transport::tls::load_certs(&cert).map_err(|e| AgentError::Tls(e.to_string()))?;
    let cn = vyuh_transport::leaf_common_name(&certs).ok_or_else(|| {
        AgentError::Config("agent certificate has no Common Name; cannot determine identity".into())
    })?;
    cn.parse::<AgentId>()
        .map_err(|_| AgentError::Config(format!("certificate CN '{cn}' is not a UUID identity")))
}

/// Enumerate this host's network interfaces for the registration metadata.
/// Self-reported inventory only — never treated as proof of reachability.
fn enumerate_interfaces() -> Vec<vyuh_core::InterfaceMetadata> {
    use std::collections::HashMap;
    use vyuh_core::{CidrAddr, InterfaceMetadata};

    let addrs = match if_addrs::get_if_addrs() {
        Ok(a) => a,
        Err(e) => {
            warn!(error = %e, "failed to enumerate network interfaces");
            return vec![];
        }
    };

    // if-addrs yields one entry per (interface, address); group by name.
    let mut by_name: HashMap<String, Vec<CidrAddr>> = HashMap::new();
    let mut loopback: HashMap<String, bool> = HashMap::new();
    for a in &addrs {
        let prefix_len = match &a.addr {
            if_addrs::IfAddr::V4(v4) => v4.prefixlen,
            if_addrs::IfAddr::V6(v6) => v6.prefixlen,
        };
        by_name.entry(a.name.clone()).or_default().push(CidrAddr {
            addr: a.ip(),
            prefix_len,
        });
        loopback.insert(a.name.clone(), a.is_loopback());
    }

    by_name
        .into_iter()
        .map(|(name, addresses)| {
            let is_loopback = loopback.get(&name).copied().unwrap_or(false);
            let (is_up, mtu) = sysfs_iface_state(&name);
            InterfaceMetadata {
                name,
                addresses,
                is_up,
                is_loopback,
                mtu,
            }
        })
        .collect()
}

/// Read administrative state and MTU from sysfs. Linux only; other platforms
/// report unknown (`false`/`None`) rather than a guessed value.
#[cfg(target_os = "linux")]
fn sysfs_iface_state(name: &str) -> (bool, Option<u32>) {
    let up = std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"))
        .map(|s| s.trim() == "up")
        .unwrap_or(false);
    let mtu = std::fs::read_to_string(format!("/sys/class/net/{name}/mtu"))
        .ok()
        .and_then(|s| s.trim().parse().ok());
    (up, mtu)
}

#[cfg(not(target_os = "linux"))]
fn sysfs_iface_state(_name: &str) -> (bool, Option<u32>) {
    (false, None)
}

fn random_nonce() -> [u8; 16] {
    // Cryptographically secure per-session nonce from the system CSPRNG.
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    let mut out = [0u8; 16];
    rng.fill(&mut out)
        .expect("system CSPRNG must be available to generate a session nonce");
    out
}

#[cfg(test)]
mod iface_tests {
    use super::*;

    #[test]
    fn enumerate_interfaces_finds_loopback() {
        let ifaces = enumerate_interfaces();
        assert!(
            ifaces.iter().any(|i| i.is_loopback),
            "expected at least a loopback interface on this host, got {ifaces:?}"
        );
        assert!(
            ifaces.iter().any(|i| !i.addresses.is_empty()),
            "at least one interface should have an address"
        );
    }

    #[test]
    fn hostname_is_non_empty() {
        assert!(!hostname().is_empty());
    }
}
