import { useMemo, useState } from "react";
import { Power, RefreshCw, Terminal, Users } from "lucide-react";
import { cn } from "@/lib/utils";
import { useDataStore } from "@/stores/data";
import { useUiStore } from "@/stores/ui";
import { useToast } from "@/stores/toast";
import { api } from "@/services/api";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { SearchInput } from "@/components/common/SearchInput";
import { AgentsTable } from "@/components/dashboard/AgentsTable";
import { AgentDetailPanel } from "@/components/dashboard/AgentDetailPanel";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { ConfirmDialog } from "@/components/dialogs/ConfirmDialog";
import { OsIcon } from "@/components/common/badges";

export function Agents() {
  const { agents, tunnels, series, refreshFast, refreshSlow } = useDataStore();
  const { selectedAgentId, selectAgent } = useUiStore();
  const push = useToast((s) => s.push);
  const [refreshing, setRefreshing] = useState(false);

  const doRefresh = async () => {
    setRefreshing(true);
    try {
      // Pull fresh agent inventory + live counters from the controller.
      await Promise.all([refreshSlow(), refreshFast()]);
    } catch (e) {
      push({ tone: "error", title: "Refresh failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setRefreshing(false);
    }
  };

  const doTerminate = async () => {
    setConfirmKill(false);
    if (!selected) return;
    try {
      await api.disconnectAgent(selected.full_id);
      push({ tone: "success", title: `${selected.name} session terminated`, description: "Control channel dropped and its tunnels closed." });
      await refreshFast();
    } catch (e) {
      push({ tone: "error", title: "Terminate failed", description: String(e instanceof Error ? e.message : e) });
    }
  };
  const [search, setSearch] = useState("");
  const [osFilter, setOsFilter] = useState("all");
  const [statusFilter, setStatusFilter] = useState("all");
  const [confirmKill, setConfirmKill] = useState(false);

  const filtered = useMemo(
    () => agents.filter((a) => (osFilter === "all" || a.os === osFilter) && (statusFilter === "all" || a.status === statusFilter)),
    [agents, osFilter, statusFilter]
  );

  const selected = agents.find((a) => a.id === selectedAgentId) ?? filtered[0] ?? agents[0];

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Agents"
          subtitle="Connected pivot agents, their inventory and sessions."
          actions={
            <>
              <Select value={statusFilter} onValueChange={setStatusFilter}>
                <SelectTrigger className="w-28"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">All status</SelectItem>
                  <SelectItem value="online">Online</SelectItem>
                  <SelectItem value="stale">Stale</SelectItem>
                  <SelectItem value="offline">Offline</SelectItem>
                </SelectContent>
              </Select>
              <Select value={osFilter} onValueChange={setOsFilter}>
                <SelectTrigger className="w-28"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">All OS</SelectItem>
                  <SelectItem value="linux">Linux</SelectItem>
                  <SelectItem value="windows">Windows</SelectItem>
                  <SelectItem value="darwin">macOS</SelectItem>
                </SelectContent>
              </Select>
              <SearchInput value={search} onChange={setSearch} placeholder="Search agents…" className="w-56" />
            </>
          }
        />
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 overflow-hidden p-4 xl:grid-cols-[1fr_360px]">
        <Panel className="min-h-0">
          <PanelHeader title={`Inventory (${filtered.length})`} icon={<Users />} />
          <div className="min-h-0 flex-1 overflow-y-auto">
            <AgentsTable agents={filtered} search={search} selectedId={selected?.id} onSelect={selectAgent} />
          </div>
        </Panel>

        <Panel className="min-h-0">
          <PanelHeader
            title={selected ? selected.name : "Details"}
            icon={<OsIcon os={selected?.os ?? "linux"} />}
            actions={
              selected && (
                <>
                  <Button variant="ghost" size="icon-sm" className="text-muted-foreground" title="Refresh metadata" onClick={doRefresh} disabled={refreshing}><RefreshCw className={cn("h-3.5 w-3.5", refreshing && "animate-spin")} /></Button>
                  <Button variant="ghost" size="icon-sm" className="text-offline" title="Terminate agent session" onClick={() => setConfirmKill(true)} disabled={selected.status === "offline"}>
                    <Power className="h-3.5 w-3.5" />
                  </Button>
                </>
              )
            }
          />
          <div className="min-h-0 flex-1 overflow-y-auto p-3">
            {selected && (
              <div className="mb-3 flex items-center gap-2 rounded-md border border-border bg-muted/20 px-2.5 py-2">
                <Terminal className="h-4 w-4 text-muted-foreground" />
                <div className="min-w-0">
                  <div className="truncate text-xs font-medium">{selected.connected_addr}</div>
                  <div className="text-2xs text-muted-foreground">group: {selected.group ?? "—"} · {selected.full_id.slice(0, 18)}…</div>
                </div>
              </div>
            )}
            <AgentDetailPanel agent={selected} tunnels={tunnels} series={series} />
          </div>
        </Panel>
      </div>

      <ConfirmDialog
        open={confirmKill}
        onOpenChange={setConfirmKill}
        title={`Terminate ${selected?.name ?? "agent"} session?`}
        description="This disconnects the agent's control channel and tears down its active tunnels. The agent process on the host is not affected. This action is logged."
        confirmLabel="Terminate session"
        destructive
        onConfirm={doTerminate}
      />
    </div>
  );
}
