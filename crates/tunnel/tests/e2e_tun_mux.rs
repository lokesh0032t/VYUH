//! Full TUN-tunnel path over the multiplexer:
//!
//! ```text
//!  OS TcpStream --> kernel route --> TUN (controller) --> TunPump
//!      ^                                                      | (framed packets)
//!      |                                                   Mux stream
//!      |                                                      v
//!   echo reply <-- test Dialer <-- Netstack <-- serve_tun_stream (agent)
//! ```
//!
//! This exercises the same mechanism the live controller/agent use: a TUN
//! device on the controller side, packets framed by `TunPump` over a mux
//! stream, and the agent terminating them with `serve_tun_stream`. The two mux
//! ends are joined by an in-memory duplex (TLS is covered separately by the
//! SOCKS5 pivot test). Requires CAP_NET_ADMIN; skips cleanly otherwise.

#![cfg(target_os = "linux")]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use vyuh_protocol::TunnelKind;
use vyuh_tun::{bridge_device, can_create_tun, TunConfig, TunDevice};
use vyuh_tunnel::netstack::{Dialer, DirectPinger};
use vyuh_tunnel::{serve_tun_stream, Mux, Role, TunPump, TUN_DEST};
use vyuh_core::TunnelId;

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
        while let Ok((mut sock, _)) = listener.accept().await {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tun_tunnel_over_mux_round_trips() {
    if !can_create_tun() {
        eprintln!("skipping TUN-over-mux test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

    let echo = spawn_echo().await;

    // Two mux ends joined by an in-memory duplex.
    let (c_io, a_io) = tokio::io::duplex(256 * 1024);
    let controller_mux = Mux::start(c_io, Role::Controller);
    let mut agent_mux = Mux::start(a_io, Role::Agent);
    let mut incoming = agent_mux.take_incoming().expect("incoming");

    // Agent: accept the TUN stream and terminate it via the netstack.
    let dialer = Arc::new(RedirectDialer { echo });
    tokio::spawn(async move {
        if let Some(req) = incoming.recv().await {
            assert_eq!(req.dest, TUN_DEST, "expected a TUN stream request");
            let stream = req.accept().await.expect("accept");
            serve_tun_stream(stream, dialer, Arc::new(DirectPinger), 1400).await;
        }
    });

    // Controller: open a TUN tunnel + stream, create a TUN device, and pump
    // packets between the device and the mux stream.
    let handle = controller_mux.handle();
    let tid = TunnelId::new();
    handle.open_tunnel(tid, TunnelKind::Tun).await.expect("open tunnel");
    let stream = handle.open_stream(tid, TUN_DEST).await.expect("open stream");

    let dev = Arc::new(
        TunDevice::create(&TunConfig {
            name: "vyuhmux0".into(),
            mtu: 1400,
        })
        .expect("create TUN"),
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

    // OS connects into the TUN subnet; the whole path should relay to echo.
    let target: SocketAddr = "10.88.0.9:9999".parse().unwrap();
    let mut client = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect(target))
        .await
        .expect("connect timed out")
        .expect("connect failed");

    let payload = b"vyuh-tun-over-mux";
    client.write_all(payload).await.expect("write");
    let mut buf = vec![0u8; payload.len()];
    tokio::time::timeout(Duration::from_secs(6), client.read_exact(&mut buf))
        .await
        .expect("read timed out")
        .expect("read failed");
    assert_eq!(&buf, payload, "payload must round-trip through the TUN tunnel over the mux");

    drop(client);
    pump_task.abort();
    drop(dev);
    let _ = tokio::time::timeout(Duration::from_secs(2), read_task).await;
}
