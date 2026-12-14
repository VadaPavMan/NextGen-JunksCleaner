//! C ABI shared library (`junkscleaner_native`) exporting all 38 `jc_*` entry points.
//!
//! # Safety Contract
//! Every exported function enters through `ffi_guard`, validates caller pointers,
//! checks `struct_size` / `abi_version`, and guarantees zero Rust panics cross FFI.

#![allow(non_snake_case)]

use core::ffi::c_char;
use core::ptr;
use std::panic::{AssertUnwindSafe, catch_unwind};

use jc_abi::ffi::{alloc_c_array, cancel_requested, cstr_to_str, into_raw_box};
use jc_abi::network_model::*;
use jc_abi::types::*;
use jc_abi::{
    ffi_guard, free_c_array, free_c_boxed, jc_status_to_cstr, with_in_struct, with_out_struct,
    with_out_struct_versioned,
};
use jc_core::{cleanup_engine, disk_space, host, memory_cleaner, monitor, network, uninstaller};

// ============================================================================
// Part 1: Live ABI Version, Library Version, Capabilities & Status Strings
// ============================================================================

/// Retrieve the C ABI version supported by this native library.
///
/// # Safety
/// `out_version` must be null or point to writable initialized `jc_version_info_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_abi_version(out_version: *mut jc_version_info_t) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside with_out_struct.
        unsafe { with_out_struct(out_version, false, host::fill_abi_version) }
    })
}

/// Retrieve the implementation library version of this native library.
///
/// # Safety
/// `out_version` must be null or point to writable initialized `jc_version_info_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_library_version(
    out_version: *mut jc_version_info_t,
) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside with_out_struct.
        unsafe { with_out_struct(out_version, false, host::fill_library_version) }
    })
}

/// Query host OS, architecture, and supported/elevated capabilities.
///
/// # Safety
/// `out_caps` must be null or point to writable initialized `jc_capabilities_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_capabilities(out_caps: *mut jc_capabilities_t) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside with_out_struct_versioned.
        unsafe { with_out_struct_versioned(out_caps, host::fill_capabilities) }
    })
}

/// Return a static, null-terminated UTF-8 string describing `status`.
#[unsafe(no_mangle)]
pub extern "C" fn jc_status_to_string(status: jc_status_t) -> *const c_char {
    jc_status_to_cstr(status).as_ptr()
}

// ============================================================================
// Null-Safe FFI Cleanup / Free Helpers (Shared Across Parts 1-8)
// ============================================================================

fn free_guard(f: impl FnOnce()) {
    let _ = catch_unwind(AssertUnwindSafe(f));
}

