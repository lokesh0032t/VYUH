//! Tauri command surface + backend state.
//!
//! Commands map 1:1 to what a live `vyuh_controller::Controller` provides. There
//! is no demonstration data: when no controller is connected, reads return empty
//! / "not connected" state rather than fabricating anything.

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
    sysmon: SysMon,
    hist: Mutex<History>,
    #[cfg(feature = "live")]
    live: crate::live::LiveState,
    /// Standalone SOCKS5 / HTTP proxies started from the GUI (live builds only).
    #[cfg(feature = "live")]
    proxy: Option<crate::tooling::ProxyManager>,
}

impl Backend {
    pub fn new() -> Self {
        #[cfg(feature = "live")]
        let live = {
            let ls = crate::live::LiveState::new();
            // Prefer an explicit environment-provided controller; otherwise
            // auto-start an embedded one with a dev PKI in ~/.vyuh so the GUI
            // works without running `vyuh controller` separately. Opt out with
            // VYUH_NO_AUTOSTART=1.
            let _connected = ls.try_env_connect()
                || (std::env::var("VYUH_NO_AUTOSTART").map(|v| v.is_empty() || v == "0").unwrap_or(true)
                    && ls.auto_start());
            ls
        };
        #[cfg(feature = "live")]
        let proxy = crate::tooling::ProxyManager::new()
            .map_err(|e| tracing::warn!(error = %e, "proxy runtime unavailable"))
            .ok();
        Backend {
            started: SystemTime::now(),
            sysmon: SysMon::new(),
            hist: Mutex::new(History::new()),
            #[cfg(feature = "live")]
            live,
            #[cfg(feature = "live")]
            proxy,
        }
    }

    /// Stop any running proxies and disconnect the controller. Called on app
    /// exit so the auto-started controller and proxies shut down cleanly.
    #[cfg(feature = "live")]
    pub fn shutdown(&self) {
        if let Some(p) = &self.proxy {
            p.stop_socks5();
            p.stop_http();
        }
        self.live.disconnect();
    }

