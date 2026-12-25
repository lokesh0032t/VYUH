//! Live controller integration (compiled only with `--features live`).
//!
//! Embeds a real `vyuh_controller::Controller`: binds the mTLS listener, accepts
//! agents, and maps the controller's `snapshot()` / `tunnels()` into the same
//! DTOs the demo provider produces — so the frontend contract is identical.
//!
//! Only operations the controller actually exposes are wired here:
//!   - read agents / tunnels / cluster status
//!   - open SOCKS5 tunnel  (Controller::open_socks5_tunnel)
//!   - open TUN tunnel     (Controller::open_tun_tunnel, Linux)
//! The controller has no teardown API yet (close tunnel / remove route /
//! terminate agent); those are reported as unsupported rather than faked.

use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tokio::runtime::Runtime;

use vyuh_config::{ControllerConfig, TlsPaths};
use vyuh_controller::{AgentStatus, Controller, RegistrySnapshot};
use vyuh_core::AgentId;

use crate::dto::*;

#[derive(Deserialize, Clone)]
pub struct ConnectParams {
    pub listen: String,
    pub ca_cert: String,
    pub cert: String,
    pub key: String,
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    #[serde(default = "default_heartbeat")]
    pub heartbeat_secs: u64,
}
fn default_max_agents() -> usize {
    64
}
fn default_heartbeat() -> u64 {
    15
}

struct Live {
    controller: Controller,
    rt: Runtime,
    listen: String,
    started: SystemTime,
    /// Previous aggregate byte totals for throughput-rate computation.
    thr_prev: Mutex<Option<(SystemTime, u64, u64)>>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// Holds the optional live controller. Thread-safe; cloneable state lives in Arc.
pub struct LiveState {
    inner: Mutex<Option<Live>>,
}

impl LiveState {
    pub fn new() -> Self {
        install_log_capture();
        LiveState { inner: Mutex::new(None) }
    }

    /// Aggregate throughput (rx_bps, tx_bps) across all live tunnels, computed
    /// from the real byte counters differenced over wall-clock time. Returns
    /// (0,0) when not connected or on the first sample.
    pub fn throughput(&self) -> (f64, f64) {
        let guard = self.inner.lock().unwrap();
        let live = match guard.as_ref() {
            Some(l) => l,
            None => return (0.0, 0.0),
        };
        let (mut tx, mut rx) = (0u64, 0u64);
        for t in live.controller.tunnels() {
            let s = t.stats();
            tx = tx.saturating_add(s.bytes_client_to_target);
            rx = rx.saturating_add(s.bytes_target_to_client);
        }
        let now = SystemTime::now();
        let mut prev = live.thr_prev.lock().unwrap();
        let out = match *prev {
            Some((pt, ptx, prx)) => {
                let dt = now.duration_since(pt).unwrap_or_default().as_secs_f64().max(0.001);
                ((rx.saturating_sub(prx)) as f64 / dt, (tx.saturating_sub(ptx)) as f64 / dt)
            }
            None => (0.0, 0.0),
        };
        *prev = Some((now, tx, rx));
        out
    }

    /// Recent controller log records (newest first), captured live from the
    /// `tracing` stream the embedded controller emits. Mapped to the same
    /// EventDto the Logs screen consumes.
    pub fn logs(&self) -> Vec<EventDto> {
        let buf = match LOG_BUFFER.get() {
            Some(b) => b,
            None => return Vec::new(),
        };
        let b = buf.lock().unwrap();
        b.iter()
            .rev()
            .map(|r| EventDto {
                id: r.id.clone(),
                at_ms: r.at_ms,
                severity: r.severity.clone(),
                component: r.component.clone(),
                message: r.message.clone(),
                agent_id: r.agent_id.clone(),
                tunnel_id: r.tunnel_id.clone(),
            })
            .collect()
    }

    pub fn is_connected(&self) -> bool {
        self.inner.lock().unwrap().is_some()
    }

