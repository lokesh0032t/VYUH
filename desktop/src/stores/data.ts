import { create } from "zustand";
import { api } from "@/services/api";
import type {
  Agent,
  ClusterStatus,
  DataSource,
  DiagnosticCheck,
  EventItem,
  MonitorSeries,
  Route,
  SystemStats,
  Topology,
  Tunnel,
} from "@/types";

interface DataState {
  source: DataSource;
  cluster: ClusterStatus | null;
  agents: Agent[];
  tunnels: Tunnel[];
  routes: Route[];
  events: EventItem[];
  topology: Topology | null;
  diagnostics: DiagnosticCheck[];
  stats: SystemStats | null;
  series: MonitorSeries | null;
  loaded: boolean;
  lastUpdated: number;
  refreshSlow: () => Promise<void>;
  refreshFast: () => Promise<void>;
  setSource: (s: DataSource) => Promise<void>;
}

export const useDataStore = create<DataState>((set, get) => ({
  source: "demo",
  cluster: null,
  agents: [],
  tunnels: [],
  routes: [],
  events: [],
  topology: null,
  diagnostics: [],
  stats: null,
  series: null,
  loaded: false,
  lastUpdated: 0,

  // Topology / routes / diagnostics / events change less often.
  refreshSlow: async () => {
    const [source, agents, routes, events, topology, diagnostics] = await Promise.all([
      api.getDataSource(),
      api.listAgents(),
      api.listRoutes(),
      api.listEvents(),
      api.getTopology(),
      api.getDiagnostics(),
    ]);
    set({ source, agents, routes, events, topology, diagnostics });
  },

  // Cluster status, tunnels (traffic), host stats + series tick every second.
  refreshFast: async () => {
    const [cluster, tunnels, stats] = await Promise.all([
      api.getClusterStatus(),
      api.listTunnels(),
      api.getSystemStats(),
    ]);
    const series = await api.getMonitorSeries();
    set({ cluster, tunnels, stats, series, loaded: true, lastUpdated: Date.now() });
  },

  setSource: async (s) => {
    await api.setDataSource(s);
    set({ source: s });
    await get().refreshSlow();
    await get().refreshFast();
  },
}));
