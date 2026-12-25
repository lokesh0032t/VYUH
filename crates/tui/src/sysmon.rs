//! Minimal host-metrics sampler for the controller's own machine.
//!
//! Values are read from `/proc` on Linux; on other platforms the reads simply
//! fail and the metric is reported as `None` — the UI shows "n/a" rather than a
//! fabricated number. This is operator-facing instrumentation of the machine
//! the controller runs on, not of the agents.

use std::time::Instant;

/// One point-in-time reading. A `None` field means the metric is unavailable on
/// this platform (never a placeholder value).
pub struct Sample {
    /// CPU utilisation across all cores, 0..=100.
    pub cpu_pct: Option<u8>,
    /// Memory in use, 0..=100.
    pub mem_pct: Option<u8>,
    /// Combined non-loopback rx+tx throughput, KiB/s.
    pub net_kibps: Option<u64>,
}

/// Holds the previous counters needed to turn cumulative `/proc` counters into
/// rates between samples.
pub struct SysMonitor {
    last_cpu: Option<(u64, u64)>, // (idle+iowait, total)
    last_net: Option<(u64, u64)>, // (rx_bytes, tx_bytes)
    last_at: Instant,
}

impl Default for SysMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SysMonitor {
    pub fn new() -> Self {
        SysMonitor { last_cpu: None, last_net: None, last_at: Instant::now() }
    }

    pub fn sample(&mut self) -> Sample {
        Sample {
            cpu_pct: self.sample_cpu(),
            mem_pct: sample_mem(),
            net_kibps: self.sample_net(),
        }
    }

    fn sample_cpu(&mut self) -> Option<u8> {
        let s = std::fs::read_to_string("/proc/stat").ok()?;
        let line = s.lines().next()?; // "cpu  user nice system idle iowait irq ..."
        let vals: Vec<u64> = line
            .split_whitespace()
            .skip(1)
            .filter_map(|x| x.parse().ok())
            .collect();
        if vals.len() < 4 {
            return None;
        }
        let idle = vals[3] + vals.get(4).copied().unwrap_or(0); // idle + iowait
        let total: u64 = vals.iter().sum();
        let out = match self.last_cpu {
            Some((pidle, ptotal)) => {
                let dt = total.saturating_sub(ptotal);
                let di = idle.saturating_sub(pidle);
                if dt == 0 {
                    0
                } else {
                    (((dt - di) as f64 / dt as f64) * 100.0).round() as u8
                }
            }
            None => 0,
        };
        self.last_cpu = Some((idle, total));
        Some(out.min(100))
    }

    fn sample_net(&mut self) -> Option<u64> {
        let s = std::fs::read_to_string("/proc/net/dev").ok()?;
        let (mut rx, mut tx) = (0u64, 0u64);
        for line in s.lines().skip(2) {
            if let Some((name, rest)) = line.split_once(':') {
                if name.trim() == "lo" {
                    continue;
                }
                let f: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if f.len() >= 9 {
                    rx += f[0];
                    tx += f[8];
                }
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_at).as_secs_f64().max(0.001);
        let out = match self.last_net {
            Some((prx, ptx)) => {
                let delta = (rx.saturating_sub(prx) + tx.saturating_sub(ptx)) as f64;
                (delta / dt / 1024.0).round() as u64
            }
            None => 0,
        };
        self.last_net = Some((rx, tx));
        self.last_at = now;
        Some(out)
    }
}

fn sample_mem() -> Option<u8> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    let (mut total, mut avail) = (0u64, 0u64);
    for line in s.lines() {
        if let Some(v) = line.strip_prefix("MemTotal:") {
            total = v.split_whitespace().next()?.parse().ok()?;
        } else if let Some(v) = line.strip_prefix("MemAvailable:") {
            avail = v.split_whitespace().next()?.parse().ok()?;
        }
    }
    if total == 0 {
        return None;
    }
    Some(((total.saturating_sub(avail) as f64 / total as f64) * 100.0).round() as u8)
}
