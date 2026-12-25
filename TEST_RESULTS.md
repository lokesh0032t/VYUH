# Vyuh Test Results

Recorded test evidence. Entries are dated and name the exact commands so results
are reproducible. **No feature is marked working here unless a test or recorded
run demonstrates it.**

## 2026-12-24 — UDP support (termination + SOCKS5 UDP ASSOCIATE)

`cargo test --workspace -- --test-threads=1`: **69 passed, 0 failed.**

New coverage:
- `vyuh-controller` real-TLS e2e `e2e_gen_agent_tls::generated_agent_bundle_registers_over_tls`:
  a brand-new agent identity is issued from the CA at runtime, configured
  entirely from inline PEM (no cert files on disk), and registers with the
  controller under its generated identity. CLI path smoke-tested: `gen-pki`
  (now emits `ca.key`) → `gen-agent` → self-contained bundle with `[tls_inline]`.
- `vyuh-controller` real-TLS e2e `e2e_operator_tls::multi_operator_team_server_over_tls`:
  controller runs the agent listener + operator team server; an agent connects;
  two operators connect over mutual TLS (CN → identity operator-1/operator-2);
  both list the agent; operator #1 opens a forward tunnel; operator #2 observes
  the `TunnelOpened` event and lists the tunnel; the forward round-trips to an
  echo server; operator #2 closes it and operator #1 observes `TunnelClosed`.
- `vyuh-protocol` unit `operator::tests` (request round-trip, incomplete frame).
- `vyuh-controller` real-TLS e2e `e2e_chain_tls::agent_chain_double_pivot_over_tls`:
  agent A connects directly; `open_agent_chain` opens a relay on A; agent B
  connects to A's relay port and registers as a second agent through the chain;
  a forward tunnel opened *through B* round-trips to an echo server — proving
  traffic flows controller → B (via A) → target.
- `vyuh-controller` real-TLS e2e `e2e_listener_tls::reverse_listener_over_tls`:
  controller asks the agent to bind a listener on its own network; a connection
  to that agent-side port is forwarded back through the tunnel to an
  operator-side echo server the controller dials, and round-trips.
- `vyuh-controller` real-TLS e2e `e2e_forward_tls::local_forward_over_tls` (now
  also covers teardown): `open_forward_tunnel` binds a local port, a plain TCP
  client (no SOCKS) reaches an echo server through the agent, the controller
  reports a `forward` tunnel with a counted connection, then `close_tunnel`
  removes it (tunnels empty, agent active-tunnel count 0, no traffic after).
- `vyuh-cli` unit `controller::tests::forward_spec_parsing`: `LISTEN=TARGET`
  parsing and its error cases.
- `vyuh-tunnel` e2e `e2e_udp_pivot::socks5_udp_associate_over_tunnel` (no special
  privilege): a real SOCKS5 UDP client does UDP ASSOCIATE against a controller
  SOCKS5 server whose UDP egress is a `TunnelUdpConnector`; the datagram is
  framed over the mux to an agent (`serve_egress` → `serve_udp_stream`), sent
  from a real host UDP socket to a real UDP echo server, and round-trips back
  with the correct SOCKS5 UDP reply header — proving UDP through the full pivot.
- `vyuh-tunnel` gated e2e `e2e_udp_termination::udp_flow_terminates_through_tun`
  (real kernel TUN, needs CAP_NET_ADMIN; skips cleanly otherwise): an OS
  `UdpSocket` sends to an in-subnet address, the kernel routes it out the TUN,
  the `Netstack` terminates the UDP flow and relays it to a real UDP echo
  server via a redirecting `Dialer::dial_udp`, and the datagram round-trips.
  Command (single device, run isolated):
  `cargo test -p vyuh-tunnel --test e2e_udp_termination -- --test-threads=1`.
- `vyuh-socks5` e2e `udp_associate::udp_associate_round_trips` (no special
  privilege): a hand-rolled SOCKS5 UDP client does the TCP handshake + UDP
  ASSOCIATE, reads the relay BND.ADDR/BND.PORT, sends a SOCKS5-encapsulated
  datagram to the relay, and verifies the echoed reply comes back with the
  correct `RSV/FRAG` + IPv4 address header and intact payload.

Both prove real datagram carriage end-to-end, not simulated.

## 2026-12-24 — Main dashboard TUI + real agent interface reporting

`cargo test --workspace -- --test-threads=1`: **58 passed, 0 failed.**

