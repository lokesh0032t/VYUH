import { useEffect, useState } from "react";
import { Bell, Cable, Minus, Moon, PanelLeft, Square, Sun, Users, X } from "lucide-react";
import { useUiStore } from "@/stores/ui";
import { useDataStore } from "@/stores/data";
import { isTauri } from "@/services/api";
import { VyuhMark } from "@/components/common/VyuhLogo";
import { StatusDot } from "@/components/common/StatusDot";
import { DataSourceBadge } from "@/components/common/DataSourceBadge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { SeverityBadge } from "@/components/common/badges";
import { relativeAgo } from "@/lib/format";
import type { DataSource } from "@/types";

function Clock() {
  const [now, setNow] = useState(new Date());
  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(t);
  }, []);
  return <span className="tnum text-sm font-medium text-foreground">{now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false })}</span>;
}

function HeaderStat({ icon: Icon, label, value }: { icon: typeof Users; label: string; value: string }) {
  return (
    <div className="flex items-center gap-1.5">
      <Icon className="h-3.5 w-3.5 text-muted-foreground" />
      <span className="text-2xs uppercase tracking-wider text-muted-foreground">{label}</span>
      <span className="tnum text-sm font-semibold text-foreground">{value}</span>
    </div>
  );
}

async function winAction(action: "minimize" | "toggleMaximize" | "close") {
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const w = getCurrentWindow();
    if (action === "minimize") await w.minimize();
    else if (action === "toggleMaximize") await w.toggleMaximize();
    else await w.close();
  } catch {
    /* no-op outside Tauri */
  }
}

export function Header() {
  const { toggleTheme, theme, toggleSidebar } = useUiStore();
  const cluster = useDataStore((s) => s.cluster);
  const events = useDataStore((s) => s.events);
  const setSource = useDataStore((s) => s.setSource);
  const source = useDataStore((s) => s.source);

  const alerts = events.filter((e) => e.severity !== "info").slice(0, 6);

  const toggleSource = () => setSource((source === "demo" ? "live" : "demo") as DataSource);

  return (
    <header className="flex h-14 shrink-0 items-center gap-4 border-b border-border bg-panel px-4">
      {/* Brand */}
      <div className="flex items-center gap-3">
        <Button variant="ghost" size="icon-sm" onClick={toggleSidebar} className="text-muted-foreground">
          <PanelLeft className="h-4 w-4" />
        </Button>
        <VyuhMark />
        <div className="leading-tight">
          <div className="flex items-baseline gap-2">
            <span className="text-[15px] font-semibold tracking-[0.2em]">VYUH</span>
            <span className="hidden font-[system-ui] text-xs text-online/90 lg:inline">यत्र मार्गः, तत्र व्यूहः।</span>
          </div>
          <div className="hidden text-2xs text-muted-foreground xl:block">Network Pivoting &amp; Tunneling Framework</div>
        </div>
      </div>

      <div className="h-7 w-px bg-border" />

      {/* Controller status */}
      <div className="flex items-center gap-2">
        <StatusDot status={cluster?.controller_online ? "online" : "offline"} pulse={cluster?.controller_online} />
        <span className="text-2xs uppercase tracking-wider text-muted-foreground">Controller</span>
        <span className="tnum text-sm font-medium text-foreground">{cluster?.controller_addr ?? "—"}</span>
      </div>

      <div className="ml-auto flex items-center gap-4">
        <div className="hidden items-center gap-4 md:flex">
          <HeaderStat icon={Users} label="Agents" value={`${cluster?.agents_online ?? 0}/${cluster?.agents_total ?? 0}`} />
          <HeaderStat icon={Cable} label="Tunnels" value={String(cluster?.tunnels_active ?? 0)} />
        </div>

        <div className="h-7 w-px bg-border" />
        <Clock />

        {/* Data source toggle (honest provenance) */}
        <Tooltip>
          <TooltipTrigger asChild>
            <button onClick={toggleSource}>
              <DataSourceBadge source={source} />
            </button>
          </TooltipTrigger>
          <TooltipContent>Toggle demo / live backend source</TooltipContent>
        </Tooltip>

        {/* Notifications */}
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon-sm" className="relative text-muted-foreground">
              <Bell className="h-4 w-4" />
              {alerts.length > 0 && (
                <span className="absolute -right-0.5 -top-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-offline px-1 text-[9px] font-semibold text-white">
                  {alerts.length}
                </span>
              )}
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-80">
            <DropdownMenuLabel>Notifications</DropdownMenuLabel>
            <DropdownMenuSeparator />
            {alerts.length === 0 && <div className="px-2 py-3 text-center text-xs text-muted-foreground">No active alerts</div>}
            {alerts.map((e) => (
              <DropdownMenuItem key={e.id} className="flex-col items-start gap-1">
                <div className="flex w-full items-center justify-between">
                  <SeverityBadge severity={e.severity} />
                  <span className="text-2xs text-muted-foreground">{relativeAgo((Date.now() - e.at_ms) / 1000)}</span>
                </div>
                <span className="text-xs text-foreground">{e.message}</span>
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>

        <Button variant="ghost" size="icon-sm" onClick={toggleTheme} className="text-muted-foreground">
          {theme === "dark" ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
        </Button>

        {isTauri() && (
          <div className="flex items-center">
            <button onClick={() => winAction("minimize")} className="flex h-8 w-9 items-center justify-center text-muted-foreground hover:bg-accent">
              <Minus className="h-3.5 w-3.5" />
            </button>
            <button onClick={() => winAction("toggleMaximize")} className="flex h-8 w-9 items-center justify-center text-muted-foreground hover:bg-accent">
              <Square className="h-3 w-3" />
            </button>
            <button onClick={() => winAction("close")} className="flex h-8 w-9 items-center justify-center text-muted-foreground hover:bg-offline hover:text-white">
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}
      </div>
    </header>
  );
}
