#include "junkscleaner/jc_api.h"
#include <iostream>
#include <cassert>

#define TEST_ASSERT(cond, msg) \
    do { \
        if (!(cond)) { \
            std::cerr << "FAILED: " << msg << " (" << #cond << ") at " << __FILE__ << ":" << __LINE__ << std::endl; \
            return 1; \
        } \
    } while (0)

int main() {
    std::cout << "[TEST] Starting Memory Cleaner API & Parameter Tests..." << std::endl;

    // 1. Null pointers
    {
        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t status = jc_execute_memory_clean(nullptr, &res);
        TEST_ASSERT(status == JC_ERROR_INVALID_ARGUMENT, "Null params must return JC_ERROR_INVALID_ARGUMENT");
    }
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;
        jc_status_t status = jc_execute_memory_clean(&params, nullptr);
        TEST_ASSERT(status == JC_ERROR_INVALID_ARGUMENT, "Null result must return JC_ERROR_INVALID_ARGUMENT");
    }

    // 2. Struct size mismatch
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t) - 4;
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;
        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(status == JC_ERROR_INVALID_ARGUMENT, "Bad params struct_size must return JC_ERROR_INVALID_ARGUMENT");
    }
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;
        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t) - 4;
        res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(status == JC_ERROR_INVALID_ARGUMENT, "Bad result struct_size must return JC_ERROR_INVALID_ARGUMENT");
    }

    // 3. ABI version mismatch
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = 0xdeadbeef;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;
        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(status == JC_ERROR_ABI_MISMATCH, "Mismatched ABI version must return JC_ERROR_ABI_MISMATCH");
    }

    // 4. Empty operation mask
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_NONE;
        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(status == JC_ERROR_INVALID_ARGUMENT, "Empty operation mask must return JC_ERROR_INVALID_ARGUMENT");
    }

    // 5. Foreground-safe per-process working set trim (standard user + elevated)
