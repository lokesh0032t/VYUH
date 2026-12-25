import { Handle, Position, type NodeProps } from "@xyflow/react";
import { Boxes, Database, Laptop, MonitorSmartphone, Network, Server, Terminal } from "lucide-react";
import { cn } from "@/lib/utils";
import { StatusDot } from "@/components/common/StatusDot";

export interface VyuhNodeData {
  label: string;
  sub?: string | null;
  status: "online" | "offline" | "neutral";
  os?: string | null;
  selected?: boolean;
  [key: string]: unknown;
}

const handleCls = "!h-1.5 !w-1.5 !border-0 !bg-border";

function Shell({
  children,
  tone,
  selected,
  wide,
}: {
  children: React.ReactNode;
  tone: "operator" | "controller" | "online" | "offline" | "network";
  selected?: boolean;
  wide?: boolean;
}) {
  const ring =
    tone === "offline"
      ? "border-offline/50"
      : tone === "controller"
      ? "border-primary/50"
      : tone === "online"
      ? "border-online/40"
      : "border-border";
  return (
    <div
      className={cn(
        "rounded-lg border bg-card px-3 py-2 shadow-panel transition-all",
        ring,
        wide ? "min-w-[150px]" : "min-w-[132px]",
        selected && "ring-2 ring-primary ring-offset-2 ring-offset-background"
      )}
    >
      {children}
    </div>
  );
}

export function OperatorNode({ data }: NodeProps) {
  const d = data as VyuhNodeData;
  return (
    <Shell tone="operator" selected={d.selected}>
      <Handle type="source" position={Position.Bottom} className={handleCls} />
      <div className="flex items-center gap-2">
        <Laptop className="h-4 w-4 text-muted-foreground" />
        <div className="leading-tight">
          <div className="text-xs font-semibold">{d.label}</div>
          {d.sub && <div className="font-mono text-2xs text-muted-foreground tnum">{d.sub}</div>}
        </div>
      </div>
    </Shell>
  );
}

export function ControllerNode({ data }: NodeProps) {
  const d = data as VyuhNodeData;
  return (
    <Shell tone="controller" selected={d.selected} wide>
      <Handle type="target" position={Position.Top} className={handleCls} />
      <Handle type="source" position={Position.Bottom} className={handleCls} />
      <div className="flex items-center gap-2">
        <div className="flex h-7 w-7 items-center justify-center rounded-md border border-primary/40 bg-primary/10 text-primary">
          <Boxes className="h-4 w-4" />
        </div>
        <div className="leading-tight">
          <div className="text-xs font-semibold">{d.label}</div>
          {d.sub && <div className="font-mono text-2xs text-muted-foreground tnum">{d.sub}</div>}
        </div>
      </div>
    </Shell>
  );
}

export function AgentNode({ data }: NodeProps) {
  const d = data as VyuhNodeData;
  const online = d.status === "online";
  const Icon = d.os === "windows" ? MonitorSmartphone : d.os === "controller" ? Server : Terminal;
  return (
    <Shell tone={online ? "online" : "offline"} selected={d.selected}>
      <Handle type="target" position={Position.Top} className={handleCls} />
      <Handle type="source" position={Position.Bottom} className={handleCls} />
      <div className="flex items-center gap-2">
        <Icon className={cn("h-4 w-4", online ? "text-online" : "text-offline")} />
        <div className="min-w-0 leading-tight">
          <div className="flex items-center gap-1.5 text-xs font-semibold">
            {d.label}
            <StatusDot status={online ? "online" : "offline"} />
          </div>
          {d.sub && <div className="truncate font-mono text-2xs text-muted-foreground tnum">{d.sub}</div>}
        </div>
      </div>
    </Shell>
  );
}

export function NetworkNode({ data }: NodeProps) {
  const d = data as VyuhNodeData;
  const Icon = d.sub?.toLowerCase().includes("db") ? Database : Network;
  return (
    <Shell tone="network" selected={d.selected}>
      <Handle type="target" position={Position.Top} className={handleCls} />
      <div className="flex items-center gap-2">
        <Icon className="h-4 w-4 text-muted-foreground" />
        <div className="leading-tight">
          <div className="font-mono text-2xs font-semibold tnum">{d.label}</div>
          {d.sub && <div className="text-2xs text-muted-foreground">{d.sub}</div>}
        </div>
      </div>
    </Shell>
  );
}

export const nodeTypes = {
  operator: OperatorNode,
  controller: ControllerNode,
  agent: AgentNode,
  network: NetworkNode,
};
