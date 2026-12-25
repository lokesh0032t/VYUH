import { AlertCircle, CheckCircle2, Info, TriangleAlert, X } from "lucide-react";
import { cn } from "@/lib/utils";
import { useToast } from "@/stores/toast";

const icon = { success: CheckCircle2, info: Info, warn: TriangleAlert, error: AlertCircle };
const tone = {
  success: "border-online/40 text-online",
  info: "border-info/40 text-info",
  warn: "border-warn/40 text-warn",
  error: "border-offline/40 text-offline",
};

export function Toaster() {
  const { toasts, dismiss } = useToast();
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-[100] flex w-80 flex-col gap-2">
      {toasts.map((t) => {
        const Icon = icon[t.tone];
        return (
          <div key={t.id} className={cn("pointer-events-auto flex items-start gap-2.5 rounded-lg border bg-card px-3 py-2.5 shadow-pop animate-slide-in-right", tone[t.tone])}>
            <Icon className="mt-0.5 h-4 w-4 shrink-0" />
            <div className="min-w-0 flex-1">
              <div className="text-xs font-medium text-foreground">{t.title}</div>
              {t.description && <div className="mt-0.5 text-2xs text-muted-foreground">{t.description}</div>}
            </div>
            <button onClick={() => dismiss(t.id)} className="text-muted-foreground hover:text-foreground"><X className="h-3.5 w-3.5" /></button>
          </div>
        );
      })}
    </div>
  );
}