New coverage:
- `vyuh-tui` (4 new unit tests): CIDR parsing/validation; `T` opens a prompt
  rather than acting immediately; typing then Enter submits the exact typed
  CIDR as the tunnel action; Esc cancels without acting and without quitting
  the app (confirms prompt-mode intercepts keys before the global handler).
- `vyuh-agent` (2 new unit tests): `enumerate_interfaces()` finds the real
  loopback interface and at least one address on this host; `hostname()` is
  non-empty.

Manual visual verification (not automated, but against a real session): the
`vyuh-tui` `screenshot` example spins up a real controller + agent over mutual
TLS, opens a genuine SOCKS5 pivot and a genuine TUN route tunnel, and renders
the dashboard through the same `draw` code the live TUI uses. The rendered
dashboard shows the real connected agent, its real interfaces (`lo`, `eth0`
with actual addresses), both real tunnels with live stats, and a log with a
real "new session" event — screenshots saved under
`/mnt/project-files/vyuh/screenshots/`.

## 2026-12-24 — Start TUN tunnels from the live controller

`cargo test --workspace -- --test-threads=1`: **52 passed, 0 failed.**

New coverage:
- `vyuh-controller/tests/e2e_tun_tls.rs` (1, gated): over real mutual TLS, the
  controller's `open_tun_tunnel` brings up the interface, installs the route in
  the **live kernel table** bound to that interface, records a `tun` tunnel, and
  counts the bytes of a packet the kernel emits into the interface.
- `vyuh-cli` controller command (1): CIDR parsing normalises to the network
  address and rejects malformed input.

Manual two-process smoke test (not in CI): `vyuh controller --auto-tun
10.93.0.0/24` + `vyuh agent` — the agent registered (identity read from its
certificate), the controller opened the tunnel, `/proc/net/route` showed
`10.93.0.0/255.255.255.0 dev vyuhsm0`, and the interface (and its route) were
removed on controller exit.

## 2026-12-24 — Agent-side TUN termination (TCP), end-to-end

`cargo test --workspace`: **50 passed, 0 failed.**

New coverage (both gated on CAP_NET_ADMIN, skip cleanly otherwise):
- `vyuh-tunnel/tests/e2e_tun_termination.rs` (1): a real TUN device is created and
  routed; the OS kernel acts as the TCP client connecting into the TUN subnet;
  the `Netstack` terminates the flow and (via a redirecting test `Dialer`) relays
  to a local echo server. A payload round-trips byte-for-byte — real TCP
  termination, not a simulation.
- `vyuh-tunnel/tests/e2e_tun_mux.rs` (1): the **full live mechanism** — controller
  TUN device → `TunPump` → `Mux` stream → agent `serve_tun_stream` → `Netstack` →
  echo — round-trips a payload. Same path the live binaries use, with the two mux
  ends joined by an in-memory duplex (TLS is covered by the SOCKS5 pivot test).

Run single-threaded (`--test-threads=1`) when exercising the gated TUN tests so
concurrent device creation doesn't contend; names are distinct regardless.

## 2026-12-24 — TUN packet transport + netlink routing

`cargo test --workspace`: **48 passed, 0 failed.**

New coverage:
- `vyuh-tunnel::tun_pump` (2): IP packets round-trip both directions over a
  tunnel stream, byte-identical; an oversized packet is dropped without
  corrupting the framing of following packets.
- `vyuh-tun/tests/bridge.rs` (1, gated on CAP_NET_ADMIN): a real TUN device is
  created, addressed and brought up; a UDP datagram sent into its subnet is
  emitted by the kernel and surfaces on the bridge's `from_iface` channel as an
  IPv4 packet addressed to the expected destination. Teardown is clean (no hang).
- `vyuh-routing/tests/netlink.rs` (1, gated on CAP_NET_ADMIN): against the live
  kernel table — configure a route via a TUN device, install it over netlink,
  `reconcile` confirms it present, the backend `list` contains it, then `remove`
  and `reconcile` confirm it gone. No reachability is ever fabricated.

Gated tests skip cleanly (and pass) where CAP_NET_ADMIN / `/dev/net/tun` are
absent, so the suite stays green in unprivileged CI.

## 2026-12-24 — Operator tunnel controls + live stats

`cargo test --workspace`: **44 passed, 0 failed.**

