//! `vyuh-socks5` — a SOCKS5 proxy server (RFC 1928).
//!
//! The server terminates SOCKS5 client connections and forwards `CONNECT`
//! streams through a pluggable [`Connector`]. This separation is deliberate:
//!
//! * [`connector::DirectConnector`] dials the target directly from the host
//!   running the server. This makes the SOCKS5 implementation fully usable and
//!   testable today, and is the correct behaviour when the egress point is the
//!   local host.
//! * A future agent-backed connector will implement the same trait to egress
//!   through a remote agent over the Vyuh tunnel data plane (tracked in
//!   `DEVELOPMENT_STATUS.md`). No change to the SOCKS5 code is required when it
//!   lands.
//!
//! Implemented: method negotiation (no-auth and username/password), the
//! `CONNECT` command for IPv4/IPv6/domain targets, correct reply codes, and
//! bidirectional relay with byte accounting. `BIND` and `UDP ASSOCIATE` are
//! answered with "command not supported" (UDP associate is evaluated for a
//! later milestone).

pub mod connector;
pub mod proto;
pub mod server;

pub use connector::{
    Connector, DirectConnector, DirectUdpConnector, UdpConnector, UdpEgress, Upstream,
};
pub use proto::{AuthMethod, Command, Reply, TargetAddr};
pub use server::{AuthConfig, Socks5Error, Socks5Server, Socks5Stats};

/// SOCKS protocol version byte.
pub const VERSION: u8 = 0x05;
