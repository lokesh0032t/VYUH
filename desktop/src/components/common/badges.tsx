import { Badge } from "@/components/ui/badge";
import { StatusDot } from "./StatusDot";
import { Apple, Monitor, Server, Terminal } from "lucide-react";
import type { Route, Severity, TunnelState } from "@/types";

export function TunnelStateBadge({ state }: { state: TunnelState }) {
  const map: Record<TunnelState, { v: "online" | "warn" | "offline" | "outline"; label: string }> = {
    active: { v: "online", label: "Active" },
    opening: { v: "warn", label: "Opening" },
    requested: { v: "outline", label: "Requested" },
    degraded: { v: "warn", label: "Degraded" },
    closing: { v: "warn", label: "Closing" },
    closed: { v: "outline", label: "Closed" },
    failed: { v: "offline", label: "Failed" },
  };
  const m = map[state];
  return (
    <Badge variant={m.v}>
      <StatusDot status={m.v === "online" ? "online" : m.v === "offline" ? "offline" : m.v === "warn" ? "warn" : "neutral"} />
      {m.label}
    </Badge>
  );
}

export function RouteInstallBadge({ route }: { route: Route }) {
  if (route.install === "installed") {
    return (
      <Badge variant={route.reach === "verified" ? "online" : "info"}>
        <StatusDot status={route.reach === "verified" ? "online" : "info"} />
        {route.reach === "verified" ? "Verified" : "Installed"}
      </Badge>
    );
  }
  if (route.install === "failed") return <Badge variant="offline"><StatusDot status="offline" />Failed</Badge>;
  return <Badge variant="outline">Not installed</Badge>;
}

export function SeverityBadge({ severity }: { severity: Severity }) {
  const v = severity === "error" ? "offline" : severity === "warn" ? "warn" : "info";
  return (
    <Badge variant={v} className="uppercase">
      {severity}
    </Badge>
  );
}

export function OsIcon({ os, className }: { os: string; className?: string }) {
  const Icon = os === "windows" ? Monitor : os === "darwin" ? Apple : os === "controller" ? Server : Terminal;
  return <Icon className={className ?? "h-3.5 w-3.5"} />;
}
