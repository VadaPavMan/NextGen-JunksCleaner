//! Exact C ABI types, constants, enums, bitmasks, and callbacks matching
//! `src/native/include/junkscleaner/jc_version.h` and `jc_types.h`.

#![allow(non_camel_case_types)]

use core::ffi::{c_char, c_void};

pub const JC_ABI_VERSION_MAJOR: u32 = 1;
pub const JC_ABI_VERSION_MINOR: u32 = 0;
pub const JC_ABI_VERSION_PATCH: u32 = 0;

pub const JC_LIBRARY_VERSION_MAJOR: u32 = 0;
pub const JC_LIBRARY_VERSION_MINOR: u32 = 1;
pub const JC_LIBRARY_VERSION_PATCH: u32 = 0;

pub const fn jc_make_version(major: u32, minor: u32, patch: u32) -> u32 {
    (major << 24) | (minor << 16) | patch
}

pub const JC_CURRENT_ABI_VERSION: u32 = jc_make_version(
    JC_ABI_VERSION_MAJOR,
    JC_ABI_VERSION_MINOR,
    JC_ABI_VERSION_PATCH,
);

pub const JC_CURRENT_LIBRARY_VERSION: u32 = jc_make_version(
    JC_LIBRARY_VERSION_MAJOR,
    JC_LIBRARY_VERSION_MINOR,
    JC_LIBRARY_VERSION_PATCH,
);

pub type JcStatus = i32;
pub const JC_OK: JcStatus = 0;
pub const JC_ERROR_INVALID_ARGUMENT: JcStatus = 1;
pub const JC_ERROR_UNSUPPORTED: JcStatus = 2;
pub const JC_ERROR_PERMISSION_DENIED: JcStatus = 3;
pub const JC_ERROR_CANCELLED: JcStatus = 4;
pub const JC_ERROR_PARTIAL_SUCCESS: JcStatus = 5;
pub const JC_ERROR_IO_ERROR: JcStatus = 6;
pub const JC_ERROR_INTERNAL: JcStatus = 7;
pub const JC_ERROR_ABI_MISMATCH: JcStatus = 8;
pub const JC_ERROR_BUFFER_TOO_SMALL: JcStatus = 9;

pub type jc_status_t = JcStatus;

pub type jc_os_family_t = u32;
pub const JC_OS_UNKNOWN: jc_os_family_t = 0;
pub const JC_OS_WINDOWS: jc_os_family_t = 1;
pub const JC_OS_LINUX: jc_os_family_t = 2;

pub type jc_architecture_t = u32;
pub const JC_ARCH_UNKNOWN: jc_architecture_t = 0;
pub const JC_ARCH_X86_64: jc_architecture_t = 1;
pub const JC_ARCH_AARCH64: jc_architecture_t = 2;
pub const JC_ARCH_X86: jc_architecture_t = 3;

pub const JC_CAP_NONE: u64 = 0;
pub const JC_CAP_CPU_MONITORING: u64 = 1 << 0;
pub const JC_CAP_MEMORY_MONITORING: u64 = 1 << 1;
pub const JC_CAP_DISK_MONITORING: u64 = 1 << 2;
pub const JC_CAP_CLEANUP_TEMP_FILES: u64 = 1 << 3;
pub const JC_CAP_STORAGE_ANALYZER: u64 = 1 << 4;
pub const JC_CAP_PROCESS_MONITORING: u64 = 1 << 5;
pub const JC_CAP_STANDBY_LIST_OPS: u64 = 1 << 6;
pub const JC_CAP_DROP_CACHES_OPS: u64 = 1 << 7;
pub const JC_CAP_APP_UNINSTALLER: u64 = 1 << 8;
pub const JC_CAP_DEEP_CLEANUP: u64 = 1 << 9;
pub const JC_CAP_LARGE_FILE_SCAN: u64 = 1 << 10;
pub const JC_CAP_DUPLICATE_SCAN: u64 = 1 << 11;

