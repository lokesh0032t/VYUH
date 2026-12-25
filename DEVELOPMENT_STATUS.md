# Vyuh Development Status

This file tracks implementation honestly. Legend:

- ✅ **Implemented & tested** — works, with automated and/or recorded evidence.
- 🟡 **Partial / scaffolded** — types and some logic exist; not end-to-end.
- ⬜ **Not started** — designed in docs only.

Last updated for: **UDP milestone** (agent-side UDP termination + SOCKS5 UDP ASSOCIATE).

## Milestone 0 — Foundation (current)

| Area | Status | Notes |
|------|--------|-------|
| Cargo workspace (15 crates) | ✅ | Builds clean on `x86_64-unknown-linux-gnu`, Rust 1.97 |
| Core domain model (`vyuh-core`) | ✅ | IDs, version policy, errors, metadata; unit-tested |
| Wire protocol — control plane (`vyuh-protocol`) | ✅ | Frames, control messages, postcard codec; round-trip tests |
| Wire protocol — tunnel messages | 🟡 | Types defined & serializable; **no data-plane handlers** |
| mTLS transport (`vyuh-transport`) | ✅ | rustls mutual auth; foreign cert rejected (tested) |
| Dev PKI generation | ✅ | `vyuh gen-pki`; keys written `0600` |
| Framed connection + sequence check | ✅ | `FramedConn`; duplex round-trip test |
| Config (`vyuh-config`) | ✅ | TOML controller/agent config + validation; tests |
| Controller control plane | ✅ | Accept loop, handshake, registry, heartbeat, stale sweep |
| Agent runtime | ✅ | Connect, register, heartbeat, bounded-backoff reconnect |
| Multi-agent registry | ✅ | Concurrent agents, `max_agents` limit, status model |
| TUI shell | 🟡 | **Main dashboard** (Overview screen): sessions, interfaces of the selected agent, routes (TUN tunnels), SOCKS5 tunnels, and a recent-events log are all visible at once — not tab-switched — matching the spec's "main dashboard" requirement. Agents and Tunnels detail screens remain as separate tabs. Keyboard-only, no mouse: `j`/`k` to select an agent, `t` opens a SOCKS5 pivot, `T` opens an inline prompt to route a network through it (an in-TUI text field, not a popup). Live per-tunnel stats (conns, tx/rx bytes). Dark+mono themes; resize OK. Other screens (topology, diagnostics, config) not built. |
| Agent interface reporting | ✅ | Real enumeration via `if-addrs` + sysfs (up/MTU on Linux) — no longer reported empty. Feeds the dashboard's Interfaces panel. |
| End-to-end control-plane (controller+agent) | ✅ | Verified via CLI smoke test (see `TEST_RESULTS.md`) |
| Agent identity ⇄ certificate binding | ✅ | Controller checks leaf-cert CN == claimed `AgentId`; e2e test rejects a mismatch |
| Cryptographic session nonce | ✅ | `ring` CSPRNG |
| SOCKS5 server (CONNECT, auth, local egress) | ✅ | CONNECT for v4/v6/domain, no-auth + user/pass, reply-code mapping; tested with curl + unit/integration tests. **Egress is local** until the agent data plane lands. |
| TUN interface management (Linux) | ✅ | Create/configure (MTU, IPv4) / bring-up / auto-teardown via ioctl; verified against sysfs with a real device (CAP_NET_ADMIN; test skips gracefully without it). Packet routing through an agent is still pending (needs tunnel engine). |
| Route manager (configured ↔ installed ↔ reachable) | ✅ | Conflict detection, install-state reconciliation (drift detection), cleanup, all behind a `RouteBackend` trait; tested against an in-memory table. Reachability never inferred from config/install. |
| Multi-tunnel engine (stream mux) | ✅ | Writer/reader mux, per-stream `Data` framing, `TunnelStream` (AsyncRead/Write) with bounded backpressure; tunnel + stream open/ack. Wired into the live controller/agent session. |
| SOCKS5 **agent-tunneled egress** | ✅ | `TunnelConnector` + agent `serve_egress`; `vyuh controller --auto-socks5` opens a SOCKS5 proxy that egresses through an agent. Verified end-to-end over real TLS and with `curl --socks5` (HTTP 200 through the pivot). |

