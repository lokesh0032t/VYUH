//! Demonstration dataset. Every value here is clearly surfaced to the UI as
//! `source: "demo"`. It is built from the real `vyuh_core` identifier and
//! platform types and shaped exactly like live controller output, so the
//! frontend contract is identical whether data is demo or live.
//!
//! NOTHING here claims live backend connectivity. Host CPU/MEM/NET metrics are
//! read separately from `/proc` (see `sysmon.rs`) and are genuinely real even
//! in demo mode.

use crate::dto::*;
use std::time::{SystemTime, UNIX_EPOCH};
use vyuh_core::{AgentId, Platform, TunnelId};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

/// A fixed, human-readable id so demo entities are stable across calls while
/// still exercising the real id formatting (prefix + 8 hex).
fn agent_id(seed: u8) -> (String, String) {
    let uuid = uuid_from_seed(seed, 0xA6);
    let id: AgentId = uuid.into();
    (id.short(), id.to_string())
}
fn tunnel_id(seed: u8) -> (String, String) {
    let uuid = uuid_from_seed(seed, 0x7C);
    let id: TunnelId = uuid.into();
    (id.short(), id.to_string())
}

/// Build a deterministic UUID so demo ids don't churn between calls.
fn uuid_from_seed(seed: u8, salt: u8) -> uuid::Uuid {
    let mut bytes = [0u8; 16];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = seed
            .wrapping_mul(31)
            .wrapping_add(salt)
            .wrapping_add((i as u8).wrapping_mul(17));
    }
    // set version (4) and variant bits so it's a well-formed UUIDv4-shaped value
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes)
}

struct AgentSpec {
    seed: u8,
    name: &'static str,
    hostname: &'static str,
    os: &'static str,
    arch: &'static str,
    os_version: &'static str,
    ip: &'static str,
    connected_addr: &'static str,
    status: &'static str,
    uptime_secs: u64,
    last_seen_secs: u64,
    group: &'static str,
    ifaces: &'static [(&'static str, &'static [&'static str], bool, bool)],
    routed: &'static [&'static str],
}

const AGENTS: &[AgentSpec] = &[
    AgentSpec {
        seed: 1,
        name: "Agent-01",
        hostname: "pivot-linux",
        os: "linux",
        arch: "x86_64",
        os_version: "Ubuntu 24.04 LTS",
        ip: "10.10.10.5",
        connected_addr: "10.10.10.5:51022",
        status: "online",
        uptime_secs: 4320, // 1h12m
        last_seen_secs: 4,
        group: "edge",
        ifaces: &[
            ("eth0", &["10.10.10.5/24"], true, false),
            ("tun0", &["10.20.0.1/24"], true, false),
            ("lo", &["127.0.0.1/8"], true, true),
        ],
        routed: &["10.10.10.0/24"],
    },
    AgentSpec {
        seed: 2,
        name: "Agent-02",
        hostname: "win-pivot",
        os: "windows",
        arch: "x86_64",
        os_version: "Windows 11 Pro 23H2",
        ip: "10.10.20.8",
        connected_addr: "10.10.20.8:49610",
        status: "online",
        uptime_secs: 2760, // 46m
        last_seen_secs: 2,
        group: "corp",
        ifaces: &[
            ("Ethernet0", &["10.10.20.8/24"], true, false),
            ("tun1", &["10.20.1.1/24"], true, false),
        ],
        routed: &["172.16.5.0/24", "192.168.50.0/24"],
    },
    AgentSpec {
        seed: 3,
        name: "Agent-03",
        hostname: "lab-pivot",
        os: "linux",
        arch: "aarch64",
        os_version: "Debian 12",
        ip: "10.10.30.7",
        connected_addr: "10.10.30.7:0",
        status: "offline",
        uptime_secs: 0,
        last_seen_secs: 720, // 12m ago
        group: "lab",
        ifaces: &[("eth0", &["10.10.30.7/24"], false, false)],
        routed: &[],
    },
];

fn os_label(os: &str, arch: &str) -> String {
    let pretty = match os {
        "linux" => "Linux",
        "windows" => "Windows",
        "darwin" => "macOS",
        other => other,
    };
    format!("{pretty} ({arch})")
}

pub fn agents() -> Vec<AgentDto> {
    AGENTS
        .iter()
        .map(|a| {
            let (id, full_id) = agent_id(a.seed);
            // exercise the real Platform type
            let _p = Platform {
                os: a.os.into(),
                arch: a.arch.into(),
                version: Some(a.os_version.into()),
            };
            let interfaces = a
                .ifaces
                .iter()
                .map(|(name, addrs, up, lo)| InterfaceDto {
                    name: (*name).into(),
                    addresses: addrs.iter().map(|s| (*s).to_string()).collect(),
                    is_up: *up,
                    is_loopback: *lo,
                    mtu: Some(1500),
                })
                .collect();
            let active = AGENTS_TUNNELS
                .iter()
                .filter(|(s, _, _, _, _, _)| *s == a.seed && a.status == "online")
                .count() as u32;
            AgentDto {
                id,
                full_id,
                name: a.name.into(),
                hostname: a.hostname.into(),
                os: a.os.into(),
                os_label: os_label(a.os, a.arch),
                arch: a.arch.into(),
                os_version: Some(a.os_version.into()),
                agent_version: "0.1.0".into(),
                status: a.status.into(),
                primary_ip: Some(a.ip.into()),
                connected_addr: a.connected_addr.into(),
                uptime_secs: a.uptime_secs,
                last_seen_secs: a.last_seen_secs,
                label: Some(a.name.into()),
                group: Some(a.group.into()),
                active_tunnels: active,
                interfaces,
                routed_networks: a.routed.iter().map(|s| (*s).to_string()).collect(),
            }
        })
        .collect()
}

