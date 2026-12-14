//! Safe FFI helpers for struct validation, panic barriers, string copying,
//! atomic cancellation, and owned heap result allocation/freeing.

use core::ffi::{CStr, c_char};
use core::mem::size_of;
use core::ptr;
use core::sync::atomic::{AtomicI32, Ordering};
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::network_model::{
    jc_lan_scan_options_t, jc_lan_scan_result_t, jc_net_connections_result_t,
    jc_network_overview_t, jc_ping_options_t, jc_ping_result_t, jc_port_probe_options_t,
    jc_port_probe_result_t, jc_traceroute_options_t, jc_traceroute_result_t,
};
use crate::types::{
    JC_CURRENT_ABI_VERSION, JC_ERROR_ABI_MISMATCH, JC_ERROR_INTERNAL, JC_ERROR_INVALID_ARGUMENT,
    JcStatus, jc_app_icon_t, jc_app_list_options_t, jc_app_list_result_t, jc_capabilities_t,
    jc_cleanup_options_t, jc_cleanup_report_t, jc_deep_clean_options_t, jc_deep_scan_options_t,
    jc_deep_scan_result_t, jc_deep_target_list_result_t, jc_device_telemetry_t,
    jc_duplicate_scan_options_t, jc_duplicate_scan_result_t, jc_hardware_info_t,
    jc_large_file_scan_options_t, jc_large_file_scan_result_t, jc_leftover_clean_options_t,
    jc_leftover_scan_options_t, jc_leftover_scan_result_t, jc_memory_clean_ex_params_t,
    jc_memory_clean_ex_result_t, jc_memory_clean_params_t, jc_memory_clean_result_t,
    jc_memory_details_t, jc_path_clean_options_t, jc_registry_clean_options_t,
    jc_registry_scan_options_t, jc_registry_scan_result_t, jc_scan_options_t, jc_scan_result_t,
    jc_space_analysis_options_t, jc_space_analysis_result_t, jc_system_snapshot_t,
    jc_uninstall_options_t, jc_uninstall_result_t, jc_version_info_t, jc_volume_list_result_t,
};

/// Metadata descriptor for C ABI structs carrying `struct_size` and optional `abi_version`.
pub trait AbiSized {
    fn abi_header(&self) -> (u32, Option<u32>);
}

macro_rules! impl_abi_sized_only {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl AbiSized for $ty {
                fn abi_header(&self) -> (u32, Option<u32>) {
                    (self.struct_size, None)
                }
            }
        )+
    };
}

macro_rules! impl_abi_versioned {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl AbiSized for $ty {
                fn abi_header(&self) -> (u32, Option<u32>) {
                    (self.struct_size, Some(self.abi_version))
                }
            }
        )+
    };
}

impl_abi_sized_only!(jc_version_info_t);

impl_abi_versioned!(
    jc_capabilities_t,
    jc_system_snapshot_t,
    jc_hardware_info_t,
    jc_device_telemetry_t,
    jc_scan_options_t,
    jc_scan_result_t,
    jc_cleanup_options_t,
    jc_cleanup_report_t,
    jc_memory_clean_params_t,
    jc_memory_clean_result_t,
    jc_memory_details_t,
    jc_memory_clean_ex_params_t,
    jc_memory_clean_ex_result_t,
    jc_app_icon_t,
    jc_app_list_options_t,
    jc_app_list_result_t,
    jc_uninstall_options_t,
    jc_uninstall_result_t,
    jc_leftover_scan_options_t,
    jc_leftover_scan_result_t,
    jc_leftover_clean_options_t,
    jc_registry_scan_options_t,
    jc_registry_scan_result_t,
    jc_registry_clean_options_t,
    jc_volume_list_result_t,
    jc_deep_target_list_result_t,
    jc_deep_scan_options_t,
    jc_deep_scan_result_t,
    jc_deep_clean_options_t,
    jc_large_file_scan_options_t,
    jc_large_file_scan_result_t,
    jc_duplicate_scan_options_t,
    jc_duplicate_scan_result_t,
    jc_path_clean_options_t,
    jc_space_analysis_options_t,
    jc_space_analysis_result_t,
    jc_network_overview_t,
    jc_ping_options_t,
    jc_ping_result_t,
    jc_traceroute_options_t,
    jc_traceroute_result_t,
    jc_lan_scan_options_t,
    jc_lan_scan_result_t,
    jc_port_probe_options_t,
    jc_port_probe_result_t,
    jc_net_connections_result_t,
);

/// Execute an `extern "C"` body inside a panic boundary, converting any panic into
/// `JC_ERROR_INTERNAL` so Rust never unwinds across the C ABI.
pub fn ffi_guard<F>(f: F) -> JcStatus
where
    F: FnOnce() -> JcStatus,
{
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(JC_ERROR_INTERNAL)
}

