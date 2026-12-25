//! Frame encoding/decoding.
//!
//! The on-wire form is a 4-byte big-endian length prefix followed by a
//! `postcard`-serialized [`Frame`]. These helpers encode/decode a single
//! frame; the async length-delimited framing lives in `vyuh-transport`, which
//! calls [`encode_frame`]/[`decode_frame`] for the body.

use crate::message::Frame;
use thiserror::Error;

/// Hard upper bound on a single frame body (16 MiB). Protects the controller
/// and agent from unbounded allocation on a hostile or corrupt peer.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum ProtocolCodecError {
    #[error("frame exceeds maximum length ({len} > {max})")]
    TooLong { len: usize, max: usize },
    #[error("incomplete frame: need {needed} bytes, have {have}")]
    Incomplete { needed: usize, have: usize },
    #[error("serialization error: {0}")]
    Serialize(String),
    #[error("deserialization error: {0}")]
    Deserialize(String),
}

/// Encode a frame to a length-prefixed byte vector.
pub fn encode_frame(frame: &Frame) -> Result<Vec<u8>, ProtocolCodecError> {
    let body =
        postcard::to_stdvec(frame).map_err(|e| ProtocolCodecError::Serialize(e.to_string()))?;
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

/// Decode a single length-prefixed frame from the front of `buf`.
///
/// On success returns the frame and the number of bytes consumed. Returns
/// [`ProtocolCodecError::Incomplete`] if `buf` does not yet hold a whole
/// frame, so callers can accumulate more bytes and retry.
pub fn decode_frame(buf: &[u8]) -> Result<(Frame, usize), ProtocolCodecError> {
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
    let frame: Frame = postcard::from_bytes(&buf[4..end])
        .map_err(|e| ProtocolCodecError::Deserialize(e.to_string()))?;
    Ok((frame, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{ControlMessage, Frame};

    #[test]
    fn incomplete_prefix_is_reported() {
        let err = decode_frame(&[0, 0]).unwrap_err();
        assert!(matches!(err, ProtocolCodecError::Incomplete { .. }));
    }

    #[test]
    fn heartbeat_round_trips_and_reports_consumed() {
        let f = Frame::control(5, ControlMessage::Heartbeat { token: 42 });
        let bytes = encode_frame(&f).unwrap();
        let (back, used) = decode_frame(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(back.seq, 5);
    }

    #[test]
    fn extra_trailing_bytes_are_not_consumed() {
        let f = Frame::control(1, ControlMessage::HeartbeatAck { token: 1 });
        let mut bytes = encode_frame(&f).unwrap();
        let n = bytes.len();
        bytes.extend_from_slice(&[0xAA, 0xBB]);
        let (_back, used) = decode_frame(&bytes).unwrap();
        assert_eq!(used, n);
    }
}
