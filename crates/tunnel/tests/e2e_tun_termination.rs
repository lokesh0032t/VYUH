//! End-to-end agent-side TUN termination test, through a real kernel TUN.
//!
//! Topology (all on one host):
//!
//! ```text
//!   OS TcpStream  --connect 10.84.0.5:9999-->  kernel route -> TUN (vyuht-ns0)
//!       ^                                                         |
//!       |                                                   bridge_device
//!       |                                                         v
//!   echo reply  <--- Netstack (smoltcp termination) <--- IP packets (SYN...)
//!       ^                         |
//!       |                   test Dialer (redirects every target to the echo
//!       +-------------------      server on 127.0.0.1)
//! ```
//!
//! The OS kernel is the real TCP *client*; the Netstack terminates the flow and
//! the test `Dialer` connects it to a local echo server. A payload that
//! round-trips proves real TCP termination over the TUN, not a simulation.
//!
//! Requires CAP_NET_ADMIN and /dev/net/tun; skips cleanly otherwise.

#![cfg(target_os = "linux")]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use vyuh_tun::{bridge_device, can_create_tun, TunConfig, TunDevice};
use vyuh_tunnel::netstack::{Dialer, DirectPinger, Netstack};

/// A dialer that ignores the flow's real destination and connects to the test
/// echo server instead (single-host test).
struct RedirectDialer {
    echo: SocketAddr,
}

#[async_trait]
impl Dialer for RedirectDialer {
    async fn dial(&self, _target: SocketAddr) -> std::io::Result<TcpStream> {
        TcpStream::connect(self.echo).await
    }
}

async fn spawn_echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if sock.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    addr
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_flow_terminates_through_tun() {
    if !can_create_tun() {
        eprintln!("skipping TUN termination test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

    // Echo server the Netstack will relay every flow to.
    let echo = spawn_echo().await;

    // Real TUN device + kernel route for 10.84.0.0/24.
    let dev = Arc::new(
        TunDevice::create(&TunConfig {
            name: "vyuhtns0".into(),
            mtu: 1400,
        })
        .expect("create TUN"),
    );
    dev.set_ipv4(Ipv4Addr::new(10, 84, 0, 1), Ipv4Addr::new(255, 255, 255, 0))
        .expect("addr");
    dev.set_up().expect("up");

    // Bridge the device to packet channels and run the Netstack over them.
    let bridge = bridge_device(dev.clone(), 1400, 256);
    let from_iface = bridge.from_iface;
    let to_iface = bridge.to_iface;
    let read_task = bridge.read_task;
    let dialer = Arc::new(RedirectDialer { echo });
    let ns = Netstack::new(1400);
    let ns_task = tokio::spawn(ns.run(from_iface, to_iface, dialer, Arc::new(DirectPinger)));

    // The OS connects to an in-subnet address; the kernel routes it out the TUN.
    let target: SocketAddr = "10.84.0.5:9999".parse().unwrap();
    let connect = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(target))
        .await
        .expect("connect timed out")
        .expect("connect failed");
    let mut client = connect;

    // Send a payload; expect the echo back through the whole path.
    let payload = b"vyuh-tun-termination-roundtrip";
    client.write_all(payload).await.expect("write");

    let mut buf = vec![0u8; payload.len()];
    tokio::time::timeout(Duration::from_secs(5), client.read_exact(&mut buf))
        .await
        .expect("read timed out")
        .expect("read failed");
    assert_eq!(&buf, payload, "payload must round-trip through TUN termination");

    // Teardown: aborting the Netstack drops the packet receiver, and dropping
    // the device closes the fd, so the bridge loops wind down.
    drop(client);
    ns_task.abort();
    drop(dev);
    let _ = tokio::time::timeout(Duration::from_secs(2), read_task).await;
}
