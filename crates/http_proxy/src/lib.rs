//! `vyuh-http-proxy` — an HTTP `CONNECT` forward-proxy server (RFC 9110 §9.3.6,
//! formerly RFC 7231 §4.3.6).
//!
//! The server terminates HTTP proxy clients, accepts the `CONNECT` method to
//! establish a TCP tunnel to the requested `host:port`, replies
//! `HTTP/1.1 200 Connection Established`, and then relays bytes in both
//! directions. This is the same category of feature as the CONNECT handler in
//! tinyproxy or Squid: a plain forward proxy for arbitrary TCP (most commonly
//! HTTPS), complementing the SOCKS5 proxy already in the framework.
//!
//! Like [`vyuh_socks5`], the server is written entirely against the pluggable
//! [`vyuh_socks5::Connector`] egress trait, which is deliberately shared:
//!
//! * [`vyuh_socks5::DirectConnector`] dials the target directly from the host
//!   running the server (local egress). This makes the proxy fully usable and
//!   testable on its own.
//! * `vyuh_tunnel::TunnelConnector` implements the same trait to egress through
//!   a remote agent over the Vyuh tunnel data plane. No change to the proxy
//!   code is required to pivot through an agent — the egress is just a
//!   different `Connector`.
//!
//! Implemented: request-head parsing, `CONNECT` to IPv4/IPv6/domain
//! authorities, optional `Basic` proxy authentication (RFC 7617), correct 2xx
//! success and 4xx/5xx error responses, and bidirectional relay with byte
//! accounting. Non-`CONNECT` methods are answered `405 Method Not Allowed`
//! (this is a CONNECT-only tunnel proxy, not a general request-forwarding
//! proxy).

pub mod proto;
pub mod server;

pub use proto::{parse_authority, parse_head, RequestHead, Status};
pub use server::{AuthConfig, HttpProxyError, HttpProxyServer, HttpProxyStats};

// Re-export the shared egress abstraction so callers can build a server
// without depending on `vyuh-socks5` by name.
pub use vyuh_socks5::{Connector, DirectConnector, TargetAddr, Upstream};
