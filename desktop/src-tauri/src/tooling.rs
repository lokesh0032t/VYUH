//! Admin tooling backing the new GUI pages (compiled only with `--features live`).
//!
//! These wire the "operator tooling" screens — Generate PKI, Generate agent
//! config, SOCKS5 proxy, HTTP proxy — to the real Vyuh crate libraries:
//!   - `vyuh_transport::generate_dev_pki` / `issue_agent_cert`
//!   - `vyuh_socks5::Socks5Server`   (local-egress SOCKS5)
//!   - `vyuh_http_proxy::HttpProxyServer` (local-egress HTTP CONNECT)
//!
//! The reverse-listener and agent-chain screens are wired separately in
//! `live.rs` because they act on the embedded controller.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

use vyuh_http_proxy::HttpProxyServer;
use vyuh_socks5::{DirectConnector, Socks5Server};
use vyuh_transport::{generate_dev_pki, issue_agent_cert};

use crate::dto::{BuildAgentResult, GenerateAgentResult, GeneratePkiResult, ProxyStatus};

// ---- path helpers -----------------------------------------------------------

/// Expand a leading `~` to the user's home directory.
fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = home_dir() {
            return home.join(rest);
        }
    }
    if p == "~" {
        if let Some(home) = home_dir() {
            return home;
        }
    }
    PathBuf::from(p)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// The default directory where the app keeps its auto-generated dev PKI
/// (`~/.vyuh`). Operators can point elsewhere via the Generate PKI page.
pub fn default_pki_dir() -> PathBuf {
    expand_home("~/.vyuh")
}

/// Ensure a usable controller PKI exists in `dir`, generating a fresh dev PKI
/// if the CA / controller cert / controller key are not all present. Returns
/// the `(ca.pem, controller.pem, controller.key)` paths. Used by controller
/// auto-start so the operator never has to run `vyuh gen-pki` by hand.
pub fn ensure_dev_pki(dir: &Path) -> Result<(String, String, String), String> {
    let ca = dir.join("ca.pem");
    let cert = dir.join("controller.pem");
    let key = dir.join("controller.key");
    if !(ca.exists() && cert.exists() && key.exists()) {
        // generate_pki also writes ca.key (needed later by Generate Agent) and
        // a first client identity.
        generate_pki(&dir.to_string_lossy(), "localhost", 825, 1)?;
    }
    Ok((
        ca.to_string_lossy().into_owned(),
        cert.to_string_lossy().into_owned(),
        key.to_string_lossy().into_owned(),
    ))
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(0o600);
        let _ = std::fs::set_permissions(path, perms);
    }
}
#[cfg(not(unix))]
fn restrict(_path: &Path) {}

// ---- PKI generation ---------------------------------------------------------

/// Generate a development PKI into `output_dir`: a CA, a controller (server)
/// certificate, and `client_count` agent (client) certificates, all signed by
/// the one CA. Returns the absolute paths of every file written.
///
/// `common_name` is added as a subject-alternative name on the controller
/// certificate (alongside `localhost`/`127.0.0.1`) so an agent that verifies
/// that server name succeeds. `validity_days` is accepted from the UI but the
/// dev-PKI helper uses rcgen's default validity; honouring a custom validity
/// would require extending `vyuh_transport` and is out of scope here.
pub fn generate_pki(
    output_dir: &str,
    common_name: &str,
    _validity_days: u32,
    client_count: u32,
) -> Result<GeneratePkiResult, String> {
    let dir = expand_home(output_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;

    // Controller SANs: the operator-supplied common name plus the loopback
    // defaults, de-duplicated.
    let mut sans: Vec<String> = Vec::new();
    for s in [common_name.trim(), "localhost", "127.0.0.1"] {
        if !s.is_empty() && !sans.iter().any(|x| x == s) {
            sans.push(s.to_string());
        }
    }

    let pki = generate_dev_pki(&sans).map_err(|e| format!("generating PKI: {e}"))?;

    let mut files = Vec::new();
    let mut write = |name: &str, bytes: &[u8], secret: bool| -> Result<(), String> {
        let path = dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| format!("writing {}: {e}", path.display()))?;
        if secret {
            restrict(&path);
        }
        files.push(path.to_string_lossy().into_owned());
        Ok(())
    };

    write("ca.pem", pki.ca_cert_pem.as_bytes(), false)?;
    write("ca.key", pki.ca_key_pem.as_bytes(), true)?;
    write("controller.pem", pki.controller_cert_pem.as_bytes(), false)?;
    write("controller.key", pki.controller_key_pem.as_bytes(), true)?;

    // Each "client" is an agent identity signed by the same CA. The first one
    // reuses the agent cert already issued by generate_dev_pki; any further
    // ones are issued dynamically.
    let n = client_count.max(1);
    for i in 1..=n {
        if i == 1 {
            write("client-1.pem", pki.agent_cert_pem.as_bytes(), false)?;
            write("client-1.key", pki.agent_key_pem.as_bytes(), true)?;
        } else {
            let issued = issue_agent_cert(&pki.ca_cert_pem, &pki.ca_key_pem)
                .map_err(|e| format!("issuing agent cert {i}: {e}"))?;
            write(&format!("client-{i}.pem"), issued.cert_pem.as_bytes(), false)?;
            write(&format!("client-{i}.key"), issued.key_pem.as_bytes(), true)?;
        }
    }

    Ok(GeneratePkiResult { files })
}

