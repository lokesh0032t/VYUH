# Vyuh Multi-Tunnel Engine

This document describes the tunnel data plane: how many logical streams are
multiplexed over one authenticated controller↔agent connection, and how a
SOCKS5 proxy on the controller egresses through a remote agent.

## Concepts

* **Connection** — one mutually-authenticated TLS link between the controller
  and one agent.
* **Tunnel** — a logical container on a connection, with a kind (`Socks5` or
  `Tun`) and a `TunnelId`. One connection can host several tunnels.
* **Stream** — one multiplexed byte stream within a tunnel, identified by a
  `stream_id`. For a SOCKS5 tunnel, each client `CONNECT` is one stream.

## The mux (`vyuh_tunnel::Mux`)

One `Mux` owns the connection's byte stream (a TLS stream in production, an
in-memory duplex in tests — the engine is transport-agnostic). It runs two
tasks:

* **Writer** — the sole writer; drains a bounded channel of frames, assigns the
  monotonic per-connection sequence number, and writes to the socket.
* **Reader** — reads frames, validates the sequence, and demultiplexes:
  * `Control(..)` → the control channel (heartbeats/handshake still flow here,
    so the control plane shares the connection);
  * `Data{tunnel,stream,..}` → the per-stream inbound channel;
  * `StreamOpen` (agent side) → the incoming-streams channel;
  * `StreamOpenAck` / `Opened` / `OpenFailed` → completes the matching pending
    open;
  * `StreamClose` / `Close` → drops the stream(s).

Backpressure: the writer channel and each inbound stream channel are bounded, so
a slow consumer slows the far-side writer. (Per-stream head-of-line coupling on
the single reader is a known simplification — see `DEVELOPMENT_STATUS.md`.)

A `MuxHandle` (`Send + Sync + Clone`) is used by other tasks to open tunnels and
streams and to send control messages; the `Mux` itself keeps the receivers.

## Streams as sockets (`TunnelStream`)

`TunnelStream` implements `AsyncRead + AsyncWrite`. Reads pull from the stream's
inbound channel; writes wrap bytes into `Data` frames (capped at 64 KiB each);
shutdown emits `StreamClose`. Because it is a normal async byte stream, existing
code — notably the SOCKS5 server — uses it unchanged.

## Opening a tunnel and a stream

```
controller                                   agent
   | -- Open{tunnel, Socks5} ----------------> |
   | <------------------ Opened{tunnel} ------- |   (agent auto-accepts)
   |                                            |
   | -- StreamOpen{tunnel, s, "host:port"} ---> |
   |                                 dial host:port
   | <-------- StreamOpenAck{tunnel, s, Ok} --- |   (or Error -> SOCKS5 reply)
   | == Data{tunnel, s, ..} <==================> |   (relayed both ways)
   | -- StreamClose{tunnel, s} ---------------> |
```

The agent dials **only** the destination the controller specifies — it performs
no scanning or target selection of its own.

## SOCKS5 over a tunnel

The controller side wraps the mux in a `TunnelConnector`, which implements
`vyuh_socks5::Connector`: each SOCKS5 `CONNECT` calls `open_stream` and returns
the resulting `TunnelStream` as the upstream. The agent side runs
`serve_egress`, which accepts each `StreamOpen`, dials the target, and relays.

Result: `vyuh controller --auto-socks5 127.0.0.1:1080` plus a connected agent
gives a working SOCKS5 proxy whose traffic egresses from the agent host. This
path is verified end-to-end over real TLS (see `TEST_RESULTS.md`), including a
`curl --socks5` returning HTTP 200 through the pivot.

## What is not done yet

* TUN packets are not yet carried over a tunnel (the TUN device and the mux both
  exist; the glue that forwards IP packets as streams/datagrams is pending).
* The netlink route backend that installs OS routes toward a TUN tunnel.
* Operator lifecycle controls (close/inspect a tunnel from the TUI), per-tunnel
  live statistics, and resource limits per tunnel.
* UDP ASSOCIATE.

See `DEVELOPMENT_STATUS.md` for the authoritative status.
