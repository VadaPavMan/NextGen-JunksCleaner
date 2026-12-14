//! Linux memory visibility (`/proc/meminfo`) and explicit root-only cache/sync adapter.

use crate::fs_ops::read_proc_or_sys_bytes;
use jc_abi::copy_cstr;
use jc_abi::types::*;
use std::fs::OpenOptions;
use std::io::Write;
use std::mem::zeroed;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Default, Clone, Copy)]
pub(crate) struct LinuxMeminfo {
    pub(crate) mem_total_kb: u64,
    pub(crate) mem_free_kb: u64,
    pub(crate) mem_available_kb: u64,
    pub(crate) buffers_kb: u64,
    pub(crate) cached_kb: u64,
    pub(crate) dirty_kb: u64,
    pub(crate) swap_total_kb: u64,
    pub(crate) swap_free_kb: u64,
    pub(crate) commit_limit_kb: u64,
    pub(crate) committed_as_kb: u64,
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

/// Single-pass `/proc/meminfo` parser with early exit once all target fields are seen.
pub(crate) fn parse_meminfo_bytes(bytes: &[u8], need_dirty: bool) -> LinuxMeminfo {
    let mut info = LinuxMeminfo::default();
    let target_mask: u16 = if need_dirty { 0x3FF } else { 0x1FF };
    let mut seen: u16 = 0;

    for raw_line in bytes.split(|&b| b == b'\n') {
        let mut i = 0;
        while i < raw_line.len() && raw_line[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= raw_line.len() {
            continue;
        }
        let key_start = i;
        while i < raw_line.len() && !raw_line[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = &raw_line[key_start..i];
        while i < raw_line.len() && raw_line[i].is_ascii_whitespace() {
            i += 1;
        }
        let val_start = i;
        while i < raw_line.len() && raw_line[i].is_ascii_digit() {
            i += 1;
        }
        let Some(val) = parse_ascii_u64(&raw_line[val_start..i]) else {
            continue;
        };

        match key {
            b"MemTotal:" => {
                info.mem_total_kb = val;
                seen |= 1 << 0;
            }
            b"MemFree:" => {
                info.mem_free_kb = val;
                seen |= 1 << 1;
            }
            b"MemAvailable:" => {
                info.mem_available_kb = val;
                seen |= 1 << 2;
            }
            b"Buffers:" => {
                info.buffers_kb = val;
                seen |= 1 << 3;
            }
            b"Cached:" => {
                info.cached_kb = val;
                seen |= 1 << 4;
            }
            b"SwapTotal:" => {
                info.swap_total_kb = val;
                seen |= 1 << 5;
            }
            b"SwapFree:" => {
                info.swap_free_kb = val;
                seen |= 1 << 6;
            }
            b"CommitLimit:" => {
                info.commit_limit_kb = val;
                seen |= 1 << 7;
            }
            b"Committed_AS:" => {
                info.committed_as_kb = val;
                seen |= 1 << 8;
            }
            b"Dirty:" if need_dirty => {
                info.dirty_kb = val;
                seen |= 1 << 9;
            }
            _ => {}
        }

        if seen == target_mask {
            break;
        }
    }
    info
}

pub(crate) fn read_proc_meminfo(need_dirty: bool) -> Option<LinuxMeminfo> {
    let raw = read_proc_or_sys_bytes::<4096>("/proc/meminfo")?;
    Some(parse_meminfo_bytes(raw.as_bytes(), need_dirty))
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn new_details_struct() -> jc_memory_details_t {
    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut d: jc_memory_details_t = unsafe { zeroed() };
    d.struct_size = core::mem::size_of::<jc_memory_details_t>() as u32;
    d.abi_version = JC_CURRENT_ABI_VERSION;
    d
}

struct OpReportSpec<'a> {
    op_flag: u32,
    op_status: jc_memory_op_status_t,
    native_status: i32,
    duration_ms: u64,
    avail_before: u64,
    avail_after: u64,
    message: &'a str,
}

fn add_report(out_result: &mut jc_memory_clean_ex_result_t, spec: OpReportSpec<'_>) {
    let idx = out_result.op_report_count as usize;
    if idx >= JC_MAX_MEMORY_OP_REPORTS {
        return;
    }

    out_result.operations_attempted |= spec.op_flag;
    if spec.op_status == JC_MEM_OP_STATUS_SUCCESS {
        out_result.operations_succeeded |= spec.op_flag;
    } else if spec.op_status == JC_MEM_OP_STATUS_UNSUPPORTED {
        out_result.operations_unsupported |= spec.op_flag;
    } else {
        out_result.operations_failed |= spec.op_flag;
    }

    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut report: jc_memory_op_report_t = unsafe { zeroed() };
    report.operation_flag = spec.op_flag;
    report.op_status = spec.op_status;
    report.native_status = spec.native_status;
    report.is_ntstatus = 0;
    report.duration_ms = spec.duration_ms;
    report.available_before_bytes = spec.avail_before;
    report.available_after_bytes = spec.avail_after;
    report.available_delta_bytes = if spec.avail_after >= spec.avail_before {
        (spec.avail_after - spec.avail_before).min(i64::MAX as u64) as i64
    } else {
        -((spec.avail_before - spec.avail_after).min(i64::MAX as u64) as i64)
    };
    copy_cstr(&mut report.message, spec.message);

    out_result.op_reports[idx] = report;
    out_result.op_report_count += 1;
}

/// Check whether the current Linux process runs with effective UID 0 (`root`).
pub fn is_process_elevated() -> bool {
    // SAFETY: `geteuid` is thread-safe and takes no arguments.
    unsafe { libc::geteuid() == 0 }
}

/// Populate `out_details` from `/proc/meminfo` and `_SC_PAGESIZE`.
pub fn capture_memory_details(out_details: &mut jc_memory_details_t) -> bool {
    let saved_size = out_details.struct_size;
    let saved_abi = out_details.abi_version;
    // SAFETY: Plain `#[repr(C)]` zeroable struct; preserving caller header right away.
    *out_details = unsafe { zeroed() };
    out_details.struct_size = saved_size;
    out_details.abi_version = saved_abi;
    out_details.timestamp_ms = now_epoch_ms();

    // SAFETY: Standard POSIX `sysconf(_SC_PAGESIZE)` query.
    let page_sz = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_sz > 0 {
        out_details.page_size_bytes = page_sz as u32;
    }

    let Some(info) = read_proc_meminfo(true) else {
        return false;
    };

    let mem_total_kb = info.mem_total_kb;
    let mem_free_kb = info.mem_free_kb;
    let mem_available_kb = info.mem_available_kb;
    let buffers_kb = info.buffers_kb;
    let cached_kb = info.cached_kb;
    let dirty_kb = info.dirty_kb;
    let swap_total_kb = info.swap_total_kb;
    let swap_free_kb = info.swap_free_kb;
    let commit_limit_kb = info.commit_limit_kb;
    let committed_as_kb = info.committed_as_kb;

    let mut validity = JC_MEM_DETAIL_VALID_NONE;
    if mem_total_kb > 0 {
        out_details.physical_total_bytes = mem_total_kb.saturating_mul(1024);
        out_details.physical_available_bytes = if mem_available_kb > 0 {
            mem_available_kb.saturating_mul(1024)
        } else {
            (mem_free_kb + buffers_kb + cached_kb).saturating_mul(1024)
        };
        let used = out_details
            .physical_total_bytes
            .saturating_sub(out_details.physical_available_bytes);
        out_details.memory_load_percent =
            ((used.saturating_mul(100)) / out_details.physical_total_bytes) as u32;
        validity |= JC_MEM_DETAIL_VALID_PHYS;
    }

    if swap_total_kb > 0 {
        out_details.pagefile_total_bytes = swap_total_kb.saturating_mul(1024);
        out_details.pagefile_available_bytes = swap_free_kb.saturating_mul(1024);
        validity |= JC_MEM_DETAIL_VALID_PAGEFILE;
    }

    if commit_limit_kb > 0 {
        out_details.commit_total_bytes = committed_as_kb.saturating_mul(1024);
        out_details.commit_limit_bytes = commit_limit_kb.saturating_mul(1024);
        validity |= JC_MEM_DETAIL_VALID_COMMIT;
    }

    if cached_kb > 0 || buffers_kb > 0 {
        out_details.system_cache_bytes = (cached_kb + buffers_kb).saturating_mul(1024);
        validity |= JC_MEM_DETAIL_VALID_SYSTEM_CACHE;
    }

    out_details.free_bytes = mem_free_kb.saturating_mul(1024);
    out_details.modified_bytes = dirty_kb.saturating_mul(1024);
    out_details.validity_flags = validity;
    (validity & JC_MEM_DETAIL_VALID_PHYS) != 0
}

fn run_sync_op(out_result: &mut jc_memory_clean_ex_result_t, flag: u32, label: &str) {
    let mut b = new_details_struct();
    capture_memory_details(&mut b);
    let start = Instant::now();
    // SAFETY: Standard POSIX filesystem buffer sync.
    unsafe { libc::sync() };
    let ms = start.elapsed().as_millis() as u64;
    let mut a = new_details_struct();
    capture_memory_details(&mut a);
    add_report(
        out_result,
        OpReportSpec {
            op_flag: flag,
            op_status: JC_MEM_OP_STATUS_SUCCESS,
            native_status: 0,
            duration_ms: ms,
            avail_before: b.physical_available_bytes,
            avail_after: a.physical_available_bytes,
            message: label,
        },
    );
}

fn run_drop_op(out_result: &mut jc_memory_clean_ex_result_t, flag: u32, label: &str) {
    let mut b = new_details_struct();
    capture_memory_details(&mut b);
    let start = Instant::now();

    let (st, err, msg) = if is_process_elevated() {
        // SAFETY: Sync dirty buffers before dropping clean caches via procfs.
        unsafe { libc::sync() };
        match OpenOptions::new()
            .write(true)
            .open("/proc/sys/vm/drop_caches")
        {
            Ok(mut f) => match f.write_all(b"3\n") {
                Ok(()) => (JC_MEM_OP_STATUS_SUCCESS, 0, format!("{label} completed")),
                Err(_) => (
                    JC_MEM_OP_STATUS_FAILED,
                    libc::EIO,
                    "Failed to write /proc/sys/vm/drop_caches".to_string(),
                ),
            },
            Err(_) => (
                JC_MEM_OP_STATUS_FAILED,
                libc::EIO,
                "Failed to open /proc/sys/vm/drop_caches".to_string(),
            ),
        }
    } else {
        (
            JC_MEM_OP_STATUS_PERMISSION_DENIED,
            libc::EACCES,
            format!("{label} requires root privileges on Linux"),
        )
    };

    let ms = start.elapsed().as_millis() as u64;
    let mut a = new_details_struct();
    capture_memory_details(&mut a);
    add_report(
        out_result,
        OpReportSpec {
            op_flag: flag,
            op_status: st,
            native_status: err,
            duration_ms: ms,
            avail_before: b.physical_available_bytes,
            avail_after: a.physical_available_bytes,
            message: &msg,
        },
    );
}

/// Execute supported Linux memory sync/cache operations and report Windows-only areas cleanly.
pub fn execute_memory_operations(
    operations_mask: u32,
    _excluded_processes: &[String],
    _trim_own_working_set: bool,
    out_result: &mut jc_memory_clean_ex_result_t,
) -> jc_status_t {
    if operations_mask == JC_MEM_OP_NONE {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    out_result.before_details = new_details_struct();
    capture_memory_details(&mut out_result.before_details);
    let before_avail = out_result.before_details.physical_available_bytes;
    let total_start = Instant::now();

    if (operations_mask & JC_MEM_OP_WORKING_SETS) != 0 {
        add_report(
            out_result,
            OpReportSpec {
                op_flag: JC_MEM_OP_WORKING_SETS,
                op_status: JC_MEM_OP_STATUS_UNSUPPORTED,
                native_status: 0,
                duration_ms: 0,
                avail_before: before_avail,
                avail_after: before_avail,
                message: "Per-process working-set trim is Windows-only",
            },
        );
    }
    if (operations_mask & JC_MEM_OP_SYSTEM_CACHE) != 0 {
        run_drop_op(out_result, JC_MEM_OP_SYSTEM_CACHE, "Page cache drop");
    }
    if (operations_mask & JC_MEM_OP_MODIFIED_LIST) != 0 {
        run_sync_op(
            out_result,
            JC_MEM_OP_MODIFIED_LIST,
            "Dirty pages synced to disk via sync()",
        );
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LIST) != 0 {
        run_drop_op(
            out_result,
            JC_MEM_OP_STANDBY_LIST,
            "Standby/page cache drop",
        );
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LOW_PRIORITY) != 0 {
        run_drop_op(
            out_result,
            JC_MEM_OP_STANDBY_LOW_PRIORITY,
            "Low-priority cache drop",
        );
    }
    if (operations_mask & JC_MEM_OP_COMBINED_LIST) != 0 {
        add_report(
            out_result,
            OpReportSpec {
                op_flag: JC_MEM_OP_COMBINED_LIST,
                op_status: JC_MEM_OP_STATUS_UNSUPPORTED,
                native_status: 0,
                duration_ms: 0,
                avail_before: before_avail,
                avail_after: before_avail,
                message: "Windows memory combining is unsupported on Linux",
            },
        );
    }
    if (operations_mask & JC_MEM_OP_REGISTRY_CACHE) != 0 {
        add_report(
            out_result,
            OpReportSpec {
                op_flag: JC_MEM_OP_REGISTRY_CACHE,
                op_status: JC_MEM_OP_STATUS_UNSUPPORTED,
                native_status: 0,
                duration_ms: 0,
                avail_before: before_avail,
                avail_after: before_avail,
                message: "Windows registry reconciliation is unsupported on Linux",
            },
        );
    }
    if (operations_mask & JC_MEM_OP_MODIFIED_FILE_CACHE) != 0 {
        run_sync_op(
            out_result,
            JC_MEM_OP_MODIFIED_FILE_CACHE,
            "Filesystem buffers synced via sync()",
        );
    }

    out_result.total_duration_ms = total_start.elapsed().as_millis() as u64;
    out_result.after_details = new_details_struct();
    capture_memory_details(&mut out_result.after_details);

    if out_result.operations_succeeded == out_result.operations_attempted {
        return JC_OK;
    }
    if out_result.operations_succeeded > 0 {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    if out_result.operations_unsupported == out_result.operations_attempted {
        return JC_ERROR_UNSUPPORTED;
    }
    if !is_process_elevated() {
        return JC_ERROR_PERMISSION_DENIED;
    }
    JC_ERROR_UNSUPPORTED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_parser_handles_early_exit_and_all_fields() {
        let sample = b"\
MemTotal:       16384000 kB\n\
MemFree:         2000000 kB\n\
MemAvailable:    8192000 kB\n\
Buffers:          512000 kB\n\
Cached:          4096000 kB\n\
SwapTotal:       4194304 kB\n\
SwapFree:        4194300 kB\n\
Dirty:              1024 kB\n\
CommitLimit:    12386304 kB\n\
Committed_AS:    6000000 kB\n\
HugePages_Total:       0\n";
        let full = parse_meminfo_bytes(sample, true);
        assert_eq!(full.mem_total_kb, 16_384_000);
        assert_eq!(full.mem_free_kb, 2_000_000);
        assert_eq!(full.mem_available_kb, 8_192_000);
        assert_eq!(full.buffers_kb, 512_000);
        assert_eq!(full.cached_kb, 4_096_000);
        assert_eq!(full.swap_total_kb, 4_194_304);
        assert_eq!(full.swap_free_kb, 4_194_300);
        assert_eq!(full.dirty_kb, 1_024);
        assert_eq!(full.commit_limit_kb, 12_386_304);
        assert_eq!(full.committed_as_kb, 6_000_000);
    }
}