/// Issue a fresh agent identity from an existing CA and write a self-contained
/// agent bundle TOML (controller address + inline CA/agent cert/key). This is
/// the same bundle `vyuh gen-agent` produces: drop the one file on a target and
/// run `vyuh agent --config <bundle>`.
pub fn generate_agent_config(
    ca_cert: &str,
    ca_key: &str,
    server_addr: &str,
    server_name: &str,
    output_path: &str,
) -> Result<GenerateAgentResult, String> {
    let ca_cert_path = expand_home(ca_cert);
    let ca_key_path = expand_home(ca_key);
    let out = expand_home(output_path);

    let ca_cert_pem = std::fs::read_to_string(&ca_cert_path)
        .map_err(|e| format!("reading CA cert {}: {e}", ca_cert_path.display()))?;
    let ca_key_pem = std::fs::read_to_string(&ca_key_path)
        .map_err(|e| format!("reading CA key {}: {e}", ca_key_path.display()))?;

    let issued = issue_agent_cert(&ca_cert_pem, &ca_key_pem)
        .map_err(|e| format!("issuing agent certificate: {e}"))?;

    let server_name = if server_name.trim().is_empty() {
        "localhost"
    } else {
        server_name.trim()
    };

    let bundle = format!(
        "# Vyuh self-contained agent bundle\n\
         # Agent identity (certificate CN): {id}\n\
         controller = \"{controller}\"\n\
         server_name = \"{server_name}\"\n\
         reconnect_base_secs = 2\n\
         reconnect_max_secs = 60\n\n\
         [tls_inline]\n\
         ca_cert_pem = '''\n{ca}'''\n\
         cert_pem = '''\n{cert}'''\n\
         key_pem = '''\n{key}'''\n",
        id = issued.agent_id,
        controller = server_addr,
        server_name = server_name,
        ca = ca_cert_pem,
        cert = issued.cert_pem,
        key = issued.key_pem,
    );

    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(&out, bundle.as_bytes())
        .map_err(|e| format!("writing agent bundle {}: {e}", out.display()))?;
    restrict(&out);

    Ok(GenerateAgentResult {
        path: out.to_string_lossy().into_owned(),
        bytes: bundle.len() as u64,
    })
}

// ---- standalone agent binary build ------------------------------------------

/// Parameters the "Build standalone agent" action sends.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildAgentParams {
    pub ca_cert: String,
    pub ca_key: String,
    pub server_addr: String,
    #[serde(default)]
    pub server_name: String,
    /// "linux" or "windows".
    pub target: String,
    pub output_path: String,
}

/// Locate the Vyuh source tree (the directory containing `crates/agent`). Needed
/// to invoke `cargo build` on the agent. `VYUH_SRC_ROOT` overrides the search.
fn find_src_root() -> Option<PathBuf> {
    let has_agent = |d: &Path| d.join("crates/agent/Cargo.toml").exists();
    if let Ok(r) = std::env::var("VYUH_SRC_ROOT") {
        let p = PathBuf::from(r);
        if has_agent(&p) {
            return Some(p);
        }
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            starts.push(d.to_path_buf());
        }
    }
    for start in starts {
        let mut dir: Option<&Path> = Some(start.as_path());
        while let Some(d) = dir {
            if has_agent(d) {
                return Some(d.to_path_buf());
            }
            dir = d.parent();
        }
    }
    None
}

