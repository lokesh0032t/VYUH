import * as React from "react";
import { cn } from "@/lib/utils";
import type { LucideIcon } from "lucide-react";

export function StatTile({
  icon: Icon,
  label,
  value,
  sub,
  accent = "default",
  className,
}: {
  icon?: LucideIcon;
  label: string;
  value: React.ReactNode;
  sub?: React.ReactNode;
  accent?: "default" | "online" | "offline" | "warn" | "info";
  className?: string;
}) {
  const accentText =
    accent === "online" ? "text-online" : accent === "offline" ? "text-offline" : accent === "warn" ? "text-warn" : accent === "info" ? "text-info" : "text-foreground";
  return (
    <div className={cn("flex items-center gap-3 rounded-lg border border-border bg-card px-3.5 py-3 shadow-panel", className)}>
      {Icon && (
        <div className={cn("flex h-9 w-9 items-center justify-center rounded-md border border-border bg-muted/40", accentText)}>
          <Icon className="h-4 w-4" />
        </div>
      )}
      <div className="min-w-0">
        <div className="vyuh-section-title">{label}</div>
        <div className={cn("text-lg font-semibold leading-tight tnum", accentText)}>{value}</div>
        {sub && <div className="text-2xs text-muted-foreground">{sub}</div>}
      </div>
    </div>
  );
}