    /// Build the controller from params, start its accept loop + stale sweep.
    pub fn connect(&self, p: ConnectParams) -> Result<(), String> {
        let cfg = ControllerConfig {
            listen: p.listen.clone(),
            tls: TlsPaths {
                ca_cert: p.ca_cert.into(),
                cert: p.cert.into(),
                key: p.key.into(),
            },
            heartbeat_interval_secs: p.heartbeat_secs,
            max_agents: p.max_agents,
            operator_listen: None,
        };
        let controller = Controller::new(cfg).map_err(|e| e.to_string())?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;

        // Accept loop.
        let c_run = controller.clone();
        rt.spawn(async move {
            if let Err(e) = c_run.run().await {
                tracing::warn!(error = %e, "controller accept loop ended");
            }
        });
        // Periodic liveness sweep.
        let c_sweep = controller.clone();
        rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            loop {
                tick.tick().await;
                c_sweep.sweep_stale(Duration::from_secs(30));
            }
        });

        *self.inner.lock().unwrap() = Some(Live {
            controller,
            rt,
            listen: p.listen,
            started: SystemTime::now(),
            thr_prev: Mutex::new(None),
        });
        Ok(())
    }

    pub fn disconnect(&self) {
        // Dropping Live drops the runtime, aborting the accept loop + sweeps.
        *self.inner.lock().unwrap() = None;
    }

    /// Optionally auto-connect at startup from environment variables. Useful for
    /// headless/automated launch and for operators who pre-provision PKI.
    /// Returns true if a controller was connected.
    pub fn try_env_connect(&self) -> bool {
        let listen = match std::env::var("VYUH_CONTROLLER_LISTEN") {
            Ok(v) if !v.is_empty() => v,
            _ => return false,
        };
        let params = ConnectParams {
            listen,
            ca_cert: std::env::var("VYUH_CA").unwrap_or_default(),
            cert: std::env::var("VYUH_CERT").unwrap_or_default(),
            key: std::env::var("VYUH_KEY").unwrap_or_default(),
            max_agents: std::env::var("VYUH_MAX_AGENTS").ok().and_then(|v| v.parse().ok()).unwrap_or(64),
            heartbeat_secs: 15,
        };
        match self.connect(params) {
            Ok(()) => {
                tracing::info!("auto-connected controller from environment");
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "env auto-connect failed");
                false
            }
        }
    }

    /// Auto-start an embedded controller at launch using a dev PKI kept in
    /// `~/.vyuh` (generated on first run). This is what lets the GUI work
    /// end-to-end without the operator running `vyuh controller` separately.
    /// `VYUH_CONTROLLER_LISTEN` overrides the default listen address. Returns
    /// true if a controller was started. Skipped when one is already connected.
    pub fn auto_start(&self) -> bool {
        if self.is_connected() {
            return false;
        }
        let listen = std::env::var("VYUH_CONTROLLER_LISTEN")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "127.0.0.1:11601".to_string());
        let dir = crate::tooling::default_pki_dir();
        let (ca, cert, key) = match crate::tooling::ensure_dev_pki(&dir) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %e, "auto-start: dev PKI setup failed");
                return false;
            }
        };
        let params = ConnectParams {
            listen,
            ca_cert: ca,
            cert,
            key,
            max_agents: 64,
            heartbeat_secs: 15,
        };
        match self.connect(params) {
            Ok(()) => {
                tracing::info!(pki = %dir.display(), "auto-started embedded controller");
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "auto-start: controller connect failed");
                false
            }
        }
    }

    fn with<T>(&self, f: impl FnOnce(&Live) -> T) -> Option<T> {
        self.inner.lock().unwrap().as_ref().map(f)
    }

    // ---- reads ----

    pub fn agents(&self) -> Option<Vec<AgentDto>> {
        self.with(|l| map_agents(&l.controller.snapshot()))
    }

    pub fn tunnels(&self) -> Option<Vec<TunnelDto>> {
        self.with(|l| map_tunnels(l))
    }

    pub fn cluster(&self) -> Option<ClusterStatus> {
        self.with(|l| {
            let snap = l.controller.snapshot();
            let online = snap.agents.iter().filter(|a| a.status == AgentStatus::Connected).count() as u32;
            ClusterStatus {
                controller_online: true,
                controller_addr: l.listen.clone(),
                controller_version: env!("CARGO_PKG_VERSION").into(),
                agents_total: snap.agents.len() as u32,
                agents_online: online,
                tunnels_active: l.controller.tunnels().len() as u32,
                routes_installed: l.controller.routes().iter().filter(|r| r.installed).count() as u32,
                uptime_secs: l.started.elapsed().map(|d| d.as_secs()).unwrap_or(0),
            }
        })
    }

    pub fn topology(&self) -> Option<(Vec<TopoNode>, Vec<TopoEdge>)> {
        self.with(|l| {
            let snap = l.controller.snapshot();
            let mut nodes = vec![
                TopoNode { id: "operator".into(), kind: "operator".into(), label: "Operator".into(), sub: None, status: "online".into(), os: None },
                TopoNode { id: "controller".into(), kind: "controller".into(), label: "VYUH Controller".into(), sub: Some(l.listen.clone()), status: "online".into(), os: None },
            ];
            let mut edges = vec![TopoEdge { id: "e-op-ctrl".into(), source: "operator".into(), target: "controller".into(), kind: "tunnel".into(), label: Some("mTLS".into()) }];
            for a in &snap.agents {
                let id = a.agent_id.short();
                let online = a.status == AgentStatus::Connected;
                let ip = a
                    .metadata
                    .interfaces
                    .iter()
                    .filter(|i| !i.is_loopback)
                    .flat_map(|i| i.addresses.iter())
                    .map(|c| c.addr.to_string())
                    .next()
                    .unwrap_or_default();
                nodes.push(TopoNode {
                    id: id.clone(),
                    kind: "agent".into(),
                    label: a.label.clone().unwrap_or_else(|| a.metadata.hostname.clone()),
                    sub: Some(format!("{ip} ({})", a.metadata.platform.os)),
                    status: if online { "online".into() } else { "offline".into() },
                    os: Some(a.metadata.platform.os.clone()),
                });
                edges.push(TopoEdge {
                    id: format!("e-ctrl-{id}"),
                    source: "controller".into(),
                    target: id,
                    kind: if online { "tunnel".into() } else { "offline".into() },
                    label: if online { None } else { Some("offline".into()) },
                });
            }
            (nodes, edges)
        })
    }

    /// Full ids of the tunnels the controller currently tracks. Used by the
    /// teardown e2e check; also a cheap way to count the registry.
    pub fn tunnel_ids(&self) -> Vec<String> {
        self.with(|l| l.controller.tunnels().iter().map(|t| t.id.to_string()).collect())
            .unwrap_or_default()
    }

    /// Full ids of currently-registered agents (teardown e2e check / counting).
    pub fn agent_ids(&self) -> Vec<String> {
        self.with(|l| l.controller.snapshot().agents.iter().map(|a| a.agent_id.to_string()).collect())
            .unwrap_or_default()
    }

    pub fn status(&self) -> LiveStatus {
        match self.with(|l| (l.listen.clone(), l.controller.snapshot().agents.len())) {
            Some((listen, n)) => LiveStatus { connected: true, listen, agents: n as u32 },
            None => LiveStatus { connected: false, listen: String::new(), agents: 0 },
        }
    }

    // ---- actions (only what the controller supports) ----

    pub fn open_tunnel(&self, agent_id: &str, kind: &str, bind: &str, cidr: &str) -> Result<String, String> {
        let mut guard = self.inner.lock().unwrap();
        let live = guard.as_mut().ok_or("no controller connected")?;
        let aid = resolve_agent(&live.controller.snapshot(), agent_id).ok_or("agent not found")?;
        match kind {
            "socks5" => {
                let id = live
                    .rt
                    .block_on(live.controller.open_socks5_tunnel(aid, bind))
                    .map_err(|e| e.to_string())?;
                Ok(id.short())
            }
            "tun" => {
                #[cfg(target_os = "linux")]
                {
                    let (net, prefix) = parse_cidr(cidr).ok_or("invalid CIDR")?;
                    let if_name = "vyuh-tun";
                    let id = live
                        .rt
                        .block_on(live.controller.open_tun_tunnel(aid, if_name, &[(net, prefix)]))
                        .map_err(|e| e.to_string())?;
                    Ok(id.short())
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = cidr;
                    Err("TUN tunnels are supported on Linux controllers only".into())
                }
            }
            other => Err(format!("unknown tunnel kind '{other}'")),
        }
    }

    /// Close a tunnel by id (accepts the DTO `full_id` or the short form).
    /// Aborts the tunnel's tasks and, for TUN, drops the device + routes.
    pub fn close_tunnel(&self, tunnel_id: &str) -> Result<(), String> {
        let guard = self.inner.lock().unwrap();
        let live = guard.as_ref().ok_or("no controller connected")?;
        let tid = live
            .controller
            .tunnels()
            .iter()
            .find(|t| t.id.to_string() == tunnel_id || t.id.short() == tunnel_id)
            .map(|t| t.id)
            .ok_or("tunnel not found")?;
        live.controller.close_tunnel(tid).map_err(|e| e.to_string())
    }

    /// Disconnect an agent by id (accepts the DTO `full_id` or the short form):
    /// closes its tunnels, then ends the session.
    ///
    /// Uses the *graceful* teardown: the controller sends the agent a
    /// `Goodbye` on its control channel, which the agent treats as terminal and
    /// does **not** reconnect from. The abrupt drop alone only closed the mux
    /// handle, so the agent's reconnect loop would re-register on the same
    /// socket seconds later and the UI showed it bouncing back Online — the
    /// "Terminate agent does nothing" bug. The Goodbye is bounded by a short
    /// timeout, so a wedged agent still can't hang the call.
    pub fn disconnect_agent(&self, agent_id: &str) -> Result<(), String> {
        let guard = self.inner.lock().unwrap();
        let live = guard.as_ref().ok_or("no controller connected")?;
        let aid = resolve_agent(&live.controller.snapshot(), agent_id).ok_or("agent not found")?;
        live.rt
            .block_on(live.controller.disconnect_agent_graceful(aid, "terminated by operator"))
            .map_err(|e| e.to_string())
    }

    /// Kernel routes installed for the open routed TUN tunnels, mapped to the
    /// RouteDto the Routes screen consumes. Empty when no routed TUN tunnel is
    /// open — genuine controller state, never fabricated.
    pub fn routes(&self) -> Option<Vec<RouteDto>> {
        self.with(|l| {
            let snap = l.controller.snapshot();
            let name_of = |aid: &AgentId| {
                snap.agents
                    .iter()
                    .find(|a| &a.agent_id == aid)
                    .map(|a| a.label.clone().unwrap_or_else(|| a.metadata.hostname.clone()))
                    .unwrap_or_else(|| aid.short())
            };
            let raw = l.controller.routes();
            // A destination routed through more than one distinct agent is a
            // conflict (traffic could take the wrong pivot).
            let mut dtos: Vec<RouteDto> = raw
                .iter()
                .map(|r| RouteDto {
                    id: format!("{}-{}/{}", r.tunnel_id.short(), r.network, r.prefix_len),
                    network: format!("{}/{}", r.network, r.prefix_len),
                    gateway: r.dev.clone(),
                    agent_id: r.agent_id.short(),
                    agent_name: name_of(&r.agent_id),
                    dev: r.dev.clone(),
                    kind: "tun".into(),
                    install: if r.installed { "installed".into() } else { "failed".into() },
                    // Reachability is never inferred — a route being installed
                    // does not prove the destination is reachable.
                    reach: "configured".into(),
                    conflict: false,
                })
                .collect();
            for i in 0..dtos.len() {
                let clash = dtos
                    .iter()
                    .any(|o| o.network == dtos[i].network && o.agent_id != dtos[i].agent_id);
                dtos[i].conflict = clash;
            }
            dtos
        })
    }

    // ---- reverse listeners & agent chaining -------------------------------

    /// Open a reverse (agent-bound) listener: the selected agent binds
    /// `remote_bind` in its own network and relays each accepted connection
    /// back to `forward_to` (an operator-side address). Returns the new
    /// listener descriptor.
    pub fn open_reverse_listener(
        &self,
        node_id: &str,
        remote_bind: &str,
        forward_to: &str,
    ) -> Result<ReverseListener, String> {
        let mut guard = self.inner.lock().unwrap();
        let live = guard.as_mut().ok_or("no controller connected")?;
        let snap = live.controller.snapshot();
        let aid = resolve_agent(&snap, node_id).ok_or("agent not found")?;
        let node_name = agent_name(&snap, &aid);
        let tid = live
            .rt
            .block_on(live.controller.open_listener_tunnel(aid, remote_bind, forward_to))
            .map_err(|e| e.to_string())?;
        Ok(ReverseListener {
            id: tid.short(),
            node_id: aid.short(),
            node_name,
            remote_bind: remote_bind.to_string(),
            forward_to: forward_to.to_string(),
            // Reverse-listener bytes are not metered yet (controller stats = 0).
            connections: 0,
        })
    }

    /// Close a reverse listener (or any tunnel) by its id — accepts the short
    /// or full id form, same as `close_tunnel`.
    pub fn close_reverse_listener(&self, id: &str) -> Result<(), String> {
        self.close_tunnel(id)
    }

    /// Set up agent-to-agent chaining (double pivot): the upstream agent binds
    /// a relay port that forwards back to the controller's own agent listener,
    /// so a downstream agent — one that cannot reach the controller directly —
    /// can connect through the upstream and register as a normal agent.
    ///
    /// The frontend supplies only the two agents; the upstream relay is bound
    /// on `0.0.0.0:<controller-port>` so a downstream agent configured for the
    /// same controller port reaches it.
    pub fn open_agent_chain(
        &self,
        upstream_id: &str,
        downstream_id: &str,
    ) -> Result<AgentChainLink, String> {
        let mut guard = self.inner.lock().unwrap();
        let live = guard.as_mut().ok_or("no controller connected")?;
        let snap = live.controller.snapshot();
        let up = resolve_agent(&snap, upstream_id).ok_or("upstream agent not found")?;
        let upstream_name = agent_name(&snap, &up);
        // Downstream may not have registered yet; fall back to the given id.
        let (downstream_disp_id, downstream_name) = match resolve_agent(&snap, downstream_id) {
            Some(d) => (d.short(), agent_name(&snap, &d)),
            None => (downstream_id.to_string(), downstream_id.to_string()),
        };

        let port = live.listen.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(11601);
        let listen_on_agent = format!("0.0.0.0:{port}");

        let tid = live
            .rt
            .block_on(live.controller.open_agent_chain(up, &listen_on_agent))
            .map_err(|e| e.to_string())?;
        Ok(AgentChainLink {
            id: tid.short(),
            upstream_id: up.short(),
            upstream_name,
            downstream_id: downstream_disp_id,
            downstream_name,
            hops: 2,
        })
    }
}

