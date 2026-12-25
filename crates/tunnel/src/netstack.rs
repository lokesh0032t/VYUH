//! Agent-side userland network stack for TUN termination.
//!
//! A TUN tunnel delivers raw IP packets from the operator's side to the agent.
//! To actually reach the agent's internal network, those packets must be
//! **terminated**: TCP flows reassembled and proxied to real sockets the agent
//! opens to the destination. This is the agent-side counterpart of the TUN
//! packet transport ([`crate::tun_pump`]).
//!
//! We use the maintained [`smoltcp`] userland TCP/IP stack rather than giving
//! the agent a kernel TUN + NAT, so the agent needs **no extra privilege** and
//! stays lightweight. The stack runs in "AnyIP" mode: it accepts TCP SYNs to
//! *any* destination, and for each new flow the agent dials the real target via
//! a pluggable [`Dialer`] and relays bytes in both directions.
//!
//! Both **TCP** and **UDP** are terminated. A UDP "flow" is keyed by
//! (client, destination), created on its first datagram, and reaped after an
//! idle timeout since there is no close handshake to observe.
//!
//! Scope and honesty:
//! * Per-flow byte queues are currently unbounded between the poll loop and the
//!   relay tasks — a simplification tracked in `DEVELOPMENT_STATUS.md`; a slow
//!   target can grow memory. TCP window backpressure still applies on the wire.
//! * The poll loop wakes on inbound packets, on data from targets, and on a
//!   bounded timer, so it is event-driven with a safety tick.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant as StdInstant};

use async_trait::async_trait;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{ChecksumCapabilities, Device, DeviceCapabilities, Medium};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{
    Icmpv4Message, Icmpv4Packet, Icmpv4Repr, IpAddress, IpCidr, IpEndpoint, IpListenEndpoint,
    IpProtocol, Ipv4Address, Ipv4Packet, Ipv4Repr, TcpPacket, UdpPacket,
};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tracing::{debug, warn};

/// Opens a real connection to a flow's destination. Production dials the actual
/// target; tests can redirect to a local listener.
#[async_trait]
pub trait Dialer: Send + Sync + 'static {
    async fn dial(&self, target: SocketAddr) -> std::io::Result<TcpStream>;

    /// Open a UDP socket "connected" to `target` (so `send`/`recv` address it
    /// implicitly). Default binds an ephemeral local port and connects.
    async fn dial_udp(&self, target: SocketAddr) -> std::io::Result<UdpSocket> {
        let bind_addr = if target.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
        let sock = UdpSocket::bind(bind_addr).await?;
        sock.connect(target).await?;
        Ok(sock)
    }
}

/// Dials the real destination address of each flow.
pub struct DirectDialer;

#[async_trait]
impl Dialer for DirectDialer {
    async fn dial(&self, target: SocketAddr) -> std::io::Result<TcpStream> {
        TcpStream::connect(target).await
    }
}

/// Resolves ICMP echo (ping) termination: when the operator pings a host
/// reachable from the agent through a routed TUN, the agent probes the real
/// target and reports whether it answered. Production sends a real ICMP echo
/// from the agent host ([`DirectPinger`]); tests can redirect to a known-up
/// address or stub the result.
#[async_trait]
pub trait Pinger: Send + Sync + 'static {
    /// Send one ICMP echo to `dst` carrying `ident`/`seq_no`/`payload`, and
    /// return `Ok(())` if an echo reply arrives within `timeout`. The reply the
    /// operator receives echoes the original request, so implementations need
    /// not return the target's payload — only whether it responded.
    async fn ping(
        &self,
        dst: Ipv4Addr,
        ident: u16,
        seq_no: u16,
        payload: &[u8],
        timeout: Duration,
    ) -> std::io::Result<()>;
}

/// Sends a real ICMP echo from the agent host using a raw ICMP socket
/// (`SOCK_RAW`, `IPPROTO_ICMP`; needs `CAP_NET_RAW`, which the operator-deployed
/// agent has for TUN work). The probe runs on a blocking thread because raw
/// sockets have no async-native API here.
pub struct DirectPinger;

#[async_trait]
impl Pinger for DirectPinger {
    async fn ping(
        &self,
        dst: Ipv4Addr,
        ident: u16,
        seq_no: u16,
        payload: &[u8],
        timeout: Duration,
    ) -> std::io::Result<()> {
        let payload = payload.to_vec();
        tokio::task::spawn_blocking(move || {
            raw_icmp_echo(dst, ident, seq_no, &payload, timeout)
        })
        .await
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?
    }
}

