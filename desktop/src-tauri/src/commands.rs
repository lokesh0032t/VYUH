//! Tauri command surface + backend state.
//!
//! Commands map 1:1 to what a live `vyuh_controller::Controller` can provide.
//! The active [`DataSource`] decides whether demo data or live controller data
//! is returned; the frontend always receives the source alongside the data and
//! labels it, so demonstration data is never presented as live.

use crate::demo;
use crate::dto::*;
use crate::sysmon::SysMon;
use std::sync::Mutex;
use std::time::SystemTime;
use tauri::State;

const HIST_CAP: usize = 120;

struct History {
    cpu: Vec<MetricPoint>,
    mem: Vec<MetricPoint>,
    net_rx: Vec<MetricPoint>,
    net_tx: Vec<MetricPoint>,
    thr_rx: Vec<MetricPoint>,
    thr_tx: Vec<MetricPoint>,
}

impl History {
    fn new() -> Self {
        History {
            cpu: Vec::new(),
            mem: Vec::new(),
            net_rx: Vec::new(),
            net_tx: Vec::new(),
            thr_rx: Vec::new(),
            thr_tx: Vec::new(),
        }
    }
    fn push(series: &mut Vec<MetricPoint>, t: u64, v: f64) {
        series.push(MetricPoint { t, v });
        if series.len() > HIST_CAP {
            let overflow = series.len() - HIST_CAP;
            series.drain(0..overflow);
        }
    }
}

pub struct Backend {
    started: SystemTime,
    source: Mutex<DataSource>,
    sysmon: SysMon,
    hist: Mutex<History>,
    #[cfg(feature = "live")]
    live: crate::live::LiveState,
}

impl Backend {
    pub fn new() -> Self {
        let source = Mutex::new(DataSource::Demo);
        #[cfg(feature = "live")]
        let live = {
            let ls = crate::live::LiveState::new();
            if ls.try_env_connect() {
                *source.lock().unwrap() = DataSource::Live;
            }
            ls
        };
        Backend {
            started: SystemTime::now(),
            source,
            sysmon: SysMon::new(),
            hist: Mutex::new(History::new()),
            #[cfg(feature = "live")]
            live,
        }
    }

    // Live provider accessors. Without the `live` feature these return None so
    // Live mode yields honest empty data instead of fabricating anything.
    #[cfg(feature = "live")]
    fn live_agents(&self) -> Option<Vec<AgentDto>> {
        self.live.agents()
    }
    #[cfg(not(feature = "live"))]
    fn live_agents(&self) -> Option<Vec<AgentDto>> {
        None
    }
    #[cfg(feature = "live")]
    fn live_tunnels(&self) -> Option<Vec<TunnelDto>> {
        self.live.tunnels()
    }
    #[cfg(not(feature = "live"))]
    fn live_tunnels(&self) -> Option<Vec<TunnelDto>> {
        None
    }
    #[cfg(feature = "live")]
    fn live_cluster(&self) -> Option<ClusterStatus> {
        self.live.cluster()
    }
    #[cfg(not(feature = "live"))]
    fn live_cluster(&self) -> Option<ClusterStatus> {
        None
    }
    #[cfg(feature = "live")]
    fn live_connected(&self) -> bool {
        self.live.is_connected()
    }
    #[cfg(not(feature = "live"))]
    fn live_connected(&self) -> bool {
        false
    }
    #[cfg(feature = "live")]
    fn live_topology(&self) -> Option<(Vec<TopoNode>, Vec<TopoEdge>)> {
        self.live.topology()
    }
    #[cfg(not(feature = "live"))]
    fn live_topology(&self) -> Option<(Vec<TopoNode>, Vec<TopoEdge>)> {
        None
    }

    fn uptime_secs(&self) -> u64 {
        SystemTime::now().duration_since(self.started).map(|d| d.as_secs()).unwrap_or(0)
    }

