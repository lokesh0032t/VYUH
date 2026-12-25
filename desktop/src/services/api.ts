// Service layer: the single boundary between UI and backend.
// Inside Tauri it calls Rust commands via IPC; under plain Vite (browser
// preview / screenshots) it falls back to the mock mirror. UI components never
// import mocks or `invoke` directly — only this module.

import type {
  Agent,
  ClusterStatus,
  DiagnosticCheck,
  EventItem,
  MetricPoint,
  MonitorSeries,
  Route,
  SystemStats,
  Topology,
  Tunnel,
  DataSource,
  LiveStatus,
  ConnectParams,
  GeneratePkiParams,
  GeneratePkiResult,
  GenerateAgentParams,
  GenerateAgentResult,
  ProxyParams,
  ProxyStatus,
  ReverseListener,
  AgentChainLink,
} from "@/types";
import * as mock from "./mock";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const api = await import("@tauri-apps/api/core");
  return api.invoke<T>(cmd, args);
}

// Browser-side rolling history so the Monitor charts work in preview too.
const HIST_CAP = 120;
const hist = {
  cpu: [] as MetricPoint[],
  mem: [] as MetricPoint[],
  net_rx: [] as MetricPoint[],
  net_tx: [] as MetricPoint[],
  thr_rx: [] as MetricPoint[],
  thr_tx: [] as MetricPoint[],
};
function push(series: MetricPoint[], t: number, v: number) {
  series.push({ t, v });
  if (series.length > HIST_CAP) series.splice(0, series.length - HIST_CAP);
}

