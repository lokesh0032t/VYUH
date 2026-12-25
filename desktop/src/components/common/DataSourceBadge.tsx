import { FlaskConical, Radio } from "lucide-react";
import { cn } from "@/lib/utils";
import type { DataSource } from "@/types";

/** Always-visible provenance badge: demo data is never shown as live. */
export function DataSourceBadge({ source, className }: { source: DataSource; className?: string }) {
  if (source === "live") {
    return (
      <span className={cn("inline-flex items-center gap-1.5 rounded-md border border-online/30 bg-online/10 px-2 py-1 text-2xs font-semibold uppercase tracking-wider text-online", className)}>
        <Radio className="h-3 w-3" /> Live backend
      </span>
    );
  }
  return (
    <span className={cn("inline-flex items-center gap-1.5 rounded-md border border-warn/30 bg-warn/10 px-2 py-1 text-2xs font-semibold uppercase tracking-wider text-warn", className)}>
      <FlaskConical className="h-3 w-3" /> Demo data
    </span>
  );
}
