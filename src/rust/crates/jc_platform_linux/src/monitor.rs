//! Linux /proc, /sys, and statvfs monitoring, hardware inventory, and throughput telemetry.

use crate::fs_ops::{read_proc_first_line, read_proc_or_sys_bytes};
use crate::memory::read_proc_meminfo;
use core::ffi::{CStr, c_char};
use jc_abi::copy_cstr;
use jc_abi::types::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct CpuSampleState {
    has_prev: bool,
    prev_idle: u64,
    prev_total: u64,
}

static CPU_STATE: Mutex<CpuSampleState> = Mutex::new(CpuSampleState {
    has_prev: false,
    prev_idle: 0,
    prev_total: 0,
});

struct LinuxIoState {
    has_prev: bool,
    prev_time: Instant,
    prev_net_rx: u64,
    prev_net_tx: u64,
    prev_disk_rd: u64,
    prev_disk_wr: u64,
}

static IO_STATE: OnceLock<Mutex<LinuxIoState>> = OnceLock::new();

#[derive(Clone, Copy)]
struct CachedLinuxHardware {
    cpu_logical_threads: u32,
    cpu_physical_cores: u32,
    total_memory_bytes: u64,
    device_name: [c_char; 128],
    cpu_name: [c_char; 128],
    os_display: [c_char; 128],
}

static CACHED_HW: OnceLock<CachedLinuxHardware> = OnceLock::new();
static GPU_BUSY_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static CPU_TEMP_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

fn io_mutex() -> &'static Mutex<LinuxIoState> {
    IO_STATE.get_or_init(|| {
        Mutex::new(LinuxIoState {
            has_prev: false,
            prev_time: Instant::now(),
            prev_net_rx: 0,
            prev_net_tx: 0,
            prev_disk_rd: 0,
            prev_disk_wr: 0,
        })
    })
}

fn parse_ascii_u64(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() {
        return None;
    }
    let mut val = 0u64;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(val)
}

fn parse_ascii_i64(bytes: &[u8]) -> Option<i64> {
    let s = core::str::from_utf8(bytes).ok()?.trim();
    s.parse::<i64>().ok()
}

fn parse_proc_stat_bytes(line_bytes: &[u8]) -> Option<(u64, u64)> {
    let line = core::str::from_utf8(line_bytes).ok()?;
    let line = line.lines().next()?;
    let mut parts = line.split_whitespace();
    let _prefix = parts.next()?;
    let mut total: u64 = 0;
    let mut idle: u64 = 0;
    let mut count: usize = 0;
    for tok in parts.take(8) {
        let val = parse_ascii_u64(tok.as_bytes())?;
        total = total.saturating_add(val);
        if count == 3 || count == 4 {
            idle = idle.saturating_add(val);
        }
        count += 1;
    }
    if count < 8 {
        return None;
    }
    Some((idle, total))
}

fn read_proc_stat() -> Option<(u64, u64)> {
    let line = read_proc_first_line::<256>("/proc/stat")?;
    parse_proc_stat_bytes(line.as_bytes())
}

fn sample_cpu(out: &mut jc_system_snapshot_t, flags: &mut u64) {
    // SAFETY: Standard POSIX `sysconf(_SC_NPROCESSORS_ONLN)`.
    let nprocs = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    if nprocs > 0 {
        out.logical_cpu_cores = nprocs as u32;
        *flags |= JC_SNAPSHOT_VALID_CPU_CORES;
    }

    let Some((mut curr_idle, mut curr_total)) = read_proc_stat() else {
        return;
    };

    let Ok(mut state) = CPU_STATE.lock() else {
        return;
    };
    if !state.has_prev {
        state.prev_idle = curr_idle;
        state.prev_total = curr_total;
        state.has_prev = true;
        drop(state);
        std::thread::sleep(Duration::from_millis(25));
        let Some((i2, t2)) = read_proc_stat() else {
            return;
        };
        curr_idle = i2;
        curr_total = t2;
        state = match CPU_STATE.lock() {
            Ok(s) => s,
            Err(_) => return,
        };
    }

    let delta_idle = curr_idle.saturating_sub(state.prev_idle);
    let delta_total = curr_total.saturating_sub(state.prev_total);
    state.prev_idle = curr_idle;
    state.prev_total = curr_total;

    if delta_total > 0 && delta_idle <= delta_total {
        let busy = (delta_total - delta_idle) as f64;
        out.cpu_usage_percent = ((busy * 100.0) / (delta_total as f64)).clamp(0.0, 100.0);
        *flags |= JC_SNAPSHOT_VALID_CPU_USAGE;
    }
}

