//! End-to-end pivot test, entirely in-process over an in-memory duplex that
//! stands in for the TLS connection:
//!
//! SOCKS5 client → controller SOCKS5 server (TunnelConnector) → mux →
//! agent (serve_egress) → real loopback echo server → back.
//!
//! This exercises the whole multi-tunnel data path: tunnel open/ack, stream
//! open/ack, multiplexed Data frames, and teardown.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use vyuh_core::TunnelId;
use vyuh_protocol::TunnelKind;
use vyuh_socks5::{AuthConfig, Socks5Server};
use vyuh_tunnel::{serve_egress, Mux, Role, TunnelConnector};

async fn spawn_echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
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

fn connect_request_ipv4(addr: SocketAddr) -> Vec<u8> {
    let ip = match addr {
        SocketAddr::V4(v4) => *v4.ip(),
        _ => panic!("ipv4 expected"),
    };
    let mut req = vec![0x05, 0x01, 0x00, 0x01];
    req.extend_from_slice(&ip.octets());
    req.extend_from_slice(&addr.port().to_be_bytes());
    req
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn socks5_over_tunnel_round_trip() {
    let echo = spawn_echo().await;

    // The "network" between controller and agent.
    let (ctrl_io, agent_io) = tokio::io::duplex(64 * 1024);

    // Agent side: start a mux and serve egress for incoming streams.
    let mut agent_mux = Mux::start(agent_io, Role::Agent);
    let incoming = agent_mux.take_incoming().unwrap();
    tokio::spawn(serve_egress(incoming));

    // Controller side.
    let ctrl_mux = Mux::start(ctrl_io, Role::Controller);
    let handle = ctrl_mux.handle();

    // Open a SOCKS5 tunnel to the agent (agent auto-accepts).
    let tunnel_id = TunnelId::new();
    handle
        .open_tunnel(tunnel_id, TunnelKind::Socks5)
        .await
        .expect("tunnel open");

    // A SOCKS5 server whose egress is the tunnel.
    let connector = TunnelConnector::new(handle, tunnel_id);
    let server = Socks5Server::new(connector, AuthConfig::NoAuth);

    let (mut client, server_side) = tokio::io::duplex(64 * 1024);
    let srv = tokio::spawn(async move { server.handle_client(server_side).await });

    // SOCKS5 greeting.
    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();
    assert_eq!(method, [0x05, 0x00]);

    // CONNECT to the echo server (through the tunnel!).
    client.write_all(&connect_request_ipv4(echo)).await.unwrap();
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0x00, "CONNECT should succeed over the tunnel");

    // Round-trip payload through controller→tunnel→agent→echo→back.
    let payload = b"pivot-through-vyuh-tunnel";
    client.write_all(payload).await.unwrap();
    let mut got = vec![0u8; payload.len()];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, payload);

    drop(client);
    let _ = srv.await;
    // Keep muxes alive until the end.
    drop(agent_mux);
    drop(ctrl_mux);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connect_to_dead_port_is_rejected_over_tunnel() {
    // Reserve then free a port so it is closed.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = l.local_addr().unwrap();
    drop(l);

    let (ctrl_io, agent_io) = tokio::io::duplex(16 * 1024);
    let mut agent_mux = Mux::start(agent_io, Role::Agent);
    tokio::spawn(serve_egress(agent_mux.take_incoming().unwrap()));

    let ctrl_mux = Mux::start(ctrl_io, Role::Controller);
    let handle = ctrl_mux.handle();
    let tunnel_id = TunnelId::new();
    handle.open_tunnel(tunnel_id, TunnelKind::Socks5).await.unwrap();

    let connector = TunnelConnector::new(handle, tunnel_id);
    let server = Socks5Server::new(connector, AuthConfig::NoAuth);
    let (mut client, server_side) = tokio::io::duplex(16 * 1024);
    let srv = tokio::spawn(async move { server.handle_client(server_side).await });

    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();

    client.write_all(&connect_request_ipv4(dead)).await.unwrap();
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    assert_ne!(reply[1], 0x00, "connect to a closed port must fail over the tunnel");

    drop(client);
    let _ = srv.await;
    drop(agent_mux);
    drop(ctrl_mux);
}