/// Blocking ICMP echo probe over a raw socket. Returns `Ok(())` as soon as a
/// matching echo reply is seen, or an error on timeout / socket failure.
fn raw_icmp_echo(
    dst: Ipv4Addr,
    ident: u16,
    seq_no: u16,
    payload: &[u8],
    timeout: Duration,
) -> std::io::Result<()> {
    use socket2::{Domain, Protocol, SockAddr, Socket, Type};
    use std::net::SocketAddrV4;

    let sock = Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4))?;
    sock.set_read_timeout(Some(timeout))?;

    // Build the echo request (smoltcp computes the ICMP checksum).
    let req = Icmpv4Repr::EchoRequest { ident, seq_no, data: payload };
    let mut req_bytes = vec![0u8; req.buffer_len()];
    {
        let mut pkt = Icmpv4Packet::new_unchecked(&mut req_bytes);
        req.emit(&mut pkt, &ChecksumCapabilities::default());
    }
    let to: SockAddr = SocketAddrV4::new(dst, 0).into();
    sock.send_to(&req_bytes, &to)?;

    // Read replies until one matches our ident/seq, or the deadline passes.
    let deadline = StdInstant::now() + timeout;
    let mut buf = [std::mem::MaybeUninit::<u8>::uninit(); 2048];
    loop {
        let remaining = deadline.saturating_duration_since(StdInstant::now());
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "ICMP echo reply not received",
            ));
        }
        sock.set_read_timeout(Some(remaining))?;
        let n = sock.recv(&mut buf)?;
        // SAFETY: recv initialised the first `n` bytes.
        let data = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n) };
        if reply_matches(data, ident, seq_no) {
            return Ok(());
        }
    }
}

/// Does `ip_packet` (a raw IPv4 datagram received on a raw ICMP socket) contain
/// an ICMP echo reply with the given ident/seq?
fn reply_matches(ip_packet: &[u8], ident: u16, seq_no: u16) -> bool {
    if ip_packet.len() < 20 || (ip_packet[0] >> 4) != 4 {
        return false;
    }
    let ihl = ((ip_packet[0] & 0x0f) as usize) * 4;
    if ip_packet[9] != 1 || ip_packet.len() < ihl {
        return false;
    }
    let Ok(icmp) = Icmpv4Packet::new_checked(&ip_packet[ihl..]) else {
        return false;
    };
    icmp.msg_type() == Icmpv4Message::EchoReply
        && icmp.echo_ident() == ident
        && icmp.echo_seq_no() == seq_no
}

/// Default timeout for an agent-side ICMP echo probe.
const PING_TIMEOUT: Duration = Duration::from_secs(2);

// Per-TCP-socket smoltcp buffer sizes.
const TCP_RX_BUF: usize = 64 * 1024;
const TCP_TX_BUF: usize = 64 * 1024;
// Per-UDP-socket smoltcp buffer sizes (metadata slots, payload bytes).
const UDP_RX_META: usize = 32;
const UDP_TX_META: usize = 32;
const UDP_RX_BUF: usize = 64 * 1024;
const UDP_TX_BUF: usize = 64 * 1024;
// A UDP flow with no traffic for this long is torn down (no close handshake
// exists to observe, unlike TCP).
const UDP_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
// Safety tick so the stack is driven even if no event wakes it.
const MAX_TICK_MS: u64 = 50;

/// A smoltcp [`Device`] whose "wire" is two in-memory packet queues: inbound
/// packets handed to the stack, and outbound packets the stack produced (to be
/// written back to the tunnel).
struct ChannelDevice {
    rx: VecDeque<Vec<u8>>,
    tx: VecDeque<Vec<u8>>,
    mtu: usize,
}

struct RxTok(Vec<u8>);
impl smoltcp::phy::RxToken for RxTok {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.0)
    }
}

struct TxTok<'a> {
    out: &'a mut VecDeque<Vec<u8>>,
}
impl smoltcp::phy::TxToken for TxTok<'_> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buf = vec![0u8; len];
        let r = f(&mut buf);
        self.out.push_back(buf);
        r
    }
}

impl Device for ChannelDevice {
    type RxToken<'a> = RxTok;
    type TxToken<'a> = TxTok<'a>;

    fn receive(&mut self, _ts: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        if let Some(pkt) = self.rx.pop_front() {
            Some((RxTok(pkt), TxTok { out: &mut self.tx }))
        } else {
            None
        }
    }

    fn transmit(&mut self, _ts: Instant) -> Option<Self::TxToken<'_>> {
        Some(TxTok { out: &mut self.tx })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ip;
        c.max_transmission_unit = self.mtu;
        c
    }
}

/// Per-flow state tracked by the poll loop.
struct Flow {
    /// Loop → target relay: client bytes to write to the real socket.
    to_target: mpsc::UnboundedSender<Vec<u8>>,
    /// Buffered target → client bytes waiting for the smoltcp send window.
    pending_out: VecDeque<u8>,
    dialed: bool,
    target: SocketAddr,
    /// The target relay signalled the real socket closed/errored.
    target_closed: bool,
}