| Port forward / redirector (operator → agent) | ✅ | `Controller::open_forward_tunnel(agent, listen, target)` binds a local TCP port and relays each connection through the agent to a fixed target (ssh -L style), with live conn/byte stats. CLI `--auto-forward LISTEN=TARGET` (repeatable). New `TunnelKind::Forward`. Proven by a real-TLS e2e test (plain TCP client → forwarded port → agent → echo). |
| Reverse listener / redirector (agent → operator) | ✅ | `Controller::open_listener_tunnel(agent, listen_on_agent, forward_to)`: the mux is now symmetric (either side can accept streams), a new `ListenerBind` message tells the agent to bind a port on its own network, and each inbound connection is forwarded back through the tunnel to `forward_to` (dialed by the controller) — Ligolo's "listener", for catching callbacks on the agent's network. Proven by a real-TLS e2e test. Known limits: reverse-listener byte stats not yet metered (read 0); closing removes controller tracking but the agent keeps its bound socket until the session ends (no unbind message yet). |
| Cross-platform agent (Windows) | ✅ | Standalone `vyuh-agent` binary (crate `vyuh-agent`, `src/bin/vyuh-agent.rs`) depends on neither the controller nor the Linux-only TUN/routing crates, so it cross-compiles. **Verified**: produces a real `vyuh-agent.exe` via `x86_64-pc-windows-gnu` + mingw-w64 in this container. Platform-specific code (sysfs, `/proc` hostname) is `cfg`-gated; hostname falls back to `COMPUTERNAME` on Windows. |
| Cross-platform agent (macOS) | ⏳ | Code is portable (no Linux-only deps; same binary builds for Windows). Not buildable in this Linux container because `ring` compiles C and there is no Apple SDK/clang cross-toolchain here — build on macOS or with osxcross. Honest status, not a code gap. |
| Dynamic agent generation | ✅ | `vyuh gen-agent --ca-cert --ca-key --controller` issues a fresh agent identity signed by the existing CA (`transport::issue_agent_cert`) and writes a self-contained bundle: one TOML with the controller address + CA/agent cert + key embedded inline (`AgentConfig.tls_inline`), so a single file can be dropped on a target with no cert files. `gen-pki` now also saves `ca.key` for this. **No obfuscation or packing** — the agent is an ordinary, inspectable binary input that announces itself over mutual TLS like any other. Real-TLS e2e: an at-runtime-issued, fully-inline agent registers with its generated identity. |
| Multi-operator team server | ✅ | Optional `operator_listen` address (config or `--operator-listen`) runs a second mutual-TLS channel so several operators share one controller. Operators authenticate with a CA-issued client cert (CN = operator identity); a thin request/response protocol maps every action onto an existing `Controller` method (no extra privilege), and a broadcast event stream (agent connect/disconnect, tunnel open/close, operator join/leave) keeps every operator's view in sync. `OperatorClient` is the remote client. Real-TLS e2e: two operators both see the agent, one opens a forward tunnel, the other observes the event and lists it, then closes it and the first sees the close. |
| Agent-to-agent chaining (double pivot) | ✅ | `Controller::open_agent_chain(via_agent, listen_on_agent)` binds a relay port on the upstream agent that forwards to the controller's own agent listener, so a downstream agent that can't reach the controller directly connects *to the upstream agent* and is relayed in as a normal second agent — then tunnels open through it into a third network. Reuses the symmetric mux + reverse listener; no new protocol. Proven by a real-TLS e2e test: agent A direct, agent B relayed through A, then a forward tunnel through B round-trips to an echo server. |
| Tunnel teardown (close / disconnect) | ✅ | `Controller::close_tunnel(id)` aborts the tunnel's tasks and drops its resources — for a TUN tunnel this drops the device + `RouteManager`, removing kernel routes — then untracks it and decrements the agent's count. `Controller::disconnect_agent(id)` closes the agent's tunnels and drops its mux handle so the session ends. Exposed for the desktop GUI's Close/Terminate controls. Proven by a real-TLS e2e test (open forward → close → tunnel gone, count 0, no traffic after). |

## Later milestones (not yet implemented)

