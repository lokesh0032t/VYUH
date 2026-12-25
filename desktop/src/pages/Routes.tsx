import { useMemo, useState } from "react";
import { Plus, Route as RouteIcon, TriangleAlert } from "lucide-react";
import { cn } from "@/lib/utils";
import { useDataStore } from "@/stores/data";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { SearchInput } from "@/components/common/SearchInput";
import { KeyValue } from "@/components/common/KeyValue";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { RouteInstallBadge } from "@/components/common/badges";
import { EmptyState } from "@/components/common/EmptyState";

export function Routes() {
  const { routes } = useDataStore();
  const push = useToast((s) => s.push);
  const [search, setSearch] = useState("");
  const [typeFilter, setTypeFilter] = useState("all");
  const [statusFilter, setStatusFilter] = useState("all");
  const [conflictsOnly, setConflictsOnly] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const rows = useMemo(() => {
    const q = search.trim().toLowerCase();
    return routes.filter((r) => {
      if (typeFilter !== "all" && r.kind !== typeFilter) return false;
      if (statusFilter !== "all" && r.install !== statusFilter) return false;
      if (conflictsOnly && !r.conflict) return false;
      if (q && !r.network.toLowerCase().includes(q) && !r.agent_name.toLowerCase().includes(q) && !r.dev.toLowerCase().includes(q) && !r.gateway.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [routes, search, typeFilter, statusFilter, conflictsOnly]);

  const selected = routes.find((r) => r.id === selectedId) ?? rows[0];
  // Routes that overlap the selected one (same destination on a different agent).
  const overlaps = useMemo(
    () => (selected ? routes.filter((r) => r.id !== selected.id && r.network === selected.network) : []),
    [routes, selected],
  );
  const conflicts = routes.filter((r) => r.conflict).length;

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Routes"
          subtitle="Operator-configured routes reconciled against the OS routing table."
          actions={
            <>
              <Select value={typeFilter} onValueChange={setTypeFilter}>
                <SelectTrigger className="h-8 w-[110px] text-xs"><SelectValue placeholder="Type" /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">All types</SelectItem>
                  <SelectItem value="tun">TUN</SelectItem>
                  <SelectItem value="static">Static</SelectItem>
                </SelectContent>
              </Select>
              <Select value={statusFilter} onValueChange={setStatusFilter}>
                <SelectTrigger className="h-8 w-[140px] text-xs"><SelectValue placeholder="Status" /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">All statuses</SelectItem>
                  <SelectItem value="installed">Installed</SelectItem>
                  <SelectItem value="not_installed">Not installed</SelectItem>
                  <SelectItem value="failed">Failed</SelectItem>
                </SelectContent>
              </Select>
              <SearchInput value={search} onChange={setSearch} placeholder="Search routes…" className="w-44" />
              <Button size="sm" onClick={() => push({ tone: "warn", title: "Standalone route add not available", description: "Routes are installed automatically when a TUN tunnel opens; a standalone route API is a backend roadmap item." })}>
                <Plus className="h-3.5 w-3.5" /> Add route
              </Button>
            </>
          }
        />
      </div>

      <div className="min-h-0 flex-1 overflow-hidden p-4">
        {conflicts > 0 && (
          <button
            onClick={() => setConflictsOnly((v) => !v)}
            className={cn(
              "mb-3 flex w-full items-center gap-2 rounded-md border px-3 py-2 text-xs transition-colors",
              conflictsOnly ? "border-warn/50 bg-warn/15 text-warn" : "border-warn/30 bg-warn/10 text-warn hover:bg-warn/15",
            )}
          >
            <TriangleAlert className="h-4 w-4" /> {conflicts} route conflict{conflicts > 1 ? "s" : ""} detected — overlapping destinations.
            <span className="ml-auto text-2xs opacity-80">{conflictsOnly ? "Showing conflicts · click to clear" : "Click to filter"}</span>
          </button>
        )}

        <div className="grid h-[calc(100%-0px)] min-h-0 grid-cols-1 gap-3 xl:grid-cols-[1fr_320px]">
          <Panel className="min-h-0">
            <PanelHeader title={`Routing table (${rows.length})`} icon={<RouteIcon />} />
            <div className="min-h-0 flex-1 overflow-y-auto">
              {rows.length === 0 ? (
                <EmptyState icon={RouteIcon} title="No routes match" hint="Adjust filters, or create a TUN tunnel to populate the table." className="py-12" />
              ) : (
                <Table>
                  <TableHeader>
                    <TableRow className="hover:bg-transparent">
                      <TableHead>Destination</TableHead>
                      <TableHead>Gateway</TableHead>
                      <TableHead>Agent</TableHead>
                      <TableHead>Interface</TableHead>
                      <TableHead>Type</TableHead>
                      <TableHead>Status</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {rows.map((r) => (
                      <TableRow
                        key={r.id}
                        onClick={() => setSelectedId(r.id)}
                        data-state={selected?.id === r.id ? "selected" : undefined}
                        className={cn("cursor-pointer", r.conflict && "bg-warn/5")}
                      >
                        <TableCell className="font-mono text-xs tnum">
                          <span className="flex items-center gap-1.5">
                            {r.conflict && <TriangleAlert className="h-3 w-3 text-warn" />}
                            {r.network}
                          </span>
                        </TableCell>
                        <TableCell className="font-mono text-xs text-muted-foreground tnum">{r.gateway}</TableCell>
                        <TableCell className="text-xs">{r.agent_name}</TableCell>
                        <TableCell className="font-mono text-xs text-muted-foreground">{r.dev}</TableCell>
                        <TableCell><Badge variant="outline" className="uppercase">{r.kind}</Badge></TableCell>
                        <TableCell><RouteInstallBadge route={r} /></TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              )}
            </div>
          </Panel>

          <Panel className="min-h-0">
            <PanelHeader title={selected ? selected.network : "Route details"} icon={<RouteIcon />} />
            <div className="min-h-0 flex-1 overflow-y-auto p-3">
              {!selected ? (
                <EmptyState icon={RouteIcon} title="No route selected" hint="Click a route to inspect it." />
              ) : (
                <div className="flex flex-col gap-3">
                  <div className="flex items-center justify-between">
                    <span className="font-mono text-sm font-semibold tnum">{selected.network}</span>
                    <RouteInstallBadge route={selected} />
                  </div>
                  <div>
                    <KeyValue label="Destination">{selected.network}</KeyValue>
                    <KeyValue label="Gateway">{selected.gateway}</KeyValue>
                    <KeyValue label="Via agent">{selected.agent_name}</KeyValue>
                    <KeyValue label="Interface">{selected.dev}</KeyValue>
                    <KeyValue label="Type">{selected.kind}</KeyValue>
                    <KeyValue label="Install">{selected.install.replace("_", " ")}</KeyValue>
                    <KeyValue label="Reachability">{selected.reach}</KeyValue>
                  </div>
                  {selected.conflict && (
                    <div className="rounded-md border border-warn/30 bg-warn/10 px-2.5 py-2 text-2xs text-warn">
                      <div className="mb-1 flex items-center gap-1 font-semibold"><TriangleAlert className="h-3 w-3" /> Route conflict</div>
                      {overlaps.length > 0 ? (
                        <>This destination is also routed via {overlaps.map((o) => o.agent_name).join(", ")}. Overlapping routes can send traffic through the wrong agent.</>
                      ) : (
                        <>This destination overlaps another configured route.</>
                      )}
                    </div>
                  )}
                  <div className="rounded-md border border-border bg-muted/20 px-2.5 py-2 text-2xs text-muted-foreground">
                    Routes are installed with their TUN tunnel and removed when it closes — there is no standalone route delete. Close the owning tunnel in Tunnels to remove this route.
                  </div>
                </div>
              )}
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
