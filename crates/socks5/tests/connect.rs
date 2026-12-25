//! End-to-end SOCKS5 CONNECT tests using the DirectConnector against a real
//! loopback echo/consume server.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use vyuh_socks5::{AuthConfig, DirectConnector, Socks5Server};

/// Spawn a TCP echo server; returns its address.
async fn spawn_echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(x) => x,
                Err(_) => break,
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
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
        _ => panic!("expected ipv4"),
    };
    let mut req = vec![0x05, 0x01, 0x00, 0x01];
    req.extend_from_slice(&ip.octets());
    req.extend_from_slice(&addr.port().to_be_bytes());
    req
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_and_relay_echo() {
    let echo = spawn_echo().await;
    let (mut client, server_side) = tokio::io::duplex(8192);

    let server = Socks5Server::new(DirectConnector, AuthConfig::NoAuth);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    // Greeting: VER=5, 1 method, no-auth.
    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();
    assert_eq!(method, [0x05, 0x00]);

    // CONNECT to the echo server.
    client.write_all(&connect_request_ipv4(echo)).await.unwrap();
    let mut reply = [0u8; 10]; // ver rep rsv atyp(=1) + 4 + 2
    client.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[0], 0x05);
    assert_eq!(reply[1], 0x00, "reply should be succeeded");

    // Relay payload through the proxy and expect it echoed back.
    client.write_all(b"vyuh-roundtrip").await.unwrap();
    let mut got = [0u8; 14];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"vyuh-roundtrip");

    drop(client);
    let _ = handle.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bind_command_is_rejected() {
    let (mut client, server_side) = tokio::io::duplex(4096);
    let server = Socks5Server::new(DirectConnector, AuthConfig::NoAuth);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();

    // BIND (0x02) to 127.0.0.1:1 — must be answered with CommandNotSupported.
    let mut req = vec![0x05, 0x02, 0x00, 0x01, 127, 0, 0, 1];
    req.extend_from_slice(&1u16.to_be_bytes());
    client.write_all(&req).await.unwrap();
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0x07, "BIND should yield CommandNotSupported (0x07)");

    let _ = handle.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_refused_maps_to_reply() {
    // Bind a listener to grab a free port, then drop it so the port is closed.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = listener.local_addr().unwrap();
    drop(listener);

    let (mut client, server_side) = tokio::io::duplex(4096);
    let server = Socks5Server::new(DirectConnector, AuthConfig::NoAuth);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();

    client.write_all(&connect_request_ipv4(dead)).await.unwrap();
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    // Connection refused (0x05) is the expected mapping, though some stacks
    // surface a different unreachable code; assert it is a non-success reply.
    assert_ne!(reply[1], 0x00, "connect to a closed port must not succeed");

    let _ = handle.await;
    // Keep a reference so the dead-port TcpStream type is linked.
    let _ = std::any::type_name::<TcpStream>();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn userpass_auth_enforced() {
    use std::collections::HashMap;
    let echo = spawn_echo().await;
    let mut users = HashMap::new();
    users.insert("operator".to_string(), "s3cret".to_string());

    // Wrong password is rejected.
    {
        let (mut client, server_side) = tokio::io::duplex(4096);
        let server = Socks5Server::new(DirectConnector, AuthConfig::UserPass(users.clone()));
        let handle = tokio::spawn(async move { server.handle_client(server_side).await });

        client.write_all(&[0x05, 0x01, 0x02]).await.unwrap(); // offer userpass
        let mut method = [0u8; 2];
        client.read_exact(&mut method).await.unwrap();
        assert_eq!(method, [0x05, 0x02]);

        // VER=1, ULEN, UNAME, PLEN, PASSWD (wrong)
        let mut auth = vec![0x01, 8];
        auth.extend_from_slice(b"operator");
        auth.push(3);
        auth.extend_from_slice(b"bad");
        client.write_all(&auth).await.unwrap();
        let mut st = [0u8; 2];
        client.read_exact(&mut st).await.unwrap();
        assert_eq!(st, [0x01, 0x01], "bad credentials should be rejected");
        let _ = handle.await;
    }

    // Correct password is accepted and relay works.
    {
        let (mut client, server_side) = tokio::io::duplex(8192);
        let server = Socks5Server::new(DirectConnector, AuthConfig::UserPass(users.clone()));
        let handle = tokio::spawn(async move { server.handle_client(server_side).await });

        client.write_all(&[0x05, 0x01, 0x02]).await.unwrap();
        let mut method = [0u8; 2];
        client.read_exact(&mut method).await.unwrap();

        let mut auth = vec![0x01, 8];
        auth.extend_from_slice(b"operator");
        auth.push(6);
        auth.extend_from_slice(b"s3cret");
        client.write_all(&auth).await.unwrap();
        let mut st = [0u8; 2];
        client.read_exact(&mut st).await.unwrap();
        assert_eq!(st, [0x01, 0x00], "good credentials should be accepted");

        client.write_all(&connect_request_ipv4(echo)).await.unwrap();
        let mut reply = [0u8; 10];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[1], 0x00);

        client.write_all(b"ok").await.unwrap();
        let mut got = [0u8; 2];
        client.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"ok");
        drop(client);
        let _ = handle.await;
    }
}
