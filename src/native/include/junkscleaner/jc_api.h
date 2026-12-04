#ifndef JUNKS_CLEANER_JC_API_H
#define JUNKS_CLEANER_JC_API_H

#include "jc_export.h"
#include "jc_types.h"
#include "jc_version.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Retrieve the C ABI version supported by this native library.
 *
 * @param out_version Pointer to jc_version_info_t. Caller must initialize
 *                    struct_size to sizeof(jc_version_info_t).
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT if out_version is NULL
 *         or struct_size does not match.
 */
JC_API jc_status_t jc_get_abi_version(jc_version_info_t* out_version);

/**
 * Retrieve the implementation library version of this native library.
 *
 * @param out_version Pointer to jc_version_info_t. Caller must initialize
 *                    struct_size to sizeof(jc_version_info_t).
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT if out_version is NULL
 *         or struct_size does not match.
 */
JC_API jc_status_t jc_get_library_version(jc_version_info_t* out_version);

/**
 * Query host OS, architecture, and feature capabilities supported by this build.
 *
 * @param out_caps Pointer to jc_capabilities_t. Caller must initialize
 *                 struct_size to sizeof(jc_capabilities_t) and
 *                 abi_version to JC_CURRENT_ABI_VERSION.
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT on bad pointer or struct_size,
 *         or JC_ERROR_ABI_MISMATCH if abi_version is not supported.
 */
JC_API jc_status_t jc_get_capabilities(jc_capabilities_t* out_caps);

/**
 * Capture a real-time system resource snapshot (CPU, memory, disk, and process counts).
 *
 * @param out_snapshot Pointer to jc_system_snapshot_t. Caller must initialize
 *                     struct_size to sizeof(jc_system_snapshot_t) and
 *                     abi_version to JC_CURRENT_ABI_VERSION.
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT on bad pointer or struct_size,
 *         or JC_ERROR_ABI_MISMATCH if abi_version is not supported.
 */
JC_API jc_status_t jc_get_system_snapshot(jc_system_snapshot_t* out_snapshot);

/**
 * Scan allow-listed cleanup targets to discover disposable candidate files.
 *
 * @param options Scan configuration options.
 * @param out_result Output pointer receiving the allocated jc_scan_result_t*.
 *                   Caller MUST free this result using jc_free_scan_result.
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT on bad arguments.
 */
JC_API jc_status_t jc_scan_cleanup_targets(
    const jc_scan_options_t* options,
    jc_scan_result_t** out_result
);

/**
 * Release memory allocated for a jc_scan_result_t.
 *
 * @param result Pointer to jc_scan_result_t to free. Safe to pass NULL.
 */
JC_API void jc_free_scan_result(jc_scan_result_t* result);

/**
 * Execute cleanup deletion of user-approved candidate items after strict revalidation.
 *
 * @param options Cleanup options containing selected items and optional cancellation token.
 * @param out_report Output pointer receiving execution metrics and deleted bytes report.
 * @return JC_OK on success, JC_ERROR_CANCELLED if aborted early by token,
 *         or JC_ERROR_PARTIAL_SUCCESS if some items failed or were skipped.
 */
JC_API jc_status_t jc_execute_cleanup(
    const jc_cleanup_options_t* options,
    jc_cleanup_report_t* out_report
);

/**
 * Execute memory optimization and cache reclamation operations.
 *
 * @param params Memory cleaning configuration (operations mask).
 * @param out_result Output pointer receiving before/after metrics and operation results.
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT on bad arguments or struct_size,
 *         JC_ERROR_ABI_MISMATCH if abi_version doesn't match,
 *         JC_ERROR_PERMISSION_DENIED if all requested ops require unheld privileges,
 *         or JC_ERROR_PARTIAL_SUCCESS if some operations succeeded while others failed.
 */
JC_API jc_status_t jc_execute_memory_clean(
    const jc_memory_clean_params_t* params,
    jc_memory_clean_result_t* out_result
);