/// Free a `jc_scan_result_t` allocated by `jc_scan_cleanup_targets`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or a valid pointer returned by `jc_scan_cleanup_targets`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_scan_result(result: *mut jc_scan_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `items` slice.
            unsafe {
                free_c_array((*result).items, (*result).item_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_app_list_result_t` allocated by `jc_list_installed_apps`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_list_installed_apps`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_app_list_result(result: *mut jc_app_list_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `apps` slice.
            unsafe {
                free_c_array((*result).apps, (*result).app_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_leftover_scan_result_t` allocated by `jc_scan_app_leftovers`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_scan_app_leftovers`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_leftover_scan_result(result: *mut jc_leftover_scan_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `items` slice.
            unsafe {
                free_c_array((*result).items, (*result).item_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_registry_scan_result_t` allocated by `jc_scan_app_registry_leftovers`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_scan_app_registry_leftovers`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_registry_scan_result(result: *mut jc_registry_scan_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `items` slice.
            unsafe {
                free_c_array((*result).items, (*result).item_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_volume_list_result_t` allocated by `jc_list_volumes`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_list_volumes`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_volume_list(result: *mut jc_volume_list_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `volumes` slice.
            unsafe {
                free_c_array((*result).volumes, (*result).count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_deep_target_list_result_t` allocated by `jc_list_deep_cleanup_targets`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_list_deep_cleanup_targets`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_deep_target_list(result: *mut jc_deep_target_list_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `targets` slice.
            unsafe {
                free_c_array((*result).targets, (*result).count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_deep_scan_result_t` allocated by `jc_scan_deep_cleanup`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_scan_deep_cleanup`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_deep_scan_result(result: *mut jc_deep_scan_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `items` slice.
            unsafe {
                free_c_array((*result).items, (*result).item_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_space_analysis_result_t` allocated by `jc_analyze_disk_space`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_analyze_disk_space`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_space_analysis_result(result: *mut jc_space_analysis_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and both slices.
            unsafe {
                free_c_array((*result).nodes, (*result).node_count);
                free_c_array((*result).categories, (*result).category_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_large_file_scan_result_t` allocated by `jc_scan_large_files`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_scan_large_files`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_large_file_scan_result(result: *mut jc_large_file_scan_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `items` slice.
            unsafe {
                free_c_array((*result).items, (*result).item_count);
                free_c_boxed(result);
            }
        }
    });
}

/// Free a `jc_duplicate_scan_result_t` allocated by `jc_scan_duplicate_files`. Safe to pass NULL.
///
/// # Safety
/// `result` must be null or returned by `jc_scan_duplicate_files`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_duplicate_scan_result(result: *mut jc_duplicate_scan_result_t) {
    free_guard(|| {
        if !result.is_null() {
            // SAFETY: Caller transfers ownership of `result` and its `items` slice.
            unsafe {
                free_c_array((*result).items, (*result).item_count);
                free_c_boxed(result);
            }
        }
    });
}

// ============================================================================
// Pending Part 2-8 Entry Points (Validates ABI Headers, Returns UNSUPPORTED)
// ============================================================================

unsafe fn init_out_ptr_null<R>(out_result: *mut *mut R) -> Result<(), jc_status_t> {
    if out_result.is_null() || !out_result.is_aligned() {
        return Err(JC_ERROR_INVALID_ARGUMENT);
    }
    // SAFETY: Non-null, aligned writable pointer checked above.
    unsafe { ptr::write(out_result, ptr::null_mut()) };
    Ok(())
}

/// Capture a real-time system snapshot (CPU, RAM, commit/pagefile, processes, and disks).
///
/// # Safety
/// `out_snapshot` must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_system_snapshot(
    out_snapshot: *mut jc_system_snapshot_t,
) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside with_out_struct_versioned.
        unsafe { with_out_struct_versioned(out_snapshot, monitor::capture_system_snapshot) }
    })
}

/// Query static host hardware inventory (device model, CPU cores/threads, RAM, GPUs, OS).
///
/// # Safety
/// `out_info` must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_hardware_info(out_info: *mut jc_hardware_info_t) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside with_out_struct_versioned.
        unsafe { with_out_struct_versioned(out_info, monitor::capture_hardware_info) }
    })
}

/// Capture extended real-time device telemetry (GPU load, CPU temp, disk & network throughput).
///
/// # Safety
/// `out_telemetry` must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_device_telemetry(
    out_telemetry: *mut jc_device_telemetry_t,
) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside with_out_struct_versioned.
        unsafe { with_out_struct_versioned(out_telemetry, monitor::capture_device_telemetry) }
    })
}

/// Scan allow-listed Quick Junk Cleaner targets and return a heap-allocated preview result.
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed with `jc_free_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_cleanup_targets(
    options: *const jc_scan_options_t,
    out_result: *mut *mut jc_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(
            options,
            true,
            |opts| match cleanup_engine::scan_cleanup_targets(opts) {
                Ok(res_ptr) => {
                    ptr::write(out_result, res_ptr);
                    JC_OK
                }
                Err(st) => st,
            },
        )
    })
}

/// Execute validated user-approved Quick Junk Cleaner deletions with TOCTOU checks.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_cleanup(
    options: *const jc_cleanup_options_t,
    out_report: *mut jc_cleanup_report_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_report, |rep| cleanup_engine::execute_cleanup(opts, rep))
        })
    })
}

/// Execute basic memory clean operations and summarize physical reclamation.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_memory_clean(
    params: *const jc_memory_clean_params_t,
    out_result: *mut jc_memory_clean_result_t,
) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariants checked inside `with_in_struct` and `with_out_struct_versioned`.
        unsafe {
            with_in_struct(params, true, |p| {
                with_out_struct_versioned(out_result, |res| {
                    memory_cleaner::execute_memory_clean(p, res)
                })
            })
        }
    })
}

/// Capture detailed physical, commit, system-cache, and NT memory-list telemetry.
///
/// # Safety
/// `out_details` must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_memory_details(
    out_details: *mut jc_memory_details_t,
) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariant checked inside `with_out_struct_versioned`.
        unsafe { with_out_struct_versioned(out_details, memory_cleaner::capture_memory_details) }
    })
}

/// Execute detailed WinMemoryCleaner-parity memory operations with per-op diagnostics.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_memory_operations(
    params: *const jc_memory_clean_ex_params_t,
    out_result: *mut jc_memory_clean_ex_result_t,
) -> jc_status_t {
    ffi_guard(|| {
        // SAFETY: Forwarded caller invariants checked inside `with_in_struct`, `with_out_struct_versioned`,
        // and `execute_memory_operations`.
        unsafe {
            with_in_struct(params, true, |p| {
                with_out_struct_versioned(out_result, |res| {
                    memory_cleaner::execute_memory_operations(p, res)
                })
            })
        }
    })
}

/// Enumerate installed desktop/MSI applications from Registry or sandboxed fixtures.
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_app_list_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_list_installed_apps(
    options: *const jc_app_list_options_t,
    out_result: *mut *mut jc_app_list_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            let override_dir = cstr_to_str(opts.test_root_override);
            let apps = match uninstaller::list_installed_apps(
                opts.include_system_components != 0,
                opts.calculate_missing_sizes != 0,
                override_dir,
            ) {
                Ok(v) => v,
                Err(st) => return st,
            };

            let (apps_ptr, app_count) = alloc_c_array(apps);
            let res_ptr = into_raw_box(jc_app_list_result_t {
                struct_size: core::mem::size_of::<jc_app_list_result_t>() as u32,
                abi_version: JC_CURRENT_ABI_VERSION,
                app_count,
                reserved: 0,
                apps: apps_ptr,
            });
            ptr::write(out_result, res_ptr);
            JC_OK
        })
    })
}

/// Extract a 32x32 RGBA8888 application icon (gracefully sets `has_icon = 0` if missing).
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_extract_app_icon(
    icon_source: *const c_char,
    out_icon: *mut jc_app_icon_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_out_struct_versioned(out_icon, |icon| {
            let src = cstr_to_str(icon_source);
            uninstaller::extract_app_icon(src, icon)
        })
    })
}

/// Estimate installed application directory size cleanly within bounded traversal depth.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_estimate_app_size(
    install_location: *const c_char,
    out_size_bytes: *mut u64,
) -> jc_status_t {
    ffi_guard(|| {
        if install_location.is_null() || out_size_bytes.is_null() || !out_size_bytes.is_aligned() {
            return JC_ERROR_INVALID_ARGUMENT;
        }
        // SAFETY: Validated non-null aligned pointer above.
        unsafe { ptr::write(out_size_bytes, 0) };
        // SAFETY: Caller passes valid NUL-terminated UTF-8 path string.
        let Some(loc) = (unsafe { cstr_to_str(install_location) }) else {
            return JC_ERROR_INVALID_ARGUMENT;
        };
        // SAFETY: Non-null, aligned writable pointer checked above.
        let size_ref = unsafe { &mut *out_size_bytes };
        uninstaller::estimate_app_size(loc, size_ref)
    })
}

/// Launch an uninstaller directly (`CreateProcessW` / UAC `runas` / Part 8 AppX) and monitor exit.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_run_app_uninstaller(
    options: *const jc_uninstall_options_t,
    out_result: *mut jc_uninstall_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_result, |res| {
                let cmd = cstr_to_str(opts.uninstall_command);
                let pkg = cstr_to_str(opts.package_full_name);
                uninstaller::run_app_uninstaller(
                    cmd,
                    pkg,
                    opts.wait_for_children != 0,
                    opts.timeout_ms,
                    &|| cancel_requested(opts.cancel_token),
                    res,
                )
            })
        })
    })
}

/// Scan allow-listed filesystem application leftovers (validated install dir, AppData, shortcuts).
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_leftover_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_app_leftovers(
    options: *const jc_leftover_scan_options_t,
    out_result: *mut *mut jc_leftover_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            let (items, total_estimated_bytes, was_cancelled) =
                match uninstaller::scan_app_leftovers(
                    cstr_to_str(opts.app_name),
                    cstr_to_str(opts.publisher),
                    cstr_to_str(opts.install_location),
                    cstr_to_str(opts.test_roots_override),
                    opts.max_depth,
                    &|| cancel_requested(opts.cancel_token),
                ) {
                    Ok(v) => v,
                    Err(st) => return st,
                };

            let (items_ptr, item_count) = alloc_c_array(items);
            let res_ptr = into_raw_box(jc_leftover_scan_result_t {
                struct_size: core::mem::size_of::<jc_leftover_scan_result_t>() as u32,
                abi_version: JC_CURRENT_ABI_VERSION,
                total_estimated_bytes,
                item_count,
                was_cancelled: u32::from(was_cancelled),
                items: items_ptr,
            });
            ptr::write(out_result, res_ptr);
            if was_cancelled {
                JC_ERROR_CANCELLED
            } else {
                JC_OK
            }
        })
    })
}

/// Execute preview-confirmed leftover file deletion with path containment and empty-dir pruning.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_leftover_cleanup(
    options: *const jc_leftover_clean_options_t,
    out_report: *mut jc_cleanup_report_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_report, |report| {
                if opts.item_count > 0 && (opts.items.is_null() || !opts.items.is_aligned()) {
                    return JC_ERROR_INVALID_ARGUMENT;
                }
                let items = if opts.item_count == 0 {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(opts.items, opts.item_count as usize)
                };
                uninstaller::execute_leftover_cleanup(
                    items,
                    opts.is_dry_run != 0,
                    opts.remove_empty_dirs != 0,
                    &|| cancel_requested(opts.cancel_token),
                    report,
                )
            })
        })
    })
}

/// Scan scoped per-application registry leftovers (isolated sandbox or allow-listed Registry hives).
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_registry_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_app_registry_leftovers(
    options: *const jc_registry_scan_options_t,
    out_result: *mut *mut jc_registry_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            let (items, was_cancelled) = match uninstaller::scan_app_registry_leftovers(
                cstr_to_str(opts.app_name),
                cstr_to_str(opts.publisher),
                cstr_to_str(opts.install_location),
                cstr_to_str(opts.registry_key_path),
                cstr_to_str(opts.product_code),
                opts.source_hive,
                opts.is_force_removal != 0,
                cstr_to_str(opts.test_reg_root_override),
                &|| cancel_requested(opts.cancel_token),
            ) {
                Ok(v) => v,
                Err(st) => return st,
            };

            let (items_ptr, item_count) = alloc_c_array(items);
            let res_ptr = into_raw_box(jc_registry_scan_result_t {
                struct_size: core::mem::size_of::<jc_registry_scan_result_t>() as u32,
                abi_version: JC_CURRENT_ABI_VERSION,
                item_count,
                was_cancelled: u32::from(was_cancelled),
                items: items_ptr,
            });
            ptr::write(out_result, res_ptr);
            if was_cancelled {
                JC_ERROR_CANCELLED
            } else {
                JC_OK
            }
        })
    })
}

/// Delete validated per-application registry leftovers (with dry-run and strict allow-list checks).
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_registry_cleanup(
    options: *const jc_registry_clean_options_t,
    out_report: *mut jc_cleanup_report_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_report, |report| {
                if opts.item_count > 0 && (opts.items.is_null() || !opts.items.is_aligned()) {
                    return JC_ERROR_INVALID_ARGUMENT;
                }
                let items = if opts.item_count == 0 {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(opts.items, opts.item_count as usize)
                };
                uninstaller::execute_registry_cleanup(
                    items,
                    opts.is_dry_run != 0,
                    cstr_to_str(opts.test_reg_root_override),
                    &|| cancel_requested(opts.cancel_token),
                    report,
                )
            })
        })
    })
}

/// Enumerate mounted local and removable storage volumes.
///
/// # Safety
/// `out_result` must be non-null and aligned; non-null results must be freed via `jc_free_volume_list`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_list_volumes(
    out_result: *mut *mut jc_volume_list_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        ptr::write(out_result, disk_space::list_volumes());
        JC_OK
    })
}

/// Query Deep Cleanup target catalog with closed-browser and availability metadata.
///
/// # Safety
/// `out_result` must be non-null and aligned; non-null results must be freed via `jc_free_deep_target_list`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_list_deep_cleanup_targets(
    out_result: *mut *mut jc_deep_target_list_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        ptr::write(out_result, disk_space::list_deep_targets());
        JC_OK
    })
}

/// Scan enabled Deep Cleanup targets (or `test_root_override`).
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_deep_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_deep_cleanup(
    options: *const jc_deep_scan_options_t,
    out_result: *mut *mut jc_deep_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            let (res_ptr, st) = disk_space::scan_deep_cleanup(opts);
            ptr::write(out_result, res_ptr);
            st
        })
    })
}

/// Execute validated user-approved Deep Cleanup targets with canonical fencing and Trash batching.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_deep_cleanup(
    options: *const jc_deep_clean_options_t,
    out_report: *mut jc_cleanup_report_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_report, |rep| {
                disk_space::execute_deep_cleanup(opts, rep)
            })
        })
    })
}

/// Analyze folder tree and file-category disk space usage.
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_space_analysis_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_analyze_disk_space(
    options: *const jc_space_analysis_options_t,
    out_result: *mut *mut jc_space_analysis_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            match disk_space::analyze_disk_space(opts) {
                Ok((res_ptr, st)) => {
                    ptr::write(out_result, res_ptr);
                    st
                }
                Err(st) => st,
            }
        })
    })
}

/// Scan large files above size threshold using a bounded min-heap.
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_large_file_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_large_files(
    options: *const jc_large_file_scan_options_t,
    out_result: *mut *mut jc_large_file_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            let (res_ptr, st) = disk_space::scan_large_files(opts);
            ptr::write(out_result, res_ptr);
            st
        })
    })
}

/// Locate SHA-256 verified duplicate file groups (excluding NTFS/inode hardlink aliases).
///
/// # Safety
/// Pointers must follow C ABI contract rules; non-null results must be freed via `jc_free_duplicate_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_duplicate_files(
    options: *const jc_duplicate_scan_options_t,
    out_result: *mut *mut jc_duplicate_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        if let Err(st) = init_out_ptr_null(out_result) {
            return st;
        }
        with_in_struct(options, true, |opts| {
            let (res_ptr, st) = disk_space::scan_duplicate_files(opts);
            ptr::write(out_result, res_ptr);
            st
        })
    })
}

/// Move to Trash or permanently delete user-selected Large File / Duplicate paths with TOCTOU checks.
///
/// # Safety
/// Pointers must follow C ABI contract rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_execute_path_cleanup(
    options: *const jc_path_clean_options_t,
    out_report: *mut jc_cleanup_report_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_report, |rep| {
                disk_space::execute_path_cleanup(opts, rep)
            })
        })
    })
}

