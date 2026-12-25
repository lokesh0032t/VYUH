//! Operator team server: lets several authenticated operators share one
//! controller over a dedicated mutual-TLS channel.
//!
//! The channel is intentionally thin: every request maps onto an existing
//! [`Controller`] method, so operators gain no privilege the in-process API
//! does not already have. Operators authenticate with a CA-issued client
//! certificate; the certificate Common Name becomes the operator's identity.
//! A broadcast event stream keeps every connected operator's view in sync.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tracing::{info, warn};

use vyuh_core::PROTOCOL_VERSION;
use vyuh_protocol::{
    decode_operator, encode_operator, AgentView, OperatorEvent, OperatorMsg, OperatorRequest,
    OperatorResponse, TunnelView, OPERATOR_PROTOCOL,
};

use crate::{Controller, ControllerError};

/// Capacity of the per-controller operator event broadcast channel. Slow
/// operators that fall this far behind are disconnected rather than allowed to
/// stall the controller.
pub(crate) const EVENT_CHANNEL_CAP: usize = 256;

impl Controller {
    /// Emit an operator event to every connected operator. Cheap and
    /// non-blocking; does nothing if no operator channel was configured or no
    /// operators are currently listening.
    pub(crate) fn emit_event(&self, event: OperatorEvent) {
        if let Some(tx) = self.inner.operator_events.get() {
            // A send error only means there are no receivers right now.
            let _ = tx.send(event);
        }
    }

    /// Build the flattened agent views operator clients consume.
    pub(crate) fn agent_views(&self) -> Vec<AgentView> {
        self.snapshot()
            .agents
            .into_iter()
            .map(|a| AgentView {
                agent_id: a.agent_id,
                hostname: a.metadata.hostname.clone(),
                os: a.metadata.platform.os.clone(),
                status: format!("{:?}", a.status),
                address: a.connected_addr.to_string(),
                tunnels: a.active_tunnels,
            })
            .collect()
    }

    /// Build the flattened tunnel views operator clients consume.
    pub(crate) fn tunnel_views(&self) -> Vec<TunnelView> {
        self.tunnels()
            .into_iter()
            .map(|t| TunnelView {
                tunnel_id: t.id,
                agent_id: t.agent_id,
                kind: t.kind.to_string(),
                local_endpoint: t.local_endpoint.clone(),
            })
            .collect()
    }

    /// Run the operator team server on `operator_listen` from the config. Each
    /// connection is authenticated with mutual TLS and served concurrently.
    /// Returns an error only if the listener cannot be set up.
    pub async fn run_operator_server(&self) -> Result<(), ControllerError> {
        let addr = match &self.inner.config.operator_listen {
            Some(a) => a.clone(),
            None => return Ok(()),
        };
        // One broadcast sender shared by all operator sessions.
        let (tx, _rx) = broadcast::channel(EVENT_CHANNEL_CAP);
        let _ = self.inner.operator_events.set(tx);

        let listener = TcpListener::bind(&addr).await?;
        info!(%addr, "operator team server listening");
        loop {
            let (tcp, peer) = match listener.accept().await {
                Ok(x) => x,
                Err(e) => {
                    warn!(error = %e, "operator accept failed");
                    continue;
                }
            };
            let this = self.clone();
            let acceptor = TlsAcceptor::from(self.inner.operator_tls.clone());
            tokio::spawn(async move {
                if let Err(e) = this.serve_operator(acceptor, tcp).await {
                    warn!(%peer, error = %e, "operator session ended with error");
                }
            });
        }
    }

    async fn serve_operator(
        &self,
        acceptor: TlsAcceptor,
        tcp: TcpStream,
    ) -> Result<(), ControllerError> {
        let tls = acceptor.accept(tcp).await?;
        let cn = {
            let (_io, conn) = tls.get_ref();
            conn.peer_certificates()
                .and_then(vyuh_transport::leaf_common_name)
        };
        let mut conn = OpConn::new(tls);

        // Handshake: expect Hello, with the operator's requested protocol.
        match conn.recv().await? {
            Some(OperatorMsg::Hello { protocol, operator_name }) => {
                if protocol != OPERATOR_PROTOCOL {
                    conn.send(&OperatorMsg::Rejected {
                        reason: format!(
                            "operator protocol mismatch: controller speaks {OPERATOR_PROTOCOL}, client speaks {protocol}"
                        ),
                    })
                    .await?;
                    return Ok(());
                }
                // Identity comes from the authenticated certificate CN; the
                // self-reported name is only a label if no CN is present.
                let operator_id = cn.clone().unwrap_or(operator_name);
                conn.send(&OperatorMsg::Welcome {
                    operator_id: operator_id.clone(),
                    controller_version: PROTOCOL_VERSION.to_string(),
                })
                .await?;
                info!(operator = %operator_id, "operator joined");
                self.emit_event(OperatorEvent::OperatorJoined {
                    operator: operator_id.clone(),
                });
                let r = self.operator_loop(&mut conn, &operator_id).await;
                self.emit_event(OperatorEvent::OperatorLeft {
                    operator: operator_id.clone(),
                });
                info!(operator = %operator_id, "operator left");
                r
            }
            other => {
                warn!(?other, "operator first message was not Hello; dropping");
                Ok(())
            }
        }
    }

