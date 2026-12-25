//! `vyuh-transport` — mutually-authenticated TLS transport and framing.
//!
//! Responsibilities:
//! * Build rustls server/client configurations that require **mutual**
//!   certificate authentication against a shared CA ([`tls`]).
//! * Generate a development PKI (CA + controller + agent certificates) so an
//!   operator can stand up a lab quickly ([`pki`]).
//! * Wrap an established TLS stream in a [`FramedConn`] that reads and writes
//!   `vyuh-protocol` frames with in-session sequence checking ([`conn`]).
//!
//! The transport layer deliberately knows nothing about agents, tunnels, or
//! the TUI — it moves authenticated frames and nothing more.

pub mod conn;
pub mod identity;
pub mod pki;
pub mod tls;

pub use conn::{FramedConn, TransportError};
pub use identity::leaf_common_name;
pub use pki::{
    generate_dev_pki, generate_dev_pki_multi, issue_agent_cert, issue_operator_cert, DevAgent,
    DevOperator, DevPki, DevPkiMulti, IssuedAgent,
};
pub use tls::{client_config, server_config, TlsError};
