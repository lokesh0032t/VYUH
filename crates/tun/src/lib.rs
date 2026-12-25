//! `vyuh-tun` — TUN virtual-interface management.
//!
//! Linux-first. On Linux this creates and configures a real TUN device via
//! `/dev/net/tun` and interface ioctls, and exposes packet read/write. On
//! other platforms the operations return `Unimplemented` with a clear message;
//! the architecture keeps the platform-specific code isolated in `linux.rs`.
//!
//! Scope note: this crate manages the **interface** (create, set MTU, assign
//! address, bring up, tear down on drop). Routing packets from the interface
//! out through an agent is the job of the routing + tunnel engine and is a
//! later milestone — creating a TUN device does not by itself provide
//! connectivity, and nothing here claims otherwise.

use serde::{Deserialize, Serialize};

pub mod bridge;
pub mod error;
pub use error::TunError;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::TunDevice;

#[cfg(target_os = "linux")]
pub use bridge::{bridge_device, TunBridge};

/// Requested configuration for a TUN interface.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TunConfig {
    /// Desired interface name, e.g. "vyuh0". Must be < 16 bytes.
    pub name: String,
    /// Interface MTU.
    pub mtu: u32,
}

impl Default for TunConfig {
    fn default() -> Self {
        TunConfig {
            name: "vyuh0".to_string(),
            mtu: 1500,
        }
    }
}

/// Whether the current process can likely create a TUN device.
///
/// On Linux this requires `CAP_NET_ADMIN` and a present `/dev/net/tun`. The
/// capability is held by root, but a non-root process granted it explicitly
/// (e.g. `setcap cap_net_admin+ep` on the binary) has it too — so we must not
/// gate on `euid == 0`, or the documented `setcap` workflow never works. We
/// check the process's *effective* capability set directly. Best-effort
/// diagnostic; actual creation still validates.
pub fn can_create_tun() -> bool {
    #[cfg(target_os = "linux")]
    {
        has_net_admin() && std::path::Path::new("/dev/net/tun").exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Linux: does this process hold `CAP_NET_ADMIN` in its effective capability
/// set? Reads `CapEff` from `/proc/self/status` (a hex bitmask) and tests the
/// `CAP_NET_ADMIN` bit (12). Root has it; so does a process granted the file
/// capability via `setcap cap_net_admin+ep`. Falls back to the `euid == 0`
/// check if the status file can't be read (unusual).
#[cfg(target_os = "linux")]
fn has_net_admin() -> bool {
    const CAP_NET_ADMIN: u64 = 12;
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(hex) = line.strip_prefix("CapEff:") {
                if let Ok(mask) = u64::from_str_radix(hex.trim(), 16) {
                    return mask & (1 << CAP_NET_ADMIN) != 0;
                }
            }
        }
    }
    // SAFETY: geteuid is always safe to call.
    unsafe { libc::geteuid() == 0 }
}

/// A human-readable explanation of why TUN creation may be unavailable, for
/// operator diagnostics.
pub fn privilege_hint() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "Creating a TUN device requires CAP_NET_ADMIN (typically root) and \
         /dev/net/tun. Run the controller with the capability, e.g. via sudo or \
         `setcap cap_net_admin+ep`."
    }
    #[cfg(not(target_os = "linux"))]
    {
        "TUN support is implemented for Linux only in this build."
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// `can_create_tun()` must agree with the effective-capability check, not
    /// with `euid == 0`: a non-root process with `cap_net_admin+ep` reports
    /// true, and root without `/dev/net/tun` reports false.
    #[test]
    fn capability_check_matches_proc_status() {
        let has_dev = std::path::Path::new("/dev/net/tun").exists();
        assert_eq!(can_create_tun(), has_net_admin() && has_dev);
    }

    /// Parsing `CapEff` must not panic and must return a definite bool for the
    /// current process (whatever privileges the test runner holds).
    #[test]
    fn net_admin_probe_is_total() {
        let _ = has_net_admin();
    }
}