#[derive(serde::Serialize)]
pub struct LiveStatus {
    pub connected: bool,
    pub listen: String,
    pub agents: u32,
}

// ---- mapping helpers ----

fn resolve_agent(snap: &RegistrySnapshot, id: &str) -> Option<AgentId> {
    snap.agents
        .iter()
        .find(|a| a.agent_id.short() == id || a.agent_id.to_string() == id)
        .map(|a| a.agent_id)
}

/// Display name for an agent: its operator label, else its hostname, else the
/// short id.
fn agent_name(snap: &RegistrySnapshot, aid: &AgentId) -> String {
    snap.agents
        .iter()
        .find(|a| &a.agent_id == aid)
        .map(|a| a.label.clone().unwrap_or_else(|| a.metadata.hostname.clone()))
        .unwrap_or_else(|| aid.short())
}

fn status_str(s: AgentStatus) -> &'static str {
    match s {
        AgentStatus::Connected => "online",
        AgentStatus::Stale => "stale",
        AgentStatus::Disconnected => "offline",
    }
}

fn os_label(os: &str, arch: &str) -> String {
    let pretty = match os {
        "linux" => "Linux",
        "windows" => "Windows",
        "macos" | "darwin" => "macOS",
        other => other,
    };
    format!("{pretty} ({arch})")
}

