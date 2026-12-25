import { create } from "zustand";
import { api } from "@/services/api";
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
} from "@/types";

interface DataState {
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
}

export const useDataStore = create<DataState>((set) => ({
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
    const [agents, routes, events, topology, diagnostics] = await Promise.all([
      api.listAgents(),
      api.listRoutes(),
      api.listEvents(),
      api.getTopology(),
      api.getDiagnostics(),
    ]);
    set({ agents, routes, events, topology, diagnostics });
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
}));
