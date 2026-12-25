import { useMemo, useState } from "react";
import { ReactFlowProvider } from "@xyflow/react";
import { Boxes, Cable, Filter, Laptop, Network, Route as RouteIcon, Terminal } from "lucide-react";
import { cn } from "@/lib/utils";
import { useDataStore } from "@/stores/data";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { SearchInput } from "@/components/common/SearchInput";
import { KeyValue } from "@/components/common/KeyValue";
import { StatusDot } from "@/components/common/StatusDot";
import { DataSourceBadge } from "@/components/common/DataSourceBadge";
import { EmptyState } from "@/components/common/EmptyState";
import { TopologyExplorer, type TopoFilters, type TopoSelection } from "@/components/topology/TopologyExplorer";
import { buildTopology } from "@/lib/topologyModel";
import { humanBytes, humanDuration, relativeAgo } from "@/lib/format";
import type { Tunnel } from "@/types";

const TOGGLES: { key: keyof TopoFilters; label: string }[] = [
  { key: "agents", label: "Agents" },
  { key: "tunnels", label: "Tunnels" },
  { key: "routes", label: "Routes" },
  { key: "networks", label: "Networks" },
  { key: "onlineOnly", label: "Online only" },
];

export function TopologyPage() {
  const { agents, tunnels, routes, cluster, source } = useDataStore();
  const [selection, setSelection] = useState<TopoSelection>(null);
  const [search, setSearch] = useState("");
  const [filters, setFilters] = useState<TopoFilters>({
    agents: true,
    tunnels: true,
    routes: true,
    networks: true,
    onlineOnly: false,
  });

  const controllerOnline = source === "live" ? cluster?.controller_online ?? false : true;

  const model = useMemo(
    () => buildTopology(agents, tunnels, routes, source, controllerOnline),
    [agents, tunnels, routes, source, controllerOnline],
  );

  const selectedId =
    selection?.type === "node" ? selection.node.id : selection?.type === "edge" ? selection.edge.id : null;

  const toggle = (key: keyof TopoFilters) => setFilters((f) => ({ ...f, [key]: !f[key] }));

  const c = model.counts;

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Topology"
          subtitle="Live, backend-driven graph of operator, controller, agents, tunnels, routes and reachable networks."
          actions={
            <>
              <DataSourceBadge source={source} />
              <SearchInput value={search} onChange={setSearch} placeholder="Find node / tunnel…" className="w-48" />
            </>
          }
        />
        <div className="mt-2.5 flex flex-wrap items-center gap-2">
          <Filter className="h-3.5 w-3.5 text-muted-foreground" />
          {TOGGLES.map((t) => (
            <button
              key={t.key}
              onClick={() => toggle(t.key)}
              className={cn(
                "rounded-md border px-2 py-1 text-2xs font-medium transition-colors",
                filters[t.key]
                  ? "border-primary/40 bg-primary/10 text-foreground"
                  : "border-border bg-muted/30 text-muted-foreground hover:text-foreground",
              )}
            >
              {t.label}
            </button>
          ))}
          <div className="ml-auto flex items-center gap-3 text-2xs text-muted-foreground tnum">
            <span className="flex items-center gap-1"><Terminal className="h-3 w-3" /> {c.agentsOnline}/{c.agentsTotal} agents</span>
            <span className="flex items-center gap-1"><Cable className="h-3 w-3 text-online" /> {c.tunnelsActive}/{c.tunnelsTotal} tunnels</span>
            <span className="flex items-center gap-1"><RouteIcon className="h-3 w-3 text-info" /> {c.routesInstalled}/{c.routesTotal} routes</span>
            <span className="flex items-center gap-1"><Network className="h-3 w-3" /> {c.networks} networks</span>
          </div>
        </div>
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 overflow-hidden p-4 xl:grid-cols-[1fr_330px]">
        <Panel className="min-h-0">
          <PanelHeader title="Network graph" icon={<Network />} />
          <div className="relative min-h-0 flex-1">
            <ReactFlowProvider>
              <TopologyExplorer
                model={model}
                filters={filters}
                search={search}
                selectedId={selectedId}
                onSelect={setSelection}
              />
            </ReactFlowProvider>
            <Legend />
          </div>
        </Panel>

        <Panel className="min-h-0">
          <PanelHeader title="Inspector" icon={<Filter />} />
          <div className="min-h-0 flex-1 overflow-y-auto p-3">
            <Inspector selection={selection} tunnels={tunnels} />
          </div>
        </Panel>
      </div>
    </div>
  );
}

