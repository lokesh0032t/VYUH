//! End-to-end agent-side UDP termination test, through a real kernel TUN.
//!
//! Topology (all on one host):
//!
//! ```text
//!   OS UdpSocket  --sendto 10.85.0.5:9999-->  kernel route -> TUN (vyuhuns0)
//!       ^                                                        |
//!       |                                                  bridge_device
//!       |                                                        v
//!   echo reply  <--- Netstack (smoltcp UDP termination) <--- IP/UDP datagram
//!       ^                         |
//!       |                   test Dialer (redirects every target to the UDP
//!       +-------------------      echo server on 127.0.0.1)
//! ```
//!
//! The OS kernel is the real UDP *client*; the Netstack terminates the flow and
//! the test `Dialer` connects it to a local UDP echo server. A datagram that
//! round-trips proves real UDP termination over the TUN, not a simulation.
//!
//! Requires CAP_NET_ADMIN and /dev/net/tun; skips cleanly otherwise.

#![cfg(target_os = "linux")]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::{TcpStream, UdpSocket};

use vyuh_tun::{bridge_device, can_create_tun, TunConfig, TunDevice};
use vyuh_tunnel::netstack::{Dialer, DirectPinger, Netstack};

/// Redirects every flow's real destination to the test echo server.
struct RedirectDialer {
    echo: SocketAddr,
}

#[async_trait]
impl Dialer for RedirectDialer {
    async fn dial(&self, _target: SocketAddr) -> std::io::Result<TcpStream> {
        // Not used by this test, but the trait requires it.
        TcpStream::connect(self.echo).await
    }

    async fn dial_udp(&self, _target: SocketAddr) -> std::io::Result<UdpSocket> {
        let sock = UdpSocket::bind("0.0.0.0:0").await?;
        sock.connect(self.echo).await?;
        Ok(sock)
    }
}

/// A UDP echo server that sends each datagram's payload back to its sender.
async fn spawn_udp_echo() -> SocketAddr {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65536];
        loop {
            match sock.recv_from(&mut buf).await {
                Ok((n, from)) => {
                    let _ = sock.send_to(&buf[..n], from).await;
                }
                Err(_) => break,
            }
        }
    });
    addr
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn udp_flow_terminates_through_tun() {
    if !can_create_tun() {
        eprintln!("skipping UDP TUN termination test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

    let echo = spawn_udp_echo().await;

    // Real TUN device + kernel route for 10.85.0.0/24.
    let dev = Arc::new(
        TunDevice::create(&TunConfig {
            name: "vyuhuns0".into(),
            mtu: 1400,
        })
        .expect("create TUN"),
    );
    dev.set_ipv4(Ipv4Addr::new(10, 85, 0, 1), Ipv4Addr::new(255, 255, 255, 0))
        .expect("addr");
    dev.set_up().expect("up");

    let bridge = bridge_device(dev.clone(), 1400, 256);
    let from_iface = bridge.from_iface;
    let to_iface = bridge.to_iface;
    let read_task = bridge.read_task;
    let dialer = Arc::new(RedirectDialer { echo });
    let ns = Netstack::new(1400);
    let ns_task = tokio::spawn(ns.run(from_iface, to_iface, dialer, Arc::new(DirectPinger)));

    // The OS sends to an in-subnet address; the kernel routes it out the TUN.
    let target: SocketAddr = "10.85.0.5:9999".parse().unwrap();
    let client = UdpSocket::bind("0.0.0.0:0").await.expect("bind client");
    client.connect(target).await.expect("connect client");

    // A datagram should round-trip through the whole path.
    let payload = b"vyuh-udp-termination-roundtrip";
    // Retry a few times: the first datagram also triggers flow+relay setup, and
    // UDP gives us no handshake to wait on.
    let mut got = None;
    for _ in 0..10 {
        client.send(payload).await.expect("send");
        let mut buf = vec![0u8; payload.len()];
        match tokio::time::timeout(Duration::from_millis(500), client.recv(&mut buf)).await {
            Ok(Ok(n)) => {
                got = Some(buf[..n].to_vec());
                break;
            }
            _ => continue,
        }
    }

    assert_eq!(
        got.as_deref(),
        Some(&payload[..]),
        "UDP payload must round-trip through TUN termination"
    );

    drop(client);
    ns_task.abort();
    drop(dev);
    let _ = tokio::time::timeout(Duration::from_secs(2), read_task).await;
}
