// Browser-preview mock. Mirrors the Rust demo provider (src-tauri/src/demo.rs)
// so the UI runs identically under `vite dev` (no Tauri) for previews and
// screenshots. The real desktop build serves this same shape from Rust, with
// REAL host metrics from /proc. Always labeled source: "demo".

import type {
  Agent,
  ClusterStatus,
  DiagnosticCheck,
  EventItem,
  Route,
  SystemStats,
  Topology,
  Tunnel,
} from "@/types";

const START = Date.now();

export const mockAgents = (): Agent[] => [
  {
    id: "agent-1a2b3c4d",
    full_id: "1a2b3c4d-0000-4000-8000-000000000001",
    name: "Agent-01",
    hostname: "pivot-linux",
    os: "linux",
    os_label: "Linux (x86_64)",
    arch: "x86_64",
    os_version: "Ubuntu 24.04 LTS",
    agent_version: "0.1.0",
    status: "online",
    primary_ip: "10.10.10.5",
    connected_addr: "10.10.10.5:51022",
    uptime_secs: 4320 + Math.floor((Date.now() - START) / 1000),
    last_seen_secs: 4,
    label: "Agent-01",
    group: "edge",
    active_tunnels: 2,
    interfaces: [
      { name: "eth0", addresses: ["10.10.10.5/24"], is_up: true, is_loopback: false, mtu: 1500 },
      { name: "tun0", addresses: ["10.20.0.1/24"], is_up: true, is_loopback: false, mtu: 1500 },
      { name: "lo", addresses: ["127.0.0.1/8"], is_up: true, is_loopback: true, mtu: 65536 },
    ],
    routed_networks: ["10.10.10.0/24"],
  },
  {
    id: "agent-2b3c4d5e",
    full_id: "2b3c4d5e-0000-4000-8000-000000000002",
    name: "Agent-02",
    hostname: "win-pivot",
    os: "windows",
    os_label: "Windows (x86_64)",
    arch: "x86_64",
    os_version: "Windows 11 Pro 23H2",
    agent_version: "0.1.0",
    status: "online",
    primary_ip: "10.10.20.8",
    connected_addr: "10.10.20.8:49610",
    uptime_secs: 2760 + Math.floor((Date.now() - START) / 1000),
    last_seen_secs: 2,
    label: "Agent-02",
    group: "corp",
    active_tunnels: 2,
    interfaces: [
      { name: "Ethernet0", addresses: ["10.10.20.8/24"], is_up: true, is_loopback: false, mtu: 1500 },
      { name: "tun1", addresses: ["10.20.1.1/24"], is_up: true, is_loopback: false, mtu: 1500 },
    ],
    routed_networks: ["172.16.5.0/24", "192.168.50.0/24"],
  },
  {
    id: "agent-3c4d5e6f",
    full_id: "3c4d5e6f-0000-4000-8000-000000000003",
    name: "Agent-03",
    hostname: "lab-pivot",
    os: "linux",
    os_label: "Linux (aarch64)",
    arch: "aarch64",
    os_version: "Debian 12",
    agent_version: "0.1.0",
    status: "offline",
    primary_ip: "10.10.30.7",
    connected_addr: "10.10.30.7:0",
    uptime_secs: 0,
    last_seen_secs: 720,
    label: "Agent-03",
    group: "lab",
    active_tunnels: 0,
    interfaces: [{ name: "eth0", addresses: ["10.10.30.7/24"], is_up: false, is_loopback: false, mtu: 1500 }],
    routed_networks: [],
  },
];

