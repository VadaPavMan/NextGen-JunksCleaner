//! Platform-neutral core orchestration for installed application discovery,
//! icon extraction, bounded install sizing, and safe uninstaller execution.

use jc_abi::types::*;

/// Enumerate installed desktop/MSI applications (or sandboxed fixture entries when overridden).
pub fn list_installed_apps(
    include_system_components: bool,
    calculate_missing_sizes: bool,
    test_root_override: Option<&str>,
) -> Result<Vec<jc_installed_app_t>, jc_status_t> {
    #[cfg(windows)]
    {
        jc_platform_windows::uninstaller::list_installed_apps(
            include_system_components,
            calculate_missing_sizes,
            test_root_override,
        )
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::list_installed_apps(
            include_system_components,
            calculate_missing_sizes,
            test_root_override,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (
            include_system_components,
            calculate_missing_sizes,
            test_root_override,
        );
        Err(JC_ERROR_UNSUPPORTED)
    }
}

/// Extract a 32x32 RGBA8888 application icon, succeeding with `has_icon = 0` when source is absent.
pub fn extract_app_icon(icon_source: Option<&str>, out_icon: &mut jc_app_icon_t) -> jc_status_t {
    out_icon.width = JC_APP_ICON_SIZE as u32;
    out_icon.height = JC_APP_ICON_SIZE as u32;
    out_icon.has_icon = 0;
    out_icon.rgba_pixels.fill(0);

    let Some(src) = icon_source.filter(|s| !s.is_empty()) else {
        return JC_OK;
    };

    #[cfg(windows)]
    {
        jc_platform_windows::uninstaller::extract_app_icon(src, out_icon)
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::extract_app_icon(src, out_icon)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = src;
        JC_ERROR_UNSUPPORTED
    }
}

/// Estimate the size of a validated installation directory (bounded traversal depth).
pub fn estimate_app_size(install_location: &str, out_size_bytes: &mut u64) -> jc_status_t {
    *out_size_bytes = 0;
    if install_location.is_empty() {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    #[cfg(windows)]
    let res = jc_platform_windows::uninstaller::estimate_app_size(install_location);
    #[cfg(target_os = "linux")]
    let res = jc_platform_linux::uninstaller::estimate_app_size(install_location);
    #[cfg(not(any(windows, target_os = "linux")))]
    let res = Err(JC_ERROR_UNSUPPORTED);

    match res {
        Ok(bytes) => {
            *out_size_bytes = bytes;
            JC_OK
        }
        Err(st) => st,
    }
}

/// Execute a validated uninstaller target (Win32/NSIS/Inno/MSI or Store package) and monitor exit.
pub fn run_app_uninstaller(
    uninstall_command: Option<&str>,
    package_full_name: Option<&str>,
    wait_for_children: bool,
    timeout_ms: u32,
    is_cancelled: &dyn Fn() -> bool,
    out_result: &mut jc_uninstall_result_t,
) -> jc_status_t {
    let has_cmd = uninstall_command.is_some_and(|s| !s.is_empty());
    let has_pkg = package_full_name.is_some_and(|s| !s.is_empty());
    if !has_cmd && !has_pkg {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    #[cfg(windows)]
    {
        jc_platform_windows::uninstaller::run_app_uninstaller(
            uninstall_command,
            package_full_name,
            wait_for_children,
            timeout_ms,
            is_cancelled,
            out_result,
        )
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::run_app_uninstaller(
            uninstall_command,
            package_full_name,
            wait_for_children,
            timeout_ms,
            is_cancelled,
            out_result,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (wait_for_children, timeout_ms, is_cancelled, out_result);
        JC_ERROR_UNSUPPORTED
    }
}

/// Scan allow-listed per-application filesystem leftovers and Start Menu/Desktop `.lnk` shortcuts.
pub fn scan_app_leftovers(
    app_name: Option<&str>,
    publisher: Option<&str>,
    install_location: Option<&str>,
    test_roots_override: Option<&str>,
    max_depth: u32,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<jc_leftover_item_t>, u64, bool), jc_status_t> {
    let app = app_name.unwrap_or("");
    let pub_s = publisher.unwrap_or("");
    let loc = install_location.unwrap_or("");

    #[cfg(windows)]
    {
        Ok(jc_platform_windows::uninstaller::scan_app_leftovers(
            app,
            pub_s,
            loc,
            test_roots_override,
            max_depth,
            is_cancelled,
        ))
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::scan_app_leftovers(
            app,
            pub_s,
            loc,
            test_roots_override,
            max_depth,
            is_cancelled,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (
            app,
            pub_s,
            loc,
            test_roots_override,
            max_depth,
            is_cancelled,
        );
        Err(JC_ERROR_UNSUPPORTED)
    }
}

/// Execute preview-confirmed leftover file deletion with path containment and empty-dir pruning.
pub fn execute_leftover_cleanup(
    items: &[jc_leftover_item_t],
    is_dry_run: bool,
    remove_empty_dirs: bool,
    is_cancelled: &dyn Fn() -> bool,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    #[cfg(windows)]
    {
        jc_platform_windows::uninstaller::execute_leftover_cleanup(
            items,
            is_dry_run,
            remove_empty_dirs,
            is_cancelled,
            out_report,
        )
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::execute_leftover_cleanup(
            items,
            is_dry_run,
            remove_empty_dirs,
            is_cancelled,
            out_report,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (
            items,
            is_dry_run,
            remove_empty_dirs,
            is_cancelled,
            out_report,
        );
        JC_ERROR_UNSUPPORTED
    }
}

/// Scan scoped per-application registry leftovers in sandbox or allow-listed Registry hives.
#[allow(clippy::too_many_arguments)]
pub fn scan_app_registry_leftovers(
    app_name: Option<&str>,
    publisher: Option<&str>,
    install_location: Option<&str>,
    registry_key_path: Option<&str>,
    product_code: Option<&str>,
    source_hive: u32,
    is_force_removal: bool,
    test_reg_root_override: Option<&str>,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<jc_registry_leftover_item_t>, bool), jc_status_t> {
    let app = app_name.unwrap_or("");
    let pub_s = publisher.unwrap_or("");
    let loc = install_location.unwrap_or("");
    let reg = registry_key_path.unwrap_or("");
    let pcode = product_code.unwrap_or("");

    #[cfg(windows)]
    {
        Ok(
            jc_platform_windows::uninstaller::scan_app_registry_leftovers(
                app,
                pub_s,
                loc,
                reg,
                pcode,
                source_hive,
                is_force_removal,
                test_reg_root_override,
                is_cancelled,
            ),
        )
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::scan_app_registry_leftovers(
            app,
            pub_s,
            loc,
            reg,
            pcode,
            source_hive,
            is_force_removal,
            test_reg_root_override,
            is_cancelled,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (
            app,
            pub_s,
            loc,
            reg,
            pcode,
            source_hive,
            is_force_removal,
            test_reg_root_override,
            is_cancelled,
        );
        Err(JC_ERROR_UNSUPPORTED)
    }
}

/// Delete validated per-application registry leftovers (with dry-run and safety allow-list).
pub fn execute_registry_cleanup(
    items: &[jc_registry_leftover_item_t],
    is_dry_run: bool,
    test_reg_root_override: Option<&str>,
    is_cancelled: &dyn Fn() -> bool,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    #[cfg(windows)]
    {
        jc_platform_windows::uninstaller::execute_registry_cleanup(
            items,
            is_dry_run,
            test_reg_root_override,
            is_cancelled,
            out_report,
        )
    }
    #[cfg(target_os = "linux")]
    {
        jc_platform_linux::uninstaller::execute_registry_cleanup(
            items,
            is_dry_run,
            test_reg_root_override,
            is_cancelled,
            out_report,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (
            items,
            is_dry_run,
            test_reg_root_override,
            is_cancelled,
            out_report,
        );
        JC_ERROR_UNSUPPORTED
    }
}