fn sample_memory(out: &mut jc_system_snapshot_t, flags: &mut u64) {
    let Some(info) = read_proc_meminfo(false) else {
        return;
    };

    if info.mem_total_kb > 0 {
        out.memory_total_bytes = info.mem_total_kb.saturating_mul(1024);
        *flags |= JC_SNAPSHOT_VALID_MEM_TOTAL;

        if info.mem_available_kb > 0 {
            out.memory_available_bytes = info.mem_available_kb.saturating_mul(1024);
            out.memory_used_bytes = out
                .memory_total_bytes
                .saturating_sub(out.memory_available_bytes);
            *flags |= JC_SNAPSHOT_VALID_MEM_AVAILABLE | JC_SNAPSHOT_VALID_MEM_USED;
        } else if info.mem_free_kb > 0 {
            let avail_kb = info
                .mem_free_kb
                .saturating_add(info.buffers_kb)
                .saturating_add(info.cached_kb);
            out.memory_available_bytes = avail_kb.saturating_mul(1024);
            out.memory_used_bytes = out
                .memory_total_bytes
                .saturating_sub(out.memory_available_bytes);
            *flags |= JC_SNAPSHOT_VALID_MEM_AVAILABLE | JC_SNAPSHOT_VALID_MEM_USED;
        }

        if info.cached_kb > 0 || info.buffers_kb > 0 {
            out.memory_cached_bytes = info
                .cached_kb
                .saturating_add(info.buffers_kb)
                .saturating_mul(1024);
            *flags |= JC_SNAPSHOT_VALID_MEM_CACHED;
        }

        if info.swap_total_kb > 0 {
            out.swap_total_bytes = info.swap_total_kb.saturating_mul(1024);
            let used_kb = info.swap_total_kb.saturating_sub(info.swap_free_kb);
            out.swap_used_bytes = used_kb.saturating_mul(1024);
            *flags |= JC_SNAPSHOT_VALID_SWAP_TOTAL | JC_SNAPSHOT_VALID_SWAP_USED;
        }

        if info.commit_limit_kb > 0 && info.committed_as_kb > 0 {
            out.memory_commit_limit_bytes = info.commit_limit_kb.saturating_mul(1024);
            out.memory_committed_bytes = info.committed_as_kb.saturating_mul(1024);
            *flags |= JC_SNAPSHOT_VALID_MEM_COMMIT_LIMIT | JC_SNAPSHOT_VALID_MEM_COMMITTED;
        }
    }
}

fn sample_disks(out: &mut jc_system_snapshot_t, flags: &mut u64) {
    // SAFETY: zeroed libc::statvfs passed to statvfs("/") with null-terminated path.
    let mut stat: libc::statvfs = unsafe { core::mem::zeroed() };
    if unsafe { libc::statvfs(c"/".as_ptr(), &mut stat) } == 0 {
        #[allow(clippy::unnecessary_cast)]
        let (total_bytes, free_bytes, available_bytes) = {
            let block_sz = if stat.f_frsize > 0 {
                stat.f_frsize as u64
            } else {
                stat.f_bsize as u64
            };
            (
                (stat.f_blocks as u64).saturating_mul(block_sz),
                (stat.f_bfree as u64).saturating_mul(block_sz),
                (stat.f_bavail as u64).saturating_mul(block_sz),
            )
        };
        out.disks[0] = jc_disk_info_t {
            mount_point: [0; 32],
            total_bytes,
            free_bytes,
            available_bytes,
        };
        copy_cstr(&mut out.disks[0].mount_point, "/");
        out.disk_count = 1;
        *flags |= JC_SNAPSHOT_VALID_PRIMARY_DISK;
    }
}

