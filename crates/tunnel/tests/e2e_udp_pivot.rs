//! End-to-end UDP pivot: a SOCKS5 UDP ASSOCIATE whose datagrams egress through
//! an agent over the mux.
//!
//! SOCKS5 UDP client → controller SOCKS5 relay (TunnelUdpConnector) → mux →
//! agent (serve_egress → serve_udp_stream) → real UDP echo server → back.
//!
//! The SOCKS control connection is an in-memory duplex; the UDP relay and the
//! egress target are real sockets, so a datagram that round-trips proves real
//! UDP carriage through the whole pivot.

use std::net::{SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UdpSocket;

use vyuh_core::TunnelId;
use vyuh_protocol::TunnelKind;
use vyuh_socks5::{AuthConfig, DirectConnector, Socks5Server};
use vyuh_tunnel::{serve_egress, Mux, Role, TunnelUdpConnector};

async fn spawn_udp_echo() -> SocketAddr {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65535];
        while let Ok((n, from)) = sock.recv_from(&mut buf).await {
            let _ = sock.send_to(&buf[..n], from).await;
        }
    });
    addr
}

fn encode_v4(addr: SocketAddrV4, out: &mut Vec<u8>) {
    out.push(0x01);
    out.extend_from_slice(&addr.ip().octets());
    out.extend_from_slice(&addr.port().to_be_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn socks5_udp_associate_over_tunnel() {
    let echo = spawn_udp_echo().await;
    let echo_v4 = match echo {
        SocketAddr::V4(v4) => v4,
        _ => unreachable!(),
    };

    // The "network" between controller and agent.
    let (ctrl_io, agent_io) = tokio::io::duplex(64 * 1024);
    let mut agent_mux = Mux::start(agent_io, Role::Agent);
    tokio::spawn(serve_egress(agent_mux.take_incoming().unwrap()));

    let ctrl_mux = Mux::start(ctrl_io, Role::Controller);
    let handle = ctrl_mux.handle();
    let tunnel_id = TunnelId::new();
    handle
        .open_tunnel(tunnel_id, TunnelKind::Socks5)
        .await
        .expect("tunnel open");

    // SOCKS5 server: TCP egress direct (unused here), UDP egress through the agent.
    let server = Arc::new(
        Socks5Server::new(DirectConnector, AuthConfig::NoAuth).with_udp(
            Arc::new(TunnelUdpConnector::new(handle, tunnel_id)),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        ),
    );

    let (mut client, server_side) = tokio::io::duplex(64 * 1024);
    let srv = tokio::spawn(async move { server.handle_client(server_side).await });

    // SOCKS5 handshake + UDP ASSOCIATE.
    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();
    assert_eq!(method, [0x05, 0x00]);

    client
        .write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await
        .unwrap();
    let mut rep = [0u8; 10];
    client.read_exact(&mut rep).await.unwrap();
    assert_eq!(rep[1], 0x00, "UDP ASSOCIATE should succeed over the tunnel");
    let relay = SocketAddrV4::new(
        std::net::Ipv4Addr::new(rep[4], rep[5], rep[6], rep[7]),
        u16::from_be_bytes([rep[8], rep[9]]),
    );

    // Send an encapsulated datagram for the echo target through the relay.
    let cli = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let payload = b"vyuh-udp-pivot-roundtrip";
    let mut dg = vec![0x00, 0x00, 0x00];
    encode_v4(echo_v4, &mut dg);
    dg.extend_from_slice(payload);

    // Retry: first datagram also drives relay + agent-socket setup.
    let mut got = None;
    for _ in 0..10 {
        cli.send_to(&dg, relay).await.unwrap();
        let mut rbuf = vec![0u8; 65535];
        match tokio::time::timeout(Duration::from_millis(500), cli.recv(&mut rbuf)).await {
            Ok(Ok(n)) if n >= 10 => {
                got = Some(rbuf[10..n].to_vec());
                break;
            }
            _ => continue,
        }
    }
    assert_eq!(
        got.as_deref(),
        Some(&payload[..]),
        "UDP payload must round-trip through the agent-tunneled relay"
    );

    drop(client);
    let _ = srv.await;
    drop(agent_mux);
    drop(ctrl_mux);
}
