#ifndef JUNKS_CLEANER_JC_TYPES_H
#define JUNKS_CLEANER_JC_TYPES_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Status and error codes returned across the C ABI boundary.
 */
typedef enum jc_status_e {
    JC_OK                       = 0,
    JC_ERROR_INVALID_ARGUMENT   = 1,
    JC_ERROR_UNSUPPORTED        = 2,
    JC_ERROR_PERMISSION_DENIED  = 3,
    JC_ERROR_CANCELLED          = 4,
    JC_ERROR_PARTIAL_SUCCESS    = 5,
    JC_ERROR_IO_ERROR           = 6,
    JC_ERROR_INTERNAL           = 7,
    JC_ERROR_ABI_MISMATCH       = 8,
    JC_ERROR_BUFFER_TOO_SMALL   = 9
} jc_status_t;

/**
 * Operating system family identifier.
 */
typedef enum jc_os_family_e {
    JC_OS_UNKNOWN = 0,
    JC_OS_WINDOWS = 1,
    JC_OS_LINUX   = 2
} jc_os_family_t;

/**
 * Target CPU architecture.
 */
typedef enum jc_architecture_e {
    JC_ARCH_UNKNOWN = 0,
    JC_ARCH_X86_64  = 1,
    JC_ARCH_AARCH64 = 2,
    JC_ARCH_X86     = 3
} jc_architecture_t;

/**
 * Capability bitmask flags.
 */
typedef enum jc_capability_flags_e {
    JC_CAP_NONE                 = 0,
    JC_CAP_CPU_MONITORING       = (1ULL << 0),
    JC_CAP_MEMORY_MONITORING    = (1ULL << 1),
    JC_CAP_DISK_MONITORING      = (1ULL << 2),
    JC_CAP_CLEANUP_TEMP_FILES   = (1ULL << 3),
    JC_CAP_STORAGE_ANALYZER     = (1ULL << 4),
    JC_CAP_PROCESS_MONITORING   = (1ULL << 5),
    JC_CAP_STANDBY_LIST_OPS     = (1ULL << 6),
    JC_CAP_DROP_CACHES_OPS      = (1ULL << 7),
    JC_CAP_APP_UNINSTALLER      = (1ULL << 8)
} jc_capability_flags_t;

/**
 * Version information payload.
 */
typedef struct jc_version_info_s {
    uint32_t struct_size;    /* Must be sizeof(jc_version_info_t) */
    uint32_t abi_version;    /* Must match JC_CURRENT_ABI_VERSION */
    uint32_t major;
    uint32_t minor;
    uint32_t patch;
    uint32_t reserved;       /* Alignment padding */
} jc_version_info_t;

/**
 * System and platform capability report.
 */
typedef struct jc_capabilities_s {
    uint32_t struct_size;            /* Must be sizeof(jc_capabilities_t) */
    uint32_t abi_version;            /* Must match JC_CURRENT_ABI_VERSION */
    uint32_t os_family;              /* jc_os_family_t */
    uint32_t architecture;           /* jc_architecture_t */
    uint64_t supported_capabilities; /* Bitmask of supported jc_capability_flags_t */
    uint64_t elevated_capabilities;  /* Bitmask of capabilities requiring elevation */
    char os_version_string[64];      /* Human-readable OS version name (null-terminated) */
} jc_capabilities_t;

/**
 * Validity bitmask flags for system snapshot fields.
 * Distinguishes between zero values and unavailable/unsupported metrics.
 */
typedef enum jc_snapshot_validity_flags_e {
    JC_SNAPSHOT_VALID_NONE              = 0,
    JC_SNAPSHOT_VALID_CPU_USAGE         = (1ULL << 0),
    JC_SNAPSHOT_VALID_CPU_CORES         = (1ULL << 1),
    JC_SNAPSHOT_VALID_MEM_TOTAL         = (1ULL << 2),
    JC_SNAPSHOT_VALID_MEM_USED          = (1ULL << 3),
    JC_SNAPSHOT_VALID_MEM_AVAILABLE     = (1ULL << 4),
    JC_SNAPSHOT_VALID_MEM_CACHED        = (1ULL << 5),
    JC_SNAPSHOT_VALID_MEM_COMMITTED     = (1ULL << 6),
    JC_SNAPSHOT_VALID_MEM_COMMIT_LIMIT  = (1ULL << 7),
    JC_SNAPSHOT_VALID_SWAP_TOTAL        = (1ULL << 8),
    JC_SNAPSHOT_VALID_SWAP_USED         = (1ULL << 9),
    JC_SNAPSHOT_VALID_PRIMARY_DISK      = (1ULL << 10),
    JC_SNAPSHOT_VALID_PROCESS_COUNT     = (1ULL << 11),
    JC_SNAPSHOT_VALID_THREAD_COUNT      = (1ULL << 12)
} jc_snapshot_validity_flags_t;

