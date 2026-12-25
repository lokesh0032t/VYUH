//! Real OS route backend via **netlink** (Linux).
//!
//! `iproute2` (`ip route`) is not assumed present, so Vyuh talks to the kernel
//! routing table directly over netlink using the maintained `rtnetlink` crate
//! rather than shelling out. This installs, removes, and lists IPv4 routes
//! bound to a specific output interface (the Vyuh TUN device).
//!
//! `rtnetlink` is async (Tokio). The [`RouteBackend`] trait is synchronous and
//! may be called from either sync or async contexts, so this backend runs its
//! own Tokio runtime and netlink connection on a **dedicated thread** and
//! communicates over std channels. That avoids nested-runtime panics entirely.
//!
//! Only routes that carry an output interface (`Oif`) and an IPv4 destination
//! are surfaced by [`list`](NetlinkBackend::list) — matching what Vyuh installs
//! — so reconciliation compares like with like.

use std::net::Ipv4Addr;
use std::sync::mpsc;
use std::thread;

use futures::TryStreamExt;
use rtnetlink::packet_route::route::{RouteAddress, RouteAttribute};
use rtnetlink::{new_connection, Handle, RouteMessageBuilder};

use crate::manager::{OsRoute, RouteBackend, RouteError};

enum Cmd {
    Install(OsRoute, mpsc::Sender<Result<(), RouteError>>),
    Remove(OsRoute, mpsc::Sender<Result<(), RouteError>>),
    List(mpsc::Sender<Result<Vec<OsRoute>, RouteError>>),
}

/// A netlink-backed implementation of [`RouteBackend`].
pub struct NetlinkBackend {
    tx: mpsc::Sender<Cmd>,
}

impl NetlinkBackend {
    /// Open a netlink connection on a dedicated worker thread. Fails if the
    /// netlink socket cannot be created.
    pub fn new() -> Result<Self, RouteError> {
        // Confirm we can open the connection before returning, so construction
        // errors are reported to the caller rather than swallowed on a thread.
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();

        thread::Builder::new()
            .name("vyuh-netlink".into())
            .spawn(move || worker(cmd_rx, ready_tx))
            .map_err(|e| RouteError::Backend(format!("spawn netlink thread: {e}")))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(NetlinkBackend { tx: cmd_tx }),
            Ok(Err(e)) => Err(RouteError::Backend(e)),
            Err(_) => Err(RouteError::Backend("netlink worker exited".into())),
        }
    }

    fn call<T>(
        &self,
        make: impl FnOnce(mpsc::Sender<Result<T, RouteError>>) -> Cmd,
    ) -> Result<T, RouteError> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(make(tx))
            .map_err(|_| RouteError::Backend("netlink worker gone".into()))?;
        rx.recv()
            .map_err(|_| RouteError::Backend("netlink worker dropped reply".into()))?
    }
}

impl RouteBackend for NetlinkBackend {
    fn install(&self, route: &OsRoute) -> Result<(), RouteError> {
        let r = route.clone();
        self.call(move |tx| Cmd::Install(r, tx))
    }
    fn remove(&self, route: &OsRoute) -> Result<(), RouteError> {
        let r = route.clone();
        self.call(move |tx| Cmd::Remove(r, tx))
    }
    fn list(&self) -> Result<Vec<OsRoute>, RouteError> {
        self.call(Cmd::List)
    }
}

/// Resolve an interface name to its kernel index.
fn if_index(dev: &str) -> Result<u32, RouteError> {
    let c = std::ffi::CString::new(dev)
        .map_err(|_| RouteError::Backend("interface name contains NUL".into()))?;
    // SAFETY: c is a valid NUL-terminated string.
    let idx = unsafe { libc::if_nametoindex(c.as_ptr()) };
    if idx == 0 {
        Err(RouteError::Backend(format!(
            "interface '{dev}' not found: {}",
            std::io::Error::last_os_error()
        )))
    } else {
        Ok(idx)
    }
}