/// Per-UDP-destination state. A single smoltcp UDP socket is bound to a given
/// destination endpoint and may serve datagrams from several clients; each
/// distinct client gets its own real relay socket so responses map back.
struct UdpFlow {
    dst: SocketAddr,
    clients: HashMap<SocketAddr, UdpClient>,
    /// target → client datagrams awaiting the smoltcp send path (boundaries kept).
    pending_out: VecDeque<(SocketAddr, Vec<u8>)>,
    last_active: StdInstant,
}

struct UdpClient {
    /// client → target datagrams for this client's relay task.
    to_target: mpsc::UnboundedSender<Vec<u8>>,
}

/// An event from a per-flow relay task back to the poll loop.
enum TargetEvent {
    Data(SocketHandle, Vec<u8>),
    Closed(SocketHandle),
    /// A UDP datagram from the real target, destined for `client`.
    UdpData(SocketHandle, SocketAddr, Vec<u8>),
    /// A UDP client's real socket errored/closed.
    UdpClosed(SocketHandle, SocketAddr),
    /// A fully-formed ICMP echo reply IP packet to emit back toward the
    /// operator (the real target answered our probe).
    IcmpReply(Vec<u8>),
}

/// A parsed inbound ICMP echo request.
#[derive(Clone, Debug)]
struct IcmpEcho {
    src: Ipv4Addr,
    dst: Ipv4Addr,
    ident: u16,
    seq_no: u16,
    data: Vec<u8>,
}

/// The agent-side TUN termination stack.
pub struct Netstack {
    mtu: usize,
}

impl Netstack {
    pub fn new(mtu: usize) -> Self {
        Netstack { mtu: mtu.max(1280) }
    }

