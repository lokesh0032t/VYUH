import * as React from "react";
import { cn } from "@/lib/utils";

export function KeyValue({ label, children, mono = true, className }: { label: string; children: React.ReactNode; mono?: boolean; className?: string }) {
  return (
    <div className={cn("flex items-baseline justify-between gap-3 py-[3px] text-xs", className)}>
      <span className="shrink-0 text-muted-foreground">{label}</span>
      <span className={cn("truncate text-right text-foreground", mono && "font-mono tnum")}>{children}</span>
    </div>
  );
}
