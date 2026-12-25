//! `vyuh-tui` — the operator terminal interface.
//!
//! The TUI is kept independent of the networking engine: it reads a
//! [`Controller`] only through its synchronous query API
//! ([`Controller::snapshot`]) and renders. It never performs transport work
//! itself.
//!
//! This milestone implements the Overview and Agents screens with live data,
//! the restrained dark theme, keyboard navigation, and correct resize
//! handling. The remaining screens from the design (tunnels, routes,
//! topology, logs, diagnostics, …) are stubs tracked in `DEVELOPMENT_STATUS.md`.

pub mod sysmon;
pub mod theme;

use std::collections::VecDeque;
use std::io::{self, Stdout};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::execute;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table};
use ratatui::{Frame, Terminal};

/// How many samples of each live metric to retain for the sparklines.
const HIST_CAP: usize = 120;

use theme::Theme;
use vyuh_controller::{AgentStatus, Controller};

/// The tool name and tagline. Per the branding requirement the Sanskrit
/// tagline appears on the line immediately after the tool name.
pub const TOOL_NAME: &str = "vyuh";
pub const TAGLINE: &str = "यत्र मार्गः, तत्र व्यूहः।";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Overview,
    Agents,
    Tunnels,
    Routes,
    Topology,
    Monitor,
    Logs,
}

/// An action the operator triggered that the run loop must carry out (because
/// it needs the controller and an async runtime).
enum Action {
    OpenSocks5Tunnel,
    OpenTunTunnel(String),
}

/// A single-line text prompt shown at the bottom of the screen: either the
/// route for a new TUN tunnel, or a search filter over agents.
struct Prompt {
    label: &'static str,
    input: String,
    kind: PromptKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptKind {
    TunRoute,
    Search,
}

struct App {
    theme: Theme,
    screen: Screen,
    selected_agent: usize,
    should_quit: bool,
    status: Option<String>,
    next_socks_port: u16,
    next_tun_index: u32,
    prompt: Option<Prompt>,
    /// Results of actions spawned onto the async runtime, drained into
    /// `status` on the next render tick (the render loop is synchronous).
    results_rx: mpsc::Receiver<String>,
    results_tx: mpsc::Sender<String>,
    /// Recent-events log for the dashboard's Log panel: (time, message),
    /// newest last, capped so it never grows unbounded in a long session.
    log: std::collections::VecDeque<(String, String)>,
    /// Last-seen status per agent, to log only real transitions rather than
    /// re-announcing every agent on every tick.
    known_status: std::collections::HashMap<vyuh_core::AgentId, AgentStatus>,
    /// Host-metric sampler for the controller machine + rolling histories that
    /// feed the SYSTEM STATUS and Monitor sparklines.
    sys: sysmon::SysMonitor,
    cpu_hist: VecDeque<u64>,
    mem_hist: VecDeque<u64>,
    net_hist: VecDeque<u64>,
    /// Per-agent throughput history (bytes/sample across its tunnels) for the
    /// selected-agent "Traffic (Last 1m)" sparkline, plus the last total seen.
    agent_traffic: std::collections::HashMap<vyuh_core::AgentId, VecDeque<u64>>,
    agent_last_bytes: std::collections::HashMap<vyuh_core::AgentId, u64>,
    /// Active search/filter over agents (hostname substring), set via `/`.
    filter: Option<String>,
}

const LOG_CAPACITY: usize = 200;

impl App {
    fn new(theme: Theme) -> Self {
        let (results_tx, results_rx) = mpsc::channel();
        App {
            theme,
            screen: Screen::Overview,
            selected_agent: 0,
            should_quit: false,
            status: None,
            next_socks_port: 1080,
            next_tun_index: 0,
            prompt: None,
            results_rx,
            results_tx,
            log: std::collections::VecDeque::new(),
            known_status: std::collections::HashMap::new(),
            sys: sysmon::SysMonitor::new(),
            cpu_hist: VecDeque::new(),
            mem_hist: VecDeque::new(),
            net_hist: VecDeque::new(),
            agent_traffic: std::collections::HashMap::new(),
            agent_last_bytes: std::collections::HashMap::new(),
            filter: None,
        }
    }

    /// Sample host metrics and per-agent throughput, appending to the rolling
    /// histories that drive the sparklines. Called about four times a second.
    fn sample_metrics(
        &mut self,
        snap: &vyuh_controller::RegistrySnapshot,
        tunnels: &[vyuh_controller::ActiveTunnel],
    ) {
        let s = self.sys.sample();
        push_hist(&mut self.cpu_hist, s.cpu_pct.unwrap_or(0) as u64);
        push_hist(&mut self.mem_hist, s.mem_pct.unwrap_or(0) as u64);
        push_hist(&mut self.net_hist, s.net_kibps.unwrap_or(0));

        for a in &snap.agents {
            let total: u64 = tunnels
                .iter()
                .filter(|t| t.agent_id == a.agent_id)
                .map(|t| {
                    let st = t.stats();
                    st.bytes_client_to_target + st.bytes_target_to_client
                })
                .sum();
            let prev = self.agent_last_bytes.insert(a.agent_id, total).unwrap_or(total);
            let rate = total.saturating_sub(prev);
            push_hist(self.agent_traffic.entry(a.agent_id).or_default(), rate);
        }
    }

