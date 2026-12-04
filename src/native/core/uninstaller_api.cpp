#include "junkscleaner/jc_api.h"
#include "junkscleaner/jc_version.h"
#include "core/path_safety.h"
#include "platform/platform_uninstaller.h"

#include <algorithm>
#include <cctype>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <set>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#endif

namespace {

std::filesystem::path utf8_to_path(const char* utf8) {
    if (!utf8 || utf8[0] == '\0') {
        return {};
    }
#if defined(_WIN32)
    int len = MultiByteToWideChar(CP_UTF8, 0, utf8, -1, nullptr, 0);
    if (len <= 1) {
        return {};
    }
    std::wstring wide(static_cast<size_t>(len - 1), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, utf8, -1, wide.data(), len);
    return std::filesystem::path(wide);
#else
    return std::filesystem::path(utf8);
#endif
}

bool ends_with_lnk_ci(const std::filesystem::path& p) {
    std::string ext = p.extension().string();
    std::transform(ext.begin(), ext.end(), ext.begin(), [](unsigned char c) {
        return static_cast<char>(std::tolower(c));
    });
    return ext == ".lnk";
}

bool has_reparse_ancestor_within(
    const std::filesystem::path& leaf,
    const std::filesystem::path& root
) {
    std::error_code ec;
    auto norm_root = std::filesystem::weakly_canonical(root, ec);
    if (ec) {
        return true;
    }
    std::filesystem::path cur = leaf;
    while (!cur.empty()) {
        if (junkscleaner::safety::is_symlink_or_reparse_point(cur)) {
            return true;
        }
        auto cur_canon = std::filesystem::weakly_canonical(cur, ec);
        if (!ec && cur_canon == norm_root) {
            break;
        }
        auto parent = cur.parent_path();
        if (parent == cur) {
            break;
        }
        cur = parent;
    }
    return false;
}

} // namespace