export const mockTunnels = (): Tunnel[] => {
  const j = Math.floor(Date.now() / 1000) % 97;
  const mk = (
    id: string,
    agent_id: string,
    agent_name: string,
    kind: "socks5" | "tun",
    base: number,
    dur: number,
    local: string,
    remote: string
  ): Tunnel => ({
    id,
    full_id: `${id}-full`,
    agent_id,
    agent_name,
    kind,
    state: "active",
    local_endpoint: local,
    remote_endpoint: remote,
    bytes_tx: base + j * 2048,
    bytes_rx: Math.floor((base * 7) / 10) + j * 1024,
    connections_opened: 14 + j,
    connections_failed: 0,
    duration_secs: dur + (Math.floor(Date.now() / 1000) % 60),
    health: "healthy",
  });
  return [
    mk("T-001", "agent-1a2b3c4d", "Agent-01", "socks5", 4_200_000, 720, "127.0.0.1:1080", "egress via agent"),
    mk("T-002", "agent-1a2b3c4d", "Agent-01", "tun", 6_800_000, 1680, "10.20.0.1:0", "10.10.10.0/24"),
    mk("T-003", "agent-2b3c4d5e", "Agent-02", "tun", 3_100_000, 1140, "10.20.1.1:0", "172.16.5.0/24"),
    mk("T-004", "agent-2b3c4d5e", "Agent-02", "socks5", 1_900_000, 660, "127.0.0.1:1081", "egress via agent"),
  ];
};

export const mockRoutes = (): Route[] => [
  { id: "R-001", network: "10.10.10.0/24", gateway: "vyuh-tun", agent_id: "agent-1a2b3c4d", agent_name: "Agent-01", dev: "tun0", kind: "tun", install: "installed", reach: "verified", conflict: false },
  { id: "R-002", network: "172.16.5.0/24", gateway: "vyuh-tun", agent_id: "agent-2b3c4d5e", agent_name: "Agent-02", dev: "tun1", kind: "tun", install: "installed", reach: "verified", conflict: false },
  { id: "R-003", network: "192.168.50.0/24", gateway: "vyuh-tun", agent_id: "agent-2b3c4d5e", agent_name: "Agent-02", dev: "tun1", kind: "tun", install: "installed", reach: "configured", conflict: false },
];

export const mockEvents = (): EventItem[] => {
  const base = Date.now();
  const rows: [number, EventItem["severity"], string, string, string | null, string | null][] = [
    [12_000, "info", "tunnel", "Tunnel T-001 traffic ↑ 1.2 MB", "agent-1a2b3c4d", "T-001"],
    [78_000, "info", "agent", "Agent-01 heartbeat", "agent-1a2b3c4d", null],
    [240_000, "info", "routing", "Route added: 10.10.10.0/24", "agent-1a2b3c4d", null],
    [390_000, "info", "tunnel", "Tunnel T-003 established", "agent-2b3c4d5e", "T-003"],
    [520_000, "error", "agent", "Agent-03 disconnected", "agent-3c4d5e6f", null],
    [640_000, "warn", "tunnel", "Tunnel T-004 degraded, retrying", "agent-2b3c4d5e", "T-004"],
    [900_000, "info", "controller", "Controller accepted agent win-pivot", "agent-2b3c4d5e", null],
    [1_200_000, "info", "tunnel", "Tunnel T-002 established", "agent-1a2b3c4d", "T-002"],
    [1_500_000, "warn", "routing", "Route 192.168.50.0/24 reachability: configured (unverified)", "agent-2b3c4d5e", null],
    [1_800_000, "info", "controller", "mTLS handshake with pivot-linux", "agent-1a2b3c4d", null],
  ];
  return rows.map(([ago, severity, component, message, agent_id, tunnel_id], i) => ({
    id: `E-${String(i + 1).padStart(4, "0")}`,
    at_ms: base - ago,
    severity,
    component,
    message,
    agent_id,
    tunnel_id,
  }));
};

export const mockCluster = (): ClusterStatus => {
  const a = mockAgents();
  return {
    source: "demo",
    controller_online: true,
    controller_addr: "10.10.14.23:8443",
    controller_version: "0.1.0",
    agents_total: a.length,
    agents_online: a.filter((x) => x.status === "online").length,
    tunnels_active: mockTunnels().length,
    routes_installed: mockRoutes().filter((r) => r.install === "installed").length,
    uptime_secs: 4320 + Math.floor((Date.now() - START) / 1000),
  };
};

