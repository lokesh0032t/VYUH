import { cn } from "@/lib/utils";

export function Meter({ value, max = 100, tone = "online", className }: { value: number; max?: number; tone?: "online" | "info" | "warn" | "offline"; className?: string }) {
  const pct = Math.max(0, Math.min(100, (value / max) * 100));
  const bar = tone === "online" ? "bg-online" : tone === "info" ? "bg-info" : tone === "warn" ? "bg-warn" : "bg-offline";
  return (
    <div className={cn("h-1.5 w-full overflow-hidden rounded-full bg-muted", className)}>
      <div className={cn("h-full rounded-full transition-all", bar)} style={{ width: `${pct}%` }} />
    </div>
  );
}
