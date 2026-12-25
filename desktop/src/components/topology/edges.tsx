import { BaseEdge, EdgeLabelRenderer, type EdgeProps } from "@xyflow/react";
import type { TopoEdgeKind, TopoStatus } from "@/lib/topologyModel";

export interface VyuhEdgeData {
  kind: TopoEdgeKind;
  status: TopoStatus;
  label?: string;
  parallelIndex?: number;
  parallelCount?: number;
  dim?: boolean;
  [key: string]: unknown;
}

/** Colour per connection type, overridden by error/offline status. */
function strokeFor(kind: TopoEdgeKind, status: TopoStatus): string {
  if (status === "error") return "hsl(var(--warn))";
  if (status === "offline") return "hsl(var(--offline))";
  switch (kind) {
    case "control":
      return status === "online" ? "hsl(var(--online))" : "hsl(var(--muted-foreground))";
    case "tunnel":
      return "hsl(var(--online))";
    case "route":
      return "hsl(var(--info))";
    case "network":
      return "hsl(var(--muted-foreground))";
  }
}

function dashFor(kind: TopoEdgeKind): string | undefined {
  switch (kind) {
    case "route":
      return "6 4";
    case "network":
      return "2 4";
    default:
      return undefined;
  }
}

/**
 * Cubic edge that separates parallel connections (same endpoint pair) by
 * offsetting its control points perpendicular to the edge, so multiple tunnels
 * between the controller and one agent are each visible.
 */
export function ParallelEdge({
  id,
  sourceX,
  sourceY,
  targetX,
  targetY,
  data,
  markerEnd,
}: EdgeProps) {
  const d = (data ?? { kind: "control", status: "neutral" }) as VyuhEdgeData;
  const count = d.parallelCount ?? 1;
  const index = d.parallelIndex ?? 0;
  const spread = count > 1 ? (index - (count - 1) / 2) * 26 : 0;

  const dx = targetX - sourceX;
  const dy = targetY - sourceY;
  const len = Math.hypot(dx, dy) || 1;
  const px = -dy / len; // perpendicular unit
  const py = dx / len;

  // Base curvature plus the parallel offset, applied at the 1/3 and 2/3 points.
  const curve = Math.min(60, len * 0.25);
  const off = spread;
  const c1x = sourceX + dx / 3 + px * (off + (count > 1 ? 0 : curve * 0.2));
  const c1y = sourceY + dy / 3 + py * (off + (count > 1 ? 0 : curve * 0.2));
  const c2x = targetX - dx / 3 + px * off;
  const c2y = targetY - dy / 3 + py * off;
  const path = `M ${sourceX},${sourceY} C ${c1x},${c1y} ${c2x},${c2y} ${targetX},${targetY}`;

  const labelX = (sourceX + targetX) / 2 + px * (off + 2);
  const labelY = (sourceY + targetY) / 2 + py * (off + 2);

  const stroke = strokeFor(d.kind, d.status);
  const dim = d.dim ? 0.18 : d.status === "offline" ? 0.5 : 0.92;

  return (
    <>
      <BaseEdge
        id={id}
        path={path}
        markerEnd={markerEnd}
        style={{
          stroke,
          strokeWidth: d.kind === "tunnel" ? 1.8 : 1.4,
          strokeDasharray: dashFor(d.kind),
          opacity: dim,
        }}
      />
      {d.label && (
        <EdgeLabelRenderer>
          <div
            className="pointer-events-none absolute rounded border border-border bg-card/90 px-1 py-px font-mono tnum"
            style={{
              transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)`,
              fontSize: 9,
              color: "hsl(var(--muted-foreground))",
              opacity: d.dim ? 0.25 : 1,
            }}
          >
            {d.label}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  );
}

export const edgeTypes = { parallel: ParallelEdge };
