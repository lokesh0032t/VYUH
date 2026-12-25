# Changelog

All notable changes to Vyuh are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/) and the protocol version is
tracked separately in `docs/PROTOCOL.md`.

## [Unreleased]

Protocol version: 1.1

### Fixed — standalone agent build could not find the source (2026-12-25)
- The desktop app relied on `VYUH_SRC_ROOT`, which it cannot see when started
  from the menu or with `sudo`. Generate Agent now has a "Vyuh source folder"
  field, filled in automatically when the source is in a usual place, and errors
  say which path was tried. `cargo` is also found in `~/.cargo/bin` when it is
  not on `PATH`.
- Source too old to embed the agent settings is refused instead of producing an
  agent that cannot connect.
- The window no longer freezes while an agent is being built.

### Fixed — known GUI & backend bugs (2026-12-25)
- **Agent "Terminate" now actually ends the session.** The desktop Terminate
  action called the controller's *abrupt* `disconnect_agent`, which only dropped
  the mux handle — the agent's reconnect loop re-registered seconds later on the
  same socket, so the UI showed it bouncing back Online and new tunnels failed
  with "agent not connected". It now calls `disconnect_agent_graceful`, which
  sends the agent a `Goodbye` (terminal: the agent logs a clean shutdown and
  does not reconnect). Bounded by a timeout so a wedged agent can't hang it.
- **Routes screen shows real routes.** The controller now tracks the kernel
  routes it installs for routed TUN tunnels (`Controller::routes()` →
  `RouteView`) and removes them when the owning tunnel closes. The desktop
  `list_routes` command surfaces them (with conflict detection), and the cluster
  status `routes_installed` count is wired to the real number. Previously the
  screen was always empty.
- **TUN capability check honors `CAP_NET_ADMIN`.** `vyuh_tun::can_create_tun()`
  gated on `euid == 0`, so the documented `setcap cap_net_admin+ep` workflow
  never worked for a non-root operator. It now reads the process's effective
  capability set from `/proc/self/status` (`CapEff`) and tests the
  `CAP_NET_ADMIN` bit, falling back to the euid check only if that is
  unreadable.
- **Proxy status survives navigation.** The SOCKS5 / HTTP proxy pages kept
  running state only in component-local state, so leaving the page and returning
  showed "Stopped" while the proxy was still bound. New `get_socks5_status` /
  `get_http_proxy_status` commands report the live status, and the panel polls
  them on mount.
- **Logs Export writes a file.** The Export button was a no-op toast; it now
  writes the current (filtered) log view to `~/.vyuh/exports/vyuh-logs-*.json`
  (or `.csv`) via a new `export_logs` command and reports the path.
- **Connect-controller defaults match the embedded controller.** The form
  defaulted to `0.0.0.0:8443` with `/etc/vyuh/pki` paths, which do not match the
  auto-started controller (`127.0.0.1:11601`) or its dev certificate (valid for
  `localhost`/`127.0.0.1`). A new `get_connect_defaults` command seeds the form
  with the real listen address and dev-PKI paths, so the defaults connect.
- **Other no-op controls wired.** Diagnostics "Run all checks" now re-evaluates
  the checks against current controller state; the Agents refresh icon now
  refetches inventory and live counters.

### Added — cross-platform packaging (2026-12-24)
- **Distributable packages** for the `vyuh` CLI and the standalone `vyuh-agent`,
  built into `dist/`: Debian/Ubuntu `.deb` (amd64 + arm64), RHEL/Fedora `.rpm`
  (x86_64 + aarch64), portable Linux tarballs (x86_64 + aarch64), and a Windows
  x86_64 `.zip` carrying the cross-compiled `vyuh-agent.exe`. `dist/SHA256SUMS`
  holds checksums; `dist/PACKAGING.md` documents how each is built and verified.