// (agent_seed, tunnel_seed, kind, duration_secs, base_bytes, local_endpoint)
const AGENTS_TUNNELS: &[(u8, u8, &str, u64, u64, &str)] = &[
    (1, 1, "socks5", 720, 4_200_000, "127.0.0.1:1080"),
    (1, 2, "tun", 1680, 6_800_000, "10.20.0.1:0"),
    (2, 3, "tun", 1140, 3_100_000, "10.20.1.1:0"),
    (2, 4, "socks5", 660, 1_900_000, "127.0.0.1:1081"),
];

pub fn tunnels() -> Vec<TunnelDto> {
    let agent_name = |seed: u8| AGENTS.iter().find(|a| a.seed == seed).map(|a| a.name).unwrap_or("?");
    let jitter = (now_ms() / 1000) % 97;
    AGENTS_TUNNELS
        .iter()
        .map(|(aseed, tseed, kind, dur, base, local)| {
            let (id, full_id) = tunnel_id(*tseed);
            let (aid, _) = agent_id(*aseed);
            let tx = base + jitter * 2048;
            let rx = (base * 7 / 10) + jitter * 1024;
            let remote = match *kind {
                "socks5" => Some("egress via agent".to_string()),
                _ => Some(format!("{}/24", AGENTS.iter().find(|a| a.seed == *aseed).and_then(|a| a.routed.first()).copied().unwrap_or("0.0.0.0").trim_end_matches("/24"))),
            };
            TunnelDto {
                id,
                full_id,
                agent_id: aid,
                agent_name: agent_name(*aseed).into(),
                kind: (*kind).into(),
                state: "active".into(),
                local_endpoint: Some((*local).into()),
                remote_endpoint: remote,
                bytes_tx: tx,
                bytes_rx: rx,
                connections_opened: 14 + jitter,
                connections_failed: 0,
                duration_secs: *dur + (now_ms() / 1000) % 60,
                health: "healthy".into(),
            }
        })
        .collect()
}

pub fn routes() -> Vec<RouteDto> {
    let specs = [
        ("10.10.10.0/24", 1u8, "tun0", "Internal LAN", "verified"),
        ("172.16.5.0/24", 2, "tun1", "DB Network", "verified"),
        ("192.168.50.0/24", 2, "tun1", "Research Lab", "configured"),
    ];
    specs
        .iter()
        .enumerate()
        .map(|(i, (net, aseed, dev, _label, reach))| {
            let (aid, _) = agent_id(*aseed);
            let aname = AGENTS.iter().find(|a| a.seed == *aseed).map(|a| a.name).unwrap_or("?");
            RouteDto {
                id: format!("R-{:03}", i + 1),
                network: (*net).into(),
                gateway: "vyuh-tun".into(),
                agent_id: aid,
                agent_name: aname.into(),
                dev: (*dev).into(),
                kind: "tun".into(),
                install: "installed".into(),
                reach: (*reach).into(),
                conflict: false,
            }
        })
        .collect()
}

pub fn events() -> Vec<EventDto> {
    let base = now_ms();
    let items = [
        (12_000u64, "info", "tunnel", "Tunnel T-001 traffic \u{2191} 1.2 MB", Some(1u8), Some(1u8)),
        (78_000, "info", "agent", "Agent-01 heartbeat", Some(1), None),
        (240_000, "info", "routing", "Route added: 10.10.10.0/24", Some(1), None),
        (390_000, "info", "tunnel", "Tunnel T-003 established", Some(2), Some(3)),
        (520_000, "error", "agent", "Agent-03 disconnected", Some(3), None),
        (640_000, "warn", "tunnel", "Tunnel T-004 degraded, retrying", Some(2), Some(4)),
        (900_000, "info", "controller", "Controller accepted agent win-pivot", Some(2), None),
        (1_200_000, "info", "tunnel", "Tunnel T-002 established", Some(1), Some(2)),
        (1_500_000, "warn", "routing", "Route 192.168.50.0/24 reachability: configured (unverified)", Some(2), None),
        (1_800_000, "info", "controller", "mTLS handshake with pivot-linux", Some(1), None),
    ];
    items
        .iter()
        .enumerate()
        .map(|(i, (ago, sev, comp, msg, aseed, tseed))| EventDto {
            id: format!("E-{:04}", i + 1),
            at_ms: base.saturating_sub(*ago),
            severity: (*sev).into(),
            component: (*comp).into(),
            message: (*msg).into(),
            agent_id: aseed.map(|s| agent_id(s).0),
            tunnel_id: tseed.map(|s| tunnel_id(s).0),
        })
        .collect()
}

