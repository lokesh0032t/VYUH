import { ArrowDown, ArrowUp, Network } from "lucide-react";
import { cn } from "@/lib/utils";
import type { Agent, Tunnel, MonitorSeries } from "@/types";
import { KeyValue } from "@/components/common/KeyValue";
import { StatusLabel } from "@/components/common/StatusDot";
import { OsIcon } from "@/components/common/badges";
import { Sparkline } from "@/components/common/Sparkline";
import { EmptyState } from "@/components/common/EmptyState";
import { humanBytes, humanDuration, relativeAgo } from "@/lib/format";

export function AgentDetailPanel({ agent, tunnels, series }: { agent?: Agent | null; tunnels: Tunnel[]; series?: MonitorSeries | null }) {
  if (!agent) {
    return <EmptyState icon={Network} title="No agent selected" hint="Select an agent from the topology or table to inspect its details." />;
  }
  const agentTunnels = tunnels.filter((t) => t.agent_id === agent.id);
  const traffic = (series?.throughput_rx ?? []).map((p) => p.v);

  return (
    <div className="flex flex-col gap-3">
      <div>
        <div className="grid grid-cols-1 gap-y-0.5">
          <KeyValue label="Hostname">{agent.hostname}</KeyValue>
          <div className="flex items-baseline justify-between gap-3 py-[3px] text-xs">
            <span className="text-muted-foreground">OS</span>
            <span className="flex items-center gap-1.5 font-mono text-foreground">
              <OsIcon os={agent.os} className="h-3.5 w-3.5 text-muted-foreground" />
              {agent.os_label}
            </span>
          </div>
          <KeyValue label="Version">v{agent.agent_version}</KeyValue>
          <KeyValue label="IP">{agent.primary_ip ?? "—"}</KeyValue>
          <div className="flex items-baseline justify-between gap-3 py-[3px] text-xs">
            <span className="text-muted-foreground">Status</span>
            <StatusLabel status={agent.status} />
          </div>
          <KeyValue label="Uptime">{agent.status === "offline" ? "—" : humanDuration(agent.uptime_secs)}</KeyValue>
          <KeyValue label="Last seen">{relativeAgo(agent.last_seen_secs)}</KeyValue>
        </div>
      </div>

      <div>
        <div className="mb-1.5 vyuh-section-title">Interfaces</div>
        <div className="space-y-1">
          {agent.interfaces
            .filter((i) => !i.is_loopback)
            .map((i) => (
              <div key={i.name} className="flex items-center justify-between gap-2 text-xs">
                <span className="font-mono text-muted-foreground">{i.name}</span>
                <span className="flex items-center gap-2 font-mono tnum text-foreground">
                  {i.addresses.join(", ") || "—"}
                  <span className={cn("h-1.5 w-1.5 rounded-full", i.is_up ? "bg-online" : "bg-offline")} />
                </span>
              </div>
            ))}
        </div>
      </div>

      <div>
        <div className="mb-1.5 flex items-center justify-between">
          <span className="vyuh-section-title">Active tunnels ({agentTunnels.length})</span>
        </div>
        {agentTunnels.length === 0 ? (
          <div className="rounded-md border border-dashed border-border px-2 py-3 text-center text-2xs text-muted-foreground">No active tunnels</div>
        ) : (
          <div className="space-y-1">
            {agentTunnels.map((t) => (
              <div key={t.id} className="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/20 px-2 py-1.5 text-xs">
                <span className="flex items-center gap-2">
                  <span className="h-1.5 w-1.5 rounded-full bg-online" />
                  <span className="font-mono text-foreground">{t.id}</span>
                  <span className="uppercase text-2xs text-muted-foreground">{t.kind}</span>
                </span>
                <span className="flex items-center gap-2 font-mono tnum text-muted-foreground">
                  <span className="flex items-center gap-0.5 text-tx"><ArrowUp className="h-3 w-3" />{humanBytes(t.bytes_tx)}</span>
                  <span className="flex items-center gap-0.5 text-rx"><ArrowDown className="h-3 w-3" />{humanBytes(t.bytes_rx)}</span>
                </span>
              </div>
            ))}
          </div>
        )}
      </div>

      {agent.status !== "offline" && traffic.length > 3 && (
        <div>
          <div className="mb-1 flex items-center justify-between">
            <span className="vyuh-section-title">Traffic (last 1m)</span>
            <span className="text-2xs text-muted-foreground">aggregate</span>
          </div>
          <div className="rounded-md border border-border bg-muted/20 p-2">
            <Sparkline data={traffic} width={240} height={40} stroke="hsl(var(--online))" className="w-full" />
          </div>
        </div>
      )}
    </div>
  );
}
