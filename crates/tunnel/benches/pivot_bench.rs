//! Vyuh pivot micro-benchmarks.
//!
//! Run with `cargo bench -p vyuh-tunnel`. Measures, over the in-memory mux
//! transport (no TLS, so the numbers isolate the framework rather than the
//! network):
//!
//! * `mux_stream_throughput` — bytes/s through one multiplexed stream.
//! * `mux_overhead` — the same stream vs a raw duplex, as a percentage.
//! * `tunnel_tcp_throughput` — bytes/s through the full agent TCP egress path.
//! * `tunnel_udp_throughput` — a SOCKS5 UDP ASSOCIATE datagram burst through the
//!   agent, in datagrams/s and bytes/s.
//! * `socks5_connect_latency` — per-CONNECT handshake latency through the pivot.
//!
//! Results are printed as a table and written to `benches/baseline.json`
//! (next to this file) so runs can be compared over time. This is a plain
//! `harness = false` binary — no criterion dependency.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::oneshot;

use vyuh_core::TunnelId;
use vyuh_protocol::TunnelKind;
use vyuh_socks5::{AuthConfig, DirectConnector, Socks5Server};
use vyuh_tunnel::{serve_egress, Mux, MuxHandle, Role, TunnelConnector, TunnelUdpConnector};

const DUPLEX_CAP: usize = 1024 * 1024;
const CHUNK: usize = 64 * 1024;

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("runtime");

    let results = rt.block_on(async {
        let mux_mb = bench_mux_stream_throughput(64).await;
        let (raw_mb, overhead) = bench_mux_overhead(64).await;
        let tcp_mb = bench_tunnel_tcp_throughput(64).await;
        let (udp_mb, udp_pps, udp_recv, udp_total) = bench_tunnel_udp_throughput(4000, 1200).await;
        let lat = bench_socks5_connect_latency(500).await;

        serde_json::json!({
            "schema": "vyuh-bench/1",
            "generated_at_unix": SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
            "transport": "in-memory mux duplex (no TLS)",
            "benchmarks": {
                "mux_stream_throughput": {
                    "mb_per_s": round2(mux_mb),
                    "payload_mb": 64,
                    "chunk_bytes": CHUNK,
                },
                "mux_overhead": {
                    "raw_duplex_mb_per_s": round2(raw_mb),
                    "mux_stream_mb_per_s": round2(mux_mb),
                    "overhead_pct": round2(overhead),
                },
                "tunnel_tcp_throughput": {
                    "mb_per_s": round2(tcp_mb),
                    "payload_mb": 64,
                    "path": "controller -> mux -> agent serve_egress -> local sink",
                },
                "tunnel_udp_throughput": {
                    "mb_per_s": round2(udp_mb),
                    "datagrams_per_s": round2(udp_pps),
                    "datagram_bytes": 1200,
                    "datagrams_sent": udp_total,
                    "datagrams_received": udp_recv,
                    "path": "SOCKS5 UDP ASSOCIATE -> mux -> agent -> local UDP echo",
                },
                "socks5_connect_latency": {
                    "iters": lat.iters,
                    "mean_us": round2(lat.mean_us),
                    "p50_us": round2(lat.p50_us),
                    "p99_us": round2(lat.p99_us),
                    "path": "SOCKS5 CONNECT via TunnelConnector -> mux -> agent -> local sink",
                },
            }
        })
    });

    // Print a compact table.
    println!("\nVyuh pivot benchmarks (in-memory mux, no TLS)\n");
    let b = &results["benchmarks"];
    println!(
        "  mux stream throughput    : {:>8} MB/s",
        b["mux_stream_throughput"]["mb_per_s"]
    );
    println!(
        "  mux overhead vs raw      : {:>8} %   (raw {} MB/s)",
        b["mux_overhead"]["overhead_pct"], b["mux_overhead"]["raw_duplex_mb_per_s"]
    );
    println!(
        "  tunnel TCP throughput    : {:>8} MB/s",
        b["tunnel_tcp_throughput"]["mb_per_s"]
    );
    println!(
        "  tunnel UDP throughput    : {:>8} MB/s   ({} dgram/s, {}/{} rx)",
        b["tunnel_udp_throughput"]["mb_per_s"],
        b["tunnel_udp_throughput"]["datagrams_per_s"],
        b["tunnel_udp_throughput"]["datagrams_received"],
        b["tunnel_udp_throughput"]["datagrams_sent"],
    );
    println!(
        "  socks5 connect latency   : {:>8} us mean ({} us p50, {} us p99)",
        b["socks5_connect_latency"]["mean_us"],
        b["socks5_connect_latency"]["p50_us"],
        b["socks5_connect_latency"]["p99_us"],
    );

    // Write baseline.json next to this source file.
    let path = format!("{}/benches/baseline.json", env!("CARGO_MANIFEST_DIR"));
    let pretty = serde_json::to_string_pretty(&results).unwrap();
    std::fs::write(&path, pretty + "\n").expect("write baseline.json");
    println!("\nwrote {path}\n");
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Build a controller/agent mux pair over an in-memory duplex, with the agent
/// running TCP/UDP egress. Returns the controller handle plus both muxes (keep
/// them alive for the duration of a measurement).
fn pivot_with_egress() -> (MuxHandle, Mux, Mux) {
    let (ctrl_io, agent_io) = tokio::io::duplex(DUPLEX_CAP);
    let mut agent_mux = Mux::start(agent_io, Role::Agent);
    tokio::spawn(serve_egress(agent_mux.take_incoming().unwrap()));
    let ctrl_mux = Mux::start(ctrl_io, Role::Controller);
    (ctrl_mux.handle(), ctrl_mux, agent_mux)
}

