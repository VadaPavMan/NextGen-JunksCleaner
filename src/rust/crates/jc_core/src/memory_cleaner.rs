//! Platform-neutral memory details, 7-area WinMemoryCleaner orchestration, and helper entry points.

use core::ffi::CStr;
use core::mem::{size_of, zeroed};
use jc_abi::types::*;

const MAX_EXCLUSION_NAMES: u32 = 4096;

/// Check whether the current host process holds elevated privileges (Administrator / root).
pub fn is_process_elevated() -> bool {
    #[cfg(windows)]
    {
        jc_platform_windows::memory::is_process_elevated()
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::memory::is_process_elevated()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

/// Capture detailed physical, commit/pagefile, system cache, and memory-list telemetry.
pub fn capture_memory_details(out_details: &mut jc_memory_details_t) -> jc_status_t {
    #[cfg(windows)]
    let ok = jc_platform_windows::memory::capture_memory_details(out_details);
    #[cfg(target_os = "linux")]
    let ok = jc_platform_linux::memory::capture_memory_details(out_details);
    #[cfg(not(any(windows, target_os = "linux")))]
    let ok = {
        let _ = out_details;
        false
    };
    if ok { JC_OK } else { JC_ERROR_INTERNAL }
}

/// Execute ordered platform memory operations directly from Rust slices (shared by FFI & helper).
pub fn execute_memory_operations_slice(
    operations_mask: u32,
    excluded_processes: &[String],
    trim_own_working_set: bool,
    out_result: &mut jc_memory_clean_ex_result_t,
) -> jc_status_t {
    if operations_mask == JC_MEM_OP_NONE {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let saved_size = out_result.struct_size;
    let saved_abi = out_result.abi_version;
    // SAFETY: Plain `#[repr(C)]` zeroable struct; preserving caller header right away.
    *out_result = unsafe { zeroed() };
    out_result.struct_size = saved_size;
    out_result.abi_version = saved_abi;

    #[cfg(windows)]
    {
        jc_platform_windows::memory::execute_memory_operations(
            operations_mask,
            excluded_processes,
            trim_own_working_set,
            out_result,
        )
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::memory::execute_memory_operations(
            operations_mask,
            excluded_processes,
            trim_own_working_set,
            out_result,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (excluded_processes, trim_own_working_set);
        JC_ERROR_UNSUPPORTED
    }
}

/// Execute extended WinMemoryCleaner-parity memory operations from validated C ABI parameters.
///
/// # Safety
/// If `params.exclusion_count > 0`, `params.excluded_process_names` must point to at least
/// `exclusion_count` C-string pointers, each either null or a valid null-terminated string.
pub unsafe fn execute_memory_operations(
    params: &jc_memory_clean_ex_params_t,
    out_result: &mut jc_memory_clean_ex_result_t,
) -> jc_status_t {
    if params.operations_mask == JC_MEM_OP_NONE {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if params.exclusion_count > MAX_EXCLUSION_NAMES {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if params.exclusion_count > 0
        && (params.excluded_process_names.is_null() || !params.excluded_process_names.is_aligned())
    {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let mut exclusions = Vec::with_capacity(params.exclusion_count as usize);
    if params.exclusion_count > 0 {
        // SAFETY: Caller verified non-null, aligned array of length `exclusion_count`.
        let ptr_slice = unsafe {
            core::slice::from_raw_parts(
                params.excluded_process_names,
                params.exclusion_count as usize,
            )
        };
        for &c_ptr in ptr_slice {
            if !c_ptr.is_null() {
                // SAFETY: Non-null entry validated null-terminated by C ABI contract.
                let s = unsafe { CStr::from_ptr(c_ptr) }.to_string_lossy();
                if !s.is_empty() {
                    exclusions.push(s.into_owned());
                }
            }
        }
    }

    execute_memory_operations_slice(
        params.operations_mask,
        &exclusions,
        params.trim_own_working_set != 0,
        out_result,
    )
}

/// Execute legacy summary memory cleaning with before/after physical RAM reclamation totals.
pub fn execute_memory_clean(
    params: &jc_memory_clean_params_t,
    out_result: &mut jc_memory_clean_result_t,
) -> jc_status_t {
    if params.operations_mask == JC_MEM_OP_NONE {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    out_result.before_used_bytes = 0;
    out_result.after_used_bytes = 0;
    out_result.bytes_reclaimed = 0;
    out_result.operations_attempted = 0;
    out_result.operations_succeeded = 0;
    out_result.operations_failed = 0;
    out_result.processes_trimmed = 0;
    out_result.processes_failed = 0;
    out_result.reserved = 0;

    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut snap_before: jc_system_snapshot_t = unsafe { zeroed() };
    snap_before.struct_size = size_of::<jc_system_snapshot_t>() as u32;
    snap_before.abi_version = JC_CURRENT_ABI_VERSION;
    if crate::monitor::capture_system_snapshot(&mut snap_before) == JC_OK {
        out_result.before_used_bytes = snap_before.memory_used_bytes;
    }

    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut ex: jc_memory_clean_ex_result_t = unsafe { zeroed() };
    ex.struct_size = size_of::<jc_memory_clean_ex_result_t>() as u32;
    ex.abi_version = JC_CURRENT_ABI_VERSION;
    let status = execute_memory_operations_slice(params.operations_mask, &[], false, &mut ex);

    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut snap_after: jc_system_snapshot_t = unsafe { zeroed() };
    snap_after.struct_size = size_of::<jc_system_snapshot_t>() as u32;
    snap_after.abi_version = JC_CURRENT_ABI_VERSION;
    if crate::monitor::capture_system_snapshot(&mut snap_after) == JC_OK {
        out_result.after_used_bytes = snap_after.memory_used_bytes;
    }

    out_result.bytes_reclaimed = out_result
        .before_used_bytes
        .saturating_sub(out_result.after_used_bytes);
    out_result.operations_attempted = ex.operations_attempted;
    out_result.operations_succeeded = ex.operations_succeeded;
    out_result.operations_failed = ex.operations_failed | ex.operations_unsupported;

    let cnt = (ex.op_report_count as usize).min(JC_MAX_MEMORY_OP_REPORTS);
    for rep in &ex.op_reports[..cnt] {
        if rep.operation_flag == JC_MEM_OP_WORKING_SETS {
            out_result.processes_trimmed = rep.items_processed;
            out_result.processes_failed = rep.items_failed;
        }
    }

    status
}