    /// Run the stack until the tunnel side closes.
    ///
    /// * `from_tunnel` — IP packets arriving from the operator side.
    /// * `to_tunnel` — IP packets the stack emits back toward the operator.
    /// * `dialer` — opens the real connection for each terminated TCP/UDP flow.
    /// * `pinger` — probes the real target for ICMP echo termination.
    pub async fn run<D: Dialer, P: Pinger>(
        self,
        mut from_tunnel: mpsc::Receiver<Vec<u8>>,
        to_tunnel: mpsc::Sender<Vec<u8>>,
        dialer: std::sync::Arc<D>,
        pinger: std::sync::Arc<P>,
    ) {
        let mut device = ChannelDevice {
            rx: VecDeque::new(),
            tx: VecDeque::new(),
            mtu: self.mtu,
        };

        // AnyIP gateway: assign a placeholder address, default-route via it, and
        // accept packets to any destination.
        let gw = Ipv4Address::new(10, 63, 63, 63);
        let config = Config::new(smoltcp::wire::HardwareAddress::Ip);
        let mut iface = Interface::new(config, &mut device, Instant::now());
        iface.update_ip_addrs(|addrs| {
            let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(gw), 32));
        });
        let _ = iface.routes_mut().add_default_ipv4_route(gw);
        iface.set_any_ip(true);

        let mut sockets = SocketSet::new(Vec::new());
        let mut flows: HashMap<SocketHandle, Flow> = HashMap::new();
        // Map a new-SYN 4-tuple to the socket created for it (dedupe retransmits).
        let mut syn_seen: HashMap<(SocketAddr, SocketAddr), SocketHandle> = HashMap::new();
        // UDP: one socket per destination endpoint.
        let mut udp_flows: HashMap<SocketHandle, UdpFlow> = HashMap::new();
        let mut udp_seen: HashMap<SocketAddr, SocketHandle> = HashMap::new();

        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<TargetEvent>();
        let start = StdInstant::now();

        loop {
            // Wait for something to do: an inbound packet, target data, or tick.
            tokio::select! {
                pkt = from_tunnel.recv() => {
                    match pkt {
                        Some(p) => {
                            Self::handle_inbound(p, &mut device, &mut sockets, &mut flows,
                                &mut syn_seen, &mut udp_flows, &mut udp_seen, &ev_tx, &pinger);
                        }
                        None => break, // tunnel closed
                    }
                    // Drain any other immediately-available packets.
                    while let Ok(p) = from_tunnel.try_recv() {
                        Self::handle_inbound(p, &mut device, &mut sockets, &mut flows,
                            &mut syn_seen, &mut udp_flows, &mut udp_seen, &ev_tx, &pinger);
                    }
                }
                ev = ev_rx.recv() => {
                    if let Some(ev) = ev { Self::handle_target_event(ev, &mut device, &mut flows, &mut udp_flows); }
                    while let Ok(ev) = ev_rx.try_recv() {
                        Self::handle_target_event(ev, &mut device, &mut flows, &mut udp_flows);
                    }
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(MAX_TICK_MS)) => {}
            }

            let now = Instant::from_micros(start.elapsed().as_micros() as i64);
            iface.poll(now, &mut device, &mut sockets);
            Self::service_sockets(&mut sockets, &mut flows, &mut udp_flows, &ev_tx, &dialer);

            // Flush produced packets back to the tunnel.
            while let Some(out) = device.tx.pop_front() {
                if to_tunnel.send(out).await.is_err() {
                    return; // tunnel gone
                }
            }

            // Poll again so socket writes become packets promptly.
            iface.poll(now, &mut device, &mut sockets);
            while let Some(out) = device.tx.pop_front() {
                if to_tunnel.send(out).await.is_err() {
                    return;
                }
            }
        }
        debug!("netstack: tunnel closed, stopping");
    }

    /// Inspect an inbound packet; if it is a TCP SYN to a new destination,
    /// create a listening socket so smoltcp will accept it. Then feed it in.
    #[allow(clippy::too_many_arguments)]
    fn handle_inbound<P: Pinger>(
        pkt: Vec<u8>,
        device: &mut ChannelDevice,
        sockets: &mut SocketSet<'static>,
        flows: &mut HashMap<SocketHandle, Flow>,
        syn_seen: &mut HashMap<(SocketAddr, SocketAddr), SocketHandle>,
        udp_flows: &mut HashMap<SocketHandle, UdpFlow>,
        udp_seen: &mut HashMap<SocketAddr, SocketHandle>,
        ev_tx: &mpsc::UnboundedSender<TargetEvent>,
        pinger: &std::sync::Arc<P>,
    ) {
        // ICMP echo is terminated out of band (smoltcp's AnyIP path does not
        // forward it): probe the real target and, if it answers, reflect an
        // echo reply back toward the operator. The request is not fed to smoltcp.
        if let Some(echo) = parse_icmp_echo_request(&pkt) {
            spawn_icmp_relay(echo, pinger.clone(), ev_tx.clone());
            return;
        }
        if let Some((src, dst, is_syn)) = parse_tcp_syn(&pkt) {
            if is_syn {
                let key = (src, dst);
                if !syn_seen.contains_key(&key) {
                    let rx = tcp::SocketBuffer::new(vec![0u8; TCP_RX_BUF]);
                    let tx = tcp::SocketBuffer::new(vec![0u8; TCP_TX_BUF]);
                    let mut sock = tcp::Socket::new(rx, tx);
                    let dst_v4 = match dst.ip() {
                        IpAddr::V4(v4) => v4,
                        IpAddr::V6(_) => {
                            device.rx.push_back(pkt);
                            return;
                        }
                    };
                    let local = IpEndpoint::new(
                        IpAddress::Ipv4(Ipv4Address::from(dst_v4)),
                        dst.port(),
                    );
                    if sock.listen(local).is_ok() {
                        let handle = sockets.add(sock);
                        syn_seen.insert(key, handle);
                        flows.insert(
                            handle,
                            Flow {
                                to_target: mpsc::unbounded_channel().0, // replaced on dial
                                pending_out: VecDeque::new(),
                                dialed: false,
                                target: dst,
                                target_closed: false,
                            },
                        );
                        debug!(%src, %dst, "netstack: accepting new TCP flow");
                    } else {
                        warn!(%dst, "netstack: failed to listen for flow");
                    }
                }
            }
        } else if let Some((src, dst)) = parse_udp(&pkt) {
            // Create one UDP socket per destination endpoint (IPv4 only) the
            // first time we see a datagram to it; smoltcp then delivers.
            if matches!(dst.ip(), IpAddr::V4(_)) && !udp_seen.contains_key(&dst) {
                let rx = udp::PacketBuffer::new(
                    vec![udp::PacketMetadata::EMPTY; UDP_RX_META],
                    vec![0u8; UDP_RX_BUF],
                );
                let tx = udp::PacketBuffer::new(
                    vec![udp::PacketMetadata::EMPTY; UDP_TX_META],
                    vec![0u8; UDP_TX_BUF],
                );
                let mut sock = udp::Socket::new(rx, tx);
                let listen = IpListenEndpoint {
                    addr: Some(ip_addr_of(dst)),
                    port: dst.port(),
                };
                if sock.bind(listen).is_ok() {
                    let handle = sockets.add(sock);
                    udp_seen.insert(dst, handle);
                    udp_flows.insert(
                        handle,
                        UdpFlow {
                            dst,
                            clients: HashMap::new(),
                            pending_out: VecDeque::new(),
                            last_active: StdInstant::now(),
                        },
                    );
                    debug!(%src, %dst, "netstack: accepting new UDP flow");
                } else {
                    warn!(%dst, "netstack: failed to bind UDP socket for flow");
                }
            }
        }
        device.rx.push_back(pkt);
    }

    fn handle_target_event(
        ev: TargetEvent,
        device: &mut ChannelDevice,
        flows: &mut HashMap<SocketHandle, Flow>,
        udp_flows: &mut HashMap<SocketHandle, UdpFlow>,
    ) {
        match ev {
            TargetEvent::Data(handle, data) => {
                if let Some(flow) = flows.get_mut(&handle) {
                    flow.pending_out.extend(data);
                }
            }
            TargetEvent::Closed(handle) => {
                if let Some(flow) = flows.get_mut(&handle) {
                    flow.target_closed = true;
                }
            }
            TargetEvent::UdpData(handle, client, data) => {
                if let Some(flow) = udp_flows.get_mut(&handle) {
                    flow.pending_out.push_back((client, data));
                    flow.last_active = StdInstant::now();
                }
            }
            TargetEvent::UdpClosed(handle, client) => {
                if let Some(flow) = udp_flows.get_mut(&handle) {
                    flow.clients.remove(&client);
                }
            }
            TargetEvent::IcmpReply(pkt) => {
                // Queue the crafted echo reply for the next flush to the tunnel.
                device.tx.push_back(pkt);
            }
        }
    }

    /// Per-tick socket servicing: dial on connect, move bytes both ways, clean
    /// up finished flows.
    fn service_sockets<D: Dialer>(
        sockets: &mut SocketSet<'static>,
        flows: &mut HashMap<SocketHandle, Flow>,
        udp_flows: &mut HashMap<SocketHandle, UdpFlow>,
        ev_tx: &mpsc::UnboundedSender<TargetEvent>,
        dialer: &std::sync::Arc<D>,
    ) {
        Self::service_udp(sockets, udp_flows, ev_tx, dialer);
        let mut done: Vec<SocketHandle> = Vec::new();

        for (handle, flow) in flows.iter_mut() {
            let sock = sockets.get_mut::<tcp::Socket>(*handle);

            // Dial the real target once the flow is active (handshake done).
            if !flow.dialed && sock.is_active() && sock.may_send() {
                let (to_tx, to_rx) = mpsc::unbounded_channel::<Vec<u8>>();
                flow.to_target = to_tx;
                flow.dialed = true;
                spawn_relay(*handle, flow.target, to_rx, ev_tx.clone(), dialer.clone());
                debug!(target = %flow.target, "netstack: dialing target for flow");
            }

            // smoltcp received client bytes -> forward to target.
            while sock.can_recv() {
                let mut buf = [0u8; 16 * 1024];
                match sock.recv_slice(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if flow.dialed && flow.to_target.send(buf[..n].to_vec()).is_err() {
                            // target writer gone
                            flow.target_closed = true;
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }

            // target bytes -> smoltcp send window.
            while sock.can_send() && !flow.pending_out.is_empty() {
                let chunk: Vec<u8> = flow
                    .pending_out
                    .iter()
                    .take(16 * 1024)
                    .copied()
                    .collect();
                match sock.send_slice(&chunk) {
                    Ok(sent) if sent > 0 => {
                        flow.pending_out.drain(..sent);
                    }
                    _ => break,
                }
            }

            // If the target closed and we've flushed everything, close our side.
            if flow.target_closed && flow.pending_out.is_empty() && sock.send_queue() == 0 {
                sock.close();
            }

            // Fully closed in both directions -> reap.
            if !sock.is_open() && !sock.is_active() {
                done.push(*handle);
            }
        }

        for handle in done {
            flows.remove(&handle);
            sockets.remove(handle);
        }
    }

    /// Per-tick UDP servicing: pull client datagrams out of each bound socket
    /// (spawning a relay per new client), push target datagrams back to the
    /// right client, and reap idle flows.
    fn service_udp<D: Dialer>(
        sockets: &mut SocketSet<'static>,
        udp_flows: &mut HashMap<SocketHandle, UdpFlow>,
        ev_tx: &mpsc::UnboundedSender<TargetEvent>,
        dialer: &std::sync::Arc<D>,
    ) {
        let mut done: Vec<SocketHandle> = Vec::new();

        for (handle, flow) in udp_flows.iter_mut() {
            let sock = sockets.get_mut::<udp::Socket>(*handle);

            // client -> target: each datagram carries its client endpoint.
            loop {
                let mut buf = [0u8; 64 * 1024];
                match sock.recv_slice(&mut buf) {
                    Ok((n, meta)) => {
                        let client = sockaddr_of(meta.endpoint);
                        flow.last_active = StdInstant::now();
                        let relay = flow.clients.entry(client).or_insert_with(|| {
                            let (to_tx, to_rx) = mpsc::unbounded_channel::<Vec<u8>>();
                            spawn_udp_relay(
                                *handle,
                                flow.dst,
                                client,
                                to_rx,
                                ev_tx.clone(),
                                dialer.clone(),
                            );
                            debug!(%client, target = %flow.dst, "netstack: new UDP client relay");
                            UdpClient { to_target: to_tx }
                        });
                        if relay.to_target.send(buf[..n].to_vec()).is_err() {
                            flow.clients.remove(&client);
                        }
                    }
                    Err(_) => break,
                }
            }

            // target -> client: preserve datagram boundaries.
            while let Some((client, data)) = flow.pending_out.front() {
                if !sock.can_send() {
                    break;
                }
                match sock.send_slice(data, ip_endpoint_of(*client)) {
                    Ok(()) => {
                        flow.pending_out.pop_front();
                    }
                    Err(_) => break,
                }
            }

            // No close handshake for UDP: reap after an idle period.
            if flow.last_active.elapsed() > UDP_IDLE_TIMEOUT {
                debug!(target = %flow.dst, "netstack: reaping idle UDP flow");
                done.push(*handle);
            }
        }

        for handle in done {
            udp_flows.remove(&handle);
            sockets.remove(handle);
        }
    }
}

/// Parse an IPv4 TCP packet, returning (src, dst, is_pure_syn). Returns `None`
/// for anything that isn't IPv4+TCP.
fn parse_tcp_syn(pkt: &[u8]) -> Option<(SocketAddr, SocketAddr, bool)> {
    if pkt.len() < 20 || (pkt[0] >> 4) != 4 {
        return None;
    }
    let ihl = ((pkt[0] & 0x0f) as usize) * 4;
    if pkt[9] != 6 || pkt.len() < ihl {
        return None; // not TCP
    }
    let src_ip = Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]);
    let dst_ip = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]);
    let tcp = TcpPacket::new_checked(&pkt[ihl..]).ok()?;
    let is_syn = tcp.syn() && !tcp.ack();
    let src = SocketAddr::new(IpAddr::V4(src_ip), tcp.src_port());
    let dst = SocketAddr::new(IpAddr::V4(dst_ip), tcp.dst_port());
    Some((src, dst, is_syn))
}

