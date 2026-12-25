import { Bell, Keyboard, Palette, Radio, ScrollText } from "lucide-react";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/ui";
import { useDataStore } from "@/stores/data";
import { useSettingsStore } from "@/stores/settings";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { ToggleRow } from "@/components/common/Field";
import { Switch } from "@/components/ui/switch";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { DataSourceBadge } from "@/components/common/DataSourceBadge";
import { ConnectController } from "@/components/settings/ConnectController";

const SHORTCUTS: [string, string][] = [
  ["1 – 7", "Jump to Overview … Logs"],
  ["⌘ / Ctrl + K", "Command palette"],
  ["/", "Focus search"],
  ["J / K", "Move selection in tables"],
  ["T", "New tunnel"],
  ["R", "Refresh data"],
  ["?", "Open help"],
];

export function Settings() {
  const { theme, setTheme, density, setDensity } = useUiStore();
  const { source, setSource } = useDataStore();
  const { notifications, logging, patch } = useSettingsStore();

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Settings" subtitle="Application appearance, data source, notifications and shortcuts." />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-5xl grid-cols-1 gap-3 lg:grid-cols-2">
          <Panel>
            <PanelHeader title="Appearance" icon={<Palette />} />
            <div className="px-4">
              <div className="flex items-center justify-between gap-4 py-2.5">
                <div>
                  <div className="text-xs font-medium">Theme</div>
                  <div className="text-2xs text-muted-foreground">Dark graphite is the default.</div>
                </div>
                <div className="flex items-center gap-0.5 rounded-md border border-border bg-muted/40 p-0.5">
                  {(["dark", "light"] as const).map((t) => (
                    <button key={t} onClick={() => setTheme(t)} className={cn("rounded px-3 py-1 text-xs font-medium capitalize transition-colors", theme === t ? "bg-card text-foreground shadow-sm" : "text-muted-foreground hover:text-foreground")}>
                      {t}
                    </button>
                  ))}
                </div>
              </div>
              <div className="flex items-center justify-between gap-4 border-t border-border py-2.5">
                <div>
                  <div className="text-xs font-medium">Density</div>
                  <div className="text-2xs text-muted-foreground">Row height for tables and lists.</div>
                </div>
                <Select value={density} onValueChange={(v) => setDensity(v as "comfortable" | "compact")}>
                  <SelectTrigger className="w-36"><SelectValue /></SelectTrigger>
                  <SelectContent>
                    <SelectItem value="comfortable">Comfortable</SelectItem>
                    <SelectItem value="compact">Compact</SelectItem>
                  </SelectContent>
                </Select>
              </div>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Data source" icon={<Radio />} actions={<DataSourceBadge source={source} />} />
            <div className="px-4">
              <ToggleRow label="Use live controller backend" hint="When off, the UI shows clearly-labeled demonstration data. Live mode requires a controller attached to this build.">
                <Switch checked={source === "live"} onCheckedChange={(v) => setSource(v ? "live" : "demo")} />
              </ToggleRow>
              <div className="rounded-md border border-border bg-muted/20 px-2.5 py-2 text-2xs text-muted-foreground">
                Host CPU / memory / network metrics are read from the operator host and are real in both modes.
              </div>
            </div>
          </Panel>

          <ConnectController />

          <Panel>
            <PanelHeader title="Notifications" icon={<Bell />} />
            <div className="divide-y divide-border px-4">
              <ToggleRow label="Agent disconnects" hint="Notify when an agent goes offline."><Switch checked={notifications.agentDisconnects} onCheckedChange={(v) => patch("notifications", { agentDisconnects: v })} /></ToggleRow>
              <ToggleRow label="Tunnel errors" hint="Notify on tunnel degraded/failed states."><Switch checked={notifications.tunnelErrors} onCheckedChange={(v) => patch("notifications", { tunnelErrors: v })} /></ToggleRow>
              <ToggleRow label="Route conflicts"><Switch checked={notifications.routeConflicts} onCheckedChange={(v) => patch("notifications", { routeConflicts: v })} /></ToggleRow>
              <ToggleRow label="Info events" hint="Can be noisy."><Switch checked={notifications.infoEvents} onCheckedChange={(v) => patch("notifications", { infoEvents: v })} /></ToggleRow>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Logging" icon={<ScrollText />} />
            <div className="px-4">
              <div className="flex items-center justify-between gap-4 py-2.5">
                <div>
                  <div className="text-xs font-medium">Log level</div>
                  <div className="text-2xs text-muted-foreground">Verbosity of the controller event log.</div>
                </div>
                <Select value={logging.level} onValueChange={(v) => patch("logging", { level: v as typeof logging.level })}>
                  <SelectTrigger className="w-32"><SelectValue /></SelectTrigger>
                  <SelectContent>
                    <SelectItem value="error">Error</SelectItem>
                    <SelectItem value="warn">Warn</SelectItem>
                    <SelectItem value="info">Info</SelectItem>
                    <SelectItem value="debug">Debug</SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <ToggleRow label="Redact sensitive fields" hint="Mask addresses and identifiers in exported logs."><Switch checked={logging.redact} onCheckedChange={(v) => patch("logging", { redact: v })} /></ToggleRow>
            </div>
          </Panel>

          <Panel className="lg:col-span-2">
            <PanelHeader title="Keyboard shortcuts" icon={<Keyboard />} />
            <div className="grid grid-cols-1 gap-x-8 gap-y-1 p-4 sm:grid-cols-2">
              {SHORTCUTS.map(([k, d]) => (
                <div key={k} className="flex items-center justify-between gap-3 py-1 text-xs">
                  <span className="text-muted-foreground">{d}</span>
                  <kbd className="rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-2xs text-foreground">{k}</kbd>
                </div>
              ))}
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