    fn source(&self) -> DataSource {
        *self.source.lock().unwrap()
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

// ---- commands -------------------------------------------------------------

#[tauri::command]
pub fn get_data_source(state: State<Backend>) -> DataSource {
    state.source()
}

#[tauri::command]
pub fn set_data_source(state: State<Backend>, source: String) -> DataSource {
    let next = match source.as_str() {
        "live" => DataSource::Live,
        _ => DataSource::Demo,
    };
    *state.source.lock().unwrap() = next;
    next
}

#[tauri::command]
pub fn get_cluster_status(state: State<Backend>) -> ClusterStatus {
    match state.source() {
        DataSource::Demo => demo::cluster(state.uptime_secs()),
        DataSource::Live => state.live_cluster().unwrap_or(ClusterStatus {
            source: DataSource::Live,
            controller_online: false,
            controller_addr: "\u{2014}".into(),
            controller_version: env!("CARGO_PKG_VERSION").into(),
            agents_total: 0,
            agents_online: 0,
            tunnels_active: 0,
            routes_installed: 0,
            uptime_secs: state.uptime_secs(),
        }),
    }
}

#[tauri::command]
pub fn list_agents(state: State<Backend>) -> Vec<AgentDto> {
    match state.source() {
        DataSource::Demo => demo::agents(),
        DataSource::Live => state.live_agents().unwrap_or_default(),
    }
}

#[tauri::command]
pub fn get_agent(state: State<Backend>, id: String) -> Option<AgentDto> {
    list_agents(state).into_iter().find(|a| a.id == id || a.full_id == id)
}

#[tauri::command]
pub fn list_tunnels(state: State<Backend>) -> Vec<TunnelDto> {
    match state.source() {
        DataSource::Demo => demo::tunnels(),
        DataSource::Live => state.live_tunnels().unwrap_or_default(),
    }
}

#[tauri::command]
pub fn list_routes(state: State<Backend>) -> Vec<RouteDto> {
    match state.source() {
        DataSource::Demo => demo::routes(),
        DataSource::Live => Vec::new(),
    }
}

#[tauri::command]
pub fn list_events(state: State<Backend>) -> Vec<EventDto> {
    match state.source() {
        DataSource::Demo => demo::events(),
        DataSource::Live => {
            #[cfg(feature = "live")]
            {
                return state.live.logs();
            }
            #[cfg(not(feature = "live"))]
            {
                Vec::new()
            }
        }
    }
}

#[tauri::command]
pub fn get_topology(state: State<Backend>) -> Topology {
    let src = state.source();
    match src {
        DataSource::Demo => {
            let (nodes, edges) = demo::topology();
            Topology { source: src, nodes, edges }
        }
        DataSource::Live => {
            let (nodes, edges) = state.live_topology().unwrap_or_else(|| {
                (
                    vec![
                        TopoNode { id: "operator".into(), kind: "operator".into(), label: "Operator".into(), sub: None, status: "online".into(), os: None },
                        TopoNode { id: "controller".into(), kind: "controller".into(), label: "VYUH Controller".into(), sub: Some("no controller".into()), status: "neutral".into(), os: None },
                    ],
                    vec![TopoEdge { id: "e".into(), source: "operator".into(), target: "controller".into(), kind: "tunnel".into(), label: None }],
                )
            });
            Topology { source: src, nodes, edges }
        }
    }
}

#[tauri::command]
pub fn get_diagnostics(state: State<Backend>) -> Vec<DiagnosticCheck> {
    match state.source() {
        DataSource::Demo => demo::diagnostics(),
        DataSource::Live => {
            if state.live_connected() {
                let c = state.live_cluster();
                let agents = state.live_agents().unwrap_or_default();
                let tunnels = state.live_tunnels().unwrap_or_default();
                let online = agents.iter().filter(|a| a.status == "online").count();
                let stale = agents.iter().filter(|a| a.status == "stale").count();
                let offline = agents.iter().filter(|a| a.status == "offline").count();
                let tun_active = tunnels.iter().filter(|t| t.state == "active").count();
                let tun_bad = tunnels.iter().filter(|t| t.state == "degraded" || t.state == "failed").count();

                let mut checks = vec![
                    DiagnosticCheck {
                        id: "ctrl".into(),
                        category: "Controller".into(),
                        name: "mTLS listener".into(),
                        status: "ok".into(),
                        detail: format!("Listening on {}", c.as_ref().map(|c| c.controller_addr.clone()).unwrap_or_default()),
                    },
                    DiagnosticCheck {
                        id: "src".into(),
                        category: "Controller".into(),
                        name: "Data source".into(),
                        status: "ok".into(),
                        detail: "Serving live controller data".into(),
                    },
                ];

                // Agent connectivity.
                checks.push(DiagnosticCheck {
                    id: "agents".into(),
                    category: "Agents".into(),
                    name: "Agent connectivity".into(),
                    status: if offline > 0 { "warn" } else if stale > 0 { "warn" } else if agents.is_empty() { "unknown" } else { "ok" }.into(),
                    detail: if agents.is_empty() {
                        "No agents have registered yet".into()
                    } else {
                        format!("{online} online, {stale} stale, {offline} offline")
                    },
                });

                // Tunnel health.
                checks.push(DiagnosticCheck {
                    id: "tunnels".into(),
                    category: "Tunnels".into(),
                    name: "Tunnel health".into(),
                    status: if tun_bad > 0 { "warn" } else { "ok" }.into(),
                    detail: if tunnels.is_empty() {
                        "No active tunnels".into()
                    } else {
                        format!("{tun_active} active, {tun_bad} degraded/failed of {}", tunnels.len())
                    },
                });

                checks
            } else {
                vec![DiagnosticCheck {
                    id: "no-controller".into(),
                    category: "Controller".into(),
                    name: "Controller attachment".into(),
                    status: "warn".into(),
                    detail: "Live mode selected but no controller is connected. Use Settings → Connect controller.".into(),
                }]
            }
        }
    }
}

/// Samples REAL host metrics from `/proc` and appends to rolling history.
/// This is genuine data about the operator host even in demo mode.
#[tauri::command]
pub fn get_system_stats(state: State<Backend>) -> SystemStats {
    let stats = state.sysmon.sample();
    let t = now_ms();
    let mut h = state.hist.lock().unwrap();
    if stats.available {
        History::push(&mut h.cpu, t, (stats.cpu_pct * 10.0).round() / 10.0);
        History::push(&mut h.mem, t, (stats.mem_pct * 10.0).round() / 10.0);
        History::push(&mut h.net_rx, t, stats.net_rx_bps);
        History::push(&mut h.net_tx, t, stats.net_tx_bps);
    }
    // Aggregate tunnel throughput (demo-derived when not live).
    let (rx, tx) = match state.source() {
        DataSource::Demo => {
            let tun = demo::tunnels();
            let base_tx: f64 = tun.iter().map(|x| x.bytes_tx as f64).sum::<f64>() / 600.0;
            let base_rx: f64 = tun.iter().map(|x| x.bytes_rx as f64).sum::<f64>() / 600.0;
            let wobble = ((t / 500) % 20) as f64 / 20.0;
            (base_rx * (0.85 + wobble * 0.3), base_tx * (0.85 + wobble * 0.3))
        }
        DataSource::Live => {
            #[cfg(feature = "live")]
            {
                state.live.throughput()
            }
            #[cfg(not(feature = "live"))]
            {
                (0.0, 0.0)
            }
        }
    };
    History::push(&mut h.thr_rx, t, rx);
    History::push(&mut h.thr_tx, t, tx);
    stats
}

#[tauri::command]
pub fn get_monitor_series(state: State<Backend>) -> MonitorSeries {
    let h = state.hist.lock().unwrap();
    MonitorSeries {
        source: state.source(),
        cpu: h.cpu.clone(),
        mem: h.mem.clone(),
        net_rx: h.net_rx.clone(),
        net_tx: h.net_tx.clone(),
        throughput_rx: h.thr_rx.clone(),
        throughput_tx: h.thr_tx.clone(),
    }
}

// ---- live controller actions ------------------------------------------------
// These exist in all builds; without the `live` feature they return a clear
// error instead of fabricating success.

/// Status of the live controller connection (connected?, listen addr, agents).
#[derive(serde::Serialize, Clone)]
pub struct LiveStatusDto {
    pub feature: bool, // compiled with the `live` feature?
    pub connected: bool,
    pub listen: String,
    pub agents: u32,
}

#[tauri::command]
pub fn get_live_status(state: State<Backend>) -> LiveStatusDto {
    #[cfg(feature = "live")]
    {
        let s = state.live.status();
        return LiveStatusDto { feature: true, connected: s.connected, listen: s.listen, agents: s.agents };
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = state;
        LiveStatusDto { feature: false, connected: false, listen: String::new(), agents: 0 }
    }
}

#[tauri::command]
pub fn connect_controller(state: State<Backend>, params: serde_json::Value) -> Result<LiveStatusDto, String> {
    #[cfg(feature = "live")]
    {
        let p: crate::live::ConnectParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        state.live.connect(p)?;
        *state.source.lock().unwrap() = DataSource::Live;
        let s = state.live.status();
        Ok(LiveStatusDto { feature: true, connected: s.connected, listen: s.listen, agents: s.agents })
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, params);
        Err("This build was compiled without the `live` feature. Rebuild with `--features live` to connect a controller.".into())
    }
}

#[tauri::command]
pub fn disconnect_controller(state: State<Backend>) -> LiveStatusDto {
    let _ = &state;
    #[cfg(feature = "live")]
    {
        state.live.disconnect();
    }
    LiveStatusDto { feature: cfg!(feature = "live"), connected: false, listen: String::new(), agents: 0 }
}

/// Create a tunnel. kind = "socks5" | "tun". Returns the new tunnel id.
#[tauri::command]
pub fn create_tunnel(
    state: State<Backend>,
    agent_id: String,
    kind: String,
    bind: String,
    cidr: String,
) -> Result<String, String> {
    #[cfg(feature = "live")]
    {
        if state.live_connected() {
            return state.live.open_tunnel(&agent_id, &kind, &bind, &cidr);
        }
        return Err("No controller connected. Connect in Settings first.".into());
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, agent_id, kind, bind, cidr);
        Err("Live controller not available in this build (compile with `--features live`).".into())
    }
}