fn secs_since(t: SystemTime) -> u64 {
    t.elapsed().map(|d| d.as_secs()).unwrap_or(0)
}

fn map_agents(snap: &RegistrySnapshot) -> Vec<AgentDto> {
    snap.agents
        .iter()
        .map(|r| {
            let m = &r.metadata;
            let interfaces: Vec<InterfaceDto> = m
                .interfaces
                .iter()
                .map(|i| InterfaceDto {
                    name: i.name.clone(),
                    addresses: i.addresses.iter().map(|c| format!("{}/{}", c.addr, c.prefix_len)).collect(),
                    is_up: i.is_up,
                    is_loopback: i.is_loopback,
                    mtu: i.mtu,
                })
                .collect();
            let primary_ip = m
                .interfaces
                .iter()
                .filter(|i| !i.is_loopback)
                .flat_map(|i| i.addresses.iter())
                .map(|c| c.addr.to_string())
                .next();
            AgentDto {
                id: r.agent_id.short(),
                full_id: r.agent_id.to_string(),
                name: r.label.clone().unwrap_or_else(|| r.agent_id.short()),
                hostname: m.hostname.clone(),
                os: m.platform.os.clone(),
                os_label: os_label(&m.platform.os, &m.platform.arch),
                arch: m.platform.arch.clone(),
                os_version: m.platform.version.clone(),
                agent_version: m.agent_version.clone(),
                status: status_str(r.status).into(),
                primary_ip,
                connected_addr: r.connected_addr.to_string(),
                uptime_secs: if r.status == AgentStatus::Disconnected { 0 } else { secs_since(r.connected_at) },
                last_seen_secs: secs_since(r.last_heartbeat),
                label: r.label.clone(),
                group: r.group.clone(),
                active_tunnels: r.active_tunnels,
                interfaces,
                routed_networks: vec![],
            }
        })
        .collect()
}

