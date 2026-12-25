//! HTTP proxy request parsing and response construction for the `CONNECT`
//! method (RFC 9110 §9.3.6).

use std::fmt;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use vyuh_socks5::TargetAddr;

/// Maximum size of the request-header block the server will buffer before
/// rejecting the request. CONNECT request heads are tiny; this cap only guards
/// against a client that never sends the terminating blank line.
pub const MAX_HEADER_BYTES: usize = 16 * 1024;

/// A parsed HTTP request head (request line + header fields), up to but not
/// including the terminating blank line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestHead {
    /// The request method, e.g. `CONNECT` (preserved as sent).
    pub method: String,
    /// The request target. For `CONNECT` this is the authority form
    /// `host:port`.
    pub target: String,
    /// The HTTP version token, e.g. `HTTP/1.1`.
    pub version: String,
    /// Header fields as `(name, value)` pairs, names preserved as sent.
    pub headers: Vec<(String, String)>,
}

impl RequestHead {
    /// Look up a header value case-insensitively (HTTP field names are
    /// case-insensitive, RFC 9110 §5.1). Returns the first match.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// True if this is a `CONNECT` request (method compared case-insensitively,
    /// though RFC methods are case-sensitive tokens and clients send uppercase).
    pub fn is_connect(&self) -> bool {
        self.method.eq_ignore_ascii_case("CONNECT")
    }

    /// Validate `Proxy-Authorization: Basic <base64(user:pass)>` against the
    /// supplied credential map. Returns false if the header is absent, not
    /// Basic, undecodable, or the credentials do not match.
    pub fn check_basic_auth(&self, users: &std::collections::HashMap<String, String>) -> bool {
        let Some(value) = self.header("proxy-authorization") else {
            return false;
        };
        let Some(b64) = value
            .trim()
            .strip_prefix("Basic ")
            .or_else(|| value.trim().strip_prefix("basic "))
        else {
            return false;
        };
        let Some(decoded) = base64_decode(b64.trim()) else {
            return false;
        };
        let Ok(creds) = std::str::from_utf8(&decoded) else {
            return false;
        };
        let Some((user, pass)) = creds.split_once(':') else {
            return false;
        };
        users.get(user).map(|stored| stored == pass).unwrap_or(false)
    }
}

/// Reasons [`parse_head`] can reject a request-header block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The byte slice does not contain a complete header block (no `\r\n\r\n`).
    Incomplete,
    /// The head was present but structurally invalid.
    Malformed(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Incomplete => write!(f, "incomplete request head"),
            ParseError::Malformed(m) => write!(f, "malformed request head: {m}"),
        }
    }
}

/// Return the index just past the end of the header block (`\r\n\r\n`), or
/// `None` if the terminator is not present in `buf`.
pub fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

/// Parse a complete request-header block beginning at the request line and
/// ending with the blank line. `buf` may include bytes beyond the terminator;
/// they are ignored (for CONNECT there is no message body — anything after is
/// the start of the tunnelled payload and must not be consumed here).
pub fn parse_head(buf: &[u8]) -> Result<RequestHead, ParseError> {
    let end = find_header_end(buf).ok_or(ParseError::Incomplete)?;
    // The head (and only the head) must be valid UTF-8 / ASCII text.
    let text = std::str::from_utf8(&buf[..end])
        .map_err(|_| ParseError::Malformed("non-UTF-8 bytes in header block".into()))?;

    let mut lines = text.split("\r\n");
    let request_line = lines
        .next()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| ParseError::Malformed("empty request line".into()))?;

    // request-line = method SP request-target SP HTTP-version
    let mut parts = request_line.splitn(3, ' ');
    let method = parts
        .next()
        .ok_or_else(|| ParseError::Malformed("missing method".into()))?;
    let target = parts
        .next()
        .ok_or_else(|| ParseError::Malformed("missing request target".into()))?;
    let version = parts
        .next()
        .ok_or_else(|| ParseError::Malformed("missing HTTP version".into()))?;
    if method.is_empty() || target.is_empty() || version.is_empty() {
        return Err(ParseError::Malformed("empty request-line field".into()));
    }
    if !version.starts_with("HTTP/") {
        return Err(ParseError::Malformed(format!("bad HTTP version {version:?}")));
    }

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break; // the blank line terminates the head
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| ParseError::Malformed(format!("header without ':' : {line:?}")))?;
        if name.is_empty() {
            return Err(ParseError::Malformed("empty header name".into()));
        }
        headers.push((name.trim().to_string(), value.trim().to_string()));
    }

    Ok(RequestHead {
        method: method.to_string(),
        target: target.to_string(),
        version: version.to_string(),
        headers,
    })
}

