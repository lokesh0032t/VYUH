//! ICMP echo termination through the agent-side netstack.
//!
//! Two layers of coverage:
//!
//! 1. `netstack_*` — drive the [`Netstack`] directly with a crafted ICMP echo
//!    request and a mock [`Pinger`], asserting a correct echo reply comes back
//!    when the probe succeeds and nothing comes back when it fails. Fully
//!    deterministic, no kernel needed.
//! 2. `ping_through_routed_tun` — the real path: a kernel TUN device on the
//!    "controller" side, packets framed over a mux stream, and the agent
//!    terminating them with `serve_tun_stream`. A raw ICMP socket pings an
//!    address routed to the TUN; the agent probes a stand-in host (loopback via
//!    a redirect pinger) and reflects the reply. Requires CAP_NET_ADMIN +
//!    CAP_NET_RAW; skips cleanly otherwise.

#![cfg(target_os = "linux")]

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{
    Icmpv4Message, Icmpv4Packet, Icmpv4Repr, IpProtocol, Ipv4Address, Ipv4Packet, Ipv4Repr,
};
use tokio::sync::mpsc;

use vyuh_tunnel::netstack::{DirectDialer, DirectPinger, Pinger};
use vyuh_tunnel::Netstack;

/// A pinger whose result is fixed, for deterministic netstack tests.
struct MockPinger {
    reachable: bool,
}

#[async_trait]
impl Pinger for MockPinger {
    async fn ping(
        &self,
        _dst: Ipv4Addr,
        _ident: u16,
        _seq_no: u16,
        _payload: &[u8],
        _timeout: Duration,
    ) -> std::io::Result<()> {
        if self.reachable {
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "mock: target down",
            ))
        }
    }
}

/// A pinger that ignores the requested target and probes loopback, which is
/// always up — a stand-in for a host reachable from the agent.
struct RedirectPinger;

#[async_trait]
impl Pinger for RedirectPinger {
    async fn ping(
        &self,
        _dst: Ipv4Addr,
        ident: u16,
        seq_no: u16,
        payload: &[u8],
        timeout: Duration,
    ) -> std::io::Result<()> {
        DirectPinger
            .ping(Ipv4Addr::new(127, 0, 0, 1), ident, seq_no, payload, timeout)
            .await
    }
}

/// Build an IPv4 ICMP echo request packet.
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