export const api = {
  async getDataSource(): Promise<DataSource> {
    return isTauri() ? invoke<DataSource>("get_data_source") : "demo";
  },
  async setDataSource(source: DataSource): Promise<DataSource> {
    return isTauri() ? invoke<DataSource>("set_data_source", { source }) : source;
  },
  async getClusterStatus(): Promise<ClusterStatus> {
    return isTauri() ? invoke<ClusterStatus>("get_cluster_status") : mock.mockCluster();
  },
  async listAgents(): Promise<Agent[]> {
    return isTauri() ? invoke<Agent[]>("list_agents") : mock.mockAgents();
  },
  async getAgent(id: string): Promise<Agent | null> {
    if (isTauri()) return invoke<Agent | null>("get_agent", { id });
    return mock.mockAgents().find((a) => a.id === id || a.full_id === id) ?? null;
  },
  async listTunnels(): Promise<Tunnel[]> {
    return isTauri() ? invoke<Tunnel[]>("list_tunnels") : mock.mockTunnels();
  },
  async listRoutes(): Promise<Route[]> {
    return isTauri() ? invoke<Route[]>("list_routes") : mock.mockRoutes();
  },
  async listEvents(): Promise<EventItem[]> {
    return isTauri() ? invoke<EventItem[]>("list_events") : mock.mockEvents();
  },
  async getTopology(): Promise<Topology> {
    return isTauri() ? invoke<Topology>("get_topology") : mock.mockTopology();
  },
  async getDiagnostics(): Promise<DiagnosticCheck[]> {
    return isTauri() ? invoke<DiagnosticCheck[]>("get_diagnostics") : mock.mockDiagnostics();
  },
  async getSystemStats(): Promise<SystemStats> {
    if (isTauri()) return invoke<SystemStats>("get_system_stats");
    const s = mock.mockSystemStats();
    const t = Date.now();
    push(hist.cpu, t, Math.round(s.cpu_pct * 10) / 10);
    push(hist.mem, t, Math.round(s.mem_pct * 10) / 10);
    push(hist.net_rx, t, s.net_rx_bps);
    push(hist.net_tx, t, s.net_tx_bps);
    const tun = mock.mockTunnels();
    const txBase = tun.reduce((a, x) => a + x.bytes_tx, 0) / 600;
    const rxBase = tun.reduce((a, x) => a + x.bytes_rx, 0) / 600;
    const w = ((t / 500) % 20) / 20;
    push(hist.thr_rx, t, rxBase * (0.85 + w * 0.3));
    push(hist.thr_tx, t, txBase * (0.85 + w * 0.3));
    return s;
  },
  async getMonitorSeries(): Promise<MonitorSeries> {
    if (isTauri()) return invoke<MonitorSeries>("get_monitor_series");
    return {
      source: "demo",
      cpu: [...hist.cpu],
      mem: [...hist.mem],
      net_rx: [...hist.net_rx],
      net_tx: [...hist.net_tx],
      throughput_rx: [...hist.thr_rx],
      throughput_tx: [...hist.thr_tx],
    };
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

  // ---- Tooling commands (frontend placeholders) ----
  // These invoke Rust commands that are not implemented yet. Under plain Vite
  // (browser preview / screenshots) they return clearly-labeled demonstration
  // results so the forms are navigable; the native `live` build will replace
  // each with a real backend call.

  async generatePki(params: GeneratePkiParams): Promise<GeneratePkiResult> {
    if (isTauri()) return invoke<GeneratePkiResult>("generate_pki", { params });
    const dir = params.outputDir.replace(/\/+$/, "") || "./pki";
    const clients = Array.from({ length: Math.max(0, params.clientCount) }, (_, i) => `${dir}/client-${i + 1}.pem`);
    return { files: [`${dir}/ca.pem`, `${dir}/ca.key`, `${dir}/controller.pem`, `${dir}/controller.key`, ...clients] };
  },

  async generateAgentConfig(params: GenerateAgentParams): Promise<GenerateAgentResult> {
    if (isTauri()) return invoke<GenerateAgentResult>("generate_agent_config", { params });
    return { path: params.outputPath || "./agent-config.toml", bytes: 1842 };
  },

  async startSocks5(params: ProxyParams): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("start_socks5", { params });
    return { running: true, listen: `${params.listen}:${params.port}`, connections: 0, bytes_in: 0, bytes_out: 0 };
  },
  async stopSocks5(): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("stop_socks5");
    return { running: false, listen: "", connections: 0, bytes_in: 0, bytes_out: 0 };
  },

  async startHttpProxy(params: ProxyParams): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("start_http_proxy", { params });
    return { running: true, listen: `${params.listen}:${params.port}`, connections: 0, bytes_in: 0, bytes_out: 0 };
  },
  async stopHttpProxy(): Promise<ProxyStatus> {
    if (isTauri()) return invoke<ProxyStatus>("stop_http_proxy");
    return { running: false, listen: "", connections: 0, bytes_in: 0, bytes_out: 0 };
  },

  async createReverseListener(p: { nodeId: string; nodeName: string; remoteBind: string; forwardTo: string }): Promise<ReverseListener> {
    if (isTauri()) return invoke<ReverseListener>("create_reverse_listener", { nodeId: p.nodeId, remoteBind: p.remoteBind, forwardTo: p.forwardTo });
    return {
      id: Math.random().toString(36).slice(2, 8),
      node_id: p.nodeId,
      node_name: p.nodeName,
      remote_bind: p.remoteBind,
      forward_to: p.forwardTo,
      connections: 0,
    };
  },
  async closeReverseListener(id: string): Promise<void> {
    if (isTauri()) return invoke<void>("close_reverse_listener", { id });
  },

  async createAgentChain(p: { upstreamId: string; upstreamName: string; downstreamId: string; downstreamName: string }): Promise<AgentChainLink> {
    if (isTauri()) return invoke<AgentChainLink>("create_agent_chain", { upstreamId: p.upstreamId, downstreamId: p.downstreamId });
    return {
      id: Math.random().toString(36).slice(2, 8),
      upstream_id: p.upstreamId,
      upstream_name: p.upstreamName,
      downstream_id: p.downstreamId,
      downstream_name: p.downstreamName,
      hops: 2,
    };
  },
};
