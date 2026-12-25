import {
  Activity,
  ArrowLeftRight,
  Cable,
  FileText,
  Globe,
  HelpCircle,
  LayoutDashboard,
  Link,
  Network,
  Route as RouteIcon,
  Settings,
  Shield,
  SlidersHorizontal,
  Stethoscope,
  UserPlus,
  Users,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/ui";
import type { ScreenId } from "@/types";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { SystemStatusPanel } from "./SystemStatusPanel";

interface NavItem {
  id: ScreenId;
  label: string;
  icon: LucideIcon;
  group: "operations" | "tooling" | "observability" | "system";
}

const NAV: NavItem[] = [
  { id: "overview", label: "Overview", icon: LayoutDashboard, group: "operations" },
  { id: "agents", label: "Agents", icon: Users, group: "operations" },
  { id: "tunnels", label: "Tunnels", icon: Cable, group: "operations" },
  { id: "routes", label: "Routes", icon: RouteIcon, group: "operations" },
  { id: "topology", label: "Topology", icon: Network, group: "operations" },
  { id: "generate_pki", label: "Generate PKI", icon: Shield, group: "tooling" },
  { id: "generate_agent", label: "Generate Agent", icon: UserPlus, group: "tooling" },
  { id: "socks5", label: "SOCKS5 Proxy", icon: Globe, group: "tooling" },
  { id: "http_proxy", label: "HTTP Proxy", icon: Network, group: "tooling" },
  { id: "reverse_listener", label: "Reverse Listener", icon: ArrowLeftRight, group: "tooling" },
  { id: "agent_chain", label: "Agent Chain", icon: Link, group: "tooling" },
  { id: "monitor", label: "Monitor", icon: Activity, group: "observability" },
  { id: "logs", label: "Logs", icon: FileText, group: "observability" },
  { id: "diagnostics", label: "Diagnostics", icon: Stethoscope, group: "observability" },
  { id: "configuration", label: "Configuration", icon: SlidersHorizontal, group: "system" },
  { id: "settings", label: "Settings", icon: Settings, group: "system" },
  { id: "help", label: "Help", icon: HelpCircle, group: "system" },
];

const GROUP_LABEL: Record<NavItem["group"], string> = {
  operations: "Operations",
  tooling: "Tooling",
  observability: "Observability",
  system: "System",
};

export function Sidebar() {
  const { screen, setScreen, sidebarCollapsed } = useUiStore();
  const collapsed = sidebarCollapsed;

  let lastGroup: NavItem["group"] | null = null;

  return (
    <aside
      className={cn(
        "flex h-full shrink-0 flex-col border-r border-border bg-panel transition-[width] duration-200",
        collapsed ? "w-[60px]" : "w-[216px]"
      )}
    >
      <nav className="flex-1 overflow-y-auto px-2 py-3">
        {!collapsed && <div className="px-2 pb-2 vyuh-section-title">Main menu</div>}
        <ul className="space-y-0.5">
          {NAV.map((item) => {
            const showGroup = !collapsed && item.group !== lastGroup && item.group !== "operations";
            lastGroup = item.group;
            const active = screen === item.id;
            const btn = (
              <button
                onClick={() => setScreen(item.id)}
                className={cn(
                  "group relative flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-sm transition-colors",
                  collapsed && "justify-center px-0",
                  active ? "bg-accent text-foreground" : "text-muted-foreground hover:bg-accent/50 hover:text-foreground"
                )}
              >
                {active && <span className="absolute left-0 top-1/2 h-5 w-[3px] -translate-y-1/2 rounded-r bg-primary" />}
                <item.icon className={cn("h-[18px] w-[18px] shrink-0", active && "text-primary")} />
                {!collapsed && <span className="truncate font-medium">{item.label}</span>}
              </button>
            );
            return (
              <li key={item.id}>
                {showGroup && <div className="px-2 pb-1 pt-3 vyuh-section-title">{GROUP_LABEL[item.group]}</div>}
                {collapsed ? (
                  <Tooltip delayDuration={0}>
                    <TooltipTrigger asChild>{btn}</TooltipTrigger>
                    <TooltipContent side="right">{item.label}</TooltipContent>
                  </Tooltip>
                ) : (
                  btn
                )}
              </li>
            );
          })}
        </ul>
      </nav>

      <SystemStatusPanel collapsed={collapsed} />
    </aside>
  );
}
