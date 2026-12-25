//! Operator team-server protocol.
//!
//! A second control channel, distinct from the agent protocol, lets multiple
//! authenticated operators share one controller. Operators connect over the
//! same mutual-TLS CA on a separate listener and exchange request/response
//! messages plus a server-pushed event stream. Framing matches [`crate::codec`]:
//! a 4-byte big-endian length prefix followed by a `postcard`-encoded message.

use serde::{Deserialize, Serialize};
use vyuh_core::{AgentId, TunnelId};

use crate::codec::{ProtocolCodecError, MAX_FRAME_LEN};

/// Operator protocol identifier, exchanged in the opening handshake so a
/// version mismatch is reported cleanly instead of failing to deserialize.
pub const OPERATOR_PROTOCOL: &str = "vyuh-operator/1";

/// A single message on the operator channel.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum OperatorMsg {
    /// First message from the operator client after the TLS handshake.
    Hello {
        protocol: String,
        operator_name: String,
    },
    /// Controller accepts the operator.
    Welcome {
        operator_id: String,
        controller_version: String,
    },
    /// Controller refuses the operator (version mismatch, etc.).
    Rejected { reason: String },
    /// An operator request, tagged with a client-chosen id for correlation.
    Request { id: u64, req: OperatorRequest },
    /// The controller's reply to the request carrying the same id.
    Response { id: u64, res: OperatorResponse },
    /// A server-pushed event (not correlated to any request).
    Event(OperatorEvent),
}

/// What an operator can ask the controller to do. Every action maps onto an
/// existing `Controller` method — the operator channel adds no new privilege.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum OperatorRequest {
    ListAgents,
    ListTunnels,
    OpenSocks5 { agent: AgentId, listen: String },
    OpenForward { agent: AgentId, listen: String, target: String },
    OpenListener { agent: AgentId, listen_on_agent: String, forward_to: String },
    OpenChain { via_agent: AgentId, listen_on_agent: String },
    CloseTunnel { tunnel: TunnelId },
    DisconnectAgent { agent: AgentId },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum OperatorResponse {
    Agents(Vec<AgentView>),
    Tunnels(Vec<TunnelView>),
    Opened { tunnel: TunnelId, local_endpoint: String },
    Ok,
    Error { message: String },
}

/// A flattened, serializable view of one agent for operator clients.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentView {
    pub agent_id: AgentId,
    pub hostname: String,
    pub os: String,
    pub status: String,
    pub address: String,
    pub tunnels: u32,
}

/// A flattened, serializable view of one tunnel for operator clients.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TunnelView {
    pub tunnel_id: TunnelId,
    pub agent_id: AgentId,
    pub kind: String,
    pub local_endpoint: String,
}

/// Fan-out notifications so every connected operator sees the same live state.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum OperatorEvent {
    AgentConnected { agent_id: AgentId, hostname: String },
    AgentDisconnected { agent_id: AgentId },
    TunnelOpened { tunnel_id: TunnelId, agent_id: AgentId, kind: String },
    TunnelClosed { tunnel_id: TunnelId },
    OperatorJoined { operator: String },
    OperatorLeft { operator: String },
}

/// Encode one operator message with a 4-byte big-endian length prefix.
pub fn encode_operator(msg: &OperatorMsg) -> Result<Vec<u8>, ProtocolCodecError> {
    let body =
        postcard::to_stdvec(msg).map_err(|e| ProtocolCodecError::Serialize(e.to_string()))?;
    if body.len() > MAX_FRAME_LEN {
        return Err(ProtocolCodecError::TooLong {
            len: body.len(),
            max: MAX_FRAME_LEN,
        });
    }
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decode one length-prefixed operator message from the front of `buf`.
pub fn decode_operator(buf: &[u8]) -> Result<(OperatorMsg, usize), ProtocolCodecError> {
    if buf.len() < 4 {
        return Err(ProtocolCodecError::Incomplete {
            needed: 4,
            have: buf.len(),
        });
    }
    let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if len > MAX_FRAME_LEN {
        return Err(ProtocolCodecError::TooLong {
            len,
            max: MAX_FRAME_LEN,
        });
    }
    let end = 4 + len;
    if buf.len() < end {
        return Err(ProtocolCodecError::Incomplete {
            needed: end,
            have: buf.len(),
        });
    }
    let msg: OperatorMsg = postcard::from_bytes(&buf[4..end])
        .map_err(|e| ProtocolCodecError::Deserialize(e.to_string()))?;
    Ok((msg, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_round_trips() {
        let msg = OperatorMsg::Request {
            id: 9,
            req: OperatorRequest::OpenSocks5 {
                agent: AgentId::new(),
                listen: "127.0.0.1:1080".into(),
            },
        };
        let bytes = encode_operator(&msg).unwrap();
        let (back, used) = decode_operator(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert!(matches!(back, OperatorMsg::Request { id: 9, .. }));
    }

    #[test]
    fn incomplete_is_reported() {
        let err = decode_operator(&[0, 0, 9]).unwrap_err();
        assert!(matches!(err, ProtocolCodecError::Incomplete { .. }));
    }
}
