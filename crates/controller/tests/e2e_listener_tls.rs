//! Full real-TLS reverse listener: a controller and agent connect over mutual
//! TLS; the controller asks the agent to bind a listener on the agent's
//! network; a connection to that agent-side port is forwarded back through the
//! tunnel to an operator-side echo server that the controller dials.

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reverse_listener_over_tls() {
    // Operator-side target the controller will dial for each inbound connection.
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
    tokio::spawn(async move {
        let _ = agent.connect_once().await;
    });

    let mut ok = false;
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 1 {
            ok = true;
            break;
        }
    }
    assert!(ok, "agent did not register");

    // Ask the agent to bind a listener and forward back to the echo server.
    let agent_port = free_port();
    let agent_listen = format!("127.0.0.1:{agent_port}");
    controller
        .open_listener_tunnel(pki.agent_id, &agent_listen, &echo.to_string())
        .await
        .expect("open reverse listener");

    // The agent binds asynchronously; retry connecting to its port.
    let payload = b"reverse-listener-callback";
    let mut got = None;
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        let Ok(mut victim) = TcpStream::connect(&agent_listen).await else {
            continue;
        };
        if victim.write_all(payload).await.is_err() {
            continue;
        }
        let mut buf = vec![0u8; payload.len()];
        match tokio::time::timeout(Duration::from_secs(2), victim.read_exact(&mut buf)).await {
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
        "payload must round-trip: agent listener → tunnel → controller → echo"
    );

    // The controller should report the reverse listener tunnel.
    let tunnels = controller.tunnels();
    assert!(tunnels.iter().any(|t| t.kind == "listener"));
}
