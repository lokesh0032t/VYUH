//! `vyuh-topology` — topology graph model (skeleton).
//!
//! Builds an in-memory graph of controller, agents, interfaces, and networks
//! from real application state, and renders an ASCII fallback view. The graph
//! only ever contains relationships derived from reported/observed data — it
//! never invents connections. The rich TUI rendering modes are a later
//! milestone.

use vyuh_core::AgentId;

/// A node in the topology graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Controller,
    Agent { id: AgentId, label: String, connected: bool },
    Network { cidr: String },
}

/// A directed edge between two node indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
}

/// The topology graph. Populate from controller state; do not fabricate.
#[derive(Clone, Debug, Default)]
pub struct Topology {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl Topology {
    pub fn new() -> Self {
        Topology::default()
    }

    pub fn add_node(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    pub fn connect(&mut self, from: usize, to: usize) {
        self.edges.push(Edge { from, to });
    }

    /// Render a simple ASCII tree rooted at the controller.
    pub fn render_ascii(&self) -> String {
        let mut out = String::new();
        for (i, node) in self.nodes.iter().enumerate() {
            let label = match node {
                Node::Controller => "CONTROLLER".to_string(),
                Node::Agent { label, connected, .. } => {
                    format!("AGENT {} [{}]", label, if *connected { "up" } else { "down" })
                }
                Node::Network { cidr } => format!("NET {}", cidr),
            };
            let children: Vec<usize> =
                self.edges.iter().filter(|e| e.from == i).map(|e| e.to).collect();
            out.push_str(&label);
            if !children.is_empty() {
                out.push_str(&format!("  ({} link(s))", children.len()));
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_controller_with_agent() {
        let mut t = Topology::new();
        let c = t.add_node(Node::Controller);
        let a = t.add_node(Node::Agent {
            id: AgentId::new(),
            label: "pivot-01".into(),
            connected: true,
        });
        t.connect(c, a);
        let s = t.render_ascii();
        assert!(s.contains("CONTROLLER"));
        assert!(s.contains("pivot-01"));
    }
}