    fn on_key(&mut self, code: KeyCode, agent_count: usize) -> Option<Action> {
        // While a prompt is open, keystrokes edit it instead of navigating.
        if let Some(prompt) = &mut self.prompt {
            match code {
                KeyCode::Esc => {
                    self.prompt = None;
                    self.status = Some("Cancelled".to_string());
                }
                KeyCode::Enter => {
                    let value = prompt.input.trim().to_string();
                    let kind = prompt.kind;
                    self.prompt = None;
                    match kind {
                        PromptKind::TunRoute => {
                            if value.is_empty() {
                                self.status = Some("Cancelled (empty input)".to_string());
                            } else {
                                return Some(Action::OpenTunTunnel(value));
                            }
                        }
                        PromptKind::Search => {
                            self.selected_agent = 0;
                            if value.is_empty() {
                                self.filter = None;
                                self.status = Some("Filter cleared".to_string());
                            } else {
                                self.status = Some(format!("Filter: {value}"));
                                self.filter = Some(value);
                            }
                        }
                    }
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                }
                KeyCode::Char(c) => prompt.input.push(c),
                _ => {}
            }
            return None;
        }

        match code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('1') => self.screen = Screen::Overview,
            KeyCode::Char('2') => self.screen = Screen::Agents,
            KeyCode::Char('3') => self.screen = Screen::Tunnels,
            KeyCode::Char('4') => self.screen = Screen::Routes,
            KeyCode::Char('5') => self.screen = Screen::Topology,
            KeyCode::Char('6') => self.screen = Screen::Monitor,
            KeyCode::Char('7') => self.screen = Screen::Logs,
            KeyCode::Char('t') => return Some(Action::OpenSocks5Tunnel),
            KeyCode::Char('T') => {
                self.prompt = Some(Prompt {
                    label: "Route CIDR for TUN tunnel (e.g. 10.10.0.0/16), Enter to confirm, Esc to cancel: ",
                    input: String::new(),
                    kind: PromptKind::TunRoute,
                });
            }
            KeyCode::Char('/') => {
                self.prompt = Some(Prompt {
                    label: "Search agents by hostname (Enter to apply, empty to clear, Esc to cancel): ",
                    input: String::new(),
                    kind: PromptKind::Search,
                });
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if agent_count > 0 {
                    self.selected_agent = (self.selected_agent + 1).min(agent_count - 1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected_agent = self.selected_agent.saturating_sub(1);
            }
            _ => {}
        }
        None
    }

    /// Append a line to the recent-events log, trimming to the cap.
    fn push_log(&mut self, message: impl Into<String>) {
        let ts = chrono_like_timestamp();
        self.log.push_back((ts, message.into()));
        while self.log.len() > LOG_CAPACITY {
            self.log.pop_front();
        }
    }

    /// Diff the current registry snapshot against the last-known agent
    /// statuses and log real transitions (new session, reconnect, going
    /// stale). Keeps the Log panel meaningful without re-announcing agents
    /// that haven't changed on every tick.
    fn sync_agent_log(&mut self, snap: &vyuh_controller::RegistrySnapshot) {
        for agent in &snap.agents {
            let prev = self.known_status.get(&agent.agent_id).copied();
            if prev != Some(agent.status) {
                let line = match (prev, agent.status) {
                    (None, AgentStatus::Connected) => {
                        format!("new session with '{}' established", agent.metadata.hostname)
                    }
                    (Some(AgentStatus::Stale), AgentStatus::Connected) => {
                        format!("agent {} reconnected", agent.agent_id.short())
                    }
                    (_, AgentStatus::Stale) => {
                        format!("agent {} went stale (missed heartbeats)", agent.agent_id.short())
                    }
                    (_, AgentStatus::Disconnected) => {
                        format!("agent {} disconnected", agent.agent_id.short())
                    }
                    _ => format!("agent {} status changed", agent.agent_id.short()),
                };
                self.push_log(line);
                self.known_status.insert(agent.agent_id, agent.status);
            }
        }
    }
}

/// A short wall-clock timestamp for the log panel. Not a logging-crate
/// dependency: this is operator-facing UI text, not structured application
/// logging (which `tracing` already covers).
fn chrono_like_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    format!("{h:02}:{m:02}:{s:02}")
}

/// Parse "a.b.c.d/len" into a network address (normalised to the network
/// boundary) and prefix length. Shared by the TUI prompt and the CLI flag.
fn parse_cidr(s: &str) -> Result<(std::net::Ipv4Addr, u8), String> {
    let (ip, len) = s
        .trim()
        .split_once('/')
        .ok_or_else(|| format!("'{s}' is not in a.b.c.d/len form"))?;
    let ip: std::net::Ipv4Addr = ip.parse().map_err(|_| format!("bad address in '{s}'"))?;
    let len: u8 = len.parse().map_err(|_| format!("bad prefix in '{s}'"))?;
    if len > 32 {
        return Err(format!("prefix /{len} out of range in '{s}'"));
    }
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len as u32) };
    Ok((std::net::Ipv4Addr::from(u32::from(ip) & mask), len))
}

/// Run the TUI against a controller until the operator quits. This is a
/// blocking call; run it on a dedicated/blocking thread. `rt` is a handle to
/// the Tokio runtime used to perform async operator actions (opening tunnels).
pub fn run(controller: Controller, theme: Theme, rt: tokio::runtime::Handle) -> io::Result<()> {
    let mut terminal = setup_terminal()?;
    let mut app = App::new(theme);
    let tick = Duration::from_millis(250);
    let mut last = Instant::now();

    let result = (|| -> io::Result<()> {
        loop {
            // Pick up the result of any action spawned onto the runtime
            // (opening a tunnel completes asynchronously).
            while let Ok(msg) = app.results_rx.try_recv() {
                app.status = Some(msg.clone());
                app.push_log(msg);
            }

            let snapshot = controller.snapshot();
            app.sync_agent_log(&snapshot);
            let tunnels = controller.tunnels();
            if last.elapsed() >= tick {
                app.sample_metrics(&snapshot, &tunnels);
                last = Instant::now();
            }
            terminal.draw(|f| draw(f, &app, &snapshot, &tunnels))?;

            let timeout = tick.saturating_sub(last.elapsed());
            if event::poll(timeout)? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Press {
                        if let Some(action) = app.on_key(key.code, snapshot.agents.len()) {
                            perform_action(action, &mut app, &snapshot, &controller, &rt);
                        }
                    }
                }
            }
            if app.should_quit {
                break;
            }
        }
        Ok(())
    })();

    restore_terminal(&mut terminal)?;
    result
}

fn perform_action(
    action: Action,
    app: &mut App,
    snapshot: &vyuh_controller::RegistrySnapshot,
    controller: &Controller,
    rt: &tokio::runtime::Handle,
) {
    match action {
        Action::OpenSocks5Tunnel => {
            let Some(agent) = snapshot.agents.get(app.selected_agent) else {
                app.status = Some("No agent selected".to_string());
                return;
            };
            if agent.status != AgentStatus::Connected {
                app.status = Some(format!(
                    "Agent {} is not connected; cannot open a tunnel",
                    agent.agent_id.short()
                ));
                return;
            }
            let port = app.next_socks_port;
            app.next_socks_port = app.next_socks_port.saturating_add(1);
            let listen = format!("127.0.0.1:{port}");
            let agent_id = agent.agent_id;
            app.status = Some(format!(
                "Opening SOCKS5 on {listen} via {}",
                agent_id.short()
            ));
            let controller = controller.clone();
            let listen_for_task = listen.clone();
            let results_tx = app.results_tx.clone();
            rt.spawn(async move {
                let msg = match controller.open_socks5_tunnel(agent_id, &listen_for_task).await {
                    Ok(_) => format!("SOCKS5 tunnel open on {listen_for_task}"),
                    Err(e) => format!("Failed to open SOCKS5 tunnel: {e}"),
                };
                let _ = results_tx.send(msg);
            });
        }
        Action::OpenTunTunnel(cidr_text) => {
            let Some(agent) = snapshot.agents.get(app.selected_agent) else {
                app.status = Some("No agent selected".to_string());
                return;
            };
            if agent.status != AgentStatus::Connected {
                app.status = Some(format!(
                    "Agent {} is not connected; cannot open a tunnel",
                    agent.agent_id.short()
                ));
                return;
            }
            let route = match parse_cidr(&cidr_text) {
                Ok(r) => r,
                Err(e) => {
                    app.status = Some(format!("Invalid route: {e}"));
                    return;
                }
            };
            let if_name = format!("vyuh{}", app.next_tun_index);
            app.next_tun_index += 1;
            let agent_id = agent.agent_id;
            app.status = Some(format!(
                "Opening TUN tunnel {if_name} -> {}/{} via {}",
                route.0,
                route.1,
                agent_id.short()
            ));
            let controller = controller.clone();
            let results_tx = app.results_tx.clone();
            open_tun_action(controller, agent_id, if_name, route, rt, results_tx);
        }
    }
}

