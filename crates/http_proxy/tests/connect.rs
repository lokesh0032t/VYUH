//! End-to-end HTTP CONNECT tests using the DirectConnector against a real
//! loopback echo server.

use std::collections::HashMap;
use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use vyuh_http_proxy::{AuthConfig, DirectConnector, HttpProxyServer};

/// Spawn a TCP echo server; returns its address.
async fn spawn_echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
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

/// Read bytes from `client` until the HTTP head terminator, returning it as a
/// string. Reads one byte at a time so no tunnelled payload is consumed.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_and_relay_echo() {
    let echo = spawn_echo().await;
    let (mut client, server_side) = tokio::io::duplex(8192);

    let server = HttpProxyServer::new(DirectConnector, AuthConfig::None);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    let req = format!("CONNECT {echo} HTTP/1.1\r\nHost: {echo}\r\n\r\n");
    client.write_all(req.as_bytes()).await.unwrap();

    let head = read_head(&mut client).await;
    assert!(
        head.starts_with("HTTP/1.1 200 Connection Established\r\n"),
        "unexpected response: {head:?}"
    );

    // Relay payload through the tunnel and expect it echoed back.
    client.write_all(b"vyuh-roundtrip").await.unwrap();
    let mut got = [0u8; 14];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"vyuh-roundtrip");

    drop(client);
    let _ = handle.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn non_connect_method_is_rejected() {
    let (mut client, server_side) = tokio::io::duplex(4096);
    let server = HttpProxyServer::new(DirectConnector, AuthConfig::None);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    client
        .write_all(b"GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n")
        .await
        .unwrap();

    let head = read_head(&mut client).await;
    assert!(
        head.starts_with("HTTP/1.1 405 Method Not Allowed\r\n"),
        "unexpected response: {head:?}"
    );
    assert!(head.contains("Allow: CONNECT\r\n"));

    let res = handle.await.unwrap();
    assert!(res.is_err(), "non-CONNECT should be an error for the server");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_request_gets_400() {
    let (mut client, server_side) = tokio::io::duplex(4096);
    let server = HttpProxyServer::new(DirectConnector, AuthConfig::None);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    // A request line with only one token is malformed.
    client.write_all(b"CONNECT\r\n\r\n").await.unwrap();

    let head = read_head(&mut client).await;
    assert!(
        head.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "unexpected response: {head:?}"
    );
    let _ = handle.await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_authority_gets_400() {
    let (mut client, server_side) = tokio::io::duplex(4096);
    let server = HttpProxyServer::new(DirectConnector, AuthConfig::None);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    // CONNECT target with no port is not a valid authority.
    client
        .write_all(b"CONNECT example.com HTTP/1.1\r\n\r\n")
        .await
        .unwrap();

    let head = read_head(&mut client).await;
    assert!(
        head.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "unexpected response: {head:?}"
    );
    let _ = handle.await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_refused_maps_to_502() {
    // Reserve then free a port so it is closed.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = listener.local_addr().unwrap();
    drop(listener);

    let (mut client, server_side) = tokio::io::duplex(4096);
    let server = HttpProxyServer::new(DirectConnector, AuthConfig::None);
    let handle = tokio::spawn(async move { server.handle_client(server_side).await });

    let req = format!("CONNECT {dead} HTTP/1.1\r\n\r\n");
    client.write_all(req.as_bytes()).await.unwrap();

    let head = read_head(&mut client).await;
    // A refused upstream connection is a 5xx gateway error (502 or, on a
    // timeout, 504). It must never report success.
    assert!(
        head.starts_with("HTTP/1.1 502 ") || head.starts_with("HTTP/1.1 504 "),
        "closed port must yield a 5xx, got: {head:?}"
    );
    let _ = handle.await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn basic_auth_enforced() {
    let echo = spawn_echo().await;
    let mut users = HashMap::new();
    users.insert("operator".to_string(), "s3cret".to_string());

    // Missing credentials are challenged with 407.
    {
        let (mut client, server_side) = tokio::io::duplex(4096);
        let server = HttpProxyServer::new(DirectConnector, AuthConfig::Basic(users.clone()));
        let handle = tokio::spawn(async move { server.handle_client(server_side).await });

        let req = format!("CONNECT {echo} HTTP/1.1\r\n\r\n");
        client.write_all(req.as_bytes()).await.unwrap();

        let head = read_head(&mut client).await;
        assert!(
            head.starts_with("HTTP/1.1 407 Proxy Authentication Required\r\n"),
            "unexpected response: {head:?}"
        );
        assert!(head.contains("Proxy-Authenticate: Basic"));
        let _ = handle.await;
    }

    // Correct credentials: base64("operator:s3cret") = b3BlcmF0b3I6czNjcmV0
    {
        let (mut client, server_side) = tokio::io::duplex(8192);
        let server = HttpProxyServer::new(DirectConnector, AuthConfig::Basic(users.clone()));
        let handle = tokio::spawn(async move { server.handle_client(server_side).await });

        let req = format!(
            "CONNECT {echo} HTTP/1.1\r\nProxy-Authorization: Basic b3BlcmF0b3I6czNjcmV0\r\n\r\n"
        );
        client.write_all(req.as_bytes()).await.unwrap();

        let head = read_head(&mut client).await;
        assert!(
            head.starts_with("HTTP/1.1 200 Connection Established\r\n"),
            "unexpected response: {head:?}"
        );

        client.write_all(b"ok").await.unwrap();
        let mut got = [0u8; 2];
        client.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"ok");
        drop(client);
        let _ = handle.await;
    }
}
