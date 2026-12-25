//! Stream multiplexing over a single authenticated connection.
//!
//! One [`Mux`] owns a byte stream (a TLS stream in production, an in-memory
//! duplex in tests). A single writer task serialises all outgoing frames
//! (owning the per-connection sequence number), and a single reader task
//! demultiplexes incoming frames to:
//!
//! * the **control** channel (heartbeats etc.), so the existing control plane
//!   keeps working over the same connection;
//! * per-stream inbound channels (`Data`), keyed by `(TunnelId, stream_id)`;
//! * pending stream/tunnel opens (controller side), completed by acks;
//! * the **incoming streams** channel (agent side), when the peer asks to open
//!   a new logical stream.
//!
//! Flow control: outgoing frames use a bounded channel; each inbound stream
//! has a bounded channel, so a slow consumer applies backpressure to the
//! writer at the far end. Per-stream head-of-line coupling is a known
//! simplification documented in `DEVELOPMENT_STATUS.md`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, warn};

use vyuh_core::TunnelId;
use vyuh_protocol::message::Payload;
use vyuh_protocol::{
    decode_frame, encode_frame, ControlMessage, Frame, StreamResult, TunnelKind, TunnelMessage,
    MAX_FRAME_LEN,
};

use crate::error::TunnelError;
use crate::stream::TunnelStream;

const FRAME_CHANNEL_CAP: usize = 256;
const STREAM_INBOUND_CAP: usize = 64;

/// Which side of the connection this mux is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Controller,
    Agent,
}

type StreamKey = (TunnelId, u32);

pub(crate) struct MuxInner {
    pub(crate) frame_tx: mpsc::Sender<Frame>,
    streams: Mutex<HashMap<StreamKey, mpsc::Sender<Vec<u8>>>>,
    pending_streams: Mutex<HashMap<StreamKey, oneshot::Sender<StreamResult>>>,
    pending_tunnels: Mutex<HashMap<TunnelId, oneshot::Sender<Result<(), String>>>>,
    next_stream_id: AtomicU32,
}

impl MuxInner {
    pub(crate) async fn send_frame(&self, frame: Frame) -> Result<(), TunnelError> {
        self.frame_tx
            .send(frame)
            .await
            .map_err(|_| TunnelError::Closed)
    }
}

/// A newly-requested inbound stream (agent side). The holder dials `dest`,
/// then calls [`IncomingStream::accept`] or [`IncomingStream::reject`].
pub struct IncomingStream {
    pub tunnel_id: TunnelId,
    pub stream_id: u32,
    pub dest: String,
    inbound: mpsc::Receiver<Vec<u8>>,
    inner: Arc<MuxInner>,
}

impl IncomingStream {
    /// Accept the stream: send `StreamOpenAck(Ok)` and return the byte stream.
    pub async fn accept(self) -> Result<TunnelStream, TunnelError> {
        self.inner
            .send_frame(Frame::tunnel(
                0,
                TunnelMessage::StreamOpenAck {
                    tunnel_id: self.tunnel_id,
                    stream_id: self.stream_id,
                    result: StreamResult::Ok,
                },
            ))
            .await?;
        Ok(TunnelStream::new(
            self.tunnel_id,
            self.stream_id,
            self.inbound,
            self.inner.frame_tx.clone(),
        ))
    }

    /// Reject the stream: send `StreamOpenAck(Error)` and drop it.
    pub async fn reject(self, error: impl Into<String>) -> Result<(), TunnelError> {
        let key = (self.tunnel_id, self.stream_id);
        self.inner.streams.lock().unwrap().remove(&key);
        self.inner
            .send_frame(Frame::tunnel(
                0,
                TunnelMessage::StreamOpenAck {
                    tunnel_id: self.tunnel_id,
                    stream_id: self.stream_id,
                    result: StreamResult::Error(error.into()),
                },
            ))
            .await
    }
}