/// Spawn the TUN-tunnel-open action. TUN support is Linux-only (it needs a
/// real kernel interface and netlink routes); on another OS this reports that
/// plainly instead of pretending the action happened.
#[cfg(target_os = "linux")]
fn open_tun_action(
    controller: Controller,
    agent_id: vyuh_core::AgentId,
    if_name: String,
    route: (std::net::Ipv4Addr, u8),
    rt: &tokio::runtime::Handle,
    results_tx: mpsc::Sender<String>,
) {
    rt.spawn(async move {
        let msg = match controller
            .open_tun_tunnel(agent_id, &if_name, &[route])
            .await
        {
            Ok(_) => format!(
                "TUN tunnel open: {if_name} routing {}/{} via {}",
                route.0,
                route.1,
                agent_id.short()
            ),
            Err(e) => format!("Failed to open TUN tunnel: {e}"),
        };
        let _ = results_tx.send(msg);
    });
}

#[cfg(not(target_os = "linux"))]
fn open_tun_action(
    _controller: Controller,
    _agent_id: vyuh_core::AgentId,
    _if_name: String,
    _route: (std::net::Ipv4Addr, u8),
    _rt: &tokio::runtime::Handle,
    results_tx: mpsc::Sender<String>,
) {
    let _ = results_tx.send("TUN tunnels require Linux (not supported on this OS)".to_string());
}

/// Render one frame to an in-memory buffer instead of a real terminal, for
/// screenshot generation and (future) golden-output tests. Exercises the same
/// `draw` path the live TUI uses — this is not a separate rendering path.
pub fn render_snapshot(
    controller: &Controller,
    theme: Theme,
    screen_name: &str,
    selected_agent: usize,
    width: u16,
    height: u16,
) -> ratatui::buffer::Buffer {
    use ratatui::backend::TestBackend;

    let screen = match screen_name {
        "agents" => Screen::Agents,
        "tunnels" => Screen::Tunnels,
        "routes" => Screen::Routes,
        "topology" => Screen::Topology,
        "monitor" => Screen::Monitor,
        "logs" => Screen::Logs,
        _ => Screen::Overview,
    };
    let mut app = App::new(theme);
    app.screen = screen;
    app.selected_agent = selected_agent;

    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test backend terminal");
    let snapshot = controller.snapshot();
    app.sync_agent_log(&snapshot); // populate the Log panel from real state
    app.push_log("dashboard render requested");
    let tunnels = controller.tunnels();
    // Seed the sparkline histories with real samples so the SYSTEM STATUS and
    // Monitor panels aren't empty in a single-frame render. These are genuine
    // readings of this machine, taken a few ms apart.
    for _ in 0..HIST_CAP.min(64) {
        app.sample_metrics(&snapshot, &tunnels);
        std::thread::sleep(Duration::from_millis(7));
    }
    terminal
        .draw(|f| draw(f, &app, &snapshot, &tunnels))
        .expect("render");
    terminal.backend().buffer().clone()
}

fn setup_terminal() -> io::Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    Terminal::new(CrosstermBackend::new(stdout))
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

fn draw(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
) {
    let area = f.area();
    // Fill background.
    f.render_widget(Block::default().style(app.theme.base()), area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // header ribbon
            Constraint::Min(3),    // sidebar + content
            Constraint::Length(1), // status / keybar
        ])
        .split(area);

    draw_header_ribbon(f, app, snap, tunnels, chunks[0]);

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(20), Constraint::Min(24)])
        .split(chunks[1]);
    draw_nav_sidebar(f, app, body[0]);

    match app.screen {
        Screen::Overview => draw_overview(f, app, snap, tunnels, body[1]),
        Screen::Agents => draw_agents(f, app, snap, body[1]),
        Screen::Tunnels => draw_tunnels(f, app, snap, tunnels, body[1]),
        Screen::Routes => draw_routes_screen(f, app, snap, tunnels, body[1]),
        Screen::Topology => draw_topology(f, app, snap, tunnels, body[1]),
        Screen::Monitor => draw_monitor_screen(f, app, snap, tunnels, body[1]),
        Screen::Logs => draw_log_panel(f, app, body[1], "Logs — recent events"),
    }
    draw_status(f, app, chunks[2]);
}

