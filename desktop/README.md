# VYUH Desktop GUI

A professional desktop control-plane GUI for **VYUH** — the Rust network
pivoting & tunneling framework for authorized security testing.

> यत्र मार्गः, तत्र व्यूहः। — *Where there is a path, there is a formation.*

Built with **Tauri 2 · React 18 · TypeScript · Tailwind CSS · shadcn-style
components · React Flow · Recharts · Zustand · Lucide**.

![Overview](screenshots/desktop-overview.png)

---

## What this is

This is a real Tauri desktop application (not a web page, not a TUI). It renders
a native window and talks to a Rust backend through Tauri commands. The backend
reuses the real VYUH domain types (`vyuh-core`, `vyuh-monitoring`) so the data
contract is identical to the live controller.

### Screens

| Screen | Purpose |
| --- | --- |
| **Overview** | Topology, selected-agent detail, agent/tunnel tables, recent events, KPIs |
| **Agents** | Inventory master-detail, OS/status filters, interfaces, sessions, terminate (confirmed) |
| **Tunnels** | SOCKS5 + TUN inventory, endpoints, live traffic, create dialog, lifecycle controls |
| **Routes** | Routing table reconciled against the OS, install/reachability state, conflicts |
| **Topology** | Full React Flow graph: operator → controller → agents → networks, inspector, filters |
| **Monitor** | Recharts: host CPU/MEM, aggregate throughput, per-tunnel traffic, time ranges |
| **Logs** | Severity-filtered, searchable, expandable event log with export |
| **Diagnostics** | Grouped health checks (controller, agents, tunnels, routing, network) |
| **Configuration** | Controller, PKI/TLS, network/TUN, tunnel defaults, routing preferences |
| **Settings** | Theme (dark default / light), density, controller connection, notifications, shortcuts |
| **Help** | About, concepts, documentation links |

## Architecture

```
desktop/
├── src/                      # React frontend
│   ├── app/                  # App root + screen router
│   ├── components/
│   │   ├── ui/               # shadcn-style primitives (button, card, table, dialog, …)
│   │   ├── layout/           # Header, Sidebar, SystemStatusPanel, AppShell
│   │   ├── common/           # StatusDot, Sparkline, StatTile, badges, Panel, …
│   │   ├── dashboard/        # AgentsTable, TunnelsTable, AgentDetailPanel, RecentEvents
│   │   ├── topology/         # React Flow NetworkGraph + custom nodes
│   │   └── dialogs/          # ConfirmDialog, CreateTunnelDialog
│   ├── pages/                # One file per screen
│   ├── services/             # api.ts (Tauri invoke or browser mock), mock.ts
│   ├── stores/               # Zustand: ui, data, toast
│   ├── hooks/                # usePoller, useHotkeys
│   ├── types/                # TS mirror of the Rust DTO contract
│   └── styles/               # globals.css (design tokens)
└── src-tauri/                # Rust backend
    ├── src/
    │   ├── dto.rs            # serde DTOs (the frontend contract)
    │   ├── commands.rs       # Tauri commands + rolling metric history
    │   ├── live.rs           # embedded controller + auto-start (live feature)
    │   ├── tooling.rs        # PKI / agent build / proxies (live feature)
    │   └── sysmon.rs         # REAL host metrics from /proc
    └── Cargo.toml            # path-deps on ../../crates/*
```

The **service layer** (`src/services/api.ts`) is the single boundary between UI
and backend: it calls the Rust commands over Tauri IPC. There is **no demo/mock
mode**. Under plain Vite (browser preview with no Tauri runtime) reads return
empty "not connected" values so the shell is navigable, and actions throw.

## Data honesty

- The app serves **only real data** — there is no demo mode, no demo/live
  toggle and no demo banner. When no controller is connected the UI shows a
  "not connected" state, never fabricated inventory.
- Host **CPU / memory / network** metrics are read from `/proc` (they describe
  the operator host).
- Lifecycle and tooling actions (create/close tunnel, terminate agent, generate
  PKI, build agent, start proxy) all hit the real backend; on failure they
  surface the backend error rather than faking success.

## Running

```bash
cd desktop
npm install

# Web preview (browser): UI shell only, shows "not connected" (no backend)
npm run dev            # http://localhost:5173

# Native desktop app (requires Rust + Tauri system deps)
npm run tauri dev      # dev build, loads the Vite dev server
npm run tauri build    # release bundle (deb / AppImage)
```

Linux system dependencies for the Tauri build:
`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`.

## Controller (auto-started)

The app embeds a real `vyuh_controller::Controller` (the `live` feature, on by
default). **On launch it auto-starts the controller** using a dev PKI kept in
`~/.vyuh` (generated on first run), so you never need to run `vyuh controller`
separately; it is stopped cleanly when the app closes. To attach an existing
controller instead, use **Settings → Connect controller** or set
`VYUH_CONTROLLER_LISTEN` / `VYUH_CA` / `VYUH_CERT` / `VYUH_KEY`. Set
`VYUH_NO_AUTOSTART=1` to disable auto-start.

Verified end-to-end — a real `vyuh agent` registers over mutual TLS and appears
in the UI. Full detail in `BACKEND_INTEGRATION.md`.

Wired to the controller: tunnel create (SOCKS5 / TUN), close tunnel, terminate
agent, reverse listeners, agent chaining, plus operator tooling — generate PKI,
generate agent config, **build a standalone agent executable** (certs baked in,
Linux or Windows), and standalone SOCKS5 / HTTP proxies.

## Distributable

`npm run tauri build` produces installers for the host platform.

The bundle is configured for all three desktop platforms
(`tauri.conf.json` → `bundle.targets`: `deb`, `appimage`, `nsis`, `dmg`) with
proper multi-resolution icons (`icon.ico`, `icon.icns`). Tauri only emits the
targets that match the OS it runs on, so you build each platform's installer on
that platform (or in CI):

| Platform | Command | Output | Prerequisites |
|----------|---------|--------|---------------|
| Linux    | `npm run tauri build` | `.deb` + `.AppImage` | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev` |
| Windows  | `npm run tauri build` | `.exe` NSIS installer | MSVC build tools + WebView2 (ships with Win 10/11) |
| macOS    | `npm run tauri build` | `.app` + `.dmg` | Xcode command-line tools; add `--target universal-apple-darwin` for universal |

Cross-compiling from Linux to Windows/macOS is **not** supported by Tauri's
bundler (NSIS/DMG need their native host), so use a matching runner. A minimal
GitHub Actions matrix (`macos-latest`, `ubuntu-22.04`, `windows-latest`) running
`tauri build` on each produces all three — see Tauri's `tauri-action`. Only the
Linux `.deb` is built/verified in this environment; the Windows/macOS configs
are in place and ready but unbuilt here (no cross-toolchain), stated honestly.

> Note on platforms: the embedded controller is the default build and pulls in
> the networking crates (`vyuh-controller` → routing/netlink, TUN), which target
> Linux — so the functional app is a Linux build and the `.deb` is the verified
> deliverable. Within it the TUN tunnel path is additionally
> `#[cfg(target_os = "linux")]`-gated (SOCKS5 is not). `--no-default-features`
> builds a minimal UI-only shell that compiles anywhere but has no backend
> (every read shows "not connected"); it is not a shippable app.

## Keyboard shortcuts

`1`–`7` jump to Overview…Logs · `/` focus search · `R` refresh · `?` help.