JC_API jc_status_t jc_list_installed_apps(
    const jc_app_list_options_t* options,
    jc_app_list_result_t** out_result
) {
    if (!options || !out_result) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->struct_size != sizeof(jc_app_list_options_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }

    *out_result = nullptr;

    try {
        std::vector<jc_installed_app_t> apps;
        jc_status_t status = junkscleaner::platform::list_installed_apps(options, apps);
        if (status != JC_OK) {
            return status;
        }

        auto* res = static_cast<jc_app_list_result_t*>(std::malloc(sizeof(jc_app_list_result_t)));
        if (!res) {
            return JC_ERROR_INTERNAL;
        }
        std::memset(res, 0, sizeof(jc_app_list_result_t));
        res->struct_size = sizeof(jc_app_list_result_t);
        res->abi_version = JC_CURRENT_ABI_VERSION;
        res->app_count = static_cast<uint32_t>(apps.size());
        res->reserved = 0;
        res->apps = nullptr;

        if (!apps.empty()) {
            const size_t bytes = sizeof(jc_installed_app_t) * apps.size();
            res->apps = static_cast<jc_installed_app_t*>(std::malloc(bytes));
            if (!res->apps) {
                std::free(res);
                return JC_ERROR_INTERNAL;
            }
            std::memcpy(res->apps, apps.data(), bytes);
        }

        *out_result = res;
        return JC_OK;
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}

JC_API void jc_free_app_list_result(jc_app_list_result_t* result) {
    if (!result) {
        return;
    }
    if (result->apps) {
        std::free(result->apps);
        result->apps = nullptr;
    }
    std::free(result);
}

JC_API jc_status_t jc_extract_app_icon(
    const char* icon_source,
    jc_app_icon_t* out_icon
) {
    if (!out_icon) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (out_icon->struct_size != sizeof(jc_app_icon_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (out_icon->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }
    if (!icon_source || icon_source[0] == '\0') {
        out_icon->width = JC_APP_ICON_SIZE;
        out_icon->height = JC_APP_ICON_SIZE;
        out_icon->has_icon = 0;
        std::memset(out_icon->rgba_pixels, 0, sizeof(out_icon->rgba_pixels));
        return JC_OK;
    }

    try {
        return junkscleaner::platform::extract_app_icon(icon_source, out_icon);
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}

JC_API jc_status_t jc_estimate_app_size(
    const char* install_location,
    uint64_t* out_size_bytes
) {
    if (!install_location || !out_size_bytes) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    *out_size_bytes = 0;
    try {
        return junkscleaner::platform::estimate_app_size(install_location, out_size_bytes);
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}

JC_API jc_status_t jc_run_app_uninstaller(
    const jc_uninstall_options_t* options,
    jc_uninstall_result_t* out_result
) {
    if (!options || !out_result) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->struct_size != sizeof(jc_uninstall_options_t) ||
        out_result->struct_size != sizeof(jc_uninstall_result_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->abi_version != JC_CURRENT_ABI_VERSION ||
        out_result->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }
    const bool has_cmd = options->uninstall_command && std::strlen(options->uninstall_command) > 0;
    const bool has_pkg = options->package_full_name && std::strlen(options->package_full_name) > 0;
    if (!has_cmd && !has_pkg) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    try {
        return junkscleaner::platform::run_app_uninstaller(options, out_result);
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}

JC_API jc_status_t jc_scan_app_leftovers(
    const jc_leftover_scan_options_t* options,
    jc_leftover_scan_result_t** out_result
) {
    if (!options || !out_result) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->struct_size != sizeof(jc_leftover_scan_options_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }

    *out_result = nullptr;

    try {
        std::vector<jc_leftover_item_t> items;
        uint64_t total_bytes = 0;
        bool was_cancelled = false;
        jc_status_t status = junkscleaner::platform::scan_app_leftovers(
            options, items, total_bytes, was_cancelled
        );
        if (status != JC_OK && status != JC_ERROR_CANCELLED) {
            return status;
        }

        auto* res = static_cast<jc_leftover_scan_result_t*>(
            std::malloc(sizeof(jc_leftover_scan_result_t))
        );
        if (!res) {
            return JC_ERROR_INTERNAL;
        }
        std::memset(res, 0, sizeof(jc_leftover_scan_result_t));
        res->struct_size = sizeof(jc_leftover_scan_result_t);
        res->abi_version = JC_CURRENT_ABI_VERSION;
        res->total_estimated_bytes = total_bytes;
        res->item_count = static_cast<uint32_t>(items.size());
        res->was_cancelled = was_cancelled ? 1U : 0U;
        res->items = nullptr;

        if (!items.empty()) {
            const size_t bytes = sizeof(jc_leftover_item_t) * items.size();
            res->items = static_cast<jc_leftover_item_t*>(std::malloc(bytes));
            if (!res->items) {
                std::free(res);
                return JC_ERROR_INTERNAL;
            }
            std::memcpy(res->items, items.data(), bytes);
        }

        *out_result = res;
        return was_cancelled ? JC_ERROR_CANCELLED : JC_OK;
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}

JC_API void jc_free_leftover_scan_result(jc_leftover_scan_result_t* result) {
    if (!result) {
        return;
    }
    if (result->items) {
        std::free(result->items);
        result->items = nullptr;
    }
    std::free(result);
}

JC_API jc_status_t jc_execute_leftover_cleanup(
    const jc_leftover_clean_options_t* options,
    jc_cleanup_report_t* out_report
) {
    if (!options || !out_report) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->struct_size != sizeof(jc_leftover_clean_options_t) ||
        out_report->struct_size != sizeof(jc_cleanup_report_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->abi_version != JC_CURRENT_ABI_VERSION ||
        out_report->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }
    if (options->item_count > 0 && !options->items) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

#if !defined(_WIN32)
    (void)ends_with_lnk_ci;
    (void)has_reparse_ancestor_within;
    return JC_ERROR_UNSUPPORTED;
#else
    auto start_time = std::chrono::steady_clock::now();
    out_report->selected_count = options->item_count;
    out_report->deleted_count = 0;
    out_report->skipped_count = 0;
    out_report->failed_count = 0;
    out_report->actual_bytes_deleted = 0;
    out_report->was_cancelled = 0;

    std::set<std::filesystem::path> candidate_empty_dirs;
    std::set<std::filesystem::path> safe_dir_roots;
    bool was_cancelled = false;

    try {
        for (uint32_t i = 0; i < options->item_count; ++i) {
            if (options->cancel_token && *options->cancel_token != 0) {
                was_cancelled = true;
                break;
            }

            const auto& item = options->items[i];
            std::filesystem::path full_path = utf8_to_path(item.full_path);
            std::filesystem::path approved_root = utf8_to_path(item.approved_root);

            if (full_path.empty() || approved_root.empty()) {
                out_report->skipped_count++;
                continue;
            }

            const bool is_shortcut = (item.category == JC_LEFTOVER_SHORTCUT);
            if (is_shortcut) {
                if (!ends_with_lnk_ci(full_path)) {
                    out_report->skipped_count++;
                    continue;
                }
                if (!junkscleaner::platform::is_safe_shortcut_parent(approved_root, true) &&
                    !junkscleaner::platform::is_safe_app_directory(approved_root)) {
                    out_report->skipped_count++;
                    continue;
                }
            } else {
                if (!junkscleaner::safety::is_safe_cleanup_root(approved_root) ||
                    !junkscleaner::platform::is_safe_app_directory(approved_root)) {
                    out_report->skipped_count++;
                    continue;
                }
            }

            if (!junkscleaner::safety::is_contained_within_root(full_path, approved_root)) {
                out_report->skipped_count++;
                continue;
            }

            std::error_code ec;
            if (!std::filesystem::exists(full_path, ec)) {
                out_report->skipped_count++;
                continue;
            }

            if (has_reparse_ancestor_within(full_path, approved_root)) {
                out_report->skipped_count++;
                continue;
            }

            auto lstat = std::filesystem::symlink_status(full_path, ec);
            if (ec || !std::filesystem::is_regular_file(lstat)) {
                out_report->skipped_count++;
                continue;
            }

            if (options->is_dry_run) {
                out_report->deleted_count++;
                out_report->actual_bytes_deleted += item.size_bytes;
                continue;
            }

            if (junkscleaner::safety::is_file_locked(full_path)) {
                out_report->skipped_count++;
                continue;
            }

            if (std::filesystem::remove(full_path, ec)) {
                out_report->deleted_count++;
                out_report->actual_bytes_deleted += item.size_bytes;
                if (options->remove_empty_dirs && !is_shortcut) {
                    safe_dir_roots.insert(approved_root);
                    candidate_empty_dirs.insert(full_path.parent_path());
                }
            } else {
                out_report->failed_count++;
            }
        }

        // Remove empty directories deepest-first strictly inside approved app roots
        if (!was_cancelled && !options->is_dry_run && options->remove_empty_dirs) {
            std::vector<std::filesystem::path> dirs_to_prune;
            for (const auto& start_dir : candidate_empty_dirs) {
                for (const auto& root : safe_dir_roots) {
                    if (!junkscleaner::safety::is_safe_cleanup_root(root) ||
                        !junkscleaner::platform::is_safe_app_directory(root)) {
                        continue;
                    }
                    std::error_code ec;
                    auto norm_root = std::filesystem::weakly_canonical(root, ec);
                    if (ec) continue;
                    std::filesystem::path cur = std::filesystem::weakly_canonical(start_dir, ec);
                    if (ec) continue;

                    while (!cur.empty()) {
                        if (junkscleaner::safety::is_symlink_or_reparse_point(cur)) {
                            break;
                        }
                        if (cur == norm_root) {
                            dirs_to_prune.push_back(cur);
                            break;
                        }
                        if (!junkscleaner::safety::is_contained_within_root(cur, norm_root)) {
                            break;
                        }
                        dirs_to_prune.push_back(cur);
                        auto parent = cur.parent_path();
                        if (parent == cur) break;
                        cur = parent;
                    }
                }
            }

            std::sort(dirs_to_prune.begin(), dirs_to_prune.end(),
                      [](const auto& a, const auto& b) {
                          return a.native().size() > b.native().size();
                      });
            dirs_to_prune.erase(std::unique(dirs_to_prune.begin(), dirs_to_prune.end()), dirs_to_prune.end());

            for (const auto& dir : dirs_to_prune) {
                std::error_code ec;
                if (std::filesystem::exists(dir, ec) &&
                    std::filesystem::is_directory(dir, ec) &&
                    !junkscleaner::safety::is_symlink_or_reparse_point(dir) &&
                    std::filesystem::is_empty(dir, ec)) {
                    std::filesystem::remove(dir, ec);
                }
            }
        }
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }

    auto end_time = std::chrono::steady_clock::now();
    out_report->duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(end_time - start_time).count()
    );

    if (was_cancelled) {
        out_report->was_cancelled = 1;
        return JC_ERROR_CANCELLED;
    }
    if (out_report->failed_count > 0 || out_report->skipped_count > 0) {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    return JC_OK;
#endif
}

JC_API jc_status_t jc_scan_app_registry_leftovers(
    const jc_registry_scan_options_t* options,
    jc_registry_scan_result_t** out_result
) {
    if (!options || !out_result) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->struct_size != sizeof(jc_registry_scan_options_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }

    *out_result = nullptr;
    try {
        std::vector<jc_registry_leftover_item_t> items;
        bool was_cancelled = false;
        jc_status_t status = junkscleaner::platform::scan_app_registry_leftovers(
            options, items, was_cancelled
        );
        if (status != JC_OK && status != JC_ERROR_CANCELLED) {
            return status;
        }

        auto* res = static_cast<jc_registry_scan_result_t*>(
            std::malloc(sizeof(jc_registry_scan_result_t))
        );
        if (!res) {
            return JC_ERROR_INTERNAL;
        }
        std::memset(res, 0, sizeof(jc_registry_scan_result_t));
        res->struct_size = sizeof(jc_registry_scan_result_t);
        res->abi_version = JC_CURRENT_ABI_VERSION;
        res->item_count = static_cast<uint32_t>(items.size());
        res->was_cancelled = was_cancelled ? 1U : 0U;
        res->items = nullptr;

        if (!items.empty()) {
            const size_t bytes = sizeof(jc_registry_leftover_item_t) * items.size();
            res->items = static_cast<jc_registry_leftover_item_t*>(std::malloc(bytes));
            if (!res->items) {
                std::free(res);
                return JC_ERROR_INTERNAL;
            }
            std::memcpy(res->items, items.data(), bytes);
        }

        *out_result = res;
        return was_cancelled ? JC_ERROR_CANCELLED : JC_OK;
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}

JC_API void jc_free_registry_scan_result(jc_registry_scan_result_t* result) {
    if (!result) {
        return;
    }
    if (result->items) {
        std::free(result->items);
        result->items = nullptr;
    }
    std::free(result);
}

JC_API jc_status_t jc_execute_registry_cleanup(
    const jc_registry_clean_options_t* options,
    jc_cleanup_report_t* out_report
) {
    if (!options || !out_report) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->struct_size != sizeof(jc_registry_clean_options_t) ||
        out_report->struct_size != sizeof(jc_cleanup_report_t)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if (options->abi_version != JC_CURRENT_ABI_VERSION ||
        out_report->abi_version != JC_CURRENT_ABI_VERSION) {
        return JC_ERROR_ABI_MISMATCH;
    }
    if (options->item_count > 0 && !options->items) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    try {
        return junkscleaner::platform::execute_registry_cleanup(options, out_report);
    } catch (...) {
        return JC_ERROR_INTERNAL;
    }
}