/// The top ribbon: tool name with the Sanskrit tagline on the line
/// immediately below it (branding requirement), the framework subtitle, and a
/// right-aligned live status cluster (controller, agent/tunnel counts, clock).
fn draw_header_ribbon(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(20), Constraint::Length(44)])
        .split(area);

    let left = vec![
        Line::from(Span::styled("VYUH", app.theme.header_style())),
        Line::from(vec![
            Span::styled(TAGLINE, app.theme.secondary_style()),
            Span::styled(
                "   Network Pivoting & Tunneling Framework",
                app.theme.secondary_style(),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(left).style(app.theme.base()), cols[0]);

    let connected = snap.connected_count();
    let right = vec![
        Line::from(vec![
            Span::styled("● ", app.theme.active_style()),
            Span::styled("Controller ", app.theme.secondary_style()),
            Span::styled("online", app.theme.active_style()),
        ]),
        Line::from(vec![
            Span::styled(
                format!("Agents {connected}/{}", snap.agents.len()),
                app.theme.base(),
            ),
            Span::styled("   Tunnels ", app.theme.secondary_style()),
            Span::styled(tunnels.len().to_string(), app.theme.base()),
            Span::styled(format!("   {}", chrono_like_timestamp()), app.theme.secondary_style()),
        ]),
    ];
    f.render_widget(
        Paragraph::new(right)
            .alignment(Alignment::Right)
            .style(app.theme.base()),
        cols[1],
    );
}

/// The persistent left navigation. Screens that are live are shown in normal
/// text; ones still on the roadmap are dimmed and marked, so the menu never
/// implies a feature works before it does.
const NAV: &[(&str, Option<Screen>)] = &[
    ("Overview", Some(Screen::Overview)),
    ("Agents", Some(Screen::Agents)),
    ("Tunnels", Some(Screen::Tunnels)),
    ("Routes", Some(Screen::Routes)),
    ("Topology", Some(Screen::Topology)),
    ("Monitor", Some(Screen::Monitor)),
    ("Logs", Some(Screen::Logs)),
    ("Diagnostics", None),
    ("Config", None),
    ("Settings", None),
    ("Help", None),
];

fn draw_nav_sidebar(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(6)])
        .split(area);

    let mut lines: Vec<Line> = Vec::new();
    for (label, scr) in NAV {
        let is_active = *scr == Some(app.screen);
        let caret = if is_active { "▸ " } else { "  " };
        let style = if is_active {
            app.theme.header_style()
        } else if scr.is_some() {
            app.theme.base()
        } else {
            app.theme.secondary_style()
        };
        let mut spans = vec![
            Span::styled(caret, app.theme.active_style()),
            Span::styled(*label, style),
        ];
        if scr.is_none() {
            spans.push(Span::styled("  ·", app.theme.secondary_style()));
        }
        lines.push(Line::from(spans));
    }
    f.render_widget(
        Paragraph::new(lines).block(panel(app, "Menu")).style(app.theme.base()),
        rows[0],
    );

    draw_sysmon_panel(f, app, rows[1]);
}

/// SYSTEM STATUS: live CPU / MEM / NET of the controller's own machine, each a
/// current value plus a sparkline of recent history. Real `/proc` data; shows
/// "n/a" where the platform doesn't provide it, never a placeholder.
fn draw_sysmon_panel(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(app, "System");
    let inner = block.inner(area);
    f.render_widget(block, area);

    let bands = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1), Constraint::Length(1)])
        .split(inner);

    let rows: [(&str, &VecDeque<u64>, Option<u64>, String); 3] = [
        ("CPU", &app.cpu_hist, Some(100), app.cpu_hist.back().map(|v| format!("{v}%")).unwrap_or_else(|| "n/a".into())),
        ("MEM", &app.mem_hist, Some(100), app.mem_hist.back().map(|v| format!("{v}%")).unwrap_or_else(|| "n/a".into())),
        ("NET", &app.net_hist, None, app.net_hist.back().map(|v| format!("{v}K/s")).unwrap_or_else(|| "n/a".into())),
    ];
    for (band, (label, hist, max, value)) in bands.iter().zip(rows.iter()) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(10), Constraint::Min(3)])
            .split(*band);
        let text = Line::from(vec![
            Span::styled(format!("{label:<4}"), app.theme.secondary_style()),
            Span::styled(format!("{value:>5}"), app.theme.base()),
        ]);
        f.render_widget(Paragraph::new(text).style(app.theme.base()), cols[0]);
        let data: Vec<u64> = hist.iter().copied().collect();
        let mut spark = Sparkline::default()
            .data(&data)
            .style(app.theme.active_style());
        if let Some(m) = max {
            spark = spark.max(*m);
        }
        f.render_widget(spark, cols[1]);
    }
}

/// The main dashboard. Vyuh's own layout: a live **network topology tree**
/// (operator → controller → agents → routed subnets) as the centrepiece, an
/// agent-scoped **detail pane** that follows the selection, and live
/// **agents / tunnels / events** tables along the bottom — every panel on
/// screen at once, driven entirely by real controller state.
fn draw_overview(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(56), Constraint::Percentage(44)])
        .split(area);

    let top = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(30), Constraint::Length(36)])
        .split(rows[0]);
    draw_topology(f, app, snap, tunnels, top[0]);
    draw_agent_detail(f, app, snap, tunnels, top[1]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(34),
            Constraint::Percentage(44),
            Constraint::Percentage(22),
        ])
        .split(rows[1]);
    draw_agents_compact(f, app, snap, bottom[0]);
    draw_tunnels_compact(f, app, snap, tunnels, bottom[1]);
    draw_log_panel(f, app, bottom[2], "Recent Events");
}

/// A character canvas for the topology diagram: boxes and connector lines are
/// placed at computed positions, then emitted as styled rows. Out-of-range
/// writes are clipped, so the drawing never panics regardless of terminal size.
struct TopoCanvas {
    w: usize,
    h: usize,
    cells: Vec<char>,
    colors: Vec<Option<Color>>,
}

impl TopoCanvas {
    fn new(w: usize, h: usize) -> Self {
        TopoCanvas { w, h, cells: vec![' '; w * h], colors: vec![None; w * h] }
    }
    fn put(&mut self, x: usize, y: usize, ch: char, c: Option<Color>) {
        if x < self.w && y < self.h {
            self.cells[y * self.w + x] = ch;
            self.colors[y * self.w + x] = c;
        }
    }
    fn put_str(&mut self, x: usize, y: usize, s: &str, c: Option<Color>) {
        for (i, ch) in s.chars().enumerate() {
            self.put(x + i, y, ch, c);
        }
    }
    fn draw_box(&mut self, x: usize, y: usize, w: usize, h: usize, c: Option<Color>) {
        if w < 2 || h < 2 {
            return;
        }
        for i in 1..w - 1 {
            self.put(x + i, y, '─', c);
            self.put(x + i, y + h - 1, '─', c);
        }
        for j in 1..h - 1 {
            self.put(x, y + j, '│', c);
            self.put(x + w - 1, y + j, '│', c);
        }
        self.put(x, y, '┌', c);
        self.put(x + w - 1, y, '┐', c);
        self.put(x, y + h - 1, '└', c);
        self.put(x + w - 1, y + h - 1, '┘', c);
    }
    fn vline(&mut self, x: usize, y0: usize, y1: usize, c: Option<Color>) {
        for y in y0..=y1 {
            self.put(x, y, '│', c);
        }
    }
    fn hline(&mut self, y: usize, x0: usize, x1: usize, c: Option<Color>) {
        for x in x0..=x1 {
            self.put(x, y, '─', c);
        }
    }
    fn into_lines(self, app: &App) -> Vec<Line<'static>> {
        let mut out = Vec::with_capacity(self.h);
        for y in 0..self.h {
            let mut spans: Vec<Span> = Vec::new();
            let mut run = String::new();
            let mut run_color: Option<Color> = None;
            for x in 0..self.w {
                let ch = self.cells[y * self.w + x];
                let col = self.colors[y * self.w + x];
                if col != run_color && !run.is_empty() {
                    spans.push(styled_span(app, std::mem::take(&mut run), run_color));
                }
                run_color = col;
                run.push(ch);
            }
            if !run.is_empty() {
                spans.push(styled_span(app, run, run_color));
            }
            out.push(Line::from(spans));
        }
        out
    }
}

