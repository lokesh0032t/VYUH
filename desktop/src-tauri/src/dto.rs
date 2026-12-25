//! Data-transfer objects: the serde contract between the Rust backend and the
//! React frontend. These mirror the shapes of the real Vyuh domain types
//! (`vyuh_core`, `vyuh_monitoring`, `vyuh_controller`) so that switching the
//! provider from demo data to a live controller requires no frontend change.

use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct ClusterStatus {
    pub controller_online: bool,
    pub controller_addr: String,
    pub controller_version: String,
    pub agents_total: u32,
    pub agents_online: u32,
    pub tunnels_active: u32,
    pub routes_installed: u32,
    /// Controller process uptime in seconds.
    pub uptime_secs: u64,
}

#[derive(Serialize, Clone)]
pub struct InterfaceDto {
    pub name: String,
    pub addresses: Vec<String>, // "10.10.10.5/24"
    pub is_up: bool,
    pub is_loopback: bool,
    pub mtu: Option<u32>,
}

#[derive(Serialize, Clone)]
pub struct AgentDto {
    pub id: String,      // short form, e.g. "agent-1a2b3c4d"
    pub full_id: String, // full uuid
    pub name: String,    // display label, e.g. "Agent-01"
    pub hostname: String,
    pub os: String,       // "linux" | "windows" | "darwin"
    pub os_label: String, // "Linux (x86_64)"
    pub arch: String,
    pub os_version: Option<String>,
    pub agent_version: String,
    pub status: String, // "online" | "stale" | "offline"
    pub primary_ip: Option<String>,
    pub connected_addr: String,
    pub uptime_secs: u64,
    pub last_seen_secs: u64,
    pub label: Option<String>,
    pub group: Option<String>,
    pub active_tunnels: u32,
    pub interfaces: Vec<InterfaceDto>,
    pub routed_networks: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct TunnelDto {
    pub id: String, // "T-001"
    pub full_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub kind: String,  // "socks5" | "tun"
    pub state: String, // "active" | "opening" | "degraded" | "closing" | "closed" | "failed" | "requested"
    pub local_endpoint: Option<String>,
    pub remote_endpoint: Option<String>,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    pub connections_opened: u64,
    pub connections_failed: u64,
    pub duration_secs: u64,
    pub health: String, // "healthy" | "degraded" | "down"
}

#[derive(Serialize, Clone)]
pub struct RouteDto {
    pub id: String,
    pub network: String, // "10.10.10.0/24"
    pub gateway: String,
    pub agent_id: String,
    pub agent_name: String,
    pub dev: String,
    pub kind: String,    // "tun" | "static"
    pub install: String, // "installed" | "not_installed" | "failed"
    pub reach: String,   // "configured" | "verified" | "unreachable"
    pub conflict: bool,
}

#[derive(Serialize, Clone)]
pub struct EventDto {
    pub id: String,
    pub at_ms: u64,
    pub severity: String, // "info" | "warn" | "error"
    pub component: String,
    pub message: String,
    pub agent_id: Option<String>,
    pub tunnel_id: Option<String>,
}

/// A single point in a rolling time series (epoch millis + value).
#[derive(Serialize, Clone, Copy)]
pub struct MetricPoint {
    pub t: u64,
    pub v: f64,
}

#[derive(Serialize, Clone)]
pub struct SystemStats {
    /// Whether these are real host metrics (`/proc`) or unavailable.
    pub available: bool,
    pub cpu_pct: f64,
    pub mem_used_mb: f64,
    pub mem_total_mb: f64,
    pub mem_pct: f64,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
}

#[derive(Serialize, Clone)]
pub struct MonitorSeries {
    pub cpu: Vec<MetricPoint>,
    pub mem: Vec<MetricPoint>,
    pub net_rx: Vec<MetricPoint>,
    pub net_tx: Vec<MetricPoint>,
    /// Aggregate throughput across all tunnels (bytes/s), demo when not live.
    pub throughput_rx: Vec<MetricPoint>,
    pub throughput_tx: Vec<MetricPoint>,
}

#[derive(Serialize, Clone)]
pub struct TopoNode {
    pub id: String,
    pub kind: String, // "operator" | "controller" | "agent" | "network"
    pub label: String,
    pub sub: Option<String>,
    pub status: String, // "online" | "offline" | "neutral"
    pub os: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct TopoEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub kind: String, // "tunnel" | "route" | "offline"
    pub label: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct Topology {
    pub nodes: Vec<TopoNode>,
    pub edges: Vec<TopoEdge>,
}

#[derive(Serialize, Clone)]
pub struct DiagnosticCheck {
    pub id: String,
    pub category: String,
    pub name: String,
    pub status: String, // "ok" | "warn" | "error" | "unknown"
    pub detail: String,
}

// ---- Tooling DTOs (PKI / agent config / proxies / listeners / chains) -------
// These mirror the frontend's `src/types/index.ts` tooling shapes so the native
// `live` build fulfils the exact contract the demo/browser mock returns.

/// Result of `generate_pki`: the absolute paths of every file written.
#[derive(Serialize, Clone)]
pub struct GeneratePkiResult {
    pub files: Vec<String>,
}

/// Result of `generate_agent_config`: the bundle path and its size in bytes.
#[derive(Serialize, Clone)]
pub struct GenerateAgentResult {
    pub path: String,
    pub bytes: u64,
}

/// Result of `build_agent_binary`: the compiled standalone agent executable.
#[derive(Serialize, Clone)]
pub struct BuildAgentResult {
    pub path: String,
    pub bytes: u64,
    pub target: String,
    pub agent_id: String,
}

/// Live status of a standalone proxy (SOCKS5 or HTTP CONNECT) started from the
/// desktop app. Byte/connection counters come from the server's real atomics.
#[derive(Serialize, Clone)]
pub struct ProxyStatus {
    pub running: bool,
    pub listen: String,
    pub connections: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// A reverse (agent-bound) listener opened through the controller.
#[derive(Serialize, Clone)]
pub struct ReverseListener {
    pub id: String,
    pub node_id: String,
    pub node_name: String,
    pub remote_bind: String,
    pub forward_to: String,
    pub connections: u64,
}

/// An agent-to-agent chain (double pivot) relay opened through the controller.
#[derive(Serialize, Clone)]
pub struct AgentChainLink {
    pub id: String,
    pub upstream_id: String,
    pub upstream_name: String,
    pub downstream_id: String,
    pub downstream_name: String,
    pub hops: u32,
}
