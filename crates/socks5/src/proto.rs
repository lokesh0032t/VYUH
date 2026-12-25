//! SOCKS5 protocol constants, address parsing, and reply codes.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::VERSION;

/// Authentication methods (RFC 1928 / RFC 1929).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMethod {
    NoAuth,
    UserPass,
    NoAcceptable,
}

impl AuthMethod {
    pub fn code(self) -> u8 {
        match self {
            AuthMethod::NoAuth => 0x00,
            AuthMethod::UserPass => 0x02,
            AuthMethod::NoAcceptable => 0xFF,
        }
    }
}

/// SOCKS5 command codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Connect,
    Bind,
    UdpAssociate,
}

impl Command {
    pub fn from_code(c: u8) -> Option<Command> {
        match c {
            0x01 => Some(Command::Connect),
            0x02 => Some(Command::Bind),
            0x03 => Some(Command::UdpAssociate),
            _ => None,
        }
    }
}

/// Reply codes returned to the client (RFC 1928 §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Succeeded,
    GeneralFailure,
    ConnectionNotAllowed,
    NetworkUnreachable,
    HostUnreachable,
    ConnectionRefused,
    TtlExpired,
    CommandNotSupported,
    AddressTypeNotSupported,
}

impl Reply {
    pub fn code(self) -> u8 {
        match self {
            Reply::Succeeded => 0x00,
            Reply::GeneralFailure => 0x01,
            Reply::ConnectionNotAllowed => 0x02,
            Reply::NetworkUnreachable => 0x03,
            Reply::HostUnreachable => 0x04,
            Reply::ConnectionRefused => 0x05,
            Reply::TtlExpired => 0x06,
            Reply::CommandNotSupported => 0x07,
            Reply::AddressTypeNotSupported => 0x08,
        }
    }

    /// Map a connect error to the closest SOCKS5 reply code.
    pub fn from_io_error(e: &std::io::Error) -> Reply {
        use std::io::ErrorKind::*;
        match e.kind() {
            ConnectionRefused => Reply::ConnectionRefused,
            TimedOut => Reply::TtlExpired,
            // `NetworkUnreachable`/`HostUnreachable` are unstable ErrorKinds on
            // some toolchains; fall back to HostUnreachable for address-not-
            // found and similar.
            NotFound | AddrNotAvailable => Reply::HostUnreachable,
            _ => Reply::GeneralFailure,
        }
    }
}

/// A SOCKS5 destination address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetAddr {
    Ip(SocketAddr),
    Domain(String, u16),
}

impl TargetAddr {
    pub fn port(&self) -> u16 {
        match self {
            TargetAddr::Ip(sa) => sa.port(),
            TargetAddr::Domain(_, p) => *p,
        }
    }

    /// A `host:port` string suitable for passing to a resolver/dialer.
    pub fn connect_string(&self) -> String {
        match self {
            TargetAddr::Ip(sa) => sa.to_string(),
            TargetAddr::Domain(h, p) => format!("{h}:{p}"),
        }
    }
}

impl std::fmt::Display for TargetAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.connect_string())
    }
}

/// Address-type byte for the request/reply ATYP field.
pub const ATYP_IPV4: u8 = 0x01;
pub const ATYP_DOMAIN: u8 = 0x03;
pub const ATYP_IPV6: u8 = 0x04;

/// Parse the greeting `VER NMETHODS METHODS...`, returning offered method
/// codes. Returns `None` if malformed or not SOCKS5.
pub fn parse_greeting(buf: &[u8]) -> Option<Vec<u8>> {
    if buf.len() < 2 || buf[0] != VERSION {
        return None;
    }
    let n = buf[1] as usize;
    if buf.len() < 2 + n {
        return None;
    }
    Some(buf[2..2 + n].to_vec())
}