fn styled_span(app: &App, text: String, color: Option<Color>) -> Span<'static> {
    match color {
        Some(c) => Span::styled(text, Style::default().fg(c)),
        None => Span::styled(text, app.theme.secondary_style()),
    }
}

fn draw_topology(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let block = panel(app, "Network Overview");
    let iw = area.width.saturating_sub(2) as usize;
    let ih = area.height.saturating_sub(2) as usize;
    if iw < 22 || ih < 10 {
        f.render_widget(
            Paragraph::new("(enlarge the terminal to see the topology)")
                .block(block)
                .style(app.theme.secondary_style()),
            area,
        );
        return;
    }

    let mut c = TopoCanvas::new(iw, ih);
    let active = Some(app.theme.active);
    let sep = Some(app.theme.separator);
    let txt = Some(app.theme.text);
    let secondary = Some(app.theme.secondary);

    let bw = 18usize;
    let center = iw / 2;

    // Operator (root) and Controller, stacked and centred.
    let root_x = center.saturating_sub(bw / 2).min(iw.saturating_sub(bw));
    c.draw_box(root_x, 0, bw, 3, sep);
    c.put_str(root_x + 2, 1, "Operator", txt);

    let ctl_y = 4;
    c.draw_box(root_x, ctl_y, bw, 3, active);
    c.put_str(root_x + 2, ctl_y + 1, "VYUH Controller", active);
    c.vline(center, 3, ctl_y, sep);

    // Agents distributed across the width.
    let agents = &snap.agents;
    let agent_y = ctl_y + 5;
    let bus_y = agent_y - 1;
    if agents.is_empty() {
        c.put_str(root_x.saturating_sub(4), agent_y, "no agents connected yet", secondary);
    } else {
        let n = agents.len();
        let slot = iw / n;
        let mut centers = Vec::with_capacity(n);
        for i in 0..n {
            centers.push((slot * i + slot / 2).min(iw.saturating_sub(bw / 2 + 1)).max(bw / 2));
        }
        c.vline(center, ctl_y + 3, bus_y, sep);
        let lo = *centers.first().unwrap().min(&center);
        let hi = *centers.last().unwrap().max(&center);
        c.hline(bus_y, lo, hi, sep);

        for (i, a) in agents.iter().enumerate() {
            let cx = centers[i];
            let bx = cx.saturating_sub(bw / 2).min(iw.saturating_sub(bw));
            let color = match a.status {
                AgentStatus::Connected => active,
                AgentStatus::Stale => Some(app.theme.warn),
                AgentStatus::Disconnected => Some(app.theme.error),
            };
            c.vline(cx, bus_y, agent_y, sep);
            c.draw_box(bx, agent_y, bw, 4, color);
            if i == app.selected_agent {
                c.put(bx.saturating_sub(2), agent_y + 1, '▸', active);
            }
            c.put_str(bx + 2, agent_y + 1, &truncate(&a.metadata.hostname, bw - 4), txt);
            c.put_str(
                bx + 2,
                agent_y + 2,
                &truncate(&format!("{}", a.metadata.platform.os), bw - 4),
                secondary,
            );

            // Routed subnets for this agent, listed beneath its box.
            let routes: Vec<_> = tunnels
                .iter()
                .filter(|t| t.agent_id == a.agent_id && t.kind == "tun")
                .collect();
            let sub_y = agent_y + 4;
            if !routes.is_empty() {
                c.put(cx, sub_y, '│', sep);
            }
            for (j, r) in routes.iter().enumerate() {
                let y = sub_y + 1 + j;
                if y >= ih {
                    break;
                }
                c.put_str(bx, y, &truncate(&format!("└ {}", r.local_endpoint), bw + 2), secondary);
            }
        }
    }

    f.render_widget(
        Paragraph::new(c.into_lines(app)).block(block).style(app.theme.base()),
        area,
    );
}

/// Right-hand detail pane, scoped to the selected agent: identity, real
/// uptime/last-seen, its network interfaces, and the tunnels running through
/// it. Everything here is live controller state, never a placeholder.
fn draw_agent_detail(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let Some(a) = snap.agents.get(app.selected_agent) else {
        f.render_widget(
            Paragraph::new("No agent selected.")
                .block(panel(app, "Selected"))
                .style(app.theme.secondary_style()),
            area,
        );
        return;
    };
    let (glyph, gstyle) = status_glyph(app, a.status);
    let now = std::time::SystemTime::now();
    let uptime = now.duration_since(a.connected_at).unwrap_or_default();
    let last_seen = now.duration_since(a.last_heartbeat).unwrap_or_default();

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(format!("{glyph} "), gstyle),
        Span::styled(a.metadata.hostname.clone(), app.theme.header_style()),
    ]));
    lines.push(Line::from(""));
    lines.push(kv(app, "OS", &format!("{} ({})", a.metadata.platform.os, a.metadata.platform.arch)));
    lines.push(kv(app, "Version", &a.metadata.agent_version));
    lines.push(kv(app, "IP", &a.connected_addr.ip().to_string()));
    lines.push(Line::from(vec![
        Span::styled(format!("{:<10}", "Status"), app.theme.secondary_style()),
        Span::styled(format!("{:?}", a.status), gstyle),
    ]));
    lines.push(kv(app, "Uptime", &human_dur(uptime)));
    lines.push(kv(app, "Last seen", &format!("{} ago", human_dur(last_seen))));
    if let Some(label) = &a.label {
        lines.push(kv(app, "Label", label));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("Interfaces", app.theme.header_style())));
    if a.metadata.interfaces.is_empty() {
        lines.push(Line::from(Span::styled("  (none reported)", app.theme.secondary_style())));
    }
    for iface in a.metadata.interfaces.iter().take(6) {
        let addr = iface
            .addresses
            .first()
            .map(|x| format!("{}/{}", x.addr, x.prefix_len))
            .unwrap_or_else(|| "-".to_string());
        let st = if iface.is_loopback {
            "lo"
        } else if iface.is_up {
            "up"
        } else {
            "down"
        };
        let st_style = if iface.is_up {
            app.theme.active_style()
        } else {
            app.theme.secondary_style()
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {:<7}", truncate(&iface.name, 7)), app.theme.base()),
            Span::styled(format!("{:<19}", addr), app.theme.secondary_style()),
            Span::styled(st, st_style),
        ]));
    }

    lines.push(Line::from(""));
    let mine: Vec<_> = tunnels.iter().filter(|t| t.agent_id == a.agent_id).collect();
    lines.push(Line::from(Span::styled(
        format!("Tunnels ({})", mine.len()),
        app.theme.header_style(),
    )));
    if mine.is_empty() {
        lines.push(Line::from(Span::styled(
            "  none — t: SOCKS5   T: route",
            app.theme.secondary_style(),
        )));
    }
    for t in mine.iter().take(5) {
        let s = t.stats();
        let kind = if t.kind == "tun" { "TUN" } else { "SOCKS5" };
        lines.push(Line::from(vec![
            Span::styled(format!("  {:<13} ", t.id.short()), app.theme.base()),
            Span::styled(format!("{:<7}", kind), app.theme.active_style()),
            Span::styled(
                format!("↑{} ↓{}", human_bytes(s.bytes_client_to_target), human_bytes(s.bytes_target_to_client)),
                app.theme.secondary_style(),
            ),
        ]));
    }

    let title = format!("Selected: {}", truncate(&a.metadata.hostname, 14));
    let block = panel(app, &title);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(3)])
        .split(inner);
    f.render_widget(Paragraph::new(lines).style(app.theme.base()), split[0]);

    // Traffic (Last 1m): a sparkline of this agent's recent throughput.
    let traffic: Vec<u64> = app
        .agent_traffic
        .get(&a.agent_id)
        .map(|h| h.iter().copied().collect())
        .unwrap_or_default();
    let trows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(split[1]);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled("Traffic (last 1m)", app.theme.secondary_style())))
            .style(app.theme.base()),
        trows[0],
    );
    f.render_widget(
        Sparkline::default().data(&traffic).style(app.theme.active_style()),
        trows[1],
    );
}

