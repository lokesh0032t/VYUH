import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Cable, Plus, Square, X } from "lucide-react";
import { useDataStore } from "@/stores/data";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { SearchInput } from "@/components/common/SearchInput";
import { KeyValue } from "@/components/common/KeyValue";
import { TunnelsTable } from "@/components/dashboard/TunnelsTable";
import { TunnelStateBadge } from "@/components/common/badges";
import { EmptyState } from "@/components/common/EmptyState";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { CreateTunnelDialog } from "@/components/dialogs/CreateTunnelDialog";
import { ConfirmDialog } from "@/components/dialogs/ConfirmDialog";
import { humanBytes, humanDuration } from "@/lib/format";

export function Tunnels() {
  const { tunnels, agents, source, refreshFast } = useDataStore();
  const push = useToast((s) => s.push);
  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [closeOpen, setCloseOpen] = useState(false);

  const filtered = useMemo(() => tunnels.filter((t) => kindFilter === "all" || t.kind === kindFilter), [tunnels, kindFilter]);
  const selected = tunnels.find((t) => t.id === selectedId) ?? filtered[0];

  // Pause/suspend is genuinely not a controller operation — report honestly
  // rather than faking it.
  const pauseUnavailable = () =>
    push({
      tone: "warn",
      title: "Pause not supported",
      description: "The controller has no pause/suspend operation. You can close a tunnel and reopen it.",
    });

  const doClose = async () => {
    setCloseOpen(false);
    if (!selected) return;
    if (source !== "live") {
      push({ tone: "warn", title: "Demo mode", description: "Connect a live controller (Settings) to close real tunnels." });
      return;
    }
    try {
      await api.closeTunnel(selected.full_id);
      push({ tone: "success", title: `Tunnel ${selected.id} closed`, description: "Data path torn down; any TUN routes removed." });
      setSelectedId(null);
      await refreshFast();
    } catch (e) {
      push({ tone: "error", title: "Close failed", description: String(e instanceof Error ? e.message : e) });
    }
  };

  const doCreate = async (spec: { agentId: string; kind: "socks5" | "tun"; bind: string; cidr: string }) => {
    setCreateOpen(false);
    if (source !== "live") {
      push({ tone: "warn", title: "Demo mode", description: "Switch to a connected live controller (Settings) to open real tunnels." });
      return;
    }
    try {
      const id = await api.createTunnel(spec);
      push({ tone: "success", title: `Tunnel ${id} opened`, description: `${spec.kind.toUpperCase()} via agent` });
      await refreshFast();
    } catch (e) {
      push({ tone: "error", title: "Create failed", description: String(e instanceof Error ? e.message : e) });
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Tunnels"
          subtitle="SOCKS5 and TUN tunnels across all agents, with live traffic counters."
          actions={
            <>
              <Tabs value={kindFilter} onValueChange={setKindFilter}>
                <TabsList>
                  <TabsTrigger value="all">All</TabsTrigger>
                  <TabsTrigger value="socks5">SOCKS5</TabsTrigger>
                  <TabsTrigger value="tun">TUN</TabsTrigger>
                </TabsList>
              </Tabs>
              <SearchInput value={search} onChange={setSearch} placeholder="Search tunnels…" className="w-52" />
              <Button size="sm" onClick={() => setCreateOpen(true)}><Plus className="h-3.5 w-3.5" /> New tunnel</Button>
            </>
          }
        />
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 overflow-hidden p-4 xl:grid-cols-[1fr_340px]">
        <Panel className="min-h-0">
          <PanelHeader title={`Inventory (${filtered.length})`} icon={<Cable />} />
          <div className="min-h-0 flex-1 overflow-y-auto">
            <TunnelsTable tunnels={filtered} search={search} onSelect={setSelectedId} selectedId={selected?.id} showEndpoints />
          </div>
        </Panel>

        <Panel className="min-h-0">
          <PanelHeader title={selected ? selected.id : "Tunnel details"} icon={<Cable />} />
          <div className="min-h-0 flex-1 overflow-y-auto p-3">
            {!selected ? (
              <EmptyState icon={Cable} title="No tunnel selected" />
            ) : (
              <div className="flex flex-col gap-3">
                <div className="flex items-center justify-between">
                  <TunnelStateBadge state={selected.state} />
                  <span className="text-2xs uppercase tracking-wider text-muted-foreground">{selected.kind}</span>
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <div className="rounded-md border border-border bg-muted/20 px-2.5 py-2">
                    <div className="flex items-center gap-1 text-2xs text-muted-foreground"><ArrowUp className="h-3 w-3" /> Sent</div>
                    <div className="font-mono text-sm tnum text-tx">{humanBytes(selected.bytes_tx)}</div>
                  </div>
                  <div className="rounded-md border border-border bg-muted/20 px-2.5 py-2">
                    <div className="flex items-center gap-1 text-2xs text-muted-foreground"><ArrowDown className="h-3 w-3" /> Received</div>
                    <div className="font-mono text-sm tnum text-rx">{humanBytes(selected.bytes_rx)}</div>
                  </div>
                </div>
                <div>
                  <KeyValue label="Agent">{selected.agent_name}</KeyValue>
                  <KeyValue label="Local endpoint">{selected.local_endpoint ?? "—"}</KeyValue>
                  <KeyValue label="Remote">{selected.remote_endpoint ?? "—"}</KeyValue>
                  <KeyValue label="Duration">{humanDuration(selected.duration_secs)}</KeyValue>
                  <KeyValue label="Connections">{selected.connections_opened}</KeyValue>
                  <KeyValue label="Failed">{selected.connections_failed}</KeyValue>
                  <KeyValue label="Health">{selected.health}</KeyValue>
                </div>
                <div className="flex gap-2">
                  <Button variant="outline" size="sm" className="flex-1" onClick={pauseUnavailable}><Square className="h-3.5 w-3.5" /> Pause</Button>
                  <Button variant="destructive" size="sm" className="flex-1" onClick={() => setCloseOpen(true)}><X className="h-3.5 w-3.5" /> Close</Button>
                </div>
              </div>
            )}
          </div>
        </Panel>
      </div>

      <CreateTunnelDialog
        open={createOpen}
        onOpenChange={setCreateOpen}
        agents={agents}
        onCreate={doCreate}
      />
      <ConfirmDialog
        open={closeOpen}
        onOpenChange={setCloseOpen}
        title={`Close tunnel ${selected?.id ?? ""}?`}
        description="Closing tears down the data path and any OS routes installed for this tunnel. This action is logged. (Reverse listeners stop being tracked, but the agent keeps its bound socket until its session ends.)"
        confirmLabel="Close tunnel"
        destructive
        onConfirm={doClose}
      />
    </div>
  );
}