/// The multiplexer handle. Cl..onable parts live behind `Arc`; the two
/// receivers (`control` and `incoming`) are owned uniquely by the creator.
/// A controller request, received on the agent, to bind a reverse listener.
#[derive(Clone, Debug)]
pub struct ListenerRequest {
    pub tunnel_id: TunnelId,
    pub listen: String,
    pub forward_to: String,
}

pub struct Mux {
    inner: Arc<MuxInner>,
    role: Role,
    control_rx: Option<mpsc::Receiver<ControlMessage>>,
    incoming_rx: Option<mpsc::Receiver<IncomingStream>>,
    listeners_rx: Option<mpsc::Receiver<ListenerRequest>>,
}

impl Mux {
    /// Start the reader and writer tasks over `stream`.
    pub fn start<S>(stream: S, role: Role) -> Mux
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (mut rd, mut wr) = tokio::io::split(stream);
        let (frame_tx, mut frame_rx) = mpsc::channel::<Frame>(FRAME_CHANNEL_CAP);
        let (control_tx, control_rx) = mpsc::channel::<ControlMessage>(64);
        let (incoming_tx, incoming_rx) = mpsc::channel::<IncomingStream>(64);
        let (listeners_tx, listeners_rx) = mpsc::channel::<ListenerRequest>(64);

        let inner = Arc::new(MuxInner {
            frame_tx,
            streams: Mutex::new(HashMap::new()),
            pending_streams: Mutex::new(HashMap::new()),
            pending_tunnels: Mutex::new(HashMap::new()),
            next_stream_id: AtomicU32::new(1),
        });

        // Writer task: owns the sequence counter.
        tokio::spawn(async move {
            let mut seq: u64 = 0;
            while let Some(mut frame) = frame_rx.recv().await {
                frame.seq = seq;
                let bytes = match encode_frame(&frame) {
                    Ok(b) => b,
                    Err(e) => {
                        warn!(error = %e, "mux: frame encode failed");
                        break;
                    }
                };
                if wr.write_all(&bytes).await.is_err() || wr.flush().await.is_err() {
                    break;
                }
                seq += 1;
            }
            debug!("mux writer task ended");
        });

        // Reader task: demultiplex.
        let reader_inner = inner.clone();
        tokio::spawn(async move {
            let mut expected_seq: u64 = 0;
            loop {
                let mut len_buf = [0u8; 4];
                match rd.read_exact(&mut len_buf).await {
                    Ok(_) => {}
                    Err(_) => break,
                }
                let len = u32::from_be_bytes(len_buf) as usize;
                if len > MAX_FRAME_LEN {
                    warn!(len, "mux: oversized frame");
                    break;
                }
                let mut body = vec![0u8; len];
                if rd.read_exact(&mut body).await.is_err() {
                    break;
                }
                let mut full = Vec::with_capacity(4 + len);
                full.extend_from_slice(&len_buf);
                full.extend_from_slice(&body);
                let frame = match decode_frame(&full) {
                    Ok((f, _)) => f,
                    Err(e) => {
                        warn!(error = %e, "mux: decode failed");
                        break;
                    }
                };
                if frame.seq != expected_seq {
                    warn!(expected = expected_seq, got = frame.seq, "mux: sequence violation");
                    break;
                }
                expected_seq += 1;

                dispatch(
                    &reader_inner,
                    role,
                    &control_tx,
                    &incoming_tx,
                    &listeners_tx,
                    frame.payload,
                )
                .await;
            }
            // Teardown: closing the stream senders signals EOF to all streams.
            reader_inner.streams.lock().unwrap().clear();
            debug!("mux reader task ended");
        });