/// Parse a CONNECT authority-form target (`host:port`) into a [`TargetAddr`].
///
/// Accepts `127.0.0.1:443`, `[2001:db8::1]:443`, and `example.com:443`.
/// Returns `None` for anything missing a port, with a zero port, or otherwise
/// malformed.
pub fn parse_authority(s: &str) -> Option<TargetAddr> {
    // IPv6 literal in brackets: [addr]:port
    if let Some(rest) = s.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = &rest[..close];
        let port = rest[close + 1..].strip_prefix(':')?;
        let port: u16 = port.parse().ok()?;
        if port == 0 {
            return None;
        }
        let ip: Ipv6Addr = host.parse().ok()?;
        return Some(TargetAddr::Ip(SocketAddr::new(IpAddr::V6(ip), port)));
    }

    let (host, port) = s.rsplit_once(':')?;
    if host.is_empty() {
        return None;
    }
    let port: u16 = port.parse().ok()?;
    if port == 0 {
        return None;
    }
    match host.parse::<IpAddr>() {
        Ok(ip) => Some(TargetAddr::Ip(SocketAddr::new(ip, port))),
        Err(_) => Some(TargetAddr::Domain(host.to_string(), port)),
    }
}

/// HTTP responses the proxy sends to its client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// 200 — tunnel established; relay begins.
    Established,
    /// 400 — the request head could not be parsed.
    BadRequest,
    /// 405 — a method other than CONNECT was requested.
    MethodNotAllowed,
    /// 407 — proxy authentication is required or failed.
    ProxyAuthRequired,
    /// 502 — the upstream connection could not be established.
    BadGateway,
    /// 504 — the upstream connection timed out.
    GatewayTimeout,
}

impl Status {
    /// Numeric status code.
    pub fn code(self) -> u16 {
        match self {
            Status::Established => 200,
            Status::BadRequest => 400,
            Status::MethodNotAllowed => 405,
            Status::ProxyAuthRequired => 407,
            Status::BadGateway => 502,
            Status::GatewayTimeout => 504,
        }
    }

    /// Reason phrase.
    pub fn reason(self) -> &'static str {
        match self {
            Status::Established => "Connection Established",
            Status::BadRequest => "Bad Request",
            Status::MethodNotAllowed => "Method Not Allowed",
            Status::ProxyAuthRequired => "Proxy Authentication Required",
            Status::BadGateway => "Bad Gateway",
            Status::GatewayTimeout => "Gateway Timeout",
        }
    }

    /// Map an egress connect error to the closest status code.
    pub fn from_io_error(e: &std::io::Error) -> Status {
        match e.kind() {
            std::io::ErrorKind::TimedOut => Status::GatewayTimeout,
            _ => Status::BadGateway,
        }
    }

    /// The full HTTP/1.1 response (status line, headers, blank line) as bytes.
    pub fn response_bytes(self) -> Vec<u8> {
        let mut r = format!("HTTP/1.1 {} {}\r\n", self.code(), self.reason());
        match self {
            Status::Established => {
                // A successful CONNECT has no body and no Content-Length; the
                // connection becomes a raw tunnel after the blank line.
            }
            Status::MethodNotAllowed => {
                r.push_str("Allow: CONNECT\r\n");
                r.push_str("Content-Length: 0\r\n");
                r.push_str("Connection: close\r\n");
            }
            Status::ProxyAuthRequired => {
                r.push_str("Proxy-Authenticate: Basic realm=\"vyuh\"\r\n");
                r.push_str("Content-Length: 0\r\n");
                r.push_str("Connection: close\r\n");
            }
            _ => {
                r.push_str("Content-Length: 0\r\n");
                r.push_str("Connection: close\r\n");
            }
        }
        r.push_str("\r\n");
        r.into_bytes()
    }
}

