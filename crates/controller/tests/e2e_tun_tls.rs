//! Real-TLS controller test for `open_tun_tunnel`.
//!
//! A controller and agent connect over mutual TLS; the controller opens a TUN
//! tunnel through the agent. Verifies what this controller path owns, against
//! the live kernel: the interface exists and is up, the requested route is
//! installed in the kernel table pointing at it, the tunnel is recorded, and
//! packets the kernel emits into the interface are counted as they are carried
//! toward the agent.
//!
//! The end-to-end TCP data path through the agent's userland stack is covered
//! by `vyuh-tunnel/tests/e2e_tun_mux.rs`. It is not repeated here because on a
//! single host the agent's real dial would route back into the same TUN.
//!
//! Requires CAP_NET_ADMIN; skips cleanly otherwise.

#![cfg(target_os = "linux")]

use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

use tempfile::tempdir;
use tokio::time::sleep;

use vyuh_agent::Agent;
use vyuh_config::{AgentConfig, ControllerConfig, TlsPaths};
use vyuh_controller::Controller;
use vyuh_routing::manager::RouteBackend;
use vyuh_routing::NetlinkBackend;
use vyuh_transport::generate_dev_pki;

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tun_tunnel_opens_over_tls() {
    if !vyuh_tun::can_create_tun() {
        eprintln!("skipping TUN-over-TLS test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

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

    let tid = controller
        .open_tun_tunnel(pki.agent_id, "vyuhtls0", &[(Ipv4Addr::new(10, 91, 0, 0), 24)])
        .await
        .expect("open TUN tunnel");

    // Interface exists and is administratively up.
    let flags = std::fs::read_to_string("/sys/class/net/vyuhtls0/flags")
        .expect("interface should exist in sysfs");
    let flags = u32::from_str_radix(flags.trim().trim_start_matches("0x"), 16).unwrap();
    assert!(flags & 0x1 != 0, "interface should be up (IFF_UP)");

    // The route is really in the kernel table, bound to our interface.
    let listed = NetlinkBackend::new().unwrap().list().unwrap();
    assert!(
        listed.iter().any(|r| r.network == Ipv4Addr::new(10, 91, 0, 0)
            && r.prefix_len == 24
            && r.dev == "vyuhtls0"),
        "route 10.91.0.0/24 dev vyuhtls0 should be installed"
    );

    // Recorded as a TUN tunnel.
    let t = controller.tunnels().into_iter().find(|t| t.id == tid).expect("tunnel recorded");
    assert_eq!(t.kind, "tun");
    assert_eq!(t.stats().bytes_client_to_target, 0);

    // The installed route is surfaced for operator status (the Routes screen),
    // bound to this tunnel and this agent.
    let routes = controller.routes();
    let r = routes.iter().find(|r| r.tunnel_id == tid).expect("route recorded");
    assert_eq!(r.network, Ipv4Addr::new(10, 91, 0, 0));
    assert_eq!(r.prefix_len, 24);
    assert_eq!(r.agent_id, pki.agent_id);
    assert_eq!(r.dev, "vyuhtls0");
    assert!(r.installed);

    // A datagram routed into the subnet is emitted into the TUN and carried
    // toward the agent; the outbound byte counter must reflect it.
    let sock = UdpSocket::bind("0.0.0.0:0").unwrap();
    sock.send_to(b"probe", "10.91.0.9:9").unwrap();
    let mut counted = 0;
    for _ in 0..30 {
        sleep(Duration::from_millis(100)).await;
        counted = controller
            .tunnels()
            .into_iter()
            .find(|t| t.id == tid)
            .unwrap()
            .stats()
            .bytes_client_to_target;
        if counted > 0 {
            break;
        }
    }
    assert!(counted >= 28 + 5, "outbound bytes should count the IP/UDP packet, got {counted}");

    // Closing the tunnel removes its route from the surfaced set (the kernel
    // drops the route with the interface).
    controller.close_tunnel(tid).expect("close tunnel");
    assert!(
        controller.routes().iter().all(|r| r.tunnel_id != tid),
        "route should be gone after the tunnel closes",
    );

    agent_task.abort();
}
