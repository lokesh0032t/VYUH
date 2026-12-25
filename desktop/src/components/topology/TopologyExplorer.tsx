import { useCallback, useEffect, useMemo, useRef } from "react";
import {
  Background,
  BackgroundVariant,
  Controls,
  ReactFlow,
  useEdgesState,
  useNodesState,
  useReactFlow,
  type Edge,
  type Node,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { nodeTypes, type VyuhNodeData } from "./nodes";
import { edgeTypes, type VyuhEdgeData } from "./edges";
import type { GraphEdge, GraphNode, TopologyModel } from "@/lib/topologyModel";

export interface TopoFilters {
  agents: boolean;
  tunnels: boolean;
  routes: boolean;
  networks: boolean;
  onlineOnly: boolean;
}

export type TopoSelection =
  | { type: "node"; node: GraphNode }
  | { type: "edge"; edge: GraphEdge }
  | null;

/** Layered layout: operator → controller → agents → networks. Positions are
 *  kept across refreshes (by stable id) so live updates don't reshuffle. */
function defaultLayout(model: TopologyModel): Record<string, { x: number; y: number }> {
  const agents = model.nodes.filter((n) => n.kind === "agent");
  const networks = model.nodes.filter((n) => n.kind === "network");
  const COL = 210;
  const centerX = 440;
  const pos: Record<string, { x: number; y: number }> = {
    operator: { x: centerX, y: 0 },
    controller: { x: centerX, y: 96 },
  };
  const aSpan = (agents.length - 1) * COL;
  agents.forEach((a, i) => (pos[a.id] = { x: centerX - aSpan / 2 + i * COL, y: 212 }));
  const nSpan = (networks.length - 1) * COL;
  networks.forEach((n, i) => (pos[n.id] = { x: centerX - nSpan / 2 + i * COL, y: 320 }));
  return pos;
}

const DIMS: Record<string, { w: number; h: number }> = {
  operator: { w: 160, h: 50 },
  controller: { w: 190, h: 56 },
  agent: { w: 176, h: 54 },
  network: { w: 170, h: 50 },
};

function nodeHidden(n: GraphNode, f: TopoFilters): boolean {
  if (n.kind === "agent" && !f.agents) return true;
  if (n.kind === "network" && !f.networks) return true;
  if (f.onlineOnly && n.kind === "agent" && n.status === "offline") return true;
  return false;
}

function edgeHidden(e: GraphEdge, f: TopoFilters, hiddenNodes: Set<string>): boolean {
  if (hiddenNodes.has(e.source) || hiddenNodes.has(e.target)) return true;
  if (e.kind === "tunnel" && !f.tunnels) return true;
  if (e.kind === "route" && !f.routes) return true;
  if (e.kind === "network" && !f.networks) return true;
  return false;
}

export function TopologyExplorer({
  model,
  filters,
  search,
  selectedId,
  onSelect,
}: {
  model: TopologyModel;
  filters: TopoFilters;
  search: string;
  selectedId: string | null;
  onSelect: (sel: TopoSelection) => void;
}) {
  const posRef = useRef<Record<string, { x: number; y: number }>>({});
  const q = search.trim().toLowerCase();

  const { rfNodes, rfEdges } = useMemo(() => {
    const defaults = defaultLayout(model);
    // Keep known positions; add defaults for new nodes.
    const prev = posRef.current;
    const next: Record<string, { x: number; y: number }> = {};
    for (const n of model.nodes) next[n.id] = prev[n.id] ?? defaults[n.id] ?? { x: 0, y: 0 };
    posRef.current = next;

    const hiddenNodes = new Set<string>();
    for (const n of model.nodes) if (nodeHidden(n, filters)) hiddenNodes.add(n.id);

    const matches = (text: string) => q.length > 0 && text.toLowerCase().includes(q);

    const rfNodes: Node[] = model.nodes.map((n) => {
      const dims = DIMS[n.kind] ?? { w: 170, h: 52 };
      const hit = q.length > 0 && (matches(n.label) || matches(n.sub ?? ""));
      return {
        id: n.id,
        type: n.kind,
        position: next[n.id],
        width: dims.w,
        height: dims.h,
        hidden: hiddenNodes.has(n.id),
        data: {
          label: n.label,
          sub: n.sub,
          status: n.status === "offline" ? "offline" : n.status === "neutral" ? "neutral" : "online",
          os: n.os,
          selected: selectedId === n.id || hit,
        } as VyuhNodeData,
        draggable: true,
      };
    });

    const rfEdges: Edge[] = model.edges.map((e) => {
      const dim = q.length > 0 && !(matches(e.label ?? "") || e.id === selectedId);
      return {
        id: e.id,
        source: e.source,
        target: e.target,
        type: "parallel",
        hidden: edgeHidden(e, filters, hiddenNodes),
        selected: selectedId === e.id,
        data: {
          kind: e.kind,
          status: e.status,
          label: e.label,
          parallelIndex: e.parallelIndex,
          parallelCount: e.parallelCount,
          dim,
        } as VyuhEdgeData,
      };
    });
    return { rfNodes, rfEdges };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [model, filters, q, selectedId]);

  // Initialise with the computed graph so fitView fits the whole thing on
  // mount (not an empty set), then keep it in sync on updates.
  const [nodes, setNodes, onNodesChange] = useNodesState<Node>(rfNodes);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>(rfEdges);

  useEffect(() => setNodes(rfNodes), [rfNodes, setNodes]);
  useEffect(() => setEdges(rfEdges), [rfEdges, setEdges]);

  // Fit after paint (and when the node set changes). Deferring to rAF makes the
  // fit robust when the pane is measured late — fitView on the prop alone can
  // run before the flex pane has its height.
  const rf = useReactFlow();
  const nodeCount = model.nodes.length;
  useEffect(() => {
    const id = requestAnimationFrame(() => rf.fitView({ padding: 0.18 }));
    return () => cancelAnimationFrame(id);
  }, [rf, nodeCount]);

  const onNodeClick = useCallback(
    (_: unknown, node: Node) => {
      const gn = model.nodes.find((n) => n.id === node.id);
      if (gn) onSelect({ type: "node", node: gn });
    },
    [model, onSelect],
  );
  const onEdgeClick = useCallback(
    (_: unknown, edge: Edge) => {
      const ge = model.edges.find((e) => e.id === edge.id);
      if (ge) onSelect({ type: "edge", edge: ge });
    },
    [model, onSelect],
  );

  // Remember manual drags.
  const onNodeDragStop = useCallback((_: unknown, node: Node) => {
    posRef.current[node.id] = node.position;
  }, []);

  return (
    <ReactFlow
      nodes={nodes}
      edges={edges}
      nodeTypes={nodeTypes}
      edgeTypes={edgeTypes}
      onNodesChange={onNodesChange}
      onEdgesChange={onEdgesChange}
      onNodeClick={onNodeClick}
      onEdgeClick={onEdgeClick}
      onNodeDragStop={onNodeDragStop}
      onPaneClick={() => onSelect(null)}
      fitView
      fitViewOptions={{ padding: 0.2 }}
      // Fallback viewport for environments where the pane can't be measured
      // (e.g. headless capture); in the real webview fitView overrides this.
      defaultViewport={{ x: 150, y: 24, zoom: 0.62 }}
      minZoom={0.25}
      maxZoom={2}
      proOptions={{ hideAttribution: true }}
      nodesConnectable={false}
      className="bg-background"
    >
      <Background variant={BackgroundVariant.Dots} gap={22} size={1} color="hsl(var(--grid-line))" />
      <Controls showInteractive={false} position="bottom-left" />
    </ReactFlow>
  );
}