pub const JC_SNAPSHOT_VALID_NONE: u64 = 0;
pub const JC_SNAPSHOT_VALID_CPU_USAGE: u64 = 1 << 0;
pub const JC_SNAPSHOT_VALID_CPU_CORES: u64 = 1 << 1;
pub const JC_SNAPSHOT_VALID_MEM_TOTAL: u64 = 1 << 2;
pub const JC_SNAPSHOT_VALID_MEM_USED: u64 = 1 << 3;
pub const JC_SNAPSHOT_VALID_MEM_AVAILABLE: u64 = 1 << 4;
pub const JC_SNAPSHOT_VALID_MEM_CACHED: u64 = 1 << 5;
pub const JC_SNAPSHOT_VALID_MEM_COMMITTED: u64 = 1 << 6;
pub const JC_SNAPSHOT_VALID_MEM_COMMIT_LIMIT: u64 = 1 << 7;
pub const JC_SNAPSHOT_VALID_SWAP_TOTAL: u64 = 1 << 8;
pub const JC_SNAPSHOT_VALID_SWAP_USED: u64 = 1 << 9;
pub const JC_SNAPSHOT_VALID_PRIMARY_DISK: u64 = 1 << 10;
pub const JC_SNAPSHOT_VALID_PROCESS_COUNT: u64 = 1 << 11;
pub const JC_SNAPSHOT_VALID_THREAD_COUNT: u64 = 1 << 12;

pub const JC_MAX_SNAPSHOT_DISKS: usize = 8;

pub type jc_risk_level_t = u32;
pub const JC_RISK_LOW: jc_risk_level_t = 1;
pub const JC_RISK_MEDIUM: jc_risk_level_t = 2;
pub const JC_RISK_HIGH: jc_risk_level_t = 3;

pub type jc_memory_operation_flags_t = u32;
pub const JC_MEM_OP_NONE: u32 = 0;
pub const JC_MEM_OP_WORKING_SETS: u32 = 1 << 0;
pub const JC_MEM_OP_SYSTEM_CACHE: u32 = 1 << 1;
pub const JC_MEM_OP_STANDBY_LIST: u32 = 1 << 2;
pub const JC_MEM_OP_MODIFIED_LIST: u32 = 1 << 3;
pub const JC_MEM_OP_COMBINED_LIST: u32 = 1 << 4;
pub const JC_MEM_OP_REGISTRY_CACHE: u32 = 1 << 5;
pub const JC_MEM_OP_MODIFIED_FILE_CACHE: u32 = 1 << 6;
pub const JC_MEM_OP_STANDBY_LOW_PRIORITY: u32 = 1 << 7;

pub type jc_memory_op_status_t = u32;
pub const JC_MEM_OP_STATUS_NOT_REQUESTED: u32 = 0;
pub const JC_MEM_OP_STATUS_SUCCESS: u32 = 1;
pub const JC_MEM_OP_STATUS_FAILED: u32 = 2;
pub const JC_MEM_OP_STATUS_UNSUPPORTED: u32 = 3;
pub const JC_MEM_OP_STATUS_PERMISSION_DENIED: u32 = 4;

pub const JC_MEM_DETAIL_VALID_NONE: u64 = 0;
pub const JC_MEM_DETAIL_VALID_PHYS: u64 = 1 << 0;
pub const JC_MEM_DETAIL_VALID_PAGEFILE: u64 = 1 << 1;
pub const JC_MEM_DETAIL_VALID_COMMIT: u64 = 1 << 2;
pub const JC_MEM_DETAIL_VALID_SYSTEM_CACHE: u64 = 1 << 3;
pub const JC_MEM_DETAIL_VALID_MEMORY_LISTS: u64 = 1 << 4;

pub const JC_MAX_MEMORY_OP_REPORTS: usize = 8;

pub type jc_app_installer_type_t = u32;
pub const JC_INSTALLER_UNKNOWN: u32 = 0;
pub const JC_INSTALLER_WIN32: u32 = 1;
pub const JC_INSTALLER_MSI: u32 = 2;
pub const JC_INSTALLER_INNO: u32 = 3;
pub const JC_INSTALLER_NSIS: u32 = 4;
pub const JC_INSTALLER_APPX: u32 = 5;

