#ifndef JUNKS_CLEANER_PLATFORM_MEMORY_H
#define JUNKS_CLEANER_PLATFORM_MEMORY_H

#include "junkscleaner/jc_types.h"
#include "junkscleaner/jc_version.h"
#include <string>
#include <vector>

namespace junkscleaner::platform {

struct MemoryCleanDetail {
    uint32_t operations_attempted{0};
    uint32_t operations_succeeded{0};
    uint32_t operations_failed{0};
    uint32_t operations_unsupported{0};
    uint32_t processes_trimmed{0};
    uint32_t processes_failed{0};
};

/**
 * Capture detailed memory metrics (GlobalMemoryStatusEx, GetPerformanceInfo, and memory lists if exposed).
 */
bool capture_memory_details(jc_memory_details_t* out_details);

/**
 * Platform-specific implementation for executing memory operations with exclusions and per-op reports.
 */
jc_status_t execute_platform_memory_operations(
    uint32_t operations_mask,
    const std::vector<std::string>& excluded_processes,
    bool trim_own_working_set,
    jc_memory_clean_ex_result_t* out_result
);

/**
 * Platform-specific implementation for executing legacy memory optimization operations.
 *
 * @param operations_mask Bitmask of jc_memory_operation_flags_t.
 * @param detail Output detail struct tracking per-operation and process success/failure.
 * @return jc_status_t status code representing execution outcome.
 */
jc_status_t execute_platform_memory_clean(
    uint32_t operations_mask,
    MemoryCleanDetail& detail
);

/**
 * Query whether the current process is running with administrative (Windows) or root (Linux) privileges.
 */
bool is_process_elevated();

} // namespace junkscleaner::platform

#endif // JUNKS_CLEANER_PLATFORM_MEMORY_H
