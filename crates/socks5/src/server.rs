//! The SOCKS5 server state machine and relay.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tracing::{debug, warn};

use crate::connector::{Connector, UdpConnector};
use crate::proto::{
    self, encode_address, AuthMethod, Command, Reply, TargetAddr, ATYP_DOMAIN, ATYP_IPV4,
    ATYP_IPV6,
};
use crate::VERSION;

#[derive(Debug, Error)]
pub enum Socks5Error {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("authentication failed")]
    AuthFailed,
}

/// Authentication policy for the proxy.
#[derive(Clone)]
pub enum AuthConfig {
    /// No authentication (method 0x00).
    NoAuth,
    /// Username/password (RFC 1929). Credentials are matched exactly.
    UserPass(HashMap<String, String>),
}

impl AuthConfig {
    fn offered_method(&self) -> AuthMethod {
        match self {
            AuthConfig::NoAuth => AuthMethod::NoAuth,
            AuthConfig::UserPass(_) => AuthMethod::UserPass,
        }
    }
}

/// Measured server statistics (never fabricated).
#[derive(Default)]
struct Counters {
    connections_total: AtomicU64,
    connections_active: AtomicU64,
    connections_failed: AtomicU64,
    bytes_client_to_target: AtomicU64,
    bytes_target_to_client: AtomicU64,
    udp_associations_total: AtomicU64,
    udp_associations_active: AtomicU64,
    udp_bytes_client_to_target: AtomicU64,
    udp_bytes_target_to_client: AtomicU64,
}

/// A point-in-time copy of server statistics.
#[derive(Clone, Copy, Debug, Default)]
pub struct Socks5Stats {
    pub connections_total: u64,
    pub connections_active: u64,
    pub connections_failed: u64,
    pub bytes_client_to_target: u64,
    pub bytes_target_to_client: u64,
    pub udp_associations_total: u64,
    pub udp_associations_active: u64,
    pub udp_bytes_client_to_target: u64,
    pub udp_bytes_target_to_client: u64,
}

/// A SOCKS5 proxy server generic over its egress [`Connector`].
pub struct Socks5Server<C: Connector> {
    connector: Arc<C>,
    /// Optional UDP egress. When `None`, UDP ASSOCIATE is refused with
    /// CommandNotSupported (honest: the server does not pretend to relay UDP).
    udp: Option<Arc<dyn UdpConnector>>,
    /// Address the UDP relay socket binds to and reports to clients.
    udp_bind_ip: IpAddr,
    auth: AuthConfig,
    counters: Arc<Counters>,
}

impl<C: Connector> Socks5Server<C> {
    pub fn new(connector: C, auth: AuthConfig) -> Self {
        Socks5Server {
            connector: Arc::new(connector),
            udp: None,
            udp_bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            auth,
            counters: Arc::new(Counters::default()),
        }
    }

    /// Enable UDP ASSOCIATE using `udp` for egress. The relay socket binds to
    /// `bind_ip` (the address returned to clients as BND.ADDR), which must be
    /// reachable by them.
    pub fn with_udp(mut self, udp: Arc<dyn UdpConnector>, bind_ip: IpAddr) -> Self {
        self.udp = Some(udp);
        self.udp_bind_ip = bind_ip;
        self
    }

    pub fn stats(&self) -> Socks5Stats {
        let c = &self.counters;
        Socks5Stats {
            connections_total: c.connections_total.load(Ordering::Relaxed),
            connections_active: c.connections_active.load(Ordering::Relaxed),
            connections_failed: c.connections_failed.load(Ordering::Relaxed),
            bytes_client_to_target: c.bytes_client_to_target.load(Ordering::Relaxed),
            bytes_target_to_client: c.bytes_target_to_client.load(Ordering::Relaxed),
            udp_associations_total: c.udp_associations_total.load(Ordering::Relaxed),
            udp_associations_active: c.udp_associations_active.load(Ordering::Relaxed),
            udp_bytes_client_to_target: c.udp_bytes_client_to_target.load(Ordering::Relaxed),
            udp_bytes_target_to_client: c.udp_bytes_target_to_client.load(Ordering::Relaxed),
        }
    }

