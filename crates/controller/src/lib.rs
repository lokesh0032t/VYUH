//! `vyuh-controller` — the central management component.
//!
//! The controller accepts mutually-authenticated agent connections, performs
//! the protocol handshake (version negotiation + identity-bound registration),
//! maintains the agent registry, and services liveness heartbeats. Each live
//! session runs over the [`vyuh_tunnel::Mux`], so the same connection carries
//! both the control plane and multiplexed tunnel streams.
//!
//! It exposes a synchronous query API ([`Controller::snapshot`]) for the
//! CLI/TUI and an async [`Controller::open_socks5_tunnel`] to expose a SOCKS5
//! proxy that egresses through a chosen agent.

mod operator;
mod registry;

pub use operator::OperatorClient;
pub use registry::{AgentRecord, AgentStatus, RegistrySnapshot};

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tracing::{debug, info, warn};

use registry::Registry;
use vyuh_config::ControllerConfig;
use vyuh_core::{AgentId, SessionId, TunnelId};
use vyuh_protocol::{AuthReject, ControlMessage, Hello, HelloAck, TunnelKind};
use vyuh_socks5::{AuthConfig, Socks5Server, Socks5Stats};
use vyuh_transport::server_config;
use vyuh_tunnel::{Mux, MuxHandle, Role, TunnelConnector, TunnelUdpConnector};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ControllerError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("tls error: {0}")]
    Tls(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("agent not connected: {0}")]
    AgentNotConnected(String),
    #[error("tunnel error: {0}")]
    Tunnel(String),
    #[error("tunnel not found: {0}")]
    TunnelNotFound(String),
}

/// Description of an active operator-opened tunnel (for status/CLI/TUI).
#[derive(Clone)]
pub struct ActiveTunnel {
    pub id: TunnelId,
    pub agent_id: AgentId,
    pub kind: &'static str,
    pub local_endpoint: String,
    /// When this tunnel was opened (for operator-facing uptime/duration).
    pub opened_at: std::time::SystemTime,
    /// Live statistics accessor for the backing SOCKS5 server.
    stats: Arc<dyn Fn() -> Socks5Stats + Send + Sync>,
}

impl ActiveTunnel {
    /// Current measured statistics for this tunnel.
    pub fn stats(&self) -> Socks5Stats {
        (self.stats)()
    }

    /// How long this tunnel has been open.
    pub fn duration(&self) -> std::time::Duration {
        self.opened_at.elapsed().unwrap_or_default()
    }

    /// Construct a synthetic tunnel for UI previews/demos (fixed stats). Not a
    /// real tunnel — used only to render the dashboard populated with example
    /// data; never created by the live control plane.
    #[allow(clippy::too_many_arguments)]
    pub fn demo(
        id: TunnelId,
        agent_id: AgentId,
        kind: &'static str,
        endpoint: impl Into<String>,
        opened_ago: std::time::Duration,
        out_bytes: u64,
        in_bytes: u64,
        conns_total: u64,
        conns_active: u64,
    ) -> Self {
        let opened_at = std::time::SystemTime::now()
            .checked_sub(opened_ago)
            .unwrap_or_else(std::time::SystemTime::now);
        ActiveTunnel {
            id,
            agent_id,
            kind,
            local_endpoint: endpoint.into(),
            opened_at,
            stats: Arc::new(move || Socks5Stats {
                connections_total: conns_total,
                connections_active: conns_active,
                connections_failed: 0,
                bytes_client_to_target: out_bytes,
                bytes_target_to_client: in_bytes,
                ..Socks5Stats::default()
            }),
        }
    }
}

impl std::fmt::Debug for ActiveTunnel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveTunnel")
            .field("id", &self.id)
            .field("agent_id", &self.agent_id)
            .field("kind", &self.kind)
            .field("local_endpoint", &self.local_endpoint)
            .finish()
    }
}

/// A kernel route the controller installed for a routed TUN tunnel, surfaced
/// for operator status (Routes screen / CLI). Routes are created when a TUN
/// tunnel opens and removed when it closes (the owning interface is dropped).
#[derive(Clone, Debug)]
pub struct RouteView {
    /// Destination network address, e.g. `10.10.10.0`.
    pub network: std::net::Ipv4Addr,
    /// Prefix length, e.g. `24`.
    pub prefix_len: u8,
    /// Local interface the route points at (the TUN device name).
    pub dev: String,
    /// Agent the destination is reached through.
    pub agent_id: AgentId,
    /// The TUN tunnel that owns this route (removed when it closes).
    pub tunnel_id: TunnelId,
    /// Whether the route was successfully installed in the OS table.
    pub installed: bool,
}

/// The running controller. Cheaply cloneable (shares all state).
#[derive(Clone)]
pub struct Controller {
    inner: Arc<Inner>,
}

