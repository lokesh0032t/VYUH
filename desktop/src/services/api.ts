// Service layer: the single boundary between UI and backend. It calls the Rust
// commands via Tauri IPC; there is no demo/mock data. Under plain Vite (browser
// preview with no Tauri runtime) reads return empty "not connected" values so
// the shell is navigable, and actions throw a clear error. UI components never
// call `invoke` directly — only this module.

import type {
  Agent,
  ClusterStatus,
  DiagnosticCheck,
  EventItem,
  MonitorSeries,
  Route,
  SystemStats,
  Topology,
  Tunnel,
  LiveStatus,
  ConnectParams,
  GeneratePkiParams,
  GeneratePkiResult,
  GenerateAgentParams,
  GenerateAgentResult,
  BuildAgentParams,
  BuildAgentResult,
  ProxyParams,
  ProxyStatus,
  ReverseListener,
  AgentChainLink,
  ConnectDefaults,
} from "@/types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const api = await import("@tauri-apps/api/core");
  return api.invoke<T>(cmd, args);
}

/// Read a value from the backend, or a "not connected" fallback in browser preview.
function read<T>(cmd: string, fallback: T, args?: Record<string, unknown>): Promise<T> {
  return isTauri() ? invoke<T>(cmd, args) : Promise.resolve(fallback);
}

const disconnectedCluster: ClusterStatus = {
  controller_online: false,
  controller_addr: "\u2014",
  controller_version: "",
  agents_total: 0,
  agents_online: 0,
  tunnels_active: 0,
  routes_installed: 0,
  uptime_secs: 0,
};

const emptySeries: MonitorSeries = {
  cpu: [],
  mem: [],
  net_rx: [],
  net_tx: [],
  throughput_rx: [],
  throughput_tx: [],
};

const stoppedProxy: ProxyStatus = {
  running: false,
  listen: "",
  connections: 0,
  bytes_in: 0,
  bytes_out: 0,
};

const unavailableStats: SystemStats = {
  available: false,
  cpu_pct: 0,
  mem_used_mb: 0,
  mem_total_mb: 0,
  mem_pct: 0,
  net_rx_bps: 0,
  net_tx_bps: 0,
};