/// Parse the fixed part + address of a request/reply body that begins at the
/// ATYP byte. `buf` must start at ATYP. Returns the parsed address and the
/// number of bytes consumed from `buf`.
pub fn parse_address(buf: &[u8]) -> Option<(TargetAddr, usize)> {
    let atyp = *buf.first()?;
    match atyp {
        ATYP_IPV4 => {
            if buf.len() < 1 + 4 + 2 {
                return None;
            }
            let ip = Ipv4Addr::new(buf[1], buf[2], buf[3], buf[4]);
            let port = u16::from_be_bytes([buf[5], buf[6]]);
            Some((TargetAddr::Ip(SocketAddr::new(IpAddr::V4(ip), port)), 7))
        }
        ATYP_IPV6 => {
            if buf.len() < 1 + 16 + 2 {
                return None;
            }
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&buf[1..17]);
            let ip = Ipv6Addr::from(octets);
            let port = u16::from_be_bytes([buf[17], buf[18]]);
            Some((TargetAddr::Ip(SocketAddr::new(IpAddr::V6(ip), port)), 19))
        }
        ATYP_DOMAIN => {
            let len = *buf.get(1)? as usize;
            let end = 2 + len;
            if buf.len() < end + 2 {
                return None;
            }
            let host = std::str::from_utf8(&buf[2..end]).ok()?.to_string();
            let port = u16::from_be_bytes([buf[end], buf[end + 1]]);
            Some((TargetAddr::Domain(host, port), end + 2))
        }
        _ => None,
    }
}

/// Encode an address into reply wire form (ATYP + ADDR + PORT).
pub fn encode_address(addr: &TargetAddr, out: &mut Vec<u8>) {
    match addr {
        TargetAddr::Ip(SocketAddr::V4(sa)) => {
            out.push(ATYP_IPV4);
            out.extend_from_slice(&sa.ip().octets());
            out.extend_from_slice(&sa.port().to_be_bytes());
        }
        TargetAddr::Ip(SocketAddr::V6(sa)) => {
            out.push(ATYP_IPV6);
            out.extend_from_slice(&sa.ip().octets());
            out.extend_from_slice(&sa.port().to_be_bytes());
        }
        TargetAddr::Domain(h, p) => {
            out.push(ATYP_DOMAIN);
            let bytes = h.as_bytes();
            out.push(bytes.len() as u8);
            out.extend_from_slice(bytes);
            out.extend_from_slice(&p.to_be_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_parse() {
        assert_eq!(parse_greeting(&[0x05, 0x01, 0x00]).unwrap(), vec![0x00]);
        assert!(parse_greeting(&[0x04, 0x01, 0x00]).is_none());
    }

    #[test]
    fn parse_ipv4_address() {
        // ATYP=1, 127.0.0.1, port 80
        let buf = [0x01, 127, 0, 0, 1, 0x00, 0x50];
        let (addr, used) = parse_address(&buf).unwrap();
        assert_eq!(used, 7);
        assert_eq!(addr, TargetAddr::Ip("127.0.0.1:80".parse().unwrap()));
    }

    #[test]
    fn parse_domain_address() {
        // ATYP=3, len=11 "example.com", port 443
        let mut buf = vec![0x03, 11];
        buf.extend_from_slice(b"example.com");
        buf.extend_from_slice(&443u16.to_be_bytes());
        let (addr, used) = parse_address(&buf).unwrap();
        assert_eq!(used, buf.len());
        assert_eq!(addr, TargetAddr::Domain("example.com".into(), 443));
    }

    #[test]
    fn parse_ipv6_address() {
        let mut buf = vec![0x04];
        buf.extend_from_slice(&[0u8; 15]);
        buf.push(1); // ::1
        buf.extend_from_slice(&8080u16.to_be_bytes());
        let (addr, used) = parse_address(&buf).unwrap();
        assert_eq!(used, 19);
        assert_eq!(addr, TargetAddr::Ip("[::1]:8080".parse().unwrap()));
    }

    #[test]
    fn address_round_trip() {
        let addr = TargetAddr::Domain("host.local".into(), 1234);
        let mut out = vec![];
        encode_address(&addr, &mut out);
        let (back, used) = parse_address(&out).unwrap();
        assert_eq!(used, out.len());
        assert_eq!(back, addr);
    }

    #[test]
    fn truncated_domain_is_none() {
        let buf = [0x03, 11, b'x', b'y']; // claims 11 bytes, has 2
        assert!(parse_address(&buf).is_none());
    }
}
