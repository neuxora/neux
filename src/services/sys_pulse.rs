//! Lightweight Win32 system telemetry sampler (CPU %, RAM GB/%, Network down/up KB/s).
//!
//! Uses direct Win32 FFI (`GetSystemTimes`, `GlobalMemoryStatusEx`, `GetIfTable`) so no extra
//! `windows` crate features are required.

use std::time::Instant;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SystemPulse {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
}

/// Stateful sampler that tracks previous CPU tick counts and network octet counters
/// to compute accurate deltas on each `sample()` call.
pub struct SysPulseSampler {
    prev_cpu: Option<(u64, u64, u64)>,
    prev_net: Option<(u64, u64)>,
    prev_time: Option<Instant>,
}

impl Default for SysPulseSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SysPulseSampler {
    pub fn new() -> Self {
        Self {
            prev_cpu: read_cpu_times(),
            prev_net: read_net_octets(),
            prev_time: Some(Instant::now()),
        }
    }

    pub fn sample(&mut self) -> SystemPulse {
        let now = Instant::now();
        let elapsed_secs = self
            .prev_time
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .unwrap_or(0.0);

        let curr_cpu = read_cpu_times();
        let cpu_pct = match (self.prev_cpu, curr_cpu) {
            (Some(prev), Some(curr)) => compute_cpu_pct(prev, curr),
            _ => 0.0,
        };
        if curr_cpu.is_some() {
            self.prev_cpu = curr_cpu;
        }

        let (ram_pct, ram_used_gb, ram_total_gb) = read_memory_stats().unwrap_or((0.0, 0.0, 0.0));

        let curr_net = read_net_octets();
        let (net_down_kbps, net_up_kbps) = match (self.prev_net, curr_net) {
            (Some((prev_in, prev_out)), Some((curr_in, curr_out))) => (
                compute_net_kbps(prev_in, curr_in, elapsed_secs),
                compute_net_kbps(prev_out, curr_out, elapsed_secs),
            ),
            _ => (0.0, 0.0),
        };
        if curr_net.is_some() {
            self.prev_net = curr_net;
        }

        self.prev_time = Some(now);

        SystemPulse {
            cpu_pct,
            ram_pct,
            ram_used_gb,
            ram_total_gb,
            net_down_kbps,
            net_up_kbps,
        }
    }
}

/// Compute CPU usage percentage (0.0..=100.0) from `(idle, kernel, user)` FILETIME ticks.
/// On Windows, `kernel` includes `idle`.
pub fn compute_cpu_pct(prev: (u64, u64, u64), curr: (u64, u64, u64)) -> f32 {
    let d_idle = curr.0.saturating_sub(prev.0);
    let d_kernel = curr.1.saturating_sub(prev.1);
    let d_user = curr.2.saturating_sub(prev.2);
    let total = d_kernel.saturating_add(d_user);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(d_idle);
    ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
}

/// Compute throughput in KB/s (1024 B/s) from byte counter deltas and elapsed seconds.
pub fn compute_net_kbps(prev_bytes: u64, curr_bytes: u64, elapsed_secs: f64) -> f32 {
    if elapsed_secs <= 0.001 || curr_bytes < prev_bytes {
        return 0.0;
    }
    let delta = curr_bytes - prev_bytes;
    ((delta as f64) / 1024.0 / elapsed_secs) as f32
}

/// Format a KB/s network rate into a compact human-readable string (e.g. `"0 KB/s"`, `"320 KB/s"`, `"1.4 MB/s"`).
pub fn format_rate(kbps: f32) -> String {
    if !kbps.is_finite() || kbps < 0.5 {
        return "0 KB/s".to_string();
    }
    if kbps >= 1024.0 * 1024.0 {
        format!("{:.1} GB/s", kbps / (1024.0 * 1024.0))
    } else if kbps >= 1024.0 {
        format!("{:.1} MB/s", kbps / 1024.0)
    } else {
        format!("{} KB/s", kbps.round() as u32)
    }
}

