// Typed, backend-driven topology model.
//
// This is a PURE transform from the real backend primitives (agents, tunnels,
// routes — all obtained via existing Tauri commands) into a graph of typed
// nodes and edges. It holds NO visual positions (those live in the React Flow
// view and are keyed by these stable ids), so the same agent/tunnel/route
// always maps to the same node/edge id across refreshes — which lets the view
// preserve layout and avoid duplicate or stale elements.
//
// Design rules enforced here:
//  - A route is NEVER represented as a tunnel, and routes are never counted as
//    tunnels (see `counts`).
//  - Every tunnel is its own edge (supports multiple tunnels per agent and
//    parallel edges between the same endpoints).
//  - Stable ids: agent:<short>, net:<cidr>, tun:<full_id>, rt:<route.id>,
//    ctl:<short>, plus the fixed "operator"/"controller" nodes.

import type { Agent, Tunnel, Route, DataSource } from "@/types";

export type TopoNodeKind = "operator" | "controller" | "agent" | "network";
export type TopoEdgeKind = "control" | "tunnel" | "route" | "network";
export type TopoStatus = "online" | "offline" | "connecting" | "error" | "neutral";

export interface GraphNode {
  id: string;
  kind: TopoNodeKind;
  label: string;
  sub?: string;
  status: TopoStatus;
  os?: string;
  /** Back-reference to the source object for the inspector. */
  ref?: { agent?: Agent; network?: NetworkInfo };
}

export interface GraphEdge {
  id: string;
  source: string;
  target: string;
  kind: TopoEdgeKind;
  label?: string;
  status: TopoStatus;
  /** Back-reference to the source object for the inspector. */
  ref?: { tunnel?: Tunnel; route?: Route; agent?: Agent };
  /** Position among edges sharing the same unordered endpoint pair. */
  parallelIndex?: number;
  parallelCount?: number;
}

export interface NetworkInfo {
  cidr: string;
  /** Agents (by short id) that provide reachability to this subnet. */
  providerAgentIds: string[];
  providerAgentNames: string[];
  /** Routes that target this subnet. */
  routes: Route[];
}

export interface TopologyCounts {
  agentsTotal: number;
  agentsOnline: number;
  tunnelsTotal: number;
  tunnelsActive: number;
  routesTotal: number;
  routesInstalled: number;
  networks: number;
}

export interface TopologyModel {
  source: DataSource;
  nodes: GraphNode[];
  edges: GraphEdge[];
  counts: TopologyCounts;
}

function agentStatus(a: Agent): TopoStatus {
  switch (a.status) {
    case "online":
      return "online";
    case "stale":
      return "connecting";
    case "offline":
      return "offline";
    default:
      return "neutral";
  }
}

function tunnelStatus(t: Tunnel): TopoStatus {
  switch (t.state) {
    case "active":
      return "online";
    case "opening":
    case "requested":
      return "connecting";
    case "degraded":
      return "error";
    case "failed":
      return "error";
    case "closing":
    case "closed":
      return "offline";
    default:
      return "neutral";
  }
}

const OPERATOR = "operator";
const CONTROLLER = "controller";

/** Assign parallelIndex/parallelCount to edges that share an unordered endpoint pair. */
function markParallels(edges: GraphEdge[]): void {
  const groups = new Map<string, GraphEdge[]>();
  for (const e of edges) {
    const key = [e.source, e.target].sort().join("|");
    const g = groups.get(key) ?? [];
    g.push(e);
    groups.set(key, g);
  }
  for (const g of groups.values()) {
    g.forEach((e, i) => {
      e.parallelIndex = i;
      e.parallelCount = g.length;
    });
  }
}

/**
 * Build the topology model from real backend data. Deterministic and pure.
 *
 * @param controllerOnline whether the controller connection is live; drives the
 *   operator↔controller and controller node status (never fabricated).
 */
