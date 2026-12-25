//! Dynamic agent generation: an agent identity issued at runtime from the CA,
//! carried entirely inline in its config (no cert files), connects to the
//! controller over mutual TLS and registers.

use std::time::Duration;

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsInline, TlsPaths};
use vyuh_controller::Controller;
use vyuh_core::AgentId;
use vyuh_transport::{generate_dev_pki, issue_agent_cert};
use tempfile::tempdir;
use tokio::time::sleep;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn generated_agent_bundle_registers_over_tls() {
    // A CA + controller cert, as `vyuh gen-pki` would produce.
    let pki = generate_dev_pki(&["localhost".into(), "127.0.0.1".into()]).unwrap();
    let dir = tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();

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

    // Dynamic generation: issue a brand-new agent identity from the CA...
    let issued = issue_agent_cert(&pki.ca_cert_pem, &pki.ca_key_pem).unwrap();
    let issued_id: AgentId = issued.agent_id;

    // ...and configure the agent entirely from inline PEM (a bundle), with NO
    // cert files on disk (tls paths left empty / default).
    let config = AgentConfig {
        controller: ctrl_listen.clone(),
        server_name: "localhost".into(),
        tls: TlsPaths::default(),
        tls_inline: Some(TlsInline {
            ca_cert_pem: pki.ca_cert_pem.clone(),
            cert_pem: issued.cert_pem.clone(),
            key_pem: issued.key_pem.clone(),
        }),
        reconnect_base_secs: 1,
        reconnect_max_secs: 4,
    };
    let agent = Agent::new(config, issued_id).unwrap();
    tokio::spawn(async move {
        loop {
            let _ = agent.connect_once().await;
            sleep(Duration::from_millis(200)).await;
        }
    });

    // The generated agent registers, and its registered id is the one baked
    // into the generated certificate.
    let mut registered = false;
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        let snap = controller.snapshot();
        if snap.agents.iter().any(|a| a.agent_id == issued_id) {
            registered = true;
            break;
        }
    }
    assert!(registered, "dynamically generated agent should register with its issued identity");
}
