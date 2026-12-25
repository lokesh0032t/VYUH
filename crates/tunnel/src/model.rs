//! Tunnel lifecycle domain types, shared with the controller, monitoring, and
//! TUI.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use vyuh_core::{AgentId, TunnelId};

/// High-level lifecycle state of a tunnel. A tunnel is only `Active` once the
/// data path has been established — never merely because it was requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TunnelState {
    Requested,
    Opening,
    Active,
    Degraded,
    Closing,
    Closed,
    Failed,
}

/// The kind of tunnel (mirrors `vyuh_protocol::TunnelKind` at the domain layer
/// so this type stays independent of the wire format).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TunnelKind {
    Socks5,
    Tun,
}

/// Descriptor of a tunnel instance as tracked by the controller.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TunnelDescriptor {
    pub id: TunnelId,
    pub agent_id: AgentId,
    pub kind: TunnelKind,
    pub state: TunnelState,
    pub created_at: SystemTime,
    /// Local endpoint string (e.g. "127.0.0.1:1080" for SOCKS5) once bound.
    pub local_endpoint: Option<String>,
}