export function buildTopology(
  agents: Agent[],
  tunnels: Tunnel[],
  routes: Route[],
  source: DataSource,
  controllerOnline = true,
): TopologyModel {
  const nodes: GraphNode[] = [];
  const edges: GraphEdge[] = [];

  const ctrlStatus: TopoStatus = controllerOnline ? "online" : "offline";
  nodes.push({ id: OPERATOR, kind: "operator", label: "Operator", status: "online" });
  nodes.push({ id: CONTROLLER, kind: "controller", label: "VYUH Controller", status: ctrlStatus });
  edges.push({
    id: "ctl:operator-controller",
    source: OPERATOR,
    target: CONTROLLER,
    kind: "control",
    label: "mTLS",
    status: ctrlStatus,
  });

  // Networks are deduplicated across agents (from routes + routed_networks).
  const networks = new Map<string, NetworkInfo>();
  const ensureNet = (cidr: string): NetworkInfo => {
    let n = networks.get(cidr);
    if (!n) {
      n = { cidr, providerAgentIds: [], providerAgentNames: [], routes: [] };
      networks.set(cidr, n);
    }
    return n;
  };

  // Agents + their control edge.
  for (const a of agents) {
    const nodeId = `agent:${a.id}`;
    const st = agentStatus(a);
    nodes.push({
      id: nodeId,
      kind: "agent",
      label: a.name,
      sub: a.primary_ip ? `${a.primary_ip} (${a.os})` : a.os,
      status: st,
      os: a.os,
      ref: { agent: a },
    });
    edges.push({
      id: `ctl:${a.id}`,
      source: CONTROLLER,
      target: nodeId,
      kind: "control",
      label: st === "offline" ? "offline" : "control",
      status: st,
      ref: { agent: a },
    });
  }

  // Tunnels: one edge each (controller ↔ agent), never merged, never a route.
  for (const t of tunnels) {
    const target = `agent:${t.agent_id}`;
    // Skip a tunnel whose agent isn't present (stale) rather than inventing a node.
    if (!nodes.some((n) => n.id === target)) continue;
    edges.push({
      id: `tun:${t.full_id}`,
      source: CONTROLLER,
      target,
      kind: "tunnel",
      label: `${t.id} · ${t.kind.toUpperCase()}`,
      status: tunnelStatus(t),
      ref: { tunnel: t },
    });
  }

  // Route edges: agent → network. Records which (agent,network) pairs are covered.
  const routeCovered = new Set<string>();
  for (const r of routes) {
    const agentNodeId = `agent:${r.agent_id}`;
    const hasAgent = nodes.some((n) => n.id === agentNodeId);
    const net = ensureNet(r.network);
    net.routes.push(r);
    if (!hasAgent) continue; // keep the network, but no dangling edge
    const netNodeId = `net:${r.network}`;
    routeCovered.add(`${r.agent_id}|${r.network}`);
    edges.push({
      id: `rt:${r.id}`,
      source: agentNodeId,
      target: netNodeId,
      kind: "route",
      label: r.conflict ? "route ⚠" : "route",
      status: r.install === "installed" ? "online" : r.install === "failed" ? "error" : "connecting",
      ref: { route: r },
    });
  }

  // Reachable-network edges from agent.routed_networks that aren't already a route.
  for (const a of agents) {
    for (const cidr of a.routed_networks ?? []) {
      const net = ensureNet(cidr);
      if (!net.providerAgentIds.includes(a.id)) {
        net.providerAgentIds.push(a.id);
        net.providerAgentNames.push(a.name);
      }
      if (routeCovered.has(`${a.id}|${cidr}`)) continue; // avoid duplicate edge
      edges.push({
        id: `nw:${a.id}:${cidr}`,
        source: `agent:${a.id}`,
        target: `net:${cidr}`,
        kind: "network",
        label: "reachable",
        status: agentStatus(a) === "offline" ? "offline" : "neutral",
        ref: { agent: a },
      });
    }
  }

  // Also record route providers on the network info (for the inspector).
  for (const r of routes) {
    const net = ensureNet(r.network);
    if (!net.providerAgentIds.includes(r.agent_id)) {
      net.providerAgentIds.push(r.agent_id);
      net.providerAgentNames.push(r.agent_name);
    }
  }

  // Network nodes.
  for (const net of networks.values()) {
    nodes.push({
      id: `net:${net.cidr}`,
      kind: "network",
      label: net.cidr,
      sub: net.providerAgentNames.length ? `via ${net.providerAgentNames.join(", ")}` : undefined,
      status: "neutral",
      ref: { network: net },
    });
  }

  markParallels(edges);

  const counts: TopologyCounts = {
    agentsTotal: agents.length,
    agentsOnline: agents.filter((a) => a.status === "online").length,
    tunnelsTotal: tunnels.length,
    tunnelsActive: tunnels.filter((t) => t.state === "active").length,
    routesTotal: routes.length,
    routesInstalled: routes.filter((r) => r.install === "installed").length,
    networks: networks.size,
  };

  return { source, nodes, edges, counts };
}
