// Persisted application settings (localStorage).
//
// These are the operator's local preferences and default values for this
// desktop app. They persist across restarts. Where a value seeds a real action
// (tunnel defaults → Create Tunnel dialog; controller/PKI → Connect card) it has
// genuine effect; the controller-side fields are stored defaults the operator
// reuses, not a live push to a running controller (connecting uses the Connect
// card). Nothing here fabricates backend state.

import { create } from "zustand";

export interface AppSettings {
  notifications: {
    agentDisconnects: boolean;
    tunnelErrors: boolean;
    routeConflicts: boolean;
    infoEvents: boolean;
  };
  logging: {
    level: "error" | "warn" | "info" | "debug";
    redact: boolean;
  };
  controller: {
    listen: string;
    maxAgents: number;
    heartbeatTimeout: number;
  };
  pki: {
    caCert: string;
    controllerCert: string;
    enforceBinding: boolean;
  };
  network: {
    tunName: string;
    mtu: number;
    tunPool: string;
  };
  tunnelDefaults: {
    socksBind: string;
    cidr: string;
    defaultKind: "socks5" | "tun";
  };
  routing: {
    autoRoute: boolean;
    autoReconnect: boolean;
    warnOverlap: boolean;
  };
}

export const DEFAULT_SETTINGS: AppSettings = {
  notifications: { agentDisconnects: true, tunnelErrors: true, routeConflicts: true, infoEvents: false },
  logging: { level: "info", redact: true },
  // Match the controller this app auto-starts: it binds 127.0.0.1:11601 and its
  // dev certificate is valid for localhost/127.0.0.1 (not 0.0.0.0), so these
  // defaults connect out of the box. The Connect card refines them from the
  // backend's real PKI paths.
  controller: { listen: "127.0.0.1:11601", maxAgents: 64, heartbeatTimeout: 30 },
  pki: { caCert: "~/.vyuh/ca.pem", controllerCert: "~/.vyuh/controller.pem", enforceBinding: true },
  network: { tunName: "vyuh-tun", mtu: 1500, tunPool: "10.20.0.0/16" },
  tunnelDefaults: { socksBind: "127.0.0.1:1080", cidr: "10.10.10.0/24", defaultKind: "socks5" },
  routing: { autoRoute: true, autoReconnect: true, warnOverlap: true },
};

const KEY = "vyuh-settings";

function load(): AppSettings {
  if (typeof localStorage === "undefined") return DEFAULT_SETTINGS;
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return DEFAULT_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<AppSettings>;
    // Deep-merge onto defaults so new keys appear for existing users.
    return {
      notifications: { ...DEFAULT_SETTINGS.notifications, ...parsed.notifications },
      logging: { ...DEFAULT_SETTINGS.logging, ...parsed.logging },
      controller: { ...DEFAULT_SETTINGS.controller, ...parsed.controller },
      pki: { ...DEFAULT_SETTINGS.pki, ...parsed.pki },
      network: { ...DEFAULT_SETTINGS.network, ...parsed.network },
      tunnelDefaults: { ...DEFAULT_SETTINGS.tunnelDefaults, ...parsed.tunnelDefaults },
      routing: { ...DEFAULT_SETTINGS.routing, ...parsed.routing },
    };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

function persist(s: AppSettings) {
  if (typeof localStorage !== "undefined") localStorage.setItem(KEY, JSON.stringify(s));
}

interface SettingsState extends AppSettings {
  /** Patch one section and persist. */
  patch: <K extends keyof AppSettings>(section: K, value: Partial<AppSettings[K]>) => void;
  reset: () => void;
}

export const useSettingsStore = create<SettingsState>((set, get) => ({
  ...load(),
  patch: (section, value) => {
    const current = get()[section] as AppSettings[typeof section];
    const nextSection = { ...current, ...value };
    set({ [section]: nextSection } as Pick<SettingsState, typeof section>);
    const { patch: _p, reset: _r, ...rest } = get();
    persist({ ...(rest as AppSettings), [section]: nextSection });
  },
  reset: () => {
    set({ ...DEFAULT_SETTINGS });
    persist(DEFAULT_SETTINGS);
  },
}));