/// Resolve a kernel interface index to its name.
fn if_name(idx: u32) -> Option<String> {
    // `c_char` is `i8` on x86_64 but `u8` on aarch64; use the platform type so
    // the buffer pointer matches `if_indextoname`'s signature on every arch.
    let mut buf = [0 as libc::c_char; libc::IF_NAMESIZE];
    // SAFETY: buf is IF_NAMESIZE bytes as required by if_indextoname.
    let p = unsafe { libc::if_indextoname(idx, buf.as_mut_ptr()) };
    if p.is_null() {
        return None;
    }
    // SAFETY: on success p points to a NUL-terminated name in buf.
    let cstr = unsafe { std::ffi::CStr::from_ptr(p) };
    Some(cstr.to_string_lossy().into_owned())
}

fn worker(cmd_rx: mpsc::Receiver<Cmd>, ready_tx: mpsc::Sender<Result<(), String>>) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("build runtime: {e}")));
            return;
        }
    };

    // The netlink socket registers with the reactor when created, so build the
    // connection inside the runtime context, and drive it on this runtime (it
    // is polled during each block_on below).
    let handle = {
        let _enter = rt.enter();
        match new_connection() {
            Ok((connection, handle, _)) => {
                tokio::spawn(connection);
                handle
            }
            Err(e) => {
                let _ = ready_tx.send(Err(format!("open netlink: {e}")));
                return;
            }
        }
    };

    let _ = ready_tx.send(Ok(()));

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            Cmd::Install(route, reply) => {
                let _ = reply.send(rt.block_on(install(&handle, &route)));
            }
            Cmd::Remove(route, reply) => {
                let _ = reply.send(rt.block_on(remove(&handle, &route)));
            }
            Cmd::List(reply) => {
                let _ = reply.send(rt.block_on(list(&handle)));
            }
        }
    }
}

async fn install(handle: &Handle, route: &OsRoute) -> Result<(), RouteError> {
    let idx = if_index(&route.dev)?;
    let msg = RouteMessageBuilder::<Ipv4Addr>::new()
        .destination_prefix(route.network, route.prefix_len)
        .output_interface(idx)
        .build();
    handle
        .route()
        .add(msg)
        .execute()
        .await
        .map_err(|e| RouteError::Backend(format!("install {}/{}: {e}", route.network, route.prefix_len)))
}

async fn remove(handle: &Handle, route: &OsRoute) -> Result<(), RouteError> {
    let idx = if_index(&route.dev)?;
    let msg = RouteMessageBuilder::<Ipv4Addr>::new()
        .destination_prefix(route.network, route.prefix_len)
        .output_interface(idx)
        .build();
    handle
        .route()
        .del(msg)
        .execute()
        .await
        .map_err(|e| RouteError::Backend(format!("remove {}/{}: {e}", route.network, route.prefix_len)))
}

async fn list(handle: &Handle) -> Result<Vec<OsRoute>, RouteError> {
    let msg = RouteMessageBuilder::<Ipv4Addr>::new().build();
    let mut stream = handle.route().get(msg).execute();
    let mut out = Vec::new();
    while let Some(route) = stream
        .try_next()
        .await
        .map_err(|e| RouteError::Backend(format!("list routes: {e}")))?
    {
        let prefix_len = route.header.destination_prefix_length;
        let mut dest: Option<Ipv4Addr> = None;
        let mut oif: Option<u32> = None;
        for attr in &route.attributes {
            match attr {
                RouteAttribute::Destination(RouteAddress::Inet(a)) => dest = Some(*a),
                RouteAttribute::Oif(i) => oif = Some(*i),
                _ => {}
            }
        }
        // Only routes with both an explicit destination and an output
        // interface are relevant to what Vyuh manages.
        if let (Some(network), Some(idx)) = (dest, oif) {
            if let Some(dev) = if_name(idx) {
                out.push(OsRoute {
                    network,
                    prefix_len,
                    dev,
                });
            }
        }
    }
    Ok(out)
}
