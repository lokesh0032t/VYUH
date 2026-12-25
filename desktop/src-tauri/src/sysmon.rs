//! Real host metrics read from `/proc` (Linux). These are genuine measurements
//! of the controller/operator host — never fabricated. On non-Linux hosts the
//! reader reports `available = false` and the UI shows "n/a".

use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Default)]
struct CpuSample {
    idle: u64,
    total: u64,
}

#[derive(Clone, Copy, Default)]
struct NetSample {
    rx: u64,
    tx: u64,
}

pub struct SysMon {
    last_cpu: Mutex<Option<CpuSample>>,
    last_net: Mutex<Option<(Instant, NetSample)>>,
}

impl SysMon {
    pub fn new() -> Self {
        SysMon {
            last_cpu: Mutex::new(None),
            last_net: Mutex::new(None),
        }
    }

    #[cfg(target_os = "linux")]
    fn read_cpu(&self) -> Option<f64> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let line = stat.lines().next()?;
        let mut parts = line.split_whitespace();
        if parts.next()? != "cpu" {
            return None;
        }
        let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
        if vals.len() < 4 {
            return None;
        }
        let idle = vals[3] + vals.get(4).copied().unwrap_or(0); // idle + iowait
        let total: u64 = vals.iter().sum();
        let cur = CpuSample { idle, total };
        let mut last = self.last_cpu.lock().unwrap();
        let pct = match *last {
            Some(prev) if cur.total > prev.total => {
                let dt = (cur.total - prev.total) as f64;
                let di = (cur.idle.saturating_sub(prev.idle)) as f64;
                ((dt - di) / dt * 100.0).clamp(0.0, 100.0)
            }
            _ => 0.0,
        };
        *last = Some(cur);
        Some(pct)
    }

    #[cfg(target_os = "linux")]
    fn read_mem(&self) -> Option<(f64, f64)> {
        let s = std::fs::read_to_string("/proc/meminfo").ok()?;
        let mut total = 0u64;
        let mut avail = 0u64;
        for line in s.lines() {
            let mut it = line.split_whitespace();
            match it.next() {
                Some("MemTotal:") => total = it.next()?.parse().ok()?,
                Some("MemAvailable:") => avail = it.next()?.parse().ok()?,
                _ => {}
            }
        }
        if total == 0 {
            return None;
        }
        let used_mb = (total.saturating_sub(avail)) as f64 / 1024.0;
        let total_mb = total as f64 / 1024.0;
        Some((used_mb, total_mb))
    }

    #[cfg(target_os = "linux")]
    fn read_net(&self) -> Option<(f64, f64)> {
        let s = std::fs::read_to_string("/proc/net/dev").ok()?;
        let mut rx = 0u64;
        let mut tx = 0u64;
        for line in s.lines() {
            if let Some((iface, rest)) = line.split_once(':') {
                let iface = iface.trim();
                if iface == "lo" || iface.is_empty() {
                    continue;
                }
                let cols: Vec<u64> = rest.split_whitespace().filter_map(|c| c.parse().ok()).collect();
                if cols.len() >= 9 {
                    rx += cols[0];
                    tx += cols[8];
                }
            }
        }
        let now = Instant::now();
        let cur = NetSample { rx, tx };
        let mut last = self.last_net.lock().unwrap();
        let (rx_bps, tx_bps) = match *last {
            Some((t, prev)) => {
                let dt = now.duration_since(t).as_secs_f64().max(0.001);
                (
                    (cur.rx.saturating_sub(prev.rx)) as f64 / dt,
                    (cur.tx.saturating_sub(prev.tx)) as f64 / dt,
                )
            }
            None => (0.0, 0.0),
        };
        *last = Some((now, cur));
        Some((rx_bps, tx_bps))
    }

    #[cfg(target_os = "linux")]
    pub fn sample(&self) -> crate::dto::SystemStats {
        let cpu = self.read_cpu().unwrap_or(0.0);
        let (mem_used, mem_total) = self.read_mem().unwrap_or((0.0, 0.0));
        let (rx, tx) = self.read_net().unwrap_or((0.0, 0.0));
        crate::dto::SystemStats {
            available: mem_total > 0.0,
            cpu_pct: cpu,
            mem_used_mb: mem_used,
            mem_total_mb: mem_total,
            mem_pct: if mem_total > 0.0 { mem_used / mem_total * 100.0 } else { 0.0 },
            net_rx_bps: rx,
            net_tx_bps: tx,
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn sample(&self) -> crate::dto::SystemStats {
        crate::dto::SystemStats {
            available: false,
            cpu_pct: 0.0,
            mem_used_mb: 0.0,
            mem_total_mb: 0.0,
            mem_pct: 0.0,
            net_rx_bps: 0.0,
            net_tx_bps: 0.0,
        }
    }
}