#define JC_MAX_SNAPSHOT_DISKS 8U

/**
 * Disk volume usage snapshot.
 */
typedef struct jc_disk_info_s {
    char mount_point[32];       /* e.g. "C:\" on Windows or "/" on Linux */
    uint64_t total_bytes;
    uint64_t free_bytes;
    uint64_t available_bytes;
} jc_disk_info_t;

/**
 * Real-time system telemetry snapshot.
 */
typedef struct jc_system_snapshot_s {
    uint32_t struct_size;              /* Must be sizeof(jc_system_snapshot_t) */
    uint32_t abi_version;              /* Must match JC_CURRENT_ABI_VERSION */
    uint64_t timestamp_ms;             /* Milliseconds since Unix epoch */
    uint64_t validity_flags;           /* Bitmask of jc_snapshot_validity_flags_t */

    /* CPU Metrics */
    double cpu_usage_percent;          /* 0.0 to 100.0 */
    uint32_t logical_cpu_cores;
    uint32_t physical_cpu_cores;

    /* Memory Metrics (bytes) */
    uint64_t memory_total_bytes;
    uint64_t memory_used_bytes;
    uint64_t memory_available_bytes;
    uint64_t memory_cached_bytes;
    uint64_t memory_committed_bytes;
    uint64_t memory_commit_limit_bytes;
    uint64_t swap_total_bytes;
    uint64_t swap_used_bytes;

    /* Process/Thread counts (if exposed) */
    uint32_t process_count;
    uint32_t thread_count;

    /* Primary Disk / Volumes */
    uint32_t disk_count;
    uint32_t reserved;                 /* Alignment padding */
    jc_disk_info_t disks[JC_MAX_SNAPSHOT_DISKS];
} jc_system_snapshot_t;

/**
 * Cleanup target risk classification.
 */
typedef enum jc_risk_level_e {
    JC_RISK_LOW       = 1,   /* Disposable temp files with zero user state */
    JC_RISK_MEDIUM    = 2,   /* App caches with known regeneration semantics */
    JC_RISK_HIGH      = 3    /* Potentially sensitive or requires app restart */
} jc_risk_level_t;

/**
 * Cleanup candidate item metadata.
 */
typedef struct jc_cleanup_item_s {
    char target_id[32];          /* Target identifier (e.g. "user_temp") */
    char relative_path[260];     /* Path relative to target root */
    char display_path[260];      /* Safe display representation */
    uint64_t size_bytes;         /* File size in bytes */
    uint64_t last_modified_ms;   /* Modification time in epoch ms */
    uint32_t risk_level;         /* jc_risk_level_t */
    uint32_t is_locked;          /* 1 if locked or inaccessible, 0 otherwise */
} jc_cleanup_item_t;

/**
 * Scan request parameters.
 */
typedef struct jc_scan_options_s {
    uint32_t struct_size;              /* sizeof(jc_scan_options_t) */
    uint32_t abi_version;              /* JC_CURRENT_ABI_VERSION */
    const char* custom_root_override;  /* Override root for safety testing; NULL for OS default */
    uint32_t min_age_seconds;          /* Minimum file age in seconds; 0 for all */
    uint32_t max_depth;                /* Maximum traversal directory depth (default: 5) */
} jc_scan_options_t;

/**
 * Complete scan result container.
 */
typedef struct jc_scan_result_s {
    uint32_t struct_size;              /* sizeof(jc_scan_result_t) */
    uint32_t abi_version;              /* JC_CURRENT_ABI_VERSION */
    uint64_t total_candidates_count;   /* Count of discovered candidate files */
    uint64_t total_estimated_bytes;    /* Sum of candidate file sizes */
    uint32_t item_count;               /* Number of items in items array */
    uint32_t reserved;                 /* Alignment */
    jc_cleanup_item_t* items;          /* Dynamically allocated array of items */
} jc_scan_result_t;

/**
 * Cleanup execution parameters.
 */