#if defined(_WIN32)
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;

        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;

        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(
            status == JC_OK || status == JC_ERROR_PARTIAL_SUCCESS || status == JC_ERROR_PERMISSION_DENIED,
            "Working set trim must return OK, PARTIAL_SUCCESS, or PERMISSION_DENIED"
        );
        TEST_ASSERT((res.operations_attempted & JC_MEM_OP_WORKING_SETS) != 0, "Operation attempted must include JC_MEM_OP_WORKING_SETS");
        TEST_ASSERT(res.before_used_bytes > 0, "Before memory usage must be recorded");
        TEST_ASSERT(res.after_used_bytes > 0, "After memory usage must be recorded");
        if (status == JC_OK) {
            TEST_ASSERT(res.processes_trimmed > 0, "At least one background process must be trimmed");
        }

        std::cout << "  - Memory Before: " << (res.before_used_bytes / (1024 * 1024)) << " MB" << std::endl;
        std::cout << "  - Memory After:  " << (res.after_used_bytes / (1024 * 1024)) << " MB" << std::endl;
        std::cout << "  - Processes Trimmed: " << res.processes_trimmed << " (Inaccessible: " << res.processes_failed << ")" << std::endl;
    }

    // 6. Safe Core multi-target sequence (Modified List + Standby List + System Cache)
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_MODIFIED_LIST | JC_MEM_OP_STANDBY_LIST | JC_MEM_OP_SYSTEM_CACHE;

        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;

        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(
            status == JC_OK || status == JC_ERROR_PARTIAL_SUCCESS || status == JC_ERROR_PERMISSION_DENIED,
            "Safe Core ops must return OK, PARTIAL_SUCCESS, or PERMISSION_DENIED when unprivileged"
        );
        TEST_ASSERT(res.operations_attempted == (JC_MEM_OP_MODIFIED_LIST | JC_MEM_OP_STANDBY_LIST | JC_MEM_OP_SYSTEM_CACHE),
                    "Operations attempted must match Safe Core mask");
        std::cout << "  - Safe Core multi-target check complete (status=" << status << ")" << std::endl;
    }

    // 7. Detailed memory snapshot (jc_get_memory_details)
    {
        TEST_ASSERT(jc_get_memory_details(nullptr) == JC_ERROR_INVALID_ARGUMENT, "Null details must return INVALID_ARGUMENT");

        jc_memory_details_t bad_size{};
        bad_size.struct_size = sizeof(jc_memory_details_t) - 4;
        bad_size.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_get_memory_details(&bad_size) == JC_ERROR_INVALID_ARGUMENT, "Bad details struct_size must fail");

        jc_memory_details_t bad_abi{};
        bad_abi.struct_size = sizeof(jc_memory_details_t);
        bad_abi.abi_version = 0x12345678;
        TEST_ASSERT(jc_get_memory_details(&bad_abi) == JC_ERROR_ABI_MISMATCH, "Bad details abi_version must return ABI_MISMATCH");

        jc_memory_details_t details{};
        details.struct_size = sizeof(jc_memory_details_t);
        details.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_get_memory_details(&details) == JC_OK, "jc_get_memory_details must succeed");
        TEST_ASSERT((details.validity_flags & JC_MEM_DETAIL_VALID_PHYS) != 0, "Physical memory validity flag must be set");
        TEST_ASSERT(details.physical_total_bytes > 0, "Total physical bytes must be > 0");
        TEST_ASSERT(details.physical_available_bytes > 0, "Available physical bytes must be > 0");
        TEST_ASSERT(details.memory_load_percent <= 100, "Memory load percent must be <= 100");
        std::cout << "  - Detailed RAM: load=" << details.memory_load_percent
                  << "%, avail=" << (details.physical_available_bytes / (1024 * 1024)) << " MiB" << std::endl;
    }

    // 8. Extended memory operations API (per-op reports, exclusions, standby flags)
    {
        const char* exclusions[] = { "System", "svchost.exe", "explorer.exe" };

        // Invalid exclusion pointer with non-zero count
        jc_memory_clean_ex_params_t bad_excl{};
        bad_excl.struct_size = sizeof(bad_excl);
        bad_excl.abi_version = JC_CURRENT_ABI_VERSION;
        bad_excl.operations_mask = JC_MEM_OP_WORKING_SETS;
        bad_excl.exclusion_count = 2;
        bad_excl.excluded_process_names = nullptr;
        jc_memory_clean_ex_result_t res{};
        res.struct_size = sizeof(res);
        res.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_execute_memory_operations(&bad_excl, &res) == JC_ERROR_INVALID_ARGUMENT,
                    "Non-zero exclusion_count with null pointer must fail");

        // Working set trim with exclusions (standard-user fallback succeeds on own processes)
        jc_memory_clean_ex_params_t params{};
        params.struct_size = sizeof(params);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;
        params.exclusion_count = 3;
        params.excluded_process_names = exclusions;
        params.trim_own_working_set = 0;

        jc_status_t st = jc_execute_memory_operations(&params, &res);
        TEST_ASSERT(st == JC_OK || st == JC_ERROR_PARTIAL_SUCCESS, "Extended working-set trim should succeed");
        TEST_ASSERT(res.op_report_count == 1, "Exactly one operation report expected");
        TEST_ASSERT(res.op_reports[0].operation_flag == JC_MEM_OP_WORKING_SETS, "Report flag must match WORKING_SETS");
        TEST_ASSERT(res.op_reports[0].op_status == JC_MEM_OP_STATUS_SUCCESS, "Working sets op should succeed");
        TEST_ASSERT(res.op_reports[0].items_processed > 0, "At least one background process trimmed");
        TEST_ASSERT(std::string(res.op_reports[0].message).find("foreground/system protected") != std::string::npos,
                    "Foreground/system process protection reported");
        TEST_ASSERT(res.before_details.physical_total_bytes > 0, "Before details must be captured");
        TEST_ASSERT(res.after_details.physical_total_bytes > 0, "After details must be captured");

        // Full WinMemoryCleaner sequence order check
        jc_memory_clean_ex_params_t order_params{};
        order_params.struct_size = sizeof(order_params);
        order_params.abi_version = JC_CURRENT_ABI_VERSION;
        order_params.operations_mask =
            JC_MEM_OP_WORKING_SETS | JC_MEM_OP_SYSTEM_CACHE | JC_MEM_OP_MODIFIED_LIST | JC_MEM_OP_STANDBY_LIST;
        jc_memory_clean_ex_result_t order_res{};
        order_res.struct_size = sizeof(order_res);
        order_res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t order_st = jc_execute_memory_operations(&order_params, &order_res);
        TEST_ASSERT(
            order_st == JC_OK || order_st == JC_ERROR_PARTIAL_SUCCESS || order_st == JC_ERROR_PERMISSION_DENIED,
            "Ordered WinMemoryCleaner pass must return OK, PARTIAL_SUCCESS, or PERMISSION_DENIED"
        );
        TEST_ASSERT(order_res.op_report_count == 4, "Four operations expected in ordered sequence");
        TEST_ASSERT(order_res.op_reports[0].operation_flag == JC_MEM_OP_WORKING_SETS, "Working sets must execute first");
        TEST_ASSERT(order_res.op_reports[1].operation_flag == JC_MEM_OP_SYSTEM_CACHE, "System cache must execute second");
        TEST_ASSERT(order_res.op_reports[2].operation_flag == JC_MEM_OP_MODIFIED_LIST, "Modified list must execute third");
        TEST_ASSERT(order_res.op_reports[3].operation_flag == JC_MEM_OP_STANDBY_LIST, "Standby list must execute fourth");

        // Both standby flags requested together -> two independent reports
        jc_memory_clean_ex_params_t standby_params{};
        standby_params.struct_size = sizeof(standby_params);
        standby_params.abi_version = JC_CURRENT_ABI_VERSION;
        standby_params.operations_mask = JC_MEM_OP_STANDBY_LIST | JC_MEM_OP_STANDBY_LOW_PRIORITY;
        jc_memory_clean_ex_result_t standby_res{};
        standby_res.struct_size = sizeof(standby_res);
        standby_res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t standby_st = jc_execute_memory_operations(&standby_params, &standby_res);
        TEST_ASSERT(
            standby_st == JC_OK || standby_st == JC_ERROR_PERMISSION_DENIED || standby_st == JC_ERROR_PARTIAL_SUCCESS,
            "Standby operations must return OK, PERMISSION_DENIED, or PARTIAL_SUCCESS"
        );
        TEST_ASSERT(standby_res.op_report_count == 2, "Both standby flags produce separate reports");

        // WinMemoryCleaner parity ops (CombinedList, RegistryCache, ModifiedFileCache) execute cleanly
        jc_memory_clean_ex_params_t parity_params{};
        parity_params.struct_size = sizeof(parity_params);
        parity_params.abi_version = JC_CURRENT_ABI_VERSION;
        parity_params.operations_mask = JC_MEM_OP_COMBINED_LIST | JC_MEM_OP_REGISTRY_CACHE | JC_MEM_OP_MODIFIED_FILE_CACHE;
        jc_memory_clean_ex_result_t parity_res{};
        parity_res.struct_size = sizeof(parity_res);
        parity_res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t parity_st = jc_execute_memory_operations(&parity_params, &parity_res);
        TEST_ASSERT(
            parity_st == JC_OK || parity_st == JC_ERROR_PARTIAL_SUCCESS || parity_st == JC_ERROR_PERMISSION_DENIED ||
            parity_st == JC_ERROR_UNSUPPORTED || parity_st == JC_ERROR_INTERNAL,
            "WinMemoryCleaner extra areas must return explicit structured status"
        );
        TEST_ASSERT(parity_res.op_report_count == 3, "All 3 WinMemoryCleaner extra ops must report independently");
        TEST_ASSERT(parity_res.operations_attempted == parity_params.operations_mask,
                    "All WinMemoryCleaner parity flags marked attempted");
        std::cout << "  - Extended WinMemoryCleaner parity tests passed (standby reports=" << standby_res.op_report_count << ")" << std::endl;
    }
