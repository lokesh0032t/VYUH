# Vyuh Architecture

This document describes the component structure of Vyuh and the principles that
govern it. It reflects the **current** code; sections describing not-yet-built
behaviour are explicitly marked and cross-referenced to `DEVELOPMENT_STATUS.md`.

## Design principles

1. **Networking is independent of the TUI.** The TUI reads a controller only
   through a synchronous query API (`Controller::snapshot`). It performs no
   transport work. The controller and agent compile and run with no UI.
2. **Platform-specific logic is isolated.** TUN and OS routing live in their own
   crates (`vyuh-tun`, `vyuh-routing`) behind `cfg`-gated code.
3. **One source of truth for the domain model.** Identifiers, versioning,
   errors, and metadata live in `vyuh-core` with no async/networking deps.
4. **Honest state.** A tunnel is never reported `Active`, and a route is never
   reported reachable, merely because it was requested or configured. Status
   reflects measured facts only.
5. **Security is a first-class requirement**, not a wrapper. See `SECURITY.md`.

## Crate graph

```
          vyuh-core  (ids, versioning, errors, metadata — no deps)
             ^
             |  used by everything
             |
     +-------+------------------------------------------------+
     |               |              |            |            |
 vyuh-protocol   vyuh-config   vyuh-monitoring  vyuh-tunnel  vyuh-socks5 / tun / routing / topology
     ^                                             (domain types; engines staged)
     |
 vyuh-transport  (mTLS via rustls, dev PKI, framed connection)
     ^
     +----------------+
     |                |
 vyuh-controller   vyuh-agent
     ^                ^
     |                |
 vyuh-tui             |
     ^                |
     +-------+--------+
             |
          vyuh-cli  (the `vyuh` binary: controller / agent / tui / gen-pki)
```

### Crate responsibilities

| Crate | Responsibility | Status |
|-------|----------------|--------|
| `vyuh-core` | IDs (`AgentId`/`SessionId`/`TunnelId`), protocol version policy, `CoreError`, agent/interface metadata | Implemented |
| `vyuh-protocol` | Frame definition, control/tunnel messages, postcard codec, length framing contract | Control plane implemented; tunnel messages defined, data plane not wired |
| `vyuh-transport` | rustls mutual-TLS server/client config, development PKI, `FramedConn` with sequence checking | Implemented |
| `vyuh-config` | TOML controller/agent config + validation | Implemented |
| `vyuh-controller` | Accept loop, handshake, agent registry, heartbeats, stale sweep, query API | Control plane implemented |
| `vyuh-agent` | Connect, register, heartbeat, reconnect with bounded backoff | Implemented |
| `vyuh-monitoring` | Stats/event/health data model | Types implemented; collection partial |
| `vyuh-tunnel` | Tunnel lifecycle state model | Types only (engine staged) |
| `vyuh-socks5` | SOCKS5 constants + greeting parse | Parsing only (server staged) |
| `vyuh-tun` | TUN config + privilege probe | Types + probe (device creation staged) |
| `vyuh-routing` | Route model + CIDR conflict detection | Model + overlap logic (OS install staged) |
| `vyuh-topology` | Topology graph + ASCII render | Implemented (graph fed from live state as sources land) |
| `vyuh-tui` | Ratatui/Crossterm operator UI | Overview + Agents screens implemented |
| `vyuh-cli` | The `vyuh` binary | Implemented for current subcommands |

## Component model

### Controller
The central management component. It:
- terminates mutually-authenticated TLS connections from agents;
- performs the handshake (version negotiation, registration);
- maintains the agent registry (status, heartbeat, metadata, labels/groups);
- services heartbeats and detects stale sessions;
- exposes `snapshot()` for read-only consumers (CLI/TUI).

Each connection is handled on its own Tokio task, so one agent cannot block
others. The registry uses a short-critical-section mutex.

**Staged:** tunnel coordination, route configuration, audit-event persistence.

### Agent
A lightweight executable that connects out to the controller, authenticates with
its client certificate, registers, and maintains liveness. It reconnects with
bounded exponential backoff. It performs no stealth/persistence behaviour.

**Staged:** interface enumeration, tunnel data path.

### Transport
`FramedConn` moves `vyuh-protocol` frames over any `AsyncRead + AsyncWrite`
stream (a TLS stream in production, an in-memory duplex in tests). It enforces a
per-connection monotonic sequence number for in-session reorder/duplication
detection. Cross-session replay is prevented by TLS.

### TUI
Independent of networking. A blocking Ratatui render loop polls `snapshot()` and
renders. It handles terminal resize automatically and uses a restrained dark
palette with a monochrome fallback.

## Concurrency and reliability

- Tokio multi-threaded runtime; per-connection tasks.
- Bounded resource use: a configurable `max_agents` limit; a 16 MiB hard cap on
  any single frame to bound allocation from a hostile/corrupt peer.
- Graceful teardown: on disconnect the registry marks the agent `Disconnected`
  rather than dropping its record, so the operator still sees it.

## Future evolution

The tunnel engine will multiplex logical streams over the existing authenticated
connection using the already-defined `TunnelMessage` variants, with the SOCKS5
front-end and TUN egress built on top. See `DEVELOPMENT_STATUS.md` for the order
of work.
