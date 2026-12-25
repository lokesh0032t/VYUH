//! `vyuh-monitoring` — statistics and event types.
//!
//! This crate defines the data model for per-agent and per-tunnel statistics
//! and the recent-events log. Collection is wired incrementally as the
//! controller and tunnel engine produce real numbers; counters here start at
//! zero and only reflect measured activity (never fabricated values).

use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};
use vyuh_core::{AgentId, TunnelId};

/// Byte and connection counters. All fields are measured; a freshly created
/// value is all-zero and must only be incremented by observed traffic.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct TrafficStats {
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    pub connections_opened: u64,
    pub connections_failed: u64,
}

/// A point-in-time health sample for an agent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentHealth {
    pub agent_id: AgentId,
    pub last_heartbeat: Option<SystemTime>,
    pub rtt: Option<Duration>,
}

/// Severity of a recorded operational event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Info,
    Warn,
    Error,
}

/// A single entry in the recent-events panel.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub at: SystemTime,
    pub severity: Severity,
    pub component: String,
    pub message: String,
    pub agent_id: Option<AgentId>,
    pub tunnel_id: Option<TunnelId>,
}

impl Event {
    pub fn info(component: impl Into<String>, message: impl Into<String>) -> Self {
        Event {
            at: SystemTime::now(),
            severity: Severity::Info,
            component: component.into(),
            message: message.into(),
            agent_id: None,
            tunnel_id: None,
        }
    }
}
