//! Remote agent disconnect over real TLS, through the operator channel.
//!
//! An agent runs its normal reconnecting run-loop and registers with the
//! controller. An operator connects over mutual TLS and issues
//! `DisconnectAgent`. The controller sends the agent a graceful `Goodbye`, so
//! the agent tears its session down cleanly AND stays down (its run-loop
//! returns rather than reconnecting). This is what `vyuh ctl disconnect`
//! drives.

use std::time::Duration;

use tempfile::tempdir;
use tokio::time::{sleep, timeout};

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsPaths};
use vyuh_controller::{Controller, OperatorClient};
use vyuh_protocol::{OperatorRequest, OperatorResponse};
use vyuh_transport::generate_dev_pki_multi;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn operator_disconnects_agent_gracefully_and_it_stays_down() {
    let pki = generate_dev_pki_multi(&["localhost".into(), "127.0.0.1".into()], 1, 1).unwrap();
    let dir = tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("a.pem"), &pki.agents[0].cert_pem).unwrap();
    std::fs::write(p("a.key"), &pki.agents[0].key_pem).unwrap();
    let agent_id = pki.agents[0].agent_id;

    let ctrl_listen = format!("127.0.0.1:{}", free_port());
    let op_listen = format!("127.0.0.1:{}", free_port());

    let controller = Controller::new(ControllerConfig {
        listen: ctrl_listen.clone(),
        tls: TlsPaths { ca_cert: p("ca.pem"), cert: p("ctrl.pem"), key: p("ctrl.key") },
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

    // The agent runs its real reconnecting loop (base backoff 1s). If the
    // disconnect were not terminal, it would reconnect within ~1s.
    let agent = Agent::new(
        AgentConfig {
            controller: ctrl_listen.clone(),
            server_name: "localhost".into(),
            tls_inline: None,
            tls: TlsPaths { ca_cert: p("ca.pem"), cert: p("a.pem"), key: p("a.key") },
            reconnect_base_secs: 1,
            reconnect_max_secs: 2,
        },
        agent_id,
    )
    .unwrap();
    let agent_task = tokio::spawn(async move { agent.run_forever().await });

    // Wait for the agent to register.
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 1 {
            break;
        }
    }
    assert_eq!(controller.snapshot().connected_count(), 1, "agent did not register");

    // Operator connects and disconnects the agent (the `vyuh ctl` path).
    let mut op = OperatorClient::connect(
        &op_listen,
        "localhost",
        pki.ca_cert_pem.as_bytes(),
        pki.operators[0].cert_pem.as_bytes(),
        pki.operators[0].key_pem.as_bytes(),
        "vyuh-ctl",
    )
    .await
    .unwrap();

    match op
        .request(OperatorRequest::DisconnectAgent { agent: agent_id })
        .await
        .unwrap()
    {
        OperatorResponse::Ok => {}
        other => panic!("disconnect failed: {other:?}"),
    }

    // The agent's run-loop must RETURN (graceful terminal shutdown), not
    // reconnect. Allow generously more than the 1s reconnect backoff.
    timeout(Duration::from_secs(6), agent_task)
        .await
        .expect("agent run-loop should return after a graceful disconnect")
        .expect("agent task should not panic");

    // And it must not have come back: the controller shows no connected agent.
    sleep(Duration::from_millis(500)).await;
    assert_eq!(
        controller.snapshot().connected_count(),
        0,
        "agent must stay disconnected after a graceful operator disconnect"
    );

    // Disconnecting an unknown agent is reported as an error over the channel.
    match op
        .request(OperatorRequest::DisconnectAgent {
            agent: vyuh_core::AgentId::new(),
        })
        .await
        .unwrap()
    {
        OperatorResponse::Error { .. } => {}
        other => panic!("expected error for unknown agent, got {other:?}"),
    }
}