/// Decode standard-alphabet base64 (RFC 4648) with optional `=` padding.
/// Returns `None` on any invalid character or length.
fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let bytes: &[u8] = bytes.strip_suffix(b"==").unwrap_or_else(|| {
        bytes.strip_suffix(b"=").unwrap_or(&bytes)
    });
    if bytes.is_empty() {
        return Some(Vec::new());
    }

    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut nbits = 0u32;
    for &c in bytes {
        let v = val(c)? as u32;
        acc = (acc << 6) | v;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn head(raw: &str) -> RequestHead {
        parse_head(raw.as_bytes()).unwrap()
    }

    #[test]
    fn parse_connect_request() {
        let h = head("CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nUser-Agent: curl/8\r\n\r\n");
        assert_eq!(h.method, "CONNECT");
        assert!(h.is_connect());
        assert_eq!(h.target, "example.com:443");
        assert_eq!(h.version, "HTTP/1.1");
        assert_eq!(h.header("host"), Some("example.com:443"));
        assert_eq!(h.header("USER-AGENT"), Some("curl/8"));
        assert_eq!(h.header("missing"), None);
    }

    #[test]
    fn parse_non_connect_method() {
        let h = head("GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n");
        assert_eq!(h.method, "GET");
        assert!(!h.is_connect());
    }

    #[test]
    fn find_header_end_requires_blank_line() {
        assert!(find_header_end(b"CONNECT a:1 HTTP/1.1\r\n").is_none());
        let buf = b"CONNECT a:1 HTTP/1.1\r\n\r\nEXTRA";
        let end = find_header_end(buf).unwrap();
        assert_eq!(&buf[..end], b"CONNECT a:1 HTTP/1.1\r\n\r\n");
    }

    #[test]
    fn parse_incomplete_is_flagged() {
        assert_eq!(
            parse_head(b"CONNECT a:1 HTTP/1.1\r\n"),
            Err(ParseError::Incomplete)
        );
    }

    #[test]
    fn parse_rejects_malformed_request_line() {
        assert!(matches!(
            parse_head(b"CONNECT\r\n\r\n"),
            Err(ParseError::Malformed(_))
        ));
        assert!(matches!(
            parse_head(b"CONNECT a:1 FTP/1.0\r\n\r\n"),
            Err(ParseError::Malformed(_))
        ));
        assert!(matches!(
            parse_head(b"CONNECT a:1 HTTP/1.1\r\nbadheader\r\n\r\n"),
            Err(ParseError::Malformed(_))
        ));
    }

    #[test]
    fn authority_ipv4_domain_ipv6() {
        assert_eq!(
            parse_authority("127.0.0.1:8080"),
            Some(TargetAddr::Ip("127.0.0.1:8080".parse().unwrap()))
        );
        assert_eq!(
            parse_authority("example.com:443"),
            Some(TargetAddr::Domain("example.com".into(), 443))
        );
        assert_eq!(
            parse_authority("[2001:db8::1]:443"),
            Some(TargetAddr::Ip("[2001:db8::1]:443".parse().unwrap()))
        );
    }

    #[test]
    fn authority_rejects_bad_forms() {
        assert_eq!(parse_authority("example.com"), None); // no port
        assert_eq!(parse_authority("example.com:0"), None); // zero port
        assert_eq!(parse_authority("example.com:nope"), None); // non-numeric
        assert_eq!(parse_authority(":443"), None); // no host
        assert_eq!(parse_authority("[bad]:443"), None); // bad ipv6
    }

    #[test]
    fn responses_have_correct_status_lines() {
        let got = String::from_utf8(Status::Established.response_bytes()).unwrap();
        assert_eq!(got, "HTTP/1.1 200 Connection Established\r\n\r\n");

        let m = String::from_utf8(Status::MethodNotAllowed.response_bytes()).unwrap();
        assert!(m.starts_with("HTTP/1.1 405 Method Not Allowed\r\n"));
        assert!(m.contains("Allow: CONNECT\r\n"));

        let a = String::from_utf8(Status::ProxyAuthRequired.response_bytes()).unwrap();
        assert!(a.starts_with("HTTP/1.1 407 Proxy Authentication Required\r\n"));
        assert!(a.contains("Proxy-Authenticate: Basic"));

        assert!(String::from_utf8(Status::BadRequest.response_bytes())
            .unwrap()
            .starts_with("HTTP/1.1 400 Bad Request\r\n"));
        assert!(String::from_utf8(Status::BadGateway.response_bytes())
            .unwrap()
            .starts_with("HTTP/1.1 502 Bad Gateway\r\n"));
    }

    #[test]
    fn connect_error_maps_to_5xx() {
        use std::io::{Error, ErrorKind};
        assert_eq!(
            Status::from_io_error(&Error::new(ErrorKind::TimedOut, "x")),
            Status::GatewayTimeout
        );
        assert_eq!(
            Status::from_io_error(&Error::new(ErrorKind::ConnectionRefused, "x")),
            Status::BadGateway
        );
    }

    #[test]
    fn basic_auth_round_trip() {
        // base64("operator:s3cret") = b3BlcmF0b3I6czNjcmV0
        let mut users = HashMap::new();
        users.insert("operator".to_string(), "s3cret".to_string());

        let ok = head("CONNECT a:1 HTTP/1.1\r\nProxy-Authorization: Basic b3BlcmF0b3I6czNjcmV0\r\n\r\n");
        assert!(ok.check_basic_auth(&users));

        // Wrong password.
        let bad = head("CONNECT a:1 HTTP/1.1\r\nProxy-Authorization: Basic b3BlcmF0b3I6d3Jvbmc=\r\n\r\n");
        assert!(!bad.check_basic_auth(&users));

        // Missing header.
        let none = head("CONNECT a:1 HTTP/1.1\r\n\r\n");
        assert!(!none.check_basic_auth(&users));
    }

    #[test]
    fn base64_decodes_known_vectors() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
        assert_eq!(base64_decode("Zm9v").unwrap(), b"foo");
        assert_eq!(base64_decode("dXNlcjpwYXNz").unwrap(), b"user:pass");
        assert!(base64_decode("not base64!").is_none());
    }
}
