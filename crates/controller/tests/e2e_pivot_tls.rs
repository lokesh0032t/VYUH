//! Full real-TLS pivot: a controller and agent connect over mutually-
//! authenticated TLS on loopback, the controller opens a SOCKS5 tunnel through
//! the agent, and a SOCKS5 client reaches an echo server *through the agent*.

use std::net::SocketAddr;
use std::time::Duration;

use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsPaths};
use vyuh_controller::Controller;
use vyuh_transport::generate_dev_pki;

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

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
        _ => panic!("ipv4"),
    };
    let mut req = vec![0x05, 0x01, 0x00, 0x01];
    req.extend_from_slice(&ip.octets());
    req.extend_from_slice(&addr.port().to_be_bytes());
    req
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn socks5_pivot_over_tls() {
    let echo = spawn_echo().await;

    let dir = tempdir().unwrap();
    let pki = generate_dev_pki(&["localhost".into(), "127.0.0.1".into()]).unwrap();
    let p = |n: &str| dir.path().join(n);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("agent.pem"), &pki.agent_cert_pem).unwrap();
    std::fs::write(p("agent.key"), &pki.agent_key_pem).unwrap();

    let ctrl_port = free_port();
    let listen = format!("127.0.0.1:{ctrl_port}");
    let controller = Controller::new(ControllerConfig {
        listen: listen.clone(),
        tls: TlsPaths {
            ca_cert: p("ca.pem"),
            cert: p("ctrl.pem"),
            key: p("ctrl.key"),
        },
        heartbeat_interval_secs: 2,
        max_agents: 16,
        operator_listen: None,
    })
    .unwrap();
    {
        let c = controller.clone();
        tokio::spawn(async move {
            let _ = c.run().await;
        });
    }
    sleep(Duration::from_millis(300)).await;

    let agent = Agent::new(
        AgentConfig {
            controller: listen,
            server_name: "localhost".into(),
            tls_inline: None,
            tls: TlsPaths {
                ca_cert: p("ca.pem"),
                cert: p("agent.pem"),
                key: p("agent.key"),
            },
            reconnect_base_secs: 1,
            reconnect_max_secs: 4,
        },
        pki.agent_id,
    )
    .unwrap();
    let agent_task = tokio::spawn(async move {
        let _ = agent.connect_once().await;
    });

    // Wait for the agent to register.
    let mut ok = false;
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 1 {
            ok = true;
            break;
        }
    }
    assert!(ok, "agent did not register");

    // Open a SOCKS5 tunnel through the agent on a known local port.
    let socks_port = free_port();
    let socks_listen = format!("127.0.0.1:{socks_port}");
    controller
        .open_socks5_tunnel(pki.agent_id, &socks_listen)
        .await
        .expect("open socks5 tunnel");
    sleep(Duration::from_millis(200)).await;

    // Drive a SOCKS5 client against the local proxy; it egresses via the agent.
    let mut client = TcpStream::connect(&socks_listen).await.unwrap();
    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();
    assert_eq!(method, [0x05, 0x00]);

    client.write_all(&connect_request_ipv4(echo)).await.unwrap();
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0x00, "CONNECT over the TLS pivot should succeed");

    let payload = b"end-to-end-over-tls-pivot";
    client.write_all(payload).await.unwrap();
    let mut got = vec![0u8; payload.len()];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, payload);

    // The controller should report one active tunnel for this agent, with live
    // stats reflecting the open connection.
    let tunnels = controller.tunnels();
    assert_eq!(tunnels.len(), 1);
    assert_eq!(tunnels[0].agent_id, pki.agent_id);
    let live = tunnels[0].stats();
    assert!(live.connections_total >= 1, "a connection should be counted");
    assert!(live.connections_active >= 1, "the connection should be active");

    // A pivot must serve many connections, not just one: drive three more
    // sequential SOCKS5 clients through the same tunnel and confirm each is
    // counted (guards against an accept loop that stops after one client).
    for i in 0..3 {
        let mut c = TcpStream::connect(&socks_listen)
            .await
            .unwrap_or_else(|e| panic!("reconnect {i} to pivot failed: {e}"));
        c.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let mut m = [0u8; 2];
        c.read_exact(&mut m).await.unwrap();
        c.write_all(&connect_request_ipv4(echo)).await.unwrap();
        let mut r = [0u8; 10];
        c.read_exact(&mut r).await.unwrap();
        assert_eq!(r[1], 0x00, "CONNECT #{i} over the pivot should succeed");
        let p = b"reuse";
        c.write_all(p).await.unwrap();
        let mut g = [0u8; 5];
        c.read_exact(&mut g).await.unwrap();
        assert_eq!(&g, p);
    }
    let multi = controller.tunnels()[0].stats();
    assert!(
        multi.connections_total >= 4,
        "pivot should count all 4 connections, saw {}",
        multi.connections_total
    );

    // After the client closes, the relay finishes and byte counters settle.
    drop(client);
    sleep(Duration::from_millis(300)).await;
    let after = controller.tunnels()[0].stats();
    assert!(
        after.bytes_client_to_target >= payload.len() as u64,
        "client→target bytes ({}) should cover the payload",
        after.bytes_client_to_target
    );
    assert!(
        after.bytes_target_to_client >= payload.len() as u64,
        "target→client bytes should cover the echoed payload"
    );

    agent_task.abort();
}