struct Inner {
    config: ControllerConfig,
    registry: Registry,
    acceptor: TlsAcceptor,
    /// TLS config for the operator team-server listener (same CA, server role).
    operator_tls: Arc<tokio_rustls::rustls::ServerConfig>,
    /// Broadcast sender for operator events; set when the operator server runs.
    operator_events: OnceLock<tokio::sync::broadcast::Sender<vyuh_protocol::OperatorEvent>>,
    /// Live mux handles for connected agents, used to open tunnels.
    handles: Mutex<HashMap<AgentId, MuxHandle>>,
    tunnels: Mutex<Vec<ActiveTunnel>>,
    /// Teardown state per tunnel: tasks to abort and resources to drop (e.g. a
    /// TUN device + its routes) so a tunnel can be closed cleanly.
    teardowns: Mutex<HashMap<TunnelId, TunnelTeardown>>,
    /// Kernel routes installed for routed TUN tunnels, surfaced for operator
    /// status. Entries are added when a TUN tunnel opens and removed when it
    /// closes (the kernel drops the routes with the interface).
    routes: Mutex<Vec<RouteView>>,
}

/// What `close_tunnel` needs to tear a tunnel down. Dropping the resources
/// (TUN device, route manager) removes kernel routes; aborting the tasks stops
/// the listener/relay loops.
struct TunnelTeardown {
    tasks: Vec<tokio::task::JoinHandle<()>>,
    _resources: Vec<Box<dyn std::any::Any + Send>>,
}

impl Controller {
    /// Build a controller from configuration, loading TLS material from disk.
    pub fn new(config: ControllerConfig) -> Result<Self, ControllerError> {
        config
            .validate()
            .map_err(|e| ControllerError::Config(e.to_string()))?;

        let ca = std::fs::read(&config.tls.ca_cert)?;
        let cert = std::fs::read(&config.tls.cert)?;
        let key = std::fs::read(&config.tls.key)?;
        let tls =
            server_config(&ca, &cert, &key).map_err(|e| ControllerError::Tls(e.to_string()))?;
        // The operator channel uses the same CA and controller cert; a separate
        // acceptor keeps agent and operator sessions cleanly independent.
        let operator_tls =
            server_config(&ca, &cert, &key).map_err(|e| ControllerError::Tls(e.to_string()))?;

        let registry = Registry::new(config.max_agents);
        Ok(Controller {
            inner: Arc::new(Inner {
                config,
                registry,
                acceptor: TlsAcceptor::from(tls),
                operator_tls,
                operator_events: OnceLock::new(),
                handles: Mutex::new(HashMap::new()),
                tunnels: Mutex::new(Vec::new()),
                teardowns: Mutex::new(HashMap::new()),
                routes: Mutex::new(Vec::new()),
            }),
        })
    }

    /// Record how to tear a tunnel down (tasks to abort, resources to drop).
    fn register_teardown(
        &self,
        id: TunnelId,
        tasks: Vec<tokio::task::JoinHandle<()>>,
        resources: Vec<Box<dyn std::any::Any + Send>>,
    ) {
        self.inner.teardowns.lock().unwrap().insert(
            id,
            TunnelTeardown {
                tasks,
                _resources: resources,
            },
        );
    }

    /// Close an open tunnel: abort its tasks, drop its resources (for a TUN
    /// tunnel this removes the kernel routes with the device), remove it from
    /// the tracked set, and decrement the agent's active-tunnel count.
    ///
    /// Reverse listeners bound on the agent are removed from controller
    /// tracking here, but the agent keeps its bound socket until the session
    /// ends (there is no unbind message yet) — documented as a known limit.
    pub fn close_tunnel(&self, id: TunnelId) -> Result<(), ControllerError> {
        let removed = {
            let mut t = self.inner.tunnels.lock().unwrap();
            if let Some(pos) = t.iter().position(|x| x.id == id) {
                Some(t.remove(pos))
            } else {
                None
            }
        };
        let tunnel = removed.ok_or_else(|| ControllerError::TunnelNotFound(id.to_string()))?;

        if let Some(td) = self.inner.teardowns.lock().unwrap().remove(&id) {
            for task in &td.tasks {
                task.abort();
            }
            // Dropping td here drops `_resources` (TUN device + route manager),
            // which removes the kernel routes.
        }
        // Drop any routes this tunnel owned from the surfaced set (the kernel
        // removes them with the interface above).
        self.inner.routes.lock().unwrap().retain(|r| r.tunnel_id != id);
        self.inner.registry.decr_tunnels(tunnel.agent_id);
        info!(%id, kind = tunnel.kind, agent = %tunnel.agent_id.short(), "closed tunnel");
        Ok(())
    }