typedef struct jc_cleanup_options_s {
    uint32_t struct_size;              /* sizeof(jc_cleanup_options_t) */
    uint32_t abi_version;              /* JC_CURRENT_ABI_VERSION */
    const char* custom_root_override;  /* Must match approved target root */
    uint32_t item_count;               /* Number of items selected for deletion */
    uint32_t is_dry_run;               /* 1 = simulate without deletion, 0 = delete */
    const jc_cleanup_item_t* items;    /* Items selected by user to delete */
    const volatile int32_t* cancel_token; /* Cooperative cancellation flag pointer; NULL if none */
} jc_cleanup_options_t;

/**
 * Cleanup execution report.
 */
typedef struct jc_cleanup_report_s {
    uint32_t struct_size;              /* sizeof(jc_cleanup_report_t) */
    uint32_t abi_version;              /* JC_CURRENT_ABI_VERSION */
    uint64_t duration_ms;              /* Elapsed execution time in milliseconds */
    uint64_t selected_count;           /* Total items requested */
    uint64_t deleted_count;            /* Successfully removed items */
    uint64_t skipped_count;            /* Skipped (e.g. locked, changed, symlinks) */
    uint64_t failed_count;             /* Attempted but failed with I/O error */
    uint64_t actual_bytes_deleted;     /* Total bytes actually freed from disk */
    uint32_t was_cancelled;            /* 1 if terminated early by cancellation token */
    uint32_t reserved;                 /* Alignment */
} jc_cleanup_report_t;

/**
 * Memory cleanup operation flags.
 */
typedef enum jc_memory_operation_flags_e {
    JC_MEM_OP_NONE                  = 0,
    JC_MEM_OP_WORKING_SETS          = (1U << 0), /* Trim working sets of running processes */
    JC_MEM_OP_SYSTEM_CACHE          = (1U << 1), /* Flush system file cache / system working set */
    JC_MEM_OP_STANDBY_LIST          = (1U << 2), /* Purge standby page list */
    JC_MEM_OP_MODIFIED_LIST         = (1U << 3), /* Flush modified page list to pagefile/disk */
    JC_MEM_OP_COMBINED_LIST         = (1U << 4), /* Combine identical physical memory pages (deduplication) */
    JC_MEM_OP_REGISTRY_CACHE        = (1U << 5), /* Flush registry reconciliation cache / hive buffers */
    JC_MEM_OP_MODIFIED_FILE_CACHE   = (1U << 6), /* Flush volume write order & file buffers */
    JC_MEM_OP_STANDBY_LOW_PRIORITY  = (1U << 7)  /* Purge only low-priority standby pages */
} jc_memory_operation_flags_t;

/**
 * Memory cleanup execution parameters.
 */
typedef struct jc_memory_clean_params_s {
    uint32_t struct_size;          /* Must be sizeof(jc_memory_clean_params_t) */
    uint32_t abi_version;          /* Must match JC_CURRENT_ABI_VERSION */
    uint32_t operations_mask;      /* Bitmask of jc_memory_operation_flags_t */
    uint32_t reserved;             /* Alignment padding */
} jc_memory_clean_params_t;

/**
 * Memory cleanup execution result report.
 */
typedef struct jc_memory_clean_result_s {
    uint32_t struct_size;              /* Must be sizeof(jc_memory_clean_result_t) */
    uint32_t abi_version;              /* Must match JC_CURRENT_ABI_VERSION */
    uint64_t before_used_bytes;        /* Used memory before cleaning */
    uint64_t after_used_bytes;         /* Used memory after cleaning */
    uint64_t bytes_reclaimed;          /* Bytes reclaimed (0 if increased or unchanged) */
    uint32_t operations_attempted;     /* Mask of attempted operations */
    uint32_t operations_succeeded;     /* Mask of succeeded operations */
    uint32_t operations_failed;        /* Mask of failed operations */
    uint32_t processes_trimmed;        /* Count of processes whose working sets were trimmed */
    uint32_t processes_failed;         /* Count of processes that could not be trimmed */
    uint32_t reserved;                 /* Alignment padding */
} jc_memory_clean_result_t;

/**
 * Per-operation outcome status for memory management operations.
 */
typedef enum jc_memory_op_status_e {
    JC_MEM_OP_STATUS_NOT_REQUESTED     = 0,
    JC_MEM_OP_STATUS_SUCCESS           = 1,
    JC_MEM_OP_STATUS_FAILED            = 2,
    JC_MEM_OP_STATUS_UNSUPPORTED       = 3,
    JC_MEM_OP_STATUS_PERMISSION_DENIED = 4
} jc_memory_op_status_t;

