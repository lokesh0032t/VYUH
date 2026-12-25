//! `vyuh-protocol` — the controller<->agent wire protocol.
//!
//! # Framing
//!
//! Every message travels inside the already-authenticated, already-encrypted
//! TLS stream established by `vyuh-transport`. On top of TLS we use simple
//! length-delimited framing: a big-endian `u32` length prefix followed by a
//! `postcard`-encoded [`Frame`]. The transport crate owns the codec; this
//! crate owns the message types and their encoding.
//!
//! # Message categories
//!
//! * **Control** ([`ControlMessage`]) — handshake, heartbeats, shutdown,
//!   errors. Implemented in the current skeleton.
//! * **Tunnel** ([`TunnelMessage`]) — tunnel lifecycle and data-plane
//!   multiplexing. Types are defined so the controller/agent and TUI can be
//!   built against a stable surface; the data-plane handlers are not wired up
//!   yet and are tracked in `DEVELOPMENT_STATUS.md`.
//!
//! # Replay protection
//!
//! The handshake exchanges random nonces ([`Hello::nonce`]) and every frame
//! carries a monotonically increasing [`Frame::seq`]. The sequence check is
//! enforced per-connection by the transport layer. Because frames ride inside
//! a single TLS session, cross-session replay is already prevented by TLS;
//! the sequence number additionally detects in-session reordering/duplication
//! bugs and is the hook for future datagram transports.

pub mod codec;
pub mod message;
pub mod operator;

pub use codec::{decode_frame, encode_frame, ProtocolCodecError, MAX_FRAME_LEN};
pub use operator::{
    decode_operator, encode_operator, AgentView, OperatorEvent, OperatorMsg, OperatorRequest,
    OperatorResponse, TunnelView, OPERATOR_PROTOCOL,
};
pub use message::{
    AuthReject, ControlMessage, Frame, Hello, HelloAck, StreamResult, TunnelKind, TunnelMessage,
};
