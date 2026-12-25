//! Datagram-over-stream framing for UDP egress through an agent.
//!
//! A UDP association is carried on a single mux [`TunnelStream`](crate::stream::TunnelStream).
//! Each datagram is framed as its SOCKS5-style address (ATYP + ADDR + PORT),
//! a 2-byte big-endian length, then the payload. Controller→agent frames carry
//! the *target* address; agent→controller frames carry the *source* (replying)
//! address, so the controller can build the SOCKS5 UDP reply header.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use vyuh_socks5::proto::{encode_address, parse_address, ATYP_DOMAIN, ATYP_IPV4, ATYP_IPV6};
use vyuh_socks5::TargetAddr;

/// Largest datagram payload we carry (defensive bound on a framed length).
pub const MAX_DATAGRAM: usize = 64 * 1024;

/// Read one framed datagram: address, then `u16` length, then payload.
pub async fn read_frame<R>(r: &mut R) -> io::Result<(TargetAddr, Vec<u8>)>
where
    R: AsyncRead + Unpin,
{
    let atyp = r.read_u8().await?;
    let mut head = vec![atyp];
    match atyp {
        ATYP_IPV4 => {
            let mut b = [0u8; 6]; // 4 addr + 2 port
            r.read_exact(&mut b).await?;
            head.extend_from_slice(&b);
        }
        ATYP_IPV6 => {
            let mut b = [0u8; 18]; // 16 addr + 2 port
            r.read_exact(&mut b).await?;
            head.extend_from_slice(&b);
        }
        ATYP_DOMAIN => {
            let len = r.read_u8().await?;
            head.push(len);
            let mut b = vec![0u8; len as usize + 2]; // host + 2 port
            r.read_exact(&mut b).await?;
            head.extend_from_slice(&b);
        }
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "bad udp frame atyp")),
    }
    let (addr, _used) = parse_address(&head)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad udp frame address"))?;

    let len = r.read_u16().await? as usize;
    if len > MAX_DATAGRAM {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "udp frame too large"));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).await?;
    Ok((addr, payload))
}

/// Write one framed datagram.
pub async fn write_frame<W>(w: &mut W, addr: &TargetAddr, payload: &[u8]) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let mut out = Vec::with_capacity(payload.len() + 22);
    encode_address(addr, &mut out);
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    out.extend_from_slice(payload);
    w.write_all(&out).await
}