export const mockTopology = (): Topology => {
  const agents = mockAgents();
  const nodes: Topology["nodes"] = [
    { id: "operator", kind: "operator", label: "Operator", sub: "10.10.14.23", status: "online", os: null },
    { id: "controller", kind: "controller", label: "VYUH Controller", sub: "10.10.14.23", status: "online", os: null },
  ];
  const edges: Topology["edges"] = [{ id: "e-op-ctrl", source: "operator", target: "controller", kind: "tunnel", label: "mTLS" }];
  const netLabel: Record<string, string> = {
    "10.10.10.0/24": "Internal LAN",
    "172.16.5.0/24": "DB Network",
    "192.168.50.0/24": "Research Lab",
  };
  for (const a of agents) {
    nodes.push({
      id: a.id,
      kind: "agent",
      label: a.name,
      sub: `${a.primary_ip} (${a.os === "windows" ? "Windows" : "Linux"})`,
      status: a.status === "online" ? "online" : "offline",
      os: a.os,
    });
    edges.push({ id: `e-ctrl-${a.id}`, source: "controller", target: a.id, kind: a.status === "offline" ? "offline" : "tunnel", label: a.status === "offline" ? "offline" : null });
    for (const net of a.routed_networks) {
      const nid = `net-${net.replace(/[./]/g, "-")}`;
      if (!nodes.some((n) => n.id === nid)) {
        nodes.push({ id: nid, kind: "network", label: net, sub: netLabel[net] ?? "Subnet", status: "neutral", os: null });
      }
      edges.push({ id: `e-${a.id}-${nid}`, source: a.id, target: nid, kind: "route", label: null });
    }
  }
  return { source: "demo", nodes, edges };
};

export const mockDiagnostics = (): DiagnosticCheck[] => [
  { id: "ctrl-listener", category: "Controller", name: "mTLS listener", status: "ok", detail: "Listening on 10.10.14.23:8443 (rustls, mutual TLS)" },
  { id: "ctrl-pki", category: "Controller", name: "PKI / certificate chain", status: "ok", detail: "CA valid, cert↔ID binding enforced" },
  { id: "agent-01", category: "Agents", name: "Agent-01 connectivity", status: "ok", detail: "Heartbeat 4s ago, RTT 11ms" },
  { id: "agent-02", category: "Agents", name: "Agent-02 connectivity", status: "ok", detail: "Heartbeat 2s ago, RTT 23ms" },
  { id: "agent-03", category: "Agents", name: "Agent-03 connectivity", status: "error", detail: "No heartbeat for 12m — marked offline" },
  { id: "tun-health", category: "Tunnels", name: "Tunnel data paths", status: "warn", detail: "3 healthy, T-004 degraded (retrying)" },
  { id: "route-reach", category: "Routing", name: "Route reachability", status: "warn", detail: "192.168.50.0/24 configured but not yet verified" },
  { id: "tun-dev", category: "Network", name: "TUN device", status: "ok", detail: "vyuh-tun up, MTU 1500" },
];

// Synthetic host metrics for browser preview only. The real desktop build
// reads these from /proc (sysmon.rs); this path never runs inside Tauri.
let memBase = 34 + Math.random() * 6;
export const mockSystemStats = (): SystemStats => {
  const cpu = 6 + Math.abs(Math.sin(Date.now() / 4000)) * 14 + Math.random() * 4;
  memBase += (Math.random() - 0.5) * 0.6;
  memBase = Math.max(28, Math.min(52, memBase));
  const totalMb = 16384;
  return {
    available: true,
    cpu_pct: cpu,
    mem_pct: memBase,
    mem_used_mb: (memBase / 100) * totalMb,
    mem_total_mb: totalMb,
    net_rx_bps: (1.4 + Math.random() * 1.2) * 1024 * 1024,
    net_tx_bps: (0.8 + Math.random() * 0.8) * 1024 * 1024,
  };
};
