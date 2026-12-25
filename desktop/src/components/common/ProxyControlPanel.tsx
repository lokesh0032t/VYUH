import { useEffect, useState } from "react";
import { ArrowDown, ArrowUp, Link2, Play, Plug, Square, Users } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field, ToggleRow } from "@/components/common/Field";
import { StatTile } from "@/components/common/StatTile";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { humanBytes } from "@/lib/format";
import type { ProxyParams, ProxyStatus } from "@/types";

export function ProxyControlPanel({
  title,
  subtitle,
  icon,
  defaultPort,
  start,
  stop,
  fetchStatus,
}: {
  title: string;
  subtitle: string;
  icon: LucideIcon;
  defaultPort: number;
  start: (params: ProxyParams) => Promise<ProxyStatus>;
  stop: () => Promise<ProxyStatus>;
  /** Reads the proxy's current status from the backend. Polled so the panel
   *  reflects a proxy that is still running after navigating away and back. */
  fetchStatus: () => Promise<ProxyStatus>;
}) {
  const Icon = icon;
  const push = useToast((s) => s.push);
  const [listen, setListen] = useState("127.0.0.1");
  const [port, setPort] = useState(defaultPort);
  const [authEnabled, setAuthEnabled] = useState(false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<ProxyStatus | null>(null);
  const running = status?.running ?? false;

  // Pull the real backend status on mount and keep it fresh. Without this the
  // panel's state was component-local, so leaving the page and returning reset
  // it to "Stopped" even while the proxy was still bound and serving.
  useEffect(() => {
    let active = true;
    const sync = () => fetchStatus().then((s) => { if (active) setStatus(s); }).catch(() => {});
    sync();
    const t = setInterval(sync, 2000);
    return () => { active = false; clearInterval(t); };
  }, [fetchStatus]);

  // When the form fields are driven by a running proxy, reflect its bound
  // address so the inputs match reality after a remount.
  useEffect(() => {
    if (status?.running && status.listen) {
      const [addr, p] = status.listen.split(/:(?=[^:]*$)/);
      if (addr) setListen(addr);
      const pn = Number(p);
      if (Number.isFinite(pn)) setPort(pn);
    }
  }, [status?.running, status?.listen]);

  const num = (v: string, fallback: number) => {
    const n = Number(v);
    return Number.isFinite(n) && n >= 0 && n <= 65535 ? Math.floor(n) : fallback;
  };

  const toggle = async () => {
    setBusy(true);
    try {
      if (running) {
        const s = await stop();
        setStatus(s);
        push({ tone: "info", title: `${title} stopped`, description: "The relay is no longer accepting connections." });
      } else {
        if (!listen.trim()) {
          push({ tone: "warn", title: "Missing listen address", description: "Provide an address to bind the relay to." });
          return;
        }
        if (authEnabled && (!username.trim() || !password)) {
          push({ tone: "warn", title: "Credentials required", description: "Authentication is enabled — set a username and password." });
          return;
        }
        const s = await start({ listen: listen.trim(), port, authEnabled, username: username.trim(), password });
        setStatus(s);
        push({ tone: "success", title: `${title} started`, description: `Listening on ${s.listen || `${listen}:${port}`}.` });
      }
    } catch (e) {
      push({ tone: "error", title: "Request failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title={title} subtitle={subtitle} />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-5xl grid-cols-1 gap-3 lg:grid-cols-2">
          <Panel>
            <PanelHeader title="Listener" icon={<Icon />} />
            <div className="grid gap-3 p-4">
              <div className="grid grid-cols-[1fr_120px] gap-3">
                <Field label="Listen address">
                  <Input value={listen} onChange={(e) => setListen(e.target.value)} disabled={running} className="font-mono" placeholder="127.0.0.1" />
                </Field>
                <Field label="Port">
                  <Input type="number" value={port} onChange={(e) => setPort(num(e.target.value, defaultPort))} disabled={running} className="font-mono" />
                </Field>
              </div>
              <ToggleRow label="Require authentication" hint="Username / password for incoming clients.">
                <Switch checked={authEnabled} onCheckedChange={setAuthEnabled} disabled={running} />
              </ToggleRow>
              {authEnabled && (
                <div className="grid grid-cols-2 gap-3">
                  <Field label="Username">
                    <Input value={username} onChange={(e) => setUsername(e.target.value)} disabled={running} className="font-mono" autoComplete="off" />
                  </Field>
                  <Field label="Password">
                    <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} disabled={running} className="font-mono" autoComplete="new-password" />
                  </Field>
                </div>
              )}
              <Button onClick={toggle} disabled={busy} variant={running ? "destructive" : "default"} className="mt-1">
                {running ? <><Square className="h-3.5 w-3.5" /> Stop</> : <><Play className="h-3.5 w-3.5" /> Start</>}
              </Button>
            </div>
          </Panel>

          <Panel>
            <PanelHeader
              title="Status"
              icon={<Plug />}
              actions={
                <span className={running ? "flex items-center gap-1.5 text-2xs font-medium text-online" : "flex items-center gap-1.5 text-2xs font-medium text-muted-foreground"}>
                  <span className={running ? "h-1.5 w-1.5 rounded-full bg-online" : "h-1.5 w-1.5 rounded-full bg-muted-foreground"} />
                  {running ? "Running" : "Stopped"}
                </span>
              }
            />
            <div className="grid gap-3 p-4">
              <div className="rounded-md border border-border bg-muted/20 px-2.5 py-2 font-mono text-xs text-foreground">
                <Link2 className="mr-1.5 inline h-3.5 w-3.5 text-muted-foreground" />
                {running ? status?.listen || `${listen}:${port}` : "—"}
              </div>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                <StatTile icon={Users} label="Connections" value={status?.connections ?? 0} accent={running ? "online" : "default"} />
                <StatTile icon={ArrowDown} label="Bytes in" value={humanBytes(status?.bytes_in ?? 0)} />
                <StatTile icon={ArrowUp} label="Bytes out" value={humanBytes(status?.bytes_out ?? 0)} />
              </div>
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
