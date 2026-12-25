import { useState } from "react";
import { ArrowLeftRight, Plus, Radio, X } from "lucide-react";
import { useDataStore } from "@/stores/data";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field } from "@/components/common/Field";
import { EmptyState } from "@/components/common/EmptyState";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import type { ReverseListener as ReverseListenerDto } from "@/types";

export function ReverseListener() {
  const { agents } = useDataStore();
  const push = useToast((s) => s.push);
  const [nodeId, setNodeId] = useState("");
  const [remoteBind, setRemoteBind] = useState("0.0.0.0:4444");
  const [forwardTo, setForwardTo] = useState("127.0.0.1:8080");
  const [busy, setBusy] = useState(false);
  const [listeners, setListeners] = useState<ReverseListenerDto[]>([]);

  const create = async () => {
    const node = agents.find((a) => a.id === nodeId);
    if (!node) {
      push({ tone: "warn", title: "Select a node", description: "Choose the connected node to bind the listener on." });
      return;
    }
    if (!remoteBind.trim() || !forwardTo.trim()) {
      push({ tone: "warn", title: "Missing fields", description: "Remote bind and forward-to addresses are required." });
      return;
    }
    setBusy(true);
    try {
      const l = await api.createReverseListener({ nodeId: node.id, nodeName: node.name, remoteBind: remoteBind.trim(), forwardTo: forwardTo.trim() });
      setListeners((prev) => [...prev, l]);
      push({ tone: "success", title: "Listener created", description: `${node.name} ${l.remote_bind} → ${l.forward_to}` });
    } catch (e) {
      push({ tone: "error", title: "Create failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  const close = async (l: ReverseListenerDto) => {
    try {
      await api.closeReverseListener(l.id);
      setListeners((prev) => prev.filter((x) => x.id !== l.id));
      push({ tone: "info", title: "Listener closed", description: `${l.remote_bind} on ${l.node_name} removed.` });
    } catch (e) {
      push({ tone: "error", title: "Close failed", description: String(e instanceof Error ? e.message : e) });
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Reverse Listener" subtitle="Bind a port on a remote node and forward inbound connections back to a local address." />
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 overflow-hidden p-4 xl:grid-cols-[360px_1fr]">
        <Panel className="min-h-0">
          <PanelHeader title="New listener" icon={<Radio />} />
          <div className="grid gap-3 p-4">
            <Field label="Node" hint="Connected node that binds the listening socket.">
              <Select value={nodeId} onValueChange={setNodeId}>
                <SelectTrigger className="h-9"><SelectValue placeholder="Select a node…" /></SelectTrigger>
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
            </Field>
            <Field label="Remote bind address" hint="Address:port to listen on, on the remote node.">
              <Input value={remoteBind} onChange={(e) => setRemoteBind(e.target.value)} className="font-mono" placeholder="0.0.0.0:4444" />
            </Field>
            <Field label="Forward to" hint="Local address inbound connections are relayed to.">
              <Input value={forwardTo} onChange={(e) => setForwardTo(e.target.value)} className="font-mono" placeholder="127.0.0.1:8080" />
            </Field>
            <Button onClick={create} disabled={busy} className="mt-1">
              <Plus className="h-3.5 w-3.5" /> {busy ? "Creating…" : "Create Listener"}
            </Button>
          </div>
        </Panel>

        <Panel className="min-h-0">
          <PanelHeader title={`Active listeners (${listeners.length})`} icon={<ArrowLeftRight />} />
          <div className="min-h-0 flex-1 overflow-y-auto">
            {listeners.length === 0 ? (
              <EmptyState icon={ArrowLeftRight} title="No active listeners" hint="Create a reverse listener to bind a remote port." />
            ) : (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Node</TableHead>
                    <TableHead>Remote bind</TableHead>
                    <TableHead>Forward to</TableHead>
                    <TableHead className="text-right">Conns</TableHead>
                    <TableHead className="w-10" />
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {listeners.map((l) => (
                    <TableRow key={l.id}>
                      <TableCell className="text-xs">{l.node_name}</TableCell>
                      <TableCell className="font-mono text-xs">{l.remote_bind}</TableCell>
                      <TableCell className="font-mono text-xs">{l.forward_to}</TableCell>
                      <TableCell className="text-right font-mono text-xs tnum">{l.connections}</TableCell>
                      <TableCell>
                        <Button variant="ghost" size="icon-sm" onClick={() => close(l)} aria-label="Close listener">
                          <X className="h-3.5 w-3.5" />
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
