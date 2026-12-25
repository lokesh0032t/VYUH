import { useState } from "react";
import { ArrowRight, Link2, Plus, Trash2, Waypoints } from "lucide-react";
import { useDataStore } from "@/stores/data";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field } from "@/components/common/Field";
import { EmptyState } from "@/components/common/EmptyState";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import type { AgentChainLink } from "@/types";

export function AgentChain() {
  const { agents } = useDataStore();
  const push = useToast((s) => s.push);
  const [upstreamId, setUpstreamId] = useState("");
  const [downstreamId, setDownstreamId] = useState("");
  const [busy, setBusy] = useState(false);
  const [chains, setChains] = useState<AgentChainLink[]>([]);

  const create = async () => {
    const upstream = agents.find((a) => a.id === upstreamId);
    const downstream = agents.find((a) => a.id === downstreamId);
    if (!upstream || !downstream) {
      push({ tone: "warn", title: "Select both nodes", description: "Choose an upstream and a downstream node to chain." });
      return;
    }
    if (upstream.id === downstream.id) {
      push({ tone: "warn", title: "Nodes must differ", description: "Upstream and downstream cannot be the same node." });
      return;
    }
    setBusy(true);
    try {
      const chain = await api.createAgentChain({
        upstreamId: upstream.id,
        upstreamName: upstream.name,
        downstreamId: downstream.id,
        downstreamName: downstream.name,
      });
      setChains((prev) => [...prev, chain]);
      push({ tone: "success", title: "Chain created", description: `${upstream.name} → ${downstream.name}` });
    } catch (e) {
      push({ tone: "error", title: "Create failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  const remove = (chain: AgentChainLink) => {
    setChains((prev) => prev.filter((c) => c.id !== chain.id));
    push({ tone: "info", title: "Chain removed", description: `${chain.upstream_name} → ${chain.downstream_name}` });
  };

  const nodeSelect = (value: string, onChange: (v: string) => void, placeholder: string) => (
    <Select value={value} onValueChange={onChange}>
      <SelectTrigger className="h-9"><SelectValue placeholder={placeholder} /></SelectTrigger>
      <SelectContent>
        {agents.length === 0 ? (
          <SelectItem value="none" disabled>No connected nodes</SelectItem>
        ) : (
          agents.map((a) => (
            <SelectItem key={a.id} value={a.id}>{a.name} ({a.id})</SelectItem>
          ))
        )}
      </SelectContent>
    </Select>
  );

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Agent Chain" subtitle="Relay one node's traffic through another to reach deeper into a segmented network." />
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 overflow-hidden p-4 xl:grid-cols-[360px_1fr]">
        <Panel className="min-h-0">
          <PanelHeader title="New chain" icon={<Link2 />} />
          <div className="grid gap-3 p-4">
            <Field label="Upstream node" hint="Node closer to the operator.">
              {nodeSelect(upstreamId, setUpstreamId, "Select upstream…")}
            </Field>
            <div className="flex items-center justify-center text-muted-foreground">
              <ArrowRight className="h-4 w-4" />
            </div>
            <Field label="Downstream node" hint="Node reached through the upstream.">
              {nodeSelect(downstreamId, setDownstreamId, "Select downstream…")}
            </Field>
            <Button onClick={create} disabled={busy} className="mt-1">
              <Plus className="h-3.5 w-3.5" /> {busy ? "Creating…" : "Create Chain"}
            </Button>
          </div>
        </Panel>

        <Panel className="min-h-0">
          <PanelHeader title={`Active chains (${chains.length})`} icon={<Waypoints />} />
          <div className="min-h-0 flex-1 overflow-y-auto">
            {chains.length === 0 ? (
              <EmptyState icon={Waypoints} title="No active chains" hint="Chain two nodes to pivot through an intermediate hop." />
            ) : (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Upstream</TableHead>
                    <TableHead>Downstream</TableHead>
                    <TableHead className="text-right">Hops</TableHead>
                    <TableHead className="w-10" />
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {chains.map((c) => (
                    <TableRow key={c.id}>
                      <TableCell className="text-xs">{c.upstream_name}</TableCell>
                      <TableCell className="text-xs">
                        <span className="inline-flex items-center gap-1.5">
                          <ArrowRight className="h-3 w-3 text-muted-foreground" /> {c.downstream_name}
                        </span>
                      </TableCell>
                      <TableCell className="text-right font-mono text-xs tnum">{c.hops}</TableCell>
                      <TableCell>
                        <Button variant="ghost" size="icon-sm" onClick={() => remove(c)} aria-label="Remove chain">
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )}
          </div>
        </Panel>
      </div>
    </div>
  );
}
