import { useMemo, useState } from "react";
import { ChevronRight, Download, FileText } from "lucide-react";
import { cn } from "@/lib/utils";
import { api } from "@/services/api";
import { useDataStore } from "@/stores/data";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel } from "@/components/common/Panel";
import { SearchInput } from "@/components/common/SearchInput";
import { SeverityBadge } from "@/components/common/badges";
import { EmptyState } from "@/components/common/EmptyState";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { Severity } from "@/types";

export function Logs() {
  const { events } = useDataStore();
  const push = useToast((s) => s.push);
  const [search, setSearch] = useState("");
  const [sev, setSev] = useState<"all" | Severity>("all");
  const [sourceFilter, setSourceFilter] = useState("all");
  const [refFilter, setRefFilter] = useState("all"); // all | agents | tunnels | <id>
  const [expanded, setExpanded] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);

  // Distinct sources (components) and referenced ids, for the filter dropdowns.
  const sources = useMemo(
    () => Array.from(new Set(events.map((e) => e.component))).sort(),
    [events],
  );
  const refs = useMemo(() => {
    const ids = new Set<string>();
    for (const e of events) {
      if (e.agent_id) ids.add(e.agent_id);
      if (e.tunnel_id) ids.add(e.tunnel_id);
    }
    return Array.from(ids).sort();
  }, [events]);

  const rows = useMemo(() => {
    const q = search.trim().toLowerCase();
    return events
      .filter((e) => {
        if (sev !== "all" && e.severity !== sev) return false;
        if (sourceFilter !== "all" && e.component !== sourceFilter) return false;
        if (refFilter === "agents" && !e.agent_id) return false;
        if (refFilter === "tunnels" && !e.tunnel_id) return false;
        if (refFilter !== "all" && refFilter !== "agents" && refFilter !== "tunnels" && e.agent_id !== refFilter && e.tunnel_id !== refFilter) return false;
        if (q && !e.message.toLowerCase().includes(q) && !e.component.toLowerCase().includes(q) && !(e.agent_id ?? "").toLowerCase().includes(q) && !(e.tunnel_id ?? "").toLowerCase().includes(q)) return false;
        return true;
      })
      .sort((a, b) => b.at_ms - a.at_ms);
  }, [events, search, sev, sourceFilter, refFilter]);

  const doExport = async () => {
    if (rows.length === 0) {
      push({ tone: "warn", title: "Nothing to export", description: "No log entries match the current filters." });
      return;
    }
    setExporting(true);
    try {
      const path = await api.exportLogs(rows, "json");
      push({ tone: "success", title: "Logs exported", description: `${rows.length} entries written to ${path}` });
    } catch (e) {
      push({ tone: "error", title: "Export failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setExporting(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Logs"
          subtitle="Operational event log across the controller, agents and tunnels."
          actions={
            <>
              <Tabs value={sev} onValueChange={(v) => setSev(v as Severity | "all")}>
                <TabsList>
                  <TabsTrigger value="all">All</TabsTrigger>
                  <TabsTrigger value="info">Info</TabsTrigger>
                  <TabsTrigger value="warn">Warn</TabsTrigger>
                  <TabsTrigger value="error">Error</TabsTrigger>
                </TabsList>
              </Tabs>
              <Select value={sourceFilter} onValueChange={setSourceFilter}>
                <SelectTrigger className="h-8 w-[130px] text-xs"><SelectValue placeholder="Source" /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">All sources</SelectItem>
                  {sources.map((s) => <SelectItem key={s} value={s}>{s}</SelectItem>)}
                </SelectContent>
              </Select>
              <Select value={refFilter} onValueChange={setRefFilter}>
                <SelectTrigger className="h-8 w-[140px] text-xs"><SelectValue placeholder="Reference" /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">All references</SelectItem>
                  <SelectItem value="agents">Has agent</SelectItem>
                  <SelectItem value="tunnels">Has tunnel</SelectItem>
                  {refs.map((r) => <SelectItem key={r} value={r}>{r}</SelectItem>)}
                </SelectContent>
              </Select>
              <SearchInput value={search} onChange={setSearch} placeholder="Search logs…" className="w-48" />
              <Button variant="outline" size="sm" onClick={doExport} disabled={exporting}>
                <Download className="h-3.5 w-3.5" /> {exporting ? "Exporting…" : "Export"}
              </Button>
            </>
          }
        />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <Panel>
          {rows.length === 0 ? (
            <EmptyState icon={FileText} title="No log entries" hint="Adjust filters or search." className="py-12" />
          ) : (
            <div className="divide-y divide-border/60 font-mono text-xs">
              {rows.map((e) => {
                const open = expanded === e.id;
                return (
                  <div key={e.id}>
                    <button
                      onClick={() => setExpanded(open ? null : e.id)}
                      className={cn("flex w-full items-center gap-3 px-3 py-1.5 text-left hover:bg-accent/40", open && "bg-accent/30")}
                    >
                      <ChevronRight className={cn("h-3.5 w-3.5 shrink-0 text-muted-foreground transition-transform", open && "rotate-90")} />
                      <span className="shrink-0 tnum text-muted-foreground">{new Date(e.at_ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false })}</span>
                      <span className="w-14 shrink-0"><SeverityBadge severity={e.severity} /></span>
                      <span className="w-24 shrink-0 truncate text-muted-foreground">{e.component}</span>
                      <span className="min-w-0 flex-1 truncate text-foreground">{e.message}</span>
                    </button>
                    {open && (
                      <div className="border-t border-border/40 bg-muted/20 px-10 py-2 text-2xs">
                        <div className="grid grid-cols-[90px_1fr] gap-y-1 text-muted-foreground">
                          <span>timestamp</span><span className="text-foreground">{new Date(e.at_ms).toISOString()}</span>
                          <span>severity</span><span className="text-foreground">{e.severity}</span>
                          <span>component</span><span className="text-foreground">{e.component}</span>
                          <span>agent</span><span className="text-foreground">{e.agent_id ?? "—"}</span>
                          <span>tunnel</span><span className="text-foreground">{e.tunnel_id ?? "—"}</span>
                          <span>message</span><span className="text-foreground">{e.message}</span>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </Panel>
        <p className="mt-2 px-1 text-2xs text-muted-foreground">
          {rows.length} entries · live controller log
        </p>
      </div>
    </div>
  );
}