/**
 * Validity flags for jc_memory_details_t fields.
 */
typedef enum jc_memory_details_validity_e {
    JC_MEM_DETAIL_VALID_NONE            = 0,
    JC_MEM_DETAIL_VALID_PHYS            = (1ULL << 0), /* physical total, available, load% */
    JC_MEM_DETAIL_VALID_PAGEFILE        = (1ULL << 1), /* pagefile/commit-limit from GlobalMemoryStatusEx */
    JC_MEM_DETAIL_VALID_COMMIT          = (1ULL << 2), /* CommitTotal / CommitLimit from GetPerformanceInfo */
    JC_MEM_DETAIL_VALID_SYSTEM_CACHE    = (1ULL << 3), /* SystemCache from GetPerformanceInfo */
    JC_MEM_DETAIL_VALID_MEMORY_LISTS    = (1ULL << 4)  /* Standby, Modified, Free, Zeroed from SystemMemoryListInformation */
} jc_memory_details_validity_t;

/**
 * Detailed memory snapshot exposing physical, commit/pagefile, cache, and memory-list metrics.
 */
typedef struct jc_memory_details_s {
    uint32_t struct_size;               /* Must be sizeof(jc_memory_details_t) */
    uint32_t abi_version;               /* Must match JC_CURRENT_ABI_VERSION */
    uint64_t timestamp_ms;              /* Milliseconds since Unix epoch */
    uint64_t validity_flags;            /* Bitmask of jc_memory_details_validity_t */
    uint32_t memory_load_percent;       /* GlobalMemoryStatusEx dwMemoryLoad (0-100) */
    uint32_t page_size_bytes;           /* OS page size in bytes */
    uint64_t physical_total_bytes;      /* Total physical RAM */
    uint64_t physical_available_bytes;  /* Available physical RAM */
    uint64_t pagefile_total_bytes;      /* Total commit/pagefile limit reported by GlobalMemoryStatusEx */
    uint64_t pagefile_available_bytes;  /* Available commit/pagefile reported by GlobalMemoryStatusEx */
    uint64_t commit_total_bytes;        /* Currently committed memory */
    uint64_t commit_limit_bytes;        /* System commit limit */
    uint64_t system_cache_bytes;        /* Resident system file cache */
    uint64_t standby_bytes;             /* Standby page list bytes (only when VALID_MEMORY_LISTS set) */
    uint64_t modified_bytes;            /* Modified page list bytes (only when VALID_MEMORY_LISTS set) */
    uint64_t free_bytes;                /* Free page list bytes (only when VALID_MEMORY_LISTS set) */
    uint64_t zeroed_bytes;              /* Zeroed page list bytes (only when VALID_MEMORY_LISTS set) */
} jc_memory_details_t;

#define JC_MAX_MEMORY_OP_REPORTS 8U

/**
 * Individual result record for a single memory operation.
 */
typedef struct jc_memory_op_report_s {
    uint32_t operation_flag;            /* Single jc_memory_operation_flags_t bit */
    uint32_t op_status;                 /* jc_memory_op_status_t */
    int32_t native_status;              /* NTSTATUS or Win32/errno code (0 on success) */
    uint32_t is_ntstatus;               /* 1 if native_status is NTSTATUS, 0 if Win32/errno */
    uint64_t duration_ms;               /* Elapsed execution duration in milliseconds */
    uint64_t available_before_bytes;    /* Physical available bytes immediately before op */
    uint64_t available_after_bytes;     /* Physical available bytes immediately after op */
    int64_t available_delta_bytes;      /* Signed change in available bytes (after - before) */
    uint32_t items_processed;           /* Processes trimmed, volumes flushed, or pages combined */
    uint32_t items_failed;              /* Items that failed or denied access */
    char message[160];                  /* Human-readable status or diagnostic reason */
} jc_memory_op_report_t;

/**
 * Extended memory cleanup execution parameters supporting process exclusions.
 */
typedef struct jc_memory_clean_ex_params_s {
    uint32_t struct_size;               /* Must be sizeof(jc_memory_clean_ex_params_t) */
    uint32_t abi_version;               /* Must match JC_CURRENT_ABI_VERSION */
    uint32_t operations_mask;           /* Bitmask of jc_memory_operation_flags_t */
    uint32_t exclusion_count;           /* Number of entries in excluded_process_names */
    const char* const* excluded_process_names; /* UTF-8 process names to skip during working-set trim */
    uint32_t trim_own_working_set;      /* 1 to trim current process working set after ops, 0 otherwise */
    uint32_t reserved;                  /* Alignment padding */
} jc_memory_clean_ex_params_t;

