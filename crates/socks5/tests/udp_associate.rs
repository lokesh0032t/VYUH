//! End-to-end SOCKS5 UDP ASSOCIATE test with a real SOCKS5 UDP client.
//!
//! A real UDP echo server stands in for the target. A hand-rolled SOCKS5 client
//! performs the TCP handshake + UDP ASSOCIATE, then sends an encapsulated UDP
//! datagram through the relay and checks the echoed reply round-trips with the
//! correct SOCKS5 UDP header. This exercises the real relay path, not a mock.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

use vyuh_socks5::{AuthConfig, DirectConnector, DirectUdpConnector, Socks5Server};

async fn spawn_udp_echo() -> std::net::SocketAddr {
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

/// Encode ATYP(IPv4)+addr+port for a `127.0.0.1:port` target.
fn encode_v4(addr: std::net::SocketAddrV4, out: &mut Vec<u8>) {
    out.push(0x01);
    out.extend_from_slice(&addr.ip().octets());
    out.extend_from_slice(&addr.port().to_be_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn udp_associate_round_trips() {
    let echo = spawn_udp_echo().await;
    let echo_v4 = match echo {
        std::net::SocketAddr::V4(v4) => v4,
        _ => unreachable!(),
    };

    // SOCKS5 server with UDP enabled, relay bound on loopback.
    let server = Arc::new(
        Socks5Server::new(DirectConnector, AuthConfig::NoAuth).with_udp(
            Arc::new(DirectUdpConnector),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = listener.local_addr().unwrap();
    tokio::spawn(server.serve_listener(listener));

    // --- SOCKS5 client: TCP handshake ---
    let mut tcp = TcpStream::connect(proxy_addr).await.unwrap();
    tcp.write_all(&[0x05, 0x01, 0x00]).await.unwrap(); // VER, 1 method, NO-AUTH
    let mut sel = [0u8; 2];
    tcp.read_exact(&mut sel).await.unwrap();
    assert_eq!(sel, [0x05, 0x00], "server must accept NO-AUTH");

    // UDP ASSOCIATE with DST 0.0.0.0:0 (client doesn't know its UDP port yet).
    tcp.write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await
        .unwrap();
    // Reply: VER REP RSV ATYP(1) BND.ADDR(4) BND.PORT(2)
    let mut rep = [0u8; 10];
    tcp.read_exact(&mut rep).await.unwrap();
    assert_eq!(rep[0], 0x05);
    assert_eq!(rep[1], 0x00, "UDP ASSOCIATE must succeed");
    assert_eq!(rep[3], 0x01, "expected IPv4 BND.ADDR");
    let relay = std::net::SocketAddrV4::new(
        std::net::Ipv4Addr::new(rep[4], rep[5], rep[6], rep[7]),
        u16::from_be_bytes([rep[8], rep[9]]),
    );

    // --- SOCKS5 client: send an encapsulated datagram to the echo target ---
    let cli = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let payload = b"vyuh-udp-associate-roundtrip";
    let mut dg = vec![0x00, 0x00, 0x00]; // RSV RSV FRAG=0
    encode_v4(echo_v4, &mut dg);
    dg.extend_from_slice(payload);
    cli.send_to(&dg, relay).await.unwrap();

    // Reply is header (RSV RSV FRAG + ATYP IPv4 addr port = 3 + 7) + payload.
    let mut rbuf = vec![0u8; 65535];
    let n = tokio::time::timeout(Duration::from_secs(5), cli.recv(&mut rbuf))
        .await
        .expect("timed out waiting for UDP reply")
        .expect("recv failed");
    assert!(n >= 10, "reply too short");
    assert_eq!(&rbuf[0..3], &[0x00, 0x00, 0x00], "RSV/FRAG header");
    assert_eq!(rbuf[3], 0x01, "reply ATYP IPv4");
    let data = &rbuf[10..n];
    assert_eq!(data, payload, "UDP payload must round-trip through the relay");

    drop(tcp); // closing control connection ends the association
}