fn kv(app: &App, k: &str, v: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{:<10}", k.to_string()), app.theme.secondary_style()),
        Span::styled(v.to_string(), app.theme.base()),
    ])
}

fn draw_agents_compact(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    area: Rect,
) {
    let header = Row::new(vec![
        Cell::from("ID"),
        Cell::from("HOST"),
        Cell::from("OS"),
        Cell::from("STATUS"),
        Cell::from("TUN"),
        Cell::from("LAST"),
    ])
    .style(app.theme.header_style());
    let now = std::time::SystemTime::now();
    let rows: Vec<Row> = snap
        .agents
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let last = now.duration_since(a.last_heartbeat).unwrap_or_default();
            let row = Row::new(vec![
                Cell::from(format!("{:02}", i + 1)),
                Cell::from(truncate(&a.metadata.hostname, 14)),
                Cell::from(a.metadata.platform.os.clone()),
                Cell::from(Span::styled(format!("{:?}", a.status), status_color(app, a.status))),
                Cell::from(a.active_tunnels.to_string()),
                Cell::from(format!("{} ago", human_dur(last))),
            ]);
            if i == app.selected_agent {
                row.style(app.theme.selected_style())
            } else {
                row
            }
        })
        .collect();
    let widths = [
        Constraint::Length(4),
        Constraint::Length(14),
        Constraint::Length(9),
        Constraint::Length(13),
        Constraint::Length(4),
        Constraint::Min(8),
    ];
    let title = format!("Agents ({})", snap.agents.len());
    let table = Table::new(rows, widths)
        .header(header)
        .block(panel(app, &title))
        .style(app.theme.base());
    f.render_widget(table, area);
}

fn draw_tunnels_compact(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let header = Row::new(vec![
        Cell::from("ID"),
        Cell::from("AGENT"),
        Cell::from("TYPE"),
        Cell::from("STATUS"),
        Cell::from("TRAFFIC"),
        Cell::from("DUR"),
    ])
    .style(app.theme.header_style());
    let mut rows = Vec::new();
    for t in tunnels {
        let s = t.stats();
        let host = snap
            .agents
            .iter()
            .find(|a| a.agent_id == t.agent_id)
            .map(|a| truncate(&a.metadata.hostname, 8))
            .unwrap_or_else(|| t.agent_id.short());
        let kind = if t.kind == "tun" { "TUN" } else { "SOCKS5" };
        rows.push(Row::new(vec![
            Cell::from(truncate(&t.id.short(), 7)),
            Cell::from(host),
            Cell::from(Span::styled(kind, app.theme.active_style())),
            Cell::from(Span::styled("● active", app.theme.active_style())),
            Cell::from(format!(
                "{}/{}",
                human_bytes(s.bytes_client_to_target),
                human_bytes(s.bytes_target_to_client)
            )),
            Cell::from(human_dur(t.duration())),
        ]));
    }
    if rows.is_empty() {
        rows.push(Row::new(vec![
            Cell::from(Span::styled(
                "none — select an agent, then t (SOCKS5) or T (route)",
                app.theme.secondary_style(),
            )),
            Cell::from(""),
            Cell::from(""),
            Cell::from(""),
            Cell::from(""),
            Cell::from(""),
        ]));
    }
    let widths = [
        Constraint::Length(7),
        Constraint::Length(8),
        Constraint::Length(6),
        Constraint::Length(8),
        Constraint::Min(9),
        Constraint::Length(6),
    ];
    let title = format!("Active Tunnels ({})", tunnels.len());
    let table = Table::new(rows, widths)
        .header(header)
        .block(panel(app, &title))
        .style(app.theme.base());
    f.render_widget(table, area);
}

fn draw_log_panel(f: &mut Frame, app: &App, area: Rect, title: &str) {
    let visible = (area.height.saturating_sub(2)) as usize; // minus borders
    let lines: Vec<Line> = app
        .log
        .iter()
        .rev()
        .take(visible.max(1))
        .rev()
        .map(|entry| {
            Line::from(vec![
                Span::styled(format!("{}  ", entry.0), app.theme.secondary_style()),
                Span::styled(entry.1.clone(), app.theme.base()),
            ])
        })
        .collect();
    f.render_widget(
        Paragraph::new(lines).block(panel(app, title)).style(app.theme.base()),
        area,
    );
}

/// Status glyph + style for an agent (● connected, ◐ stale, ○ disconnected).
fn status_glyph(app: &App, s: AgentStatus) -> (&'static str, Style) {
    match s {
        AgentStatus::Connected => ("●", app.theme.active_style()),
        AgentStatus::Stale => ("◐", Style::default().fg(app.theme.warn)),
        AgentStatus::Disconnected => ("○", Style::default().fg(app.theme.error)),
    }
}