    /// Disconnect an agent: drop its mux handle so the session's writer ends and
    /// the connection tears down, and mark it disconnected in the registry. Any
    /// tunnels it still has tracked are closed first.
    ///
    /// This is the abrupt form (no on-the-wire notice to the agent). Prefer
    /// [`Controller::disconnect_agent_graceful`] when a Tokio runtime is
    /// available: it first sends the agent a [`ControlMessage::Goodbye`] so the
    /// teardown is clean and the agent stays down instead of reconnecting.
    pub fn disconnect_agent(&self, id: AgentId) -> Result<(), ControllerError> {
        let had_handle = self.inner.handles.lock().unwrap().remove(&id).is_some();
        if !had_handle {
            return Err(ControllerError::AgentNotConnected(id.to_string()));
        }
        self.finish_disconnect(id);
        info!(agent = %id.short(), "agent disconnected by operator (abrupt)");
        Ok(())
    }

    /// Gracefully disconnect an agent: send a [`ControlMessage::Goodbye`] on its
    /// control channel so the agent logs a clean shutdown (and, per the agent's
    /// policy, stays down rather than reconnecting), then tear the session down.
    ///
    /// The Goodbye is best-effort and bounded by a short timeout, so a wedged or
    /// already-gone agent can never block the teardown; in that case this falls
    /// back to the abrupt drop.
    pub async fn disconnect_agent_graceful(
        &self,
        id: AgentId,
        reason: impl Into<String>,
    ) -> Result<(), ControllerError> {
        let handle = self
            .inner
            .handles
            .lock()
            .unwrap()
            .remove(&id)
            .ok_or_else(|| ControllerError::AgentNotConnected(id.to_string()))?;
        let reason = reason.into();
        // Queue the Goodbye to the agent. The mux writer flushes queued frames
        // before the connection closes, so dropping the handle afterwards still
        // delivers it. Bounded so a stalled writer cannot hang the controller.
        match tokio::time::timeout(
            Duration::from_secs(5),
            handle.send_control(ControlMessage::Goodbye {
                reason: reason.clone(),
            }),
        )
        .await
        {
            Ok(Ok(())) => debug!(agent = %id.short(), %reason, "sent Goodbye to agent"),
            Ok(Err(e)) => {
                warn!(agent = %id.short(), error = %e, "could not send Goodbye; dropping session")
            }
            Err(_) => warn!(agent = %id.short(), "timed out sending Goodbye; dropping session"),
        }
        // Drop the handle so the session's writer ends and the connection closes.
        drop(handle);
        self.finish_disconnect(id);
        info!(agent = %id.short(), %reason, "agent disconnected by operator (graceful)");
        Ok(())
    }

