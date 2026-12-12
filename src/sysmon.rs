use crate::gpu_amd::{AmdGpuSampler, GpuMetrics};
use std::collections::VecDeque;
use sysinfo::{Networks, System};

#[derive(Debug, Clone)]
pub struct ProcRow {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_mb: u64,
}

#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub cpu_pct: f32,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub rx_kbps: f64,
    pub tx_kbps: f64,
    pub gpu: GpuMetrics,
    pub top_processes: Vec<ProcRow>,
}

pub struct RingHistory {
    buf: VecDeque<f32>,
    cap: usize,
}

impl RingHistory {
    pub fn new(cap: usize) -> Self {
        Self {
            buf: VecDeque::with_capacity(cap),
            cap,
        }
    }

    pub fn push(&mut self, val: f32) {
        if self.buf.len() >= self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(val);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.buf.len()
    }
}

pub struct SysMonitor {
    sys: System,
    networks: Networks,
    gpu: AmdGpuSampler,
    pub cpu_history: RingHistory,
}

impl SysMonitor {
    pub fn new() -> Self {
        let mut sys = System::new_all();
        sys.refresh_all();
        let networks = Networks::new_with_refreshed_list();
        Self {
            sys,
            networks,
            gpu: AmdGpuSampler::new(),
            cpu_history: RingHistory::new(60),
        }
    }

    pub fn sample(&mut self, interval_secs: f64, sort_by_mem: bool) -> SystemSnapshot {
        self.sys.refresh_cpu();
        self.sys.refresh_memory();
        self.sys.refresh_processes();
        self.networks.refresh();

        let cpu_pct = self.sys.global_cpu_info().cpu_usage();
        self.cpu_history.push(cpu_pct);

        let ram_used_gb = self.sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
        let ram_total_gb = self.sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);

        let mut rx_bytes: u64 = 0;
        let mut tx_bytes: u64 = 0;
        for (_name, data) in self.networks.iter() {
            rx_bytes += data.received();
            tx_bytes += data.transmitted();
        }
        let denom = (1024.0 * interval_secs).max(1.0);
        let rx_kbps = rx_bytes as f64 / denom;
        let tx_kbps = tx_bytes as f64 / denom;

        let cores = self.sys.cpus().len().max(1) as f32;
        let mut procs: Vec<ProcRow> = self
            .sys
            .processes()
            .iter()
            .map(|(pid, p)| ProcRow {
                pid: pid.as_u32(),
                name: p.name().to_string(),
                cpu_pct: (p.cpu_usage() / cores).clamp(0.0, 100.0),
                mem_mb: p.memory() / (1024 * 1024),
            })
            .collect();

        if sort_by_mem {
            procs.sort_by(|a, b| b.mem_mb.cmp(&a.mem_mb));
        } else {
            procs.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
        }
        procs.truncate(60);

        SystemSnapshot {
            cpu_pct,
            ram_used_gb,
            ram_total_gb,
            rx_kbps,
            tx_kbps,
            gpu: self.gpu.sample(),
            top_processes: procs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_history_cap() {
        let mut ring = RingHistory::new(60);
        for i in 0..80 {
            ring.push(i as f32);
        }
        assert_eq!(ring.len(), 60);
    }
}