- **`.rpm` metadata** in `crates/cli/Cargo.toml`
  (`[package.metadata.generate-rpm]`, built with `cargo-generate-rpm`); per-arch
  RPMs are produced from a `target/pkgstage/` staging dir so each embeds the
  correct-arch binaries (verified via the payload's ELF machine type).
- **aarch64 cross-compilation** enabled: `.cargo/config.toml` gains an
  `aarch64-unknown-linux-gnu` linker entry. Fixed a latent portability bug in
  `crates/routing/src/netlink.rs` — an `if_indextoname` FFI buffer was typed
  `[i8; …]`, which is wrong where `libc::c_char` is `u8` (aarch64); it now uses
  `[0 as libc::c_char; …]` (no-op on x86_64, unblocks the aarch64 build).
- **macOS** is intentionally not built in Linux CI: `ring` needs the Apple SDK
  and `clang` to target Darwin. The agent source is portable; build it on a
  macOS host (or osxcross). Documented in `dist/PACKAGING.md`.

### Added — benchmark suite (2026-12-24)
- **`cargo bench -p vyuh-tunnel`** (`crates/tunnel/benches/pivot_bench.rs`, a
  `harness = false` binary — no criterion dependency): measures tunnel
  throughput (TCP via the agent egress path and UDP via a SOCKS5 UDP ASSOCIATE
  burst), SOCKS5 connect latency through the pivot (mean/p50/p99), and mux
  overhead (one multiplexed stream vs a raw duplex, as a percentage). All over
  the in-memory mux transport, so the numbers isolate the framework rather than
  the network. The UDP measurement is paced in small windows so it reports
  carriage, not socket-buffer loss (4000/4000 datagrams delivered).
- Writes a **baseline** to `crates/tunnel/benches/baseline.json`
  (schema `vyuh-bench/1`) on every run so results can be compared over time.
  Recorded baseline on this container (4-core, no GPU, in-memory transport):
  mux stream ≈656 MB/s, tunnel TCP ≈680 MB/s, tunnel UDP ≈79 MB/s
  (~69k datagrams/s), SOCKS5 connect ≈182 µs mean, mux overhead ≈89% vs a raw
  ~6.3 GB/s duplex.

### Added — ICMP echo through the TUN termination path (2026-12-24)
- **ICMP echo (ping) termination** in the agent-side netstack
  (`crates/tunnel/src/netstack.rs`): inbound IPv4 ICMP echo requests routed
  through a TUN tunnel are terminated out of band (smoltcp's AnyIP path does not
  forward ICMP). The agent probes the real target and, if it answers, reflects a
  correctly-checksummed echo reply back toward the operator with the original
  identifier, sequence number and payload. Unreachable targets produce no reply
  (the operator's ping simply times out) — honest behaviour, no spoofed success.
- **New `Pinger` trait + `DirectPinger`**: the probe is pluggable like `Dialer`.
  `DirectPinger` sends a real ICMP echo from the agent host over a raw socket
  (`SOCK_RAW`/`IPPROTO_ICMP`, the `CAP_NET_RAW` the agent already needs for TUN
  work), run on a blocking thread. `serve_tun_stream` now takes a pinger
  alongside the dialer; the live agent uses `DirectPinger`.
- Proven by 4 netstack unit tests (echo-request parsing, reply crafting with
  verified IP+ICMP checksums, non-ICMP rejection, and a raw-socket loopback
  probe) and 3 integration tests: a deterministic netstack flow with a mock
  pinger (reply emitted when reachable, silence when not) and a real-kernel
  `ping_through_routed_tun` (a raw ICMP socket pings a TUN-routed address; the
  full device → pump → mux → netstack path reflects the reply). TUN tests skip
  cleanly without CAP_NET_ADMIN/CAP_NET_RAW.

### Added — controller daemon mode (2026-12-24)
- **`vyuh controller --daemon`** (Linux): detaches into the background with the
  classic double-fork (new session, not a session leader, reparented to init),
  redirects stdin to `/dev/null` and stdout/stderr to `--log-file` (default
  `vyuh-controller.log`), and optionally writes `--pid-file` with the daemon's
  process id. Daemonization runs before the Tokio runtime is built, because
  `fork(2)` carries only the calling thread — so `main` no longer uses
  `#[tokio::main]`; it forks while single-threaded, then builds the runtime.
- On non-Linux targets `--daemon` is rejected with a clear error.
- Proven by 3 CLI unit tests (PID file holds the current process id, log opens
  in append mode, and stdout redirection verified in a forked child writing to
  the raw descriptor) plus a live smoke test (shell returns immediately, PPID 1,
  log receives output, `vyuh ctl` reaches the detached daemon).

### Added — remote agent disconnect + `vyuh ctl` operator CLI (2026-12-24)
- **Graceful remote disconnect**: `Controller::disconnect_agent_graceful(id,
  reason)` sends the agent a `ControlMessage::Goodbye` on the control channel
  (bounded by a short timeout, best-effort), then tears the session down. The
  existing abrupt `disconnect_agent` is kept for callers without an async
  runtime; both share one teardown path that closes the agent's tunnels and
  marks it disconnected.
- **Agent honours a graceful disconnect as terminal**: the agent's run-loop now
  distinguishes a dropped connection (reconnect with backoff) from a
  controller-initiated `Goodbye` (operator disconnect) via a new
  `SessionOutcome`. On a Goodbye the agent logs a clean shutdown and stays down
  rather than reconnecting — a meaningful remote disconnect.
- **New `vyuh ctl` operator client**: drives a running controller over its
  mutual-TLS operator channel. Subcommands `agents`, `tunnels`,
  `disconnect <agent>`, `close <tunnel>`; agents/tunnels may be named by full or
  short id. The operator channel disconnect uses the graceful path.
- **`vyuh gen-pki`** now also issues an operator client certificate
  (`operator.pem`/`operator.key`, CN `operator-1`), enables `operator_listen`
  (`127.0.0.1:11701`) in the sample controller config, and prints a ready
  `vyuh ctl` invocation. New `vyuh_transport::issue_operator_cert`.
- Proven by 3 controller unit tests (disconnect/close API error contracts), a
  new `e2e_disconnect_tls` integration test (operator disconnects an agent over
  real TLS; the agent's run-loop returns and does not reconnect), and a live
  binary smoke test (gen-pki → controller → agent → `ctl agents` → `ctl
  disconnect`; agent exits cleanly).

### Added — HTTP CONNECT forward proxy (2026-12-24)
- **New crate `vyuh-http-proxy`**: a standard HTTP `CONNECT` forward-proxy
  server (RFC 9110 §9.3.6), the HTTP-client counterpart of the SOCKS5 proxy.
  It parses the request head, accepts `CONNECT host:port`, replies
  `HTTP/1.1 200 Connection Established`, then relays bytes bidirectionally with
  byte accounting. Supports IPv4/IPv6/domain authorities and optional HTTP
  `Basic` proxy authentication (RFC 7617). Non-`CONNECT` methods are answered
  `405 Method Not Allowed`, malformed requests and bad authorities `400 Bad
  Request`, and upstream failures `502 Bad Gateway` / `504 Gateway Timeout`.
- **Shared egress**: the server is generic over the same
  `vyuh_socks5::Connector` trait the SOCKS5 server uses, so it egresses locally
  with `DirectConnector` or pivots through a remote agent with
  `vyuh_tunnel::TunnelConnector` — no proxy-code change to go remote.
- **CLI `vyuh http-proxy`** (local egress): `--listen` (default
  `127.0.0.1:8080`), optional `--user`/`--pass` for Basic auth.
- Proven by 19 tests: 11 unit (request-head parsing, non-CONNECT rejection,
  authority parsing incl. IPv6, 4xx/5xx response construction, Basic-auth and
  base64 decode), 6 integration over the DirectConnector against a real
  loopback echo (CONNECT relay, 405, two 400s, 502, Basic-auth enforced), and
  2 in-process e2e pivot tests through the mux/agent egress path.

### Added — UDP support: termination + SOCKS5 UDP ASSOCIATE (2026-12-24)
- **Agent-side UDP termination** (`vyuh-tunnel::Netstack`): the userland stack
  now terminates UDP as well as TCP. It binds one smoltcp UDP socket per
  destination endpoint, spawns a per-client relay via `Dialer::dial_udp`,
  preserves datagram boundaries (queue of whole datagrams, not a byte stream),
  and reaps idle flows after a timeout since UDP has no close handshake.
  Proven by a gated kernel-TUN e2e test: an OS UDP datagram routed through the
  TUN is terminated and round-trips against a real UDP echo server.
- **SOCKS5 UDP ASSOCIATE** (`vyuh-socks5`): new pluggable `UdpConnector` /
  `UdpEgress` egress abstraction (mirrors the TCP `Connector`) with
  `DirectUdpConnector` for local egress. `Socks5Server::with_udp(..)` enables it;
  without it, UDP ASSOCIATE is honestly refused with `CommandNotSupported`.
  The server binds a relay socket, returns BND.ADDR/BND.PORT, pins the
  association to the first client source, strips/re-adds the SOCKS5 UDP header,
  drops fragments (FRAG≠0, unsupported), ends on control-connection close, and
  counts UDP datagram bytes separately. Proven by an e2e test with a real
  SOCKS5 UDP client round-tripping a datagram through the relay.
- **Agent-tunneled UDP egress** (`vyuh-tunnel`): `TunnelUdpConnector` implements
  the SOCKS5 `UdpConnector` by carrying datagrams over a single mux stream
  (framed: SOCKS5 address + `u16` length + payload); the agent services the
  `udp:` stream marker with `serve_udp_stream`, opening a per-target host UDP
  socket and framing replies back. `Controller::open_socks5_tunnel` (CLI
  `--auto-socks5`, TUI `t`) now serves both TCP CONNECT and UDP ASSOCIATE
  through the chosen agent. Proven by an in-process e2e pivot test with a real
  SOCKS5 UDP client and a real UDP echo target.
- Test suite: **61 passing** (was 58).

### Added — Port forward / redirector, operator → agent (2026-12-24)
- **`Controller::open_forward_tunnel(agent, listen, target)`**: binds a local TCP
  port on the controller and relays every accepted connection through the agent
  to a fixed `target` (ssh -L style local forward), with live connection and
  byte counters. New `TunnelKind::Forward`.
- **CLI `--auto-forward LISTEN=TARGET`** (repeatable, e.g.
  `127.0.0.1:8080=10.0.0.5:80`): opens the forward once an agent connects.
- Proven by a real-TLS e2e test: a plain TCP client (no SOCKS) hits the
  forwarded port and reaches an echo server through the agent.
- Test suite: **63 passing**.

### Added — Reverse listener + tunnel teardown (2026-12-24)
- **Symmetric mux**: either peer may now receive stream-opens (previously
  agent-only), so the controller can accept agent-initiated streams. New
  `ListenerRequest` channel + `MuxHandle::open_listener`.
- **Reverse listener** (`TunnelMessage::ListenerBind`, agent `serve_listeners`,
  `Controller::open_listener_tunnel`): the agent binds a TCP port on its own
  network and forwards each inbound connection back through the tunnel to an
  operator-side `forward_to` that the controller dials — Ligolo's "listener",
  for catching callbacks on the internal network. Real-TLS e2e test.
- **Tunnel teardown**: `Controller::close_tunnel(id)` aborts a tunnel's tasks
  and drops its resources (a TUN tunnel's device + routes go away);
  `Controller::disconnect_agent(id)` closes an agent's tunnels and drops its
  mux handle to end the session. For the desktop GUI's Close/Terminate controls.
  Real-TLS e2e test (open forward → close → gone, agent count 0).
- Test suite: **64 passing**.

### Added — Agent-to-agent chaining / double pivot (2026-12-24)
- **`Controller::open_agent_chain(via_agent, listen_on_agent)`**: binds a relay
  port on the upstream agent that forwards to the controller's own agent
  listener, so a downstream agent deep in the upstream agent's network — unable
  to reach the controller directly — connects to the upstream agent and is
  relayed in as a normal second agent. Tunnels can then be opened through it to
  reach a further network. Built entirely on the symmetric mux + reverse
  listener; no new protocol. New `generate_dev_pki_multi` for multi-agent labs.
- Proven by a real-TLS e2e test: agent A direct, agent B relayed through A, a
  forward tunnel through B round-trips to an echo server.
- Test suite: **65 passing**.

### Added — Multi-operator team server (2026-12-24)
- New **operator team server**: optional `operator_listen` (config field or
  `--operator-listen`) runs a second mutual-TLS channel so several operators
  share one controller. Operators authenticate with a CA-issued client cert
  whose CN is their identity. New `vyuh-protocol::operator` module defines the
  request/response + event protocol (`OperatorMsg`, `OperatorRequest`,
  `OperatorResponse`, `OperatorEvent`, `AgentView`, `TunnelView`); every request
  maps onto an existing `Controller` method, so the channel grants no extra
  privilege. A broadcast event stream (agent connect/disconnect, tunnel
  open/close, operator join/leave) keeps all operators in sync.
- New `vyuh-controller::OperatorClient` remote client; `generate_dev_pki_multi`
  now also issues operator certs.
- Proven by a real-TLS e2e test: two operators both see the agent, operator #1
  opens a forward tunnel, operator #2 observes the event and lists it, then
  closes it and operator #1 observes the close; the forward round-trips.
- Test suite: **68 passing**.

### Added — Dynamic agent generation (2026-12-24)
- New **`vyuh gen-agent`**: issues a fresh agent identity signed by an existing
  CA (`vyuh-transport::issue_agent_cert`) and writes a self-contained agent
  bundle — one TOML with the controller address and the CA cert + agent cert +
  key embedded inline. Drop the single file on a target and run `vyuh agent`.
- New `AgentConfig.tls_inline` (and `TlsInline`): TLS material carried in the
  config, preferred over file paths via `AgentConfig::resolve_tls()`. `gen-pki`
  now also writes `ca.key` so further agents can be generated later.
- **No obfuscation or packing** is performed — the generated agent is an
  ordinary, inspectable binary input that announces itself over mutual TLS like
  any other agent (per the project's no-evasion spec).
- Real-TLS e2e: a runtime-issued, fully-inline agent registers with its
  generated identity.
- Test suite: **69 passing**.

### Added — Cross-platform standalone agent (2026-12-24)
- New standalone **`vyuh-agent`** binary (in the `vyuh-agent` crate) that depends
  on neither the controller nor the Linux-only TUN/routing crates, so it
  cross-compiles. **Verified**: builds to a real `vyuh-agent.exe` for
  `x86_64-pc-windows-gnu` (mingw-w64) in CI/container.
- `AgentId` now implements `FromStr`; new `vyuh_agent::identity_from_config`
  derives the agent identity from its certificate for both file-path and inline
  (`gen-agent` bundle) configs — the CLI `vyuh agent` now uses it too, so inline
  bundles run without `--id`. Hostname detection falls back to `COMPUTERNAME`
  on Windows.
- macOS: the agent code is portable (same source builds for Windows) but is not
  buildable in the Linux container — `ring` needs an Apple SDK/clang
  cross-toolchain. Build on macOS or with osxcross.

### Added — Start TUN tunnels from the live controller (2026-12-24)
- **`Controller::open_tun_tunnel`**: creates a TUN interface, installs kernel
  routes for the requested networks over netlink, and carries the interface's
  IP packets to the agent, with real per-direction byte counters surfaced as
  tunnel stats.
- **CLI `--auto-tun <cidr,…>` + `--tun-name`**: open a routed TUN tunnel through
  the first connected agent; CIDRs are validated and normalised (unit-tested).
- **Agent identity from certificate**: `vyuh agent` now derives its ID from its
  certificate CN by default (optionally cross-checked against `--id`), so it is
  no longer rejected for an ID/cert mismatch. `gen-pki`/README updated.
- Real-TLS controller test + a two-process smoke test confirm the interface,
  the installed kernel route, and packet carriage.
- Fixed a shutdown hang: the TUN device read loop now exits as soon as its
  consumer channel closes, not only on an explicit stop.

### Added — Agent-side TUN termination (TCP), end-to-end (2026-12-24)
- **Userland network stack** (`vyuh-tunnel::Netstack`, smoltcp in AnyIP mode):
  terminates TCP flows arriving as IP packets. Peeks inbound SYNs to accept
  *any* destination, dynamically creates a listening socket per flow, dials the
  real target via a pluggable `Dialer` (`DirectDialer` in production), and
  relays bytes both ways.
- **Agent wiring** (`serve_tun_stream` + `TUN_DEST` dispatch in `serve_egress`):
  a TUN tunnel stream is terminated by pairing `TunPump` with the `Netstack`.
- **Verified end-to-end against the live kernel** (two gated e2e tests):
  OS → real TUN → netstack → target round-trip, and the full path **over the
  multiplexer** (OS → TUN → pump → mux → agent → target).
- Honest scope: initiating a TUN tunnel from the live controller CLI/TUI is thin
  wiring still to add; UDP termination and bounded per-flow queues are pending.

### Added — TUN packet transport + netlink routing (2026-12-24)
- **TUN packet pump** (`vyuh-tunnel::TunPump`): carries length-framed IP packets
  over a tunnel stream in both directions, with backpressure; oversized packets
  dropped without corrupting framing. Round-trip tested over an in-memory duplex.
- **Real-device bridge** (`vyuh-tun::bridge_device`): bridges a Linux TUN device
  to async packet channels; the read loop is cancellable (non-blocking fd +
  `poll`) so shutdown never hangs on a blocking `read()`. Verified against the
  live kernel — a kernel egress packet reaches the channel.
- **Netlink route backend** (`vyuh-routing::NetlinkBackend`): installs/removes/
  lists kernel IPv4 routes via `rtnetlink` (no `iproute2` dependency), on a
  dedicated connection thread. Verified against the live routing table through
  the `RouteManager` (install → reconcile → list → remove).
- Honest scope: agent-side IP termination (packets → real connections) is still
  pending, so end-to-end routed TUN connectivity is not yet claimed.

### Added — Main dashboard TUI + real agent interface reporting (2026-12-24)
- **Overview rebuilt as a main dashboard**: sessions, the selected agent's
  interfaces, routes (TUN tunnels), SOCKS5 tunnels, and a recent-events log are
  all visible in one screen at once, per the spec's dashboard requirement.
- **`T` key**: an inline, keyboard-only prompt (no mouse, no popup window) to
  open a TUN tunnel for the selected agent — type a route CIDR, Enter to
  confirm, Esc to cancel. Unit-tested (prompt open/type/submit/cancel).
- **Recent-events log**: agent connect/reconnect/stale/disconnect transitions
  and tunnel-open results, timestamped, capped so a long session doesn't grow
  unbounded.
- **Real agent interface enumeration** (`vyuh-agent`): was previously always
  reported empty; now uses the maintained `if-addrs` crate plus sysfs for
  up/MTU state on Linux. Verified against this host's real interfaces.
  Also fixed `hostname()` to read `/proc/sys/kernel/hostname` (the kernel's
  actual hostname) instead of the often-unset `HOSTNAME` env var.
- **Screenshot tooling** (`vyuh-tui` example `screenshot`, plus
  `vyuh_tui::render_snapshot`): renders the live TUI off a real controller +
  agent connected over TLS, with a real SOCKS5 pivot and a real TUN route, to
  verify the actual UI visually rather than describing it.

### Added — Operator tunnel controls (2026-12-24)
- **TUI Tunnels screen** (`3`): lists active tunnels with live per-tunnel stats
  (connection counts, tx/rx bytes).
- **Open a pivot from the TUI**: `t` opens a SOCKS5 tunnel for the selected
  connected agent on an auto-assigned local port, with a status line.
- **Live per-tunnel statistics** wired from the SOCKS5 server into the
  controller's tunnel records (`ActiveTunnel::stats`), verified by test.

### Added — Multi-tunnel engine (2026-12-23)
- **Stream multiplexing (`vyuh-tunnel`):** a `Mux` over the authenticated
  connection with a single writer (owning the sequence number) and a reader
  that demultiplexes control frames, per-stream `Data`, and stream/tunnel
  opens. `TunnelStream` exposes each logical stream as an `AsyncRead +
  AsyncWrite` socket with bounded backpressure.
- **SOCKS5 over a tunnel:** `TunnelConnector` (controller) + `serve_egress`
  (agent) let the unchanged SOCKS5 server egress through a remote agent. The
  agent dials only the controller-specified destination.
- **Protocol v1.1:** added `StreamOpen`, `StreamOpenAck` (+ `StreamResult`) and
  `OpenFailed`; these tunnel messages are now handled (not just defined).
- **Live wiring:** the controller and agent now run their whole session over
  the mux (control plane preserved). `vyuh controller --auto-socks5 <addr>`
  opens a SOCKS5 proxy that pivots through a connected agent.
- Verified end-to-end over real TLS (integration test) and through the actual
  binaries with `curl --socks5` (HTTP 200 through the pivot).

### Added — TUN + routing (2026-12-23)
- **TUN interface management (`vyuh-tun`, Linux):** create and configure a real
  TUN device via `/dev/net/tun` and interface ioctls (MTU, IPv4 address,
  bring-up), with automatic teardown on drop and a clear privilege diagnostic.
  Verified with a real device against sysfs; the test skips gracefully without
  `CAP_NET_ADMIN`.
- **Route manager (`vyuh-routing`):** operator-configured routes with overlap
  conflict detection, install-state reconciliation against the OS table (drift
  detection), and cleanup — behind a `RouteBackend` trait, with reachability
  kept strictly separate from configuration and install state. Tested against an
  in-memory backend. The netlink OS backend is deferred to land with the tunnel
  engine (iproute2 is not assumed present).

### Added — Security hardening + SOCKS5 (2026-12-23)
- **Agent identity ⇄ certificate binding:** the controller now extracts the
  leaf client-certificate Common Name and rejects the connection
  (`CertificateMismatch`) unless it equals the `AgentId` asserted in `Hello`.
  New `vyuh-transport::leaf_common_name` (x509-parser) and an e2e regression
  test.
- **Cryptographic session nonce:** the agent now fills `Hello.nonce` from the
  `ring` system CSPRNG.
- **SOCKS5 server (`vyuh-socks5`):** method negotiation (no-auth and RFC 1929
  username/password), `CONNECT` for IPv4/IPv6/domain targets, correct reply-code
  mapping, and bidirectional relay with byte accounting, all behind a pluggable
  `Connector`. `DirectConnector` provides working local egress today; an
  agent-tunneled connector will implement the same trait later. `BIND`/`UDP
  ASSOCIATE` return "command not supported".
- **`vyuh socks5` subcommand:** runs a standalone SOCKS5 proxy (local egress),
  optionally with username/password auth. Verified end-to-end with `curl
  --socks5` (HTTP 200 through the proxy).

### Added — Foundation milestone (2026-12-23)
- Cargo workspace with 15 focused crates (core, protocol, transport, config,
  controller, agent, monitoring, tunnel, socks5, tun, routing, topology, tui,
  cli) plus `docs/`, `tests/`, `scripts/`, `packaging/`.
- `vyuh-core`: strongly-typed IDs, protocol-version policy, shared error enum,
  agent/interface metadata.
- `vyuh-protocol`: `Frame` with per-connection sequence numbers; control-plane
  messages (Hello/HelloAck/AuthReject/Heartbeat/MetadataUpdate/Goodbye);
  tunnel-message types (defined, data plane not yet handled); postcard codec
  with a 16 MiB frame cap.
- `vyuh-transport`: mutually-authenticated TLS (rustls) for controller and
  agent; development PKI generation; `FramedConn` with sequence validation.
- `vyuh-config`: TOML controller/agent configuration with validation.
- `vyuh-controller`: TLS accept loop, protocol handshake, concurrent agent
  registry with labels/groups/status, heartbeat servicing, stale-session sweep,
  synchronous query API.
- `vyuh-agent`: outbound connect, registration, heartbeat loop, bounded
  exponential-backoff reconnect.
- `vyuh-tui`: Ratatui/Crossterm operator UI with Overview and Agents screens, a
  restrained dark theme and a monochrome fallback.
- `vyuh` CLI with `gen-pki`, `controller`, `agent`, and `tui` subcommands; the
  branded banner (tool name `vyuh` with the Sanskrit tagline on the next line).
- Subsystem scaffolding with real, tested logic where safe: SOCKS5 greeting
  parsing, CIDR conflict detection, topology graph + ASCII render, monitoring
  data model, TUN privilege probe.
- Automated end-to-end handshake tests and a manual smoke-test record.

### Known gaps
See `DEVELOPMENT_STATUS.md` and `SECURITY.md` — notably the tunnel data plane,
SOCKS5/TUN/routing engines, agent identity⇄certificate binding, and a
cryptographic session nonce are not yet implemented.