/// Parse an inbound IPv4 ICMP echo *request*, returning its fields. Returns
/// `None` for anything that isn't IPv4+ICMP echo request or is truncated.
fn parse_icmp_echo_request(pkt: &[u8]) -> Option<IcmpEcho> {
    if pkt.len() < 20 || (pkt[0] >> 4) != 4 {
        return None;
    }
    let ihl = ((pkt[0] & 0x0f) as usize) * 4;
    if pkt[9] != 1 || pkt.len() < ihl {
        return None; // not ICMP
    }
    let src = Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]);
    let dst = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]);
    let icmp = Icmpv4Packet::new_checked(&pkt[ihl..]).ok()?;
    if icmp.msg_type() != Icmpv4Message::EchoRequest {
        return None;
    }
    Some(IcmpEcho {
        src,
        dst,
        ident: icmp.echo_ident(),
        seq_no: icmp.echo_seq_no(),
        data: icmp.data().to_vec(),
    })
}

/// Build the IPv4 ICMP echo *reply* for a request, reflecting it back toward the
/// operator: the reply's source is the pinged host, its destination the original
/// sender, with the same identifier/sequence/payload. smoltcp fills the IP and
/// ICMP checksums.
fn craft_echo_reply(echo: &IcmpEcho) -> Vec<u8> {
    let caps = ChecksumCapabilities::default();
    let icmp = Icmpv4Repr::EchoReply {
        ident: echo.ident,
        seq_no: echo.seq_no,
        data: &echo.data,
    };
    let ip = Ipv4Repr {
        src_addr: Ipv4Address::from(echo.dst),
        dst_addr: Ipv4Address::from(echo.src),
        next_header: IpProtocol::Icmp,
        payload_len: icmp.buffer_len(),
        hop_limit: 64,
    };
    let mut buf = vec![0u8; ip.buffer_len() + icmp.buffer_len()];
    {
        let mut ip_pkt = Ipv4Packet::new_unchecked(&mut buf);
        ip.emit(&mut ip_pkt, &caps);
        let mut icmp_pkt = Icmpv4Packet::new_unchecked(ip_pkt.payload_mut());
        icmp.emit(&mut icmp_pkt, &caps);
    }
    buf
}