function Legend() {
  return (
    <div className="pointer-events-none absolute bottom-3 right-3 rounded-md border border-border bg-card/90 px-2.5 py-2 text-2xs shadow-panel backdrop-blur">
      <div className="mb-1 font-semibold uppercase tracking-wider text-muted-foreground">Legend</div>
      <div className="grid grid-cols-1 gap-1 text-muted-foreground">
        <div className="flex items-center gap-2"><Laptop className="h-3 w-3" /> Operator</div>
        <div className="flex items-center gap-2"><Boxes className="h-3 w-3 text-primary" /> Controller</div>
        <div className="flex items-center gap-2"><Terminal className="h-3 w-3 text-online" /> Agent</div>
        <div className="flex items-center gap-2"><Network className="h-3 w-3" /> Network</div>
        <div className="my-1 h-px bg-border" />
        <LegendLine color="hsl(var(--online))" label="Control / tunnel" />
        <LegendLine color="hsl(var(--info))" label="Route" dash="6 4" />
        <LegendLine color="hsl(var(--muted-foreground))" label="Reachable network" dash="2 4" />
      </div>
    </div>
  );
}

function LegendLine({ color, label, dash }: { color: string; label: string; dash?: string }) {
  return (
    <div className="flex items-center gap-2">
      <svg width="20" height="6">
        <line x1="0" y1="3" x2="20" y2="3" stroke={color} strokeWidth="2" strokeDasharray={dash} />
      </svg>
      {label}
    </div>
  );
}

