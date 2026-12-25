import { useEffect, useState } from "react";
import { Plug, PlugZap, ShieldCheck } from "lucide-react";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { useDataStore } from "@/stores/data";
import { useSettingsStore } from "@/stores/settings";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field } from "@/components/common/Field";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { StatusDot } from "@/components/common/StatusDot";
import type { LiveStatus } from "@/types";

const LS_KEY = "vyuh-controller-form";

// Fallback only — the real defaults come from the backend (get_connect_defaults),
// which reports the address and dev-PKI paths of the controller this app
// auto-starts, so following them actually connects.
const defaults = {
  listen: "127.0.0.1:11601",
  ca_cert: "~/.vyuh/ca.pem",
  cert: "~/.vyuh/controller.pem",
  key: "~/.vyuh/controller.key",
};

export function ConnectController() {
  const push = useToast((s) => s.push);
  const refreshSlow = useDataStore((s) => s.refreshSlow);
  const refreshFast = useDataStore((s) => s.refreshFast);
  const cfg = useSettingsStore.getState();
  const [form, setForm] = useState(() => {
    // Seed from the Configuration defaults (controller listen + PKI paths), then
    // overlay anything previously entered here.
    const seed = {
      listen: cfg.controller.listen || defaults.listen,
      ca_cert: cfg.pki.caCert || defaults.ca_cert,
      cert: cfg.pki.controllerCert || defaults.cert,
      key: defaults.key,
    };
    try {
      return { ...seed, ...JSON.parse(localStorage.getItem(LS_KEY) || "{}") };
    } catch {
      return seed;
    }
  });
  const [status, setStatus] = useState<LiveStatus | null>(null);
  const [busy, setBusy] = useState(false);

  const refreshStatus = () => api.getLiveStatus().then(setStatus).catch(() => {});
  useEffect(() => {
    refreshStatus();
    const t = setInterval(refreshStatus, 3000);
    return () => clearInterval(t);
  }, []);

  // Seed the form from the backend's real connection defaults (the auto-started
  // controller's address + dev-PKI paths) when the operator hasn't saved their
  // own values here yet. This keeps the form matched to a certificate that is
  // actually valid for the listen address.
  useEffect(() => {
    if (localStorage.getItem(LS_KEY)) return;
    api.getConnectDefaults()
      .then((d) => {
        if (!d.ca_cert && !d.cert) return; // non-live build: keep seed
        setForm({ listen: d.listen, ca_cert: d.ca_cert, cert: d.cert, key: d.key });
      })
      .catch(() => {});
  }, []);

  const set = (k: keyof typeof defaults, v: string) => {
    const next = { ...form, [k]: v };
    setForm(next);
    localStorage.setItem(LS_KEY, JSON.stringify(next));
  };

  const connect = async () => {
    setBusy(true);
    try {
      const s = await api.connectController(form);
      setStatus(s);
      push({ tone: "success", title: "Controller connected", description: `Listening on ${s.listen}` });
      await refreshSlow();
      await refreshFast();
    } catch (e) {
      push({ tone: "error", title: "Connection failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  const disconnect = async () => {
    setBusy(true);
    try {
      const s = await api.disconnectController();
      setStatus(s);
      push({ tone: "info", title: "Controller disconnected" });
    } finally {
      setBusy(false);
    }
  };

  const connected = status?.connected ?? false;
  const noFeature = status && !status.feature;

  return (
    <Panel className="lg:col-span-2">
      <PanelHeader
        title="Connect controller"
        icon={<Plug />}
        actions={
          <span className="flex items-center gap-1.5 text-2xs">
            <StatusDot status={connected ? "online" : "neutral"} pulse={connected} />
            <span className={connected ? "text-online" : "text-muted-foreground"}>
              {connected ? `Live · ${status?.agents ?? 0} agent(s)` : "Not connected"}
            </span>
          </span>
        }
      />
      <div className="p-4">
        {noFeature && (
          <div className="mb-3 flex items-start gap-2 rounded-md border border-warn/30 bg-warn/10 px-2.5 py-2 text-2xs text-warn">
            <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>
              This build was compiled without the <code className="font-mono">live</code> feature, so it serves demo data only.
              Rebuild with <code className="font-mono">cargo tauri build --features live</code> (or <code className="font-mono">npm run tauri dev -- --features live</code>) to embed a real controller.
            </span>
          </div>
        )}
        <div className="grid gap-3 md:grid-cols-2">
          <Field label="Listen address" hint="Address:port for the mTLS control plane.">
            <Input value={form.listen} onChange={(e) => set("listen", e.target.value)} className="font-mono" disabled={connected} />
          </Field>
          <Field label="CA certificate" hint="Agents are pinned to this CA.">
            <Input value={form.ca_cert} onChange={(e) => set("ca_cert", e.target.value)} className="font-mono" disabled={connected} />
          </Field>
          <Field label="Controller certificate">
            <Input value={form.cert} onChange={(e) => set("cert", e.target.value)} className="font-mono" disabled={connected} />
          </Field>
          <Field label="Controller key">
            <Input value={form.key} onChange={(e) => set("key", e.target.value)} className="font-mono" disabled={connected} />
          </Field>
        </div>
        <p className="mt-2 text-2xs text-muted-foreground">
          Generate development PKI with <code className="font-mono">vyuh gen-pki</code>. A TUN tunnel additionally needs <code className="font-mono">CAP_NET_ADMIN</code> on this host.
        </p>
        <div className="mt-3 flex gap-2">
          {!connected ? (
            <Button size="sm" onClick={connect} disabled={busy || !!noFeature}>
              <PlugZap className="h-3.5 w-3.5" /> {busy ? "Connecting…" : "Connect"}
            </Button>
          ) : (
            <Button size="sm" variant="outline" onClick={disconnect} disabled={busy}>
              <Plug className="h-3.5 w-3.5" /> Disconnect
            </Button>
          )}
        </div>
      </div>
    </Panel>
  );
}
