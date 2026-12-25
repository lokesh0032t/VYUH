//! The egress abstraction.
//!
//! A [`Connector`] turns a requested [`TargetAddr`] into a byte stream to the
//! destination. The SOCKS5 server is written entirely against this trait so
//! the same code serves a local-egress proxy today and an agent-tunneled
//! proxy in a later milestone.

use std::net::SocketAddr;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UdpSocket};

use crate::proto::TargetAddr;

/// A duplex byte stream to an upstream destination.
pub trait Upstream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Upstream for T {}

/// Establishes connections to targets on behalf of the SOCKS5 server.
#[async_trait]
pub trait Connector: Send + Sync + 'static {
    /// Connect to `target`, returning the upstream stream or an I/O error
    /// (which the server maps to a SOCKS5 reply code).
    async fn connect(&self, target: &TargetAddr) -> std::io::Result<Box<dyn Upstream>>;
}

/// Connects directly from the host running the server. Domain targets are
/// resolved by the host resolver via Tokio.
#[derive(Clone, Default)]
pub struct DirectConnector;

#[async_trait]
impl Connector for DirectConnector {
    async fn connect(&self, target: &TargetAddr) -> std::io::Result<Box<dyn Upstream>> {
        let stream = TcpStream::connect(target.connect_string()).await?;
        stream.set_nodelay(true).ok();
        Ok(Box::new(stream))
    }
}

/// A single UDP egress endpoint for one client association, able to send to and
/// receive from many targets (UDP ASSOCIATE forwards per-datagram destinations).
#[async_trait]
pub trait UdpEgress: Send + Sync {
    /// Send one datagram to `target`.
    async fn send_to(&self, data: &[u8], target: &TargetAddr) -> std::io::Result<()>;
    /// Receive one datagram, returning its payload length and source address.
    async fn recv_from(&self, buf: &mut [u8]) -> std::io::Result<(usize, SocketAddr)>;
}

/// Opens UDP egress endpoints on behalf of the SOCKS5 server's UDP ASSOCIATE
/// handler. Mirrors [`Connector`] for the UDP path, so the same server serves a
/// local-egress proxy and (in a later milestone) an agent-tunneled proxy.
#[async_trait]
pub trait UdpConnector: Send + Sync + 'static {
    async fn open(&self) -> std::io::Result<Box<dyn UdpEgress>>;
}

/// UDP egress directly from the host running the server.
#[derive(Clone, Default)]
pub struct DirectUdpConnector;

/// A host-local UDP socket used as egress. Domain targets are resolved with the
/// Tokio resolver on first send.
struct DirectUdpEgress {
    sock: UdpSocket,
}

#[async_trait]
impl UdpConnector for DirectUdpConnector {
    async fn open(&self) -> std::io::Result<Box<dyn UdpEgress>> {
        let sock = UdpSocket::bind("0.0.0.0:0").await?;
        Ok(Box::new(DirectUdpEgress { sock }))
    }
}

#[async_trait]
impl UdpEgress for DirectUdpEgress {
    async fn send_to(&self, data: &[u8], target: &TargetAddr) -> std::io::Result<()> {
        // `send_to` resolves a `host:port` string via the Tokio resolver.
        self.sock.send_to(data, target.connect_string()).await?;
        Ok(())
    }

    async fn recv_from(&self, buf: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        self.sock.recv_from(buf).await
    }
}