// ============================================================================
// Network Test, Diagnostics, LAN Discovery & Socket Security Audit
// ============================================================================

/// Enumerate active network adapters, Wi-Fi attributes, DNS, gateways, and default route.
///
/// # Safety
/// Caller must initialize `struct_size`/`abi_version` and free internals via `jc_free_network_overview`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_get_network_overview(
    out_overview: *mut jc_network_overview_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_out_struct_versioned(out_overview, |ov| network::get_network_overview(ov))
    })
}

/// Free heap adapter array allocated inside `jc_network_overview_t`.
///
/// # Safety
/// Must be called with a valid pointer previously populated by `jc_get_network_overview`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_network_overview(overview: *mut jc_network_overview_t) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        network::free_network_overview(overview);
    }));
}

/// Run an ICMP ping series measuring Min/Avg/Max RTT, jitter, packet loss %, and DNS lookup ms.
///
/// # Safety
/// `options` and `out_result` must point to valid versioned ABI structs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_ping_host(
    options: *const jc_ping_options_t,
    out_result: *mut jc_ping_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_result, |res| network::ping_host(opts, res))
        })
    })
}

/// Run an unprivileged hop-by-hop ICMP traceroute up to `max_hops`.
///
/// # Safety
/// Caller must free `out_result` internals via `jc_free_traceroute_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_trace_route(
    options: *const jc_traceroute_options_t,
    out_result: *mut jc_traceroute_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_result, |res| network::trace_route(opts, res))
        })
    })
}

