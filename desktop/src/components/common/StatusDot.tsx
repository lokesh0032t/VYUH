import { cn } from "@/lib/utils";

type Status = "online" | "offline" | "stale" | "warn" | "neutral" | "info";
const map: Record<Status, string> = {
  online: "bg-online",
  offline: "bg-offline",
  stale: "bg-warn",
  warn: "bg-warn",
  info: "bg-info",
  neutral: "bg-muted-foreground",
};

export function StatusDot({ status, pulse, className }: { status: Status; pulse?: boolean; className?: string }) {
  return (
    <span className={cn("relative inline-flex h-2 w-2 shrink-0", className)}>
      {pulse && status === "online" && (
        <span className={cn("absolute inline-flex h-full w-full rounded-full opacity-60 animate-ping", map[status])} />
      )}
      <span className={cn("relative inline-flex h-2 w-2 rounded-full", map[status])} />
    </span>
  );
}

export function StatusLabel({ status }: { status: "online" | "offline" | "stale" }) {
  const label = status === "online" ? "Online" : status === "stale" ? "Stale" : "Offline";
  return (
    <span className="inline-flex items-center gap-1.5">
      <StatusDot status={status} pulse={status === "online"} />
      <span className={cn("text-xs font-medium", status === "online" ? "text-online" : status === "stale" ? "text-warn" : "text-offline")}>{label}</span>
    </span>
  );
}