/// Compile a standalone agent executable with the controller address and TLS
/// material (a freshly-issued agent identity) baked in at compile time, so the
/// result is a single file that needs no config to transfer. No obfuscation or
/// packing — an ordinary `cargo --release` build of `vyuh-agent`.
///
/// Requires a Rust toolchain and the Vyuh source tree on this machine; for the
/// Windows target, the `x86_64-pc-windows-gnu` target and a mingw-w64 linker.
pub fn build_agent_binary(p: &BuildAgentParams) -> Result<BuildAgentResult, String> {
    let ca_cert_pem = std::fs::read_to_string(expand_home(&p.ca_cert))
        .map_err(|e| format!("reading CA cert: {e}"))?;
    let ca_key_pem = std::fs::read_to_string(expand_home(&p.ca_key))
        .map_err(|e| format!("reading CA key: {e}"))?;

    let (triple, ext) = match p.target.as_str() {
        "windows" => ("x86_64-pc-windows-gnu", ".exe"),
        "linux" | "" => ("x86_64-unknown-linux-gnu", ""),
        other => return Err(format!("unsupported target '{other}' (use linux or windows)")),
    };

    let root = find_src_root().ok_or_else(|| {
        "could not locate the Vyuh source tree (crates/agent). Set VYUH_SRC_ROOT to the repo root."
            .to_string()
    })?;

    // Issue a fresh agent identity from the CA to embed in this binary.
    let issued =
        issue_agent_cert(&ca_cert_pem, &ca_key_pem).map_err(|e| format!("issuing agent cert: {e}"))?;
    let server_name = if p.server_name.trim().is_empty() {
        "localhost"
    } else {
        p.server_name.trim()
    };

    let mut cmd = Command::new("cargo");
    cmd.current_dir(&root)
        .args([
            "build",
            "-p",
            "vyuh-agent",
            "--bin",
            "vyuh-agent",
            "--release",
            "--target",
            triple,
        ])
        .env("VYUH_EMBED_CONTROLLER", &p.server_addr)
        .env("VYUH_EMBED_SERVER_NAME", server_name)
        .env("VYUH_EMBED_CA", &ca_cert_pem)
        .env("VYUH_EMBED_CERT", &issued.cert_pem)
        .env("VYUH_EMBED_KEY", &issued.key_pem);
    // For the Windows cross build, ring compiles C with the target compiler.
    // Point it at the mingw-w64 toolchain (must be on PATH). The linker is set
    // by the repo's .cargo/config.toml. Honour an operator override if present.
    if triple == "x86_64-pc-windows-gnu" && std::env::var_os("CC_x86_64_pc_windows_gnu").is_none() {
        cmd.env("CC_x86_64_pc_windows_gnu", "x86_64-w64-mingw32-gcc");
    }
    let out = cmd
        .output()
        .map_err(|e| format!("running cargo (is Rust installed?): {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        // Surface the last few lines — enough to show a missing target/linker.
        let tail: Vec<&str> = stderr.lines().rev().take(12).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!("cargo build failed for {triple}:\n{}", tail.join("\n")));
    }

    let built = root
        .join("target")
        .join(triple)
        .join("release")
        .join(format!("vyuh-agent{ext}"));
    if !built.exists() {
        return Err(format!("build reported success but {} is missing", built.display()));
    }

    let dest = expand_home(&p.output_path);
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
    }
    std::fs::copy(&built, &dest).map_err(|e| format!("copying binary to {}: {e}", dest.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&dest) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&dest, perms);
        }
    }
    let bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);

    Ok(BuildAgentResult {
        path: dest.to_string_lossy().into_owned(),
        bytes,
        target: p.target.clone(),
        agent_id: issued.agent_id.to_string(),
    })
}

// ---- proxy manager ----------------------------------------------------------

/// A running local-egress proxy and the handle needed to read its live stats
/// and stop it.
enum Running {
    Socks5 {
        server: Arc<Socks5Server<DirectConnector>>,
        task: JoinHandle<()>,
        listen: String,
    },
    Http {
        server: Arc<HttpProxyServer<DirectConnector>>,
        task: JoinHandle<()>,
        listen: String,
    },
}

impl Running {
    fn status(&self) -> ProxyStatus {
        match self {
            Running::Socks5 { server, listen, .. } => {
                let s = server.stats();
                ProxyStatus {
                    running: true,
                    listen: listen.clone(),
                    connections: s.connections_total,
                    bytes_in: s.bytes_client_to_target,
                    bytes_out: s.bytes_target_to_client,
                }
            }
            Running::Http { server, listen, .. } => {
                let s = server.stats();
                ProxyStatus {
                    running: true,
                    listen: listen.clone(),
                    connections: s.connections_total,
                    bytes_in: s.bytes_client_to_target,
                    bytes_out: s.bytes_target_to_client,
                }
            }
        }
    }