#elif defined(__linux__)
    // On Linux, sync/modified list is supported unprivileged
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_MODIFIED_LIST;

        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;

        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(status == JC_OK, "sync/modified list should succeed on Linux");
        TEST_ASSERT((res.operations_attempted & JC_MEM_OP_MODIFIED_LIST) != 0, "Operation attempted must include JC_MEM_OP_MODIFIED_LIST");
        TEST_ASSERT(res.before_used_bytes > 0, "Before memory usage must be recorded");
        TEST_ASSERT(res.after_used_bytes > 0, "After memory usage must be recorded");
        std::cout << "  - Linux sync/modified list executed successfully." << std::endl;
    }
    // And working sets should explicitly report unsupported
    {
        jc_memory_clean_params_t params{};
        params.struct_size = sizeof(jc_memory_clean_params_t);
        params.abi_version = JC_CURRENT_ABI_VERSION;
        params.operations_mask = JC_MEM_OP_WORKING_SETS;

        jc_memory_clean_result_t res{};
        res.struct_size = sizeof(jc_memory_clean_result_t);
        res.abi_version = JC_CURRENT_ABI_VERSION;

        jc_status_t status = jc_execute_memory_clean(&params, &res);
        TEST_ASSERT(status == JC_ERROR_UNSUPPORTED, "Working sets must be unsupported on Linux");
        std::cout << "  - Linux working sets explicitly returned JC_ERROR_UNSUPPORTED." << std::endl;
    }
#endif

    std::cout << "[TEST] All Memory Cleaner native tests passed successfully!" << std::endl;
    return 0;
}
