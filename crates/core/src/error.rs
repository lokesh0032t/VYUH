//! The shared error type.
//!
//! Lower crates return `CoreError`; binaries map it to operator-facing
//! diagnostics. Variants are deliberately explicit so the monitoring and TUI
//! layers can explain *what* failed and *which component* failed, as required
//! by the diagnostics design.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("version incompatible: local {local}, peer {peer}")]
    VersionIncompatible { local: String, peer: String },

    #[error("authentication failed: {0}")]
    Auth(String),

    #[error("transport error: {0}")]
    Transport(String),

    #[error("tls error: {0}")]
    Tls(String),

    #[error("agent not found: {0}")]
    AgentNotFound(String),

    #[error("tunnel error: {0}")]
    Tunnel(String),

    #[error("routing error: {0}")]
    Routing(String),

    #[error("insufficient privileges: {0}")]
    Privilege(String),

    #[error("resource limit exceeded: {0}")]
    ResourceLimit(String),

    #[error("operation timed out: {0}")]
    Timeout(String),

    #[error("feature not yet implemented: {0}")]
    Unimplemented(String),

    #[error("i/o error: {0}")]
    Io(String),
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e.to_string())
    }
}