    fn abort(&self) {
        match self {
            Running::Socks5 { task, .. } => task.abort(),
            Running::Http { task, .. } => task.abort(),
        }
    }
}

fn stopped() -> ProxyStatus {
    ProxyStatus {
        running: false,
        listen: String::new(),
        connections: 0,
        bytes_in: 0,
        bytes_out: 0,
    }
}

/// Parameters the "Generate PKI" page sends.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratePkiParams {
    pub output_dir: String,
    pub common_name: String,
    #[serde(default)]
    pub validity_days: u32,
    #[serde(default)]
    pub client_count: u32,
}

/// Parameters the "Generate Agent" page sends.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateAgentParams {
    pub ca_cert: String,
    pub ca_key: String,
    pub server_addr: String,
    #[serde(default)]
    pub server_name: String,
    pub output_path: String,
}

/// Parameters the proxy pages send (listen host + port + optional auth).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyParams {
    pub listen: String,
    pub port: u16,
    #[serde(default)]
    pub auth_enabled: bool,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

impl ProxyParams {
    fn addr(&self) -> String {
        let host = if self.listen.trim().is_empty() {
            "127.0.0.1"
        } else {
            self.listen.trim()
        };
        format!("{host}:{}", self.port)
    }

    fn auth_map(&self) -> Option<HashMap<String, String>> {
        if self.auth_enabled && !self.username.is_empty() {
            let mut m = HashMap::new();
            m.insert(self.username.clone(), self.password.clone());
            Some(m)
        } else {
            None
        }
    }
}

/// Owns the standalone proxies started from the GUI. Each kind has at most one
/// running instance; starting again replaces it. Backed by a dedicated Tokio
/// runtime so proxies run independently of whether a controller is connected.
pub struct ProxyManager {
    rt: Runtime,
    socks5: Mutex<Option<Running>>,
    http: Mutex<Option<Running>>,
}

