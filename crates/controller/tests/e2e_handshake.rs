//! End-to-end control-plane test: a real agent connects to a real controller
//! over mutually-authenticated TLS on the loopback interface, registers, and
//! appears in the registry snapshot.
//!
//! This is the automated form of the manual smoke test recorded in
//! `TEST_RESULTS.md`.

use std::time::Duration;

use tempfile::tempdir;
use tokio::time::sleep;

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsPaths};
use vyuh_controller::Controller;
use vyuh_transport::generate_dev_pki;

fn free_port() -> u16 {
    // Bind to an ephemeral port, read it, then release it for reuse.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_registers_with_controller() {
    let dir = tempdir().unwrap();
    let pki = generate_dev_pki(&["localhost".to_string(), "127.0.0.1".to_string()]).unwrap();

    let p = |name: &str| dir.path().join(name);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("agent.pem"), &pki.agent_cert_pem).unwrap();
    std::fs::write(p("agent.key"), &pki.agent_key_pem).unwrap();

    let port = free_port();
    let listen = format!("127.0.0.1:{port}");

    let controller = Controller::new(ControllerConfig {
        listen: listen.clone(),
        tls: TlsPaths {
            ca_cert: p("ca.pem"),
            cert: p("ctrl.pem"),
            key: p("ctrl.key"),
        },
        heartbeat_interval_secs: 1,
        max_agents: 16,
        operator_listen: None,
    })
    .expect("controller init");

    let run_handle = {
        let c = controller.clone();
        tokio::spawn(async move {
            let _ = c.run().await;
        })
    };

    // Give the listener a moment to bind.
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
    .expect("agent init");

    let agent_handle = tokio::spawn(async move {
        // connect_once serves until the connection ends; run it in the
        // background while the test inspects the registry.
        let _ = agent.connect_once().await;
    });

    // Poll the registry for up to ~3s for the agent to appear.
    let mut registered = false;
    for _ in 0..30 {
        sleep(Duration::from_millis(100)).await;
        let snap = controller.snapshot();
        if snap.connected_count() >= 1
            && snap.agents.iter().any(|a| a.agent_id == pki.agent_id)
        {
            registered = true;
            break;
        }
    }

    agent_handle.abort();
    run_handle.abort();

    assert!(
        registered,
        "agent did not register with the controller within the timeout"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_claiming_wrong_id_is_rejected() {
    // The agent presents a valid CA-issued certificate (so TLS succeeds) but
    // asserts an AgentId that does not match the certificate CN. The
    // controller must reject it on identity-binding grounds.
    let dir = tempdir().unwrap();
    let pki = generate_dev_pki(&["localhost".to_string(), "127.0.0.1".to_string()]).unwrap();
    let p = |name: &str| dir.path().join(name);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("agent.pem"), &pki.agent_cert_pem).unwrap();
    std::fs::write(p("agent.key"), &pki.agent_key_pem).unwrap();

    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    let controller = Controller::new(ControllerConfig {
        listen: listen.clone(),
        tls: TlsPaths {
            ca_cert: p("ca.pem"),
            cert: p("ctrl.pem"),
            key: p("ctrl.key"),
        },
        heartbeat_interval_secs: 1,
        max_agents: 16,
        operator_listen: None,
    })
    .unwrap();
    let run_handle = {
        let c = controller.clone();
        tokio::spawn(async move {
            let _ = c.run().await;
        })
    };
    sleep(Duration::from_millis(300)).await;

    // Deliberately construct the agent with a *different* id than the cert CN.
    let wrong_id = vyuh_core::AgentId::new();
    assert_ne!(wrong_id, pki.agent_id);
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
        wrong_id,
    )
    .unwrap();

    let result = agent.connect_once().await;
    run_handle.abort();
    assert!(
        result.is_err(),
        "agent claiming an id that does not match its certificate CN must be rejected"
    );
    assert_eq!(controller.snapshot().connected_count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_with_foreign_ca_is_rejected() {
    let dir = tempdir().unwrap();
    // Controller trusts PKI #1.
    let pki1 = generate_dev_pki(&["localhost".to_string()]).unwrap();
    // Agent presents a client cert from an unrelated PKI #2.
    let pki2 = generate_dev_pki(&["localhost".to_string()]).unwrap();

    let p = |name: &str| dir.path().join(name);
    std::fs::write(p("ca1.pem"), &pki1.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki1.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki1.controller_key_pem).unwrap();
    std::fs::write(p("agent2.pem"), &pki2.agent_cert_pem).unwrap();
    std::fs::write(p("agent2.key"), &pki2.agent_key_pem).unwrap();

    let port = free_port();
    let listen = format!("127.0.0.1:{port}");

    let controller = Controller::new(ControllerConfig {
        listen: listen.clone(),
        tls: TlsPaths {
            ca_cert: p("ca1.pem"),
            cert: p("ctrl.pem"),
            key: p("ctrl.key"),
        },
        heartbeat_interval_secs: 1,
        max_agents: 16,
        operator_listen: None,
    })
    .unwrap();

    let run_handle = {
        let c = controller.clone();
        tokio::spawn(async move {
            let _ = c.run().await;
        })
    };
    sleep(Duration::from_millis(300)).await;

    let agent = Agent::new(
        AgentConfig {
            controller: listen,
            server_name: "localhost".into(),
            tls_inline: None,
            tls: TlsPaths {
                // Agent trusts the real controller CA, but presents a cert
                // signed by a different CA — the controller must reject it.
                ca_cert: p("ca1.pem"),
                cert: p("agent2.pem"),
                key: p("agent2.key"),
            },
            reconnect_base_secs: 1,
            reconnect_max_secs: 4,
        },
        pki2.agent_id,
    )
    .unwrap();

    let result = agent.connect_once().await;
    run_handle.abort();

    assert!(
        result.is_err(),
        "agent with a foreign CA certificate should be rejected at the TLS layer"
    );
    // And the registry must not contain it.
    assert_eq!(controller.snapshot().connected_count(), 0);
}