/// Probe the real target for an inbound echo request; if it answers, emit a
/// reflected echo reply back toward the operator via `ev_tx`.
fn spawn_icmp_relay<P: Pinger>(
    echo: IcmpEcho,
    pinger: std::sync::Arc<P>,
    ev_tx: mpsc::UnboundedSender<TargetEvent>,
) {
    tokio::spawn(async move {
        match pinger
            .ping(echo.dst, echo.ident, echo.seq_no, &echo.data, PING_TIMEOUT)
            .await
        {
            Ok(()) => {
                let reply = craft_echo_reply(&echo);
                let _ = ev_tx.send(TargetEvent::IcmpReply(reply));
            }
            Err(e) => {
                debug!(target = %echo.dst, error = %e, "netstack: ICMP probe failed (unreachable/timeout)")
            }
        }
    });
}

/// IPv4 address of a socket addr as a smoltcp [`IpAddress`]. The UDP path is
/// IPv4-only (see [`parse_udp`]), so a v6 address here is a bug.
fn ip_addr_of(sa: SocketAddr) -> IpAddress {
    match sa.ip() {
        IpAddr::V4(v4) => IpAddress::Ipv4(v4),
        IpAddr::V6(_) => unreachable!("netstack UDP path is IPv4-only"),
    }
}

