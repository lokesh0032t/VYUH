import { Cpu, MemoryStick, Wifi } from "lucide-react";
import { cn } from "@/lib/utils";
import { useDataStore } from "@/stores/data";
import { Sparkline } from "@/components/common/Sparkline";
import { StatusDot } from "@/components/common/StatusDot";
import { humanRate } from "@/lib/format";

export function SystemStatusPanel({ collapsed }: { collapsed: boolean }) {
  const stats = useDataStore((s) => s.stats);
  const series = useDataStore((s) => s.series);
  const cluster = useDataStore((s) => s.cluster);

  const cpu = series?.cpu.map((p) => p.v) ?? [];
  const mem = series?.mem.map((p) => p.v) ?? [];
  const net = series?.net_rx.map((p) => p.v + 0) ?? [];
  const available = stats?.available ?? false;

  if (collapsed) {
    return (
      <div className="flex flex-col items-center gap-3 border-t border-border py-3">
        <div className="flex flex-col items-center gap-0.5 text-muted-foreground">
          <Cpu className="h-4 w-4" />
          <span className="text-2xs tnum">{available ? `${(stats?.cpu_pct ?? 0).toFixed(0)}%` : "n/a"}</span>
        </div>
        <div className="flex flex-col items-center gap-0.5 text-muted-foreground">
          <MemoryStick className="h-4 w-4" />
          <span className="text-2xs tnum">{available ? `${(stats?.mem_pct ?? 0).toFixed(0)}%` : "n/a"}</span>
        </div>
        <StatusDot status={cluster?.controller_online ? "online" : "offline"} pulse={cluster?.controller_online} />
      </div>
    );
  }

  const Row = ({
    icon: Icon,
    label,
    value,
    data,
    color,
  }: {
    icon: typeof Cpu;
    label: string;
    value: string;
    data: number[];
    color: string;
  }) => (
    <div className="flex items-center gap-2">
      <Icon className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
      <span className="w-8 shrink-0 text-2xs font-medium text-muted-foreground">{label}</span>
      <span className="w-14 shrink-0 text-xs font-medium tnum text-foreground">{value}</span>
      <div className="flex-1">
        <Sparkline data={data} width={70} height={18} stroke={color} />
      </div>
    </div>
  );

  return (
    <div className="border-t border-border px-3 py-3">
      <div className="mb-2 flex items-center justify-between">
        <span className="vyuh-section-title">System status</span>
        <span className="text-2xs text-muted-foreground">host</span>
      </div>
      <div className="space-y-1.5">
        <Row icon={Cpu} label="CPU" value={available ? `${(stats?.cpu_pct ?? 0).toFixed(1)}%` : "n/a"} data={cpu} color="hsl(var(--online))" />
        <Row icon={MemoryStick} label="MEM" value={available ? `${(stats?.mem_pct ?? 0).toFixed(1)}%` : "n/a"} data={mem} color="hsl(var(--info))" />
        <Row icon={Wifi} label="NET" value={available ? humanRate(stats?.net_rx_bps ?? 0) : "n/a"} data={net} color="hsl(var(--tx))" />
      </div>

      <div className="mt-3 flex items-center justify-between rounded-md border border-border bg-muted/30 px-2.5 py-1.5">
        <span className="flex items-center gap-1.5 text-2xs text-muted-foreground">
          <StatusDot status={cluster?.controller_online ? "online" : "offline"} pulse={cluster?.controller_online} />
          Controller
        </span>
        <span className={cn("text-2xs font-medium", cluster?.controller_online ? "text-online" : "text-offline")}>
          {cluster?.controller_online ? "Healthy" : "Down"}
        </span>
      </div>

      <div className="mt-2 text-center text-2xs text-muted-foreground/70">VYUH v{cluster?.controller_version ?? "0.1.0"}</div>
    </div>
  );
}
