//! Protocol message definitions.

use serde::{Deserialize, Serialize};
use vyuh_core::{AgentId, AgentMetadata, ProtocolVersion, SessionId, TunnelId};

/// The outermost frame exchanged on the wire. Every frame carries a
/// per-connection monotonically increasing sequence number used for
/// in-session replay/reorder detection.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame {
    /// Monotonic sequence number, starting at 0 for the first frame each side
    /// sends on a connection.
    pub seq: u64,
    pub payload: Payload,
}

impl Frame {
    pub fn control(seq: u64, msg: ControlMessage) -> Self {
        Frame {
            seq,
            payload: Payload::Control(msg),
        }
    }

    pub fn tunnel(seq: u64, msg: TunnelMessage) -> Self {
        Frame {
            seq,
            payload: Payload::Tunnel(msg),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Payload {
    Control(ControlMessage),
    Tunnel(TunnelMessage),
}

/// Control-plane messages. These drive the session lifecycle and are fully
/// handled by the current controller/agent skeleton.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ControlMessage {
    /// Sent by the agent immediately after the TLS handshake completes.
    Hello(Hello),
    /// Controller's response accepting the agent into the registry.
    HelloAck(HelloAck),
    /// Controller's response rejecting the connection.
    AuthReject(AuthReject),
    /// Liveness probe. Either side may send; the peer replies with
    /// [`ControlMessage::HeartbeatAck`] echoing the token.
    Heartbeat { token: u64 },
    /// Reply to a heartbeat.
    HeartbeatAck { token: u64 },
    /// Request to refresh the agent's reported interface inventory.
    RefreshInterfaces,
    /// Agent's updated metadata (also sent unsolicited on change).
    MetadataUpdate(AgentMetadata),
    /// Graceful shutdown notice from either side.
    Goodbye { reason: String },
}

/// The agent's opening message. `nonce` is a fresh random value used as part
/// of the per-session replay-protection scheme.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_version: ProtocolVersion,
    /// The stable agent identity (also asserted by the client certificate;
    /// the controller cross-checks the two).
    pub agent_id: AgentId,
    pub metadata: AgentMetadata,
    /// Random 128-bit nonce for this session.
    pub nonce: [u8; 16],
}

/// Controller acceptance. Carries the session id the controller assigned and
/// the controller's own protocol version so the agent can detect degraded
/// compatibility.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HelloAck {
    pub session_id: SessionId,
    pub controller_version: ProtocolVersion,
    /// Heartbeat interval the controller expects, in seconds.
    pub heartbeat_interval_secs: u64,
}

/// Controller rejection with a machine-readable reason.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthReject {
    pub reason: AuthRejectReason,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthRejectReason {
    VersionIncompatible,
    UnknownAgent,
    CertificateMismatch,
    DuplicateSession,
    ControllerFull,
}

/// Tunnel-plane messages.
///
/// NOTE: these types are defined and (de)serializable so the rest of the
/// system can be built against them, but the controller/agent data-plane
/// handlers for them are not implemented in the current skeleton. See
/// `DEVELOPMENT_STATUS.md` — the multi-tunnel engine is a later milestone.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TunnelMessage {
    /// Controller asks the agent to open a tunnel of the given kind. A tunnel
    /// is the logical container for many multiplexed streams egressing through
    /// one agent.
    Open {
        tunnel_id: TunnelId,
        kind: TunnelKind,
    },
    /// Agent acknowledges a tunnel is open.
    Opened { tunnel_id: TunnelId },
    /// Agent could not open the tunnel.
    OpenFailed { tunnel_id: TunnelId, error: String },
    /// Controller asks the agent to open a logical stream that connects to
    /// `dest` (a `host:port` string) and egresses from the agent host.
    StreamOpen {
        tunnel_id: TunnelId,
        stream_id: u32,
        dest: String,
    },
    /// Agent's result for a [`TunnelMessage::StreamOpen`].
    StreamOpenAck {
        tunnel_id: TunnelId,
        stream_id: u32,
        result: StreamResult,
    },
    /// A multiplexed data chunk for a logical stream within a tunnel.
    Data {
        tunnel_id: TunnelId,
        stream_id: u32,
        bytes: Vec<u8>,
    },
    /// Close one logical stream (half/full close signalled by direction).
    StreamClose { tunnel_id: TunnelId, stream_id: u32 },
    /// Tear down an entire tunnel and all its streams.
    Close { tunnel_id: TunnelId },
    /// Controller asks the agent to bind a TCP **listener** on `listen` (an
    /// address on the agent's network) and, for each inbound connection, open a
    /// stream back to the controller whose `dest` is `forward_to` (a target
    /// reachable from the controller). This is the reverse of `StreamOpen`: the
    /// agent accepts and the controller dials.
    ListenerBind {
        tunnel_id: TunnelId,
        listen: String,
        forward_to: String,
    },
}

/// Result of an attempt to open a logical stream on the agent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum StreamResult {
    Ok,
    Error(String),
}

/// The kind of tunnel a session provides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TunnelKind {
    /// A SOCKS5 proxy fronted on the controller, egressing via the agent.
    Socks5,
    /// A routed TUN interface on the controller, egressing via the agent.
    Tun,
    /// A local port forward: the controller binds a local port and relays each
    /// connection to a fixed target reachable from the agent (ssh -L style).
    Forward,
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyuh_core::{Platform, PROTOCOL_VERSION};

    fn sample_meta() -> AgentMetadata {
        AgentMetadata {
            hostname: "host".into(),
            platform: Platform::detect(),
            agent_version: "0.1.0".into(),
            interfaces: vec![],
        }
    }

    #[test]
    fn hello_frame_round_trips() {
        let hello = Hello {
            protocol_version: PROTOCOL_VERSION,
            agent_id: AgentId::new(),
            metadata: sample_meta(),
            nonce: [7u8; 16],
        };
        let frame = Frame::control(0, ControlMessage::Hello(hello));
        let bytes = crate::encode_frame(&frame).unwrap();
        let (back, _) = crate::decode_frame(&bytes).unwrap();
        assert_eq!(back.seq, 0);
        assert!(matches!(
            back.payload,
            Payload::Control(ControlMessage::Hello(_))
        ));
    }
}