/// Whether real teardown (close tunnel / terminate agent) is available. True in
/// a `live` build (the controller now exposes close_tunnel/disconnect_agent); in
/// a demo build the data is static, so teardown is reported as unsupported
/// rather than faked.
#[tauri::command]
pub fn tunnel_action_supported() -> bool {
    cfg!(feature = "live")
}

/// Close a tunnel by id. For a TUN tunnel this also drops the device and removes
/// its kernel routes. Needs a live controller connection.
#[tauri::command]
pub fn close_tunnel(state: State<Backend>, tunnel_id: String) -> Result<(), String> {
    #[cfg(feature = "live")]
    {
        if state.live_connected() {
            return state.live.close_tunnel(&tunnel_id);
        }
        return Err("No controller connected. Connect in Settings first.".into());
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, tunnel_id);
        Err("Tunnel teardown requires a live controller build (`--features live`).".into())
    }
}

/// Terminate an agent session: closes its tunnels, then drops its mux handle so
/// the connection ends and it is marked disconnected. Needs a live connection.
#[tauri::command]
pub fn disconnect_agent(state: State<Backend>, agent_id: String) -> Result<(), String> {
    #[cfg(feature = "live")]
    {
        if state.live_connected() {
            return state.live.disconnect_agent(&agent_id);
        }
        return Err("No controller connected. Connect in Settings first.".into());
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, agent_id);
        Err("Agent termination requires a live controller build (`--features live`).".into())
    }
}