    /// Bind `listen` and serve clients until the task is cancelled.
    pub async fn run(self: Arc<Self>, listen: &str) -> Result<(), Socks5Error> {
        let listener = TcpListener::bind(listen).await?;
        self.serve_listener(listener).await
    }

    /// Serve clients on an already-bound listener. Each client is handled on
    /// its own task. Used when the caller needs the bound address before
    /// serving (e.g. binding an ephemeral port).
    pub async fn serve_listener(self: Arc<Self>, listener: TcpListener) -> Result<(), Socks5Error> {
        let local = listener.local_addr()?;
        tracing::info!(%local, "socks5 proxy listening");
        loop {
            let (stream, peer) = listener.accept().await?;
            stream.set_nodelay(true).ok();
            let server = self.clone();
            tokio::spawn(async move {
                if let Err(e) = server.handle_client(stream).await {
                    debug!(%peer, error = %e, "socks5 client ended");
                }
            });
        }
    }

    /// Drive the full SOCKS5 exchange on an already-accepted client stream.
    /// Exposed for integration testing with in-memory streams.
    pub async fn handle_client<S>(&self, mut client: S) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        self.counters.connections_total.fetch_add(1, Ordering::Relaxed);
        let result = self.exchange(&mut client).await;
        if result.is_err() {
            self.counters.connections_failed.fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    async fn exchange<S>(&self, client: &mut S) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        self.negotiate_method(client).await?;
        let (cmd, target) = self.read_request(client).await?;

        match cmd {
            Command::Connect => {}
            Command::UdpAssociate if self.udp.is_some() => {
                return self.handle_udp_associate(client).await;
            }
            _ => {
                self.send_reply(client, Reply::CommandNotSupported, None).await?;
                return Err(Socks5Error::Protocol(format!(
                    "unsupported command {cmd:?}"
                )));
            }
        }

        let upstream = match self.connector.connect(&target).await {
            Ok(u) => u,
            Err(e) => {
                let reply = Reply::from_io_error(&e);
                warn!(%target, error = %e, ?reply, "upstream connect failed");
                self.send_reply(client, reply, None).await?;
                return Err(Socks5Error::Io(e));
            }
        };

        // BND.ADDR/BND.PORT: we report an all-zero IPv4 bound address, which
        // compliant clients accept for CONNECT.
        self.send_reply(client, Reply::Succeeded, None).await?;
        debug!(%target, "socks5 CONNECT established; relaying");

        self.relay(client, upstream).await
    }

    async fn negotiate_method<S>(&self, client: &mut S) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let mut head = [0u8; 2];
        client.read_exact(&mut head).await?;
        if head[0] != VERSION {
            return Err(Socks5Error::Protocol("not SOCKS5".into()));
        }
        let n = head[1] as usize;
        let mut methods = vec![0u8; n];
        client.read_exact(&mut methods).await?;

        let want = self.auth.offered_method();
        if methods.contains(&want.code()) {
            client.write_all(&[VERSION, want.code()]).await?;
            client.flush().await?;
        } else {
            client
                .write_all(&[VERSION, AuthMethod::NoAcceptable.code()])
                .await?;
            client.flush().await?;
            return Err(Socks5Error::Protocol(
                "no acceptable authentication method offered".into(),
            ));
        }