pub type jc_app_hive_t = u32;
pub const JC_HIVE_UNKNOWN: u32 = 0;
pub const JC_HIVE_HKLM_64: u32 = 1;
pub const JC_HIVE_HKLM_32: u32 = 2;
pub const JC_HIVE_HKCU: u32 = 3;
pub const JC_HIVE_APPX: u32 = 4;
pub const JC_HIVE_MSI_USERDATA: u32 = 5;

pub type jc_reg_hive_t = u32;
pub const JC_REG_HIVE_UNKNOWN: u32 = 0;
pub const JC_REG_HIVE_HKLM_64: u32 = 1;
pub const JC_REG_HIVE_HKLM_32: u32 = 2;
pub const JC_REG_HIVE_HKCU_64: u32 = 3;
pub const JC_REG_HIVE_HKCU_32: u32 = 4;
pub const JC_REG_HIVE_HKCR: u32 = 5;

pub type jc_leftover_category_t = u32;
pub const JC_LEFTOVER_INSTALL_DIR: u32 = 0;
pub const JC_LEFTOVER_APPDATA_LOCAL: u32 = 1;
pub const JC_LEFTOVER_APPDATA_ROAMING: u32 = 2;
pub const JC_LEFTOVER_PROGRAM_DATA: u32 = 3;
pub const JC_LEFTOVER_SHORTCUT: u32 = 4;

pub const JC_APP_ICON_SIZE: usize = 32;
pub const JC_APP_ICON_BYTES: usize = JC_APP_ICON_SIZE * JC_APP_ICON_SIZE * 4;

pub const JC_TELEM_VALID_NONE: u64 = 0;
pub const JC_TELEM_VALID_GPU: u64 = 1 << 0;
pub const JC_TELEM_VALID_CPU_TEMP: u64 = 1 << 1;
pub const JC_TELEM_VALID_NET_IO: u64 = 1 << 2;
pub const JC_TELEM_VALID_DISK_IO: u64 = 1 << 3;

pub type jc_delete_mode_t = u32;
pub const JC_DELETE_MODE_TRASH: u32 = 0;
pub const JC_DELETE_MODE_PERMANENT: u32 = 1;

pub type jc_disk_progress_callback_t = Option<
    unsafe extern "C" fn(
        files_scanned: u64,
        bytes_scanned: u64,
        current_path: *const c_char,
        user_data: *mut c_void,
    ),