fn is_whole_block_device(name: &str) -> bool {
    if let Some(tail) = name.strip_prefix("xvd") {
        return !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_lowercase());
    }
    if let Some(tail) = name.strip_prefix("sd").or_else(|| name.strip_prefix("vd")) {
        return !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_lowercase());
    }
    if let Some(tail) = name.strip_prefix("nvme") {
        return !tail.is_empty() && !tail.contains('p');
    }
    if let Some(tail) = name.strip_prefix("mmcblk") {
        return !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

fn parse_net_dev_bytes(raw: &[u8]) -> Option<(u64, u64, &'static str)> {
    let text = core::str::from_utf8(raw).ok()?;
    let (mut rx_total, mut tx_total) = (0u64, 0u64);
    let mut max_active = 0u64;
    let mut label = "Network";
    let mut any = false;

    for line in text.lines() {
        let Some((iface_raw, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface_raw.trim();
        if iface.is_empty() || iface == "lo" {
            continue;
        }
        let mut cols = rest.split_whitespace();
        let Some(r_tok) = cols.next() else {
            continue;
        };
        let Some(t_tok) = cols.nth(7) else {
            continue;
        };
        let (Some(r_bytes), Some(t_bytes)) = (
            parse_ascii_u64(r_tok.as_bytes()),
            parse_ascii_u64(t_tok.as_bytes()),
        ) else {
            continue;
        };

        rx_total = rx_total.saturating_add(r_bytes);
        tx_total = tx_total.saturating_add(t_bytes);
        any = true;
        let active = r_bytes.saturating_add(t_bytes);
        if active >= max_active {
            max_active = active;
            label = if iface.starts_with("wl") {
                "Wi-Fi"
            } else if iface.starts_with("en") || iface.starts_with("eth") {
                "Ethernet"
            } else {
                "Network"
            };
        }
    }
    if any {
        Some((rx_total, tx_total, label))
    } else {
        None
    }
}

fn read_net_totals() -> Option<(u64, u64, &'static str)> {
    let raw = read_proc_or_sys_bytes::<4096>("/proc/net/dev")?;
    parse_net_dev_bytes(raw.as_bytes())
}

fn parse_diskstats_bytes(raw: &[u8]) -> Option<(u64, u64)> {
    let text = core::str::from_utf8(raw).ok()?;
    let (mut rd_total, mut wr_total) = (0u64, 0u64);
    let mut any = false;
    for line in text.lines() {
        let mut cols = line.split_whitespace();
        // col 0: major, col 1: minor, col 2: dev name
        let Some(dev_name) = cols.nth(2) else {
            continue;
        };
        if !is_whole_block_device(dev_name) {
            continue;
        }
        // col 3..4 skipped -> col 5 is sectors read
        let Some(rd_tok) = cols.nth(2) else {
            continue;
        };
        // col 6..8 skipped -> col 9 is sectors written
        let Some(wr_tok) = cols.nth(3) else {
            continue;
        };
        if let (Some(r_sec), Some(w_sec)) = (
            parse_ascii_u64(rd_tok.as_bytes()),
            parse_ascii_u64(wr_tok.as_bytes()),
        ) {
            rd_total = rd_total.saturating_add(r_sec.saturating_mul(512));
            wr_total = wr_total.saturating_add(w_sec.saturating_mul(512));
            any = true;
        }
    }
    if any {
        Some((rd_total, wr_total))
    } else {
        None
    }
}

fn read_disk_totals() -> Option<(u64, u64)> {
    let raw = read_proc_or_sys_bytes::<8192>("/proc/diskstats")?;
    parse_diskstats_bytes(raw.as_bytes())
}

fn resolve_gpu_busy_path() -> Option<&'static Path> {
    GPU_BUSY_PATH
        .get_or_init(|| {
            for idx in 0..4 {
                let p = PathBuf::from(format!("/sys/class/drm/card{idx}/device/gpu_busy_percent"));
                if p.is_file() {
                    return Some(p);
                }
            }
            None
        })
        .as_deref()
}

fn resolve_cpu_temp_path() -> Option<&'static Path> {
    CPU_TEMP_PATH
        .get_or_init(|| {
            let mut fallback: Option<PathBuf> = None;
            for idx in 0..8 {
                let base = format!("/sys/class/thermal/thermal_zone{idx}");
                let temp_path = PathBuf::from(format!("{base}/temp"));
                if !temp_path.is_file() {
                    continue;
                }
                if fallback.is_none() {
                    fallback = Some(temp_path.clone());
                }
                if let Some(raw_type) = read_proc_or_sys_bytes::<64>(&format!("{base}/type"))
                    && let Ok(kind) = core::str::from_utf8(raw_type.as_bytes())
                {
                    let kind_t = kind.trim();
                    if matches!(
                        kind_t,
                        "x86_pkg_temp" | "k10temp" | "coretemp" | "zenpower" | "cpu-thermal"
                    ) {
                        return Some(temp_path);
                    }
                }
            }
            fallback
        })
        .as_deref()
}

/// Capture Linux system snapshot via `/proc`, `/sys`, and `statvfs`.
pub fn capture_system_snapshot(out: &mut jc_system_snapshot_t) -> bool {
    out.timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let mut flags = JC_SNAPSHOT_VALID_NONE;
    sample_cpu(out, &mut flags);
    sample_memory(out, &mut flags);
    sample_disks(out, &mut flags);
    out.validity_flags = flags;
    true
}

fn compute_cached_hardware_info() -> CachedLinuxHardware {
    // SAFETY: Plain zeroable buffer struct.
    let mut cached: CachedLinuxHardware = unsafe { core::mem::zeroed() };

    // SAFETY: Standard POSIX `sysconf(_SC_NPROCESSORS_ONLN)`.
    let nprocs = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    cached.cpu_logical_threads = if nprocs > 0 { nprocs as u32 } else { 0 };

    let mut host_buf = [0 as c_char; 128];
    // SAFETY: `gethostname` writes a null-terminated hostname into `host_buf`.
    let host = if unsafe { libc::gethostname(host_buf.as_mut_ptr(), host_buf.len() - 1) } == 0 {
        let s = unsafe { CStr::from_ptr(host_buf.as_ptr()) }
            .to_string_lossy()
            .trim()
            .to_string();
        if s.is_empty() { "Linux".to_string() } else { s }
    } else {
        "Linux".to_string()
    };
    let device_str = match read_proc_or_sys_bytes::<256>("/sys/class/dmi/id/product_name")
        .and_then(|raw| String::from_utf8(raw.as_bytes().to_vec()).ok())
    {
        Some(m) if !m.trim().is_empty() => format!("{host} \u{00B7} {}", m.trim()),
        _ => host,
    };
    copy_cstr(&mut cached.device_name, &device_str);

    let mut cpu_model = String::new();
    let mut phys_cores = 0u32;
    if let Some(raw_cpu) = read_proc_or_sys_bytes::<8192>("/proc/cpuinfo")
        && let Ok(cpuinfo) = core::str::from_utf8(raw_cpu.as_bytes())
    {
        for line in cpuinfo.lines() {
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            if cpu_model.is_empty() && k == "model name" {
                cpu_model = v.to_string();
            }
            if phys_cores == 0 && k == "cpu cores" {
                phys_cores = v.parse::<u32>().unwrap_or(0);
            }
            if !cpu_model.is_empty() && phys_cores > 0 {
                break;
            }
        }
    }
    cached.cpu_physical_cores = phys_cores;
    copy_cstr(
        &mut cached.cpu_name,
        if cpu_model.is_empty() {
            "CPU"
        } else {
            &cpu_model
        },
    );

    if let Some(info) = read_proc_meminfo(false) {
        cached.total_memory_bytes = info.mem_total_kb.saturating_mul(1024);
    }

    let mut os_pretty = String::new();
    if let Some(raw_os) = read_proc_or_sys_bytes::<2048>("/etc/os-release")
        && let Ok(osrel) = core::str::from_utf8(raw_os.as_bytes())
    {
        for line in osrel.lines() {
            if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                os_pretty = val.trim().trim_matches('"').to_string();
                break;
            }
        }
    }
    // SAFETY: zeroed `utsname` passed to POSIX `uname`.
    let mut uts: libc::utsname = unsafe { core::mem::zeroed() };
    if unsafe { libc::uname(&mut uts) } == 0 {
        let sysname = unsafe { CStr::from_ptr(uts.sysname.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let machine = unsafe { CStr::from_ptr(uts.machine.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if os_pretty.is_empty() {
            os_pretty = sysname;
        }
        os_pretty = format!("{os_pretty} \u{00B7} {machine}");
    }
    copy_cstr(
        &mut cached.os_display,
        if os_pretty.is_empty() {
            "Linux"
        } else {
            &os_pretty
        },
    );

    cached
}

/// Capture Linux hardware inventory from `/proc`, `/sys`, and `uname` (cached in `OnceLock`).
pub fn capture_hardware_info(out: &mut jc_hardware_info_t) -> bool {
    let saved_size = out.struct_size;
    let saved_abi = out.abi_version;
    // SAFETY: Caller-owned `jc_hardware_info_t` zero-initialized before copying cached fields.
    *out = unsafe { core::mem::zeroed() };
    out.struct_size = saved_size;
    out.abi_version = saved_abi;

    let cached = CACHED_HW.get_or_init(compute_cached_hardware_info);
    out.cpu_logical_threads = cached.cpu_logical_threads;
    out.cpu_physical_cores = cached.cpu_physical_cores;
    out.total_memory_bytes = cached.total_memory_bytes;
    out.device_name = cached.device_name;
    out.cpu_name = cached.cpu_name;
    out.os_display = cached.os_display;
    true
}

/// Capture Linux GPU %, thermal zone Celsius, network throughput, and disk throughput.
pub fn capture_device_telemetry(out: &mut jc_device_telemetry_t) -> bool {
    let saved_size = out.struct_size;
    let saved_abi = out.abi_version;
    // SAFETY: Zeroable C ABI output struct.
    *out = unsafe { core::mem::zeroed() };
    out.struct_size = saved_size;
    out.abi_version = saved_abi;
    copy_cstr(&mut out.net_adapter_label, "Network");

    let net_sample = read_net_totals();
    let disk_sample = read_disk_totals();
    if let Some((_, _, lbl)) = net_sample {
        copy_cstr(&mut out.net_adapter_label, lbl);
    }

    let mut flags = JC_TELEM_VALID_NONE;
    if let Ok(mut st) = io_mutex().lock() {
        let now = Instant::now();
        if st.has_prev {
            let dt = now.duration_since(st.prev_time).as_secs_f64();
            if dt > 0.01 {
                if let Some((rx, tx, _)) = net_sample {
                    out.net_download_bps = (rx.saturating_sub(st.prev_net_rx) as f64 / dt) as u64;
                    out.net_upload_bps = (tx.saturating_sub(st.prev_net_tx) as f64 / dt) as u64;
                    flags |= JC_TELEM_VALID_NET_IO;
                }
                if let Some((rd, wr)) = disk_sample {
                    out.disk_read_bps = (rd.saturating_sub(st.prev_disk_rd) as f64 / dt) as u64;
                    out.disk_write_bps = (wr.saturating_sub(st.prev_disk_wr) as f64 / dt) as u64;
                    flags |= JC_TELEM_VALID_DISK_IO;
                }
            }
        }
        st.prev_time = now;
        if let Some((rx, tx, _)) = net_sample {
            st.prev_net_rx = rx;
            st.prev_net_tx = tx;
        }
        if let Some((rd, wr)) = disk_sample {
            st.prev_disk_rd = rd;
            st.prev_disk_wr = wr;
        }
        st.has_prev = true;
    }

    if let Some(gpu_path) = resolve_gpu_busy_path().and_then(|p| p.to_str())
        && let Some(raw) = read_proc_or_sys_bytes::<64>(gpu_path)
        && let Some(pct) = parse_ascii_i64(raw.as_bytes())
    {
        out.gpu_usage_percent = (pct as f64).clamp(0.0, 100.0);
        flags |= JC_TELEM_VALID_GPU;
    }

    if let Some(temp_path) = resolve_cpu_temp_path().and_then(|p| p.to_str())
        && let Some(raw) = read_proc_or_sys_bytes::<64>(temp_path)
        && let Some(milli_c) = parse_ascii_i64(raw.as_bytes())
        && milli_c > 1000
        && milli_c < 150_000
    {
        out.cpu_temp_celsius = (milli_c as f64) / 1000.0;
        flags |= JC_TELEM_VALID_CPU_TEMP;
    }

    out.validity_flags = flags;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat_net_and_diskstats_zero_alloc_parsers() {
        let stat_sample = b"cpu  100 20 30 1000 50 0 10 0 0 0\ncpu0 50 10 15 500 25 0 5 0 0 0\n";
        let (idle, total) = parse_proc_stat_bytes(stat_sample).expect("cpu aggregate should parse");
        assert_eq!(idle, 1050);
        assert_eq!(total, 1210);

        let net_sample = b"\
Inter-|   Receive                                                |  Transmit\n\
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets\n\
    lo: 999999   100 0 0 0 0 0 0 999999 100\n\
 wlp2s0: 1048576 1200 0 0 0 0 0 0 262144 400\n\
  eth0: 1024    10   0 0 0 0 0 0 512    5\n";
        let (rx, tx, lbl) = parse_net_dev_bytes(net_sample).expect("net dev should parse");
        assert_eq!(rx, 1048576 + 1024);
        assert_eq!(tx, 262144 + 512);
        assert_eq!(lbl, "Wi-Fi");

        assert!(is_whole_block_device("sda"));
        assert!(is_whole_block_device("vda"));
        assert!(is_whole_block_device("xvda"));
        assert!(is_whole_block_device("nvme0n1"));
        assert!(is_whole_block_device("mmcblk0"));
        assert!(!is_whole_block_device("sda1"));
        assert!(!is_whole_block_device("xvda1"));
        assert!(!is_whole_block_device("nvme0n1p1"));
        assert!(!is_whole_block_device("mmcblk0p1"));
        assert!(!is_whole_block_device("loop0"));

        let disk_sample = b"\
   8       0 sda 10 0 200 5 20 0 400 10 0 5 15\n\
   8       1 sda1 10 0 200 5 20 0 400 10 0 5 15\n\
 259       0 nvme0n1 5 0 100 1 10 0 200 2 0 1 3\n";
        let (rd, wr) = parse_diskstats_bytes(disk_sample).expect("diskstats should parse");
        assert_eq!(rd, (200 + 100) * 512);
        assert_eq!(wr, (400 + 200) * 512);
    }
}
