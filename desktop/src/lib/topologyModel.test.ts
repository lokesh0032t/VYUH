import { describe, it, expect } from "vitest";
import { buildTopology } from "./topologyModel";
import type { Agent, Tunnel, Route } from "@/types";

function agent(p: Partial<Agent> & { id: string }): Agent {
  return {
    full_id: `00000000-0000-0000-0000-${p.id.replace(/\D/g, "").padStart(12, "0")}`,
    name: p.id,
    hostname: `${p.id}-host`,
    os: "linux",
    os_label: "Linux",
    arch: "x86_64",
    os_version: null,
    agent_version: "0.1.0",
    status: "online",
    primary_ip: "10.0.0.2",
    connected_addr: "10.0.0.2:5000",
    uptime_secs: 60,
    last_seen_secs: 1,
    label: null,
    group: null,
    active_tunnels: 0,
    interfaces: [],
    routed_networks: [],
    ...p,
  };
}

function tunnel(p: Partial<Tunnel> & { id: string; agent_id: string }): Tunnel {
  return {
    full_id: `t-${p.id}`,
    agent_name: p.agent_id,
    kind: "socks5",
    state: "active",
    local_endpoint: "127.0.0.1:1080",
    remote_endpoint: null,
    bytes_tx: 0,
    bytes_rx: 0,
    connections_opened: 0,
    connections_failed: 0,
    duration_secs: 1,
    health: "healthy",
    ...p,
  };
}

function route(p: Partial<Route> & { id: string; agent_id: string; network: string }): Route {
  return {
    gateway: "0.0.0.0",
    agent_name: p.agent_id,
    dev: "vyuh-tun",
    kind: "tun",
    install: "installed",
    reach: "configured",
    conflict: false,
    ...p,
  };
}

describe("buildTopology", () => {
  it("has operator + controller even with no agents", () => {
    const m = buildTopology([], [], [], "demo");
    expect(m.nodes.map((n) => n.id)).toEqual(expect.arrayContaining(["operator", "controller"]));
    expect(m.counts.tunnelsTotal).toBe(0);
  });

  it("counts tunnels total vs active, and never counts routes as tunnels", () => {
    const a = agent({ id: "agent-1" });
    const tunnels = [
      tunnel({ id: "T-1", agent_id: "agent-1", state: "active" }),
      tunnel({ id: "T-2", agent_id: "agent-1", state: "active", kind: "tun" }),
      tunnel({ id: "T-3", agent_id: "agent-1", state: "closed" }),
    ];
    const routes = [route({ id: "r1", agent_id: "agent-1", network: "10.1.0.0/24" })];
    const m = buildTopology([a], tunnels, routes, "live");
    expect(m.counts.tunnelsTotal).toBe(3);
    expect(m.counts.tunnelsActive).toBe(2);
    expect(m.counts.routesTotal).toBe(1);
    // routes are a distinct edge kind, never "tunnel"
    const routeEdges = m.edges.filter((e) => e.kind === "route");
    const tunnelEdges = m.edges.filter((e) => e.kind === "tunnel");
    expect(routeEdges).toHaveLength(1);
    expect(tunnelEdges).toHaveLength(3);
    expect(routeEdges[0].kind).not.toBe("tunnel");
  });

  it("creates one edge per tunnel and marks parallels between same endpoints", () => {
    const a = agent({ id: "agent-1" });
    const tunnels = [
      tunnel({ id: "T-1", agent_id: "agent-1" }),
      tunnel({ id: "T-2", agent_id: "agent-1" }),
    ];
    const m = buildTopology([a], tunnels, [], "live");
    const tun = m.edges.filter((e) => e.kind === "tunnel");
    expect(tun).toHaveLength(2);
    // both connect controller <-> same agent, so they are parallel
    expect(tun.every((e) => e.parallelCount && e.parallelCount >= 2)).toBe(true);
    expect(new Set(tun.map((e) => e.parallelIndex)).size).toBe(2);
    // stable, unique edge ids keyed by full_id
    expect(new Set(m.edges.map((e) => e.id)).size).toBe(m.edges.length);
  });

  it("deduplicates networks and does not double-edge a routed network that has a route", () => {
    const a = agent({ id: "agent-1", routed_networks: ["10.1.0.0/24", "10.2.0.0/24"] });
    const routes = [route({ id: "r1", agent_id: "agent-1", network: "10.1.0.0/24" })];
    const m = buildTopology([a], [], routes, "live");
    const netNodes = m.nodes.filter((n) => n.kind === "network");
    expect(netNodes.map((n) => n.label).sort()).toEqual(["10.1.0.0/24", "10.2.0.0/24"]);
    // 10.1 has a route edge (no duplicate network edge); 10.2 only a network edge
    const toNet1 = m.edges.filter((e) => e.target === "net:10.1.0.0/24");
    expect(toNet1).toHaveLength(1);
    expect(toNet1[0].kind).toBe("route");
    const toNet2 = m.edges.filter((e) => e.target === "net:10.2.0.0/24");
    expect(toNet2).toHaveLength(1);
    expect(toNet2[0].kind).toBe("network");
  });

  it("drops a tunnel whose agent is absent (stale) instead of inventing a node", () => {
    const tunnels = [tunnel({ id: "T-1", agent_id: "ghost" })];
    const m = buildTopology([], tunnels, [], "live");
    expect(m.edges.filter((e) => e.kind === "tunnel")).toHaveLength(0);
    expect(m.nodes.some((n) => n.id === "agent:ghost")).toBe(false);
    // but it is still counted in the registry total (honest count)
    expect(m.counts.tunnelsTotal).toBe(1);
  });

  it("reflects offline agents and an offline controller without fabricating status", () => {
    const a = agent({ id: "agent-1", status: "offline" });
    const m = buildTopology([a], [], [], "live", false);
    expect(m.nodes.find((n) => n.id === "controller")!.status).toBe("offline");
    expect(m.nodes.find((n) => n.id === "agent:agent-1")!.status).toBe("offline");
    expect(m.edges.find((e) => e.id === "ctl:agent-1")!.status).toBe("offline");
  });
});