/// One multiplexed stream to an agent that drains (sinks) it. Returns MB/s.
async fn bench_mux_stream_throughput(payload_mb: usize) -> f64 {
    let (ctrl_io, agent_io) = tokio::io::duplex(DUPLEX_CAP);
    let mut agent_mux = Mux::start(agent_io, Role::Agent);
    let mut incoming = agent_mux.take_incoming().unwrap();
    let (done_tx, done_rx) = oneshot::channel();
    let target = (payload_mb * 1024 * 1024) as u64;
    tokio::spawn(async move {
        if let Some(req) = incoming.recv().await {
            let mut s = req.accept().await.expect("accept");
            let mut buf = vec![0u8; CHUNK];
            let mut total = 0u64;
            while total < target {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => total += n as u64,
                }
            }
            let _ = done_tx.send(total);
        }
    });

    let ctrl_mux = Mux::start(ctrl_io, Role::Controller);
    let handle = ctrl_mux.handle();
    let tid = TunnelId::new();
    handle.open_tunnel(tid, TunnelKind::Socks5).await.unwrap();
    let mut stream = handle.open_stream(tid, "sink:0").await.unwrap();

    let chunk = vec![0xABu8; CHUNK];
    let start = Instant::now();
    let mut sent = 0u64;
    while sent < target {
        stream.write_all(&chunk).await.unwrap();
        sent += CHUNK as u64;
    }
    let total = done_rx.await.unwrap();
    let secs = start.elapsed().as_secs_f64();
    drop(ctrl_mux);
    drop(agent_mux);
    mb(total) / secs
}

