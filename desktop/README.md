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
| **Settings** | Theme (dark default / light), density, data source, notifications, shortcuts |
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
    │   ├── demo.rs           # labeled demo data built from real vyuh-core types
    │   └── sysmon.rs         # REAL host metrics from /proc
    └── Cargo.toml            # path-deps on ../../crates/{core,monitoring}
```

The **service layer** (`src/services/api.ts`) is the single boundary between UI
and backend. Inside Tauri it calls Rust commands over IPC; under plain Vite it
falls back to an identical mock so the UI can be previewed in a browser.

## Data honesty

- A **DATA SOURCE badge** (DEMO / LIVE) is always visible in the header and on
  key panels. Demonstration data is never presented as live backend state.
- Host **CPU / memory / network** metrics are read from `/proc` and are *real*
  in both demo and live modes (they describe the operator host).
- Lifecycle actions (create/close tunnel, add/remove route, terminate agent)
  are real UI flows; in demo mode they report clearly that nothing was sent to a
  live controller.

## Running

```bash
cd desktop
npm install

# Web preview (browser, mock data)
npm run dev            # http://localhost:5173

# Native desktop app (requires Rust + Tauri system deps)
npm run tauri dev      # dev build, loads the Vite dev server
npm run tauri build    # release bundle (deb / AppImage)
```

Linux system dependencies for the Tauri build:
`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`.

## Live controller (implemented)

Built with `--features live`, the app embeds a real `vyuh_controller::Controller`:
it binds the mTLS listener, accepts agents, and serves their real state in LIVE
mode. Connect from **Settings → Connect controller** (or set `VYUH_CONTROLLER_LISTEN`
/ `VYUH_CA` / `VYUH_CERT` / `VYUH_KEY` to auto-connect). Verified end-to-end — a
real `vyuh agent` registers over mutual TLS and appears in the UI
(`screenshots/desktop-live-overview.png`). Full detail in `BACKEND_INTEGRATION.md`.

Tunnel creation (SOCKS5 / TUN) is wired to the controller. Teardown
(close tunnel / remove route / terminate agent) is not yet exposed by the
controller and is reported honestly in the UI rather than faked.

## Distributable

`npm run tauri build` produces installers for the host platform. A prebuilt
Linux demo bundle is at `VYUH_0.1.0_amd64.deb` (install with
`sudo dpkg -i VYUH_0.1.0_amd64.deb`).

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

> Note on the `live` feature across platforms: the embedded controller lives
> behind the `live` cargo feature, which pulls in the networking crates
> (`vyuh-controller` → routing/netlink, TUN). Those target Linux, so
> `--features live` is a Linux build; the default (demo) build is what you
> bundle for Windows/macOS. Within live mode, the TUN tunnel path is
> additionally `#[cfg(target_os = "linux")]`-gated (SOCKS5 is not). None of this
> is faked on other platforms — the UI reports live as unavailable when the
> feature isn't compiled in.

## Keyboard shortcuts

`1`–`7` jump to Overview…Logs · `/` focus search · `R` refresh · `?` help.
