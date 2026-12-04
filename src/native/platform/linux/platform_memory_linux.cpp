#if defined(__linux__)

#include "platform/platform_memory.h"
#include <algorithm>
#include <chrono>
#include <cstring>
#include <fcntl.h>
#include <fstream>
#include <sstream>
#include <string>
#include <unistd.h>
#include <vector>

namespace junkscleaner::platform {

namespace {

void copy_message(char (&dst)[160], const std::string& msg) {
    std::memset(dst, 0, sizeof(dst));
    size_t n = std::min(msg.size(), sizeof(dst) - 1);
    std::memcpy(dst, msg.data(), n);
}

uint64_t now_epoch_ms() {
    auto now = std::chrono::system_clock::now();
    return static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(now.time_since_epoch()).count()
    );
}

void add_report(
    jc_memory_clean_ex_result_t* out_result,
    uint32_t op_flag,
    jc_memory_op_status_t op_status,
    int32_t native_status,
    uint64_t duration_ms,
    uint64_t avail_before,
    uint64_t avail_after,
    const std::string& message
) {
    if (!out_result || out_result->op_report_count >= JC_MAX_MEMORY_OP_REPORTS) {
        return;
    }

    out_result->operations_attempted |= op_flag;
    if (op_status == JC_MEM_OP_STATUS_SUCCESS) {
        out_result->operations_succeeded |= op_flag;
    } else if (op_status == JC_MEM_OP_STATUS_UNSUPPORTED) {
        out_result->operations_unsupported |= op_flag;
    } else {
        out_result->operations_failed |= op_flag;
    }

    jc_memory_op_report_t report{};
    report.operation_flag = op_flag;
    report.op_status = op_status;
    report.native_status = native_status;
    report.is_ntstatus = 0;
    report.duration_ms = duration_ms;
    report.available_before_bytes = avail_before;
    report.available_after_bytes = avail_after;
    if (avail_after >= avail_before) {
        report.available_delta_bytes = static_cast<int64_t>(avail_after - avail_before);
    } else {
        report.available_delta_bytes = -static_cast<int64_t>(avail_before - avail_after);
    }
    copy_message(report.message, message);

    out_result->op_reports[out_result->op_report_count++] = report;
}

} // namespace

bool is_process_elevated() {
    return geteuid() == 0;
}

