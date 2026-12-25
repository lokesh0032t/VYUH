//! Route manager: reconciliation of operator-configured routes against the OS
//! routing table, with strict separation of three concepts (spec §8):
//!
//! 1. **Application-configured** — the operator asked Vyuh to route this
//!    network via an agent. Held in [`RouteManager`].
//! 2. **OS-installed** — the route is actually present in the kernel table.
//!    Determined only by querying the OS via a [`RouteBackend`].
//! 3. **Verified-reachable** — the destination has been proven reachable.
//!    Never inferred from (1) or (2); starts [`ReachStatus::Unknown`].
//!
//! The actual OS backend (netlink) is a later milestone and is intentionally
//! not faked here. This module contains the reconciliation and conflict logic,
//! fully tested against an in-memory backend. A route is never reported
//! installed unless the backend says the kernel holds it.

use std::net::Ipv4Addr;

use thiserror::Error;

use crate::{cidr_overlaps, ConfiguredRoute, ReachStatus};

#[derive(Debug, Error)]
pub enum RouteError {
    #[error("route {network}/{prefix} conflicts with an existing configured route")]
    Conflict { network: Ipv4Addr, prefix: u8 },
    #[error("no configured route at index {0}")]
    NotFound(usize),
    #[error("backend error: {0}")]
    Backend(String),
}

/// A minimal OS-level route descriptor used to talk to the backend and to
/// reconcile against the kernel table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsRoute {
    pub network: Ipv4Addr,
    pub prefix_len: u8,
    /// Output interface name (e.g. the Vyuh TUN device).
    pub dev: String,
}

/// Whether a configured route is currently present in the OS table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallState {
    NotInstalled,
    Installed,
    Failed,
}

/// A configured route plus its observed install state and reachability.
#[derive(Clone, Debug)]
pub struct ManagedRoute {
    pub route: ConfiguredRoute,
    pub dev: String,
    pub install: InstallState,
    pub reach: ReachStatus,
}

/// Abstraction over the OS routing table. The production implementation uses
/// netlink; tests use an in-memory fake.
pub trait RouteBackend {
    fn install(&self, route: &OsRoute) -> Result<(), RouteError>;
    fn remove(&self, route: &OsRoute) -> Result<(), RouteError>;
    /// The routes currently present in the OS table (as far as Vyuh manages).
    fn list(&self) -> Result<Vec<OsRoute>, RouteError>;
}

/// Manages the set of operator-configured routes and reconciles them with the
/// OS table via a [`RouteBackend`].
pub struct RouteManager<B: RouteBackend> {
    backend: B,
    routes: Vec<ManagedRoute>,
}

impl<B: RouteBackend> RouteManager<B> {
    pub fn new(backend: B) -> Self {
        RouteManager {
            backend,
            routes: Vec::new(),
        }
    }

    pub fn routes(&self) -> &[ManagedRoute] {
        &self.routes
    }

    /// Borrow the OS backend (e.g. to query the live table directly).
    pub fn backend(&self) -> &B {
        &self.backend
    }

    fn os_route(route: &ConfiguredRoute, dev: &str) -> OsRoute {
        OsRoute {
            network: route.network,
            prefix_len: route.prefix_len,
            dev: dev.to_string(),
        }
    }

    /// Add an operator-configured route bound to interface `dev`. Rejects it
    /// if it overlaps any already-configured route (conflict detection).
    pub fn add(&mut self, route: ConfiguredRoute, dev: &str) -> Result<usize, RouteError> {
        for existing in &self.routes {
            if cidr_overlaps(
                existing.route.network,
                existing.route.prefix_len,
                route.network,
                route.prefix_len,
            ) {
                return Err(RouteError::Conflict {
                    network: route.network,
                    prefix: route.prefix_len,
                });
            }
        }
        self.routes.push(ManagedRoute {
            dev: dev.to_string(),
            route,
            install: InstallState::NotInstalled,
            reach: ReachStatus::Unknown,
        });
        Ok(self.routes.len() - 1)
    }

    /// Install a configured route into the OS table. On success the install
    /// state becomes `Installed`; reachability is left `Unknown` — installing
    /// a route proves nothing about end-to-end connectivity.
    pub fn install(&mut self, idx: usize) -> Result<(), RouteError> {
        let managed = self.routes.get(idx).ok_or(RouteError::NotFound(idx))?;
        let os = Self::os_route(&managed.route, &managed.dev);
        match self.backend.install(&os) {
            Ok(()) => {
                self.routes[idx].install = InstallState::Installed;
                Ok(())
            }
            Err(e) => {
                self.routes[idx].install = InstallState::Failed;
                Err(e)
            }
        }
    }

