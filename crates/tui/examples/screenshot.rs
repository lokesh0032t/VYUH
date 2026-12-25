//! Renders the live TUI (via `vyuh_tui::render_snapshot`) against a real
//! controller + agent connected over mutual TLS, with a SOCKS5 tunnel opened,
//! and dumps each screen's cell buffer as JSON for off-process image
//! rendering. Not a mockup: this exercises the same `draw` path and the same
//! `Controller` the live binaries use, with genuine registry/tunnel data.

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
use vyuh_tui::{render_snapshot, theme::Theme};

async fn spawn_echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 || sock.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    addr
}

fn dump(buf: &ratatui::buffer::Buffer, path: &str) {
    let area = buf.area();
    let mut rows = Vec::new();
    for y in 0..area.height {
        let mut row = Vec::new();
        for x in 0..area.width {
            let cell = &buf[(x, y)];
            let (fr, fg, fb) = color_rgb(cell.fg, (0xe6, 0xe6, 0xe6));
            let (br, bg, bb) = color_rgb(cell.bg, (0x16, 0x18, 0x1a));
            let bold = cell.modifier.contains(ratatui::style::Modifier::BOLD);
            row.push(serde_json::json!({
                "ch": cell.symbol(),
                "fg": [fr, fg, fb],
                "bg": [br, bg, bb],
                "bold": bold,
            }));
        }
        rows.push(row);
    }
    std::fs::write(path, serde_json::to_string(&rows).unwrap()).unwrap();
    println!("wrote {path} ({}x{})", area.width, area.height);
}

fn color_rgb(c: ratatui::style::Color, default: (u8, u8, u8)) -> (u8, u8, u8) {
    use ratatui::style::Color;
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Reset => default,
        Color::Black => (0, 0, 0),
        Color::White => (0xe6, 0xe6, 0xe6),
        Color::Gray => (0xb0, 0xb0, 0xb0),
        Color::DarkGray => (0x55, 0x55, 0x55),
        _ => default,
    }
}

#[tokio::main]
async fn main() {
    let echo = spawn_echo().await;

    let dir = tempdir().unwrap();
    let pki = generate_dev_pki(&["localhost".into(), "127.0.0.1".into()]).unwrap();
    let p = |n: &str| dir.path().join(n);
    std::fs::write(p("ca.pem"), &pki.ca_cert_pem).unwrap();
    std::fs::write(p("ctrl.pem"), &pki.controller_cert_pem).unwrap();
    std::fs::write(p("ctrl.key"), &pki.controller_key_pem).unwrap();
    std::fs::write(p("agent.pem"), &pki.agent_cert_pem).unwrap();
    std::fs::write(p("agent.key"), &pki.agent_key_pem).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let listen = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    drop(listener);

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

    for _ in 0..50 {
        sleep(Duration::from_millis(100)).await;
        if controller.snapshot().connected_count() >= 1 {
            break;
        }
    }

    // Open a real SOCKS5 pivot so the Tunnels screen has genuine live data.
    let agent_id = controller.snapshot().agents[0].agent_id;
    controller
        .open_socks5_tunnel(agent_id, "127.0.0.1:0")
        .await
        .expect("open tunnel");

    // Drive a little real traffic through the pivot so the byte counters are
    // non-zero: a genuine SOCKS5 CONNECT handshake, then an echoed payload.
    let local = controller.tunnels()[0].local_endpoint.clone();
    if let Ok(mut c) = TcpStream::connect(&local).await {
        let _ = c.write_all(&[0x05, 0x01, 0x00]).await; // greeting: no-auth
        let mut hs = [0u8; 2];
        let _ = c.read_exact(&mut hs).await;

        let mut req = vec![0x05u8, 0x01, 0x00, 0x01]; // CONNECT, IPv4
        if let std::net::IpAddr::V4(v4) = echo.ip() {
            req.extend_from_slice(&v4.octets());
        }
        req.extend_from_slice(&echo.port().to_be_bytes());
        let _ = c.write_all(&req).await;
        let mut reply = [0u8; 10];
        let _ = c.read_exact(&mut reply).await;

        let payload = b"vyuh-screenshot-demo-traffic";
        let _ = c.write_all(payload).await;
        let mut echoed = vec![0u8; payload.len()];
        let _ = c.read_exact(&mut echoed).await;
    }
    sleep(Duration::from_millis(200)).await;

    // Keep real traffic flowing through the pivot for the duration of the
    // render, so the live sparklines (per-agent throughput, host CPU) reflect
    // genuine activity rather than an idle machine. This runs on a dedicated OS
    // thread with blocking sockets so it is not starved while render_snapshot
    // holds a runtime worker. Real bytes through the real SOCKS5 tunnel — not
    // synthesised sample values.
    {
        use std::io::{Read, Write};
        let local = controller.tunnels()[0].local_endpoint.clone();
        let echo_ip = echo.ip();
        let echo_port = echo.port();
        std::thread::spawn(move || loop {
            if let Ok(mut c) = std::net::TcpStream::connect(&local) {
                let _ = c.write_all(&[0x05, 0x01, 0x00]);
                let mut hs = [0u8; 2];
                let _ = c.read_exact(&mut hs);
                let mut req = vec![0x05u8, 0x01, 0x00, 0x01];
                if let std::net::IpAddr::V4(v4) = echo_ip {
                    req.extend_from_slice(&v4.octets());
                }
                req.extend_from_slice(&echo_port.to_be_bytes());
                let _ = c.write_all(&req);
                let mut reply = [0u8; 10];
                let _ = c.read_exact(&mut reply);
                for _ in 0..400 {
                    let payload = vec![0x41u8; 8192];
                    if c.write_all(&payload).is_err() {
                        break;
                    }
                    let mut e = vec![0u8; payload.len()];
                    if c.read_exact(&mut e).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        });
    }
    sleep(Duration::from_millis(150)).await;

    // Also open a real routed TUN tunnel, if this container can create one,
    // so the dashboard's Routes panel shows genuine data too.
    #[cfg(target_os = "linux")]
    if vyuh_tun::can_create_tun() {
        let agent_id = controller.snapshot().agents[0].agent_id;
        match controller
            .open_tun_tunnel(agent_id, "vyuhshot0", &[("10.95.0.0".parse().unwrap(), 24)])
            .await
        {
            Ok(_) => println!("opened a real TUN tunnel for the screenshot"),
            Err(e) => println!("skipping TUN tunnel in screenshot (no privilege?): {e}"),
        }
        sleep(Duration::from_millis(150)).await;
    }

    // Render on a blocking thread so the controller/agent/traffic tasks keep
    // running on the runtime workers while render_snapshot seeds its sparklines
    // — otherwise the blocking seed loop would freeze the very traffic it's
    // trying to measure.
    let c = controller.clone();
    tokio::task::spawn_blocking(move || {
        let (w, h) = (140, 44);
        for screen in ["overview", "agents", "tunnels", "routes", "topology", "monitor", "logs"] {
            dump(
                &render_snapshot(&c, Theme::dark(), screen, 0, w, h),
                &format!("/tmp/vyuh-shot-{screen}.json"),
            );
        }
    })
    .await
    .unwrap();
}