/// Assert a raw IPv4 packet is an ICMP echo reply with the given fields.
fn assert_echo_reply(pkt: &[u8], from: Ipv4Addr, to: Ipv4Addr, ident: u16, seq: u16, data: &[u8]) {
    assert_eq!(pkt[0] >> 4, 4, "IPv4");
    let ihl = ((pkt[0] & 0x0f) as usize) * 4;
    assert_eq!(pkt[9], 1, "ICMP");
    assert_eq!(Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]), from);
    assert_eq!(Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]), to);
    let icmp = Icmpv4Packet::new_checked(&pkt[ihl..]).expect("icmp length ok");
    assert_eq!(icmp.msg_type(), Icmpv4Message::EchoReply);
    assert_eq!(icmp.echo_ident(), ident);
    assert_eq!(icmp.echo_seq_no(), seq);
    assert_eq!(icmp.data(), data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn netstack_reflects_echo_when_target_reachable() {
    let (to_ns, ns_in) = mpsc::channel::<Vec<u8>>(16);
    let (ns_out, mut from_ns) = mpsc::channel::<Vec<u8>>(16);
    let ns = Netstack::new(1400);
    let task = tokio::spawn(ns.run(
        ns_in,
        ns_out,
        Arc::new(DirectDialer),
        Arc::new(MockPinger { reachable: true }),
    ));

    let src = Ipv4Addr::new(10, 88, 0, 1);
    let dst = Ipv4Addr::new(10, 88, 0, 9);
    let data = b"vyuh-icmp-roundtrip";
    to_ns.send(echo_request(src, dst, 0x4242, 5, data)).await.unwrap();

    let reply = tokio::time::timeout(Duration::from_secs(3), from_ns.recv())
        .await
        .expect("timed out waiting for echo reply")
        .expect("netstack should emit an echo reply");
    // The reply comes from the pinged host back to the sender.
    assert_echo_reply(&reply, dst, src, 0x4242, 5, data);

    drop(to_ns);
    let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn netstack_stays_silent_when_target_unreachable() {
    let (to_ns, ns_in) = mpsc::channel::<Vec<u8>>(16);
    let (ns_out, mut from_ns) = mpsc::channel::<Vec<u8>>(16);
    let ns = Netstack::new(1400);
    let task = tokio::spawn(ns.run(
        ns_in,
        ns_out,
        Arc::new(DirectDialer),
        Arc::new(MockPinger { reachable: false }),
    ));

    to_ns
        .send(echo_request(
            Ipv4Addr::new(10, 88, 0, 1),
            Ipv4Addr::new(10, 88, 0, 9),
            0x4242,
            5,
            b"no-reply-expected",
        ))
        .await
        .unwrap();

    // No echo reply should be produced for an unreachable target.
    let got = tokio::time::timeout(Duration::from_millis(800), from_ns.recv()).await;
    assert!(
        got.is_err(),
        "no packet should be emitted when the target does not answer, got {got:?}"
    );

    drop(to_ns);
    let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
}

// ---- Real kernel TUN path ----

use std::sync::atomic::{AtomicU32, Ordering};
use vyuh_tun::{bridge_device, can_create_tun, TunConfig, TunDevice};
use vyuh_tunnel::{serve_tun_stream, Mux, Role, TunPump, TUN_DEST};
use vyuh_core::TunnelId;
use vyuh_protocol::TunnelKind;

static IFACE_SEQ: AtomicU32 = AtomicU32::new(0);

/// Send one ICMP echo to `dst` via a raw socket and wait (up to `timeout`) for a
/// matching echo reply. Returns the reply payload on success. Blocking.
fn raw_ping(dst: Ipv4Addr, ident: u16, seq: u16, payload: &[u8], timeout: Duration) -> Option<Vec<u8>> {
    use socket2::{Domain, Protocol, SockAddr, Socket, Type};
    use std::net::SocketAddrV4;
    use std::time::Instant;

    let sock = Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4)).ok()?;
    sock.set_read_timeout(Some(timeout)).ok()?;

    let req = Icmpv4Repr::EchoRequest { ident, seq_no: seq, data: payload };
    let mut bytes = vec![0u8; req.buffer_len()];
    {
        let mut pkt = Icmpv4Packet::new_unchecked(&mut bytes);
        req.emit(&mut pkt, &ChecksumCapabilities::default());
    }
    sock.send_to(&bytes, &SockAddr::from(SocketAddrV4::new(dst, 0))).ok()?;

    let deadline = Instant::now() + timeout;
    let mut buf = [std::mem::MaybeUninit::<u8>::uninit(); 2048];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        sock.set_read_timeout(Some(remaining)).ok()?;
        let n = sock.recv(&mut buf).ok()?;
        let data = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n) };
        if data.len() < 20 || (data[0] >> 4) != 4 {
            continue;
        }
        let ihl = ((data[0] & 0x0f) as usize) * 4;
        if data[9] != 1 || data.len() < ihl {
            continue;
        }
        if let Ok(icmp) = Icmpv4Packet::new_checked(&data[ihl..]) {
            if icmp.msg_type() == Icmpv4Message::EchoReply
                && icmp.echo_ident() == ident
                && icmp.echo_seq_no() == seq
            {
                return Some(icmp.data().to_vec());
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ping_through_routed_tun() {
    if !can_create_tun() {
        eprintln!("skipping ping-through-TUN test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }
    {
        use socket2::{Domain, Protocol, Socket, Type};
        if Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4)).is_err() {
            eprintln!("skipping ping-through-TUN test: no raw ICMP socket (CAP_NET_RAW)");
            return;
        }
    }

    // Two mux ends joined by an in-memory duplex.
    let (c_io, a_io) = tokio::io::duplex(256 * 1024);
    let controller_mux = Mux::start(c_io, Role::Controller);
    let mut agent_mux = Mux::start(a_io, Role::Agent);
    let mut incoming = agent_mux.take_incoming().expect("incoming");

    // Agent: terminate the TUN stream; probe a reachable stand-in (loopback).
    tokio::spawn(async move {
        if let Some(req) = incoming.recv().await {
            assert_eq!(req.dest, TUN_DEST, "expected a TUN stream request");
            let stream = req.accept().await.expect("accept");
            serve_tun_stream(stream, Arc::new(DirectDialer), Arc::new(RedirectPinger), 1400).await;
        }
    });

    // Controller: open the TUN tunnel + stream, create the device, and pump.
    let handle = controller_mux.handle();
    let tid = TunnelId::new();
    handle.open_tunnel(tid, TunnelKind::Tun).await.expect("open tunnel");
    let stream = handle.open_stream(tid, TUN_DEST).await.expect("open stream");

    let name = format!("vyuhicmp{}", IFACE_SEQ.fetch_add(1, Ordering::Relaxed));
    let dev = Arc::new(
        TunDevice::create(&TunConfig { name: name.clone(), mtu: 1400 }).expect("create TUN"),
    );
    dev.set_ipv4(Ipv4Addr::new(10, 88, 0, 1), Ipv4Addr::new(255, 255, 255, 0))
        .expect("addr");
    dev.set_up().expect("up");

    let bridge = bridge_device(dev.clone(), 1400, 256);
    let from_iface = bridge.from_iface;
    let to_iface = bridge.to_iface;
    let read_task = bridge.read_task;
    let pump = TunPump::new(from_iface, to_iface);
    let pump_task = tokio::spawn(pump.run(stream));

    // Ping an address routed into the TUN subnet; expect a reflected reply.
    // Retry a few times to absorb device/pump startup latency.
    let target = Ipv4Addr::new(10, 88, 0, 9);
    let payload = b"vyuh-kernel-ping";
    let mut got = None;
    for seq in 1..=10u16 {
        let p = payload.to_vec();
        let reply =
            tokio::task::spawn_blocking(move || raw_ping(target, 0x7acd, seq, &p, Duration::from_millis(800)))
                .await
                .unwrap();
        if reply.is_some() {
            got = reply;
            break;
        }
    }

    pump_task.abort();
    drop(dev);
    let _ = tokio::time::timeout(Duration::from_secs(2), read_task).await;

    assert_eq!(
        got.as_deref(),
        Some(&payload[..]),
        "ping to a TUN-routed host must be answered through the netstack ICMP path"
    );
}