    #[cfg(feature = "live")]
    fn proxy_manager(&self) -> Result<&crate::tooling::ProxyManager, String> {
        self.proxy.as_ref().ok_or_else(|| "proxy runtime is unavailable".to_string())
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
    fn live_routes(&self) -> Option<Vec<RouteDto>> {
        self.live.routes()
    }
    #[cfg(not(feature = "live"))]
    fn live_routes(&self) -> Option<Vec<RouteDto>> {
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
    #[cfg(feature = "live")]
    fn live_events(&self) -> Vec<EventDto> {
        self.live.logs()
    }
    #[cfg(not(feature = "live"))]
    fn live_events(&self) -> Vec<EventDto> {
        Vec::new()
    }

    fn uptime_secs(&self) -> u64 {
        SystemTime::now().duration_since(self.started).map(|d| d.as_secs()).unwrap_or(0)
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

// ---- commands -------------------------------------------------------------

#[tauri::command]
pub fn get_cluster_status(state: State<Backend>) -> ClusterStatus {
    state.live_cluster().unwrap_or(ClusterStatus {
        controller_online: false,
        controller_addr: "\u{2014}".into(),
        controller_version: env!("CARGO_PKG_VERSION").into(),
        agents_total: 0,
        agents_online: 0,
        tunnels_active: 0,
        routes_installed: 0,
        uptime_secs: state.uptime_secs(),
    })
}

#[tauri::command]
pub fn list_agents(state: State<Backend>) -> Vec<AgentDto> {
    state.live_agents().unwrap_or_default()
}

#[tauri::command]
pub fn get_agent(state: State<Backend>, id: String) -> Option<AgentDto> {
    list_agents(state).into_iter().find(|a| a.id == id || a.full_id == id)
}

#[tauri::command]
pub fn list_tunnels(state: State<Backend>) -> Vec<TunnelDto> {
    state.live_tunnels().unwrap_or_default()
}

#[tauri::command]
pub fn list_routes(state: State<Backend>) -> Vec<RouteDto> {
    // Real kernel routes the controller installed for open routed TUN tunnels
    // (empty when none is open). Never fabricated.
    state.live_routes().unwrap_or_default()
}

#[tauri::command]
pub fn list_events(state: State<Backend>) -> Vec<EventDto> {
    state.live_events()
}

#[tauri::command]
pub fn get_topology(state: State<Backend>) -> Topology {
    let (nodes, edges) = state.live_topology().unwrap_or_else(|| {
        (
            vec![TopoNode {
                id: "controller".into(),
                kind: "controller".into(),
                label: "VYUH Controller".into(),
                sub: Some("not connected".into()),
                status: "neutral".into(),
                os: None,
            }],
            vec![],
        )
    });
    Topology { nodes, edges }
}

#[tauri::command]
pub fn get_diagnostics(state: State<Backend>) -> Vec<DiagnosticCheck> {
    if !state.live_connected() {
        return vec![DiagnosticCheck {
            id: "no-controller".into(),
            category: "Controller".into(),
            name: "Controller attachment".into(),
            status: "warn".into(),
            detail: "No controller is connected. Use Settings → Connect controller.".into(),
        }];
    }
    let c = state.live_cluster();
    let agents = state.live_agents().unwrap_or_default();
    let tunnels = state.live_tunnels().unwrap_or_default();
    let online = agents.iter().filter(|a| a.status == "online").count();
    let stale = agents.iter().filter(|a| a.status == "stale").count();
    let offline = agents.iter().filter(|a| a.status == "offline").count();
    let tun_active = tunnels.iter().filter(|t| t.state == "active").count();
    let tun_bad = tunnels.iter().filter(|t| t.state == "degraded" || t.state == "failed").count();

    let mut checks = vec![DiagnosticCheck {
        id: "ctrl".into(),
        category: "Controller".into(),
        name: "mTLS listener".into(),
        status: "ok".into(),
        detail: format!("Listening on {}", c.as_ref().map(|c| c.controller_addr.clone()).unwrap_or_default()),
    }];

    checks.push(DiagnosticCheck {
        id: "agents".into(),
        category: "Agents".into(),
        name: "Agent connectivity".into(),
        status: if offline > 0 || stale > 0 { "warn" } else if agents.is_empty() { "unknown" } else { "ok" }.into(),
        detail: if agents.is_empty() {
            "No agents have registered yet".into()
        } else {
            format!("{online} online, {stale} stale, {offline} offline")
        },
    });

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
}

/// Samples REAL host metrics from `/proc` and appends to rolling history.
/// Genuine data about the operator host, regardless of controller state.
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
    // Aggregate tunnel throughput from the live controller's real byte
    // counters (0 when no controller is connected).
    #[cfg(feature = "live")]
    let (rx, tx) = state.live.throughput();
    #[cfg(not(feature = "live"))]
    let (rx, tx) = (0.0, 0.0);
    History::push(&mut h.thr_rx, t, rx);
    History::push(&mut h.thr_tx, t, tx);
    stats
}

#[tauri::command]
pub fn get_monitor_series(state: State<Backend>) -> MonitorSeries {
    let h = state.hist.lock().unwrap();
    MonitorSeries {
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

// ---- operator tooling: PKI / agent config / proxies / listeners / chains ----
// All require the `live` build (they pull in the transport / proxy crates). In a
// demo build they return a clear error rather than fabricating success, matching
// the honest-status rule the rest of the backend follows.

/// Generate a development PKI (CA + controller cert + N client certs) on disk.
#[tauri::command]
pub fn generate_pki(state: State<Backend>, params: serde_json::Value) -> Result<GeneratePkiResult, String> {
    #[cfg(feature = "live")]
    {
        let _ = &state;
        let p: crate::tooling::GeneratePkiParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        crate::tooling::generate_pki(&p.output_dir, &p.common_name, p.validity_days, p.client_count)
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, params);
        Err("PKI generation requires the live build (`--features live`).".into())
    }
}

/// Issue a fresh agent identity from a CA and write a self-contained agent
/// bundle TOML (inline certs; no separate files to transfer).
#[tauri::command]
pub fn generate_agent_config(state: State<Backend>, params: serde_json::Value) -> Result<GenerateAgentResult, String> {
    #[cfg(feature = "live")]
    {
        let _ = &state;
        let p: crate::tooling::GenerateAgentParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        crate::tooling::generate_agent_config(&p.ca_cert, &p.ca_key, &p.server_addr, &p.server_name, &p.output_path)
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, params);
        Err("Agent config generation requires the live build (`--features live`).".into())
    }
}

/// Compile a standalone agent executable with certs + controller address baked
/// in (single file, no config to transfer). Needs a Rust toolchain + the Vyuh
/// source tree on this machine. Runs off the main thread: a build takes minutes
/// and would otherwise freeze the window.
#[tauri::command(async)]
pub fn build_agent_binary(state: State<Backend>, params: serde_json::Value) -> Result<BuildAgentResult, String> {
    #[cfg(feature = "live")]
    {
        let _ = &state;
        let p: crate::tooling::BuildAgentParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        crate::tooling::build_agent_binary(&p)
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, params);
        Err("Building a standalone agent requires the live build (`--features live`).".into())
    }
}

/// The Vyuh source folder a standalone build would use, so the GUI can show it.
#[tauri::command(async)]
pub fn find_agent_source() -> Result<String, String> {
    #[cfg(feature = "live")]
    {
        use crate::agent_source::{find_src_root, SearchEnv};
        find_src_root("", &SearchEnv::from_process()).map(|p| p.to_string_lossy().into_owned())
    }
    #[cfg(not(feature = "live"))]
    {
        Err("Building a standalone agent requires the live build (`--features live`).".into())
    }
}

/// Start the standalone SOCKS5 proxy (local egress). Replaces any running one.
#[tauri::command]
pub fn start_socks5(state: State<Backend>, params: serde_json::Value) -> Result<ProxyStatus, String> {
    #[cfg(feature = "live")]
    {
        let p: crate::tooling::ProxyParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        state.proxy_manager()?.start_socks5(&p)
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, params);
        Err("The SOCKS5 proxy requires the live build (`--features live`).".into())
    }
}

/// Stop the standalone SOCKS5 proxy. Returns the final stats.
#[tauri::command]
pub fn stop_socks5(state: State<Backend>) -> Result<ProxyStatus, String> {
    #[cfg(feature = "live")]
    {
        Ok(state.proxy_manager()?.stop_socks5())
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = state;
        Err("The SOCKS5 proxy requires the live build (`--features live`).".into())
    }
}

/// Start the standalone HTTP CONNECT proxy (local egress). Replaces any running one.
#[tauri::command]
pub fn start_http_proxy(state: State<Backend>, params: serde_json::Value) -> Result<ProxyStatus, String> {
    #[cfg(feature = "live")]
    {
        let p: crate::tooling::ProxyParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        state.proxy_manager()?.start_http(&p)
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, params);
        Err("The HTTP proxy requires the live build (`--features live`).".into())
    }
}

