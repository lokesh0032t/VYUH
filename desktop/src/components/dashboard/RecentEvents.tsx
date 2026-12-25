import { cn } from "@/lib/utils";
import type { EventItem } from "@/types";
import { clockFromMs } from "@/lib/format";

const dot: Record<EventItem["severity"], string> = {
  info: "bg-info",
  warn: "bg-warn",
  error: "bg-offline",
};

export function RecentEvents({ events, limit }: { events: EventItem[]; limit?: number }) {
  const rows = limit ? events.slice(0, limit) : events;
  return (
    <ul className="divide-y divide-border/60">
      {rows.map((e) => (
        <li key={e.id} className="flex items-start gap-2.5 px-3 py-2 text-xs">
          <span className="mt-1 flex items-center gap-2">
            <span className="font-mono tnum text-2xs text-muted-foreground">{clockFromMs(e.at_ms)}</span>
            <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", dot[e.severity])} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="text-foreground">{e.message}</span>
          </span>
          <span className="shrink-0 text-2xs uppercase tracking-wide text-muted-foreground/70">{e.component}</span>
        </li>
      ))}
    </ul>
  );
}
