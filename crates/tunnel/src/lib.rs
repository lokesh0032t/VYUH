//! `vyuh-tunnel` — the multi-tunnel engine.
//!
//! Multiplexes many logical byte streams over a single authenticated
//! controller↔agent connection ([`mux`]), exposes each as an
//! `AsyncRead + AsyncWrite` [`TunnelStream`], services egress on the agent
//! ([`serve_egress`]), and bridges the controller side into the SOCKS5 server
//! via [`TunnelConnector`].
//!
//! The data plane is transport-agnostic: it runs over any
//! `AsyncRead + AsyncWrite` stream, so it is exercised end-to-end in tests over
//! an in-memory duplex and runs over TLS in production.
//!
//! See `docs/TUNNELS.md` for the design and `DEVELOPMENT_STATUS.md` for what is
//! wired into the live binaries.

pub mod agent;
pub mod controller;
pub mod error;
pub mod model;
pub mod mux;
pub mod netstack;
pub mod stream;
pub mod tun_pump;
pub mod udp_frame;

pub use agent::{
    serve_egress, serve_listeners, serve_tun_stream, serve_udp_stream, TUN_DEST, UDP_DEST,
};
pub use controller::{TunnelConnector, TunnelUdpConnector};
pub use error::TunnelError;
pub use model::{TunnelDescriptor, TunnelKind, TunnelState};
pub use mux::{IncomingStream, ListenerRequest, Mux, MuxHandle, Role};
pub use netstack::{DirectDialer, DirectPinger, Dialer, Netstack, Pinger};
pub use stream::TunnelStream;
pub use tun_pump::{TunPump, MAX_PACKET};