        Mux {
            inner,
            role,
            control_rx: Some(control_rx),
            incoming_rx: Some(incoming_rx),
            listeners_rx: Some(listeners_rx),
        }
    }

    /// Take the control-message receiver (once). Heartbeats arrive here.
    pub fn take_control(&mut self) -> Option<mpsc::Receiver<ControlMessage>> {
        self.control_rx.take()
    }

    /// Take the incoming-stream receiver (once). Consumed by whichever side
    /// serves egress: the agent for controller-opened streams, and the
    /// controller for agent-opened (reverse-listener) streams.
    pub fn take_incoming(&mut self) -> Option<mpsc::Receiver<IncomingStream>> {
        self.incoming_rx.take()
    }

    /// Take the reverse-listener request receiver (once). Agent side consumes
    /// this to bind listeners the controller asked for.
    pub fn take_listeners(&mut self) -> Option<mpsc::Receiver<ListenerRequest>> {
        self.listeners_rx.take()
    }

    pub fn role(&self) -> Role {
        self.role
    }

    /// A cheap, `Send + Sync + Clone` handle for opening tunnels/streams and
    /// sending control messages from other tasks. The `Mux` itself holds the
    /// (non-`Sync`) receivers and is kept by the serve loop.
    pub fn handle(&self) -> MuxHandle {
        MuxHandle {
            inner: self.inner.clone(),
            role: self.role,
        }
    }
}

/// A shareable handle to a running [`Mux`].
#[derive(Clone)]
pub struct MuxHandle {
    inner: Arc<MuxInner>,
    role: Role,
}

impl MuxHandle {
    pub fn role(&self) -> Role {
        self.role
    }

    /// Send a control message over the connection.
    pub async fn send_control(&self, msg: ControlMessage) -> Result<(), TunnelError> {
        self.inner.send_frame(Frame::control(0, msg)).await
    }

    /// Controller: ask the agent to bind a reverse listener on `listen` and
    /// forward each accepted connection back to `forward_to` (dialed by the
    /// controller). Fire-and-forget; success is observed when connections flow.
    pub async fn open_listener(
        &self,
        tunnel_id: TunnelId,
        listen: impl Into<String>,
        forward_to: impl Into<String>,
    ) -> Result<(), TunnelError> {
        self.inner
            .send_frame(Frame::tunnel(
                0,
                TunnelMessage::ListenerBind {
                    tunnel_id,
                    listen: listen.into(),
                    forward_to: forward_to.into(),
                },
            ))
            .await
    }

    /// Controller: ask the agent to open a tunnel and await acknowledgement.
    pub async fn open_tunnel(
        &self,
        tunnel_id: TunnelId,
        kind: TunnelKind,
    ) -> Result<(), TunnelError> {
        let (tx, rx) = oneshot::channel();
        self.inner
            .pending_tunnels
            .lock()
            .unwrap()
            .insert(tunnel_id, tx);
        self.inner
            .send_frame(Frame::tunnel(0, TunnelMessage::Open { tunnel_id, kind }))
            .await?;
        match rx.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(TunnelError::TunnelRejected(e)),
            Err(_) => Err(TunnelError::Closed),
        }
    }

    /// Controller: open a logical stream to `dest` through the tunnel, blocking
    /// until the agent acknowledges. Returns the byte stream on success.
    pub async fn open_stream(
        &self,
        tunnel_id: TunnelId,
        dest: impl Into<String>,
    ) -> Result<TunnelStream, TunnelError> {
        let stream_id = self.inner.next_stream_id.fetch_add(1, Ordering::Relaxed);
        let key = (tunnel_id, stream_id);
        let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(STREAM_INBOUND_CAP);
        self.inner.streams.lock().unwrap().insert(key, in_tx);

        let (ack_tx, ack_rx) = oneshot::channel();
        self.inner.pending_streams.lock().unwrap().insert(key, ack_tx);

        self.inner
            .send_frame(Frame::tunnel(
                0,
                TunnelMessage::StreamOpen {
                    tunnel_id,
                    stream_id,
                    dest: dest.into(),
                },
            ))
            .await?;

        match ack_rx.await {
            Ok(StreamResult::Ok) => Ok(TunnelStream::new(
                tunnel_id,
                stream_id,
                in_rx,
                self.inner.frame_tx.clone(),
            )),
            Ok(StreamResult::Error(e)) => {
                self.inner.streams.lock().unwrap().remove(&key);
                Err(TunnelError::StreamRejected(e))
            }
            Err(_) => {
                self.inner.streams.lock().unwrap().remove(&key);
                Err(TunnelError::Closed)
            }
        }
    }
}

