# VYUH Desktop — Backend Integration Status

This document records what the desktop app wires to the real Rust backend. The
app serves **only real controller data** — there is no demo/mock mode and no
demo/live toggle. When no controller is connected, reads return empty
"not connected" state rather than fabricated data.

## Build modes

- **Default build** (`live` feature on): embeds a real `vyuh_controller::Controller`
  plus the operator tooling (PKI, standalone-agent build, SOCKS5/HTTP proxies).
  The controller **auto-starts** at launch (see below). This is what ships.
- **`--no-default-features`**: a minimal shell with no networking stack. Every
  read returns empty / "not connected"; tooling actions return a clear error.
  Useful only for a fast UI-only compile.

## Summary

| Area | Status |
| --- | --- |
| Tauri command surface | **Real** — 27 commands, invoked over IPC from the UI |
| Host CPU / memory / network | **Real** — read from `/proc` (`sysmon.rs`) |
| Controller data (agents / tunnels / cluster / topology) | **Real** — from `Controller::snapshot()` / `tunnels()`. **Verified end-to-end**: a real `vyuh agent` registers over mTLS and appears in the UI |
| Auto-start controller | **Real** — on launch the app starts an embedded controller using a dev PKI in `~/.vyuh` (generated on first run); stopped on app close. No need to run `vyuh controller` separately |
| Create tunnel (SOCKS5 / TUN) | **Real** — `Controller::open_socks5_tunnel` / `open_tun_tunnel` |
| Close tunnel / terminate agent | **Real** — `Controller::close_tunnel` / `disconnect_agent`; closing a TUN tunnel drops its device and routes. **Verified** (`examples/close_e2e.rs`) |
| Monitor throughput | **Real** — aggregate tunnel rx/tx from real byte counters differenced over wall-clock (`LiveState::throughput`); CPU/MEM/NET are real `/proc` |
| Logs | **Real** — a `tracing` capture layer records the embedded controller's actual log output into a bounded ring, served via `list_events` |
| Diagnostics | **Real** — mTLS listener/address, agent connectivity, tunnel health from the live snapshot |
| Generate PKI | **Real** — `vyuh_transport::generate_dev_pki` + `issue_agent_cert`; writes CA + controller + N client certs |
| Generate agent config | **Real** — `issue_agent_cert`; writes a self-contained inline-TLS bundle (no separate cert files) |
| **Build standalone agent** | **Real** — compiles `vyuh-agent` with the CA, a fresh agent cert and the controller address baked in at compile time, producing a single executable that needs no config file. Linux and Windows (`.exe`, cross-compiled). **Verified**: both targets build and the Linux binary registers over mTLS with no config file |
| SOCKS5 / HTTP proxy | **Real** — start/stop a `vyuh_socks5::Socks5Server` / `vyuh_http_proxy::HttpProxyServer` (local egress) with live stats |
| Reverse listener | **Real** — `Controller::open_listener_tunnel`; byte stats not metered yet (read 0) |
| Agent chain (double pivot) | **Real** — `Controller::open_agent_chain` on the upstream agent |
| Pause/suspend tunnel | **Not an operation** — the controller has no pause; the UI says so. Close + reopen instead |

## Tauri commands (`src-tauri/src/commands.rs`)

```
get_cluster_status                    -> ClusterStatus
list_agents / get_agent               -> Agent[] / Agent
list_tunnels                          -> Tunnel[]
list_routes                           -> Route[]
list_events                           -> Event[]
get_topology                          -> Topology (nodes + edges)
get_diagnostics                       -> DiagnosticCheck[]
get_system_stats                      -> SystemStats (REAL /proc)
get_monitor_series                    -> MonitorSeries (rolling history)
get_live_status                       -> { feature, connected, listen, agents }
connect_controller / disconnect_controller
create_tunnel / close_tunnel / disconnect_agent / tunnel_action_supported
generate_pki                          -> { files: [paths] }
generate_agent_config                 -> { path, bytes }
build_agent_binary                    -> { path, bytes, target, agentId }
start_socks5 / stop_socks5            -> ProxyStatus
start_http_proxy / stop_http_proxy    -> ProxyStatus
create_reverse_listener / close_reverse_listener
create_agent_chain                    -> AgentChainLink
```