/// Free heap hops array allocated inside `jc_traceroute_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously populated by `jc_trace_route`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_traceroute_result(res: *mut jc_traceroute_result_t) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        network::free_traceroute_result(res);
    }));
}

/// Scan the local IPv4 `/24` LAN subnet for active devices via ARP, ICMP, OUI vendor, and rDNS.
///
/// # Safety
/// Caller must free `out_result` internals via `jc_free_lan_scan_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_scan_lan_devices(
    options: *const jc_lan_scan_options_t,
    out_result: *mut jc_lan_scan_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_result, |res| network::scan_lan_devices(opts, res))
        })
    })
}

/// Free heap devices array allocated inside `jc_lan_scan_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously populated by `jc_scan_lan_devices`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_lan_scan_result(res: *mut jc_lan_scan_result_t) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        network::free_lan_scan_result(res);
    }));
}

/// Probe common TCP service ports strictly on local private/loopback IPv4 targets.
///
/// # Safety
/// Caller must free `out_result` internals via `jc_free_port_probe_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_probe_lan_ports(
    options: *const jc_port_probe_options_t,
    out_result: *mut jc_port_probe_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_in_struct(options, true, |opts| {
            with_out_struct_versioned(out_result, |res| network::probe_lan_ports(opts, res))
        })
    })
}

/// Free heap port entries allocated inside `jc_port_probe_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously populated by `jc_probe_lan_ports`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_port_probe_result(res: *mut jc_port_probe_result_t) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        network::free_port_probe_result(res);
    }));
}

/// List active TCP & UDP sockets mapped to owning process IDs and executable names.
///
/// # Safety
/// Caller must free `out_result` internals via `jc_free_net_connections_result`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_list_network_connections(
    out_result: *mut jc_net_connections_result_t,
) -> jc_status_t {
    ffi_guard(|| unsafe {
        with_out_struct_versioned(out_result, |res| network::list_network_connections(res))
    })
}

/// Free heap socket entries allocated inside `jc_net_connections_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously populated by `jc_list_network_connections`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jc_free_net_connections_result(res: *mut jc_net_connections_result_t) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        network::free_net_connections_result(res);
    }));
}
