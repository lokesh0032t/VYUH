//! TUN device lifecycle test.
//!
//! Requires CAP_NET_ADMIN and /dev/net/tun. When those are unavailable the
//! test prints a skip notice and passes, so the suite is green in unprivileged
//! CI while still exercising the real device path where possible.

#![cfg(target_os = "linux")]

use std::net::Ipv4Addr;

use vyuh_tun::{can_create_tun, TunConfig, TunDevice};

#[test]
fn create_configure_and_teardown() {
    if !can_create_tun() {
        eprintln!("skipping TUN device test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

    let cfg = TunConfig {
        name: "vyuht0".to_string(),
        mtu: 1400,
    };
    let dev = TunDevice::create(&cfg).expect("create TUN device");
    assert_eq!(dev.name(), "vyuht0");
    assert_eq!(dev.mtu(), 1400);

    // The interface should exist in sysfs while the device is open.
    let sys = format!("/sys/class/net/{}", dev.name());
    assert!(
        std::path::Path::new(&sys).exists(),
        "interface {} should appear in sysfs",
        dev.name()
    );

    dev.set_ipv4(Ipv4Addr::new(10, 77, 0, 1), Ipv4Addr::new(255, 255, 255, 0))
        .expect("assign ipv4");
    dev.set_up().expect("bring interface up");

    // Confirm the kernel recorded the MTU we asked for.
    if let Ok(mtu_str) = std::fs::read_to_string(format!("{sys}/mtu")) {
        assert_eq!(mtu_str.trim(), "1400", "sysfs MTU should match");
    }

    // Drop removes the (non-persistent) interface.
    let name = dev.name().to_string();
    drop(dev);
    // Give the kernel a moment to tear it down.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(
        !std::path::Path::new(&format!("/sys/class/net/{name}")).exists(),
        "interface {name} should be gone after drop"
    );
}
