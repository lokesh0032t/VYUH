//! Framed connection over an authenticated stream.
//!
//! [`FramedConn`] is generic over any `AsyncRead + AsyncWrite` stream so it
//! can wrap a `tokio_rustls` TLS stream in production and an in-memory duplex
//! stream in tests. It enforces the per-connection sequence contract from
//! `vyuh-protocol`: each side numbers the frames it sends starting at 0, and
//! the receiver rejects any frame whose sequence number is not the next
//! expected value.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use vyuh_protocol::{decode_frame, encode_frame, Frame, MAX_FRAME_LEN};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol codec error: {0}")]
    Codec(String),
    #[error("frame too long: {0} bytes")]
    TooLong(usize),
    #[error(
        "sequence violation: expected {expected}, got {got} (possible replay/reorder)"
    )]
    Sequence { expected: u64, got: u64 },
    #[error("connection closed by peer")]
    Closed,
}

/// A bidirectional, length-delimited frame connection.
pub struct FramedConn<S> {
    stream: S,
    next_tx_seq: u64,
    next_rx_seq: u64,
}

impl<S> FramedConn<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    pub fn new(stream: S) -> Self {
        FramedConn {
            stream,
            next_tx_seq: 0,
            next_rx_seq: 0,
        }
    }

    /// Send a frame payload. The sequence number is assigned automatically.
    ///
    /// The caller passes a [`Frame`] but its `seq` field is overwritten with
    /// the next outgoing sequence number so callers cannot desynchronise the
    /// stream by accident.
    pub async fn send(&mut self, mut frame: Frame) -> Result<(), TransportError> {
        frame.seq = self.next_tx_seq;
        let bytes = encode_frame(&frame).map_err(|e| TransportError::Codec(e.to_string()))?;
        self.stream.write_all(&bytes).await?;
        self.stream.flush().await?;
        self.next_tx_seq += 1;
        Ok(())
    }

    /// Receive the next frame, validating its sequence number.
    pub async fn recv(&mut self) -> Result<Frame, TransportError> {
        let mut len_buf = [0u8; 4];
        match self.stream.read_exact(&mut len_buf).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Err(TransportError::Closed)
            }
            Err(e) => return Err(e.into()),
        }
        let len = u32::from_be_bytes(len_buf) as usize;
        if len > MAX_FRAME_LEN {
            return Err(TransportError::TooLong(len));
        }
        let mut body = vec![0u8; len];
        self.stream.read_exact(&mut body).await?;

        // Reassemble prefix + body for the shared decoder.
        let mut full = Vec::with_capacity(4 + len);
        full.extend_from_slice(&len_buf);
        full.extend_from_slice(&body);
        let (frame, _used) =
            decode_frame(&full).map_err(|e| TransportError::Codec(e.to_string()))?;

        if frame.seq != self.next_rx_seq {
            return Err(TransportError::Sequence {
                expected: self.next_rx_seq,
                got: frame.seq,
            });
        }
        self.next_rx_seq += 1;
        Ok(frame)
    }

    /// Consume the connection and return the underlying stream (e.g. for
    /// handing the raw stream to a tunnel data path later).
    pub fn into_inner(self) -> S {
        self.stream
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyuh_protocol::{ControlMessage, Frame};

    #[tokio::test]
    async fn frames_round_trip_over_duplex() {
        let (a, b) = tokio::io::duplex(4096);
        let mut client = FramedConn::new(a);
        let mut server = FramedConn::new(b);

        client
            .send(Frame::control(0, ControlMessage::Heartbeat { token: 99 }))
            .await
            .unwrap();
        let got = server.recv().await.unwrap();
        assert_eq!(got.seq, 0);

        // Second frame gets seq 1 automatically.
        client
            .send(Frame::control(0, ControlMessage::HeartbeatAck { token: 1 }))
            .await
            .unwrap();
        let got2 = server.recv().await.unwrap();
        assert_eq!(got2.seq, 1);
    }
}
