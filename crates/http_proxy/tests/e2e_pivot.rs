//! End-to-end pivot test for the HTTP CONNECT proxy, entirely in-process over
//! an in-memory duplex that stands in for the controller↔agent connection:
//!
//! HTTP client → HTTP CONNECT proxy (TunnelConnector) → mux →
//! agent (serve_egress) → real loopback echo server → back.
//!
//! This proves the proxy pivots through the agent egress path using the same
//! `Connector` the SOCKS5 server uses — no proxy code changes to go remote.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use vyuh_core::TunnelId;
use vyuh_http_proxy::{AuthConfig, HttpProxyServer};
use vyuh_protocol::TunnelKind;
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

async fn read_head<S>(client: &mut S) -> String
where
    S: AsyncReadExt + Unpin,
{
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    loop {
        let n = client.read(&mut b).await.unwrap();
        assert_ne!(n, 0, "connection closed before response head");
        buf.push(b[0]);
        if buf.len() >= 4 && &buf[buf.len() - 4..] == b"\r\n\r\n" {
            break;
        }
    }
    String::from_utf8(buf).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn http_connect_over_tunnel_round_trip() {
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

    // Open a tunnel to the agent (agent auto-accepts). The CONNECT proxy reuses
    // the SOCKS5 tunnel kind: both are plain TCP egress through an agent.
    let tunnel_id = TunnelId::new();
    handle
        .open_tunnel(tunnel_id, TunnelKind::Socks5)
        .await
        .expect("tunnel open");

    // An HTTP CONNECT proxy whose egress is the tunnel.
    let connector = TunnelConnector::new(handle, tunnel_id);
    let server = HttpProxyServer::new(connector, AuthConfig::None);

    let (mut client, server_side) = tokio::io::duplex(64 * 1024);
    let srv = tokio::spawn(async move { server.handle_client(server_side).await });

    // CONNECT to the echo server through the tunnel.
    let req = format!("CONNECT {echo} HTTP/1.1\r\nHost: {echo}\r\n\r\n");
    client.write_all(req.as_bytes()).await.unwrap();

    let head = read_head(&mut client).await;
    assert!(
        head.starts_with("HTTP/1.1 200 Connection Established\r\n"),
        "CONNECT should succeed over the tunnel, got: {head:?}"
    );

    // Round-trip payload through proxy→tunnel→agent→echo→back.
    let payload = b"pivot-through-vyuh-http-connect";
    client.write_all(payload).await.unwrap();
    let mut got = vec![0u8; payload.len()];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, payload);

    drop(client);
    let _ = srv.await;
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
    let server = HttpProxyServer::new(connector, AuthConfig::None);
    let (mut client, server_side) = tokio::io::duplex(16 * 1024);
    let srv = tokio::spawn(async move { server.handle_client(server_side).await });

    let req = format!("CONNECT {dead} HTTP/1.1\r\n\r\n");
    client.write_all(req.as_bytes()).await.unwrap();

    let head = read_head(&mut client).await;
    assert!(
        !head.starts_with("HTTP/1.1 200 "),
        "connect to a closed port must fail over the tunnel, got: {head:?}"
    );

    drop(client);
    let _ = srv.await;
    drop(agent_mux);
    drop(ctrl_mux);
}
