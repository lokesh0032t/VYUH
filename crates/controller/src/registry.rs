//! The agent registry.
//!
//! A simple, lock-guarded map of connected agents. Operations are short and
//! non-blocking, so a `std::sync::Mutex` is appropriate and keeps the query
//! API synchronous for the CLI/TUI.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use vyuh_core::{AgentId, AgentMetadata, SessionId};

/// Connection status of a registered agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStatus {
    Connected,
    /// Still in the map but no heartbeat within the timeout window.
    Stale,
    Disconnected,
}

/// A registry entry for one agent.
#[derive(Clone, Debug)]
pub struct AgentRecord {
    pub agent_id: AgentId,
    pub session_id: SessionId,
    pub metadata: AgentMetadata,
    pub status: AgentStatus,
    pub connected_addr: SocketAddr,
    pub last_heartbeat: SystemTime,
    pub connected_at: SystemTime,
    pub label: Option<String>,
    pub group: Option<String>,
    pub active_tunnels: u32,
}

/// An immutable copy of the registry for read-only consumers.
#[derive(Clone, Debug, Default)]
pub struct RegistrySnapshot {
    pub agents: Vec<AgentRecord>,
}

impl RegistrySnapshot {
    pub fn connected_count(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| a.status == AgentStatus::Connected)
            .count()
    }
}

pub(crate) struct Registry {
    agents: Mutex<HashMap<AgentId, AgentRecord>>,
    max_agents: usize,
}

impl Registry {
    pub fn new(max_agents: usize) -> Self {
        Registry {
            agents: Mutex::new(HashMap::new()),
            max_agents,
        }
    }

    /// Register an agent. Returns false if the agent limit is reached (and the
    /// agent is not already present under the same id).
    pub fn register(&self, record: AgentRecord) -> bool {
        let mut map = self.agents.lock().unwrap();
        if !map.contains_key(&record.agent_id) && map.len() >= self.max_agents {
            return false;
        }
        map.insert(record.agent_id, record);
        true
    }

    pub fn disconnect(&self, id: AgentId) {
        let mut map = self.agents.lock().unwrap();
        if let Some(rec) = map.get_mut(&id) {
            rec.status = AgentStatus::Disconnected;
        }
    }

    pub fn touch(&self, id: AgentId) {
        let mut map = self.agents.lock().unwrap();
        if let Some(rec) = map.get_mut(&id) {
            rec.last_heartbeat = SystemTime::now();
            rec.status = AgentStatus::Connected;
        }
    }

    pub fn update_metadata(&self, id: AgentId, meta: AgentMetadata) {
        let mut map = self.agents.lock().unwrap();
        if let Some(rec) = map.get_mut(&id) {
            rec.metadata = meta;
        }
    }

    /// Increment the active-tunnel count for an agent.
    pub fn incr_tunnels(&self, id: AgentId) {
        let mut map = self.agents.lock().unwrap();
        if let Some(rec) = map.get_mut(&id) {
            rec.active_tunnels = rec.active_tunnels.saturating_add(1);
        }
    }

    /// Decrement the active-tunnel count for an agent (on tunnel teardown).
    pub fn decr_tunnels(&self, id: AgentId) {
        let mut map = self.agents.lock().unwrap();
        if let Some(rec) = map.get_mut(&id) {
            rec.active_tunnels = rec.active_tunnels.saturating_sub(1);
        }
    }

    /// Mark connected agents whose last heartbeat is older than `timeout` as
    /// stale. Returns the count newly marked.
    pub fn mark_stale(&self, timeout: Duration) -> usize {
        let now = SystemTime::now();
        let mut map = self.agents.lock().unwrap();
        let mut n = 0;
        for rec in map.values_mut() {
            if rec.status == AgentStatus::Connected {
                if let Ok(elapsed) = now.duration_since(rec.last_heartbeat) {
                    if elapsed > timeout {
                        rec.status = AgentStatus::Stale;
                        n += 1;
                    }
                }
            }
        }
        n
    }

    pub fn snapshot(&self) -> RegistrySnapshot {
        let map = self.agents.lock().unwrap();
        RegistrySnapshot {
            agents: map.values().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyuh_core::Platform;

    fn rec(id: AgentId) -> AgentRecord {
        AgentRecord {
            agent_id: id,
            session_id: SessionId::new(),
            metadata: AgentMetadata {
                hostname: "h".into(),
                platform: Platform::detect(),
                agent_version: "0.1.0".into(),
                interfaces: vec![],
            },
            status: AgentStatus::Connected,
            connected_addr: "127.0.0.1:1".parse().unwrap(),
            last_heartbeat: SystemTime::now(),
            connected_at: SystemTime::now(),
            label: None,
            group: None,
            active_tunnels: 0,
        }
    }

    #[test]
    fn respects_agent_limit() {
        let reg = Registry::new(1);
        assert!(reg.register(rec(AgentId::new())));
        assert!(!reg.register(rec(AgentId::new())));
    }

    #[test]
    fn stale_sweep_marks_old_agents() {
        let reg = Registry::new(10);
        let id = AgentId::new();
        let mut r = rec(id);
        r.last_heartbeat = SystemTime::now() - Duration::from_secs(120);
        reg.register(r);
        assert_eq!(reg.mark_stale(Duration::from_secs(30)), 1);
        assert_eq!(reg.snapshot().agents[0].status, AgentStatus::Stale);
    }
}
