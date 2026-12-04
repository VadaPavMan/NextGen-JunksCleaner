#if defined(__linux__)

#include "platform/platform_uninstaller.h"

namespace junkscleaner::platform {

jc_status_t list_installed_apps(
    const jc_app_list_options_t*,
    std::vector<jc_installed_app_t>&
) {
    return JC_ERROR_UNSUPPORTED;
}

jc_status_t extract_app_icon(const char*, jc_app_icon_t* out_icon) {
    if (out_icon) {
        out_icon->has_icon = 0;
    }
    return JC_ERROR_UNSUPPORTED;
}

jc_status_t estimate_app_size(const char*, uint64_t* out_size_bytes) {
    if (out_size_bytes) {
        *out_size_bytes = 0;
    }
    return JC_ERROR_UNSUPPORTED;
}

jc_status_t run_app_uninstaller(
    const jc_uninstall_options_t*,
    jc_uninstall_result_t* out_result
) {
    if (out_result) {
        out_result->launched = 0;
        out_result->exited = 0;
        out_result->exit_code = 0;
        out_result->timed_out = 0;
        out_result->was_cancelled = 0;
        out_result->child_processes_waited = 0;
        out_result->duration_ms = 0;
        out_result->message[0] = '\0';
    }
    return JC_ERROR_UNSUPPORTED;
}

jc_status_t scan_app_leftovers(
    const jc_leftover_scan_options_t*,
    std::vector<jc_leftover_item_t>&,
    uint64_t& out_total_bytes,
    bool& out_was_cancelled
) {
    out_total_bytes = 0;
    out_was_cancelled = false;
    return JC_ERROR_UNSUPPORTED;
}

bool is_safe_app_directory(const std::filesystem::path&) {
    return false;
}

bool is_safe_shortcut_parent(const std::filesystem::path&, bool) {
    return false;
}

jc_status_t scan_app_registry_leftovers(
    const jc_registry_scan_options_t*,
    std::vector<jc_registry_leftover_item_t>&,
    bool& out_was_cancelled
) {
    out_was_cancelled = false;
    return JC_ERROR_UNSUPPORTED;
}

jc_status_t execute_registry_cleanup(
    const jc_registry_clean_options_t*,
    jc_cleanup_report_t*
) {
    return JC_ERROR_UNSUPPORTED;
}

} // namespace junkscleaner::platform

#endif // __linux__