/// Stop the standalone HTTP CONNECT proxy. Returns the final stats.
#[tauri::command]
pub fn stop_http_proxy(state: State<Backend>) -> Result<ProxyStatus, String> {
    #[cfg(feature = "live")]
    {
        Ok(state.proxy_manager()?.stop_http())
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = state;
        Err("The HTTP proxy requires the live build (`--features live`).".into())
    }
}

/// Current SOCKS5 proxy status (running + live stats, or stopped). The GUI
/// polls this so a proxy that is still running is shown as Running after the
/// operator navigates away from the page and back.
#[tauri::command]
pub fn get_socks5_status(state: State<Backend>) -> ProxyStatus {
    #[cfg(feature = "live")]
    {
        if let Ok(p) = state.proxy_manager() {
            return p.socks5_status();
        }
    }
    let _ = &state;
    ProxyStatus { running: false, listen: String::new(), connections: 0, bytes_in: 0, bytes_out: 0 }
}

/// Current HTTP CONNECT proxy status (running + live stats, or stopped).
#[tauri::command]
pub fn get_http_proxy_status(state: State<Backend>) -> ProxyStatus {
    #[cfg(feature = "live")]
    {
        if let Ok(p) = state.proxy_manager() {
            return p.http_status();
        }
    }
    let _ = &state;
    ProxyStatus { running: false, listen: String::new(), connections: 0, bytes_in: 0, bytes_out: 0 }
}

/// Open a reverse (agent-bound) listener on the selected agent.
#[tauri::command]
pub fn create_reverse_listener(
    state: State<Backend>,
    node_id: String,
    remote_bind: String,
    forward_to: String,
) -> Result<ReverseListener, String> {
    #[cfg(feature = "live")]
    {
        if state.live_connected() {
            return state.live.open_reverse_listener(&node_id, &remote_bind, &forward_to);
        }
        return Err("No controller connected. Connect in Settings first.".into());
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, node_id, remote_bind, forward_to);
        Err("Reverse listeners require the live build (`--features live`).".into())
    }
}