    /// Shared teardown once an agent's mux handle has been removed from the map:
    /// close any tunnels belonging to the agent and mark it disconnected.
    fn finish_disconnect(&self, id: AgentId) {
        let ids: Vec<TunnelId> = self
            .inner
            .tunnels
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.agent_id == id)
            .map(|t| t.id)
            .collect();
        for tid in ids {
            let _ = self.close_tunnel(tid);
        }
        self.inner.registry.disconnect(id);
    }

    /// A point-in-time view of the registry for the CLI/TUI.
    pub fn snapshot(&self) -> RegistrySnapshot {
        self.inner.registry.snapshot()
    }

    /// The operator-opened tunnels currently tracked.
    pub fn tunnels(&self) -> Vec<ActiveTunnel> {
        self.inner.tunnels.lock().unwrap().clone()
    }

    /// Kernel routes installed for the currently-open routed TUN tunnels. Each
    /// entry is removed when its owning tunnel closes. Empty when no routed TUN
    /// tunnel is open — the controller never fabricates route entries.
    pub fn routes(&self) -> Vec<RouteView> {
        self.inner.routes.lock().unwrap().clone()
    }

    /// Insert synthetic agents and tunnels for UI previews/demos. These are NOT
    /// real registrations or real tunnels — they exist only to render the
    /// dashboard populated with example data. Never called by the live binary.
    pub fn seed_demo(&self, agents: Vec<AgentRecord>, tunnels: Vec<ActiveTunnel>) {
        for a in agents {
            self.inner.registry.register(a);
        }
        self.inner.tunnels.lock().unwrap().extend(tunnels);
    }

    /// Mark agents whose last heartbeat is older than `timeout` as stale.
    pub fn sweep_stale(&self, timeout: Duration) -> usize {
        self.inner.registry.mark_stale(timeout)
    }

    /// Open a SOCKS5 proxy on `listen` that egresses through `agent_id`.
    ///
    /// Returns the new tunnel id. The proxy runs until the process exits (the
    /// operator-facing lifecycle/teardown API is a later milestone).
    pub async fn open_socks5_tunnel(
        &self,
        agent_id: AgentId,
        listen: &str,
    ) -> Result<TunnelId, ControllerError> {
        let handle = self
            .inner
            .handles
            .lock()
            .unwrap()
            .get(&agent_id)
            .cloned()
            .ok_or_else(|| ControllerError::AgentNotConnected(agent_id.to_string()))?;

        let tunnel_id = TunnelId::new();
        handle
            .open_tunnel(tunnel_id, TunnelKind::Socks5)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;

        // Bind once so the real bound address is known and reported, then hand
        // the listener to the server (no probe-then-rebind race).
        let listener = tokio::net::TcpListener::bind(listen).await?;
        let bound = listener.local_addr()?;
        let local = bound.to_string();

        // TCP CONNECT and UDP ASSOCIATE both egress through this agent tunnel.
        // The UDP relay binds on the same IP the proxy listens on so clients
        // can reach it.
        let connector = TunnelConnector::new(handle.clone(), tunnel_id);
        let udp = Arc::new(TunnelUdpConnector::new(handle, tunnel_id));
        let server = Arc::new(
            Socks5Server::new(connector, AuthConfig::NoAuth).with_udp(udp, bound.ip()),
        );
        let stats_server = server.clone();
        let task = tokio::spawn(async move {
            if let Err(e) = server.serve_listener(listener).await {
                warn!(error = %e, "socks5 tunnel listener ended");
            }
        });

        self.inner.registry.incr_tunnels(agent_id);
        self.register_teardown(tunnel_id, vec![task], vec![]);
        let active = ActiveTunnel {
            id: tunnel_id,
            agent_id,
            kind: "socks5",
            local_endpoint: local.clone(),
            opened_at: std::time::SystemTime::now(),
            stats: Arc::new(move || stats_server.stats()),
        };
        self.inner.tunnels.lock().unwrap().push(active);
        info!(agent = %agent_id.short(), %tunnel_id, %local, "opened SOCKS5 tunnel through agent");
        Ok(tunnel_id)
    }

    /// Open a local port forward (redirector) through `agent_id`: bind `listen`
    /// on the controller host and relay every accepted connection to `target`,
    /// which is dialed from the agent (ssh -L style). Reversible; takes effect
    /// immediately and stops when the controller process ends.
    pub async fn open_forward_tunnel(
        &self,
        agent_id: AgentId,
        listen: &str,
        target: &str,
    ) -> Result<TunnelId, ControllerError> {
        use std::sync::atomic::{AtomicU64, Ordering};

        let handle = self
            .inner
            .handles
            .lock()
            .unwrap()
            .get(&agent_id)
            .cloned()
            .ok_or_else(|| ControllerError::AgentNotConnected(agent_id.to_string()))?;

        let tunnel_id = TunnelId::new();
        handle
            .open_tunnel(tunnel_id, TunnelKind::Forward)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;

        let listener = tokio::net::TcpListener::bind(listen).await?;
        let bound = listener.local_addr()?;
        let local = bound.to_string();
        let target_s = target.to_string();

        let conns = Arc::new(AtomicU64::new(0));
        let active_conns = Arc::new(AtomicU64::new(0));
        let ob = Arc::new(AtomicU64::new(0));
        let ib = Arc::new(AtomicU64::new(0));

        let accept_task = {
            let handle = handle.clone();
            let target_s = target_s.clone();
            let (conns, active_conns, ob, ib) =
                (conns.clone(), active_conns.clone(), ob.clone(), ib.clone());
            tokio::spawn(async move {
                loop {
                    let (mut sock, _peer) = match listener.accept().await {
                        Ok(v) => v,
                        Err(e) => {
                            warn!(error = %e, "forward listener ended");
                            break;
                        }
                    };
                    sock.set_nodelay(true).ok();
                    let handle = handle.clone();
                    let target_s = target_s.clone();
                    let (conns, active_conns, ob, ib) =
                        (conns.clone(), active_conns.clone(), ob.clone(), ib.clone());
                    tokio::spawn(async move {
                        conns.fetch_add(1, Ordering::Relaxed);
                        active_conns.fetch_add(1, Ordering::Relaxed);
                        match handle.open_stream(tunnel_id, target_s.clone()).await {
                            Ok(mut stream) => {
                                match tokio::io::copy_bidirectional(&mut sock, &mut stream).await {
                                    Ok((c2t, t2c)) => {
                                        ob.fetch_add(c2t, Ordering::Relaxed);
                                        ib.fetch_add(t2c, Ordering::Relaxed);
                                    }
                                    Err(e) => debug!(error = %e, "forward relay ended"),
                                }
                            }
                            Err(e) => debug!(%target_s, error = %e, "forward open_stream failed"),
                        }
                        active_conns.fetch_sub(1, Ordering::Relaxed);
                    });
                }
            })
        };

        self.inner.registry.incr_tunnels(agent_id);
        self.register_teardown(tunnel_id, vec![accept_task], vec![]);
        let (sc, sac, sob, sib) = (conns, active_conns, ob, ib);
        let active = ActiveTunnel {
            id: tunnel_id,
            agent_id,
            kind: "forward",
            local_endpoint: format!("{local} -> {target_s}"),
            opened_at: std::time::SystemTime::now(),
            stats: Arc::new(move || Socks5Stats {
                connections_total: sc.load(Ordering::Relaxed),
                connections_active: sac.load(Ordering::Relaxed),
                bytes_client_to_target: sob.load(Ordering::Relaxed),
                bytes_target_to_client: sib.load(Ordering::Relaxed),
                ..Socks5Stats::default()
            }),
        };
        self.inner.tunnels.lock().unwrap().push(active);
        info!(agent = %agent_id.short(), %tunnel_id, %local, target = %target_s, "opened forward tunnel through agent");
        Ok(tunnel_id)
    }

    /// Open a reverse listener (redirector) on `agent_id`: the agent binds
    /// `listen_on_agent` on its own network and forwards every accepted
    /// connection back through the tunnel to `forward_to`, which the controller
    /// dials. Used e.g. to catch a callback on the agent's network and bring it
    /// back to an operator-side handler. Reversible; stops when either process
    /// ends. Byte metering for reverse listeners is not yet wired (stats read 0).
    pub async fn open_listener_tunnel(
        &self,
        agent_id: AgentId,
        listen_on_agent: &str,
        forward_to: &str,
    ) -> Result<TunnelId, ControllerError> {
        let handle = self
            .inner
            .handles
            .lock()
            .unwrap()
            .get(&agent_id)
            .cloned()
            .ok_or_else(|| ControllerError::AgentNotConnected(agent_id.to_string()))?;

        let tunnel_id = TunnelId::new();
        handle
            .open_tunnel(tunnel_id, TunnelKind::Forward)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;
        handle
            .open_listener(tunnel_id, listen_on_agent, forward_to)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;

        self.inner.registry.incr_tunnels(agent_id);
        self.register_teardown(tunnel_id, vec![], vec![]);
        let active = ActiveTunnel {
            id: tunnel_id,
            agent_id,
            kind: "listener",
            local_endpoint: format!("{listen_on_agent}@agent -> {forward_to}"),
            opened_at: std::time::SystemTime::now(),
            stats: Arc::new(Socks5Stats::default),
        };
        self.inner.tunnels.lock().unwrap().push(active);
        info!(agent = %agent_id.short(), %tunnel_id, listen = %listen_on_agent, forward_to, "opened reverse listener on agent");
        Ok(tunnel_id)
    }

    /// Set up **agent-to-agent chaining** (double pivot): bind a relay port on
    /// `via_agent` that forwards to the controller's own agent listener, so a
    /// second agent deep in `via_agent`'s network — one that cannot reach the
    /// controller directly — can connect *to `via_agent`* and be relayed in as
    /// a normal agent. The downstream agent then appears in the registry and
    /// tunnels can be opened through it, reaching a third network.
    ///
    /// `listen_on_agent` is the address the upstream agent binds in its network
    /// (where the downstream agent will connect). Returns the relay tunnel id.
    pub async fn open_agent_chain(
        &self,
        via_agent: AgentId,
        listen_on_agent: &str,
    ) -> Result<TunnelId, ControllerError> {
        // Where the controller reaches its own agent listener. A wildcard bind
        // is dialed via loopback.
        let forward_to = match self.inner.config.listen.parse::<SocketAddr>() {
            Ok(sa) if sa.ip().is_unspecified() => format!("127.0.0.1:{}", sa.port()),
            Ok(sa) => sa.to_string(),
            Err(_) => self.inner.config.listen.clone(),
        };

        let handle = self
            .inner
            .handles
            .lock()
            .unwrap()
            .get(&via_agent)
            .cloned()
            .ok_or_else(|| ControllerError::AgentNotConnected(via_agent.to_string()))?;

        let tunnel_id = TunnelId::new();
        handle
            .open_tunnel(tunnel_id, TunnelKind::Forward)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;
        handle
            .open_listener(tunnel_id, listen_on_agent, forward_to.clone())
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;

        self.inner.registry.incr_tunnels(via_agent);
        self.register_teardown(tunnel_id, vec![], vec![]);
        let active = ActiveTunnel {
            id: tunnel_id,
            agent_id: via_agent,
            kind: "chain",
            local_endpoint: format!("{listen_on_agent}@agent -> controller"),
            opened_at: std::time::SystemTime::now(),
            stats: Arc::new(Socks5Stats::default),
        };
        self.inner.tunnels.lock().unwrap().push(active);
        info!(via = %via_agent.short(), %tunnel_id, listen = %listen_on_agent, %forward_to, "opened agent chain relay");
        Ok(tunnel_id)
    }

    /// Open a routed TUN tunnel through `agent_id`.
    ///
    /// Creates a local TUN interface named `if_name`, brings it up, installs a
    /// kernel route for each network in `routes` pointing at that interface
    /// (over netlink), and carries the interface's IP packets over the agent
    /// connection, where the agent's userland stack terminates them.
    ///
    /// Requires `CAP_NET_ADMIN` on the controller host. Routes bound to the
    /// interface are removed by the kernel automatically when the interface
    /// goes away (process exit). A route being installed does **not** mean its
    /// destinations are reachable; reachability is never inferred here.
    #[cfg(target_os = "linux")]
    pub async fn open_tun_tunnel(
        &self,
        agent_id: AgentId,
        if_name: &str,
        routes: &[(std::net::Ipv4Addr, u8)],
    ) -> Result<TunnelId, ControllerError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        use vyuh_routing::{ConfiguredRoute, NetlinkBackend, RouteManager};
        use vyuh_tun::{bridge_device, can_create_tun, privilege_hint, TunConfig, TunDevice};
        use vyuh_tunnel::{TunPump, TUN_DEST};

        if !can_create_tun() {
            return Err(ControllerError::Tunnel(privilege_hint().to_string()));
        }
        let handle = self
            .inner
            .handles
            .lock()
            .unwrap()
            .get(&agent_id)
            .cloned()
            .ok_or_else(|| ControllerError::AgentNotConnected(agent_id.to_string()))?;

        // Validate routes against each other before touching the OS.
        let mut route_mgr = RouteManager::new(
            NetlinkBackend::new().map_err(|e| ControllerError::Tunnel(e.to_string()))?,
        );
        let mut idxs = Vec::new();
        for (net, len) in routes {
            let idx = route_mgr
                .add(
                    ConfiguredRoute {
                        network: *net,
                        prefix_len: *len,
                        via_agent: agent_id,
                    },
                    if_name,
                )
                .map_err(|e| ControllerError::Tunnel(e.to_string()))?;
            idxs.push(idx);
        }

        // Ask the agent for a TUN tunnel and its packet stream.
        let tunnel_id = TunnelId::new();
        handle
            .open_tunnel(tunnel_id, TunnelKind::Tun)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;
        let stream = handle
            .open_stream(tunnel_id, TUN_DEST)
            .await
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;

        // Local interface.
        let mtu = 1400u32;
        let dev = Arc::new(
            TunDevice::create(&TunConfig {
                name: if_name.to_string(),
                mtu,
            })
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?,
        );
        dev.set_up()
            .map_err(|e| ControllerError::Tunnel(e.to_string()))?;
        let dev_name = dev.name().to_string();

        // Install routes; on any failure the device drop removes what was added.
        for idx in &idxs {
            route_mgr
                .install(*idx)
                .map_err(|e| ControllerError::Tunnel(format!("route install: {e}")))?;
        }

        // Bridge device <-> stream with real byte counters in both directions.
        let out_bytes = Arc::new(AtomicU64::new(0)); // interface -> agent
        let in_bytes = Arc::new(AtomicU64::new(0)); // agent -> interface
        let bridge = bridge_device(dev.clone(), mtu as usize, 256);
        let mut dev_rx = bridge.from_iface;
        let dev_tx = bridge.to_iface;

        let (pump_from_tx, pump_from_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(256);
        let (pump_to_tx, mut pump_to_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(256);

        let ob = out_bytes.clone();
        let feed_task = tokio::spawn(async move {
            while let Some(p) = dev_rx.recv().await {
                ob.fetch_add(p.len() as u64, Ordering::Relaxed);
                if pump_from_tx.send(p).await.is_err() {
                    break;
                }
            }
        });
        let ib = in_bytes.clone();
        let drain_task = tokio::spawn(async move {
            while let Some(p) = pump_to_rx.recv().await {
                ib.fetch_add(p.len() as u64, Ordering::Relaxed);
                if dev_tx.send(p).await.is_err() {
                    break;
                }
            }
        });

        let pump = TunPump::new(pump_from_rx, pump_to_tx);
        let keep_dev = dev.clone();
        let pump_task = tokio::spawn(async move {
            // Keep the route manager and device alive for the tunnel's life.
            // Aborting this task on close_tunnel drops them, removing the routes.
            let _routes = route_mgr;
            let _dev = keep_dev;
            if let Err(e) = pump.run(stream).await {
                warn!(error = %e, "tun tunnel pump ended");
            }
        });
        drop(dev);

        self.inner.registry.incr_tunnels(agent_id);
        self.register_teardown(tunnel_id, vec![feed_task, drain_task, pump_task], vec![]);
        // Record the installed routes for operator status (removed on close).
        {
            let mut tracked = self.inner.routes.lock().unwrap();
            for (net, len) in routes {
                tracked.push(RouteView {
                    network: *net,
                    prefix_len: *len,
                    dev: dev_name.clone(),
                    agent_id,
                    tunnel_id,
                    installed: true,
                });
            }
        }
        let routes_desc: Vec<String> = routes.iter().map(|(n, l)| format!("{n}/{l}")).collect();
        let local = if routes_desc.is_empty() {
            dev_name.clone()
        } else {
            format!("{dev_name} -> {}", routes_desc.join(","))
        };
        let (ob, ib) = (out_bytes, in_bytes);
        let active = ActiveTunnel {
            id: tunnel_id,
            agent_id,
            kind: "tun",
            local_endpoint: local.clone(),
            opened_at: std::time::SystemTime::now(),
            stats: Arc::new(move || Socks5Stats {
                connections_total: 0,
                connections_active: 0,
                connections_failed: 0,
                bytes_client_to_target: ob.load(Ordering::Relaxed),
                bytes_target_to_client: ib.load(Ordering::Relaxed),
                ..Socks5Stats::default()
            }),
        };
        self.inner.tunnels.lock().unwrap().push(active);
        info!(agent = %agent_id.short(), %tunnel_id, %local, "opened TUN tunnel through agent");
        Ok(tunnel_id)
    }

    /// Run the accept loop until the process is cancelled. Each connection is
    /// handled on its own task so one agent cannot block others.
    pub async fn run(&self) -> Result<(), ControllerError> {
        let addr: SocketAddr = self
            .inner
            .config
            .listen
            .parse()
            .map_err(|e| ControllerError::Config(format!("listen addr: {e}")))?;
        let listener = TcpListener::bind(addr).await?;
        info!(%addr, "controller listening for agents");

        // Start the operator team server alongside the agent listener when a
        // listen address is configured.
        if self.inner.config.operator_listen.is_some() {
            let this = self.clone();
            tokio::spawn(async move {
                if let Err(e) = this.run_operator_server().await {
                    warn!(error = %e, "operator team server stopped");
                }
            });
        }

        loop {
            let (tcp, peer) = match listener.accept().await {
                Ok(x) => x,
                Err(e) => {
                    warn!(error = %e, "accept failed");
                    continue;
                }
            };
            let this = self.clone();
            tokio::spawn(async move {
                if let Err(e) = this.handle_connection(tcp, peer).await {
                    warn!(%peer, error = %e, "agent connection ended with error");
                }
            });
        }
    }

    async fn handle_connection(
        &self,
        tcp: tokio::net::TcpStream,
        peer: SocketAddr,
    ) -> Result<(), ControllerError> {
        // Mutually-authenticated TLS handshake; a missing/untrusted client
        // certificate fails here before any application data is read.
        let tls = self.inner.acceptor.accept(tcp).await?;
        let peer_cn = {
            let (_io, server_conn) = tls.get_ref();
            server_conn
                .peer_certificates()
                .and_then(vyuh_transport::leaf_common_name)
        };
        info!(%peer, cn = ?peer_cn, "tls handshake complete (mutual auth)");

        // Run the whole session over the mux (control + tunnel streams).
        let mut mux = Mux::start(tls, Role::Controller);
        let handle = mux.handle();
        let mut control = mux
            .take_control()
            .expect("control receiver available once");
        // Serve agent-initiated streams (reverse listeners): the controller
        // dials each stream's operator-side target and relays.
        if let Some(incoming) = mux.take_incoming() {
            tokio::spawn(vyuh_tunnel::serve_egress(incoming));
        }

        // The first control message must be Hello.
        let hello = match control.recv().await {
            Some(ControlMessage::Hello(h)) => h,
            other => {
                warn!(%peer, ?other, "first control message was not Hello; dropping");
                return Ok(());
            }
        };

        match self.admit(&hello, peer, peer_cn.as_deref()).await {
            Ok((session_id, ack)) => {
                let agent_id = hello.agent_id;
                handle
                    .send_control(ControlMessage::HelloAck(ack))
                    .await
                    .map_err(|e| ControllerError::Tls(e.to_string()))?;
                self.inner
                    .handles
                    .lock()
                    .unwrap()
                    .insert(agent_id, handle.clone());
                info!(%peer, agent = %agent_id.short(), %session_id, "agent admitted");
                self.emit_event(vyuh_protocol::OperatorEvent::AgentConnected {
                    agent_id,
                    hostname: hello.metadata.hostname.clone(),
                });

                self.control_loop(&handle, agent_id, &mut control).await;

                self.inner.handles.lock().unwrap().remove(&agent_id);
                self.inner.registry.disconnect(agent_id);
                self.emit_event(vyuh_protocol::OperatorEvent::AgentDisconnected { agent_id });
                info!(agent = %agent_id.short(), "agent session ended");
            }
            Err(reject) => {
                warn!(%peer, reason = ?reject.reason, "agent rejected");
                let _ = handle.send_control(ControlMessage::AuthReject(reject)).await;
            }
        }
        Ok(())
    }

    /// Service control-plane messages for one agent until the connection ends.
    async fn control_loop(
        &self,
        handle: &MuxHandle,
        agent_id: AgentId,
        control: &mut tokio::sync::mpsc::Receiver<ControlMessage>,
    ) {
        while let Some(ctrl) = control.recv().await {
            match ctrl {
                ControlMessage::Heartbeat { token } => {
                    self.inner.registry.touch(agent_id);
                    if handle
                        .send_control(ControlMessage::HeartbeatAck { token })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                ControlMessage::MetadataUpdate(meta) => {
                    self.inner.registry.update_metadata(agent_id, meta);
                }
                ControlMessage::Goodbye { reason } => {
                    info!(agent = %agent_id.short(), %reason, "agent said goodbye");
                    break;
                }
                other => {
                    warn!(agent = %agent_id.short(), ?other, "unexpected control message");
                }
            }
        }
    }

    /// Decide whether to admit an agent and, if so, register it.
    async fn admit(
        &self,
        hello: &Hello,
        peer: SocketAddr,
        peer_cn: Option<&str>,
    ) -> Result<(SessionId, HelloAck), AuthReject> {
        use vyuh_core::{VersionCompatibility, PROTOCOL_VERSION};
        use vyuh_protocol::message::AuthRejectReason;

        // Identity binding: the certificate CN must equal the AgentId the
        // agent claims. mTLS alone only proves the peer holds *some* CA-issued
        // certificate; this prevents one enrolled agent impersonating another.
        let claimed = hello.agent_id.to_string();
        match peer_cn {
            Some(cn) if cn == claimed => {}
            Some(cn) => {
                return Err(AuthReject {
                    reason: AuthRejectReason::CertificateMismatch,
                    detail: format!(
                        "certificate CN '{cn}' does not match claimed agent id '{claimed}'"
                    ),
                });
            }
            None => {
                return Err(AuthReject {
                    reason: AuthRejectReason::CertificateMismatch,
                    detail: "peer certificate has no usable Common Name".to_string(),
                });
            }
        }

        let compat = PROTOCOL_VERSION.compatibility(&hello.protocol_version);
        if !compat.is_usable() {
            return Err(AuthReject {
                reason: AuthRejectReason::VersionIncompatible,
                detail: format!(
                    "controller speaks {PROTOCOL_VERSION}, agent speaks {}",
                    hello.protocol_version
                ),
            });
        }
        if let VersionCompatibility::Degraded { .. } = compat {
            warn!(
                agent = %hello.agent_id.short(),
                "protocol minor mismatch; continuing in degraded mode"
            );
        }

        let session_id = SessionId::new();
        let registered = self.inner.registry.register(AgentRecord {
            agent_id: hello.agent_id,
            session_id,
            metadata: hello.metadata.clone(),
            status: AgentStatus::Connected,
            connected_addr: peer,
            last_heartbeat: SystemTime::now(),
            connected_at: SystemTime::now(),
            label: None,
            group: None,
            active_tunnels: 0,
        });
        if !registered {
            return Err(AuthReject {
                reason: AuthRejectReason::ControllerFull,
                detail: format!("agent limit ({}) reached", self.inner.config.max_agents),
            });
        }

        Ok((
            session_id,
            HelloAck {
                session_id,
                controller_version: PROTOCOL_VERSION,
                heartbeat_interval_secs: self.inner.config.heartbeat_interval_secs,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyuh_config::TlsPaths;
    use vyuh_transport::generate_dev_pki;

    /// Build a controller from an in-memory dev PKI (no network, no accept
    /// loop) so the teardown API contract can be unit-tested directly.
    fn test_controller() -> Controller {
        let pki = generate_dev_pki(&["localhost".into()]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str, b: &str| {
            let path = dir.path().join(n);
            std::fs::write(&path, b).unwrap();
            path
        };
        let cfg = ControllerConfig {
            listen: "127.0.0.1:0".into(),
            tls: TlsPaths {
                ca_cert: p("ca.pem", &pki.ca_cert_pem),
                cert: p("ctrl.pem", &pki.controller_cert_pem),
                key: p("ctrl.key", &pki.controller_key_pem),
            },
            heartbeat_interval_secs: 15,
            max_agents: 16,
            operator_listen: None,
        };
        // Keep the tempdir alive for the controller's lifetime by leaking it;
        // the process is short-lived under `cargo test`.
        std::mem::forget(dir);
        Controller::new(cfg).unwrap()
    }

    #[test]
    fn abrupt_disconnect_of_unknown_agent_errors() {
        let c = test_controller();
        let err = c.disconnect_agent(AgentId::new()).unwrap_err();
        assert!(matches!(err, ControllerError::AgentNotConnected(_)));
    }

    #[tokio::test]
    async fn graceful_disconnect_of_unknown_agent_errors() {
        let c = test_controller();
        let err = c
            .disconnect_agent_graceful(AgentId::new(), "test")
            .await
            .unwrap_err();
        assert!(matches!(err, ControllerError::AgentNotConnected(_)));
    }

    #[test]
    fn close_unknown_tunnel_errors() {
        let c = test_controller();
        let err = c.close_tunnel(TunnelId::new()).unwrap_err();
        assert!(matches!(err, ControllerError::TunnelNotFound(_)));
    }
}
