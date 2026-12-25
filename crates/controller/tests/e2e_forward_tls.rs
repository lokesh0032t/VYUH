//! Full real-TLS local port forward (redirector): a controller and agent
//! connect over mutual TLS, the controller binds a local port that forwards
//! every connection through the agent to a target, and a plain TCP client
//! reaches an echo server *through the agent* with no SOCKS handshake.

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
async fn local_forward_over_tls() {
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

    // Bind a local forward: controller listens here, agent dials the echo server.
    let fwd_port = free_port();
    let fwd_listen = format!("127.0.0.1:{fwd_port}");
    controller
        .open_forward_tunnel(pki.agent_id, &fwd_listen, &echo.to_string())
        .await
        .expect("open forward tunnel");
    sleep(Duration::from_millis(200)).await;

    // A plain TCP client (no SOCKS) hits the forwarded port and reaches echo.
    let mut client = TcpStream::connect(&fwd_listen).await.unwrap();
    let payload = b"forward-through-agent-over-tls";
    client.write_all(payload).await.unwrap();
    let mut got = vec![0u8; payload.len()];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, payload, "payload must round-trip through the forward");

    // The controller should report one forward tunnel with live stats.
    let tunnels = controller.tunnels();
    assert_eq!(tunnels.len(), 1);
    assert_eq!(tunnels[0].kind, "forward");
    let live = tunnels[0].stats();
    assert!(live.connections_total >= 1, "a forwarded connection should be counted");
    let tunnel_id = tunnels[0].id;

    drop(client);

    // Closing the tunnel removes it and frees the agent's tunnel count.
    controller.close_tunnel(tunnel_id).expect("close tunnel");
    assert!(controller.tunnels().is_empty(), "tunnel should be gone after close");
    let snap = controller.snapshot();
    let agent = snap.agents.iter().find(|a| a.agent_id == pki.agent_id).unwrap();
    assert_eq!(agent.active_tunnels, 0, "active-tunnel count should drop to 0");

    // The forwarded port should no longer accept once the listener task is aborted.
    sleep(Duration::from_millis(200)).await;
    if let Ok(mut c) = TcpStream::connect(&fwd_listen).await {
        // A lingering OS backlog slot may accept the TCP handshake, but no data
        // can round-trip because the relay task is gone.
        let _ = c.write_all(b"after-close").await;
        let mut b = [0u8; 4];
        let r = tokio::time::timeout(Duration::from_millis(400), c.read(&mut b)).await;
        assert!(
            matches!(r, Err(_) | Ok(Ok(0)) | Ok(Err(_))),
            "no data should round-trip after close"
        );
    }
}