## Auto-start controller

`Backend::new` (live build) connects a controller at launch:

1. If `VYUH_CONTROLLER_LISTEN` (+ `VYUH_CA`/`VYUH_CERT`/`VYUH_KEY`) is set, it
   connects to that.
2. Otherwise it ensures a dev PKI exists in `~/.vyuh` (generating CA + controller
   + client certs on first run via `tooling::ensure_dev_pki`) and starts an
   embedded controller on `127.0.0.1:11601`.

Set `VYUH_NO_AUTOSTART=1` to skip this. On app exit, `Backend::shutdown` stops
any running proxies and disconnects the controller so bound ports are released.

## Standalone agent binary

`build_agent_binary` (`src-tauri/src/tooling.rs`) issues a fresh agent identity
from the given CA, then runs `cargo build -p vyuh-agent --release --target
<triple>` with the certs and controller address passed as `VYUH_EMBED_*`
environment variables. `crates/agent/src/bin/vyuh-agent.rs` reads them via
`option_env!` (`crates/agent/build.rs` declares them as rebuild triggers so a new
identity always yields a fresh binary). The produced executable connects using
its baked-in config when run with no `--config`.

- Linux target: `x86_64-unknown-linux-gnu`.
- Windows target: `x86_64-pc-windows-gnu` — needs the Rust target and a mingw-w64
  linker (`x86_64-w64-mingw32-gcc`); the command sets `CC_x86_64_pc_windows_gnu`
  for ring's C build. The repo's `.cargo/config.toml` sets the linker.

Requires a Rust toolchain and the Vyuh source tree on the machine running the
app (dev/operator workstation). `src-tauri/src/agent_source.rs` finds both. The
"Vyuh source folder" field on the page wins; when it is empty, `VYUH_SRC_ROOT` is
tried, then the folder the app was built from, then usual places such as the home
folder, `~/Downloads` and `/opt`. An app started from the menu or with `sudo`
does not see variables exported in a terminal, so prefer the field. Build output
goes to `~/.vyuh/agent-build`, not the checkout.
There is **no obfuscation or packing** — an ordinary release build.

## Running live manually

```bash
# dev PKI (the app also auto-generates one in ~/.vyuh)
cargo run -p vyuh-cli -- gen-pki -o ./pki --san 127.0.0.1 --san localhost
cd desktop && npm run tauri dev          # live is the default feature
# connect a real agent
cargo run -p vyuh-cli -- agent --config ./pki/agent.toml
```

## Dynamic topology

The Topology screen builds its graph on the frontend from real backend
primitives (`list_agents` including interfaces and `routed_networks`,
`list_tunnels`, `list_routes`). The pure, typed builder
(`src/lib/topologyModel.ts`, `buildTopology`) emits stable node/edge ids (layout
preserved across refreshes), one edge per tunnel (parallel edges when several
share endpoints), distinct edge kinds (control / tunnel / route / network) and
honest counts — a route is never represented or counted as a tunnel. Covered by
unit tests (`src/lib/topologyModel.test.ts`).

## Known limitations

- **UDP tunnels**: not yet surfaced in the GUI create-tunnel flow.
- **Routes**: owned by TUN tunnels (removed when the tunnel closes); there is no
  standalone list/remove-route command yet, so the Routes screen shows none in
  live mode until that is wired.
- **Browser preview** (plain `vite`, no Tauri): reads show "not connected" and
  tooling actions throw — there is no mock data.

## Testing performed

- Frontend: `tsc --noEmit` clean, `vite build` succeeds, `npm test` (vitest) — 6
  topology tests pass.
- Backend: `cargo check` (default/live) **and** `cargo check --no-default-features`
  succeed; `cargo test --features live` — 4 tooling tests pass (PKI generation,
  agent bundle parses as a real `AgentConfig`, SOCKS5 proxy start/stop, dev-PKI
  idempotence).
- Standalone agent **verified end-to-end**: an embedded-config Linux agent built
  with `VYUH_EMBED_*` registered with a live controller over mTLS using **no
  config file** (`agent admitted agent-…`); the Windows `.exe` cross-compiles to
  a real PE32+ executable.