function Inspector({ selection, tunnels }: { selection: TopoSelection; tunnels: Tunnel[] }) {
  if (!selection) {
    return <EmptyState icon={Network} title="Nothing selected" hint="Click a node or a connection to inspect it." />;
  }

  if (selection.type === "node") {
    const n = selection.node;
    if (n.kind === "agent" && n.ref?.agent) {
      const a = n.ref.agent;
      const its = tunnels.filter((t) => t.agent_id === a.id);
      return (
        <div className="flex flex-col gap-3">
          <Title label={a.name} status={a.status} badge="Agent" />
          <div>
            <KeyValue label="Hostname">{a.hostname}</KeyValue>
            <KeyValue label="OS">{a.os_label}</KeyValue>
            <KeyValue label="Version">v{a.agent_version}</KeyValue>
            <KeyValue label="Primary IP">{a.primary_ip ?? "—"}</KeyValue>
            <KeyValue label="Status">{a.status}</KeyValue>
            <KeyValue label="Uptime">{humanDuration(a.uptime_secs)}</KeyValue>
            <KeyValue label="Heartbeat">{relativeAgo(a.last_seen_secs)}</KeyValue>
          </div>
          {a.interfaces.length > 0 && (
            <Section title="Interfaces">
              {a.interfaces.map((i) => (
                <KeyValue key={i.name} label={i.name}>{i.addresses.join(", ") || "—"}</KeyValue>
              ))}
            </Section>
          )}
          <Section title={`Tunnels (${its.length})`}>
            {its.length === 0 ? (
              <div className="text-2xs text-muted-foreground">No active tunnels.</div>
            ) : (
              its.map((t) => (
                <KeyValue key={t.full_id} label={`${t.id} · ${t.kind.toUpperCase()}`}>
                  ↑{humanBytes(t.bytes_tx)} ↓{humanBytes(t.bytes_rx)}
                </KeyValue>
              ))
            )}
          </Section>
        </div>
      );
    }
    if (n.kind === "network" && n.ref?.network) {
      const net = n.ref.network;
      return (
        <div className="flex flex-col gap-3">
          <Title label={net.cidr} badge="Network" />
          <div>
            <KeyValue label="Subnet">{net.cidr}</KeyValue>
            <KeyValue label="Reached via">{net.providerAgentNames.join(", ") || "—"}</KeyValue>
            <KeyValue label="Routes">{net.routes.length || "—"}</KeyValue>
          </div>
          {net.routes.length > 0 && (
            <Section title="Routes to this subnet">
              {net.routes.map((r) => (
                <KeyValue key={r.id} label={r.agent_name}>{r.dev} · {r.install}</KeyValue>
              ))}
            </Section>
          )}
          <Note>Reachable subnet advertised through a connected agent's interface. This is a reachability relationship, not a tunnel.</Note>
        </div>
      );
    }
    return (
      <div className="flex flex-col gap-3">
        <Title label={n.label} status={n.status === "neutral" ? undefined : n.status} badge={n.kind} />
        {n.sub && <KeyValue label="Address">{n.sub}</KeyValue>}
      </div>
    );
  }

  // Edge inspector
  const e = selection.edge;
  if (e.kind === "tunnel" && e.ref?.tunnel) {
    const t = e.ref.tunnel;
    return (
      <div className="flex flex-col gap-3">
        <Title label={`${t.id}`} badge="Tunnel" />
        <div>
          <KeyValue label="Type">{t.kind.toUpperCase()}</KeyValue>
          <KeyValue label="Source agent">{t.agent_name}</KeyValue>
          <KeyValue label="Local listener">{t.local_endpoint ?? "—"}</KeyValue>
          <KeyValue label="Remote endpoint">{t.remote_endpoint ?? "—"}</KeyValue>
          <KeyValue label="State">{t.state}</KeyValue>
          <KeyValue label="Health">{t.health}</KeyValue>
          <KeyValue label="Duration">{humanDuration(t.duration_secs)}</KeyValue>
          <KeyValue label="Traffic">↑{humanBytes(t.bytes_tx)} ↓{humanBytes(t.bytes_rx)}</KeyValue>
        </div>
      </div>
    );
  }
  if (e.kind === "route" && e.ref?.route) {
    const r = e.ref.route;
    return (
      <div className="flex flex-col gap-3">
        <Title label={r.network} badge="Route" />
        <div>
          <KeyValue label="Destination">{r.network}</KeyValue>
          <KeyValue label="Gateway">{r.gateway}</KeyValue>
          <KeyValue label="Via agent">{r.agent_name}</KeyValue>
          <KeyValue label="Interface">{r.dev}</KeyValue>
          <KeyValue label="Type">{r.kind}</KeyValue>
          <KeyValue label="Install">{r.install}</KeyValue>
          <KeyValue label="Reach">{r.reach}</KeyValue>
          {r.conflict && <KeyValue label="Conflict">⚠ overlaps another route</KeyValue>}
        </div>
        <Note>A route is a kernel routing relationship — it is not a tunnel and is never counted as one.</Note>
      </div>
    );
  }
  if (e.kind === "control" && e.ref?.agent) {
    const a = e.ref.agent;
    return (
      <div className="flex flex-col gap-3">
        <Title label={`${a.name} control`} status={a.status} badge="Control channel" />
        <KeyValue label="Transport">mTLS</KeyValue>
        <KeyValue label="Peer">{a.connected_addr}</KeyValue>
        <KeyValue label="Heartbeat">{relativeAgo(a.last_seen_secs)}</KeyValue>
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-3">
      <Title label={e.label ?? e.kind} badge={e.kind} />
    </div>
  );
}

function Title({ label, status, badge }: { label: string; status?: string; badge: string }) {
  return (
    <div className="flex items-center justify-between">
      <div className="flex items-center gap-2">
        <span className="text-sm font-semibold">{label}</span>
        {status && status !== "neutral" && (
          <StatusDot status={status === "online" ? "online" : status === "error" ? "warn" : "offline"} pulse={status === "online"} />
        )}
      </div>
      <span className="text-2xs uppercase tracking-wider text-muted-foreground">{badge}</span>
    </div>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div>
      <div className="mb-1.5 vyuh-section-title">{title}</div>
      {children}
    </div>
  );
}

function Note({ children }: { children: React.ReactNode }) {
  return <div className="rounded-md border border-info/30 bg-info/10 px-2.5 py-2 text-2xs text-info">{children}</div>;
}