fn map_tunnels(l: &Live) -> Vec<TunnelDto> {
    let snap = l.controller.snapshot();
    let name_of = |aid: &AgentId| {
        snap.agents
            .iter()
            .find(|a| &a.agent_id == aid)
            .map(|a| a.label.clone().unwrap_or_else(|| a.metadata.hostname.clone()))
            .unwrap_or_else(|| aid.short())
    };
    l.controller
        .tunnels()
        .iter()
        .map(|t| {
            let s = t.stats();
            let remote = if t.kind == "tun" {
                t.local_endpoint.split("-> ").nth(1).map(|x| x.to_string())
            } else {
                Some("egress via agent".to_string())
            };
            TunnelDto {
                id: t.id.short(),
                full_id: t.id.to_string(),
                agent_id: t.agent_id.short(),
                agent_name: name_of(&t.agent_id),
                kind: t.kind.to_string(),
                state: "active".into(),
                local_endpoint: Some(t.local_endpoint.clone()),
                remote_endpoint: remote,
                bytes_tx: s.bytes_client_to_target,
                bytes_rx: s.bytes_target_to_client,
                connections_opened: s.connections_total,
                connections_failed: s.connections_failed,
                duration_secs: t.duration().as_secs(),
                health: "healthy".into(),
            }
        })
        .collect()
}