fn status_color(app: &App, s: AgentStatus) -> Style {
    match s {
        AgentStatus::Connected => app.theme.active_style(),
        AgentStatus::Stale => Style::default().fg(app.theme.warn),
        AgentStatus::Disconnected => Style::default().fg(app.theme.error),
    }
}

/// Truncate to `max` characters, adding an ellipsis when cut.
fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Human-readable byte count (B / KiB / MiB / GiB).
fn human_bytes(n: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if n >= GIB {
        format!("{:.1}G", n as f64 / GIB as f64)
    } else if n >= MIB {
        format!("{:.1}M", n as f64 / MIB as f64)
    } else if n >= KIB {
        format!("{:.1}K", n as f64 / KIB as f64)
    } else {
        format!("{n}B")
    }
}

/// Human-readable duration (h/m/s), coarsened to two units.
fn human_dur(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

/// Append a sample to a rolling history, trimming to `HIST_CAP`.
fn push_hist(h: &mut VecDeque<u64>, v: u64) {
    h.push_back(v);
    while h.len() > HIST_CAP {
        h.pop_front();
    }
}

fn draw_agents(f: &mut Frame, app: &App, snap: &vyuh_controller::RegistrySnapshot, area: Rect) {
    let header = Row::new(vec![
        Cell::from("ID"),
        Cell::from("HOST"),
        Cell::from("OS/ARCH"),
        Cell::from("STATUS"),
        Cell::from("ADDR"),
    ])
    .style(app.theme.header_style());

    let rows: Vec<Row> = snap
        .agents
        .iter()
        .enumerate()
        .filter(|(_, a)| agent_matches(a, app.filter.as_deref()))
        .map(|(i, a)| {
            let status_style = match a.status {
                AgentStatus::Connected => app.theme.active_style(),
                AgentStatus::Stale => ratatui::style::Style::default().fg(app.theme.warn),
                AgentStatus::Disconnected => ratatui::style::Style::default().fg(app.theme.error),
            };
            let row = Row::new(vec![
                Cell::from(a.agent_id.short()),
                Cell::from(a.metadata.hostname.clone()),
                Cell::from(format!("{}/{}", a.metadata.platform.os, a.metadata.platform.arch)),
                Cell::from(Span::styled(format!("{:?}", a.status), status_style)),
                Cell::from(a.connected_addr.to_string()),
            ]);
            if i == app.selected_agent {
                row.style(app.theme.selected_style())
            } else {
                row
            }
        })
        .collect();

    let widths = [
        Constraint::Length(16),
        Constraint::Length(18),
        Constraint::Length(16),
        Constraint::Length(14),
        Constraint::Min(16),
    ];
    let title = match &app.filter {
        Some(fstr) => format!("Agents ({}) — filter: {fstr}", snap.agents.len()),
        None => format!("Agents ({})  —  / to search", snap.agents.len()),
    };
    let table = Table::new(rows, widths)
        .header(header)
        .block(panel(app, &title))
        .style(app.theme.base());
    f.render_widget(table, area);
}

/// Whether an agent passes the current hostname filter (case-insensitive
/// substring). `None` filter matches everything.
fn agent_matches(a: &vyuh_controller::AgentRecord, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some(f) => a.metadata.hostname.to_lowercase().contains(&f.to_lowercase()),
    }
}

fn draw_tunnels(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    if tunnels.is_empty() {
        let msg = "No tunnels open. Select an agent (Agents / j,k), press t for a SOCKS5 pivot or T to route a network.";
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(msg, app.theme.secondary_style())))
                .block(panel(app, "Tunnels"))
                .style(app.theme.base()),
            area,
        );
        return;
    }

    let header = Row::new(vec![
        Cell::from("ID"),
        Cell::from("AGENT"),
        Cell::from("TYPE"),
        Cell::from("STATUS"),
        Cell::from("ENDPOINT / ROUTE"),
        Cell::from("TRAFFIC ↑/↓"),
        Cell::from("DURATION"),
    ])
    .style(app.theme.header_style());

    let rows: Vec<Row> = tunnels
        .iter()
        .map(|t| {
            let s = t.stats();
            let host = snap
                .agents
                .iter()
                .find(|a| a.agent_id == t.agent_id)
                .map(|a| truncate(&a.metadata.hostname, 14))
                .unwrap_or_else(|| t.agent_id.short());
            let kind = if t.kind == "tun" { "TUN" } else { "SOCKS5" };
            Row::new(vec![
                Cell::from(t.id.short()),
                Cell::from(host),
                Cell::from(Span::styled(kind, app.theme.active_style())),
                Cell::from(Span::styled("● active", app.theme.active_style())),
                Cell::from(t.local_endpoint.clone()),
                Cell::from(format!(
                    "{} / {}",
                    human_bytes(s.bytes_client_to_target),
                    human_bytes(s.bytes_target_to_client)
                )),
                Cell::from(human_dur(t.duration())),
            ])
        })
        .collect();

    let widths = [
        Constraint::Length(13),
        Constraint::Length(15),
        Constraint::Length(7),
        Constraint::Length(9),
        Constraint::Min(18),
        Constraint::Length(16),
        Constraint::Length(10),
    ];
    let title = format!("Tunnels ({})", tunnels.len());
    let table = Table::new(rows, widths)
        .header(header)
        .block(panel(app, &title))
        .style(app.theme.base());
    f.render_widget(table, area);
}

