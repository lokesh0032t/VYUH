import { useState } from "react";
import { Info } from "lucide-react";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { useSettingsStore } from "@/stores/settings";
import type { Agent } from "@/types";

export function CreateTunnelDialog({
  open,
  onOpenChange,
  agents,
  onCreate,
}: {
  open: boolean;
  onOpenChange: (b: boolean) => void;
  agents: Agent[];
  onCreate: (spec: { agentId: string; kind: "socks5" | "tun"; bind: string; cidr: string }) => void;
}) {
  const defaults = useSettingsStore((s) => s.tunnelDefaults);
  const online = agents.filter((a) => a.status !== "offline");
  const [agentId, setAgentId] = useState(online[0]?.id ?? "");
  const [kind, setKind] = useState<"socks5" | "tun">(defaults.defaultKind);
  const [bind, setBind] = useState(defaults.socksBind);
  const [cidr, setCidr] = useState(defaults.cidr);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Create tunnel</DialogTitle>
          <DialogDescription>Open a new tunnel through a connected agent. The tunnel becomes Active only once the data path is established.</DialogDescription>
        </DialogHeader>

        <div className="grid gap-3">
          <div className="grid gap-1.5">
            <Label className="text-xs">Agent</Label>
            <Select value={agentId} onValueChange={setAgentId}>
              <SelectTrigger className="h-9"><SelectValue placeholder="Select agent" /></SelectTrigger>
              <SelectContent>
                {online.map((a) => (
                  <SelectItem key={a.id} value={a.id}>{a.name} — {a.hostname} ({a.primary_ip})</SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>

          <div className="grid gap-1.5">
            <Label className="text-xs">Tunnel type</Label>
            <Select value={kind} onValueChange={(v) => setKind(v as "socks5" | "tun")}>
              <SelectTrigger className="h-9"><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="socks5">SOCKS5 proxy (per-connection egress)</SelectItem>
                <SelectItem value="tun">TUN (L3, route a subnet)</SelectItem>
              </SelectContent>
            </Select>
          </div>

          {kind === "socks5" ? (
            <div className="grid gap-1.5">
              <Label className="text-xs">Local bind address</Label>
              <Input value={bind} onChange={(e) => setBind(e.target.value)} className="font-mono" placeholder="127.0.0.1:1080" />
            </div>
          ) : (
            <div className="grid gap-1.5">
              <Label className="text-xs">Route CIDR</Label>
              <Input value={cidr} onChange={(e) => setCidr(e.target.value)} className="font-mono" placeholder="10.10.10.0/24" />
            </div>
          )}

          <div className="flex items-start gap-2 rounded-md border border-info/30 bg-info/10 px-2.5 py-2 text-2xs text-info">
            <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>
              {kind === "tun"
                ? "A TUN route installs an OS route to the subnet via the agent. Reachability is shown as configured until verified."
                : "SOCKS5 binds a local proxy; application traffic egresses through the selected agent."}
            </span>
          </div>
        </div>

        <DialogFooter>
          <Button variant="outline" size="sm" onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button size="sm" onClick={() => onCreate({ agentId, kind, bind, cidr })} disabled={!agentId}>Create tunnel</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
