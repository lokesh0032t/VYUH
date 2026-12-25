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
/// On Linux this requires `CAP_NET_ADMIN` (commonly root) and a present
/// `/dev/net/tun`. Best-effort diagnostic; actual creation still validates.
pub fn can_create_tun() -> bool {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: geteuid is always safe to call.
        let is_root = unsafe { libc::geteuid() == 0 };
        is_root && std::path::Path::new("/dev/net/tun").exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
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