    /// Remove a configured route from the OS table.
    pub fn remove(&mut self, idx: usize) -> Result<(), RouteError> {
        let managed = self.routes.get(idx).ok_or(RouteError::NotFound(idx))?;
        let os = Self::os_route(&managed.route, &managed.dev);
        self.backend.remove(&os)?;
        self.routes[idx].install = InstallState::NotInstalled;
        Ok(())
    }

    /// Reconcile recorded install state against the real OS table. This
    /// detects drift — e.g. a route removed out-of-band — so the operator is
    /// never shown an install state the kernel does not actually have.
    pub fn reconcile(&mut self) -> Result<(), RouteError> {
        let os_routes = self.backend.list()?;
        for managed in &mut self.routes {
            let present = os_routes.iter().any(|r| {
                r.network == managed.route.network
                    && r.prefix_len == managed.route.prefix_len
                    && r.dev == managed.dev
            });
            managed.install = if present {
                InstallState::Installed
            } else if managed.install == InstallState::Failed {
                InstallState::Failed
            } else {
                InstallState::NotInstalled
            };
        }
        Ok(())
    }

    /// Remove all installed routes (cleanup on shutdown). Best-effort: returns
    /// the first error but attempts every route.
    pub fn remove_all(&mut self) -> Result<(), RouteError> {
        let mut first_err = None;
        for i in 0..self.routes.len() {
            if self.routes[i].install == InstallState::Installed {
                if let Err(e) = self.remove(i) {
                    first_err.get_or_insert(e);
                }
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use vyuh_core::AgentId;

    /// In-memory backend standing in for the OS routing table.
    #[derive(Default)]
    struct FakeTable {
        routes: RefCell<Vec<OsRoute>>,
    }

    impl RouteBackend for FakeTable {
        fn install(&self, route: &OsRoute) -> Result<(), RouteError> {
            self.routes.borrow_mut().push(route.clone());
            Ok(())
        }
        fn remove(&self, route: &OsRoute) -> Result<(), RouteError> {
            self.routes.borrow_mut().retain(|r| r != route);
            Ok(())
        }
        fn list(&self) -> Result<Vec<OsRoute>, RouteError> {
            Ok(self.routes.borrow().clone())
        }
    }

    fn route(net: [u8; 4], len: u8) -> ConfiguredRoute {
        ConfiguredRoute {
            network: Ipv4Addr::new(net[0], net[1], net[2], net[3]),
            prefix_len: len,
            via_agent: AgentId::new(),
        }
    }

    #[test]
    fn overlapping_routes_are_rejected() {
        let mut m = RouteManager::new(FakeTable::default());
        m.add(route([10, 0, 0, 0], 8), "vyuh0").unwrap();
        let err = m.add(route([10, 1, 2, 0], 24), "vyuh0").unwrap_err();
        assert!(matches!(err, RouteError::Conflict { .. }));
    }

    #[test]
    fn install_sets_installed_but_not_reachable() {
        let mut m = RouteManager::new(FakeTable::default());
        let i = m.add(route([192, 168, 5, 0], 24), "vyuh0").unwrap();
        m.install(i).unwrap();
        assert_eq!(m.routes()[i].install, InstallState::Installed);
        // Installing must NOT fabricate reachability.
        assert_eq!(m.routes()[i].reach, ReachStatus::Unknown);
    }

    #[test]
    fn reconcile_detects_external_removal() {
        let backend = FakeTable::default();
        let mut m = RouteManager::new(backend);
        let i = m.add(route([172, 16, 0, 0], 12), "vyuh0").unwrap();
        m.install(i).unwrap();
        // Simulate the route disappearing from the OS out-of-band.
        m.backend.routes.borrow_mut().clear();
        m.reconcile().unwrap();
        assert_eq!(m.routes()[i].install, InstallState::NotInstalled);
    }

    #[test]
    fn remove_all_clears_installed() {
        let mut m = RouteManager::new(FakeTable::default());
        let a = m.add(route([10, 0, 0, 0], 8), "vyuh0").unwrap();
        let b = m.add(route([192, 168, 0, 0], 16), "vyuh1").unwrap();
        m.install(a).unwrap();
        m.install(b).unwrap();
        m.remove_all().unwrap();
        assert!(m.routes().iter().all(|r| r.install == InstallState::NotInstalled));
        assert!(m.backend.list().unwrap().is_empty());
    }
}