export const api = {
  async getClusterStatus(): Promise<ClusterStatus> {
    return read<ClusterStatus>("get_cluster_status", disconnectedCluster);
  },
  async listAgents(): Promise<Agent[]> {
    return read<Agent[]>("list_agents", []);
  },
  async getAgent(id: string): Promise<Agent | null> {
    return read<Agent | null>("get_agent", null, { id });
  },
  async listTunnels(): Promise<Tunnel[]> {
    return read<Tunnel[]>("list_tunnels", []);
  },
  async listRoutes(): Promise<Route[]> {
    return read<Route[]>("list_routes", []);
  },
  async listEvents(): Promise<EventItem[]> {
    return read<EventItem[]>("list_events", []);
  },
  async getTopology(): Promise<Topology> {
    return read<Topology>("get_topology", { nodes: [], edges: [] });
  },
  async getDiagnostics(): Promise<DiagnosticCheck[]> {
    return read<DiagnosticCheck[]>("get_diagnostics", []);
  },
  async getSystemStats(): Promise<SystemStats> {
    return read<SystemStats>("get_system_stats", unavailableStats);
  },
  async getMonitorSeries(): Promise<MonitorSeries> {
    return read<MonitorSeries>("get_monitor_series", emptySeries);
  },

  async getLiveStatus(): Promise<LiveStatus> {
    if (isTauri()) return invoke<LiveStatus>("get_live_status");
    return { feature: false, connected: false, listen: "", agents: 0 };
  },
  async connectController(params: ConnectParams): Promise<LiveStatus> {
    if (isTauri()) return invoke<LiveStatus>("connect_controller", { params });
    throw new Error("Controller connection is only available in the native desktop app built with the `live` feature.");
  },
  async disconnectController(): Promise<LiveStatus> {
    if (isTauri()) return invoke<LiveStatus>("disconnect_controller");
    return { feature: false, connected: false, listen: "", agents: 0 };
  },
  async createTunnel(p: { agentId: string; kind: "socks5" | "tun"; bind: string; cidr: string }): Promise<string> {
    if (isTauri()) return invoke<string>("create_tunnel", { agentId: p.agentId, kind: p.kind, bind: p.bind, cidr: p.cidr });
    throw new Error("Tunnel creation requires the native app connected to a live controller.");
  },
  async tunnelActionSupported(): Promise<boolean> {
    if (isTauri()) return invoke<boolean>("tunnel_action_supported");
    return false;
  },
  async closeTunnel(tunnelId: string): Promise<void> {
    if (isTauri()) return invoke<void>("close_tunnel", { tunnelId });
    throw new Error("Tunnel teardown requires the native app connected to a live controller.");
  },
  async disconnectAgent(agentId: string): Promise<void> {
    if (isTauri()) return invoke<void>("disconnect_agent", { agentId });
    throw new Error("Agent termination requires the native app connected to a live controller.");
  },

  // ---- Operator tooling ----
  // These call real Rust commands (live build). In browser preview (no Tauri
  // runtime) they throw a clear error rather than fabricate a result.

  async generatePki(params: GeneratePkiParams): Promise<GeneratePkiResult> {
    if (isTauri()) return invoke<GeneratePkiResult>("generate_pki", { params });
    throw new Error(NATIVE_ONLY);
  },

  async generateAgentConfig(params: GenerateAgentParams): Promise<GenerateAgentResult> {
    if (isTauri()) return invoke<GenerateAgentResult>("generate_agent_config", { params });
    throw new Error(NATIVE_ONLY);
  },

  async buildAgentBinary(params: BuildAgentParams): Promise<BuildAgentResult> {
    if (isTauri()) return invoke<BuildAgentResult>("build_agent_binary", { params });
    throw new Error(NATIVE_ONLY);
  },

  /** The Vyuh source folder found on this machine; rejects if there is none. */
  async findAgentSource(): Promise<string> {
    if (isTauri()) return invoke<string>("find_agent_source");
    throw new Error(NATIVE_ONLY);
  },

  async startSocks5(params: ProxyParams): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("start_socks5", { params });
    throw new Error(NATIVE_ONLY);
  },
  async stopSocks5(): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("stop_socks5");
    throw new Error(NATIVE_ONLY);
  },
  async getSocks5Status(): Promise<ProxyStatus> {
    return read<ProxyStatus>("get_socks5_status", stoppedProxy);
  },

  async startHttpProxy(params: ProxyParams): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("start_http_proxy", { params });
    throw new Error(NATIVE_ONLY);
  },
  async stopHttpProxy(): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("stop_http_proxy");
    throw new Error(NATIVE_ONLY);
  },
  async getHttpProxyStatus(): Promise<ProxyStatus> {
    return read<ProxyStatus>("get_http_proxy_status", stoppedProxy);
  },

  /// Export log rows to a file on disk; returns the absolute path written.
  async exportLogs(rows: EventItem[], format: "json" | "csv" = "json"): Promise<string> {
    if (isTauri()) return invoke<string>("export_logs", { rows, format });
    throw new Error("Log export is only available in the native VYUH desktop app.");
  },

  /// Connection defaults matching the embedded controller this app auto-starts.
  async getConnectDefaults(): Promise<ConnectDefaults> {
    return read<ConnectDefaults>("get_connect_defaults", {
      listen: "127.0.0.1:11601",
      ca_cert: "",
      cert: "",
      key: "",
    });
  },

  async createReverseListener(p: { nodeId: string; nodeName: string; remoteBind: string; forwardTo: string }): Promise<ReverseListener> {
    if (isTauri()) return invoke<ReverseListener>("create_reverse_listener", { nodeId: p.nodeId, remoteBind: p.remoteBind, forwardTo: p.forwardTo });
    throw new Error(NATIVE_ONLY);
  },
  async closeReverseListener(id: string): Promise<void> {
    if (isTauri()) return invoke<void>("close_reverse_listener", { id });
  },

  async createAgentChain(p: { upstreamId: string; upstreamName: string; downstreamId: string; downstreamName: string }): Promise<AgentChainLink> {
    if (isTauri()) return invoke<AgentChainLink>("create_agent_chain", { upstreamId: p.upstreamId, downstreamId: p.downstreamId });
    throw new Error(NATIVE_ONLY);
  },
};

const NATIVE_ONLY = "This action is only available in the native VYUH desktop app.";