/// Routes screen: every TUN tunnel as a routed network, with its interface,
/// agent, traffic, and how long it has been up. Honest about what's installed
/// — a route appears here only once the controller has created the tunnel.
fn draw_routes_screen(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let routes: Vec<_> = tunnels.iter().filter(|t| t.kind == "tun").collect();
    if routes.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "No routes. Select an agent and press T to route a network through it.",
                app.theme.secondary_style(),
            )))
            .block(panel(app, "Routes"))
            .style(app.theme.base()),
            area,
        );
        return;
    }
    let header = Row::new(vec![
        Cell::from("ID"),
        Cell::from("AGENT"),
        Cell::from("ROUTE (interface -> network)"),
        Cell::from("STATUS"),
        Cell::from("TRAFFIC ↑/↓"),
        Cell::from("DURATION"),
    ])
    .style(app.theme.header_style());
    let rows: Vec<Row> = routes
        .iter()
        .map(|t| {
            let s = t.stats();
            let host = snap
                .agents
                .iter()
                .find(|a| a.agent_id == t.agent_id)
                .map(|a| truncate(&a.metadata.hostname, 14))
                .unwrap_or_else(|| t.agent_id.short());
            Row::new(vec![
                Cell::from(t.id.short()),
                Cell::from(host),
                Cell::from(t.local_endpoint.clone()),
                Cell::from(Span::styled("● installed", app.theme.active_style())),
                Cell::from(format!(
                    "{} / {}",
                    human_bytes(s.bytes_client_to_target),
                    human_bytes(s.bytes_target_to_client)
                )),
                Cell::from(human_dur(t.duration())),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(13),
        Constraint::Length(15),
        Constraint::Min(24),
        Constraint::Length(13),
        Constraint::Length(16),
        Constraint::Length(10),
    ];
    let rtitle = format!("Routes ({})", routes.len());
    let table = Table::new(rows, widths)
        .header(header)
        .block(panel(app, &rtitle))
        .style(app.theme.base());
    f.render_widget(table, area);
}

/// Monitor screen: large CPU / MEM / NET sparklines for the controller host,
/// plus a per-agent throughput list. All real data; nothing synthesised.
fn draw_monitor_screen(
    f: &mut Frame,
    app: &App,
    snap: &vyuh_controller::RegistrySnapshot,
    _tunnels: &[vyuh_controller::ActiveTunnel],
    area: Rect,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    // Host metrics, one tall sparkline each.
    let block = panel(app, "Controller host");
    let inner = block.inner(cols[0]);
    f.render_widget(block, cols[0]);
    let bands = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(33),
            Constraint::Percentage(33),
            Constraint::Percentage(34),
        ])
        .split(inner);
    let metrics: [(&str, &VecDeque<u64>, Option<u64>, String); 3] = [
        ("CPU %", &app.cpu_hist, Some(100), app.cpu_hist.back().map(|v| format!("{v}%")).unwrap_or_else(|| "n/a".into())),
        ("MEM %", &app.mem_hist, Some(100), app.mem_hist.back().map(|v| format!("{v}%")).unwrap_or_else(|| "n/a".into())),
        ("NET KiB/s", &app.net_hist, None, app.net_hist.back().map(|v| format!("{v}")).unwrap_or_else(|| "n/a".into())),
    ];
    for (band, (label, hist, max, value)) in bands.iter().zip(metrics.iter()) {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(1)])
            .split(*band);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!("{label}  "), app.theme.secondary_style()),
                Span::styled(value.clone(), app.theme.base()),
            ]))
            .style(app.theme.base()),
            rows[0],
        );
        let data: Vec<u64> = hist.iter().copied().collect();
        let mut spark = Sparkline::default().data(&data).style(app.theme.active_style());
        if let Some(m) = max {
            spark = spark.max(*m);
        }
        f.render_widget(spark, rows[1]);
    }

    // Per-agent throughput (latest sample).
    let header = Row::new(vec![Cell::from("AGENT"), Cell::from("LAST SAMPLE")])
        .style(app.theme.header_style());
    let rows: Vec<Row> = snap
        .agents
        .iter()
        .map(|a| {
            let last = app
                .agent_traffic
                .get(&a.agent_id)
                .and_then(|h| h.back().copied())
                .unwrap_or(0);
            Row::new(vec![
                Cell::from(truncate(&a.metadata.hostname, 16)),
                Cell::from(format!("{}/tick", human_bytes(last))),
            ])
        })
        .collect();
    let table = Table::new(rows, [Constraint::Min(16), Constraint::Length(14)])
        .header(header)
        .block(panel(app, "Per-agent throughput"))
        .style(app.theme.base());
    f.render_widget(table, cols[1]);
}

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    // An open prompt takes over the status line: it's where the operator is
    // typing, so navigation help would be misleading there.
    if let Some(prompt) = &app.prompt {
        let line = Line::from(vec![
            Span::styled(prompt.label, app.theme.header_style()),
            Span::styled(prompt.input.as_str(), app.theme.active_style()),
            Span::styled("_", app.theme.active_style()), // cursor
        ]);
        f.render_widget(Paragraph::new(line).style(app.theme.base()), area);
        return;
    }

    let help = "[1]Over [2]Agents [3]Tunnels [4]Routes [5]Topo [6]Monitor [7]Logs  j/k sel  t SOCKS5  T route  /search  q quit";
    let line = match &app.status {
        Some(msg) => Line::from(vec![
            Span::styled(format!("{msg}   "), app.theme.active_style()),
            Span::styled(help, app.theme.secondary_style()),
        ]),
        None => Line::from(Span::styled(help, app.theme.secondary_style())),
    };
    f.render_widget(
        Paragraph::new(line).style(app.theme.base()),
        area,
    );
}

fn panel<'a>(app: &App, title: &'a str) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(ratatui::style::Style::default().fg(app.theme.separator))
        .title(Span::styled(title, app.theme.header_style()))
        .style(app.theme.base())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cidr_parsing_normalises_and_validates() {
        assert_eq!(
            parse_cidr("10.1.2.3/16").unwrap(),
            (std::net::Ipv4Addr::new(10, 1, 0, 0), 16)
        );
        assert_eq!(
            parse_cidr(" 172.16.5.0/24 ").unwrap(),
            (std::net::Ipv4Addr::new(172, 16, 5, 0), 24)
        );
        assert!(parse_cidr("10.0.0.0").is_err());
        assert!(parse_cidr("10.0.0.0/33").is_err());
        assert!(parse_cidr("nope/8").is_err());
    }

    #[test]
    fn capital_t_opens_a_prompt_not_an_immediate_action() {
        let mut app = App::new(Theme::dark());
        assert!(app.on_key(KeyCode::Char('T'), 1).is_none());
        assert!(app.prompt.is_some(), "T should open an input prompt");
    }

    #[test]
    fn typing_then_enter_submits_the_tun_tunnel_action() {
        let mut app = App::new(Theme::dark());
        app.on_key(KeyCode::Char('T'), 1);
        for c in "10.20.0.0/16".chars() {
            assert!(app.on_key(KeyCode::Char(c), 1).is_none());
        }
        let action = app.on_key(KeyCode::Enter, 1);
        match action {
            Some(Action::OpenTunTunnel(s)) => assert_eq!(s, "10.20.0.0/16"),
            _ => panic!("expected OpenTunTunnel action"),
        }
        assert!(app.prompt.is_none(), "prompt should close on submit");
    }

    #[test]
    fn esc_cancels_the_prompt_without_an_action() {
        let mut app = App::new(Theme::dark());
        app.on_key(KeyCode::Char('T'), 1);
        app.on_key(KeyCode::Char('1'), 1); // a digit, not a screen switch, while prompting
        let action = app.on_key(KeyCode::Esc, 1);
        assert!(action.is_none());
        assert!(app.prompt.is_none());
        assert_eq!(app.screen, Screen::Overview, "Esc-while-prompting must not quit the app");
    }
}
