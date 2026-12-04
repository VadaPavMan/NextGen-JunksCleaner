#ifndef JUNKS_CLEANER_PLATFORM_UNINSTALLER_H
#define JUNKS_CLEANER_PLATFORM_UNINSTALLER_H

#include "junkscleaner/jc_types.h"
#include <filesystem>
#include <string>
#include <vector>

namespace junkscleaner::platform {

/**
 * Enumerate installed applications using OS-native package/uninstall registries.
 */
jc_status_t list_installed_apps(
    const jc_app_list_options_t* options,
    std::vector<jc_installed_app_t>& out_apps
);

/**
 * Extract a 32x32 RGBA8888 application icon from an icon source specification.
 */
jc_status_t extract_app_icon(
    const char* icon_source,
    jc_app_icon_t* out_icon
);

/**
 * Safely estimate total size of a verified application install directory.
 */
jc_status_t estimate_app_size(
    const char* install_location,
    uint64_t* out_size_bytes
);

/**
 * Launch and track a native uninstaller command without using a shell interpreter.
 */
jc_status_t run_app_uninstaller(
    const jc_uninstall_options_t* options,
    jc_uninstall_result_t* out_result
);

/**
 * Scan safe, allow-listed filesystem directories for application leftovers.
 */
jc_status_t scan_app_leftovers(
    const jc_leftover_scan_options_t* options,
    std::vector<jc_leftover_item_t>& out_items,
    uint64_t& out_total_bytes,
    bool& out_was_cancelled
);

/**
 * Validate whether a candidate application root is safe for leftover scanning/cleanup.
 * Rejects system folders, drive roots, user home, and top-level ProgramFiles/AppData roots.
 */
bool is_safe_app_directory(const std::filesystem::path& candidate);

/**
 * Validate whether a path is an approved Start Menu / Desktop directory for .lnk removal.
 */
bool is_safe_shortcut_parent(const std::filesystem::path& candidate, bool allow_custom_test_root);

/**
 * Scan allow-listed registry hives for application-specific leftovers.
 */
jc_status_t scan_app_registry_leftovers(
    const jc_registry_scan_options_t* options,
    std::vector<jc_registry_leftover_item_t>& out_items,
    bool& out_was_cancelled
);

/**
 * Execute validated, user-confirmed deletion of application-specific registry leftovers.
 */
jc_status_t execute_registry_cleanup(
    const jc_registry_clean_options_t* options,
    jc_cleanup_report_t* out_report
);

} // namespace junkscleaner::platform

#endif // JUNKS_CLEANER_PLATFORM_UNINSTALLER_H