#[cfg(windows)]
mod win_ffi {
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const NO_ERROR: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    impl FileTime {
        fn to_u64(self) -> u64 {
            ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64)
        }
    }

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    struct MibIfRow {
        wsz_name: [u16; 256],
        dw_index: u32,
        dw_type: u32,
        dw_mtu: u32,
        dw_speed: u32,
        dw_phys_addr_len: u32,
        b_phys_addr: [u8; 8],
        dw_admin_status: u32,
        dw_oper_status: u32,
        dw_last_change: u32,
        dw_in_octets: u32,
        dw_in_ucast_pkts: u32,
        dw_in_nucast_pkts: u32,
        dw_in_discards: u32,
        dw_in_errors: u32,
        dw_in_unknown_protos: u32,
        dw_out_octets: u32,
        dw_out_ucast_pkts: u32,
        dw_out_nucast_pkts: u32,
        dw_out_discards: u32,
        dw_out_errors: u32,
        dw_out_qlen: u32,
        dw_descr_len: u32,
        b_descr: [u8; 256],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(
            lp_idle_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIfTable(p_if_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
    }

    pub fn read_cpu_times() -> Option<(u64, u64, u64)> {
        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok != 0 {
            Some((idle.to_u64(), kernel.to_u64(), user.to_u64()))
        } else {
            None
        }
    }

    pub fn read_memory_stats() -> Option<(f32, f32, f32)> {
        let mut ms = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        let ok = unsafe { GlobalMemoryStatusEx(&mut ms) };
        if ok == 0 || ms.ull_total_phys == 0 {
            return None;
        }
        const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
        let used_bytes = ms.ull_total_phys.saturating_sub(ms.ull_avail_phys);
        let ram_total_gb = (ms.ull_total_phys as f64 / GIB) as f32;
        let ram_used_gb = (used_bytes as f64 / GIB) as f32;
        let ram_pct = ((used_bytes as f64 / ms.ull_total_phys as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((ram_pct, ram_used_gb, ram_total_gb))
    }

    pub fn read_net_octets() -> Option<(u64, u64)> {
        let mut size: u32 = 0;
        unsafe {
            let _ = GetIfTable(std::ptr::null_mut(), &mut size, 0);
        }
        if size < 4 {
            return None;
        }
        // Allocate a u32-aligned buffer large enough for MIB_IFTABLE.
        let mut words = vec![0u32; (size as usize).div_ceil(4)];
        let ret = unsafe { GetIfTable(words.as_mut_ptr() as *mut u8, &mut size, 0) };
        if ret != NO_ERROR {
            return None;
        }
        let count = words[0] as usize;
        let row_size = std::mem::size_of::<MibIfRow>();
        let max_rows = (size as usize).saturating_sub(4) / row_size;
        let n = count.min(max_rows);

        let mut total_in: u64 = 0;
        let mut total_out: u64 = 0;
        let rows_ptr = unsafe { (words.as_ptr() as *const u8).add(4) as *const MibIfRow };
        for i in 0..n {
            let row = unsafe { &*rows_ptr.add(i) };
            if row.dw_type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            total_in = total_in.saturating_add(row.dw_in_octets as u64);
            total_out = total_out.saturating_add(row.dw_out_octets as u64);
        }
        Some((total_in, total_out))
    }
}

#[cfg(windows)]
use win_ffi::{read_cpu_times, read_memory_stats, read_net_octets};

#[cfg(not(windows))]
fn read_cpu_times() -> Option<(u64, u64, u64)> {
    None
}

#[cfg(not(windows))]
fn read_memory_stats() -> Option<(f32, f32, f32)> {
    None
}

#[cfg(not(windows))]
fn read_net_octets() -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_rate_covers_kb_mb_gb_and_edge_cases() {
        assert_eq!(format_rate(0.0), "0 KB/s");
        assert_eq!(format_rate(0.4), "0 KB/s");
        assert_eq!(format_rate(-12.0), "0 KB/s");
        assert_eq!(format_rate(f32::NAN), "0 KB/s");
        assert_eq!(format_rate(f32::INFINITY), "0 KB/s");
        assert_eq!(format_rate(320.0), "320 KB/s");
        assert_eq!(format_rate(1023.4), "1023 KB/s");
        assert_eq!(format_rate(1024.0), "1.0 MB/s");
        assert_eq!(format_rate(1.4 * 1024.0), "1.4 MB/s");
        assert_eq!(format_rate(2.5 * 1024.0 * 1024.0), "2.5 GB/s");
    }

    #[test]
    fn compute_cpu_pct_calculates_busy_ratio() {
        // kernel delta = 100 (includes 75 idle), user delta = 100 -> total = 200, busy = 125 -> 62.5%
        let pct = compute_cpu_pct((1000, 2000, 500), (1075, 2100, 600));
        assert!((pct - 62.5).abs() < 0.01);

        // 100% idle
        let idle = compute_cpu_pct((100, 100, 0), (200, 200, 0));
        assert!((idle - 0.0).abs() < 0.01);

        // 100% busy
        let full = compute_cpu_pct((100, 100, 0), (100, 150, 50));
        assert!((full - 100.0).abs() < 0.01);

        // Zero delta -> 0%
        assert_eq!(compute_cpu_pct((50, 50, 50), (50, 50, 50)), 0.0);
    }

    #[test]
    fn compute_net_kbps_handles_deltas_and_wrap() {
        // 512 KiB over 2.0s = 256 KB/s
        let rate = compute_net_kbps(1000, 1000 + 512 * 1024, 2.0);
        assert!((rate - 256.0).abs() < 0.01);

        // Counter wrap / decrease -> 0.0
        assert_eq!(compute_net_kbps(5000, 100, 1.0), 0.0);

        // Near-zero elapsed time -> 0.0
        assert_eq!(compute_net_kbps(0, 1024 * 1024, 0.0), 0.0);
    }
}