/**
 * Extended memory cleanup execution report with before/after snapshots and per-operation results.
 */
typedef struct jc_memory_clean_ex_result_s {
    uint32_t struct_size;               /* Must be sizeof(jc_memory_clean_ex_result_t) */
    uint32_t abi_version;               /* Must match JC_CURRENT_ABI_VERSION */
    jc_memory_details_t before_details; /* Memory state before requested operations */
    jc_memory_details_t after_details;  /* Memory state after requested operations */
    uint64_t total_duration_ms;         /* Total elapsed duration across all operations */
    uint32_t operations_attempted;      /* Mask of attempted operations */
    uint32_t operations_succeeded;      /* Mask of succeeded operations */
    uint32_t operations_failed;         /* Mask of failed/permission-denied operations */
    uint32_t operations_unsupported;    /* Mask of unsupported operations */
    uint32_t op_report_count;           /* Number of valid entries in op_reports */
    uint32_t reserved;                  /* Alignment padding */
    jc_memory_op_report_t op_reports[JC_MAX_MEMORY_OP_REPORTS];
} jc_memory_clean_ex_result_t;

/**
 * Detected installer framework classification for installed applications.
 */
typedef enum jc_app_installer_type_e {
    JC_INSTALLER_UNKNOWN = 0,
    JC_INSTALLER_WIN32   = 1,
    JC_INSTALLER_MSI     = 2,
    JC_INSTALLER_INNO    = 3,
    JC_INSTALLER_NSIS    = 4,
    JC_INSTALLER_APPX    = 5
} jc_app_installer_type_t;

/**
 * Registry hive / architecture view where an application entry was discovered.
 */
typedef enum jc_app_hive_e {
    JC_HIVE_UNKNOWN      = 0,
    JC_HIVE_HKLM_64      = 1,
    JC_HIVE_HKLM_32      = 2,
    JC_HIVE_HKCU         = 3,
    JC_HIVE_APPX         = 4,
    JC_HIVE_MSI_USERDATA = 5
} jc_app_hive_t;

/**
 * Registry hive / WOW64 target view for registry leftover items.
 */
typedef enum jc_reg_hive_e {
    JC_REG_HIVE_UNKNOWN = 0,
    JC_REG_HIVE_HKLM_64 = 1,
    JC_REG_HIVE_HKLM_32 = 2,
    JC_REG_HIVE_HKCU_64 = 3,
    JC_REG_HIVE_HKCU_32 = 4,
    JC_REG_HIVE_HKCR    = 5
} jc_reg_hive_t;

/**
 * File-system leftover category.
 */
typedef enum jc_leftover_category_e {
    JC_LEFTOVER_INSTALL_DIR     = 0,
    JC_LEFTOVER_APPDATA_LOCAL   = 1,
    JC_LEFTOVER_APPDATA_ROAMING = 2,
    JC_LEFTOVER_PROGRAM_DATA    = 3,
    JC_LEFTOVER_SHORTCUT        = 4
} jc_leftover_category_t;

#define JC_APP_ICON_SIZE 32U
#define JC_APP_ICON_BYTES (JC_APP_ICON_SIZE * JC_APP_ICON_SIZE * 4U)

/**
 * Metadata describing an installed desktop application.
 */
typedef struct jc_installed_app_s {
    char app_id[256];
    char display_name[256];
    char publisher[256];
    char display_version[64];
    char install_date[32];
    char install_location[512];
    char uninstall_string[512];
    char quiet_uninstall_string[512];
    char icon_source[512];
    char registry_key_path[512];
    char product_code[64];
    char package_full_name[256];
    uint64_t estimated_size_bytes;
    uint32_t installer_type;
    uint32_t hive;
    uint32_t is_windows_installer;
    uint32_t has_quiet_uninstall;
    uint32_t can_uninstall;
    uint32_t is_store_app;
} jc_installed_app_t;

/**
 * Caller-owned 32x32 RGBA8888 bitmap container for an extracted application icon.
 */
typedef struct jc_app_icon_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t width;
    uint32_t height;
    uint32_t has_icon;
    uint32_t reserved;
    uint8_t rgba_pixels[4096];
} jc_app_icon_t;

