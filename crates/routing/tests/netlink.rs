//! Real netlink backend test against the live kernel routing table.
//!
//! Requires CAP_NET_ADMIN and /dev/net/tun (to create a target interface).
//! Skips cleanly otherwise so the suite stays green in unprivileged CI.

#![cfg(target_os = "linux")]

use std::net::Ipv4Addr;

use vyuh_routing::manager::{InstallState, RouteBackend};
use vyuh_routing::{ConfiguredRoute, NetlinkBackend, RouteManager};
use vyuh_tun::{can_create_tun, TunConfig, TunDevice};
use vyuh_core::AgentId;

#[test]
fn install_list_remove_via_kernel() {
    if !can_create_tun() {
        eprintln!("skipping netlink test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

    // A TUN device to serve as the route's output interface. It must be up and
    // have an address so the kernel accepts a route pointing at it.
    let dev = TunDevice::create(&TunConfig {
        name: "vyuhr0".into(),
        mtu: 1400,
    })
    .expect("create TUN");
    dev.set_ipv4(Ipv4Addr::new(10, 90, 0, 1), Ipv4Addr::new(255, 255, 255, 0))
        .expect("assign addr");
    dev.set_up().expect("up");
    let dev_name = dev.name().to_string();

    let backend = NetlinkBackend::new().expect("open netlink");
    let mut mgr = RouteManager::new(backend);

    // Configure a route to 198.51.100.0/24 (TEST-NET-2) via the TUN device.
    let route = ConfiguredRoute {
        network: Ipv4Addr::new(198, 51, 100, 0),
        prefix_len: 24,
        via_agent: AgentId::new(),
    };
    let idx = mgr.add(route, &dev_name).expect("configure route");

    // Install into the kernel and confirm reconciliation sees it present.
    mgr.install(idx).expect("install route via netlink");
    assert_eq!(mgr.routes()[idx].install, InstallState::Installed);

    mgr.reconcile().expect("reconcile against kernel");
    assert_eq!(
        mgr.routes()[idx].install,
        InstallState::Installed,
        "kernel should report the route present after install"
    );

    // The backend's own list must contain our route against our device.
    let listed = mgr.backend().list().expect("list kernel routes");
    assert!(
        listed.iter().any(|r| r.network == Ipv4Addr::new(198, 51, 100, 0)
            && r.prefix_len == 24
            && r.dev == dev_name),
        "installed route should appear in the kernel table listing"
    );

    // Remove it, and confirm reconciliation now sees it gone (no fabrication).
    mgr.remove(idx).expect("remove route");
    mgr.reconcile().expect("reconcile after removal");
    assert_eq!(
        mgr.routes()[idx].install,
        InstallState::NotInstalled,
        "route should be gone from the kernel after removal"
    );

    drop(dev);
}
