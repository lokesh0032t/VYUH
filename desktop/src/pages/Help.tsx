import { BookOpen, Cable, ExternalLink, Network, Route as RouteIcon, ShieldCheck, Users } from "lucide-react";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { VyuhMark } from "@/components/common/VyuhLogo";

async function openExternal(url: string) {
  try {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener");
  }
}

const SECTIONS = [
  { icon: Users, title: "Agents", body: "Pivot agents connect to the controller over mutual TLS. Each reports its hostname, OS and interfaces. Status reflects live heartbeats — online, stale, or offline." },
  { icon: Cable, title: "Tunnels", body: "SOCKS5 tunnels proxy per-connection egress through an agent. TUN tunnels operate at L3 and route whole subnets. A tunnel is Active only once its data path is established." },
  { icon: RouteIcon, title: "Routes", body: "Operator-configured routes are reconciled against the OS routing table. Reachability is shown honestly: configured until verified." },
  { icon: Network, title: "Topology", body: "The graph shows operator → controller → agents → reachable networks. Tunnels are solid, routes dashed, offline links faded." },
];

export function Help() {
  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Help" subtitle="About VYUH and how the control plane works." />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto max-w-4xl space-y-3">
          <Panel>
            <div className="flex items-start gap-4 p-5">
              <VyuhMark className="h-12 w-12" />
              <div>
                <div className="flex items-baseline gap-3">
                  <h2 className="text-xl font-semibold tracking-[0.18em]">VYUH</h2>
                  <span className="text-sm text-online">यत्र मार्गः, तत्र व्यूहः।</span>
                </div>
                <p className="mt-0.5 text-sm text-muted-foreground">Where there is a path, there is a formation.</p>
                <p className="mt-2 max-w-2xl text-xs leading-relaxed text-muted-foreground">
                  VYUH is a network pivoting &amp; tunneling framework for authorized security testing — written in memory-safe Rust.
                  It provides an operator-controlled control plane for managing pivot agents, SOCKS5 and TUN tunnels, and OS routing,
                  with a focus on honest reachability reporting and auditable operation.
                </p>
                <div className="mt-3 flex flex-wrap items-center gap-2 text-2xs">
                  <span className="inline-flex items-center gap-1 rounded-md border border-online/30 bg-online/10 px-2 py-1 text-online"><ShieldCheck className="h-3 w-3" /> Mutual TLS</span>
                  <span className="rounded-md border border-border px-2 py-1 text-muted-foreground">Authorized use only</span>
                  <span className="rounded-md border border-border px-2 py-1 text-muted-foreground">v0.1.0</span>
                </div>
              </div>
            </div>
          </Panel>

          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            {SECTIONS.map((s) => (
              <Panel key={s.title} className="p-4">
                <div className="mb-1.5 flex items-center gap-2">
                  <s.icon className="h-4 w-4 text-primary" />
                  <span className="text-sm font-semibold">{s.title}</span>
                </div>
                <p className="text-xs leading-relaxed text-muted-foreground">{s.body}</p>
              </Panel>
            ))}
          </div>

          <Panel>
            <PanelHeader title="Documentation" icon={<BookOpen />} />
            <div className="divide-y divide-border px-4">
              {[
                ["Architecture", "docs/ARCHITECTURE.md"],
                ["Protocol", "docs/PROTOCOL.md"],
                ["Tunnels", "docs/TUNNELS.md"],
                ["Security model", "docs/SECURITY.md"],
              ].map(([label, path]) => (
                <button
                  key={path}
                  onClick={() => openExternal("https://github.com/")}
                  className="flex w-full items-center justify-between gap-2 py-2.5 text-left text-xs hover:text-primary"
                >
                  <span className="font-medium text-foreground">{label}</span>
                  <span className="flex items-center gap-1.5 font-mono text-2xs text-muted-foreground">{path} <ExternalLink className="h-3 w-3" /></span>
                </button>
              ))}
            </div>
          </Panel>

          <p className="px-1 pb-4 text-center text-2xs text-muted-foreground">
            VYUH is intended strictly for authorized security testing. It deliberately excludes stealth, persistence and evasion features.
          </p>
        </div>
      </div>
    </div>
  );
}
