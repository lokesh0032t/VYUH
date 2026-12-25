import { useMemo } from "react";
import { Activity, Cable, ChevronRight, Network, Route as RouteIcon, Users } from "lucide-react";
import { useDataStore } from "@/stores/data";
import { useUiStore } from "@/stores/ui";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { StatTile } from "@/components/common/StatTile";
import { StatusDot } from "@/components/common/StatusDot";
import { DataSourceBadge } from "@/components/common/DataSourceBadge";
import { NetworkGraph } from "@/components/topology/NetworkGraph";
import { AgentDetailPanel } from "@/components/dashboard/AgentDetailPanel";
import { AgentsTable } from "@/components/dashboard/AgentsTable";
import { TunnelsTable } from "@/components/dashboard/TunnelsTable";
import { RecentEvents } from "@/components/dashboard/RecentEvents";
import { Button } from "@/components/ui/button";
import { humanRate } from "@/lib/format";

function Legend() {
  const items = [
    { c: "bg-online", label: "Tunnel" },
    { c: "bg-muted-foreground", label: "Route", dash: true },
    { c: "bg-offline", label: "Offline", dash: true },
  ];
  return (
    <div className="pointer-events-none absolute right-3 top-3 z-10 rounded-md border border-border bg-card/90 px-2.5 py-2 shadow-panel backdrop-blur">
      <div className="space-y-1">
        {items.map((i) => (
          <div key={i.label} className="flex items-center gap-2 text-2xs text-muted-foreground">
            <span className="flex w-6 items-center">
              <span className={`h-[2px] w-full ${i.c} ${i.dash ? "opacity-60" : ""}`} style={i.dash ? { backgroundImage: "none", borderTop: "2px dashed currentColor", background: "transparent", height: 0 } : {}} />
            </span>
            {i.label}
          </div>
        ))}
      </div>
    </div>
  );
}

export function Overview() {
  const { cluster, agents, tunnels, events, topology, stats, series, source } = useDataStore();
  const { selectedAgentId, selectAgent, setScreen } = useUiStore();

  const selected = useMemo(() => {
    const byId = agents.find((a) => a.id === selectedAgentId);
    return byId ?? agents.find((a) => a.status === "online") ?? agents[0];
  }, [agents, selectedAgentId]);

  const throughput = (series?.throughput_rx.at(-1)?.v ?? 0) + (series?.throughput_tx.at(-1)?.v ?? 0);

  return (
    <div className="h-full overflow-y-auto vyuh-grid">
      <div className="mx-auto flex max-w-[1680px] flex-col gap-3 p-4">
        {/* KPI row */}
        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          <StatTile icon={Users} label="Agents online" value={`${cluster?.agents_online ?? 0} / ${cluster?.agents_total ?? 0}`} sub="connected / total" accent="online" />
          <StatTile icon={Cable} label="Active tunnels" value={cluster?.tunnels_active ?? 0} sub="SOCKS5 + TUN" accent="info" />
          <StatTile icon={RouteIcon} label="Routes installed" value={cluster?.routes_installed ?? 0} sub="in OS table" />
          <StatTile icon={Activity} label="Throughput" value={humanRate(throughput)} sub={stats?.available ? "aggregate rx+tx" : "host metrics n/a"} accent="online" />
        </div>

        {/* Topology + selected agent */}
        <div className="grid grid-cols-1 gap-3 xl:grid-cols-[1fr_340px]">
          <Panel className="h-[420px]">
            <PanelHeader
              title="Network overview"
              icon={<Network />}
              actions={
                <span className="flex items-center gap-1.5 rounded border border-online/30 bg-online/10 px-1.5 py-0.5 text-2xs font-medium text-online">
                  <StatusDot status="online" pulse /> Live
                </span>
              }
            />
            <div className="relative flex-1">
              <Legend />
              {topology && <NetworkGraph topology={topology} selectedId={selected?.id} onSelect={selectAgent} minimal />}
            </div>
          </Panel>

          <Panel className="h-[420px]">
            <PanelHeader
              title={selected ? `Selected: ${selected.name}` : "Agent details"}
              icon={<ChevronRight />}
              actions={selected && <Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => { selectAgent(selected.id); setScreen("agents"); }}>Open</Button>}
            />
            <div className="flex-1 overflow-y-auto p-3">
              <AgentDetailPanel agent={selected} tunnels={tunnels} series={series} />
            </div>
          </Panel>
        </div>

        {/* Tables + events */}
        <div className="grid grid-cols-1 gap-3 2xl:grid-cols-[1fr_1fr_360px]">
          <Panel>
            <PanelHeader title={`Agents (${agents.length})`} icon={<Users />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => setScreen("agents")}>View all</Button>} />
            <AgentsTable agents={agents} selectedId={selected?.id} onSelect={selectAgent} />
          </Panel>

          <Panel>
            <PanelHeader title={`Tunnels (${tunnels.length})`} icon={<Cable />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => setScreen("tunnels")}>View all</Button>} />
            <TunnelsTable tunnels={tunnels} />
          </Panel>

          <Panel>
            <PanelHeader title="Recent events" icon={<Activity />} actions={<DataSourceBadge source={source} />} />
            <div className="max-h-[320px] overflow-y-auto">
              <RecentEvents events={events} limit={9} />
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
