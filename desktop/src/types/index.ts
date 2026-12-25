// TypeScript mirror of the Rust DTO contract (src-tauri/src/dto.rs).

export interface ClusterStatus {
  controller_online: boolean;
  controller_addr: string;
  controller_version: string;
  agents_total: number;
  agents_online: number;
  tunnels_active: number;
  routes_installed: number;
  uptime_secs: number;
}

export interface InterfaceDto {
  name: string;
  addresses: string[];
  is_up: boolean;
  is_loopback: boolean;
  mtu: number | null;
}

export type AgentStatus = "online" | "stale" | "offline";

export interface Agent {
  id: string;
  full_id: string;
  name: string;
  hostname: string;
  os: string;
  os_label: string;
  arch: string;
  os_version: string | null;
  agent_version: string;
  status: AgentStatus;
  primary_ip: string | null;
  connected_addr: string;
  uptime_secs: number;
  last_seen_secs: number;
  label: string | null;
  group: string | null;
  active_tunnels: number;
  interfaces: InterfaceDto[];
  routed_networks: string[];
}

export type TunnelKind = "socks5" | "tun";
export type TunnelState =
  | "requested"
  | "opening"
  | "active"
  | "degraded"
  | "closing"
  | "closed"
  | "failed";

export interface Tunnel {
  id: string;
  full_id: string;
  agent_id: string;
  agent_name: string;
  kind: TunnelKind;
  state: TunnelState;
  local_endpoint: string | null;
  remote_endpoint: string | null;
  bytes_tx: number;
  bytes_rx: number;
  connections_opened: number;
  connections_failed: number;
  duration_secs: number;
  health: "healthy" | "degraded" | "down";
}

export interface Route {
  id: string;
  network: string;
  gateway: string;
  agent_id: string;
  agent_name: string;
  dev: string;
  kind: string;
  install: "installed" | "not_installed" | "failed";
  reach: "configured" | "verified" | "unreachable";
  conflict: boolean;
}

export type Severity = "info" | "warn" | "error";

export interface EventItem {
  id: string;
  at_ms: number;
  severity: Severity;
  component: string;
  message: string;
  agent_id: string | null;
  tunnel_id: string | null;
}

export interface MetricPoint {
  t: number;
  v: number;
}

export interface SystemStats {
  available: boolean;
  cpu_pct: number;
  mem_used_mb: number;
  mem_total_mb: number;
  mem_pct: number;
  net_rx_bps: number;
  net_tx_bps: number;
}

export interface MonitorSeries {
  cpu: MetricPoint[];
  mem: MetricPoint[];
  net_rx: MetricPoint[];
  net_tx: MetricPoint[];
  throughput_rx: MetricPoint[];
  throughput_tx: MetricPoint[];
}

export interface TopoNode {
  id: string;
  kind: "operator" | "controller" | "agent" | "network";
  label: string;
  sub: string | null;
  status: "online" | "offline" | "neutral";
  os: string | null;
}

export interface TopoEdge {
  id: string;
  source: string;
  target: string;
  kind: "tunnel" | "route" | "offline";
  label: string | null;
}

export interface Topology {
  nodes: TopoNode[];
  edges: TopoEdge[];
}

export interface DiagnosticCheck {
  id: string;
  category: string;
  name: string;
  status: "ok" | "warn" | "error" | "unknown";
  detail: string;
}

export type ScreenId =
  | "overview"
  | "agents"
  | "tunnels"
  | "routes"
  | "topology"
  | "monitor"
  | "logs"
  | "diagnostics"
  | "generate_pki"
  | "generate_agent"
  | "socks5"
  | "http_proxy"
  | "reverse_listener"
  | "agent_chain"
  | "configuration"
  | "settings"
  | "help";

// ---- Tooling DTOs (frontend placeholders; wired to Rust commands later) ----

export interface GeneratePkiParams {
  outputDir: string;
  commonName: string;
  validityDays: number;
  clientCount: number;
}

export interface GeneratePkiResult {
  files: string[];
}

export interface GenerateAgentParams {
  caCert: string;
  caKey: string;
  serverAddr: string;
  serverName: string;
  outputPath: string;
}

export interface GenerateAgentResult {
  path: string;
  bytes: number;
}

// Compile a standalone agent binary with certs + controller address baked in.
export interface BuildAgentParams {
  caCert: string;
  caKey: string;
  serverAddr: string;
  serverName: string;
  target: "linux" | "windows";
  outputPath: string;
  /** Folder holding the Vyuh source; empty lets the backend look for it. */
  srcRoot: string;
}

export interface BuildAgentResult {
  path: string;
  bytes: number;
  target: string;
  agentId: string;
}

export interface ProxyParams {
  listen: string;
  port: number;
  authEnabled: boolean;
  username: string;
  password: string;
}

export interface ProxyStatus {
  running: boolean;
  listen: string;
  connections: number;
  bytes_in: number;
  bytes_out: number;
}

export interface ReverseListener {
  id: string;
  node_id: string;
  node_name: string;
  remote_bind: string;
  forward_to: string;
  connections: number;
}

export interface AgentChainLink {
  id: string;
  upstream_id: string;
  upstream_name: string;
  downstream_id: string;
  downstream_name: string;
  hops: number;
}

export interface LiveStatus {
  feature: boolean; // built with the `live` feature?
  connected: boolean;
  listen: string;
  agents: number;
}

export interface ConnectParams {
  listen: string;
  ca_cert: string;
  cert: string;
  key: string;
  max_agents?: number;
  heartbeat_secs?: number;
}

/** Defaults for the Connect card that match the app's embedded controller. */
export interface ConnectDefaults {
  listen: string;
  ca_cert: string;
  cert: string;
  key: string;
}
