//! `vyuh-config` — TOML configuration for the controller and agent.
//!
//! Provides typed configuration structures, load/save helpers, and
//! validation. Configuration is intentionally explicit about file paths for
//! TLS material so there is no implicit/insecure default credential.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("i/o error reading {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("TOML parse error: {0}")]
    Parse(String),
    #[error("TOML serialize error: {0}")]
    Serialize(String),
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

/// Paths to the TLS material a role needs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TlsPaths {
    /// CA certificate used to verify the peer.
    pub ca_cert: PathBuf,
    /// This role's own certificate.
    pub cert: PathBuf,
    /// This role's private key.
    pub key: PathBuf,
}

/// TLS material embedded directly in the config (PEM strings) instead of file
/// paths. Used by self-contained generated agent bundles, so a single file can
/// be dropped on a target with no accompanying cert files.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TlsInline {
    pub ca_cert_pem: String,
    pub cert_pem: String,
    pub key_pem: String,
}

/// Controller configuration.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControllerConfig {
    /// Address the controller listens on for agent connections.
    pub listen: String,
    pub tls: TlsPaths,
    /// Heartbeat interval the controller advertises to agents, in seconds.
    #[serde(default = "default_heartbeat")]
    pub heartbeat_interval_secs: u64,
    /// Maximum number of concurrently connected agents (resource limit).
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    /// Optional address for the operator team-server channel. When set, the
    /// controller also listens here for mutually-authenticated operator
    /// clients, so several operators can share one controller. When `None`,
    /// no operator channel is opened and the controller is driven in-process.
    #[serde(default)]
    pub operator_listen: Option<String>,
}

/// Agent configuration.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentConfig {
    /// Controller address to connect to, e.g. "127.0.0.1:11601".
    pub controller: String,
    /// Server name used for TLS SNI / verification (must match a controller
    /// certificate SAN).
    #[serde(default = "default_server_name")]
    pub server_name: String,
    /// TLS material as file paths. Optional when [`AgentConfig::tls_inline`] is
    /// given (a self-contained bundle).
    #[serde(default)]
    pub tls: TlsPaths,
    /// TLS material embedded in the config. When present it takes precedence
    /// over `tls`, so a generated agent bundle needs no separate cert files.
    #[serde(default)]
    pub tls_inline: Option<TlsInline>,
    /// Base reconnect backoff in seconds.
    #[serde(default = "default_reconnect")]
    pub reconnect_base_secs: u64,
    /// Maximum reconnect backoff in seconds.
    #[serde(default = "default_reconnect_max")]
    pub reconnect_max_secs: u64,
}

impl AgentConfig {
    /// Resolve the TLS material to PEM bytes, preferring inline PEM over file
    /// paths. Returns `(ca, cert, key)`.
    pub fn resolve_tls(&self) -> std::io::Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        if let Some(inline) = &self.tls_inline {
            return Ok((
                inline.ca_cert_pem.clone().into_bytes(),
                inline.cert_pem.clone().into_bytes(),
                inline.key_pem.clone().into_bytes(),
            ));
        }
        Ok((
            std::fs::read(&self.tls.ca_cert)?,
            std::fs::read(&self.tls.cert)?,
            std::fs::read(&self.tls.key)?,
        ))
    }
}

fn default_heartbeat() -> u64 {
    15
}
fn default_max_agents() -> usize {
    256
}
fn default_server_name() -> String {
    "localhost".to_string()
}
fn default_reconnect() -> u64 {
    2
}
fn default_reconnect_max() -> u64 {
    60
}

impl ControllerConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.listen.parse::<std::net::SocketAddr>().is_err() {
            return Err(ConfigError::Invalid(format!(
                "listen address '{}' is not a valid socket address",
                self.listen
            )));
        }
        if self.max_agents == 0 {
            return Err(ConfigError::Invalid("max_agents must be > 0".into()));
        }
        Ok(())
    }
}

impl AgentConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.controller.parse::<std::net::SocketAddr>().is_err() {
            return Err(ConfigError::Invalid(format!(
                "controller address '{}' is not a valid socket address",
                self.controller
            )));
        }
        if self.reconnect_base_secs == 0 || self.reconnect_max_secs < self.reconnect_base_secs {
            return Err(ConfigError::Invalid(
                "reconnect_base_secs must be > 0 and <= reconnect_max_secs".into(),
            ));
        }
        Ok(())
    }
}

/// Load a TOML config of type `T` from a path.
pub fn load<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| ConfigError::Io {
        path: path.display().to_string(),
        source: e,
    })?;
    toml::from_str(&text).map_err(|e| ConfigError::Parse(e.to_string()))
}

/// Serialize a config of type `T` to a TOML string.
pub fn to_toml_string<T: Serialize>(value: &T) -> Result<String, ConfigError> {
    toml::to_string_pretty(value).map_err(|e| ConfigError::Serialize(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_config_round_trips_toml() {
        let cfg = ControllerConfig {
            listen: "127.0.0.1:11601".into(),
            tls: TlsPaths {
                ca_cert: "ca.pem".into(),
                cert: "controller.pem".into(),
                key: "controller.key".into(),
            },
            heartbeat_interval_secs: 15,
            max_agents: 256,
            operator_listen: None,
        };
        let s = to_toml_string(&cfg).unwrap();
        let back: ControllerConfig = toml::from_str(&s).unwrap();
        assert_eq!(back.listen, cfg.listen);
        back.validate().unwrap();
    }

    #[test]
    fn invalid_listen_is_rejected() {
        let cfg = ControllerConfig {
            listen: "not-an-addr".into(),
            tls: TlsPaths {
                ca_cert: "ca.pem".into(),
                cert: "c.pem".into(),
                key: "c.key".into(),
            },
            heartbeat_interval_secs: 15,
            max_agents: 10,
            operator_listen: None,
        };
        assert!(cfg.validate().is_err());
    }
}