/// Build a smoltcp [`IpEndpoint`] from an IPv4 socket addr.
fn ip_endpoint_of(sa: SocketAddr) -> IpEndpoint {
    IpEndpoint::new(ip_addr_of(sa), sa.port())
}

/// Convert a smoltcp [`IpEndpoint`] (IPv4) back to a [`SocketAddr`].
fn sockaddr_of(ep: IpEndpoint) -> SocketAddr {
    match ep.addr {
        IpAddress::Ipv4(v4) => SocketAddr::new(IpAddr::V4(v4), ep.port),
        #[allow(unreachable_patterns)]
        _ => unreachable!("netstack UDP path is IPv4-only"),
    }
}

/// Parse an IPv4 UDP packet, returning (src, dst). Returns `None` for anything
/// that isn't IPv4+UDP or is truncated.
fn parse_udp(pkt: &[u8]) -> Option<(SocketAddr, SocketAddr)> {
    if pkt.len() < 20 || (pkt[0] >> 4) != 4 {
        return None;
    }
    let ihl = ((pkt[0] & 0x0f) as usize) * 4;
    if pkt[9] != 17 || pkt.len() < ihl + 8 {
        return None; // not UDP, or no room for the UDP header
    }
    let src_ip = Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]);
    let dst_ip = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]);
    let udp = UdpPacket::new_checked(&pkt[ihl..]).ok()?;
    let src = SocketAddr::new(IpAddr::V4(src_ip), udp.src_port());
    let dst = SocketAddr::new(IpAddr::V4(dst_ip), udp.dst_port());
    Some((src, dst))
}

