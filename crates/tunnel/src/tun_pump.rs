//! TUN packet transport over a tunnel stream.
//!
//! A TUN tunnel carries raw IP packets (layer 3) between a local TUN interface
//! and the remote side. Because a [`TunnelStream`](crate::stream::TunnelStream)
//! — like any byte stream — has no message boundaries, each packet is framed
//! with a 2-byte big-endian length prefix. The MTU bounds a packet well under
//! `u16::MAX`, so a 2-byte length is sufficient and compact.
//!
//! This module is deliberately **transport only**: it moves opaque IP packets
//! between a packet source/sink (a real TUN device, or test channels) and a
//! tunnel stream, in both directions, with backpressure. It does **not**
//! interpret packets or terminate connections — turning inbound IP packets into
//! real socket connections on the agent (a userland network stack) is a
//! separate, still-pending piece tracked in `DEVELOPMENT_STATUS.md`. Nothing
//! here claims end-to-end routed connectivity works.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tracing::{debug, warn};

/// Maximum packet size the framing supports (the 2-byte length prefix).
pub const MAX_PACKET: usize = u16::MAX as usize;

/// Bridges IP packets between a local interface and a tunnel stream.
///
/// * `from_iface` yields packets read **off** the local TUN interface; the pump
///   frames and writes them to the stream.
/// * `to_iface` receives packets decoded **from** the stream; the pump forwards
///   them to be written to the local TUN interface.
///
/// Decoupling the device from the stream via channels keeps this logic fully
/// testable without a real device and lets the (blocking) device I/O run on its
/// own task. See [`run`](TunPump::run).
pub struct TunPump {
    from_iface: mpsc::Receiver<Vec<u8>>,
    to_iface: mpsc::Sender<Vec<u8>>,
}

impl TunPump {
    /// Create a pump from the two interface-side channel halves.
    pub fn new(from_iface: mpsc::Receiver<Vec<u8>>, to_iface: mpsc::Sender<Vec<u8>>) -> Self {
        TunPump {
            from_iface,
            to_iface,
        }
    }

    /// Run the pump over `stream` until either side closes.
    ///
    /// Runs two concurrent loops — interface→stream and stream→interface — and
    /// returns when the stream reaches EOF/error or either channel closes.
    /// Oversized packets (larger than [`MAX_PACKET`]) are dropped with a log
    /// rather than corrupting the framing.
    pub async fn run<S>(self, stream: S) -> std::io::Result<()>
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (mut rd, mut wr) = tokio::io::split(stream);
        let mut from_iface = self.from_iface;
        let to_iface = self.to_iface;

        // interface -> stream
        let send = async move {
            while let Some(pkt) = from_iface.recv().await {
                if pkt.is_empty() {
                    continue;
                }
                if pkt.len() > MAX_PACKET {
                    warn!(len = pkt.len(), "tun pump: dropping oversized packet");
                    continue;
                }
                let len = (pkt.len() as u16).to_be_bytes();
                wr.write_all(&len).await?;
                wr.write_all(&pkt).await?;
                wr.flush().await?;
            }
            debug!("tun pump: interface->stream loop ended");
            Ok::<(), std::io::Error>(())
        };

        // stream -> interface
        let recv = async move {
            loop {
                let mut len_buf = [0u8; 2];
                match rd.read_exact(&mut len_buf).await {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(e),
                }
                let len = u16::from_be_bytes(len_buf) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u8; len];
                if let Err(e) = rd.read_exact(&mut buf).await {
                    if e.kind() == std::io::ErrorKind::UnexpectedEof {
                        break;
                    }
                    return Err(e);
                }
                if to_iface.send(buf).await.is_err() {
                    break;
                }
            }
            debug!("tun pump: stream->interface loop ended");
            Ok::<(), std::io::Error>(())
        };

        tokio::try_join!(send, recv)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    // A minimal, valid-looking IPv4 header + payload for round-trip bytes.
    fn sample_packet(payload: &[u8]) -> Vec<u8> {
        let total = 20 + payload.len();
        let mut p = vec![0u8; total];
        p[0] = 0x45; // version 4, IHL 5
        p[2..4].copy_from_slice(&(total as u16).to_be_bytes());
        p[8] = 64; // TTL
        p[9] = 17; // UDP
        p[12..16].copy_from_slice(&[10, 0, 0, 1]);
        p[16..20].copy_from_slice(&[10, 0, 0, 2]);
        p[20..].copy_from_slice(payload);
        p
    }

    #[tokio::test]
    async fn packets_round_trip_both_directions() {
        // Two pumps connected by an in-memory duplex stand in for the two ends
        // of a tunnel stream.
        let (a, b) = duplex(64 * 1024);

        let (a_from_tx, a_from_rx) = mpsc::channel::<Vec<u8>>(16); // A reads off iface
        let (a_to_tx, mut a_to_rx) = mpsc::channel::<Vec<u8>>(16); // A writes to iface
        let (b_from_tx, b_from_rx) = mpsc::channel::<Vec<u8>>(16);
        let (b_to_tx, mut b_to_rx) = mpsc::channel::<Vec<u8>>(16);

        tokio::spawn(TunPump::new(a_from_rx, a_to_tx).run(a));
        tokio::spawn(TunPump::new(b_from_rx, b_to_tx).run(b));

        // A's interface emits a packet -> should arrive at B's interface.
        let p1 = sample_packet(b"hello-from-a");
        a_from_tx.send(p1.clone()).await.unwrap();
        let got = tokio::time::timeout(std::time::Duration::from_secs(2), b_to_rx.recv())
            .await
            .expect("timed out")
            .expect("channel closed");
        assert_eq!(got, p1, "A->B packet must be byte-identical");

        // Reverse direction.
        let p2 = sample_packet(b"reply-from-b-side");
        b_from_tx.send(p2.clone()).await.unwrap();
        let got = tokio::time::timeout(std::time::Duration::from_secs(2), a_to_rx.recv())
            .await
            .expect("timed out")
            .expect("channel closed");
        assert_eq!(got, p2, "B->A packet must be byte-identical");
    }

    #[tokio::test]
    async fn oversized_packet_is_dropped_not_corrupting() {
        let (a, b) = duplex(256 * 1024);
        let (a_from_tx, a_from_rx) = mpsc::channel::<Vec<u8>>(16);
        let (a_to_tx, _a_to_rx) = mpsc::channel::<Vec<u8>>(16);
        let (_b_from_tx, b_from_rx) = mpsc::channel::<Vec<u8>>(16);
        let (b_to_tx, mut b_to_rx) = mpsc::channel::<Vec<u8>>(16);

        tokio::spawn(TunPump::new(a_from_rx, a_to_tx).run(a));
        tokio::spawn(TunPump::new(b_from_rx, b_to_tx).run(b));

        // Oversized packet: silently dropped.
        a_from_tx.send(vec![0u8; MAX_PACKET + 1]).await.unwrap();
        // A following valid packet must still arrive intact (framing not corrupted).
        let good = sample_packet(b"still-ok");
        a_from_tx.send(good.clone()).await.unwrap();

        let got = tokio::time::timeout(std::time::Duration::from_secs(2), b_to_rx.recv())
            .await
            .expect("timed out")
            .expect("channel closed");
        assert_eq!(got, good);
    }
}
