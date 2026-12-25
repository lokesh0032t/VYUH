import { create } from "zustand";
import type { ScreenId } from "@/types";

type Theme = "dark" | "light";

function initialTheme(): Theme {
  // Deep-link override (e.g. ?theme=light) takes precedence and is persisted,
  // so a shared/bookmarked link opens in the intended theme. Dark stays the
  // default when nothing is specified.
  if (typeof location !== "undefined") {
    const q = new URLSearchParams(location.search).get("theme");
    if (q === "light" || q === "dark") {
      if (typeof localStorage !== "undefined") localStorage.setItem("vyuh-theme", q);
      return q;
    }
  }
  if (typeof localStorage !== "undefined") {
    const t = localStorage.getItem("vyuh-theme");
    if (t === "light" || t === "dark") return t;
  }
  return "dark";
}

type Density = "comfortable" | "compact";

function initialDensity(): Density {
  if (typeof localStorage !== "undefined") {
    const d = localStorage.getItem("vyuh-density");
    if (d === "compact" || d === "comfortable") return d;
  }
  return "comfortable";
}

function applyDensity(d: Density) {
  if (typeof document !== "undefined") {
    document.documentElement.classList.toggle("density-compact", d === "compact");
  }
}

function applyTheme(t: Theme) {
  if (typeof document !== "undefined") {
    document.documentElement.classList.toggle("dark", t === "dark");
  }
}

interface UiState {
  screen: ScreenId;
  theme: Theme;
  sidebarCollapsed: boolean;
  selectedAgentId: string | null;
  globalSearch: string;
  commandOpen: boolean;
  density: "comfortable" | "compact";
  setScreen: (s: ScreenId) => void;
  setTheme: (t: Theme) => void;
  toggleTheme: () => void;
  toggleSidebar: () => void;
  selectAgent: (id: string | null) => void;
  setGlobalSearch: (q: string) => void;
  setCommandOpen: (b: boolean) => void;
  setDensity: (d: "comfortable" | "compact") => void;
}

export const useUiStore = create<UiState>((set, get) => {
  const theme = initialTheme();
  applyTheme(theme);
  const density = initialDensity();
  applyDensity(density);
  const hash = typeof location !== "undefined" ? location.hash.replace("#", "") : "";
  const valid = ["overview","agents","tunnels","routes","topology","generate_pki","generate_agent","socks5","http_proxy","reverse_listener","agent_chain","monitor","logs","diagnostics","configuration","settings","help"];
  const initialScreen = (valid.includes(hash) ? hash : "overview") as ScreenId;
  return {
    screen: initialScreen,
    theme,
    sidebarCollapsed: false,
    selectedAgentId: null,
    globalSearch: "",
    commandOpen: false,
    density,
    setScreen: (screen) => { if (typeof location !== "undefined") location.hash = screen; set({ screen }); },
    setTheme: (t) => {
      applyTheme(t);
      if (typeof localStorage !== "undefined") localStorage.setItem("vyuh-theme", t);
      set({ theme: t });
    },
    toggleTheme: () => get().setTheme(get().theme === "dark" ? "light" : "dark"),
    toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
    selectAgent: (selectedAgentId) => set({ selectedAgentId }),
    setGlobalSearch: (globalSearch) => set({ globalSearch }),
    setCommandOpen: (commandOpen) => set({ commandOpen }),
    setDensity: (density) => {
      applyDensity(density);
      if (typeof localStorage !== "undefined") localStorage.setItem("vyuh-density", density);
      set({ density });
    },
  };
});
