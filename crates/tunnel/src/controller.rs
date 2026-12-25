//! Controller-side bridge: a [`vyuh_socks5::Connector`] that egresses each
//! SOCKS5 `CONNECT` through a tunnel to a remote agent.
//!
//! This is the payoff of the engine: the existing SOCKS5 server, unchanged,
//! gains remote egress simply by being constructed with a [`TunnelConnector`]
//! instead of the local `DirectConnector`.

use std::io;
use std::net::SocketAddr;

use async_trait::async_trait;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::sync::Mutex;
use vyuh_core::TunnelId;
use vyuh_socks5::{Connector, TargetAddr, UdpConnector, UdpEgress, Upstream};

use crate::agent::UDP_DEST;
use crate::mux::MuxHandle;
use crate::stream::TunnelStream;
use crate::udp_frame::{read_frame, write_frame};

/// Opens SOCKS5 upstream connections as logical streams through an agent
/// tunnel.
#[derive(Clone)]
pub struct TunnelConnector {
    handle: MuxHandle,
    tunnel_id: TunnelId,
}

impl TunnelConnector {
    pub fn new(handle: MuxHandle, tunnel_id: TunnelId) -> Self {
        TunnelConnector { handle, tunnel_id }
    }
}

#[async_trait]
impl Connector for TunnelConnector {
    async fn connect(&self, target: &TargetAddr) -> io::Result<Box<dyn Upstream>> {
        let stream = self
            .handle
            .open_stream(self.tunnel_id, target.connect_string())
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        Ok(Box::new(stream))
    }
}

/// Opens UDP egress associations as logical streams through an agent tunnel, so
/// the SOCKS5 server's UDP ASSOCIATE relays datagrams through the remote agent.
#[derive(Clone)]
pub struct TunnelUdpConnector {
    handle: MuxHandle,
    tunnel_id: TunnelId,
}

impl TunnelUdpConnector {
    pub fn new(handle: MuxHandle, tunnel_id: TunnelId) -> Self {
        TunnelUdpConnector { handle, tunnel_id }
    }
}

#[async_trait]
impl UdpConnector for TunnelUdpConnector {
    async fn open(&self) -> io::Result<Box<dyn UdpEgress>> {
        let stream = self
            .handle
            .open_stream(self.tunnel_id, UDP_DEST)
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let (rd, wr) = tokio::io::split(stream);
        Ok(Box::new(TunnelUdpEgress {
            rd: Mutex::new(rd),
            wr: Mutex::new(wr),
        }))
    }
}

/// One UDP association's egress: datagrams framed over a single tunnel stream.
/// `send_to` and `recv_from` are driven concurrently by the SOCKS5 relay loop,
/// so the read and write halves sit behind independent mutexes.
struct TunnelUdpEgress {
    rd: Mutex<ReadHalf<TunnelStream>>,
    wr: Mutex<WriteHalf<TunnelStream>>,
}

#[async_trait]
impl UdpEgress for TunnelUdpEgress {
    async fn send_to(&self, data: &[u8], target: &TargetAddr) -> io::Result<()> {
        let mut w = self.wr.lock().await;
        write_frame(&mut *w, target, data).await
    }

    async fn recv_from(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let (src, payload) = {
            let mut r = self.rd.lock().await;
            read_frame(&mut *r).await?
        };
        let n = payload.len().min(buf.len());
        buf[..n].copy_from_slice(&payload[..n]);
        let addr = match src {
            TargetAddr::Ip(sa) => sa,
            // The agent frames replies with the resolved IP source; a domain
            // here is unexpected, but keep the port so the relay can proceed.
            TargetAddr::Domain(_, p) => SocketAddr::new(std::net::Ipv4Addr::UNSPECIFIED.into(), p),
        };
        Ok((n, addr))
    }
}