/// Close a reverse listener by id.
#[tauri::command]
pub fn close_reverse_listener(state: State<Backend>, id: String) -> Result<(), String> {
    #[cfg(feature = "live")]
    {
        if state.live_connected() {
            return state.live.close_reverse_listener(&id);
        }
        return Err("No controller connected.".into());
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, id);
        Err("Reverse listeners require the live build (`--features live`).".into())
    }
}

/// Directory for operator-facing output files (log exports). `~/.vyuh` on
/// unix, `%USERPROFILE%\.vyuh` on Windows, falling back to the temp dir.
fn data_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME")
        .ok()
        .or_else(|| std::env::var("USERPROFILE").ok())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join(".vyuh")
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Export the given log rows to a file and return its absolute path. `rows` is
/// the frontend's current (filtered) view, so the export matches what the
/// operator sees. `format` is "json" (default) or "csv". Available in every
/// build — it writes only what the UI passes in, fabricating nothing.
#[tauri::command]
pub fn export_logs(rows: Vec<serde_json::Value>, format: Option<String>) -> Result<String, String> {
    let fmt = format.unwrap_or_else(|| "json".to_string());
    let dir = data_dir().join("exports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let ts = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();

    let (file_name, body) = if fmt.eq_ignore_ascii_case("csv") {
        let mut out = String::from("timestamp_ms,severity,component,message,agent_id,tunnel_id\n");
        for r in &rows {
            let get = |k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let at = r.get("at_ms").and_then(|v| v.as_u64()).map(|n| n.to_string()).unwrap_or_default();
            out.push_str(&format!(
                "{},{},{},{},{},{}\n",
                csv_cell(&at),
                csv_cell(&get("severity")),
                csv_cell(&get("component")),
                csv_cell(&get("message")),
                csv_cell(&get("agent_id")),
                csv_cell(&get("tunnel_id")),
            ));
        }
        (format!("vyuh-logs-{ts}.csv"), out)
    } else {
        let json = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
        (format!("vyuh-logs-{ts}.json"), json)
    };

    let path = dir.join(file_name);
    std::fs::write(&path, body).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Connection defaults for the "Connect controller" card: the address and PKI
/// paths that match the embedded controller this app auto-starts, so following
/// the defaults actually works (the dev PKI's certificate is valid for
/// `localhost`/`127.0.0.1`, not `0.0.0.0`). In a non-live build it returns the
/// same conventional values without touching disk.
#[derive(serde::Serialize, Clone)]
pub struct ConnectDefaults {
    pub listen: String,
    pub ca_cert: String,
    pub cert: String,
    pub key: String,
}

#[tauri::command]
pub fn get_connect_defaults() -> ConnectDefaults {
    let listen = std::env::var("VYUH_CONTROLLER_LISTEN")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "127.0.0.1:11601".to_string());
    #[cfg(feature = "live")]
    {
        let dir = crate::tooling::default_pki_dir();
        return ConnectDefaults {
            listen,
            ca_cert: dir.join("ca.pem").to_string_lossy().into_owned(),
            cert: dir.join("controller.pem").to_string_lossy().into_owned(),
            key: dir.join("controller.key").to_string_lossy().into_owned(),
        };
    }
    #[cfg(not(feature = "live"))]
    {
        let base = data_dir();
        ConnectDefaults {
            listen,
            ca_cert: base.join("ca.pem").to_string_lossy().into_owned(),
            cert: base.join("controller.pem").to_string_lossy().into_owned(),
            key: base.join("controller.key").to_string_lossy().into_owned(),
        }
    }
}

/// Create an agent-to-agent chain (double pivot) through the upstream agent.
#[tauri::command]
pub fn create_agent_chain(
    state: State<Backend>,
    upstream_id: String,
    downstream_id: String,
) -> Result<AgentChainLink, String> {
    #[cfg(feature = "live")]
    {
        if state.live_connected() {
            return state.live.open_agent_chain(&upstream_id, &downstream_id);
        }
        return Err("No controller connected. Connect in Settings first.".into());
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = (state, upstream_id, downstream_id);
        Err("Agent chaining requires the live build (`--features live`).".into())
    }
}
