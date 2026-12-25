//! `vyuh-routing` — route model and conflict detection (skeleton).
//!
//! Distinguishes application-configured routes from OS-installed routes and
//! from verified-reachable destinations. Route *installation* into the OS is
//! a later, privilege-gated milestone and is not implemented here. The CIDR
//! overlap logic below is real and unit-tested because conflict detection
//! must be correct before any route is ever installed.

pub mod manager;
pub use manager::{InstallState, ManagedRoute, OsRoute, RouteBackend, RouteError, RouteManager};

#[cfg(target_os = "linux")]
pub mod netlink;
#[cfg(target_os = "linux")]
pub use netlink::NetlinkBackend;

use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use vyuh_core::AgentId;

/// A route the operator has configured in Vyuh (not necessarily installed in
/// the OS, and not necessarily reachable).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfiguredRoute {
    pub network: Ipv4Addr,
    pub prefix_len: u8,
    /// The agent that would serve as egress for this network.
    pub via_agent: AgentId,
}

/// The verification status of a route — kept strictly separate from whether
/// it is configured or OS-installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReachStatus {
    Unknown,
    Verified,
    Unreachable,
}

/// Return true if two IPv4 CIDR networks overlap.
pub fn cidr_overlaps(a: Ipv4Addr, a_len: u8, b: Ipv4Addr, b_len: u8) -> bool {
    let shortest = a_len.min(b_len);
    mask(a, shortest) == mask(b, shortest)
}

fn mask(addr: Ipv4Addr, len: u8) -> u32 {
    let bits = u32::from(addr);
    if len == 0 {
        0
    } else {
        let m = u32::MAX << (32 - len as u32);
        bits & m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supernet_contains_subnet() {
        // 10.0.0.0/8 overlaps 10.1.2.0/24
        assert!(cidr_overlaps(
            Ipv4Addr::new(10, 0, 0, 0),
            8,
            Ipv4Addr::new(10, 1, 2, 0),
            24
        ));
    }

    #[test]
    fn disjoint_networks_do_not_overlap() {
        assert!(!cidr_overlaps(
            Ipv4Addr::new(10, 0, 0, 0),
            8,
            Ipv4Addr::new(192, 168, 1, 0),
            24
        ));
    }
}