/// Validate a caller-provided mutable struct pointer (`struct_size` + alignment + `abi_version`
/// when `check_abi_version == true`) and run `f` against the scoped mutable reference.
///
/// # Safety
/// Caller must ensure `ptr` is either null or points to initialized valid storage of `T`
/// writable for the duration of the FFI call.
pub unsafe fn with_out_struct<T: AbiSized>(
    ptr: *mut T,
    check_abi_version: bool,
    f: impl FnOnce(&mut T) -> JcStatus,
) -> JcStatus {
    if ptr.is_null() || !ptr.is_aligned() {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    // SAFETY: Caller guarantees initialized storage of T; non-null and aligned checked above.
    let target = unsafe { &mut *ptr };
    let (sz, ver) = target.abi_header();
    if sz as usize != size_of::<T>() {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if check_abi_version && ver != Some(JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }
    f(target)
}

/// Convenience helper validating both `struct_size` and `abi_version` on an output struct.
///
/// # Safety
/// Same requirements as [`with_out_struct`].
pub unsafe fn with_out_struct_versioned<T: AbiSized>(
    ptr: *mut T,
    f: impl FnOnce(&mut T) -> JcStatus,
) -> JcStatus {
    // SAFETY: Forwarded preconditions from caller.
    unsafe { with_out_struct(ptr, true, f) }
}

/// Validate an input struct pointer (`struct_size` + alignment + `abi_version`).
///
/// # Safety
/// Caller must ensure `ptr` is either null or points to initialized storage of `T` readable
/// for the duration of the FFI call.
pub unsafe fn with_in_struct<T: AbiSized>(
    ptr: *const T,
    check_abi_version: bool,
    f: impl FnOnce(&T) -> JcStatus,
) -> JcStatus {
    if ptr.is_null() || !ptr.is_aligned() {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    // SAFETY: Caller guarantees initialized storage of T; non-null and aligned checked above.
    let target = unsafe { &*ptr };
    let (sz, ver) = target.abi_header();
    if sz as usize != size_of::<T>() {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if check_abi_version && ver != Some(JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }
    f(target)
}

/// Copy a Rust UTF-8 string into a fixed-size C buffer, zeroing remaining bytes and never
/// splitting a multi-byte UTF-8 sequence across the truncation boundary.
pub fn copy_cstr(dst: &mut [c_char], src: &str) {
    for slot in dst.iter_mut() {
        *slot = 0;
    }
    if dst.is_empty() || src.is_empty() {
        return;
    }
    let max_payload = dst.len() - 1;
    let mut end = src.len().min(max_payload);
    while end > 0 && !src.is_char_boundary(end) {
        end -= 1;
    }
    for (slot, &byte) in dst.iter_mut().zip(&src.as_bytes()[..end]) {
        *slot = byte as c_char;
    }
}

/// Convert an optional C string pointer into `&str` (lossy conversion if invalid UTF-8 would
/// crash or error safely; returns `None` for null pointers).
///
/// # Safety
/// If `ptr` is non-null, it must point to a valid null-terminated C string.
pub unsafe fn cstr_to_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Caller guarantees valid null-terminated string.
    let cstr = unsafe { CStr::from_ptr(ptr) };
    cstr.to_str().ok()
}

/// Safely poll a C cooperative cancellation pointer (`volatile int32_t*`).
///
/// # Safety
/// If non-null and aligned, `token` must remain valid for an atomic read.
pub unsafe fn cancel_requested(token: *const i32) -> bool {
    if token.is_null() || !token.is_aligned() {
        return false;
    }
    // SAFETY: Pointer is non-null, 4-byte aligned, and read via AtomicI32::from_ptr.
    let atomic = unsafe { AtomicI32::from_ptr(token.cast_mut()) };
    atomic.load(Ordering::Acquire) != 0
}

/// Box an ABI result struct and return its raw heap pointer for caller ownership until
/// released with the matching `jc_free_*` function.
pub fn into_raw_box<T>(val: T) -> *mut T {
    Box::into_raw(Box::new(val))
}

/// Free a boxed result pointer allocated by [`into_raw_box`]; null pointers are no-ops.
///
/// # Safety
/// `ptr` must be null or have been returned by [`into_raw_box`] and not previously freed.
pub unsafe fn free_c_boxed<T>(ptr: *mut T) {
    if !ptr.is_null() {
        // SAFETY: Caller transfers unique ownership back to Rust Box::from_raw.
        drop(unsafe { Box::from_raw(ptr) });
    }
}

/// Move a `Vec<T>` onto the C ABI heap as `(ptr, len_u32)`. Empty vectors return `(null, 0)`.
pub fn alloc_c_array<T>(mut items: Vec<T>) -> (*mut T, u32) {
    if items.is_empty() {
        return (ptr::null_mut(), 0);
    }
    if items.len() > u32::MAX as usize {
        items.truncate(u32::MAX as usize);
    }
    let count = items.len() as u32;
    let mut boxed = items.into_boxed_slice();
    let raw = boxed.as_mut_ptr();
    Box::leak(boxed);
    (raw, count)
}

/// Free an array originally allocated by [`alloc_c_array`]; null or zero-length is a no-op.
///
/// # Safety
/// `(ptr, count)` must match the exact pointer and count returned by [`alloc_c_array`].
pub unsafe fn free_c_array<T>(ptr: *mut T, count: u32) {
    if !ptr.is_null() && count > 0 {
        let slice_ptr = ptr::slice_from_raw_parts_mut(ptr, count as usize);
        // SAFETY: Reconstructs the leaked boxed slice with identical element count.
        drop(unsafe { Box::from_raw(slice_ptr) });
    }
}
