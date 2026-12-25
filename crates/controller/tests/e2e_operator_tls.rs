//! Multi-operator team server over real TLS.
//!
//! A controller runs both the agent listener and the operator team server. An
//! agent connects. Two operators connect over mutual TLS, both see the agent,
//! operator #1 opens a forward tunnel through it, operator #2 observes the
//! `TunnelOpened` event and lists the tunnel — proving shared live state across
//! operators. Finally the forward tunnel round-trips to an echo server.

use std::time::Duration;

use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsPaths};
use vyuh_controller::{Controller, OperatorClient};
use vyuh_protocol::{OperatorEvent, OperatorRequest, OperatorResponse};
use vyuh_transport::generate_dev_pki_multi;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn spawn_echo() -> std::net::SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut b = [0u8; 2048];
                loop {
                    match s.read(&mut b).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if s.write_all(&b[..n]).await.is_err() {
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
async fn multi_operator_team_server_over_tls() {
    let echo = spawn_echo().await;
    let pki = generate_dev_pki_multi(&["localhost".into(), "127.0.0.1".into()], 1, 2).unwrap();
    let dir = tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("a.pem"), &pki.agents[0].cert_pem).unwrap();
    std::fs::write(p("a.key"), &pki.agents[0].key_pem).unwrap();
    let agent_id = pki.agents[0].agent_id;

    let ctrl_port = free_port();
    let op_port = free_port();
    let ctrl_listen = format!("127.0.0.1:{ctrl_port}");
    let op_listen = format!("127.0.0.1:{op_port}");

    let controller = Controller::new(ControllerConfig {
        listen: ctrl_listen.clone(),
        tls: TlsPaths {
            ca_cert: p("ca.pem"),
            cert: p("ctrl.pem"),
            key: p("ctrl.key"),
        },
        heartbeat_interval_secs: 2,
        max_agents: 16,
        operator_listen: Some(op_listen.clone()),
    })
    .unwrap();
    {
        let c = controller.clone();
        tokio::spawn(async move {
            let _ = c.run().await;
        });
    }
    sleep(Duration::from_millis(400)).await;

    // Agent connects.
    let agent = Agent::new(
        AgentConfig {
            controller: ctrl_listen.clone(),
            server_name: "localhost".into(),
            tls_inline: None,
            tls: TlsPaths { ca_cert: p("ca.pem"), cert: p("a.pem"), key: p("a.key") },
            reconnect_base_secs: 1,
            reconnect_max_secs: 4,
        },
        agent_id,
    )
    .unwrap();
    tokio::spawn(async move {
        loop {
            let _ = agent.connect_once().await;
            sleep(Duration::from_millis(200)).await;
        }
    });
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 1 {
            break;
        }
    }
    assert!(controller.snapshot().connected_count() >= 1, "agent did not register");

    // Two operators connect over mutual TLS.
    let connect_op = |name: usize| {
        let (cert, key) = (
            pki.operators[name].cert_pem.clone(),
            pki.operators[name].key_pem.clone(),
        );
        let ca = pki.ca_cert_pem.clone();
        let addr = op_listen.clone();
        async move {
            OperatorClient::connect(
                &addr,
                "localhost",
                ca.as_bytes(),
                cert.as_bytes(),
                key.as_bytes(),
                "ignored-cn-wins",
            )
            .await
            .unwrap()
        }
    };
    let mut op1 = connect_op(0).await;
    let mut op2 = connect_op(1).await;
    assert_eq!(op1.operator_id, "operator-1");
    assert_eq!(op2.operator_id, "operator-2");

    // Both operators see the agent.
    match op1.request(OperatorRequest::ListAgents).await.unwrap() {
        OperatorResponse::Agents(a) => assert_eq!(a.len(), 1, "op1 should see 1 agent"),
        other => panic!("unexpected: {other:?}"),
    }
    match op2.request(OperatorRequest::ListAgents).await.unwrap() {
        OperatorResponse::Agents(a) => assert_eq!(a.len(), 1, "op2 should see 1 agent"),
        other => panic!("unexpected: {other:?}"),
    }

    // Operator #1 opens a forward tunnel through the agent.
    let fwd_port = free_port();
    let fwd_listen = format!("127.0.0.1:{fwd_port}");
    let tunnel = match op1
        .request(OperatorRequest::OpenForward {
            agent: agent_id,
            listen: fwd_listen.clone(),
            target: echo.to_string(),
        })
        .await
        .unwrap()
    {
        OperatorResponse::Opened { tunnel, .. } => tunnel,
        other => panic!("open failed: {other:?}"),
    };

    // Operator #2 observes the TunnelOpened event (shared live state).
    let mut saw_open = false;
    for _ in 0..20 {
        match tokio::time::timeout(Duration::from_millis(500), op2.next_event()).await {
            Ok(Ok(Some(OperatorEvent::TunnelOpened { tunnel_id, .. }))) if tunnel_id == tunnel => {
                saw_open = true;
                break;
            }
            Ok(Ok(Some(_))) => continue,
            _ => break,
        }
    }
    assert!(saw_open, "operator #2 should observe the TunnelOpened event");

    // Operator #2 now lists the tunnel too.
    match op2.request(OperatorRequest::ListTunnels).await.unwrap() {
        OperatorResponse::Tunnels(t) => {
            assert!(t.iter().any(|x| x.tunnel_id == tunnel), "op2 should see the tunnel");
        }
        other => panic!("unexpected: {other:?}"),
    }

    // The forward tunnel actually works.
    let payload = b"hello-through-the-team-server";
    let mut got = None;
    for _ in 0..30 {
        sleep(Duration::from_millis(100)).await;
        let Ok(mut c) = TcpStream::connect(&fwd_listen).await else { continue };
        if c.write_all(payload).await.is_err() {
            continue;
        }
        let mut buf = vec![0u8; payload.len()];
        if tokio::time::timeout(Duration::from_secs(2), c.read_exact(&mut buf))
            .await
            .map(|r| r.is_ok())
            .unwrap_or(false)
        {
            got = Some(buf);
            break;
        }
    }
    assert_eq!(got.as_deref(), Some(&payload[..]), "forward tunnel must round-trip");

    // Operator #2 closes the tunnel; operator #1 sees the TunnelClosed event.
    match op2.request(OperatorRequest::CloseTunnel { tunnel }).await.unwrap() {
        OperatorResponse::Ok => {}
        other => panic!("close failed: {other:?}"),
    }
    let mut saw_close = false;
    for _ in 0..20 {
        match tokio::time::timeout(Duration::from_millis(500), op1.next_event()).await {
            Ok(Ok(Some(OperatorEvent::TunnelClosed { tunnel_id }))) if tunnel_id == tunnel => {
                saw_close = true;
                break;
            }
            Ok(Ok(Some(_))) => continue,
            _ => break,
        }
    }
    assert!(saw_close, "operator #1 should observe the TunnelClosed event");
}