/// Raw duplex throughput (no mux), to express mux overhead as a percentage.
async fn bench_mux_overhead(payload_mb: usize) -> (f64, f64) {
    let target = (payload_mb * 1024 * 1024) as u64;
    let (mut a, mut b) = tokio::io::duplex(DUPLEX_CAP);
    let (done_tx, done_rx) = oneshot::channel();
    tokio::spawn(async move {
        let mut buf = vec![0u8; CHUNK];
        let mut total = 0u64;
        while total < target {
            match b.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => total += n as u64,
            }
        }
        let _ = done_tx.send(total);
    });
    let chunk = vec![0xABu8; CHUNK];
    let start = Instant::now();
    let mut sent = 0u64;
    while sent < target {
        a.write_all(&chunk).await.unwrap();
        sent += CHUNK as u64;
    }
    let total = done_rx.await.unwrap();
    let raw_mb = mb(total) / start.elapsed().as_secs_f64();

    let mux_mb = bench_mux_stream_throughput(payload_mb).await;
    let overhead = if raw_mb > 0.0 {
        (1.0 - mux_mb / raw_mb) * 100.0
    } else {
        0.0
    };
    (raw_mb, overhead)
}

/// Full agent TCP egress: controller -> mux -> agent dials a local sink.
async fn bench_tunnel_tcp_throughput(payload_mb: usize) -> f64 {
    let target = (payload_mb * 1024 * 1024) as u64;

    // Local TCP sink that drains and signals when it has read `target` bytes.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sink_addr = listener.local_addr().unwrap();
    let (done_tx, done_rx) = oneshot::channel();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = listener.accept().await {
            let mut buf = vec![0u8; CHUNK];
            let mut total = 0u64;
            while total < target {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => total += n as u64,
                }
            }
            let _ = done_tx.send(total);
        }
    });

    let (handle, ctrl_mux, agent_mux) = pivot_with_egress();
    let tid = TunnelId::new();
    handle.open_tunnel(tid, TunnelKind::Socks5).await.unwrap();
    let mut stream = handle.open_stream(tid, sink_addr.to_string()).await.unwrap();

    let chunk = vec![0xCDu8; CHUNK];
    let start = Instant::now();
    let mut sent = 0u64;
    while sent < target {
        stream.write_all(&chunk).await.unwrap();
        sent += CHUNK as u64;
    }
    let total = done_rx.await.unwrap();
    let secs = start.elapsed().as_secs_f64();
    drop(ctrl_mux);
    drop(agent_mux);
    mb(total) / secs
}

/// SOCKS5 UDP ASSOCIATE datagram burst through the agent. Returns
/// (MB/s, datagrams/s, received, sent).
async fn bench_tunnel_udp_throughput(count: usize, dgram_bytes: usize) -> (f64, f64, u64, u64) {
    // Real UDP echo target.
    let echo = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = match echo.local_addr().unwrap() {
        SocketAddr::V4(v4) => v4,
        _ => unreachable!(),
    };
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65535];
        while let Ok((n, from)) = echo.recv_from(&mut buf).await {
            let _ = echo.send_to(&buf[..n], from).await;
        }
    });

    let (handle, ctrl_mux, agent_mux) = pivot_with_egress();
    let tid = TunnelId::new();
    handle.open_tunnel(tid, TunnelKind::Socks5).await.unwrap();

    let server = Arc::new(
        Socks5Server::new(DirectConnector, AuthConfig::NoAuth).with_udp(
            Arc::new(TunnelUdpConnector::new(handle, tid)),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
        ),
    );
    let (mut client, server_side) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.handle_client(server_side).await });

    // Handshake + UDP ASSOCIATE.
    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut m = [0u8; 2];
    client.read_exact(&mut m).await.unwrap();
    client
        .write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await
        .unwrap();
    let mut rep = [0u8; 10];
    client.read_exact(&mut rep).await.unwrap();
    let relay = SocketAddrV4::new(
        Ipv4Addr::new(rep[4], rep[5], rep[6], rep[7]),
        u16::from_be_bytes([rep[8], rep[9]]),
    );

    let cli = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let payload = vec![0x5Au8; dgram_bytes];
    let mut dg = vec![0x00, 0x00, 0x00, 0x01];
    dg.extend_from_slice(&echo_addr.ip().octets());
    dg.extend_from_slice(&echo_addr.port().to_be_bytes());
    dg.extend_from_slice(&payload);

    // Warm up the relay/agent socket path so the first datagram's setup cost is
    // excluded from the timed run.
    for _ in 0..20 {
        cli.send_to(&dg, relay).await.unwrap();
        let mut rbuf = vec![0u8; 65535];
        if tokio::time::timeout(Duration::from_millis(500), cli.recv(&mut rbuf))
            .await
            .is_ok()
        {
            break;
        }
    }

    // Paced throughput: send in small windows and drain each before the next,
    // so the UDP socket buffers never overflow (an unpaced flood would just
    // measure loss, not carriage). Each datagram round-trips through the agent.
    const WINDOW: usize = 32;
    let mut recv = 0u64;
    let mut bytes = 0u64;
    let mut rbuf = vec![0u8; 65535];
    let start = Instant::now();
    let mut sent = 0usize;
    while sent < count {
        let batch = WINDOW.min(count - sent);
        for _ in 0..batch {
            cli.send_to(&dg, relay).await.unwrap();
        }
        sent += batch;
        // Drain up to `batch` replies, tolerating the odd loss via a deadline.
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut got = 0;
        while got < batch {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, cli.recv(&mut rbuf)).await {
                Ok(Ok(n)) if n >= 10 => {
                    got += 1;
                    recv += 1;
                    bytes += (n - 10) as u64;
                }
                Ok(Ok(_)) => {}
                _ => break,
            }
        }
    }
    let secs = start.elapsed().as_secs_f64();
    drop(ctrl_mux);
    drop(agent_mux);
    (mb(bytes) / secs, recv as f64 / secs, recv, count as u64)
}