fn parse_cidr(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (ip, len) = s.split_once('/')?;
    Some((ip.trim().parse().ok()?, len.trim().parse().ok()?))
}

// ---- live log capture -------------------------------------------------------
// The desktop app owns the process's tracing subscriber, so we install a layer
// that captures the embedded controller's real log records into a bounded ring
// buffer. The Logs screen reads these (via `list_events` in live mode) — they
// are genuine controller output, not fabricated entries.

struct LogRecord {
    id: String,
    at_ms: u64,
    severity: String, // "info" | "warn" | "error"
    component: String,
    message: String,
    agent_id: Option<String>,
    tunnel_id: Option<String>,
}

const LOG_CAP: usize = 500;
static LOG_BUFFER: OnceLock<Arc<Mutex<VecDeque<LogRecord>>>> = OnceLock::new();
static LOG_SEQ: OnceLock<Mutex<u64>> = OnceLock::new();
static INSTALLED: OnceLock<()> = OnceLock::new();

#[derive(Default)]
struct FieldVisitor {
    message: String,
    agent: Option<String>,
    tunnel: Option<String>,
}

impl tracing::field::Visit for FieldVisitor {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.put(field.name(), value.to_string());
    }
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let v = format!("{value:?}");
        // tracing wraps string Display/Debug values in quotes — strip them.
        let v = v.trim_matches('"').to_string();
        self.put(field.name(), v);
    }
}