>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_version_info_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_capabilities_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub os_family: u32,
    pub architecture: u32,
    pub supported_capabilities: u64,
    pub elevated_capabilities: u64,
    pub os_version_string: [c_char; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_disk_info_t {
    pub mount_point: [c_char; 32],
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub available_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_system_snapshot_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub timestamp_ms: u64,
    pub validity_flags: u64,
    pub cpu_usage_percent: f64,
    pub logical_cpu_cores: u32,
    pub physical_cpu_cores: u32,
    pub memory_total_bytes: u64,
    pub memory_used_bytes: u64,
    pub memory_available_bytes: u64,
    pub memory_cached_bytes: u64,
    pub memory_committed_bytes: u64,
    pub memory_commit_limit_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub process_count: u32,
    pub thread_count: u32,
    pub disk_count: u32,
    pub reserved: u32,
    pub disks: [jc_disk_info_t; JC_MAX_SNAPSHOT_DISKS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_cleanup_item_t {
    pub target_id: [c_char; 32],
    pub relative_path: [c_char; 260],
    pub display_path: [c_char; 260],
    pub size_bytes: u64,
    pub last_modified_ms: u64,
    pub risk_level: u32,
    pub is_locked: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub custom_root_override: *const c_char,
    pub min_age_seconds: u32,
    pub max_depth: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub total_candidates_count: u64,
    pub total_estimated_bytes: u64,
    pub item_count: u32,
    pub reserved: u32,
    pub items: *mut jc_cleanup_item_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_cleanup_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub custom_root_override: *const c_char,
    pub item_count: u32,
    pub is_dry_run: u32,
    pub items: *const jc_cleanup_item_t,
    pub cancel_token: *const i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_cleanup_report_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub duration_ms: u64,
    pub selected_count: u64,
    pub deleted_count: u64,
    pub skipped_count: u64,
    pub failed_count: u64,
    pub actual_bytes_deleted: u64,
    pub was_cancelled: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_memory_clean_params_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub operations_mask: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_memory_clean_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub before_used_bytes: u64,
    pub after_used_bytes: u64,
    pub bytes_reclaimed: u64,
    pub operations_attempted: u32,
    pub operations_succeeded: u32,
    pub operations_failed: u32,
    pub processes_trimmed: u32,
    pub processes_failed: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_memory_details_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub timestamp_ms: u64,
    pub validity_flags: u64,
    pub memory_load_percent: u32,
    pub page_size_bytes: u32,
    pub physical_total_bytes: u64,
    pub physical_available_bytes: u64,
    pub pagefile_total_bytes: u64,
    pub pagefile_available_bytes: u64,
    pub commit_total_bytes: u64,
    pub commit_limit_bytes: u64,
    pub system_cache_bytes: u64,
    pub standby_bytes: u64,
    pub modified_bytes: u64,
    pub free_bytes: u64,
    pub zeroed_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_memory_op_report_t {
    pub operation_flag: u32,
    pub op_status: u32,
    pub native_status: i32,
    pub is_ntstatus: u32,
    pub duration_ms: u64,
    pub available_before_bytes: u64,
    pub available_after_bytes: u64,
    pub available_delta_bytes: i64,
    pub items_processed: u32,
    pub items_failed: u32,
    pub message: [c_char; 160],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_memory_clean_ex_params_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub operations_mask: u32,
    pub exclusion_count: u32,
    pub excluded_process_names: *const *const c_char,
    pub trim_own_working_set: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_memory_clean_ex_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub before_details: jc_memory_details_t,
    pub after_details: jc_memory_details_t,
    pub total_duration_ms: u64,
    pub operations_attempted: u32,
    pub operations_succeeded: u32,
    pub operations_failed: u32,
    pub operations_unsupported: u32,
    pub op_report_count: u32,
    pub reserved: u32,
    pub op_reports: [jc_memory_op_report_t; JC_MAX_MEMORY_OP_REPORTS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_installed_app_t {
    pub app_id: [c_char; 256],
    pub display_name: [c_char; 256],
    pub publisher: [c_char; 256],
    pub display_version: [c_char; 64],
    pub install_date: [c_char; 32],
    pub install_location: [c_char; 512],
    pub uninstall_string: [c_char; 512],
    pub quiet_uninstall_string: [c_char; 512],
    pub icon_source: [c_char; 512],
    pub registry_key_path: [c_char; 512],
    pub product_code: [c_char; 64],
    pub package_full_name: [c_char; 256],
    pub estimated_size_bytes: u64,
    pub installer_type: u32,
    pub hive: u32,
    pub is_windows_installer: u32,
    pub has_quiet_uninstall: u32,
    pub can_uninstall: u32,
    pub is_store_app: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_app_icon_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub width: u32,
    pub height: u32,
    pub has_icon: u32,
    pub reserved: u32,
    pub rgba_pixels: [u8; JC_APP_ICON_BYTES],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_app_list_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub include_system_components: u32,
    pub calculate_missing_sizes: u32,
    pub test_root_override: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_app_list_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub app_count: u32,
    pub reserved: u32,
    pub apps: *mut jc_installed_app_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_uninstall_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub uninstall_command: *const c_char,
    pub package_full_name: *const c_char,
    pub wait_for_children: u32,
    pub timeout_ms: u32,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_uninstall_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub launched: u32,
    pub exited: u32,
    pub exit_code: i32,
    pub timed_out: u32,
    pub was_cancelled: u32,
    pub child_processes_waited: u32,
    pub duration_ms: u64,
    pub message: [c_char; 256],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_leftover_item_t {
    pub full_path: [c_char; 520],
    pub approved_root: [c_char; 520],
    pub size_bytes: u64,
    pub category: u32,
    pub is_locked: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_leftover_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub app_name: *const c_char,
    pub publisher: *const c_char,
    pub install_location: *const c_char,
    pub test_roots_override: *const c_char,
    pub max_depth: u32,
    pub reserved: u32,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_leftover_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub total_estimated_bytes: u64,
    pub item_count: u32,
    pub was_cancelled: u32,
    pub items: *mut jc_leftover_item_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_leftover_clean_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub item_count: u32,
    pub is_dry_run: u32,
    pub remove_empty_dirs: u32,
    pub reserved: u32,
    pub items: *const jc_leftover_item_t,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_registry_leftover_item_t {
    pub hive: u32,
    pub is_value: u32,
    pub key_path: [c_char; 512],
    pub value_name: [c_char; 256],
    pub reason: [c_char; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_registry_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub app_name: *const c_char,
    pub publisher: *const c_char,
    pub install_location: *const c_char,
    pub registry_key_path: *const c_char,
    pub product_code: *const c_char,
    pub source_hive: u32,
    pub is_force_removal: u32,
    pub test_reg_root_override: *const c_char,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_registry_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub item_count: u32,
    pub was_cancelled: u32,
    pub items: *mut jc_registry_leftover_item_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_registry_clean_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub item_count: u32,
    pub is_dry_run: u32,
    pub items: *const jc_registry_leftover_item_t,
    pub test_reg_root_override: *const c_char,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_hardware_info_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub cpu_physical_cores: u32,
    pub cpu_logical_threads: u32,
    pub total_memory_bytes: u64,
    pub device_name: [c_char; 128],
    pub cpu_name: [c_char; 128],
    pub gpu_name: [c_char; 128],
    pub os_display: [c_char; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_device_telemetry_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub validity_flags: u64,
    pub gpu_usage_percent: f64,
    pub cpu_temp_celsius: f64,
    pub net_upload_bps: u64,
    pub net_download_bps: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_adapter_label: [c_char; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_volume_info_t {
    pub mount_point: [c_char; 128],
    pub volume_label: [c_char; 128],
    pub filesystem_type: [c_char; 32],
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub is_system_drive: u32,
    pub is_removable: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_volume_list_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub count: u32,
    pub reserved: u32,
    pub volumes: *mut jc_volume_info_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_deep_target_info_t {
    pub target_id: [c_char; 32],
    pub category: [c_char; 32],
    pub display_name: [c_char; 96],
    pub description: [c_char; 256],
    pub resolved_roots: [c_char; 520],
    pub risk_level: u32,
    pub is_available: u32,
    pub requires_admin: u32,
    pub default_enabled: u32,
    pub is_browser_target: u32,
    pub browser_is_running: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_deep_target_list_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub count: u32,
    pub reserved: u32,
    pub targets: *mut jc_deep_target_info_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_deep_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub target_ids_csv: *const c_char,
    pub test_root_override: *const c_char,
    pub min_age_seconds: u64,
    pub max_depth: u32,
    pub max_items: u32,
    pub include_browser_caches: u32,
    pub include_recycle_bin: u32,
    pub cancel_token: *mut i32,
    pub progress_cb: jc_disk_progress_callback_t,
    pub user_data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_deep_cleanup_item_t {
    pub target_id: [c_char; 32],
    pub category: [c_char; 32],
    pub display_name: [c_char; 260],
    pub full_path: [c_char; 520],
    pub approved_root: [c_char; 520],
    pub risk_level: u32,
    pub size_bytes: u64,
    pub last_modified_ms: u64,
    pub is_locked: u32,
    pub requires_admin: u32,
    pub is_virtual_recycle_bin: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_deep_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub total_estimated_bytes: u64,
    pub duration_ms: u64,
    pub item_count: u32,
    pub skipped_locked_count: u32,
    pub was_cancelled: u32,
    pub reserved: u32,
    pub items: *mut jc_deep_cleanup_item_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_deep_clean_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub test_root_override: *const c_char,
    pub test_trash_dir_override: *const c_char,
    pub item_count: u32,
    pub is_dry_run: u32,
    pub delete_mode: u32,
    pub reserved: u32,
    pub items: *const jc_deep_cleanup_item_t,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_large_file_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub roots_csv: *const c_char,
    pub extension_filter_csv: *const c_char,
    pub min_size_bytes: u64,
    pub max_results: u32,
    pub exclude_os_protected: u32,
    pub cancel_token: *mut i32,
    pub progress_cb: jc_disk_progress_callback_t,
    pub user_data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_large_file_item_t {
    pub full_path: [c_char; 520],
    pub file_name: [c_char; 260],
    pub parent_dir: [c_char; 520],
    pub extension: [c_char; 32],
    pub category: [c_char; 32],
    pub is_locked: u32,
    pub size_bytes: u64,
    pub last_modified_ms: u64,
    pub last_accessed_ms: u64,
    pub is_read_only: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_large_file_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub total_files_scanned: u64,
    pub total_matched_count: u64,
    pub total_matched_bytes: u64,
    pub duration_ms: u64,
    pub item_count: u32,
    pub was_cancelled: u32,
    pub items: *mut jc_large_file_item_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_duplicate_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub roots_csv: *const c_char,
    pub extension_filter_csv: *const c_char,
    pub min_size_bytes: u64,
    pub max_size_bytes: u64,
    pub max_groups: u32,
    pub exclude_os_protected: u32,
    pub cancel_token: *mut i32,
    pub progress_cb: jc_disk_progress_callback_t,
    pub user_data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_duplicate_item_t {
    pub full_path: [c_char; 520],
    pub file_name: [c_char; 260],
    pub parent_dir: [c_char; 520],
    pub sha256_hex: [c_char; 65],
    pub category: [c_char; 32],
    pub pad: [u8; 3],
    pub size_bytes: u64,
    pub last_modified_ms: u64,
    pub group_id: u32,
    pub group_copy_count: u32,
    pub suggested_keep: u32,
    pub is_locked: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_duplicate_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub total_files_scanned: u64,
    pub total_duplicate_groups: u64,
    pub total_duplicate_files: u64,
    pub total_reclaimable_bytes: u64,
    pub duration_ms: u64,
    pub item_count: u32,
    pub was_cancelled: u32,
    pub items: *mut jc_duplicate_item_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_path_clean_item_t {
    pub full_path: [c_char; 520],
    pub expected_size_bytes: u64,
    pub expected_mtime_ms: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_path_clean_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub allowed_roots_csv: *const c_char,
    pub test_trash_dir_override: *const c_char,
    pub item_count: u32,
    pub delete_mode: u32,
    pub is_dry_run: u32,
    pub reserved: u32,
    pub items: *const jc_path_clean_item_t,
    pub cancel_token: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_space_analysis_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub root_path: *const c_char,
    pub max_depth: u32,
    pub max_nodes: u32,
    pub skip_os_protected_subtrees: u32,
    pub reserved: u32,
    pub cancel_token: *mut i32,
    pub progress_cb: jc_disk_progress_callback_t,
    pub user_data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_space_node_t {
    pub name: [c_char; 260],
    pub full_path: [c_char; 520],
    pub parent_path: [c_char; 520],
    pub depth: u32,
    pub is_directory: u32,
    pub is_protected: u32,
    pub reserved: u32,
    pub pad: u32,
    pub size_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub percent_of_root: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_space_category_t {
    pub category: [c_char; 32],
    pub size_bytes: u64,
    pub file_count: u64,
    pub percent_of_scanned: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_space_analysis_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub root_path: [c_char; 520],
    pub volume_total_bytes: u64,
    pub volume_used_bytes: u64,
    pub volume_available_bytes: u64,
    pub total_scanned_bytes: u64,
    pub total_files_scanned: u64,
    pub total_dirs_scanned: u64,
    pub skipped_count: u64,
    pub duration_ms: u64,
    pub node_count: u32,
    pub category_count: u32,
    pub was_cancelled: u32,
    pub reserved: u32,
    pub nodes: *mut jc_space_node_t,
    pub categories: *mut jc_space_category_t,
}
