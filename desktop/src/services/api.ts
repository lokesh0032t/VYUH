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
};