/**
 * Options for enumerating installed applications.
 */
typedef struct jc_app_list_options_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t include_system_components;
    uint32_t calculate_missing_sizes;
    const char* test_root_override;
} jc_app_list_options_t;

/**
 * Heap-allocated result list of installed applications. Must be freed via jc_free_app_list_result.
 */
typedef struct jc_app_list_result_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t app_count;
    uint32_t reserved;
    jc_installed_app_t* apps;
} jc_app_list_result_t;

/**
 * Options for launching and tracking an application's native uninstaller or Store removal.
 */
typedef struct jc_uninstall_options_s {
    uint32_t struct_size;
    uint32_t abi_version;
    const char* uninstall_command;
    const char* package_full_name;
    uint32_t wait_for_children;
    uint32_t timeout_ms;
    volatile int32_t* cancel_token;
} jc_uninstall_options_t;

/**
 * Execution outcome report for an application uninstaller invocation.
 */
typedef struct jc_uninstall_result_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t launched;
    uint32_t exited;
    int32_t exit_code;
    uint32_t timed_out;
    uint32_t was_cancelled;
    uint32_t child_processes_waited;
    uint64_t duration_ms;
    char message[256];
} jc_uninstall_result_t;

/**
 * Single validated file-system leftover candidate associated with an application.
 */
typedef struct jc_leftover_item_s {
    char full_path[520];
    char approved_root[520];
    uint64_t size_bytes;
    uint32_t category;
    uint32_t is_locked;
} jc_leftover_item_t;

/**
 * Options for scanning file-system leftovers (install folder, AppData, ProgramData, shortcuts).
 */
typedef struct jc_leftover_scan_options_s {
    uint32_t struct_size;
    uint32_t abi_version;
    const char* app_name;
    const char* publisher;
    const char* install_location;
    const char* test_roots_override;
    uint32_t max_depth;
    uint32_t reserved;
    volatile int32_t* cancel_token;
} jc_leftover_scan_options_t;

/**
 * Heap-allocated result list of leftover candidates. Must be freed via jc_free_leftover_scan_result.
 */
typedef struct jc_leftover_scan_result_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint64_t total_estimated_bytes;
    uint32_t item_count;
    uint32_t was_cancelled;
    jc_leftover_item_t* items;
} jc_leftover_scan_result_t;

/**
 * Options for executing user-confirmed leftover file deletion.
 */
typedef struct jc_leftover_clean_options_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t item_count;
    uint32_t is_dry_run;
    uint32_t remove_empty_dirs;
    uint32_t reserved;
    const jc_leftover_item_t* items;
    volatile int32_t* cancel_token;
} jc_leftover_clean_options_t;

/**
 * Single validated registry leftover key or value associated with an uninstalled app.
 */
typedef struct jc_registry_leftover_item_s {
    uint32_t hive;         /* jc_reg_hive_t */
    uint32_t is_value;     /* 0 = delete key tree, 1 = delete named value only */
    char key_path[512];
    char value_name[256];
    char reason[128];
} jc_registry_leftover_item_t;

/**
 * Options for scanning application-specific registry leftovers.
 */
typedef struct jc_registry_scan_options_s {
    uint32_t struct_size;
    uint32_t abi_version;
    const char* app_name;
    const char* publisher;
    const char* install_location;
    const char* registry_key_path;
    const char* product_code;
    uint32_t source_hive;              /* jc_app_hive_t */
    uint32_t is_force_removal;         /* 1 = include own Uninstall/MSI key even if still registered */
    const char* test_reg_root_override;/* Optional HKCU subkey sandbox for automated tests */
    volatile int32_t* cancel_token;
} jc_registry_scan_options_t;

/**
 * Heap-allocated result list of registry leftover items.
 * Caller must free via jc_free_registry_scan_result().
 */
typedef struct jc_registry_scan_result_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t item_count;
    uint32_t was_cancelled;
    jc_registry_leftover_item_t* items;
} jc_registry_scan_result_t;

/**
 * Options for executing user-confirmed per-application registry leftover cleanup.
 */
typedef struct jc_registry_clean_options_s {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t item_count;
    uint32_t is_dry_run;
    const jc_registry_leftover_item_t* items;
    const char* test_reg_root_override;
    volatile int32_t* cancel_token;
} jc_registry_clean_options_t;

#ifdef __cplusplus
}
#endif

#endif /* JUNKS_CLEANER_JC_TYPES_H */