- `vyuh-controller/tests/e2e_pivot_tls.rs::socks5_pivot_over_tls` extended to
  assert **live per-tunnel statistics**: while the SOCKS5 connection is open the
  tunnel reports `connections_total >= 1` and `connections_active >= 1`; after
  the client closes, `bytes_client_to_target` and `bytes_target_to_client` each
  cover the relayed payload. **PASS.**
- TUI Tunnels screen + the `t` open-tunnel action compile and are wired to
  `Controller::open_socks5_tunnel` via a runtime handle. (The interactive render
  loop is not auto-tested; the underlying open path and stats accessor are
  covered by the tests above.)

## 2026-12-23 — Multi-tunnel engine

Environment: `x86_64-unknown-linux-gnu`, Rust 1.97.0. `cargo test --workspace`:
**44 passed, 0 failed.**

### In-process pivot (`vyuh-tunnel/tests/e2e_pivot.rs`)
- `socks5_over_tunnel_round_trip` — SOCKS5 client → controller SOCKS5 server
  (`TunnelConnector`) → mux → agent (`serve_egress`) → loopback echo → back;
  payload round-trips. **PASS.**
- `connect_to_dead_port_is_rejected_over_tunnel` — a closed-port `CONNECT`
  yields a non-success SOCKS5 reply over the tunnel. **PASS.**

### Real-TLS pivot (`vyuh-controller/tests/e2e_pivot_tls.rs`)
- `socks5_pivot_over_tls` — a real controller and agent connect over mutual
  TLS; the controller opens a SOCKS5 tunnel through the agent; a SOCKS5 client
  reaches an echo server through the agent and the payload round-trips; the
  controller reports one active tunnel for that agent. **PASS.**

### Real-binary smoke test (`curl --socks5` through the pivot)
```sh
python3 -m http.server 18090 --bind 127.0.0.1 &
vyuh controller --config .../controller.toml --auto-socks5 127.0.0.1:11180 &
vyuh agent --config .../agent.toml --id <id> &
curl -s --socks5 127.0.0.1:11180 http://127.0.0.1:18090/
# -> HTTP 200, 809 bytes via pivot
```
Controller log confirms: agent admitted → "opened SOCKS5 tunnel through agent".
The HTTP request egressed from the agent host. **PASS.**

The control-plane e2e tests (handshake, cert-mismatch rejection, foreign-CA
rejection) continue to pass over the new mux-based session.

## 2026-12-23 — TUN + routing

Environment: `x86_64-unknown-linux-gnu`, Rust 1.97.0, Ubuntu 24.04, running as
root with CAP_NET_ADMIN. `cargo test --workspace`: **41 passed, 0 failed.**

### TUN device lifecycle (`vyuh-tun`, Linux)
- Unit (2): interface-name validation; ifreq name round-trip. **PASS.**
- `tests/device.rs::create_configure_and_teardown` — with CAP_NET_ADMIN, creates
  a real `vyuht0` TUN device, confirms it in `/sys/class/net/`, sets MTU 1400
  (verified against sysfs), assigns `10.77.0.1/24`, brings it up, then confirms
  the interface is gone after drop. **PASS** (real device). The test skips
  gracefully and passes when run without the capability.

### Route manager (`vyuh-routing`)
- Unit (6): CIDR supernet overlap and disjoint; overlapping configured routes
  rejected (conflict detection); `install` sets `Installed` but leaves
  reachability `Unknown` (no fabricated reachability); `reconcile` detects an
  out-of-band removal and corrects the install state; `remove_all` clears all
  installed routes. **PASS** (against an in-memory backend). The netlink backend
  that mutates the real kernel table is not yet implemented and is not faked.

## 2026-12-23 — Security hardening + SOCKS5

Environment: `x86_64-unknown-linux-gnu`, Rust 1.97.0, Ubuntu 24.04.
`cargo test --workspace`: **34 passed, 0 failed.**

### Security: agent identity ⇄ certificate binding
- `transport::identity` unit tests: CN extracted from a generated agent cert
  equals its `AgentId`; empty chain → `None`. **PASS.**
- e2e `agent_claiming_wrong_id_is_rejected`: an agent presenting a valid
  CA-issued certificate but asserting a *different* `AgentId` is rejected;
  registry stays empty. **PASS.**
- e2e `agent_with_foreign_ca_is_rejected` and `agent_registers_with_controller`
  still pass.

### SOCKS5 server (`vyuh-socks5`)
- Unit (6): greeting parse; IPv4/IPv6/domain address parse; address round-trip;
  truncated-domain rejection. **PASS.**