/// Spawn a per-(destination,client) UDP relay: dial a real connected UDP socket
/// to the target, then shuttle datagrams. `to_rx` carries client→target
/// datagrams; target→client datagrams go back via `ev_tx`.
fn spawn_udp_relay<D: Dialer>(
    handle: SocketHandle,
    dst: SocketAddr,
    client: SocketAddr,
    mut to_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    ev_tx: mpsc::UnboundedSender<TargetEvent>,
    dialer: std::sync::Arc<D>,
) {
    tokio::spawn(async move {
        let sock = match dialer.dial_udp(dst).await {
            Ok(s) => s,
            Err(e) => {
                warn!(%dst, error = %e, "netstack: UDP dial failed");
                let _ = ev_tx.send(TargetEvent::UdpClosed(handle, client));
                return;
            }
        };
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            tokio::select! {
                out = to_rx.recv() => match out {
                    Some(data) => {
                        if sock.send(&data).await.is_err() { break; }
                    }
                    None => break, // flow dropped this client
                },
                r = sock.recv(&mut buf) => match r {
                    Ok(n) => {
                        if ev_tx
                            .send(TargetEvent::UdpData(handle, client, buf[..n].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => break,
                },
            }
        }
        let _ = ev_tx.send(TargetEvent::UdpClosed(handle, client));
    });
}

/// Spawn the per-flow relay: dial the target, then shuttle bytes between the
/// real socket and the poll loop (via `to_rx` for client→target and `ev_tx` for
/// target→client).
fn spawn_relay<D: Dialer>(
    handle: SocketHandle,
    target: SocketAddr,
    mut to_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    ev_tx: mpsc::UnboundedSender<TargetEvent>,
    dialer: std::sync::Arc<D>,
) {
    tokio::spawn(async move {
        let stream = match dialer.dial(target).await {
            Ok(s) => s,
            Err(e) => {
                warn!(%target, error = %e, "netstack: dial failed");
                let _ = ev_tx.send(TargetEvent::Closed(handle));
                return;
            }
        };
        let (mut rd, mut wr) = stream.into_split();

        // client -> target
        let writer = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            while let Some(buf) = to_rx.recv().await {
                if wr.write_all(&buf).await.is_err() {
                    break;
                }
            }
            let _ = wr.shutdown().await;
        });

        // target -> client
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match rd.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    if ev_tx.send(TargetEvent::Data(handle, buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = ev_tx.send(TargetEvent::Closed(handle));
        writer.abort();
    });
}

#[cfg(test)]
mod icmp_tests {
    use super::*;

    /// Build a well-formed IPv4 ICMP echo *request* packet for tests.
    fn echo_request(src: Ipv4Addr, dst: Ipv4Addr, ident: u16, seq: u16, data: &[u8]) -> Vec<u8> {
        let caps = ChecksumCapabilities::default();
        let icmp = Icmpv4Repr::EchoRequest { ident, seq_no: seq, data };
        let ip = Ipv4Repr {
            src_addr: Ipv4Address::from(src),
            dst_addr: Ipv4Address::from(dst),
            next_header: IpProtocol::Icmp,
            payload_len: icmp.buffer_len(),
            hop_limit: 64,
        };
        let mut buf = vec![0u8; ip.buffer_len() + icmp.buffer_len()];
        {
            let mut ipp = Ipv4Packet::new_unchecked(&mut buf);
            ip.emit(&mut ipp, &caps);
            let mut icp = Icmpv4Packet::new_unchecked(ipp.payload_mut());
            icmp.emit(&mut icp, &caps);
        }
        buf
    }

    #[test]
    fn parse_echo_request_extracts_fields() {
        let src = Ipv4Addr::new(10, 88, 0, 1);
        let dst = Ipv4Addr::new(10, 88, 0, 9);
        let data = b"vyuh-ping-payload";
        let pkt = echo_request(src, dst, 0x1234, 7, data);
        let echo = parse_icmp_echo_request(&pkt).expect("should parse echo request");
        assert_eq!(echo.src, src);
        assert_eq!(echo.dst, dst);
        assert_eq!(echo.ident, 0x1234);
        assert_eq!(echo.seq_no, 7);
        assert_eq!(echo.data, data);
    }

    #[test]
    fn parse_rejects_non_icmp_echo() {
        // Too short / not IPv4.
        assert!(parse_icmp_echo_request(&[0u8; 10]).is_none());
        // IPv4 but protocol 6 (TCP), not ICMP.
        let mut tcp = vec![0u8; 40];
        tcp[0] = 0x45;
        tcp[9] = 6;
        assert!(parse_icmp_echo_request(&tcp).is_none());
    }

    #[test]
    fn craft_reply_reflects_request_with_valid_checksums() {
        let src = Ipv4Addr::new(10, 88, 0, 1);
        let dst = Ipv4Addr::new(10, 88, 0, 9);
        let data = b"abcdefgh";
        let echo = parse_icmp_echo_request(&echo_request(src, dst, 0x5aa5, 42, data)).unwrap();
        let reply = craft_echo_reply(&echo);

        assert_eq!(reply[0] >> 4, 4, "IPv4");
        let ihl = ((reply[0] & 0x0f) as usize) * 4;
        assert_eq!(reply[9], 1, "ICMP protocol");
        // Addresses are swapped: reply comes from the pinged host to the sender.
        assert_eq!(Ipv4Addr::new(reply[12], reply[13], reply[14], reply[15]), dst);
        assert_eq!(Ipv4Addr::new(reply[16], reply[17], reply[18], reply[19]), src);

        // Parsing with checksum verification enabled confirms both checksums.
        let caps = ChecksumCapabilities::default();
        let icmp_pkt = Icmpv4Packet::new_checked(&reply[ihl..]).expect("icmp length ok");
        let repr = Icmpv4Repr::parse(&icmp_pkt, &caps).expect("icmp checksum valid");
        match repr {
            Icmpv4Repr::EchoReply { ident, seq_no, data: d } => {
                assert_eq!(ident, 0x5aa5);
                assert_eq!(seq_no, 42);
                assert_eq!(d, data);
            }
            other => panic!("expected echo reply, got {other:?}"),
        }
        assert!(reply_matches(&reply, 0x5aa5, 42));
        assert!(!reply_matches(&reply, 0x5aa5, 43));
    }

    #[tokio::test]
    async fn direct_pinger_sees_loopback_reply() {
        use socket2::{Domain, Protocol, Socket, Type};
        // Needs CAP_NET_RAW; skip cleanly where raw ICMP sockets are unavailable.
        if Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4)).is_err() {
            eprintln!("skipping DirectPinger test: no raw ICMP socket (CAP_NET_RAW)");
            return;
        }
        // Loopback always answers its own echo, and DirectPinger must match the
        // reply (type 0) while ignoring the request the kernel loops back
        // (type 8). (A "target down" assertion is intentionally not made here:
        // some network fabrics answer echo for arbitrary addresses, so the
        // failure path is covered deterministically with a mock pinger in the
        // integration tests.)
        DirectPinger
            .ping(Ipv4Addr::new(127, 0, 0, 1), 0xabcd, 1, b"hi", Duration::from_secs(2))
            .await
            .expect("loopback should answer an echo");
    }
}
