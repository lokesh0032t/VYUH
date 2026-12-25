//! Linux TUN device implementation via `/dev/net/tun` and interface ioctls.
//!
//! Kept deliberately small and self-contained. The device is non-persistent:
//! dropping [`TunDevice`] closes the file descriptor, which removes the
//! interface — so cleanup on shutdown is automatic.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::net::Ipv4Addr;

use crate::error::TunError;
use crate::TunConfig;

const IFNAMSIZ: usize = 16;
const IFREQ_SIZE: usize = 40;

// ioctl request codes (Linux, asm-generic).
const TUNSETIFF: libc::c_ulong = 0x400454ca;
const SIOCSIFADDR: libc::c_ulong = 0x8916;
const SIOCSIFNETMASK: libc::c_ulong = 0x891c;
const SIOCGIFFLAGS: libc::c_ulong = 0x8913;
const SIOCSIFFLAGS: libc::c_ulong = 0x8914;
const SIOCSIFMTU: libc::c_ulong = 0x8922;

// Interface flags.
const IFF_TUN: u16 = 0x0001;
const IFF_NO_PI: u16 = 0x1000;
const IFF_UP: u16 = 0x0001;
const IFF_RUNNING: u16 = 0x0040;

/// A Linux TUN device. Non-persistent: removed when dropped.
pub struct TunDevice {
    fd: OwnedFd,
    name: String,
    mtu: u32,
}

