//! Agent-side egress: service inbound stream-open requests by dialing the
//! requested destination from the agent host and relaying bytes.
//!
//! This is the operator-authorized pivot: the agent connects to targets the
//! controller selects. It performs no scanning or target discovery of its own.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{mpsc, Mutex};
use tracing::{debug, warn};

use vyuh_socks5::TargetAddr;

use crate::mux::{IncomingStream, ListenerRequest, MuxHandle};
use crate::netstack::{Dialer, DirectDialer, DirectPinger, Netstack, Pinger};
use crate::tun_pump::TunPump;
use crate::udp_frame::{read_frame, write_frame};

/// Destination marker a controller uses on `StreamOpen` to request a TUN
/// (layer-3 routed) tunnel instead of a single TCP egress connection.
pub const TUN_DEST: &str = "tun:";

/// Destination marker requesting a UDP egress association (datagrams framed
/// over the stream) instead of a single TCP connection.
pub const UDP_DEST: &str = "udp:";

/// Default MTU used for TUN termination when the controller does not specify.
const TUN_MTU: usize = 1400;
/// Channel capacity between the packet pump and the netstack.
const TUN_CHAN_CAP: usize = 256;

/// Consume incoming stream requests and serve each on its own task until the
/// channel closes (the connection ended).
pub async fn serve_egress(mut incoming: mpsc::Receiver<IncomingStream>) {
    while let Some(req) = incoming.recv().await {
        tokio::spawn(handle_one(req));
    }
    debug!("agent egress: incoming channel closed");
}

/// Wire a TUN tunnel byte stream into the agent-side network stack: a
/// [`TunPump`] de-frames IP packets off the stream and the [`Netstack`]
/// terminates TCP flows by dialing their real destinations via `dialer`.
///
/// Returns when the stream or the stack ends. Generic over the dialer so tests
/// can redirect targets; the live agent uses [`DirectDialer`].
pub async fn serve_tun_stream<S, D, P>(stream: S, dialer: Arc<D>, pinger: Arc<P>, mtu: usize)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
    D: Dialer,
    P: Pinger,
{
    // netstack -> pump (outgoing packets to frame onto the stream)
    let (ns_out_tx, pump_from_rx) = mpsc::channel::<Vec<u8>>(TUN_CHAN_CAP);
    // pump -> netstack (packets decoded from the stream)
    let (pump_to_tx, ns_in_rx) = mpsc::channel::<Vec<u8>>(TUN_CHAN_CAP);

    let pump = TunPump::new(pump_from_rx, pump_to_tx);
    let ns = Netstack::new(mtu);

    tokio::select! {
        r = pump.run(stream) => { debug!(?r, "tun pump ended"); }
        _ = ns.run(ns_in_rx, ns_out_tx, dialer, pinger) => { debug!("tun netstack ended"); }
    }
}

/// Serve reverse-listener requests from the controller: for each, bind a TCP
/// listener on the agent's network and, for every accepted connection, open a
/// stream back to the controller (which dials the operator-side target) and
/// relay bytes. Runs until the request channel closes (connection ended).
pub async fn serve_listeners(mut requests: mpsc::Receiver<ListenerRequest>, handle: MuxHandle) {
    while let Some(req) = requests.recv().await {
        let handle = handle.clone();
        tokio::spawn(async move {
            let listener = match tokio::net::TcpListener::bind(&req.listen).await {
                Ok(l) => l,
                Err(e) => {
                    warn!(listen = %req.listen, error = %e, "listener: bind failed");
                    return;
                }
            };
            debug!(listen = %req.listen, forward_to = %req.forward_to, "listener: bound");
            loop {
                let (mut sock, _peer) = match listener.accept().await {
                    Ok(v) => v,
                    Err(e) => {
                        debug!(error = %e, "listener: accept ended");
                        break;
                    }
                };
                sock.set_nodelay(true).ok();
                let handle = handle.clone();
                let (tunnel_id, forward_to) = (req.tunnel_id, req.forward_to.clone());
                tokio::spawn(async move {
                    match handle.open_stream(tunnel_id, forward_to.clone()).await {
                        Ok(mut stream) => {
                            if let Err(e) =
                                tokio::io::copy_bidirectional(&mut sock, &mut stream).await
                            {
                                debug!(error = %e, "listener: relay ended");
                            }
                        }
                        Err(e) => debug!(%forward_to, error = %e, "listener: open_stream failed"),
                    }
                });
            }
        });
    }
    debug!("agent listeners: request channel closed");
}

