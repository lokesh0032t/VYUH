import { useMemo } from "react";
import {
  Background,
  BackgroundVariant,
  Controls,
  ReactFlow,
  type Edge,
  type Node,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { nodeTypes, type VyuhNodeData } from "./nodes";
import type { Topology } from "@/types";

/** Deterministic layered layout: operator → controller → agents → networks. */
function layout(topo: Topology, selectedId?: string | null): { nodes: Node[]; edges: Edge[] } {
  const agents = topo.nodes.filter((n) => n.kind === "agent");
  const networks = topo.nodes.filter((n) => n.kind === "network");

  const COL = 210;
  const centerX = 420;

  const pos: Record<string, { x: number; y: number }> = {
    operator: { x: centerX, y: 0 },
    controller: { x: centerX, y: 120 },
  };

  const agentSpan = (agents.length - 1) * COL;
  agents.forEach((a, i) => {
    pos[a.id] = { x: centerX - agentSpan / 2 + i * COL, y: 270 };
  });

  // Place each network under the first agent that routes to it.
  const netSpan = (networks.length - 1) * COL;
  networks.forEach((n, i) => {
    pos[n.id] = { x: centerX - netSpan / 2 + i * COL, y: 420 };
  });

  // Explicit dimensions so React Flow does not depend on ResizeObserver
  // measurement (which keeps nodes hidden under headless capture).
  const dims: Record<string, { w: number; h: number }> = {
    operator: { w: 160, h: 50 },
    controller: { w: 184, h: 56 },
    agent: { w: 168, h: 54 },
    network: { w: 160, h: 50 },
  };
  const nodes: Node[] = topo.nodes.map((n) => {
    const d = dims[n.kind] ?? { w: 160, h: 52 };
    return {
      id: n.id,
      type: n.kind,
      position: pos[n.id] ?? { x: 0, y: 0 },
      width: d.w,
      height: d.h,
      data: { label: n.label, sub: n.sub, status: n.status, os: n.os, selected: selectedId === n.id } as VyuhNodeData,
      draggable: true,
    };
  });

  const edges: Edge[] = topo.edges.map((e) => {
    const isRoute = e.kind === "route";
    const isOffline = e.kind === "offline";
    const color = isOffline ? "hsl(var(--offline))" : isRoute ? "hsl(var(--muted-foreground))" : "hsl(var(--online))";
    return {
      id: e.id,
      source: e.source,
      target: e.target,
      animated: e.kind === "tunnel" && !isOffline,
      label: e.label ?? undefined,
      style: {
        stroke: color,
        strokeWidth: 1.6,
        strokeDasharray: isRoute ? "5 4" : isOffline ? "2 3" : undefined,
        opacity: isOffline ? 0.6 : 0.9,
      },
      labelStyle: { fill: "hsl(var(--muted-foreground))", fontSize: 10, fontWeight: 500 },
      labelBgStyle: { fill: "hsl(var(--card))", fillOpacity: 0.9 },
      labelBgPadding: [4, 2] as [number, number],
    };
  });

  return { nodes, edges };
}

export function NetworkGraph({
  topology,
  selectedId,
  onSelect,
  showControls = true,
  minimal = false,
}: {
  topology: Topology;
  selectedId?: string | null;
  onSelect?: (id: string | null) => void;
  showControls?: boolean;
  minimal?: boolean;
}) {
  const { nodes, edges } = useMemo(() => layout(topology, selectedId), [topology, selectedId]);

  return (
    <ReactFlow
      nodes={nodes}
      edges={edges}
      nodeTypes={nodeTypes}
      fitView
      fitViewOptions={{ padding: 0.18 }}
      minZoom={0.3}
      maxZoom={1.75}
      proOptions={{ hideAttribution: true }}
      nodesConnectable={false}
      edgesFocusable={false}
      onNodeClick={(_, node) => onSelect?.(node.id)}
      onPaneClick={() => onSelect?.(null)}
      panOnScroll={!minimal}
      zoomOnScroll={!minimal}
      className="bg-background"
    >
      <Background variant={BackgroundVariant.Dots} gap={22} size={1} color="hsl(var(--grid-line))" />
      {showControls && <Controls showInteractive={false} position="bottom-left" />}
    </ReactFlow>
  );
}
