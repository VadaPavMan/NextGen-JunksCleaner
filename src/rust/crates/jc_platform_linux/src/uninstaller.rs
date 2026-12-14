//! Linux explicit capability stubs for Windows-specific uninstaller APIs.

use jc_abi::ffi::copy_cstr;
use jc_abi::types::*;

/// Linux has no Windows Registry / MSI / Store uninstaller backend; report unsupported.
pub fn list_installed_apps(
    _include_system_components: bool,
    _calculate_missing_sizes: bool,
    _test_root_override: Option<&str>,
) -> Result<Vec<jc_installed_app_t>, jc_status_t> {
    Err(JC_ERROR_UNSUPPORTED)
}

/// Extract an application icon as 32x32 RGBA8888 (unsupported on Linux).
pub fn extract_app_icon(_icon_source: &str, out_icon: &mut jc_app_icon_t) -> jc_status_t {
    out_icon.width = JC_APP_ICON_SIZE as u32;
    out_icon.height = JC_APP_ICON_SIZE as u32;
    out_icon.has_icon = 0;
    out_icon.rgba_pixels.fill(0);
    JC_ERROR_UNSUPPORTED
}

/// Estimate install directory size (unsupported on Linux).
pub fn estimate_app_size(_install_location: &str) -> Result<u64, jc_status_t> {
    Err(JC_ERROR_UNSUPPORTED)
}

/// Execute an uninstaller target (unsupported on Linux).
pub fn run_app_uninstaller(
    _uninstall_command: Option<&str>,
    _package_full_name: Option<&str>,
    _wait_for_children: bool,
    _timeout_ms: u32,
    _is_cancelled: &dyn Fn() -> bool,
    out_result: &mut jc_uninstall_result_t,
) -> jc_status_t {
    out_result.launched = 0;
    out_result.exited = 0;
    out_result.exit_code = -1;
    out_result.timed_out = 0;
    out_result.was_cancelled = 0;
    out_result.child_processes_waited = 0;
    out_result.duration_ms = 0;
    out_result.message.fill(0);
    copy_cstr(
        &mut out_result.message,
        "Windows application uninstaller is not supported on this platform.",
    );
    JC_ERROR_UNSUPPORTED
}

/// Scan filesystem application leftovers (unsupported on Linux).
pub fn scan_app_leftovers(
    _app_name: &str,
    _publisher: &str,
    _install_location: &str,
    _test_roots_override: Option<&str>,
    _max_depth: u32,
    _is_cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<jc_leftover_item_t>, u64, bool), jc_status_t> {
    Err(JC_ERROR_UNSUPPORTED)
}

/// Execute filesystem leftover cleanup (unsupported on Linux).
pub fn execute_leftover_cleanup(
    _items: &[jc_leftover_item_t],
    _is_dry_run: bool,
    _remove_empty_dirs: bool,
    _is_cancelled: &dyn Fn() -> bool,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    out_report.selected_count = 0;
    out_report.deleted_count = 0;
    out_report.skipped_count = 0;
    out_report.failed_count = 0;
    out_report.actual_bytes_deleted = 0;
    out_report.was_cancelled = 0;
    JC_ERROR_UNSUPPORTED
}

/// Scan per-application registry leftovers (unsupported on Linux).
#[allow(clippy::too_many_arguments)]
pub fn scan_app_registry_leftovers(
    _app_name: &str,
    _publisher: &str,
    _install_location: &str,
    _registry_key_path: &str,
    _product_code: &str,
    _source_hive: u32,
    _is_force_removal: bool,
    _test_reg_root_override: Option<&str>,
    _is_cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<jc_registry_leftover_item_t>, bool), jc_status_t> {
    Err(JC_ERROR_UNSUPPORTED)
}

/// Execute per-application registry leftover cleanup (unsupported on Linux).
pub fn execute_registry_cleanup(
    _items: &[jc_registry_leftover_item_t],
    _is_dry_run: bool,
    _test_reg_root_override: Option<&str>,
    _is_cancelled: &dyn Fn() -> bool,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    out_report.selected_count = 0;
    out_report.deleted_count = 0;
    out_report.skipped_count = 0;
    out_report.failed_count = 0;
    out_report.actual_bytes_deleted = 0;
    out_report.was_cancelled = 0;
    JC_ERROR_UNSUPPORTED
}