/**
 * Capture detailed physical, commit/pagefile, cache, and memory-list statistics.
 *
 * @param out_details Output pointer to jc_memory_details_t with struct_size and abi_version set.
 * @return JC_OK on success, JC_ERROR_INVALID_ARGUMENT or JC_ERROR_ABI_MISMATCH on contract error.
 */
JC_API jc_status_t jc_get_memory_details(jc_memory_details_t* out_details);

/**
 * Execute selected memory-management operations with process exclusions and per-operation diagnostics.
 *
 * @param params Extended parameters including operations_mask and optional excluded process names.
 * @param out_result Output report receiving before/after snapshots and per-operation results.
 * @return JC_OK if all requested operations succeeded, JC_ERROR_PARTIAL_SUCCESS if mixed,
 *         JC_ERROR_UNSUPPORTED if all failed due to lack of OS/platform support,
 *         JC_ERROR_PERMISSION_DENIED if all failed due to missing privileges,
 *         or JC_ERROR_INTERNAL on unexpected error.
 */
JC_API jc_status_t jc_execute_memory_operations(
    const jc_memory_clean_ex_params_t* params,
    jc_memory_clean_ex_result_t* out_result
);

/**
 * Return a static, human-readable string description for a status code.
 *
 * @param status The status enum value.
 * @return A non-null, static, null-terminated string literal.
 */
JC_API const char* jc_status_to_string(jc_status_t status);

/**
 * @brief Enumerate installed desktop applications.
 * Caller must free non-null *out_result with jc_free_app_list_result().
 */
JC_API jc_status_t jc_list_installed_apps(
    const jc_app_list_options_t* options,
    jc_app_list_result_t** out_result
);

/**
 * @brief Free an application list result allocated by jc_list_installed_apps.
 */
JC_API void jc_free_app_list_result(jc_app_list_result_t* result);

/**
 * @brief Extract a 32x32 RGBA8888 application icon from an icon_source path (optionally ",index").
 */
JC_API jc_status_t jc_extract_app_icon(
    const char* icon_source,
    jc_app_icon_t* out_icon
);

/**
 * @brief Safely measure total regular-file bytes inside a validated install directory.
 */
JC_API jc_status_t jc_estimate_app_size(
    const char* install_location,
    uint64_t* out_size_bytes
);

/**
 * @brief Execute a native application uninstaller command and optionally wait for child processes.
 */
JC_API jc_status_t jc_run_app_uninstaller(
    const jc_uninstall_options_t* options,
    jc_uninstall_result_t* out_result
);

/**
 * @brief Scan safe, allow-listed filesystem locations for application leftovers.
 * Never scans registry keys. Caller must free *out_result with jc_free_leftover_scan_result().
 */
JC_API jc_status_t jc_scan_app_leftovers(
    const jc_leftover_scan_options_t* options,
    jc_leftover_scan_result_t** out_result
);

/**
 * @brief Free a leftover scan result allocated by jc_scan_app_leftovers.
 */
JC_API void jc_free_leftover_scan_result(jc_leftover_scan_result_t* result);

/**
 * @brief Delete user-confirmed file-system leftover items with TOCTOU & containment validation.
 */
JC_API jc_status_t jc_execute_leftover_cleanup(
    const jc_leftover_clean_options_t* options,
    jc_cleanup_report_t* out_report
);

/**
 * @brief Scan allow-listed, application-specific registry paths for leftover keys/values.
 * Caller must free non-null *out_result with jc_free_registry_scan_result().
 */
JC_API jc_status_t jc_scan_app_registry_leftovers(
    const jc_registry_scan_options_t* options,
    jc_registry_scan_result_t** out_result
);

/**
 * @brief Free a registry leftover scan result allocated by jc_scan_app_registry_leftovers.
 */
JC_API void jc_free_registry_scan_result(jc_registry_scan_result_t* result);

/**
 * @brief Delete user-confirmed per-application registry leftover keys/values safely.
 */
JC_API jc_status_t jc_execute_registry_cleanup(
    const jc_registry_clean_options_t* options,
    jc_cleanup_report_t* out_report
);

#ifdef __cplusplus
}
#endif

#endif /* JUNKS_CLEANER_JC_API_H */
