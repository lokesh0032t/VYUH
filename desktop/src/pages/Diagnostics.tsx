import { useMemo, useState } from "react";
import { CheckCircle2, CircleAlert, CircleX, HelpCircle, Play, Stethoscope } from "lucide-react";
import { cn } from "@/lib/utils";
import { useDataStore } from "@/stores/data";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { StatTile } from "@/components/common/StatTile";
import { Button } from "@/components/ui/button";
import type { DiagnosticCheck } from "@/types";

const statusMap = {
  ok: { icon: CheckCircle2, cls: "text-online", label: "OK" },
  warn: { icon: CircleAlert, cls: "text-warn", label: "Warning" },
  error: { icon: CircleX, cls: "text-offline", label: "Error" },
  unknown: { icon: HelpCircle, cls: "text-muted-foreground", label: "Unknown" },
};

export function Diagnostics() {
  const { diagnostics, refreshSlow } = useDataStore();
  const push = useToast((s) => s.push);
  const [running, setRunning] = useState(false);

  const runAll = async () => {
    setRunning(true);
    try {
      // Re-evaluate the checks against current controller state.
      await refreshSlow();
      const n = useDataStore.getState().diagnostics.length;
      push({ tone: "success", title: "Diagnostics run complete", description: `${n} checks evaluated.` });
    } catch (e) {
      push({ tone: "error", title: "Diagnostics failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setRunning(false);
    }
  };

  const grouped = useMemo(() => {
    const m = new Map<string, DiagnosticCheck[]>();
    for (const d of diagnostics) {
      if (!m.has(d.category)) m.set(d.category, []);
      m.get(d.category)!.push(d);
    }
    return Array.from(m.entries());
  }, [diagnostics]);

  const counts = {
    ok: diagnostics.filter((d) => d.status === "ok").length,
    warn: diagnostics.filter((d) => d.status === "warn").length,
    error: diagnostics.filter((d) => d.status === "error").length,
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Diagnostics"
          subtitle="Health of the controller, agents, tunnels, routing and network."
          actions={
            <Button size="sm" onClick={runAll} disabled={running}>
              <Play className="h-3.5 w-3.5" /> {running ? "Running…" : "Run all checks"}
            </Button>
          }
        />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="grid grid-cols-3 gap-3">
          <StatTile icon={CheckCircle2} label="Passing" value={counts.ok} accent="online" />
          <StatTile icon={CircleAlert} label="Warnings" value={counts.warn} accent="warn" />
          <StatTile icon={CircleX} label="Errors" value={counts.error} accent="offline" />
        </div>

        <div className="mt-3 space-y-3">
          {grouped.map(([category, checks]) => (
            <Panel key={category}>
              <PanelHeader title={category} icon={<Stethoscope />} />
              <div className="divide-y divide-border/60">
                {checks.map((c) => {
                  const s = statusMap[c.status];
                  const Icon = s.icon;
                  return (
                    <div key={c.id} className="flex items-start gap-3 px-3 py-2.5">
                      <Icon className={cn("mt-0.5 h-4 w-4 shrink-0", s.cls)} />
                      <div className="min-w-0 flex-1">
                        <div className="text-xs font-medium text-foreground">{c.name}</div>
                        <div className="text-2xs text-muted-foreground">{c.detail}</div>
                      </div>
                      <span className={cn("shrink-0 text-2xs font-semibold uppercase tracking-wider", s.cls)}>{s.label}</span>
                    </div>
                  );
                })}
              </div>
            </Panel>
          ))}
        </div>
      </div>
    </div>
  );
}
