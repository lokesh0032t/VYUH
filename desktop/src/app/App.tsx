import { useUiStore } from "@/stores/ui";
import { usePoller } from "@/hooks/usePoller";
import { useHotkeys } from "@/hooks/useHotkeys";
import { TooltipProvider } from "@/components/ui/tooltip";
import { AppShell } from "@/components/layout/AppShell";
import { Toaster } from "@/components/common/Toaster";
import { Overview } from "@/pages/Overview";
import { Agents } from "@/pages/Agents";
import { Tunnels } from "@/pages/Tunnels";
import { Routes } from "@/pages/Routes";
import { TopologyPage } from "@/pages/Topology";
import { Monitor } from "@/pages/Monitor";
import { Logs } from "@/pages/Logs";
import { Diagnostics } from "@/pages/Diagnostics";
import { GeneratePki } from "@/pages/GeneratePki";
import { GenerateAgent } from "@/pages/GenerateAgent";
import { Socks5Proxy } from "@/pages/Socks5Proxy";
import { HttpProxy } from "@/pages/HttpProxy";
import { ReverseListener } from "@/pages/ReverseListener";
import { AgentChain } from "@/pages/AgentChain";
import { Configuration } from "@/pages/Configuration";
import { Settings } from "@/pages/Settings";
import { Help } from "@/pages/Help";
import type { ScreenId } from "@/types";

const SCREENS: Record<ScreenId, () => JSX.Element> = {
  overview: Overview,
  agents: Agents,
  tunnels: Tunnels,
  routes: Routes,
  topology: TopologyPage,
  monitor: Monitor,
  logs: Logs,
  diagnostics: Diagnostics,
  generate_pki: GeneratePki,
  generate_agent: GenerateAgent,
  socks5: Socks5Proxy,
  http_proxy: HttpProxy,
  reverse_listener: ReverseListener,
  agent_chain: AgentChain,
  configuration: Configuration,
  settings: Settings,
  help: Help,
};

export function App() {
  usePoller();
  useHotkeys();
  const screen = useUiStore((s) => s.screen);
  const Screen = SCREENS[screen];
  return (
    <TooltipProvider delayDuration={200}>
      <AppShell>
        <Screen />
      </AppShell>
      <Toaster />
    </TooltipProvider>
  );
}
