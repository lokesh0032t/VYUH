import { Cable, Network, Route as RouteIcon, Save, Server, ShieldCheck } from "lucide-react";
import { useToast } from "@/stores/toast";
import { useSettingsStore } from "@/stores/settings";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field, ToggleRow } from "@/components/common/Field";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

export function Configuration() {
  const push = useToast((s) => s.push);
  const { controller, pki, network, tunnelDefaults, routing, patch } = useSettingsStore();

  // Every field persists on change (the store writes localStorage). "Save" is a
  // confirmation + a reminder that these are stored operator defaults: they seed
  // the Connect-controller and Create-tunnel forms rather than hot-reconfiguring
  // a running controller.
  const save = (section: string) =>
    push({
      tone: "success",
      title: `${section} saved`,
      description: "Stored as your defaults on this machine. To apply controller/PKI settings, use Settings → Connect controller.",
    });

  const num = (v: string, fallback: number) => {
    const n = Number(v);
    return Number.isFinite(n) ? n : fallback;
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Configuration" subtitle="Controller, PKI, network, tunnel and routing defaults — persisted on this machine." />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-5xl grid-cols-1 gap-3 lg:grid-cols-2">
          <Panel>
            <PanelHeader title="Controller" icon={<Server />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => save("Controller config")}><Save className="h-3 w-3" /> Save</Button>} />
            <div className="grid gap-3 p-4">
              <Field label="Listen address" hint="Address and port for the mTLS control plane."><Input value={controller.listen} onChange={(e) => patch("controller", { listen: e.target.value })} className="font-mono" /></Field>
              <div className="grid grid-cols-2 gap-3">
                <Field label="Max agents"><Input type="number" value={controller.maxAgents} onChange={(e) => patch("controller", { maxAgents: num(e.target.value, 64) })} className="font-mono" /></Field>
                <Field label="Heartbeat timeout (s)"><Input type="number" value={controller.heartbeatTimeout} onChange={(e) => patch("controller", { heartbeatTimeout: num(e.target.value, 30) })} className="font-mono" /></Field>
              </div>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="PKI / TLS" icon={<ShieldCheck />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => save("PKI config")}><Save className="h-3 w-3" /> Save</Button>} />
            <div className="grid gap-3 p-4">
              <Field label="CA certificate" hint="Mutual TLS — agents are pinned to this CA."><Input value={pki.caCert} onChange={(e) => patch("pki", { caCert: e.target.value })} className="font-mono" /></Field>
              <Field label="Controller certificate"><Input value={pki.controllerCert} onChange={(e) => patch("pki", { controllerCert: e.target.value })} className="font-mono" /></Field>
              <ToggleRow label="Enforce cert ↔ ID binding" hint="Reject agents whose cert CN ≠ reported ID."><Switch checked={pki.enforceBinding} onCheckedChange={(v) => patch("pki", { enforceBinding: v })} /></ToggleRow>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Network / TUN" icon={<Network />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => save("Network config")}><Save className="h-3 w-3" /> Save</Button>} />
            <div className="grid gap-3 p-4">
              <div className="grid grid-cols-2 gap-3">
                <Field label="TUN device name"><Input value={network.tunName} onChange={(e) => patch("network", { tunName: e.target.value })} className="font-mono" /></Field>
                <Field label="MTU"><Input type="number" value={network.mtu} onChange={(e) => patch("network", { mtu: num(e.target.value, 1500) })} className="font-mono" /></Field>
              </div>
              <Field label="TUN address pool" hint="CIDR pool for userland TUN endpoints."><Input value={network.tunPool} onChange={(e) => patch("network", { tunPool: e.target.value })} className="font-mono" /></Field>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Tunnel defaults" icon={<Cable />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => save("Tunnel defaults")}><Save className="h-3 w-3" /> Save</Button>} />
            <div className="grid gap-3 p-4">
              <Field label="Default SOCKS5 bind" hint="Seeds the New Tunnel dialog."><Input value={tunnelDefaults.socksBind} onChange={(e) => patch("tunnelDefaults", { socksBind: e.target.value })} className="font-mono" /></Field>
              <Field label="Default TUN subnet" hint="Seeds the New Tunnel dialog (TUN routes)."><Input value={tunnelDefaults.cidr} onChange={(e) => patch("tunnelDefaults", { cidr: e.target.value })} className="font-mono" /></Field>
              <Field label="Default tunnel type">
                <Select value={tunnelDefaults.defaultKind} onValueChange={(v) => patch("tunnelDefaults", { defaultKind: v as "socks5" | "tun" })}>
                  <SelectTrigger className="h-9"><SelectValue /></SelectTrigger>
                  <SelectContent>
                    <SelectItem value="socks5">SOCKS5 proxy</SelectItem>
                    <SelectItem value="tun">TUN (L3)</SelectItem>
                  </SelectContent>
                </Select>
              </Field>
              <ToggleRow label="UDP associate" hint="UDP relay is not yet implemented in the backend."><Switch disabled /></ToggleRow>
            </div>
          </Panel>

          <Panel className="lg:col-span-2">
            <PanelHeader title="Routing preferences" icon={<RouteIcon />} actions={<Button variant="ghost" size="sm" className="h-6 text-2xs" onClick={() => save("Routing preferences")}><Save className="h-3 w-3" /> Save</Button>} />
            <div className="divide-y divide-border px-4">
              <ToggleRow label="Auto-install routes for TUN tunnels" hint="Install OS routes automatically when a TUN tunnel opens."><Switch checked={routing.autoRoute} onCheckedChange={(v) => patch("routing", { autoRoute: v })} /></ToggleRow>
              <ToggleRow label="Auto-reconnect agents" hint="Re-establish the control channel after transient drops."><Switch checked={routing.autoReconnect} onCheckedChange={(v) => patch("routing", { autoReconnect: v })} /></ToggleRow>
              <ToggleRow label="Warn on overlapping routes" hint="Flag configured routes whose destinations overlap."><Switch checked={routing.warnOverlap} onCheckedChange={(v) => patch("routing", { warnOverlap: v })} /></ToggleRow>
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
