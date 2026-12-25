//! Real-device bridge test: prove packets flow between the kernel TUN
//! interface and the async channels the tunnel engine consumes.
//!
//! Requires CAP_NET_ADMIN and /dev/net/tun; skips cleanly otherwise so the
//! suite stays green in unprivileged CI.

#![cfg(target_os = "linux")]

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use vyuh_tun::{bridge_device, can_create_tun, TunConfig, TunDevice};

#[tokio::test]
async fn kernel_egress_packet_reaches_bridge_channel() {
    if !can_create_tun() {
        eprintln!("skipping TUN bridge test: no CAP_NET_ADMIN / /dev/net/tun");
        return;
    }

    // Create a point-to-point TUN with a /24; this installs a connected route
    // for 10.78.0.0/24 out this interface.
    let cfg = TunConfig {
        name: "vyuhb0".to_string(),
        mtu: 1400,
    };
    let dev = Arc::new(TunDevice::create(&cfg).expect("create TUN device"));
    dev.set_ipv4(Ipv4Addr::new(10, 78, 0, 1), Ipv4Addr::new(255, 255, 255, 0))
        .expect("assign ipv4");
    dev.set_up().expect("bring up");

    let mut bridge = bridge_device(dev.clone(), 1400, 64);

    // Send a UDP datagram to an in-subnet address with no real host: the kernel
    // routes it out the TUN, where our read loop should pick it up.
    let sock = UdpSocket::bind("10.78.0.1:0").expect("bind udp");
    sock.send_to(b"ping", "10.78.0.2:9999").expect("send");

    // The bridge should surface the egress IP packet, addressed to 10.78.0.2.
    let pkt = tokio::time::timeout(Duration::from_secs(3), bridge.from_iface.recv())
        .await
        .expect("timed out waiting for egress packet")
        .expect("bridge channel closed");

    assert!(pkt.len() >= 20, "expected an IP packet, got {} bytes", pkt.len());
    let version = pkt[0] >> 4;
    assert_eq!(version, 4, "expected an IPv4 packet");
    let dst = [pkt[16], pkt[17], pkt[18], pkt[19]];
    assert_eq!(dst, [10, 78, 0, 2], "packet should be destined for 10.78.0.2");

    // Clean teardown: stop the read loop (a blocking read() can't be aborted),
    // drop the write sender to end the write loop, then await both.
    bridge.stop();
    drop(bridge.to_iface);
    let _ = tokio::time::timeout(Duration::from_secs(2), bridge.read_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), bridge.write_task).await;
    drop(dev);
}
