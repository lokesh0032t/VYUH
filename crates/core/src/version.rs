//! Protocol version negotiation.
//!
//! The controller and agent exchange their protocol versions during the
//! handshake. We use a small explicit struct rather than a raw integer so the
//! compatibility policy lives in one place and is unit-tested.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The protocol version this build speaks.
pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion { major: 1, minor: 1 };

/// A protocol version. `major` changes are breaking; `minor` changes are
/// additive and backward compatible within the same `major`.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolVersion {
    pub major: u16,
    pub minor: u16,
}

impl ProtocolVersion {
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Decide whether a peer speaking `other` can interoperate with us.
    ///
    /// Policy: the `major` versions must match exactly. A difference in
    /// `minor` is tolerated (the newer side must degrade gracefully), but is
    /// reported so the operator can be warned about reduced functionality.
    pub fn compatibility(&self, other: &ProtocolVersion) -> VersionCompatibility {
        if self.major != other.major {
            VersionCompatibility::Incompatible
        } else if self.minor == other.minor {
            VersionCompatibility::Exact
        } else {
            VersionCompatibility::Degraded {
                local_minor: self.minor,
                peer_minor: other.minor,
            }
        }
    }
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl fmt::Debug for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}", self.major, self.minor)
    }
}

/// Outcome of comparing two protocol versions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VersionCompatibility {
    /// Identical versions.
    Exact,
    /// Same major, differing minor. Interoperable but some features may be
    /// unavailable on the older side.
    Degraded { local_minor: u16, peer_minor: u16 },
    /// Major versions differ; the connection must be rejected.
    Incompatible,
}

impl VersionCompatibility {
    /// Whether a connection should be allowed to proceed.
    pub fn is_usable(&self) -> bool {
        !matches!(self, VersionCompatibility::Incompatible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match() {
        let v = ProtocolVersion::new(1, 0);
        assert_eq!(v.compatibility(&v), VersionCompatibility::Exact);
    }

    #[test]
    fn minor_mismatch_is_degraded_but_usable() {
        let a = ProtocolVersion::new(1, 3);
        let b = ProtocolVersion::new(1, 1);
        let c = a.compatibility(&b);
        assert!(c.is_usable());
        assert!(matches!(c, VersionCompatibility::Degraded { .. }));
    }

    #[test]
    fn major_mismatch_is_incompatible() {
        let a = ProtocolVersion::new(1, 0);
        let b = ProtocolVersion::new(2, 0);
        assert_eq!(a.compatibility(&b), VersionCompatibility::Incompatible);
        assert!(!a.compatibility(&b).is_usable());
    }
}