bool capture_memory_details(jc_memory_details_t* out_details) {
    if (!out_details) {
        return false;
    }

    uint32_t saved_size = out_details->struct_size;
    uint32_t saved_abi = out_details->abi_version;
    std::memset(out_details, 0, sizeof(*out_details));
    out_details->struct_size = saved_size;
    out_details->abi_version = saved_abi;
    out_details->timestamp_ms = now_epoch_ms();

    long page_sz = sysconf(_SC_PAGESIZE);
    if (page_sz > 0) {
        out_details->page_size_bytes = static_cast<uint32_t>(page_sz);
    }

    std::ifstream file("/proc/meminfo");
    if (!file.is_open()) {
        return false;
    }

    std::string line;
    uint64_t mem_total_kb = 0, mem_free_kb = 0, mem_available_kb = 0;
    uint64_t buffers_kb = 0, cached_kb = 0, dirty_kb = 0;
    uint64_t swap_total_kb = 0, swap_free_kb = 0;
    uint64_t commit_limit_kb = 0, committed_as_kb = 0;

    while (std::getline(file, line)) {
        std::istringstream ss(line);
        std::string key;
        uint64_t val = 0;
        if (ss >> key >> val) {
            if (key == "MemTotal:") mem_total_kb = val;
            else if (key == "MemFree:") mem_free_kb = val;
            else if (key == "MemAvailable:") mem_available_kb = val;
            else if (key == "Buffers:") buffers_kb = val;
            else if (key == "Cached:") cached_kb = val;
            else if (key == "Dirty:") dirty_kb = val;
            else if (key == "SwapTotal:") swap_total_kb = val;
            else if (key == "SwapFree:") swap_free_kb = val;
            else if (key == "CommitLimit:") commit_limit_kb = val;
            else if (key == "Committed_AS:") committed_as_kb = val;
        }
    }

    uint64_t validity = JC_MEM_DETAIL_VALID_NONE;
    if (mem_total_kb > 0) {
        out_details->physical_total_bytes = mem_total_kb * 1024ULL;
        if (mem_available_kb > 0) {
            out_details->physical_available_bytes = mem_available_kb * 1024ULL;
        } else {
            out_details->physical_available_bytes = (mem_free_kb + buffers_kb + cached_kb) * 1024ULL;
        }
        uint64_t used = (out_details->physical_total_bytes >= out_details->physical_available_bytes)
                            ? (out_details->physical_total_bytes - out_details->physical_available_bytes)
                            : 0;
        out_details->memory_load_percent = static_cast<uint32_t>(
            (used * 100ULL) / out_details->physical_total_bytes
        );
        validity |= JC_MEM_DETAIL_VALID_PHYS;
    }

    if (swap_total_kb > 0) {
        out_details->pagefile_total_bytes = swap_total_kb * 1024ULL;
        out_details->pagefile_available_bytes = swap_free_kb * 1024ULL;
        validity |= JC_MEM_DETAIL_VALID_PAGEFILE;
    }

    if (commit_limit_kb > 0) {
        out_details->commit_total_bytes = committed_as_kb * 1024ULL;
        out_details->commit_limit_bytes = commit_limit_kb * 1024ULL;
        validity |= JC_MEM_DETAIL_VALID_COMMIT;
    }

    if (cached_kb > 0 || buffers_kb > 0) {
        out_details->system_cache_bytes = (cached_kb + buffers_kb) * 1024ULL;
        validity |= JC_MEM_DETAIL_VALID_SYSTEM_CACHE;
    }

    out_details->free_bytes = mem_free_kb * 1024ULL;
    out_details->modified_bytes = dirty_kb * 1024ULL;
    out_details->validity_flags = validity;
    return (validity & JC_MEM_DETAIL_VALID_PHYS) != 0;
}

