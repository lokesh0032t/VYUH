//! `TunnelStream` — an `AsyncRead + AsyncWrite` view of one multiplexed
//! logical stream.
//!
//! Reads pull from the per-stream inbound channel (fed by the mux reader);
//! writes wrap bytes into `Data` frames pushed to the shared writer via a
//! bounded [`PollSender`], so a congested connection applies backpressure to
//! the writer. Shutdown emits a `StreamClose`.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;
use tokio_util::sync::PollSender;

use vyuh_core::TunnelId;
use vyuh_protocol::{Frame, TunnelMessage};

/// Maximum payload carried in a single `Data` frame.
const MAX_CHUNK: usize = 64 * 1024;

pub struct TunnelStream {
    tunnel_id: TunnelId,
    stream_id: u32,
    inbound: mpsc::Receiver<Vec<u8>>,
    leftover: Vec<u8>,
    leftover_pos: usize,
    out: PollSender<Frame>,
    close_sent: bool,
}

impl TunnelStream {
    pub(crate) fn new(
        tunnel_id: TunnelId,
        stream_id: u32,
        inbound: mpsc::Receiver<Vec<u8>>,
        frame_tx: mpsc::Sender<Frame>,
    ) -> Self {
        TunnelStream {
            tunnel_id,
            stream_id,
            inbound,
            leftover: Vec::new(),
            leftover_pos: 0,
            out: PollSender::new(frame_tx),
            close_sent: false,
        }
    }

    pub fn tunnel_id(&self) -> TunnelId {
        self.tunnel_id
    }

    pub fn stream_id(&self) -> u32 {
        self.stream_id
    }

    fn copy_leftover(&mut self, buf: &mut ReadBuf<'_>) {
        let avail = &self.leftover[self.leftover_pos..];
        let n = avail.len().min(buf.remaining());
        buf.put_slice(&avail[..n]);
        self.leftover_pos += n;
        if self.leftover_pos >= self.leftover.len() {
            self.leftover.clear();
            self.leftover_pos = 0;
        }
    }
}

impl AsyncRead for TunnelStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.leftover_pos < this.leftover.len() {
            this.copy_leftover(buf);
            return Poll::Ready(Ok(()));
        }
        match this.inbound.poll_recv(cx) {
            Poll::Ready(Some(data)) => {
                this.leftover = data;
                this.leftover_pos = 0;
                this.copy_leftover(buf);
                Poll::Ready(Ok(()))
            }
            // Channel closed: EOF.
            Poll::Ready(None) => Poll::Ready(Ok(())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl AsyncWrite for TunnelStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match this.out.poll_reserve(cx) {
            Poll::Ready(Ok(())) => {
                let n = buf.len().min(MAX_CHUNK);
                let frame = Frame::tunnel(
                    0,
                    TunnelMessage::Data {
                        tunnel_id: this.tunnel_id,
                        stream_id: this.stream_id,
                        bytes: buf[..n].to_vec(),
                    },
                );
                match this.out.send_item(frame) {
                    Ok(()) => Poll::Ready(Ok(n)),
                    Err(_) => Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "tunnel writer closed",
                    ))),
                }
            }
            Poll::Ready(Err(_)) => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "tunnel writer closed",
            ))),
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // The mux writer task flushes the socket; nothing to buffer here.
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.close_sent {
            return Poll::Ready(Ok(()));
        }
        match this.out.poll_reserve(cx) {
            Poll::Ready(Ok(())) => {
                let frame = Frame::tunnel(
                    0,
                    TunnelMessage::StreamClose {
                        tunnel_id: this.tunnel_id,
                        stream_id: this.stream_id,
                    },
                );
                let _ = this.out.send_item(frame);
                this.close_sent = true;
                Poll::Ready(Ok(()))
            }
            // If the writer is gone, treat as already shut down.
            Poll::Ready(Err(_)) => {
                this.close_sent = true;
                Poll::Ready(Ok(()))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}
