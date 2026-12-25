import { useEffect } from "react";
import { useUiStore } from "@/stores/ui";
import { useDataStore } from "@/stores/data";
import type { ScreenId } from "@/types";

const NUM: Record<string, ScreenId> = {
  "1": "overview",
  "2": "agents",
  "3": "tunnels",
  "4": "routes",
  "5": "topology",
  "6": "monitor",
  "7": "logs",
};

export function useHotkeys() {
  const setScreen = useUiStore((s) => s.setScreen);
  const refreshFast = useDataStore((s) => s.refreshFast);
  const refreshSlow = useDataStore((s) => s.refreshSlow);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || (e.target as HTMLElement)?.isContentEditable) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (NUM[e.key]) {
        setScreen(NUM[e.key]);
      } else if (e.key === "r") {
        refreshSlow();
        refreshFast();
      } else if (e.key === "?") {
        setScreen("help");
      } else if (e.key === "/") {
        const el = document.querySelector<HTMLInputElement>('input[placeholder^="Search"], input[placeholder^="Find"]');
        if (el) {
          e.preventDefault();
          el.focus();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [setScreen, refreshFast, refreshSlow]);
}
