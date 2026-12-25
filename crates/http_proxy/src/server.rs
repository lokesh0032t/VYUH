//! The HTTP `CONNECT` proxy server state machine and relay.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tracing::{debug, warn};

use vyuh_socks5::Connector;

use crate::proto::{self, RequestHead, Status, MAX_HEADER_BYTES};

#[derive(Debug, Error)]
pub enum HttpProxyError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("request header block too large")]
    HeaderTooLarge,
    #[error("proxy authentication failed")]
    AuthFailed,
}

/// Authentication policy for the proxy.
#[derive(Clone)]
pub enum AuthConfig {
    /// No authentication.
    None,
    /// HTTP `Basic` proxy authentication (RFC 7617). Credentials are matched
    /// exactly against `Proxy-Authorization`.
    Basic(HashMap<String, String>),
}

/// Measured server statistics (never fabricated).
#[derive(Default)]
struct Counters {
    connections_total: AtomicU64,
    connections_active: AtomicU64,
    connections_failed: AtomicU64,
    bytes_client_to_target: AtomicU64,
    bytes_target_to_client: AtomicU64,
}

/// A point-in-time copy of server statistics.
#[derive(Clone, Copy, Debug, Default)]
pub struct HttpProxyStats {
    pub connections_total: u64,
    pub connections_active: u64,
    pub connections_failed: u64,
    pub bytes_client_to_target: u64,
    pub bytes_target_to_client: u64,
}

/// An HTTP `CONNECT` forward-proxy server generic over its egress
/// [`Connector`]. Construct it with [`vyuh_socks5::DirectConnector`] for local
/// egress or `vyuh_tunnel::TunnelConnector` to egress through a remote agent.
pub struct HttpProxyServer<C: Connector> {
    connector: Arc<C>,
    auth: AuthConfig,
    counters: Arc<Counters>,
}

impl<C: Connector> HttpProxyServer<C> {
    pub fn new(connector: C, auth: AuthConfig) -> Self {
        HttpProxyServer {
            connector: Arc::new(connector),
            auth,
            counters: Arc::new(Counters::default()),
        }
    }

    pub fn stats(&self) -> HttpProxyStats {
        let c = &self.counters;
        HttpProxyStats {
            connections_total: c.connections_total.load(Ordering::Relaxed),
            connections_active: c.connections_active.load(Ordering::Relaxed),
            connections_failed: c.connections_failed.load(Ordering::Relaxed),
            bytes_client_to_target: c.bytes_client_to_target.load(Ordering::Relaxed),
            bytes_target_to_client: c.bytes_target_to_client.load(Ordering::Relaxed),
        }
    }

    /// Bind `listen` and serve clients until the task is cancelled.
    pub async fn run(self: Arc<Self>, listen: &str) -> Result<(), HttpProxyError> {
        let listener = TcpListener::bind(listen).await?;
        self.serve_listener(listener).await
    }

    /// Serve clients on an already-bound listener. Each client is handled on
    /// its own task.
    pub async fn serve_listener(
        self: Arc<Self>,
        listener: TcpListener,
    ) -> Result<(), HttpProxyError> {
        let local = listener.local_addr()?;
        tracing::info!(%local, "http CONNECT proxy listening");
        loop {
            let (stream, peer) = listener.accept().await?;
            stream.set_nodelay(true).ok();
            let server = self.clone();
            tokio::spawn(async move {
                if let Err(e) = server.handle_client(stream).await {
                    debug!(%peer, error = %e, "http proxy client ended");
                }
            });
        }
    }

    /// Drive the full CONNECT exchange on an already-accepted client stream.
    /// Exposed for integration testing with in-memory streams.
    pub async fn handle_client<S>(&self, mut client: S) -> Result<(), HttpProxyError>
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

    async fn exchange<S>(&self, client: &mut S) -> Result<(), HttpProxyError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let raw = match self.read_raw_head(client).await {
            Ok(r) => r,
            Err(HttpProxyError::HeaderTooLarge) => {
                self.respond(client, Status::BadRequest).await?;
                return Err(HttpProxyError::HeaderTooLarge);
            }
            // The connection closed or errored before a full head arrived;
            // there is nothing we can usefully reply.
            Err(e) => return Err(e),
        };

        let head: RequestHead = match proto::parse_head(&raw) {
            Ok(h) => h,
            Err(e) => {
                self.respond(client, Status::BadRequest).await?;
                return Err(HttpProxyError::Protocol(format!("{e}")));
            }
        };

        // Authentication (if configured) precedes method/target handling so an
        // unauthenticated client learns only that credentials are required.
        if let AuthConfig::Basic(users) = &self.auth {
            if !head.check_basic_auth(users) {
                self.respond(client, Status::ProxyAuthRequired).await?;
                return Err(HttpProxyError::AuthFailed);
            }
        }

        if !head.is_connect() {
            self.respond(client, Status::MethodNotAllowed).await?;
            return Err(HttpProxyError::Protocol(format!(
                "method {} not supported (CONNECT only)",
                head.method
            )));
        }

        let target = match proto::parse_authority(&head.target) {
            Some(t) => t,
            None => {
                self.respond(client, Status::BadRequest).await?;
                return Err(HttpProxyError::Protocol(format!(
                    "invalid CONNECT authority {:?}",
                    head.target
                )));
            }
        };

        let upstream = match self.connector.connect(&target).await {
            Ok(u) => u,
            Err(e) => {
                let status = Status::from_io_error(&e);
                warn!(%target, error = %e, ?status, "upstream connect failed");
                self.respond(client, status).await?;
                return Err(HttpProxyError::Io(e));
            }
        };

        self.respond(client, Status::Established).await?;
        debug!(%target, "http CONNECT established; relaying");
        self.relay(client, upstream).await
    }

    /// Read the request-header block one byte at a time until the terminating
    /// blank line. Byte-wise reads guarantee we never consume any tunnelled
    /// payload that follows the head on the same stream (CONNECT has no body).
    async fn read_raw_head<S>(&self, client: &mut S) -> Result<Vec<u8>, HttpProxyError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let mut buf = Vec::with_capacity(256);
        let mut byte = [0u8; 1];
        loop {
            let n = client.read(&mut byte).await?;
            if n == 0 {
                return Err(HttpProxyError::Protocol(
                    "connection closed before request head completed".into(),
                ));
            }
            buf.push(byte[0]);
            if buf.len() >= 4 && &buf[buf.len() - 4..] == b"\r\n\r\n" {
                return Ok(buf);
            }
            if buf.len() > MAX_HEADER_BYTES {
                return Err(HttpProxyError::HeaderTooLarge);
            }
        }
    }

    async fn respond<S>(&self, client: &mut S, status: Status) -> Result<(), HttpProxyError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        client.write_all(&status.response_bytes()).await?;
        client.flush().await?;
        Ok(())
    }

    async fn relay<S>(
        &self,
        client: &mut S,
        mut upstream: Box<dyn vyuh_socks5::Upstream>,
    ) -> Result<(), HttpProxyError>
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
            Err(e) => Err(HttpProxyError::Io(e)),
        }
    }
}