/// Serve a UDP egress association over one tunnel stream. Reads framed
/// datagrams (target + payload), sending each from a per-target host UDP socket
/// the agent opens, and frames replies back to the controller. Performs no
/// scanning of its own: it only reaches targets the controller sends it.
pub async fn serve_udp_stream<S>(stream: S)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut rd, wr) = tokio::io::split(stream);
    let wr = Arc::new(Mutex::new(wr));
    // One connected host UDP socket per distinct target.
    let mut sockets: HashMap<String, Arc<UdpSocket>> = HashMap::new();

    loop {
        let (target, payload) = match read_frame(&mut rd).await {
            Ok(f) => f,
            Err(e) => {
                debug!(error = %e, "udp egress: stream ended");
                break;
            }
        };
        let key = target.connect_string();
        let sock = match sockets.get(&key) {
            Some(s) => s.clone(),
            None => {
                let s = match open_udp_target(&target).await {
                    Ok(s) => Arc::new(s),
                    Err(e) => {
                        debug!(%target, error = %e, "udp egress: dial failed");
                        continue;
                    }
                };
                // Reader task: frame replies from this target back to controller.
                let wr_cl = wr.clone();
                let sock_cl = s.clone();
                let reply_addr = s
                    .peer_addr()
                    .map(TargetAddr::Ip)
                    .unwrap_or_else(|_| target.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        match sock_cl.recv(&mut buf).await {
                            Ok(n) => {
                                let mut w = wr_cl.lock().await;
                                if write_frame(&mut *w, &reply_addr, &buf[..n]).await.is_err() {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
                sockets.insert(key, s.clone());
                s
            }
        };
        let _ = sock.send(&payload).await;
    }
}

/// Open a host UDP socket connected to `target` (resolving a domain target).
async fn open_udp_target(target: &TargetAddr) -> std::io::Result<UdpSocket> {
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    sock.connect(target.connect_string()).await?;
    Ok(sock)
}

async fn handle_one(req: IncomingStream) {
    let dest = req.dest.clone();

    // TUN (layer-3) tunnel: terminate IP packets locally instead of dialing a
    // single TCP destination.
    if dest == TUN_DEST {
        match req.accept().await {
            Ok(stream) => {
                serve_tun_stream(stream, Arc::new(DirectDialer), Arc::new(DirectPinger), TUN_MTU)
                    .await
            }
            Err(e) => warn!(error = %e, "failed to accept TUN tunnel stream"),
        }
        return;
    }

    // UDP egress association: datagrams framed over one stream.
    if dest == UDP_DEST {
        match req.accept().await {
            Ok(stream) => serve_udp_stream(stream).await,
            Err(e) => warn!(error = %e, "failed to accept UDP egress stream"),
        }
        return;
    }

    match TcpStream::connect(&dest).await {
        Ok(tcp) => {
            tcp.set_nodelay(true).ok();
            match req.accept().await {
                Ok(mut tunnel) => {
                    let mut tcp = tcp;
                    if let Err(e) = tokio::io::copy_bidirectional(&mut tunnel, &mut tcp).await {
                        debug!(%dest, error = %e, "agent egress relay ended");
                    }
                }
                Err(e) => warn!(%dest, error = %e, "failed to accept tunnel stream"),
            }
        }
        Err(e) => {
            debug!(%dest, error = %e, "agent egress dial failed");
            let _ = req.reject(e.to_string()).await;
        }
    }
}
