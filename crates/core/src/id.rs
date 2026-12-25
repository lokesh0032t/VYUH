//! Strongly-typed identifiers.
//!
//! Each domain object has its own newtype wrapper around a UUID so the type
//! system prevents mixing (e.g. passing a `TunnelId` where an `AgentId` is
//! expected).

use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident, $prefix:literal) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub struct $name(Uuid);

        impl $name {
            /// Generate a new random identifier.
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// The underlying UUID.
            pub fn as_uuid(&self) -> Uuid {
                self.0
            }

            /// A short, human-friendly form: the configured prefix plus the
            /// first 8 hex characters of the UUID. Not guaranteed unique, so
            /// use only for display.
            pub fn short(&self) -> String {
                let s = self.0.simple().to_string();
                format!("{}-{}", $prefix, &s[..8])
            }
        }

        impl From<Uuid> for $name {
            fn from(u: Uuid) -> Self {
                Self(u)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.short())
            }
        }

        impl std::str::FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok(Self(Uuid::parse_str(s)?))
            }
        }
    };
}

uuid_id!(
    /// Stable identity of an agent. Derived at enrollment and carried in the
    /// agent's client certificate; it does not change across reconnects.
    AgentId, "agent");
uuid_id!(
    /// Identity of a single controller<->agent session (one transport
    /// connection). A new session id is minted on every (re)connection.
    SessionId, "sess");
uuid_id!(
    /// Identity of a tunnel instance managed by the controller.
    TunnelId, "tun");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_distinct_types_and_unique() {
        let a = AgentId::new();
        let b = AgentId::new();
        assert_ne!(a, b);
        assert!(a.short().starts_with("agent-"));
    }

    #[test]
    fn round_trips_through_uuid() {
        let id = TunnelId::new();
        let u = id.as_uuid();
        assert_eq!(id, TunnelId::from(u));
    }
}
