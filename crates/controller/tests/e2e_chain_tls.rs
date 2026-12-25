//! Agent-to-agent chaining (double pivot) over real TLS.
//!
//! Agent A connects to the controller directly. The controller opens an
//! agent-chain relay on A. Agent B — standing in for a host deep in A's network
//! that cannot reach the controller directly — connects to A's relay port and
//! is relayed in as a normal second agent. A forward tunnel is then opened
//! *through B* and a client reaches an echo server, proving traffic flows
//! controller → B (via A) → target.

use std::net::SocketAddr;
use std::time::Duration;

use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsPaths};
use vyuh_controller::Controller;
use vyuh_transport::generate_dev_pki_multi;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn agent_chain_double_pivot_over_tls() {
    let echo = spawn_echo().await;

    let pki = generate_dev_pki_multi(&["localhost".into(), "127.0.0.1".into()], 2, 0).unwrap();
    let dir = tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("a.pem"), &pki.agents[0].cert_pem).unwrap();
    std::fs::write(p("a.key"), &pki.agents[0].key_pem).unwrap();
    std::fs::write(p("b.pem"), &pki.agents[1].cert_pem).unwrap();
    std::fs::write(p("b.key"), &pki.agents[1].key_pem).unwrap();
    let (id_a, id_b) = (pki.agents[0].agent_id, pki.agents[1].agent_id);

    let ctrl_port = free_port();
    let ctrl_listen = format!("127.0.0.1:{ctrl_port}");
    let controller = Controller::new(ControllerConfig {
        listen: ctrl_listen.clone(),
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

    // Agent A connects directly to the controller, and reconnects if dropped.
    let agent_a = Agent::new(
        AgentConfig {
            controller: ctrl_listen.clone(),
            server_name: "localhost".into(),
            tls_inline: None,
            tls: TlsPaths { ca_cert: p("ca.pem"), cert: p("a.pem"), key: p("a.key") },
            reconnect_base_secs: 1,
            reconnect_max_secs: 4,
        },
        id_a,
    )
    .unwrap();
    tokio::spawn(async move {
        loop {
            let _ = agent_a.connect_once().await;
            sleep(Duration::from_millis(200)).await;
        }
    });

    // Wait for A to register.
    let mut ok = false;
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 1 {
            ok = true;
            break;
        }
    }
    assert!(ok, "agent A did not register");

    // Open the chain relay on A: B will connect here and be relayed in.
    let relay_port = free_port();
    let relay = format!("127.0.0.1:{relay_port}");
    controller
        .open_agent_chain(id_a, &relay)
        .await
        .expect("open agent chain");
    sleep(Duration::from_millis(400)).await;

    // Agent B connects *to A's relay port*, not the controller directly.
    let agent_b = Agent::new(
        AgentConfig {
            controller: relay.clone(),
            server_name: "localhost".into(),
            tls_inline: None,
            tls: TlsPaths { ca_cert: p("ca.pem"), cert: p("b.pem"), key: p("b.key") },
            reconnect_base_secs: 1,
            reconnect_max_secs: 4,
        },
        id_b,
    )
    .unwrap();
    tokio::spawn(async move {
        loop {
            let _ = agent_b.connect_once().await;
            sleep(Duration::from_millis(200)).await;
        }
    });

    // Wait for B to register through the chain (two agents total).
    let mut two = false;
    for _ in 0..60 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 2 {
            two = true;
            break;
        }
    }
    assert!(two, "agent B did not register through the chain");

    // Open a forward tunnel *through B* and reach the echo server.
    let fwd_port = free_port();
    let fwd_listen = format!("127.0.0.1:{fwd_port}");
    controller
        .open_forward_tunnel(id_b, &fwd_listen, &echo.to_string())
        .await
        .expect("open forward through B");
    sleep(Duration::from_millis(300)).await;

    let payload = b"double-pivot-through-A-and-B";
    let mut got = None;
    for _ in 0..30 {
        sleep(Duration::from_millis(100)).await;
        let Ok(mut client) = TcpStream::connect(&fwd_listen).await else { continue };
        if client.write_all(payload).await.is_err() {
            continue;
        }
        let mut buf = vec![0u8; payload.len()];
        match tokio::time::timeout(Duration::from_secs(2), client.read_exact(&mut buf)).await {
            Ok(Ok(_)) => {
                got = Some(buf);
                break;
            }
            _ => continue,
        }
    }
    assert_eq!(
        got.as_deref(),
        Some(&payload[..]),
        "payload must round-trip through the A→B agent chain"
    );
}