        if let AuthConfig::UserPass(users) = &self.auth {
            self.do_userpass(client, users).await?;
        }
        Ok(())
    }

    async fn do_userpass<S>(
        &self,
        client: &mut S,
        users: &HashMap<String, String>,
    ) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        // RFC 1929: VER(1)=0x01, ULEN, UNAME, PLEN, PASSWD.
        let mut ver = [0u8; 1];
        client.read_exact(&mut ver).await?;
        if ver[0] != 0x01 {
            return Err(Socks5Error::Protocol("bad userpass version".into()));
        }
        let mut lb = [0u8; 1];
        client.read_exact(&mut lb).await?;
        let mut uname = vec![0u8; lb[0] as usize];
        client.read_exact(&mut uname).await?;
        client.read_exact(&mut lb).await?;
        let mut passwd = vec![0u8; lb[0] as usize];
        client.read_exact(&mut passwd).await?;

        let ok = match (std::str::from_utf8(&uname), std::str::from_utf8(&passwd)) {
            (Ok(u), Ok(p)) => users.get(u).map(|stored| stored == p).unwrap_or(false),
            _ => false,
        };
        let status = if ok { 0x00 } else { 0x01 };
        client.write_all(&[0x01, status]).await?;
        client.flush().await?;
        if ok {
            Ok(())
        } else {
            Err(Socks5Error::AuthFailed)
        }
    }

    async fn read_request<S>(&self, client: &mut S) -> Result<(Command, TargetAddr), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        // VER CMD RSV ATYP
        let mut head = [0u8; 4];
        client.read_exact(&mut head).await?;
        if head[0] != VERSION {
            return Err(Socks5Error::Protocol("bad request version".into()));
        }
        let cmd = Command::from_code(head[1])
            .ok_or_else(|| Socks5Error::Protocol(format!("unknown command {}", head[1])))?;
        let atyp = head[3];

        let mut body = vec![atyp];
        match atyp {
            ATYP_IPV4 => {
                let mut rest = [0u8; 6];
                client.read_exact(&mut rest).await?;
                body.extend_from_slice(&rest);
            }
            ATYP_IPV6 => {
                let mut rest = [0u8; 18];
                client.read_exact(&mut rest).await?;
                body.extend_from_slice(&rest);
            }
            ATYP_DOMAIN => {
                let mut len = [0u8; 1];
                client.read_exact(&mut len).await?;
                body.push(len[0]);
                let mut rest = vec![0u8; len[0] as usize + 2];
                client.read_exact(&mut rest).await?;
                body.extend_from_slice(&rest);
            }
            _ => {
                self.send_reply(client, Reply::AddressTypeNotSupported, None)
                    .await?;
                return Err(Socks5Error::Protocol("unsupported address type".into()));
            }
        }

        let (addr, _used) = proto::parse_address(&body)
            .ok_or_else(|| Socks5Error::Protocol("malformed address".into()))?;
        Ok((cmd, addr))
    }

    async fn send_reply<S>(
        &self,
        client: &mut S,
        reply: Reply,
        bound: Option<&TargetAddr>,
    ) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let mut out = vec![VERSION, reply.code(), 0x00];
        let zero = TargetAddr::Ip("0.0.0.0:0".parse().unwrap());
        encode_address(bound.unwrap_or(&zero), &mut out);
        client.write_all(&out).await?;
        client.flush().await?;
        Ok(())
    }

    async fn relay<S>(
        &self,
        client: &mut S,
        mut upstream: Box<dyn crate::connector::Upstream>,
    ) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        self.counters.connections_active.fetch_add(1, Ordering::Relaxed);
        let res = tokio::io::copy_bidirectional(client, &mut upstream).await;
        self.counters.connections_active.fetch_sub(1, Ordering::Relaxed);
        match res {
            Ok((c2t, t2c)) => {
                self.counters
                    .bytes_client_to_target
                    .fetch_add(c2t, Ordering::Relaxed);
                self.counters
                    .bytes_target_to_client
                    .fetch_add(t2c, Ordering::Relaxed);
                Ok(())
            }
            Err(e) => Err(Socks5Error::Io(e)),
        }
    }

    /// Handle a UDP ASSOCIATE request: bind a relay socket, tell the client
    /// where to send, and shuttle datagrams until the control connection closes
    /// (RFC 1928 §7). Only called when UDP egress is configured.
    async fn handle_udp_associate<S>(&self, client: &mut S) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let udp = self.udp.as_ref().expect("udp checked by caller").clone();
        let egress = match udp.open().await {
            Ok(e) => e,
            Err(e) => {
                self.send_reply(client, Reply::GeneralFailure, None).await?;
                return Err(Socks5Error::Io(e));
            }
        };
        let relay = match UdpSocket::bind(SocketAddr::new(self.udp_bind_ip, 0)).await {
            Ok(s) => s,
            Err(e) => {
                self.send_reply(client, Reply::GeneralFailure, None).await?;
                return Err(Socks5Error::Io(e));
            }
        };
        let local = relay.local_addr()?;
        self.send_reply(client, Reply::Succeeded, Some(&TargetAddr::Ip(local)))
            .await?;
        self.counters
            .udp_associations_total
            .fetch_add(1, Ordering::Relaxed);
        self.counters
            .udp_associations_active
            .fetch_add(1, Ordering::Relaxed);
        debug!(%local, "socks5 UDP ASSOCIATE established; relaying datagrams");

        let result = self.udp_relay_loop(client, &relay, egress.as_ref()).await;
        self.counters
            .udp_associations_active
            .fetch_sub(1, Ordering::Relaxed);
        result
    }

    async fn udp_relay_loop<S>(
        &self,
        client: &mut S,
        relay: &UdpSocket,
        egress: &dyn crate::connector::UdpEgress,
    ) -> Result<(), Socks5Error>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        // The association is pinned to the first client source address we see.
        let mut client_udp: Option<SocketAddr> = None;
        let mut cbuf = vec![0u8; 65535];
        let mut ebuf = vec![0u8; 65535];
        let mut ctl = [0u8; 256];

        loop {
            tokio::select! {
                r = relay.recv_from(&mut cbuf) => {
                    let (n, src) = r?;
                    match client_udp {
                        None => client_udp = Some(src),
                        Some(a) if a == src => {}
                        Some(_) => continue, // datagram from an unrelated source
                    }
                    // Parse the SOCKS5 UDP request header; drop fragments/malformed.
                    if let Some((target, data)) = parse_udp_request(&cbuf[..n]) {
                        if egress.send_to(data, &target).await.is_ok() {
                            self.counters
                                .udp_bytes_client_to_target
                                .fetch_add(data.len() as u64, Ordering::Relaxed);
                        }
                    }
                }
                r = egress.recv_from(&mut ebuf) => {
                    let (n, src) = r?;
                    if let Some(dst) = client_udp {
                        // Prepend the SOCKS5 UDP reply header (RSV, FRAG=0, addr).
                        let mut out = Vec::with_capacity(n + 22);
                        out.extend_from_slice(&[0x00, 0x00, 0x00]);
                        encode_address(&TargetAddr::Ip(src), &mut out);
                        out.extend_from_slice(&ebuf[..n]);
                        if relay.send_to(&out, dst).await.is_ok() {
                            self.counters
                                .udp_bytes_target_to_client
                                .fetch_add(n as u64, Ordering::Relaxed);
                        }
                    }
                }
                r = client.read(&mut ctl) => {
                    // The control connection carries no data; its close ends the
                    // association (RFC 1928 §7).
                    match r {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            }
        }
        Ok(())
    }
}

/// Parse a SOCKS5 UDP request datagram (RSV(2) FRAG(1) ATYP ADDR PORT DATA),
/// returning the destination and payload. Returns `None` for a fragment
/// (FRAG != 0, unsupported) or a malformed header.
fn parse_udp_request(buf: &[u8]) -> Option<(TargetAddr, &[u8])> {
    if buf.len() < 4 || buf[2] != 0 {
        return None;
    }
    let (addr, used) = proto::parse_address(&buf[3..])?;
    Some((addr, &buf[3 + used..]))
}
