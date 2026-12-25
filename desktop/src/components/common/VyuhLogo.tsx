import { cn } from "@/lib/utils";

/**
 * The VYUH mark — a faceted green "V" / mountain formation, matching the
 * reference. Solid brand green, no badge box; a subtle fold gives it depth.
 */
export function VyuhMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 48 48" className={cn("h-7 w-7", className)} aria-hidden="true">
      <g strokeLinejoin="round">
        {/* left face — muted brand green (--primary), matching the reference */}
        <path d="M6 13 L16 13 L24 29 L24 40 Z" fill="hsl(var(--primary))" />
        {/* right face — same green, folded (slightly darker) */}
        <path d="M42 13 L32 13 L24 29 L24 40 Z" fill="hsl(var(--primary))" />
        <path d="M42 13 L32 13 L24 29 L24 40 Z" fill="#000" opacity="0.2" />
        {/* inner ridge — a second peak to echo the mountain formation */}
        <path d="M16 13 L24 13 L24 25 Z" fill="hsl(var(--primary))" opacity="0.6" />
        <path d="M32 13 L24 13 L24 25 Z" fill="#000" opacity="0.12" />
      </g>
    </svg>
  );
}

export function VyuhWordmark({ compact = false }: { compact?: boolean }) {
  return (
    <div className="flex items-center gap-2.5">
      <VyuhMark />
      {!compact && (
        <div className="leading-none">
          <div className="text-[15px] font-semibold tracking-[0.22em] text-foreground">VYUH</div>
        </div>
      )}
    </div>
  );
}