struct Latency {
    iters: usize,
    mean_us: f64,
    p50_us: f64,
    p99_us: f64,
}

/// Per-CONNECT latency of the SOCKS5 server fronting a pivot to a local sink.
async fn bench_socks5_connect_latency(iters: usize) -> Latency {
    // Local sink the agent dials for every CONNECT.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sink_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((s, _)) => {
                    tokio::spawn(async move {
                        let mut s = s;
                        let mut buf = [0u8; 1024];
                        let _ = s.read(&mut buf).await;
                    });
                }
                Err(_) => break,
            }
        }
    });

    let (handle, ctrl_mux, agent_mux) = pivot_with_egress();
    let tid = TunnelId::new();
    handle.open_tunnel(tid, TunnelKind::Socks5).await.unwrap();

    let server = Arc::new(Socks5Server::new(
        TunnelConnector::new(handle, tid),
        AuthConfig::NoAuth,
    ));
    let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socks_addr = socks_listener.local_addr().unwrap();
    {
        let server = server.clone();
        tokio::spawn(async move {
            loop {
                match socks_listener.accept().await {
                    Ok((s, _)) => {
                        let server = server.clone();
                        tokio::spawn(async move { server.handle_client(s).await });
                    }
                    Err(_) => break,
                }
            }
        });
    }

    // Build the CONNECT request to the sink once.
    let octets = match sink_addr {
        SocketAddr::V4(v4) => v4.ip().octets(),
        _ => unreachable!(),
    };
    let mut connect = vec![0x05, 0x01, 0x00, 0x01];
    connect.extend_from_slice(&octets);
    connect.extend_from_slice(&sink_addr.port().to_be_bytes());

    let mut samples: Vec<f64> = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        let mut c = TcpStream::connect(socks_addr).await.unwrap();
        c.set_nodelay(true).ok();
        c.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let mut m = [0u8; 2];
        c.read_exact(&mut m).await.unwrap();
        c.write_all(&connect).await.unwrap();
        let mut rep = [0u8; 10];
        c.read_exact(&mut rep).await.unwrap();
        assert_eq!(rep[1], 0x00, "CONNECT should succeed");
        samples.push(t0.elapsed().as_secs_f64() * 1e6);
        drop(c);
    }
    drop(ctrl_mux);
    drop(agent_mux);

    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    let p = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    Latency {
        iters,
        mean_us: mean,
        p50_us: p(0.50),
        p99_us: p(0.99),
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}