impl ProxyManager {
    pub fn new() -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("vyuh-proxy")
            .build()
            .map_err(|e| format!("building proxy runtime: {e}"))?;
        Ok(ProxyManager {
            rt,
            socks5: Mutex::new(None),
            http: Mutex::new(None),
        })
    }

    /// Bind a TCP listener synchronously (so bind errors surface immediately).
    fn bind(&self, addr: &str) -> Result<TcpListener, String> {
        self.rt
            .block_on(async { TcpListener::bind(addr).await })
            .map_err(|e| format!("binding {addr}: {e}"))
    }

    pub fn start_socks5(&self, p: &ProxyParams) -> Result<ProxyStatus, String> {
        let addr = p.addr();
        let auth = match p.auth_map() {
            Some(m) => vyuh_socks5::AuthConfig::UserPass(m),
            None => vyuh_socks5::AuthConfig::NoAuth,
        };
        // Replace any existing instance first so the port is free to rebind.
        self.stop_socks5();
        let listener = self.bind(&addr)?;
        let server = Arc::new(Socks5Server::new(DirectConnector, auth));
        let srv = server.clone();
        let task = self.rt.spawn(async move {
            if let Err(e) = srv.serve_listener(listener).await {
                tracing::warn!(error = %e, "socks5 proxy ended");
            }
        });
        let running = Running::Socks5 {
            server,
            task,
            listen: addr,
        };
        let status = running.status();
        *self.socks5.lock().unwrap() = Some(running);
        Ok(status)
    }

    pub fn stop_socks5(&self) -> ProxyStatus {
        let mut guard = self.socks5.lock().unwrap();
        if let Some(r) = guard.take() {
            let mut final_status = r.status();
            r.abort();
            final_status.running = false;
            final_status
        } else {
            stopped()
        }
    }

    pub fn start_http(&self, p: &ProxyParams) -> Result<ProxyStatus, String> {
        let addr = p.addr();
        let auth = match p.auth_map() {
            Some(m) => vyuh_http_proxy::AuthConfig::Basic(m),
            None => vyuh_http_proxy::AuthConfig::None,
        };
        self.stop_http();
        let listener = self.bind(&addr)?;
        let server = Arc::new(HttpProxyServer::new(DirectConnector, auth));
        let srv = server.clone();
        let task = self.rt.spawn(async move {
            if let Err(e) = srv.serve_listener(listener).await {
                tracing::warn!(error = %e, "http proxy ended");
            }
        });
        let running = Running::Http {
            server,
            task,
            listen: addr,
        };
        let status = running.status();
        *self.http.lock().unwrap() = Some(running);
        Ok(status)
    }

    pub fn stop_http(&self) -> ProxyStatus {
        let mut guard = self.http.lock().unwrap();
        if let Some(r) = guard.take() {
            let mut final_status = r.status();
            r.abort();
            final_status.running = false;
            final_status
        } else {
            stopped()
        }
    }

    /// Current SOCKS5 proxy status — running (with live stats) or stopped. The
    /// GUI polls this on mount so navigating away and back reflects the real
    /// backend state instead of resetting to "Stopped".
    pub fn socks5_status(&self) -> ProxyStatus {
        self.socks5.lock().unwrap().as_ref().map(|r| r.status()).unwrap_or_else(stopped)
    }

    /// Current HTTP CONNECT proxy status — running (with live stats) or stopped.
    pub fn http_status(&self) -> ProxyStatus {
        self.http.lock().unwrap().as_ref().map(|r| r.status()).unwrap_or_else(stopped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "vyuh-tooling-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn generate_pki_writes_expected_files() {
        let dir = tmpdir("pki");
        let res = generate_pki(&dir.to_string_lossy(), "ctrl.example", 365, 3).unwrap();
        // ca + controller (4 files, incl keys) + 3 clients * (pem+key).
        assert!(res.files.iter().any(|f| f.ends_with("ca.pem")));
        assert!(res.files.iter().any(|f| f.ends_with("ca.key")));
        assert!(res.files.iter().any(|f| f.ends_with("controller.pem")));
        assert!(res.files.iter().any(|f| f.ends_with("controller.key")));
        assert!(res.files.iter().any(|f| f.ends_with("client-1.pem")));
        assert!(res.files.iter().any(|f| f.ends_with("client-3.key")));
        // The CA cert should parse back through the transport TLS loader.
        let ca = std::fs::read(dir.join("ca.pem")).unwrap();
        vyuh_transport::tls::load_certs(&ca).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn generate_agent_config_produces_runnable_bundle() {
        let dir = tmpdir("agent");
        // First make a CA to issue from.
        generate_pki(&dir.to_string_lossy(), "localhost", 365, 1).unwrap();
        let out = dir.join("bundle.toml");
        let res = generate_agent_config(
            &dir.join("ca.pem").to_string_lossy(),
            &dir.join("ca.key").to_string_lossy(),
            "127.0.0.1:11601",
            "localhost",
            &out.to_string_lossy(),
        )
        .unwrap();
        assert!(res.bytes > 0);
        let body = std::fs::read_to_string(&out).unwrap();
        assert!(body.contains("[tls_inline]"));
        assert!(body.contains("controller = \"127.0.0.1:11601\""));
        assert!(body.contains("BEGIN CERTIFICATE"));
        // The generated bundle must parse as a real AgentConfig.
        let cfg: vyuh_config::AgentConfig = toml::from_str(&body).unwrap();
        assert!(cfg.tls_inline.is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn socks5_proxy_starts_and_stops() {
        let mgr = ProxyManager::new().unwrap();
        let p = ProxyParams {
            listen: "127.0.0.1".into(),
            port: 38099,
            auth_enabled: false,
            username: String::new(),
            password: String::new(),
        };
        let status = mgr.start_socks5(&p).unwrap();
        assert!(status.running);
        assert_eq!(status.listen, "127.0.0.1:38099");
        // The port should now be accepting connections.
        assert!(TcpStream::connect("127.0.0.1:38099").is_ok());
        let stopped = mgr.stop_socks5();
        assert!(!stopped.running);
    }

    #[test]
    fn ensure_dev_pki_is_idempotent() {
        let dir = tmpdir("ensure");
        let (ca1, cert1, key1) = ensure_dev_pki(&dir).unwrap();
        assert!(std::path::Path::new(&ca1).exists());
        assert!(std::path::Path::new(&cert1).exists());
        assert!(std::path::Path::new(&key1).exists());
        let ca_bytes = std::fs::read(&ca1).unwrap();
        // A second call must reuse the existing PKI (same CA bytes), not rewrite.
        let (ca2, _, _) = ensure_dev_pki(&dir).unwrap();
        assert_eq!(ca1, ca2);
        assert_eq!(ca_bytes, std::fs::read(&ca2).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }
}