jc_status_t execute_platform_memory_operations(
    uint32_t operations_mask,
    const std::vector<std::string>& /*excluded_processes*/,
    bool /*trim_own_working_set*/,
    jc_memory_clean_ex_result_t* out_result
) {
    if (!out_result || operations_mask == JC_MEM_OP_NONE) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    out_result->before_details.struct_size = sizeof(jc_memory_details_t);
    out_result->before_details.abi_version = JC_CURRENT_ABI_VERSION;
    capture_memory_details(&out_result->before_details);

    auto total_start = std::chrono::steady_clock::now();

    auto run_sync_op = [&](uint32_t flag, const char* label) {
        jc_memory_details_t b{};
        capture_memory_details(&b);
        auto s = std::chrono::steady_clock::now();
        sync();
        auto e = std::chrono::steady_clock::now();
        jc_memory_details_t a{};
        capture_memory_details(&a);
        uint64_t ms = static_cast<uint64_t>(
            std::chrono::duration_cast<std::chrono::milliseconds>(e - s).count()
        );
        add_report(out_result, flag, JC_MEM_OP_STATUS_SUCCESS, 0, ms,
                   b.physical_available_bytes, a.physical_available_bytes, label);
    };

    auto run_drop_op = [&](uint32_t flag, const char* label) {
        jc_memory_details_t b{};
        capture_memory_details(&b);
        auto s = std::chrono::steady_clock::now();
        jc_memory_op_status_t st = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        int32_t err = EACCES;
        std::string msg = std::string(label) + " requires root privileges on Linux";
        if (geteuid() == 0) {
            sync();
            std::ofstream drop_file("/proc/sys/vm/drop_caches");
            if (drop_file.is_open()) {
                drop_file << "3" << std::endl;
                drop_file.close();
                st = JC_MEM_OP_STATUS_SUCCESS;
                err = 0;
                msg = std::string(label) + " completed";
            } else {
                st = JC_MEM_OP_STATUS_FAILED;
                err = EIO;
                msg = "Failed to open /proc/sys/vm/drop_caches";
            }
        }
        auto e = std::chrono::steady_clock::now();
        jc_memory_details_t a{};
        capture_memory_details(&a);
        uint64_t ms = static_cast<uint64_t>(
            std::chrono::duration_cast<std::chrono::milliseconds>(e - s).count()
        );
        add_report(out_result, flag, st, err, ms,
                   b.physical_available_bytes, a.physical_available_bytes, msg);
    };

    if (operations_mask & JC_MEM_OP_WORKING_SETS) {
        add_report(out_result, JC_MEM_OP_WORKING_SETS, JC_MEM_OP_STATUS_UNSUPPORTED, 0, 0,
                   out_result->before_details.physical_available_bytes,
                   out_result->before_details.physical_available_bytes,
                   "Per-process working-set trim is Windows-only");
    }

    if (operations_mask & JC_MEM_OP_SYSTEM_CACHE) {
        run_drop_op(JC_MEM_OP_SYSTEM_CACHE, "Page cache drop");
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LIST) {
        run_drop_op(JC_MEM_OP_STANDBY_LIST, "Standby/page cache drop");
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LOW_PRIORITY) {
        run_drop_op(JC_MEM_OP_STANDBY_LOW_PRIORITY, "Low-priority cache drop");
    }
    if (operations_mask & JC_MEM_OP_MODIFIED_LIST) {
        run_sync_op(JC_MEM_OP_MODIFIED_LIST, "Dirty pages synced to disk via sync()");
    }
    if (operations_mask & JC_MEM_OP_MODIFIED_FILE_CACHE) {
        run_sync_op(JC_MEM_OP_MODIFIED_FILE_CACHE, "Filesystem buffers synced via sync()");
    }
    if (operations_mask & JC_MEM_OP_COMBINED_LIST) {
        add_report(out_result, JC_MEM_OP_COMBINED_LIST, JC_MEM_OP_STATUS_UNSUPPORTED, 0, 0,
                   out_result->before_details.physical_available_bytes,
                   out_result->before_details.physical_available_bytes,
                   "Windows memory combining is unsupported on Linux");
    }
    if (operations_mask & JC_MEM_OP_REGISTRY_CACHE) {
        add_report(out_result, JC_MEM_OP_REGISTRY_CACHE, JC_MEM_OP_STATUS_UNSUPPORTED, 0, 0,
                   out_result->before_details.physical_available_bytes,
                   out_result->before_details.physical_available_bytes,
                   "Windows registry reconciliation is unsupported on Linux");
    }

    auto total_end = std::chrono::steady_clock::now();
    out_result->total_duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(total_end - total_start).count()
    );

    out_result->after_details.struct_size = sizeof(jc_memory_details_t);
    out_result->after_details.abi_version = JC_CURRENT_ABI_VERSION;
    capture_memory_details(&out_result->after_details);

    if (out_result->operations_succeeded == out_result->operations_attempted) {
        return JC_OK;
    }
    if (out_result->operations_succeeded > 0) {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    if (out_result->operations_unsupported == out_result->operations_attempted) {
        return JC_ERROR_UNSUPPORTED;
    }
    if (geteuid() != 0) {
        return JC_ERROR_PERMISSION_DENIED;
    }
    return JC_ERROR_UNSUPPORTED;
}

jc_status_t execute_platform_memory_clean(
    uint32_t operations_mask,
    MemoryCleanDetail& detail
) {
    if (operations_mask == JC_MEM_OP_NONE) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    detail = MemoryCleanDetail{};

    jc_memory_clean_ex_result_t ex{};
    ex.struct_size = sizeof(ex);
    ex.abi_version = JC_CURRENT_ABI_VERSION;

    jc_status_t status = execute_platform_memory_operations(operations_mask, {}, false, &ex);
    detail.operations_attempted = ex.operations_attempted;
    detail.operations_succeeded = ex.operations_succeeded;
    detail.operations_failed = ex.operations_failed | ex.operations_unsupported;
    detail.operations_unsupported = ex.operations_unsupported;
    return status;
}

} // namespace junkscleaner::platform

#endif // __linux__
