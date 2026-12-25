//! Metadata describing agents and their network environment.
//!
//! These structures are reported by the agent at registration and refreshed
//! on demand. They are descriptive only: the controller never treats reported
//! interface data as proof of reachability (see the routing design).

use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Operating system / architecture of an agent host.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Platform {
    /// e.g. "linux", "windows".
    pub os: String,
    /// e.g. "x86_64", "aarch64".
    pub arch: String,
    /// Optional human-readable OS version/distribution string.
    pub version: Option<String>,
}

impl Platform {
    /// Detect the platform of the current build/host.
    pub fn detect() -> Self {
        Platform {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            version: None,
        }
    }
}

/// Metadata about one network interface visible to an agent.
///
/// This is self-reported inventory used to *populate* the route planner with
/// candidate networks. It never, on its own, implies a destination is
/// reachable.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct InterfaceMetadata {
    /// Interface name as seen on the agent host, e.g. "eth0".
    pub name: String,
    /// Assigned addresses (with prefix length), e.g. 10.0.5.3/24.
    pub addresses: Vec<CidrAddr>,
    /// Whether the agent reported the interface as administratively up.
    pub is_up: bool,
    /// Whether this is a loopback interface.
    pub is_loopback: bool,
    /// MTU if known.
    pub mtu: Option<u32>,
}

/// An IP address with a prefix length (CIDR).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CidrAddr {
    pub addr: IpAddr,
    pub prefix_len: u8,
}

/// The full metadata bundle an agent reports at registration.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AgentMetadata {
    pub hostname: String,
    pub platform: Platform,
    /// The agent build version string (CARGO_PKG_VERSION of the agent build).
    pub agent_version: String,
    pub interfaces: Vec<InterfaceMetadata>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_detect_is_populated() {
        let p = Platform::detect();
        assert!(!p.os.is_empty());
        assert!(!p.arch.is_empty());
    }
}