impl FieldVisitor {
    fn put(&mut self, name: &str, value: String) {
        match name {
            "message" => self.message = value,
            "agent" | "agent_id" => self.agent = Some(value),
            "id" | "tunnel" | "tunnel_id" => self.tunnel = Some(value),
            _ => {}
        }
    }
}

struct CaptureLayer;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CaptureLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: tracing_subscriber::layer::Context<'_, S>) {
        let meta = event.metadata();
        let mut v = FieldVisitor::default();
        event.record(&mut v);
        let severity = match *meta.level() {
            tracing::Level::ERROR => "error",
            tracing::Level::WARN => "warn",
            _ => "info",
        };
        // Short component name: last path segment of the target.
        let component = meta.target().rsplit("::").next().unwrap_or(meta.target()).to_string();
        let seq = {
            let m = LOG_SEQ.get_or_init(|| Mutex::new(0));
            let mut g = m.lock().unwrap();
            *g += 1;
            *g
        };
        let rec = LogRecord {
            id: format!("log-{seq}"),
            at_ms: now_ms(),
            severity: severity.to_string(),
            component,
            message: if v.message.is_empty() { meta.name().to_string() } else { v.message },
            agent_id: v.agent,
            tunnel_id: v.tunnel,
        };
        if let Some(buf) = LOG_BUFFER.get() {
            let mut b = buf.lock().unwrap();
            if b.len() >= LOG_CAP {
                b.pop_front();
            }
            b.push_back(rec);
        }
    }
}

/// Install the tracing subscriber with the capture layer, once per process.
/// Also keeps a stdout fmt layer so normal logging still works.
pub fn install_log_capture() {
    LOG_BUFFER.get_or_init(|| Arc::new(Mutex::new(VecDeque::with_capacity(LOG_CAP + 1))));
    INSTALLED.get_or_init(|| {
        use tracing_subscriber::prelude::*;
        let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            tracing_subscriber::EnvFilter::new("info,vyuh_controller=debug,vyuh_tunnel=info,vyuh_agent=info")
        });
        let fmt = tracing_subscriber::fmt::layer().with_target(true);
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(fmt)
            .with(CaptureLayer)
            .try_init();
    });
}
