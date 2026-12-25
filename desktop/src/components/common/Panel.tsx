import * as React from "react";
import { cn } from "@/lib/utils";

export function Panel({ className, children, ...props }: React.HTMLAttributes<HTMLDivElement>) {
  return (
    <div className={cn("flex flex-col overflow-hidden rounded-lg border border-border bg-card shadow-panel", className)} {...props}>
      {children}
    </div>
  );
}

export function PanelHeader({
  title,
  icon,
  actions,
  className,
}: {
  title: React.ReactNode;
  icon?: React.ReactNode;
  actions?: React.ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("flex h-10 shrink-0 items-center justify-between gap-2 border-b border-border px-3", className)}>
      <div className="flex items-center gap-2 min-w-0">
        {icon && <span className="text-muted-foreground [&_svg]:size-4">{icon}</span>}
        <span className="vyuh-section-title truncate">{title}</span>
      </div>
      {actions && <div className="flex items-center gap-1.5">{actions}</div>}
    </div>
  );
}