- Integration (`tests/connect.rs`, 4):
  - `connect_and_relay_echo` — SOCKS5 `CONNECT` to a loopback echo server via
    `DirectConnector`; payload round-trips through the proxy. **PASS.**
  - `bind_command_is_rejected` — `BIND` → reply `0x07`. **PASS.**
  - `connect_refused_maps_to_reply` — connect to a closed port → non-success
    reply. **PASS.**
  - `userpass_auth_enforced` — wrong password rejected (`0x01`), correct
    password accepted (`0x00`) and relay works. **PASS.**

### SOCKS5 real-client smoke test
```sh
python3 -m http.server 18080 --bind 127.0.0.1 &
vyuh socks5 --listen 127.0.0.1:11080 &
curl -s --socks5 127.0.0.1:11080 http://127.0.0.1:18080/
# -> HTTP 200 via proxy, 809 bytes
```
The `vyuh` binary proxied a real `curl --socks5` request to an HTTP server and
returned HTTP 200. **PASS.**

## 2026-12-23 — Foundation milestone

Environment: `x86_64-unknown-linux-gnu`, Rust 1.97.0, Ubuntu 24.04.

### Automated: `cargo test --workspace`

All unit tests pass (24 total across crates):

| Crate | Tests | What they cover |
|-------|-------|-----------------|
| `vyuh-core` | 6 | ID uniqueness/round-trip; version compatibility (exact/degraded/incompatible); platform detect |
| `vyuh-protocol` | 4 | Frame encode/decode round-trip; incomplete-prefix handling; trailing-byte accounting |
| `vyuh-transport` | 3 | Dev PKI parses back through TLS loaders; framed duplex round-trip; sequence numbering |
| `vyuh-config` | 2 | Controller config TOML round-trip; invalid listen rejected |
| `vyuh-controller` (unit) | 2 | Registry agent-limit enforcement; stale sweep |
| `vyuh-socks5` | 3 | SOCKS5 greeting parse; non-SOCKS5 rejection; command codes |
| `vyuh-routing` | 2 | CIDR supernet overlap; disjoint networks |
| `vyuh-topology` | 1 | ASCII render of controller+agent |
| `vyuh-controller` (e2e, `tests/e2e_handshake.rs`) | 2 | See below |

### Automated end-to-end (`tests/e2e_handshake.rs`)

- **`agent_registers_with_controller`** — a real `Agent` connects to a real
  `Controller` over mutual TLS on an ephemeral loopback port, completes the
  handshake, and appears in `Controller::snapshot()` as connected. **PASS.**
- **`agent_with_foreign_ca_is_rejected`** — an agent presenting a client
  certificate signed by a *different* CA is rejected; `connect_once` returns an
  error and the registry stays empty. **PASS.**

```
running 2 tests
test agent_with_foreign_ca_is_rejected ... ok
test agent_registers_with_controller ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

### Manual CLI smoke test

Commands:
```sh
vyuh gen-pki --out /tmp/vyuh-smoke
vyuh controller --config /tmp/vyuh-smoke/controller.toml   # terminal 1
vyuh agent --config /tmp/vyuh-smoke/agent.toml --id <id>   # terminal 2
```

Observed (controller log, abridged):
```
controller listening for agents            addr=127.0.0.1:11601
tls handshake complete (mutual auth)       peer=127.0.0.1:49362
agent admitted  agent=agent-ed190109  session_id=67f2f3db-...
agent session ended  agent=agent-ed190109          (on agent exit)
```

Observed (agent log, abridged):
```
connected; starting handshake   controller=127.0.0.1:11601
registered   session=67f2f3db-...  controller_version=1.0
```

Negative check — agent with a foreign-CA client cert against the smoke
controller:
```
# controller
WARN agent connection ended with error  error=invalid peer certificate: BadSignature
# agent
Error: transport error: received fatal alert: DecryptError
```

`gen-pki` output: private keys (`*.key`) written with mode `0600`.

### Branding check

The banner prints `vyuh` with the Sanskrit tagline on the immediately following
line, in both `--help` (clap about text) and at controller/agent startup.

## Not yet tested (because not yet implemented)

Tunnel data plane, SOCKS5 proxying, TUN device creation, OS route install/remove,
throughput/latency metrics, Windows targets. These are tracked in
`DEVELOPMENT_STATUS.md` and will get tests as they are built.