| Subsystem | Status | Blocking dependency |
|-----------|--------|---------------------|
| Tunnel operator lifecycle — close/teardown + resource limits | 🟡 | Open + live stats done; **close/teardown now done** (`close_tunnel`/`disconnect_agent`, tested). Wiring close into the TUI and per-tunnel resource limits still pending. |
| TUN routed connectivity (TCP) | ✅ | **Works end-to-end from the live binaries, kernel-verified.** The controller's `open_tun_tunnel` (CLI `--auto-tun <cidr,…>`) creates a TUN interface, installs kernel routes over netlink, and carries its IP packets to the agent; the agent terminates flows with a userland TCP/IP stack (`Netstack`, smoltcp in AnyIP mode) that accepts any destination and dials the real target via a pluggable `Dialer`. Proven by gated e2e tests against the live kernel: OS→TUN→netstack→target round-trip; the full path over the mux; and a real-TLS controller test (interface up, route in the kernel table, bytes counted). A real two-process smoke test (`vyuh controller --auto-tun` + `vyuh agent`) installs the route and carries packets. **UDP termination now done too**: the netstack binds one smoltcp UDP socket per destination, spawns a per-client relay via `Dialer::dial_udp`, preserves datagram boundaries, and reaps idle flows (no close handshake); proven by a gated kernel-TUN e2e test (OS UDP → TUN → netstack → UDP echo round-trip). Remaining on this feature: bounded per-flow queues and ICMP. |
| SOCKS5 UDP ASSOCIATE | ✅ | Implemented against a pluggable `UdpConnector`/`UdpEgress` (mirrors the TCP `Connector`), with `DirectUdpConnector` for local egress. The server binds a UDP relay, returns BND.ADDR/BND.PORT, pins the association to the first client source, strips/re-adds the SOCKS5 UDP header, drops fragments (FRAG≠0), and ends on control-connection close. Measured UDP datagram counters. Proven by a gated-free e2e test: a real SOCKS5 UDP client → relay → UDP echo round-trip. **Agent-tunneled UDP egress is now done too**: `TunnelUdpConnector` carries datagrams (framed: addr + len + payload) over one mux stream to the agent, which opens a per-target host UDP socket and frames replies back (`serve_udp_stream`, dest marker `udp:`). `Controller::open_socks5_tunnel` (CLI `--auto-socks5`, TUI `t`) now enables both TCP CONNECT and UDP ASSOCIATE through the agent. Proven by an e2e pivot test (SOCKS5 UDP client → controller relay → mux → agent → UDP echo → back). |
| Route OS backend (netlink install/remove/list) | ✅ | Real netlink backend via `rtnetlink` (no iproute2 shell-out). Install/remove/list IPv4 routes bound to an output interface; runs its netlink connection on a dedicated thread so the sync `RouteBackend` trait is safe from any context. Verified against the **live kernel table**: install → reconcile → list → remove, with reconciliation detecting the route present then gone. |
| Reachability verification | ⬜ | Must be separate from "configured" |
| Network topology (rich TUI modes) | 🟡 | Graph model + ASCII render done; live feed + modes pending |
| Tunnel explanation view | ⬜ | Depends on tunnel engine + routing |
| Monitoring collection (throughput/latency) | 🟡 | Data model done; collectors pending |
| Diagnostics screens | ⬜ | |
| Config profiles / templates / import-export | 🟡 | Base config done; profile management pending |
| Agent interface enumeration | ⬜ | Reported empty today (not fabricated) |
| Audit logging (durable) | ⬜ | Event model exists |
| Windows agent / TUN | ⬜ | Linux-first; architecture is cfg-isolated |
| Cross-target release binaries | ⬜ | Only host target built so far |
| Benchmarks | ⬜ | |

## Development order (from spec §20)

1. ✅ Research & architecture
2. ✅ Protocol & security design (docs + versioning)
3. ✅ Controller & agent (control plane)
4. ✅ Agent registration & multi-agent management
5. ✅ Transport layer
6. 🟡 SOCKS5 (server done + tested; agent-tunneled egress pending)
7. ✅ TUN (interface lifecycle + transport + agent-side TCP **and UDP** termination + live CLI initiation done + tested end-to-end against the live kernel)
8. ✅ Routing (manager + reconciliation + real netlink OS backend done + tested against live kernel)
9. ✅ Multi-tunnel lifecycle (stream mux + SOCKS5-over-tunnel; live + TLS-tested. Operator close/inspect controls pending.)
10. 🟡 Monitoring
11. 🟡 TUI
12. 🟡 Topology
13. ⬜ Tunnel explanation
14. 🟡 Configuration management
15. ⬜ Advanced features
16. 🟡 Integration testing (control-plane covered)
17. 🟡 Security review (initial threat model done; gaps tracked)
18. ⬜ Performance optimization
19. 🟡 Documentation (core docs in place)
20. ⬜ Release packaging
