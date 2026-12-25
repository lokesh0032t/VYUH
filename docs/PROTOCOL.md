# Vyuh Wire Protocol

Version: **1.1** (`vyuh_core::PROTOCOL_VERSION`).

This document specifies the controller<->agent protocol as currently
implemented. As of v1.1 the tunnel data plane is implemented; see
`docs/TUNNELS.md` for the engine design.

## Transport

All protocol traffic rides inside a single mutually-authenticated TLS session
established by `vyuh-transport` (rustls, TLS 1.2/1.3, `ring` provider). The agent
connects out to the controller; both present certificates issued by a shared CA.

## Framing

On top of TLS, messages use length-delimited framing:

```
+--------------------+-------------------------------+
| u32 length (BE)    | postcard-encoded Frame body   |
+--------------------+-------------------------------+
```

- The length prefix is a big-endian `u32`.
- The body is a [`postcard`]-serialized `Frame`.
- Maximum body length is **16 MiB** (`MAX_FRAME_LEN`); larger frames are rejected
  to bound memory use.

## Frame

```rust
struct Frame {
    seq: u64,          // per-connection, per-direction, starts at 0
    payload: Payload,  // Control(..) | Tunnel(..)
}
```

### Sequence numbers & replay

Each side numbers the frames it sends starting at 0 and incrementing by 1. The
receiver rejects any frame whose `seq` is not the next expected value
(`TransportError::Sequence`). This detects in-session reordering or duplication.
Cross-session replay is already prevented by the TLS session; the sequence number
is additionally the hook for future datagram transports.

## Control messages

| Message | Direction | Handled? | Purpose |
|---------|-----------|----------|---------|
| `Hello` | agent → controller | yes | First frame; carries protocol version, `AgentId`, metadata, and a 128-bit session nonce |
| `HelloAck` | controller → agent | yes | Accept; returns `SessionId`, controller version, heartbeat interval |
| `AuthReject` | controller → agent | yes | Reject with a machine-readable reason |
| `Heartbeat { token }` | either | yes | Liveness probe |
| `HeartbeatAck { token }` | either | yes | Echoes the token |
| `RefreshInterfaces` | controller → agent | yes (returns empty inventory for now) | Request fresh interface metadata |
| `MetadataUpdate(meta)` | agent → controller | yes | Updated metadata |
| `Goodbye { reason }` | either | yes | Graceful session end |

### Handshake sequence

```
agent                             controller
  | --- TCP connect ----------------> |
  | <== mutual TLS handshake =======> |   (both certs verified against CA)
  | --- Hello(ver, id, meta, nonce) ->|
  |                                   |  version check + registry insert
  | <-- HelloAck(session, ver, hb) ---|   (or AuthReject)
  | --- Heartbeat/MetadataUpdate ---->|
  | <-- HeartbeatAck -----------------|
  ...
  | --- Goodbye ---------------------> |   (or connection drop)
```

### Version negotiation

`ProtocolVersion { major, minor }`. Policy (`vyuh_core::version`):
- **Different `major`** → `Incompatible`; the controller sends `AuthReject`.
- **Same `major`, different `minor`** → `Degraded`; the connection proceeds and
  a warning is logged (the newer side must degrade gracefully).
- **Identical** → `Exact`.

### AuthReject reasons

`VersionIncompatible`, `UnknownAgent`, `CertificateMismatch`, `DuplicateSession`,
`ControllerFull`.

## Tunnel messages (implemented in v1.1)

Handled by the multiplexer (`vyuh_tunnel::Mux`); see `docs/TUNNELS.md`.

| Message | Purpose |
|---------|---------|
| `Open { tunnel_id, kind }` | Controller asks the agent to open a tunnel (`Socks5` or `Tun`) |
| `Opened { tunnel_id }` | Agent confirms the tunnel is open |
| `OpenFailed { tunnel_id, error }` | Agent could not open the tunnel |
| `StreamOpen { tunnel_id, stream_id, dest }` | Open a logical stream to `dest` (`host:port`), egressing from the agent |
| `StreamOpenAck { tunnel_id, stream_id, result }` | Agent's result (`Ok`/`Error`) for a stream open |
| `Data { tunnel_id, stream_id, bytes }` | Multiplexed data chunk for a logical stream (≤64 KiB) |
| `StreamClose { tunnel_id, stream_id }` | Close one logical stream |
| `Close { tunnel_id }` | Tear down a tunnel and all its streams |

`TUN`-kind tunnels are accepted at the control level, but IP-packet carriage
over a stream is not yet implemented (see `DEVELOPMENT_STATUS.md`).

## Protocol change policy

Any change to these messages must bump `PROTOCOL_VERSION` (minor for additive,
major for breaking) and be recorded here and in `CHANGELOG.md`.
