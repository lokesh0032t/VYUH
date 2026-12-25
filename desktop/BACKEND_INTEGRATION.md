# VYUH Desktop — Backend Integration Status

This document records exactly what is wired to the real Rust backend, what is
demonstration data, and how to connect the GUI to a live controller.

## Summary

| Area | Status |
| --- | --- |
| Tauri command surface | **Real** — 17 commands, invoked over IPC from the UI |
| Domain types / DTO contract | **Real** — built on `vyuh-core`, `vyuh-monitoring` |
| Host CPU / memory / network | **Real** — read from `/proc` (`sysmon.rs`), live in demo *and* live mode |
| **Live mode** (`--features live`) | **Real** — embeds `vyuh_controller::Controller`; agents / tunnels / cluster / topology come from `snapshot()`/`tunnels()`. **Verified end-to-end**: a real `vyuh agent` registers over mTLS and appears in the UI |
| Create tunnel (SOCKS5 / TUN) | **Real** in live mode — calls `Controller::open_socks5_tunnel` / `open_tun_tunnel` |
| Monitor throughput | **Real** in live mode — aggregate tunnel rx/tx rate computed from the controller's real byte counters differenced over wall-clock time (`LiveState::throughput`); CPU/MEM/NET are real `/proc` in both modes. Per-tunnel traffic is the tunnels' real cumulative bytes |
| Logs | **Real** in live mode — a `tracing` capture layer the desktop app installs records the embedded controller's actual log output (level → severity, target → source, agent/tunnel fields extracted) into a bounded ring buffer, served via `list_events`. **Verified** (`examples/close_e2e.rs`): 10+ real controller records captured across agent register / tunnel open / close. Demo mode shows a labeled demo log |
| Diagnostics | **Real** in live mode — controller mTLS listener + address, agent connectivity (online/stale/offline counts), and tunnel health (active vs degraded/failed) computed from live snapshot/registry data |
| Demo mode (default build) | Clearly-labeled demonstration data; DEMO badge always visible |
| Close tunnel / terminate agent | **Real** in live mode — calls `Controller::close_tunnel` / `disconnect_agent`. Closing a TUN tunnel also drops its device and removes its kernel routes. **Verified end-to-end** (`examples/close_e2e.rs`): a real agent registers over mTLS, a SOCKS5 tunnel is opened then closed (registry 1→0), the agent is disconnected and its tunnels close; unknown ids return an error instead of faking success |
| Pause/suspend tunnel | **Not an operation** — the controller has no pause; the UI says so rather than faking it. Close + reopen instead |
| Route removal (standalone) | Routes are owned by TUN tunnels and are removed when that tunnel is closed; there is no independent remove-route call |
| Reverse-listener caveats | Reverse-listener byte stats aren't metered yet (read 0); closing a reverse listener stops controller tracking but the agent keeps its bound socket until its session ends (no unbind message yet). Surfaced in the close dialog |

The desktop app depends on the real crates via path dependencies and compiles
against them:

```toml
# src-tauri/Cargo.toml
vyuh-core       = { path = "../../crates/core" }
vyuh-monitoring = { path = "../../crates/monitoring" }
```

The demo provider (`src-tauri/src/demo.rs`) constructs its data using the real
`AgentId` / `TunnelId` / `Platform` types, so the shapes and id formatting match
live controller output exactly. (In the native app you can see real
`TunnelId.short()` ids such as `tun-9bacbdce`, and genuine `/proc` CPU/MEM
values — proof the Rust backend is serving the UI, not the browser mock.)

## Tauri commands (`src-tauri/src/commands.rs`)

```
get_data_source / set_data_source     -> DataSource ("demo" | "live")
get_cluster_status                    -> ClusterStatus
list_agents / get_agent               -> Agent[] / Agent
list_tunnels                          -> Tunnel[]
list_routes                           -> Route[]
list_events                           -> Event[]
get_topology                          -> Topology (nodes + edges)
get_diagnostics                       -> DiagnosticCheck[]
get_system_stats                      -> SystemStats (REAL /proc)
get_monitor_series                    -> MonitorSeries (rolling history)
```

Each command returns `source` alongside the data; the UI labels it.

## Live mode — how it works (implemented)

The `live` feature (`src-tauri/src/live.rs`) embeds a real controller:

- `LiveState::connect(params)` builds `Controller::new(ControllerConfig{..})` from
  the listen address + PKI paths, spawns `Controller::run()` (the mTLS accept
  loop) and a periodic `sweep_stale` on a dedicated Tokio runtime.
- `snapshot()`/`tunnels()` are mapped to the exact same `AgentDto`/`TunnelDto`/
  `Topology` the demo provider emits, so **no frontend change is needed**.
- `create_tunnel` resolves the agent and calls `open_socks5_tunnel` /
  `open_tun_tunnel` (the same APIs the CLI uses).

### Running live

```bash
# 1. dev PKI (CA + controller + agent certs)
cargo run -p vyuh-cli -- gen-pki -o ./pki --san 127.0.0.1 --san localhost

# 2. build + run the GUI with the live feature
cd desktop && npm run tauri dev -- --features live   # or: tauri build --features live

# 3. in the app: Settings → Connect controller
#    listen 127.0.0.1:11601, point CA/cert/key at ./pki/*, Connect.
#    (or set env VYUH_CONTROLLER_LISTEN / VYUH_CA / VYUH_CERT / VYUH_KEY to auto-connect)

# 4. connect a real agent
cargo run -p vyuh-cli -- agent --config ./pki/agent.toml
```

The agent registers over mutual TLS against the GUI's embedded controller and
appears in the UI (LIVE BACKEND badge, real hostname/IP/uptime). This path is
verified — see `screenshots/desktop-live-overview.png`.

## Known limitations

- **UDP tunnels**: not yet implemented in the backend; the Configuration UI
  shows the UDP-associate toggle as disabled with a note.
- **Live mode without a controller**: selecting "Live" in this build (compiled
  without the `live` feature) returns empty inventories and a diagnostic that
  says no controller is attached — intentionally honest, never fabricated.
- **Lifecycle actions** (create/close tunnel, terminate agent) are wired to the
  live controller (`create_tunnel`, `close_tunnel`, `disconnect_agent`) and
  verified end-to-end. In demo mode they report that nothing was sent to a live
  controller rather than faking success.
- **Browser preview** host metrics are synthetic (there is no `/proc` access
  outside Tauri); the native app shows real values.

## Dynamic topology

The Topology screen builds its graph on the frontend from the real backend
primitives (`list_agents` — including each agent's interfaces and
`routed_networks` — `list_tunnels`, and `list_routes`), not from a static
diagram. The pure, typed builder lives in `src/lib/topologyModel.ts`
(`buildTopology`): it emits stable node/edge ids (so live refreshes preserve
layout and never duplicate elements), one edge per tunnel (parallel edges when
several share endpoints), distinct edge kinds (control / tunnel / route /
network) and honest counts. A route is never represented as a tunnel and never
counted as one. The React Flow view (`TopologyExplorer.tsx`) adds filters
(Agents/Tunnels/Routes/Networks/Online-only), search, zoom/pan/fit, auto-layout
with drag-preserved positions, a legend, and click-to-inspect for every node
(agent / network) and edge (tunnel / route / control). Updates flow through the
existing poll-driven data store. The builder is covered by unit tests
(`src/lib/topologyModel.test.ts`, run with `npm test`) for tunnel counting,
route-vs-tunnel separation, parallel edges, network dedup and stale handling.

> Headless-capture note: React Flow's `fitView` needs a measured pane, which the
> virtual-time headless screenshotter doesn't provide, so the layout is kept
> compact enough to read without a fit. In the real webview `fitView` runs
> normally.

## Testing performed

- Frontend: `tsc --noEmit` clean, `vite build` succeeds, `npm test` (vitest) — 6
  topology tests pass.
- Backend: `cargo build` **and** `cargo build --features live` succeed against
  the real workspace crates.
- Native launch verified under Xvfb (webkit2gtk) — window renders, real
  `/proc` metrics and real `vyuh-core` ids served through the commands.
- **Live end-to-end verified**: the GUI's embedded controller (built with
  `--features live`) accepted a real `vyuh agent` over mutual TLS
  (`registered session=… controller_version=1.1`); the UI switched to LIVE
  BACKEND and showed the agent's real hostname, interface IP and uptime.
- Rendered and reviewed at 1920×1080, 1600×900 and 1366×768.
