import { useMemo, useState } from "react";
import {
  Area,
  AreaChart,
  Bar,
  BarChart,
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { Activity, Cpu, Gauge, MemoryStick } from "lucide-react";
import { useDataStore } from "@/stores/data";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { StatTile } from "@/components/common/StatTile";
import { DataSourceBadge } from "@/components/common/DataSourceBadge";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { humanBytes, humanRate } from "@/lib/format";
import type { MetricPoint } from "@/types";

const AXIS = { stroke: "hsl(var(--muted-foreground))", fontSize: 10 };
const GRID = "hsl(var(--border))";

function TooltipBox({ active, payload, label, unit }: any) {
  if (!active || !payload?.length) return null;
  return (
    <div className="rounded-md border border-border bg-popover px-2.5 py-1.5 text-2xs shadow-pop">
      <div className="mb-0.5 font-mono text-muted-foreground">{label}</div>
      {payload.map((p: any) => (
        <div key={p.name} className="flex items-center gap-2">
          <span className="h-2 w-2 rounded-full" style={{ background: p.color }} />
          <span className="text-foreground">{p.name}:</span>
          <span className="font-mono tnum text-foreground">{unit === "rate" ? humanRate(p.value) : unit === "bytes" ? humanBytes(p.value) : `${p.value.toFixed(1)}${unit ?? ""}`}</span>
        </div>
      ))}
    </div>
  );
}

function toClock(t: number) {
  return new Date(t).toLocaleTimeString([], { minute: "2-digit", second: "2-digit" });
}

export function Monitor() {
  const { series, stats, tunnels, source } = useDataStore();
  const [range, setRange] = useState("60");

  const take = (arr: MetricPoint[] = []) => {
    const n = Number(range);
    return arr.slice(-n).map((p) => ({ t: toClock(p.t), v: p.v }));
  };

  const cpuData = take(series?.cpu);
  const memData = take(series?.mem);
  const thr = useMemo(() => {
    const n = Number(range);
    const rx = (series?.throughput_rx ?? []).slice(-n);
    const tx = (series?.throughput_tx ?? []).slice(-n);
    return rx.map((p, i) => ({ t: toClock(p.t), rx: p.v, tx: tx[i]?.v ?? 0 }));
  }, [series, range]);

  const perTunnel = tunnels.map((t) => ({ name: t.id, Sent: t.bytes_tx, Received: t.bytes_rx }));

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Monitor"
          subtitle="Host resources and tunnel throughput over time."
          actions={
            <>
              <DataSourceBadge source={source} />
              <Tabs value={range} onValueChange={setRange}>
                <TabsList>
                  <TabsTrigger value="30">30s</TabsTrigger>
                  <TabsTrigger value="60">1m</TabsTrigger>
                  <TabsTrigger value="120">2m</TabsTrigger>
                </TabsList>
              </Tabs>
            </>
          }
        />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          <StatTile icon={Cpu} label="CPU" value={stats?.available ? `${stats.cpu_pct.toFixed(1)}%` : "n/a"} sub="host" accent="online" />
          <StatTile icon={MemoryStick} label="Memory" value={stats?.available ? `${stats.mem_pct.toFixed(1)}%` : "n/a"} sub={stats?.available ? `${humanBytes(stats.mem_used_mb * 1024 * 1024)} / ${humanBytes(stats.mem_total_mb * 1024 * 1024)}` : "—"} accent="info" />
          <StatTile icon={Activity} label="Net Rx" value={stats?.available ? humanRate(stats.net_rx_bps) : "n/a"} sub="host interfaces" />
          <StatTile icon={Gauge} label="Net Tx" value={stats?.available ? humanRate(stats.net_tx_bps) : "n/a"} sub="host interfaces" />
        </div>

        <div className="mt-3 grid grid-cols-1 gap-3 lg:grid-cols-2">
          <Panel className="h-64">
            <PanelHeader title="CPU utilization (%)" icon={<Cpu />} />
            <div className="flex-1 p-2">
              <ResponsiveContainer width="100%" height="100%">
                <AreaChart data={cpuData} margin={{ top: 6, right: 12, bottom: 0, left: -2 }}>
                  <defs>
                    <linearGradient id="cpuG" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="0%" stopColor="hsl(var(--online))" stopOpacity={0.35} />
                      <stop offset="100%" stopColor="hsl(var(--online))" stopOpacity={0.02} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid stroke={GRID} strokeDasharray="3 3" vertical={false} />
                  <XAxis dataKey="t" {...AXIS} tickLine={false} axisLine={false} minTickGap={32} />
                  <YAxis {...AXIS} tickLine={false} axisLine={false} domain={[0, 100]} width={40} />
                  <Tooltip content={<TooltipBox unit="%" />} />
                  <Area type="monotone" dataKey="v" name="CPU" stroke="hsl(var(--online))" strokeWidth={1.6} fill="url(#cpuG)" isAnimationActive={false} />
                </AreaChart>
              </ResponsiveContainer>
            </div>
          </Panel>

          <Panel className="h-64">
            <PanelHeader title="Memory utilization (%)" icon={<MemoryStick />} />
            <div className="flex-1 p-2">
              <ResponsiveContainer width="100%" height="100%">
                <AreaChart data={memData} margin={{ top: 6, right: 12, bottom: 0, left: -2 }}>
                  <defs>
                    <linearGradient id="memG" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="0%" stopColor="hsl(var(--info))" stopOpacity={0.35} />
                      <stop offset="100%" stopColor="hsl(var(--info))" stopOpacity={0.02} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid stroke={GRID} strokeDasharray="3 3" vertical={false} />
                  <XAxis dataKey="t" {...AXIS} tickLine={false} axisLine={false} minTickGap={32} />
                  <YAxis {...AXIS} tickLine={false} axisLine={false} domain={[0, 100]} width={40} />
                  <Tooltip content={<TooltipBox unit="%" />} />
                  <Area type="monotone" dataKey="v" name="Memory" stroke="hsl(var(--info))" strokeWidth={1.6} fill="url(#memG)" isAnimationActive={false} />
                </AreaChart>
              </ResponsiveContainer>
            </div>
          </Panel>
        </div>

        <Panel className="mt-3 h-72">
          <PanelHeader title="Aggregate tunnel throughput" icon={<Activity />} actions={<span className="text-2xs text-muted-foreground">bytes / second</span>} />
          <div className="flex-1 p-2">
            <ResponsiveContainer width="100%" height="100%">
              <LineChart data={thr} margin={{ top: 6, right: 14, bottom: 0, left: 2 }}>
                <CartesianGrid stroke={GRID} strokeDasharray="3 3" vertical={false} />
                <XAxis dataKey="t" {...AXIS} tickLine={false} axisLine={false} minTickGap={32} />
                <YAxis {...AXIS} tickLine={false} axisLine={false} width={58} tickFormatter={(v) => humanRate(v)} />
                <Tooltip content={<TooltipBox unit="rate" />} />
                <Legend wrapperStyle={{ fontSize: 11 }} iconType="plainline" />
                <Line type="monotone" dataKey="rx" name="Received" stroke="hsl(var(--rx))" strokeWidth={1.6} dot={false} isAnimationActive={false} />
                <Line type="monotone" dataKey="tx" name="Sent" stroke="hsl(var(--tx))" strokeWidth={1.6} dot={false} isAnimationActive={false} />
              </LineChart>
            </ResponsiveContainer>
          </div>
        </Panel>

        <Panel className="mt-3 h-64">
          <PanelHeader title="Per-tunnel traffic" icon={<Gauge />} actions={<span className="text-2xs text-muted-foreground">cumulative</span>} />
          <div className="flex-1 p-2">
            <ResponsiveContainer width="100%" height="100%">
              <BarChart data={perTunnel} margin={{ top: 6, right: 14, bottom: 0, left: 2 }} barGap={2}>
                <CartesianGrid stroke={GRID} strokeDasharray="3 3" vertical={false} />
                <XAxis dataKey="name" {...AXIS} tickLine={false} axisLine={false} />
                <YAxis {...AXIS} tickLine={false} axisLine={false} width={58} tickFormatter={(v) => humanBytes(v)} />
                <Tooltip content={<TooltipBox unit="bytes" />} cursor={{ fill: "hsl(var(--accent))", opacity: 0.4 }} />
                <Legend wrapperStyle={{ fontSize: 11 }} />
                <Bar dataKey="Sent" fill="hsl(var(--tx))" radius={[2, 2, 0, 0]} isAnimationActive={false} />
                <Bar dataKey="Received" fill="hsl(var(--rx))" radius={[2, 2, 0, 0]} isAnimationActive={false} />
              </BarChart>
            </ResponsiveContainer>
          </div>
        </Panel>
      </div>
    </div>
  );
}