async fn dispatch(
    inner: &Arc<MuxInner>,
    role: Role,
    control_tx: &mpsc::Sender<ControlMessage>,
    incoming_tx: &mpsc::Sender<IncomingStream>,
    listeners_tx: &mpsc::Sender<ListenerRequest>,
    payload: Payload,
) {
    match payload {
        Payload::Control(c) => {
            let _ = control_tx.send(c).await;
        }
        Payload::Tunnel(t) => match t {
            TunnelMessage::Open { tunnel_id, .. } if role == Role::Agent => {
                // Auto-accept: a connected, authenticated agent serves tunnels
                // the controller requests.
                let _ = inner
                    .send_frame(Frame::tunnel(0, TunnelMessage::Opened { tunnel_id }))
                    .await;
            }
            TunnelMessage::Opened { tunnel_id } => {
                if let Some(tx) = inner.pending_tunnels.lock().unwrap().remove(&tunnel_id) {
                    let _ = tx.send(Ok(()));
                }
            }
            TunnelMessage::OpenFailed { tunnel_id, error } => {
                if let Some(tx) = inner.pending_tunnels.lock().unwrap().remove(&tunnel_id) {
                    let _ = tx.send(Err(error));
                }
            }
            TunnelMessage::StreamOpen {
                tunnel_id,
                stream_id,
                dest,
            } => {
                // Either side may receive a stream-open: the agent for the
                // controller's egress, the controller for a reverse listener.
                let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(STREAM_INBOUND_CAP);
                inner
                    .streams
                    .lock()
                    .unwrap()
                    .insert((tunnel_id, stream_id), in_tx);
                let incoming = IncomingStream {
                    tunnel_id,
                    stream_id,
                    dest,
                    inbound: in_rx,
                    inner: inner.clone(),
                };
                let _ = incoming_tx.send(incoming).await;
            }
            TunnelMessage::StreamOpenAck {
                tunnel_id,
                stream_id,
                result,
            } => {
                if let Some(tx) = inner
                    .pending_streams
                    .lock()
                    .unwrap()
                    .remove(&(tunnel_id, stream_id))
                {
                    let _ = tx.send(result);
                }
            }
            TunnelMessage::Data {
                tunnel_id,
                stream_id,
                bytes,
            } => {
                let sender = inner
                    .streams
                    .lock()
                    .unwrap()
                    .get(&(tunnel_id, stream_id))
                    .cloned();
                if let Some(tx) = sender {
                    // Awaiting applies backpressure without holding the lock.
                    let _ = tx.send(bytes).await;
                }
            }
            TunnelMessage::StreamClose {
                tunnel_id,
                stream_id,
            } => {
                inner
                    .streams
                    .lock()
                    .unwrap()
                    .remove(&(tunnel_id, stream_id));
            }
            TunnelMessage::Close { tunnel_id } => {
                inner
                    .streams
                    .lock()
                    .unwrap()
                    .retain(|(t, _), _| *t != tunnel_id);
            }
            TunnelMessage::ListenerBind {
                tunnel_id,
                listen,
                forward_to,
            } if role == Role::Agent => {
                let _ = listeners_tx
                    .send(ListenerRequest {
                        tunnel_id,
                        listen,
                        forward_to,
                    })
                    .await;
            }
            // A message for the other role (e.g. ListenerBind on a controller).
            other => debug!(?other, "mux: ignoring tunnel message for this role"),
        },
    }
}