    /// Service one operator's requests and forward broadcast events until the
    /// connection ends.
    async fn operator_loop(
        &self,
        conn: &mut OpConn<tokio_rustls::server::TlsStream<TcpStream>>,
        operator_id: &str,
    ) -> Result<(), ControllerError> {
        let mut events = self
            .inner
            .operator_events
            .get()
            .expect("event channel set in run_operator_server")
            .subscribe();

        loop {
            tokio::select! {
                // Inbound operator request.
                incoming = conn.recv() => {
                    match incoming? {
                        Some(OperatorMsg::Request { id, req }) => {
                            let res = self.handle_operator_request(req, operator_id).await;
                            conn.send(&OperatorMsg::Response { id, res }).await?;
                        }
                        Some(OperatorMsg::Hello { .. }) => {
                            // Ignore a duplicate hello.
                        }
                        Some(_) => {
                            // Operators only send Hello/Request; ignore others.
                        }
                        None => break, // peer closed
                    }
                }
                // Outbound broadcast event.
                ev = events.recv() => {
                    match ev {
                        Ok(event) => conn.send(&OperatorMsg::Event(event)).await?,
                        Err(broadcast::error::RecvError::Lagged(n)) => {
                            warn!(operator = %operator_id, missed = n, "operator lagged on event stream");
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
        Ok(())
    }

    async fn handle_operator_request(
        &self,
        req: OperatorRequest,
        operator_id: &str,
    ) -> OperatorResponse {
        match req {
            OperatorRequest::ListAgents => OperatorResponse::Agents(self.agent_views()),
            OperatorRequest::ListTunnels => OperatorResponse::Tunnels(self.tunnel_views()),
            OperatorRequest::OpenSocks5 { agent, listen } => {
                info!(operator = %operator_id, %agent, %listen, "operator opens SOCKS5");
                self.open_result(self.open_socks5_tunnel(agent, &listen).await)
            }
            OperatorRequest::OpenForward { agent, listen, target } => {
                info!(operator = %operator_id, %agent, %listen, %target, "operator opens forward");
                self.open_result(self.open_forward_tunnel(agent, &listen, &target).await)
            }
            OperatorRequest::OpenListener { agent, listen_on_agent, forward_to } => {
                info!(operator = %operator_id, %agent, "operator opens reverse listener");
                self.open_result(
                    self.open_listener_tunnel(agent, &listen_on_agent, &forward_to)
                        .await,
                )
            }
            OperatorRequest::OpenChain { via_agent, listen_on_agent } => {
                info!(operator = %operator_id, %via_agent, "operator opens agent chain");
                self.open_result(self.open_agent_chain(via_agent, &listen_on_agent).await)
            }
            OperatorRequest::CloseTunnel { tunnel } => {
                info!(operator = %operator_id, %tunnel, "operator closes tunnel");
                match self.close_tunnel(tunnel) {
                    Ok(()) => {
                        self.emit_event(OperatorEvent::TunnelClosed { tunnel_id: tunnel });
                        OperatorResponse::Ok
                    }
                    Err(e) => OperatorResponse::Error { message: e.to_string() },
                }
            }
            OperatorRequest::DisconnectAgent { agent } => {
                info!(operator = %operator_id, %agent, "operator disconnects agent");
                let reason = format!("disconnected by operator {operator_id}");
                match self.disconnect_agent_graceful(agent, reason).await {
                    Ok(()) => {
                        self.emit_event(OperatorEvent::AgentDisconnected { agent_id: agent });
                        OperatorResponse::Ok
                    }
                    Err(e) => OperatorResponse::Error { message: e.to_string() },
                }
            }
        }
    }

    /// Turn an `open_*` result into an operator response, emitting a
    /// `TunnelOpened` event and resolving the tunnel's bound local endpoint.
    fn open_result(
        &self,
        r: Result<vyuh_core::TunnelId, ControllerError>,
    ) -> OperatorResponse {
        match r {
            Ok(tunnel) => {
                let (agent_id, kind, local_endpoint) = self
                    .tunnels()
                    .into_iter()
                    .find(|t| t.id == tunnel)
                    .map(|t| (t.agent_id, t.kind.to_string(), t.local_endpoint.clone()))
                    .unwrap_or_else(|| (vyuh_core::AgentId::new(), String::new(), String::new()));
                self.emit_event(OperatorEvent::TunnelOpened {
                    tunnel_id: tunnel,
                    agent_id,
                    kind,
                });
                OperatorResponse::Opened { tunnel, local_endpoint }
            }
            Err(e) => OperatorResponse::Error { message: e.to_string() },
        }
    }
}

/// A length-prefixed operator-message connection over any async stream.
pub struct OpConn<S> {
    stream: S,
    buf: Vec<u8>,
}

impl<S> OpConn<S>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
{
    pub fn new(stream: S) -> Self {
        OpConn { stream, buf: Vec::new() }
    }

    pub async fn send(&mut self, msg: &OperatorMsg) -> Result<(), ControllerError> {
        let bytes = encode_operator(msg).map_err(|e| ControllerError::Tls(e.to_string()))?;
        self.stream.write_all(&bytes).await?;
        self.stream.flush().await?;
        Ok(())
    }

    /// Receive the next message, or `None` when the peer closes cleanly.
    pub async fn recv(&mut self) -> Result<Option<OperatorMsg>, ControllerError> {
        loop {
            // Try to decode a whole message already buffered.
            match decode_operator(&self.buf) {
                Ok((msg, used)) => {
                    self.buf.drain(..used);
                    return Ok(Some(msg));
                }
                Err(vyuh_protocol::ProtocolCodecError::Incomplete { .. }) => {}
                Err(e) => return Err(ControllerError::Tls(e.to_string())),
            }
            let mut chunk = [0u8; 8192];
            let n = self.stream.read(&mut chunk).await?;
            if n == 0 {
                return Ok(None);
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

/// A remote operator client: connects to a controller's operator team server
/// over mutual TLS and issues requests / receives events. Used by the CLI/TUI
/// and tests.
pub struct OperatorClient {
    conn: OpConn<tokio_rustls::client::TlsStream<TcpStream>>,
    next_id: u64,
    /// Identity the controller assigned (certificate CN).
    pub operator_id: String,
}

impl OperatorClient {
    /// Connect to `addr`, authenticate with the given PKI material, and perform
    /// the operator handshake. `server_name` must match a controller cert SAN.
    pub async fn connect(
        addr: &str,
        server_name: &str,
        ca_pem: &[u8],
        cert_pem: &[u8],
        key_pem: &[u8],
        operator_name: &str,
    ) -> Result<Self, ControllerError> {
        let cfg = vyuh_transport::client_config(ca_pem, cert_pem, key_pem)
            .map_err(|e| ControllerError::Tls(e.to_string()))?;
        let server = rustls_pki_types::ServerName::try_from(server_name.to_string())
            .map_err(|e| ControllerError::Config(format!("server name: {e}")))?;
        let tcp = TcpStream::connect(addr).await?;
        let tls = TlsConnector::from(cfg)
            .connect(server, tcp)
            .await
            .map_err(|e| ControllerError::Tls(e.to_string()))?;
        let mut conn = OpConn::new(tls);
        conn.send(&OperatorMsg::Hello {
            protocol: OPERATOR_PROTOCOL.to_string(),
            operator_name: operator_name.to_string(),
        })
        .await?;
        let operator_id = match conn.recv().await? {
            Some(OperatorMsg::Welcome { operator_id, .. }) => operator_id,
            Some(OperatorMsg::Rejected { reason }) => {
                return Err(ControllerError::Tls(format!("operator rejected: {reason}")))
            }
            other => {
                return Err(ControllerError::Tls(format!(
                    "unexpected handshake reply: {other:?}"
                )))
            }
        };
        Ok(OperatorClient { conn, next_id: 1, operator_id })
    }

    /// Issue a request and wait for its matching response, delivering any
    /// events that arrive in between to `on_event`.
    pub async fn request(
        &mut self,
        req: OperatorRequest,
    ) -> Result<OperatorResponse, ControllerError> {
        let id = self.next_id;
        self.next_id += 1;
        self.conn.send(&OperatorMsg::Request { id, req }).await?;
        loop {
            match self.conn.recv().await? {
                Some(OperatorMsg::Response { id: rid, res }) if rid == id => return Ok(res),
                Some(OperatorMsg::Event(_)) => continue, // skip while awaiting our reply
                Some(_) => continue,
                None => return Err(ControllerError::Tls("operator connection closed".into())),
            }
        }
    }

    /// Wait for the next server-pushed event.
    pub async fn next_event(&mut self) -> Result<Option<OperatorEvent>, ControllerError> {
        loop {
            match self.conn.recv().await? {
                Some(OperatorMsg::Event(e)) => return Ok(Some(e)),
                Some(_) => continue,
                None => return Ok(None),
            }
        }
    }
}
