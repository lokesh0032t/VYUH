//! `vyuh-core` — shared domain types for the Vyuh pivoting framework.
//!
//! This crate intentionally has no async or networking dependencies. It
//! defines the identifiers, version negotiation rules, error enum, and
//! metadata structures used across the controller, agent, protocol, and
//! presentation crates so that there is a single source of truth for the
//! domain model.

pub mod error;
pub mod id;
pub mod meta;
pub mod version;

pub use error::{CoreError, Result};
pub use id::{AgentId, SessionId, TunnelId};
pub use meta::{AgentMetadata, CidrAddr, InterfaceMetadata, Platform};
pub use version::{ProtocolVersion, VersionCompatibility, PROTOCOL_VERSION};