impl TunDevice {
    /// Create and configure a TUN device per `config` (no address assigned
    /// yet). Requires `CAP_NET_ADMIN`.
    pub fn create(config: &TunConfig) -> Result<TunDevice, TunError> {
        validate_name(&config.name)?;
        if !crate::can_create_tun() {
            return Err(TunError::Privilege(crate::privilege_hint().to_string()));
        }

        // Open the clone device.
        let path = b"/dev/net/tun\0";
        // SAFETY: path is a valid NUL-terminated C string; O_RDWR is valid.
        let raw = unsafe { libc::open(path.as_ptr() as *const libc::c_char, libc::O_RDWR) };
        if raw < 0 {
            return Err(TunError::Io(std::io::Error::last_os_error()));
        }
        // SAFETY: `raw` is a freshly-opened, owned fd.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        // TUNSETIFF to create the interface.
        let mut req = ifreq_with_name(&config.name);
        let flags = IFF_TUN | IFF_NO_PI;
        req[16..18].copy_from_slice(&flags.to_ne_bytes());
        ioctl(fd.as_raw_fd(), TUNSETIFF, &mut req, "TUNSETIFF")?;

        // The kernel writes the assigned name back into the request.
        let actual_name = name_from_ifreq(&req);

        let dev = TunDevice {
            fd,
            name: actual_name,
            mtu: config.mtu,
        };
        dev.set_mtu(config.mtu)?;
        Ok(dev)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn mtu(&self) -> u32 {
        self.mtu
    }

    pub fn set_mtu(&self, mtu: u32) -> Result<(), TunError> {
        with_inet_socket(|sock| {
            let mut req = ifreq_with_name(&self.name);
            req[16..20].copy_from_slice(&(mtu as libc::c_int).to_ne_bytes());
            ioctl(sock, SIOCSIFMTU, &mut req, "SIOCSIFMTU")
        })
    }

    /// Assign an IPv4 address and netmask to the interface.
    pub fn set_ipv4(&self, addr: Ipv4Addr, netmask: Ipv4Addr) -> Result<(), TunError> {
        with_inet_socket(|sock| {
            let mut req = ifreq_with_name(&self.name);
            write_sockaddr_in(&mut req, addr);
            ioctl(sock, SIOCSIFADDR, &mut req, "SIOCSIFADDR")?;

            let mut req2 = ifreq_with_name(&self.name);
            write_sockaddr_in(&mut req2, netmask);
            ioctl(sock, SIOCSIFNETMASK, &mut req2, "SIOCSIFNETMASK")
        })
    }

    /// Bring the interface up (sets `IFF_UP | IFF_RUNNING`).
    pub fn set_up(&self) -> Result<(), TunError> {
        with_inet_socket(|sock| {
            let mut req = ifreq_with_name(&self.name);
            ioctl(sock, SIOCGIFFLAGS, &mut req, "SIOCGIFFLAGS")?;
            let mut flags = u16::from_ne_bytes([req[16], req[17]]);
            flags |= IFF_UP | IFF_RUNNING;
            req[16..18].copy_from_slice(&flags.to_ne_bytes());
            ioctl(sock, SIOCSIFFLAGS, &mut req, "SIOCSIFFLAGS")
        })
    }

    /// Set or clear non-blocking mode (`O_NONBLOCK`) on the device fd. In
    /// non-blocking mode [`read_packet`](Self::read_packet) returns
    /// `WouldBlock` when no packet is queued, which lets a reader poll for
    /// readability and stay cancellable.
    pub fn set_nonblocking(&self, nonblocking: bool) -> std::io::Result<()> {
        let fd = self.fd.as_raw_fd();
        // SAFETY: fd is valid and owned; F_GETFL/F_SETFL take/return int flags.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let new = if nonblocking {
            flags | libc::O_NONBLOCK
        } else {
            flags & !libc::O_NONBLOCK
        };
        // SAFETY: fd valid; new is a valid flag set derived from F_GETFL.
        if unsafe { libc::fcntl(fd, libc::F_SETFL, new) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Read one packet from the interface (blocking unless the fd is set
    /// non-blocking). Returns the number of bytes read into `buf`.
    pub fn read_packet(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        // SAFETY: fd is valid and owned; buf is a valid writable slice.
        let n = unsafe {
            libc::read(
                self.fd.as_raw_fd(),
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        if n < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    /// Write one packet to the interface (blocking). Returns bytes written.
    pub fn write_packet(&self, buf: &[u8]) -> std::io::Result<usize> {
        // SAFETY: fd is valid and owned; buf is a valid readable slice.
        let n = unsafe {
            libc::write(
                self.fd.as_raw_fd(),
                buf.as_ptr() as *const libc::c_void,
                buf.len(),
            )
        };
        if n < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }
}

impl AsRawFd for TunDevice {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

fn validate_name(name: &str) -> Result<(), TunError> {
    if name.is_empty() || name.len() >= IFNAMSIZ {
        return Err(TunError::InvalidName(format!(
            "'{name}' must be 1..{} bytes",
            IFNAMSIZ - 1
        )));
    }
    if name.contains('\0') {
        return Err(TunError::InvalidName("contains NUL".into()));
    }
    Ok(())
}

fn ifreq_with_name(name: &str) -> [u8; IFREQ_SIZE] {
    let mut req = [0u8; IFREQ_SIZE];
    let bytes = name.as_bytes();
    let n = bytes.len().min(IFNAMSIZ - 1);
    req[..n].copy_from_slice(&bytes[..n]);
    req
}

fn name_from_ifreq(req: &[u8; IFREQ_SIZE]) -> String {
    let end = req[..IFNAMSIZ]
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(IFNAMSIZ);
    String::from_utf8_lossy(&req[..end]).into_owned()
}

fn write_sockaddr_in(req: &mut [u8; IFREQ_SIZE], addr: Ipv4Addr) {
    // sockaddr_in in the ifreq union, starting at offset 16:
    // sin_family (u16), sin_port (u16), sin_addr (4 bytes), padding.
    req[16..18].copy_from_slice(&(libc::AF_INET as u16).to_ne_bytes());
    req[18..20].copy_from_slice(&0u16.to_be_bytes()); // port 0
    req[20..24].copy_from_slice(&addr.octets());
}

fn ioctl(
    fd: RawFd,
    request: libc::c_ulong,
    req: &mut [u8; IFREQ_SIZE],
    op: &'static str,
) -> Result<(), TunError> {
    // SAFETY: fd is valid; req is a correctly-sized ifreq buffer; the request
    // code matches the buffer layout used above.
    let rc = unsafe { libc::ioctl(fd, request, req.as_mut_ptr()) };
    if rc < 0 {
        Err(TunError::Ioctl {
            op,
            source: std::io::Error::last_os_error(),
        })
    } else {
        Ok(())
    }
}

fn with_inet_socket<F>(f: F) -> Result<(), TunError>
where
    F: FnOnce(RawFd) -> Result<(), TunError>,
{
    // SAFETY: standard socket creation.
    let sock = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
    if sock < 0 {
        return Err(TunError::Io(std::io::Error::last_os_error()));
    }
    let result = f(sock);
    // SAFETY: sock is a valid fd we own here.
    unsafe { libc::close(sock) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_validation() {
        assert!(validate_name("vyuh0").is_ok());
        assert!(validate_name("").is_err());
        assert!(validate_name("this_name_is_way_too_long").is_err());
    }

    #[test]
    fn ifreq_name_round_trip() {
        let req = ifreq_with_name("vyuh7");
        assert_eq!(name_from_ifreq(&req), "vyuh7");
    }

    // Device-creation tests live in tests/device.rs because they require
    // CAP_NET_ADMIN and are skipped gracefully when unavailable.
}