pub fn topology() -> (Vec<TopoNode>, Vec<TopoEdge>) {
    let mut nodes = vec![
        TopoNode { id: "operator".into(), kind: "operator".into(), label: "Operator".into(), sub: Some("10.10.14.23".into()), status: "online".into(), os: None },
        TopoNode { id: "controller".into(), kind: "controller".into(), label: "VYUH Controller".into(), sub: Some("10.10.14.23".into()), status: "online".into(), os: None },
    ];
    let mut edges = vec![TopoEdge { id: "e-op-ctrl".into(), source: "operator".into(), target: "controller".into(), kind: "tunnel".into(), label: Some("mTLS".into()) }];

    for a in AGENTS {
        let (aid, _) = agent_id(a.seed);
        nodes.push(TopoNode {
            id: aid.clone(),
            kind: "agent".into(),
            label: a.name.into(),
            sub: Some(format!("{} ({})", a.ip, if a.os == "windows" { "Windows" } else { "Linux" })),
            status: a.status.into(),
            os: Some(a.os.into()),
        });
        edges.push(TopoEdge {
            id: format!("e-ctrl-{}", aid),
            source: "controller".into(),
            target: aid.clone(),
            kind: if a.status == "offline" { "offline".into() } else { "tunnel".into() },
            label: if a.status == "offline" { Some("offline".into()) } else { None },
        });
        for net in a.routed {
            let nid = format!("net-{}", net.replace(['.', '/'], "-"));
            if !nodes.iter().any(|n| n.id == nid) {
                let label_name = match *net {
                    "10.10.10.0/24" => "Internal LAN",
                    "172.16.5.0/24" => "DB Network",
                    "192.168.50.0/24" => "Research Lab",
                    _ => "Subnet",
                };
                nodes.push(TopoNode { id: nid.clone(), kind: "network".into(), label: (*net).into(), sub: Some(label_name.into()), status: "neutral".into(), os: None });
            }
            edges.push(TopoEdge { id: format!("e-{}-{}", aid, nid), source: aid.clone(), target: nid, kind: "route".into(), label: None });
        }
    }
    (nodes, edges)
}

pub fn cluster(uptime_secs: u64) -> ClusterStatus {
    let ag = agents();
    let online = ag.iter().filter(|a| a.status == "online").count() as u32;
    ClusterStatus {
        source: DataSource::Demo,
        controller_online: true,
        controller_addr: "10.10.14.23:8443".into(),
        controller_version: env!("CARGO_PKG_VERSION").into(),
        agents_total: ag.len() as u32,
        agents_online: online,
        tunnels_active: tunnels().iter().filter(|t| t.state == "active").count() as u32,
        routes_installed: routes().iter().filter(|r| r.install == "installed").count() as u32,
        uptime_secs,
    }
}

pub fn diagnostics() -> Vec<DiagnosticCheck> {
    vec![
        DiagnosticCheck { id: "ctrl-listener".into(), category: "Controller".into(), name: "mTLS listener".into(), status: "ok".into(), detail: "Listening on 10.10.14.23:8443 (rustls, mutual TLS)".into() },
        DiagnosticCheck { id: "ctrl-pki".into(), category: "Controller".into(), name: "PKI / certificate chain".into(), status: "ok".into(), detail: "CA valid, cert\u{2194}ID binding enforced".into() },
        DiagnosticCheck { id: "agent-01".into(), category: "Agents".into(), name: "Agent-01 connectivity".into(), status: "ok".into(), detail: "Heartbeat 4s ago, RTT 11ms".into() },
        DiagnosticCheck { id: "agent-02".into(), category: "Agents".into(), name: "Agent-02 connectivity".into(), status: "ok".into(), detail: "Heartbeat 2s ago, RTT 23ms".into() },
        DiagnosticCheck { id: "agent-03".into(), category: "Agents".into(), name: "Agent-03 connectivity".into(), status: "error".into(), detail: "No heartbeat for 12m \u{2014} marked offline".into() },
        DiagnosticCheck { id: "tun-health".into(), category: "Tunnels".into(), name: "Tunnel data paths".into(), status: "warn".into(), detail: "3 healthy, T-004 degraded (retrying)".into() },
        DiagnosticCheck { id: "route-reach".into(), category: "Routing".into(), name: "Route reachability".into(), status: "warn".into(), detail: "192.168.50.0/24 configured but not yet verified".into() },
        DiagnosticCheck { id: "tun-dev".into(), category: "Network".into(), name: "TUN device".into(), status: "ok".into(), detail: "vyuh-tun up, MTU 1500".into() },
    ]
}
