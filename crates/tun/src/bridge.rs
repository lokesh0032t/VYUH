//! Bridge a real (blocking) TUN device to async packet channels.
//!
//! [`TunDevice`](crate::TunDevice) uses `read`/`write` syscalls on the device
//! fd. This module runs those on dedicated blocking tasks and exposes the
//! device as two async channel halves, matching what the tunnel engine's packet
//! pump consumes:
//!
//! * returned receiver — packets read **off** the interface, to send remotely;
//! * returned sender — packets to **write to** the interface.
//!
//! Both read and write take `&self`, so a single `Arc<TunDevice>` is shared by
//! the two loops; the TUN fd supports concurrent read and write.
//!
//! The read loop puts the fd in non-blocking mode and waits for readability
//! with a bounded `poll`, re-checking a stop flag each cycle, so it is
//! **cancellable**: a blocking `read()` syscall cannot be aborted, which would
//! otherwise hang shutdown. Call [`TunBridge::stop`] (or drop the handle) to end
//! the loops.

#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use tokio::sync::mpsc;

#[cfg(target_os = "linux")]
use crate::TunDevice;

/// The async channel halves for a bridged TUN device, plus the join handles of
/// the two I/O loops and a stop flag.
#[cfg(target_os = "linux")]
pub struct TunBridge {
    /// Packets read off the interface (to be sent over a tunnel).
    pub from_iface: mpsc::Receiver<Vec<u8>>,
    /// Packets to write to the interface (received from a tunnel).
    pub to_iface: mpsc::Sender<Vec<u8>>,
    pub read_task: tokio::task::JoinHandle<()>,
    pub write_task: tokio::task::JoinHandle<()>,
    stop: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl TunBridge {
    /// Signal both loops to stop. The read loop exits within one poll interval;
    /// dropping `to_iface` ends the write loop.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How long the read loop waits for readability before re-checking the stop
/// flag (milliseconds).
#[cfg(target_os = "linux")]
const POLL_TIMEOUT_MS: libc::c_int = 250;

/// Start the read and write loops for `device`. `mtu` sizes the read buffer;
/// `capacity` bounds each channel (backpressure).
#[cfg(target_os = "linux")]
pub fn bridge_device(device: Arc<TunDevice>, mtu: usize, capacity: usize) -> TunBridge {
    let (from_tx, from_rx) = mpsc::channel::<Vec<u8>>(capacity);
    let (to_tx, mut to_rx) = mpsc::channel::<Vec<u8>>(capacity);
    let stop = Arc::new(AtomicBool::new(false));

    // Non-blocking so the read loop can poll and stay cancellable.
    let _ = device.set_nonblocking(true);

    // Interface -> channel (poll + non-blocking read loop).
    let read_dev = device.clone();
    let read_stop = stop.clone();
    let read_task = tokio::task::spawn_blocking(move || {
        let fd = read_dev.as_raw_fd();
        let mut buf = vec![0u8; mtu.max(1500) + 4];
        loop {
            // Stop on request, or as soon as the consumer has gone away. The
            // latter matters for shutdown: a runtime waits for blocking tasks,
            // so this loop must not outlive the channel it feeds.
            if read_stop.load(Ordering::Relaxed) || from_tx.is_closed() {
                break;
            }
            // Wait for readability, bounded, so we re-check `stop`.
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: single valid pollfd; standard poll call.
            let r = unsafe { libc::poll(&mut pfd, 1, POLL_TIMEOUT_MS) };
            if r < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if r == 0 {
                continue; // timeout: loop and re-check stop
            }
            match read_dev.read_packet(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if from_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break; // consumer gone
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }
    });

    // Channel -> interface (write loop; ends when the sender is dropped).
    let write_dev = device;
    let write_task = tokio::task::spawn_blocking(move || {
        while let Some(pkt) = to_rx.blocking_recv() {
            if write_dev.write_packet(&pkt).is_err() {
                break;
            }
        }
    });

    TunBridge {
        from_iface: from_rx,
        to_iface: to_tx,
        read_task,
        write_task,
        stop,
    }
}
