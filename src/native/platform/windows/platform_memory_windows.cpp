#if defined(_WIN32)

#include "platform/platform_memory.h"
#include "platform/windows/win_native_memory.h"
#include <psapi.h>
#include <tlhelp32.h>
#include <algorithm>
#include <cctype>
#include <chrono>
#include <cstring>
#include <cwchar>
#include <string>
#include <unordered_set>
#include <vector>

namespace junkscleaner::platform {

namespace {

std::string normalize_process_name(const std::string& name) {
    std::string out;
    out.reserve(name.size());
    for (unsigned char ch : name) {
        if (!std::isspace(ch)) {
            out.push_back(static_cast<char>(std::tolower(ch)));
        }
    }
    constexpr const char* kExeSuffix = ".exe";
    if (out.size() > 4 && out.compare(out.size() - 4, 4, kExeSuffix) == 0) {
        out.resize(out.size() - 4);
    }
    return out;
}

std::string wide_to_utf8_lower_stem(const WCHAR* wide_str) {
    if (!wide_str || !*wide_str) {
        return {};
    }
    int len = WideCharToMultiByte(CP_UTF8, 0, wide_str, -1, nullptr, 0, nullptr, nullptr);
    if (len <= 1) {
        return {};
    }
    std::string utf8(static_cast<size_t>(len - 1), '\0');
    WideCharToMultiByte(CP_UTF8, 0, wide_str, -1, utf8.data(), len, nullptr, nullptr);
    return normalize_process_name(utf8);
}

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

bool is_mandatory_system_process(const std::string& stem) {
    static const char* const kCritical[] = {
        "idle",
        "system",
        "registry",
        "smss",
        "csrss",
        "wininit",
        "services",
        "lsass",
        "winlogon",
        "memory compression",
        "dwm",
        "fontdrvhost"
    };
    for (const char* name : kCritical) {
        if (stem == name) {
            return true;
        }
    }
    return false;
}

jc_memory_op_status_t classify_nt_failure(win::NTSTATUS_T status) {
    if (status == win::JC_STATUS_PRIVILEGE_NOT_HELD || status == win::JC_STATUS_ACCESS_DENIED) {
        return JC_MEM_OP_STATUS_PERMISSION_DENIED;
    }
    if (status == win::JC_STATUS_NOT_IMPLEMENTED || status == win::JC_STATUS_INVALID_INFO_CLASS) {
        return JC_MEM_OP_STATUS_UNSUPPORTED;
    }
    return JC_MEM_OP_STATUS_FAILED;
}

std::string describe_nt_failure(const char* op_label, win::NTSTATUS_T status) {
    if (status == win::JC_STATUS_PRIVILEGE_NOT_HELD || status == win::JC_STATUS_ACCESS_DENIED) {
        return std::string(op_label) + " requires Administrator (" +
               win::format_ntstatus_hex(status) + ")";
    }
    if (status == win::JC_STATUS_NOT_IMPLEMENTED || status == win::JC_STATUS_INVALID_INFO_CLASS) {
        return std::string(op_label) + " unsupported on this Windows build (" +
               win::format_ntstatus_hex(status) + ")";
    }
    return std::string(op_label) + " failed (NTSTATUS " + win::format_ntstatus_hex(status) + ")";
}

jc_memory_op_report_t run_memory_list_command(
    uint32_t op_flag,
    win::SystemMemoryListCommand command,
    const char* op_label,
    const win::NativeMethods& methods,
    const win::WindowsVersion& os_ver
) {
    jc_memory_op_report_t report{};
    report.operation_flag = op_flag;

    if (!os_ver.is_vista_or_greater() || !methods.nt_set_system_information) {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_message(report.message, std::string(op_label) + " requires Windows Vista or newer");
        return report;
    }

    win::ScopedPrivilege prof_priv(L"SeProfileSingleProcessPrivilege");
    if (!prof_priv.is_enabled()) {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = static_cast<int32_t>(prof_priv.last_error());
        report.is_ntstatus = 0;
        copy_message(report.message, "SeProfileSingleProcessPrivilege required (run elevated)");
        return report;
    }

    INT cmd_val = static_cast<INT>(command);
    win::NTSTATUS_T status = methods.nt_set_system_information(
        win::JC_SYS_MEMORY_LIST_INFORMATION,
        &cmd_val,
        sizeof(cmd_val)
    );

    report.is_ntstatus = 1;
    report.native_status = static_cast<int32_t>(status);

    if (win::nt_success(status)) {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.items_processed = 1;
        copy_message(report.message, std::string(op_label) + " completed (NTSTATUS 0x00000000)");
    } else {
        report.op_status = classify_nt_failure(status);
        copy_message(report.message, describe_nt_failure(op_label, status));
    }
    return report;
}

jc_memory_op_report_t run_system_file_cache_release(
    const win::NativeMethods& methods,
    const win::WindowsVersion& os_ver
) {
    jc_memory_op_report_t report{};
    report.operation_flag = JC_MEM_OP_SYSTEM_CACHE;

    if (os_ver.valid && !os_ver.is_xp_or_greater()) {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_message(report.message, "Release System File Cache requires Windows XP or newer");
        return report;
    }

    win::ScopedPrivilege quota_priv(L"SeIncreaseQuotaPrivilege");
    if (!quota_priv.is_enabled()) {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = static_cast<int32_t>(quota_priv.last_error());
        report.is_ntstatus = 0;
        copy_message(report.message, "SeIncreaseQuotaPrivilege required (run elevated)");
        return report;
    }

    if (methods.nt_set_system_information) {
        win::SystemFileCacheInformation sfci{};
        const LONG_PTR limit = (sizeof(ULONG_PTR) == 8)
                                   ? static_cast<LONG_PTR>(-1)
                                   : static_cast<LONG_PTR>(MAXINT32);
        sfci.MinimumWorkingSet = limit;
        sfci.MaximumWorkingSet = limit;

        win::NTSTATUS_T st = methods.nt_set_system_information(
            win::JC_SYS_FILE_CACHE_INFORMATION,
            &sfci,
            static_cast<ULONG>(sizeof(sfci))
        );
        if (!win::nt_success(st)) {
            report.op_status = classify_nt_failure(st);
            report.native_status = static_cast<int32_t>(st);
            report.is_ntstatus = 1;
            copy_message(report.message, describe_nt_failure("System File Cache info reset", st));
            return report;
        }
    }

    if (SetSystemFileCacheSize(static_cast<SIZE_T>(-1), static_cast<SIZE_T>(-1), 0)) {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.native_status = 0;
        report.items_processed = 1;
        copy_message(report.message, "System file cache released via NtSetSystemInformation(21) & SetSystemFileCacheSize");
        return report;
    }

    DWORD err = GetLastError();
    report.op_status = (err == ERROR_ACCESS_DENIED || err == ERROR_PRIVILEGE_NOT_HELD)
                           ? JC_MEM_OP_STATUS_PERMISSION_DENIED
                           : JC_MEM_OP_STATUS_FAILED;
    report.native_status = static_cast<int32_t>(err);
    report.is_ntstatus = 0;
    copy_message(report.message, "SetSystemFileCacheSize failed (Win32 error " + std::to_string(err) + ")");
    return report;
}

uint32_t count_snapshot_processes() {
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE) {
        return 1;
    }
    PROCESSENTRY32W pe32{};
    pe32.dwSize = sizeof(PROCESSENTRY32W);
    uint32_t count = 0;
    if (Process32FirstW(snap, &pe32)) {
        do {
            count++;
        } while (Process32NextW(snap, &pe32));
    }
    CloseHandle(snap);
    return count > 0 ? count : 1;
}

jc_memory_op_report_t run_working_set_trim(
    const std::unordered_set<std::string>& exclusions,
    const win::NativeMethods& methods,
    const win::WindowsVersion& os_ver
) {
    jc_memory_op_report_t report{};
    report.operation_flag = JC_MEM_OP_WORKING_SETS;

    // Match WinMemoryCleaner parity: when no process exclusions are configured, invoke
    // NtSetSystemInformation(SystemMemoryListInformation=80, MemoryEmptyWorkingSets=2)
    // to trim user + system working sets for maximum physical RAM reclamation.
    if (exclusions.empty() && methods.nt_set_system_information &&
        (!os_ver.valid || os_ver.is_xp_or_greater())) {
        win::ScopedPrivilege prof_priv(L"SeProfileSingleProcessPrivilege");
        if (prof_priv.is_enabled()) {
            INT cmd_val = static_cast<INT>(win::JcMemoryEmptyWorkingSets);
            win::NTSTATUS_T st = methods.nt_set_system_information(
                win::JC_SYS_MEMORY_LIST_INFORMATION,
                &cmd_val,
                sizeof(cmd_val)
            );
            report.is_ntstatus = 1;
            report.native_status = static_cast<int32_t>(st);
            if (win::nt_success(st)) {
                report.op_status = JC_MEM_OP_STATUS_SUCCESS;
                report.items_processed = count_snapshot_processes();
                copy_message(
                    report.message,
                    "Emptied all process & system working sets (MemoryEmptyWorkingSets, NTSTATUS 0x00000000)"
                );
                return report;
            }
            if (st == win::JC_STATUS_PRIVILEGE_NOT_HELD || st == win::JC_STATUS_ACCESS_DENIED) {
                report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
                copy_message(report.message, describe_nt_failure("Empty All Working Sets", st));
                return report;
            }
        }
    }

    // Exclusion-list path (or standard-user fallback): per-process EmptyWorkingSet skipping
    // user exclusions, foreground window, and protected critical OS processes.
    win::ScopedPrivilege debug_priv(L"SeDebugPrivilege");

    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snapshot == INVALID_HANDLE_VALUE) {
        DWORD err = GetLastError();
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = static_cast<int32_t>(err);
        copy_message(report.message, "Process snapshot failed (Win32 error " + std::to_string(err) + ")");
        return report;
    }

    const DWORD current_pid = GetCurrentProcessId();
    DWORD foreground_pid = 0;
    if (HWND fg_hwnd = GetForegroundWindow()) {
        GetWindowThreadProcessId(fg_hwnd, &foreground_pid);
    }

    uint32_t trimmed = 0;
    uint32_t failed = 0;
    uint32_t protected_skipped = 0;
    DWORD last_denied = 0;

    PROCESSENTRY32W pe32{};
    pe32.dwSize = sizeof(PROCESSENTRY32W);

    if (Process32FirstW(snapshot, &pe32)) {
        do {
            DWORD pid = pe32.th32ProcessID;
            if (pid <= 4 || pid == current_pid) {
                protected_skipped++;
                continue;
            }
            if (foreground_pid != 0 && pid == foreground_pid) {
                protected_skipped++;
                continue;
            }

            std::string stem = wide_to_utf8_lower_stem(pe32.szExeFile);
            if (is_mandatory_system_process(stem) || exclusions.count(stem) > 0) {
                protected_skipped++;
                continue;
            }

            HANDLE hProc = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                FALSE,
                pid
            );
            if (!hProc) {
                DWORD err = GetLastError();
                if (err == ERROR_ACCESS_DENIED) {
                    last_denied = err;
                }
                failed++;
                continue;
            }

            if (K32EmptyWorkingSet(hProc)) {
                trimmed++;
            } else {
                DWORD err = GetLastError();
                if (err == ERROR_ACCESS_DENIED) {
                    last_denied = err;
                }
                failed++;
            }
            CloseHandle(hProc);
        } while (Process32NextW(snapshot, &pe32));
    }

    CloseHandle(snapshot);

    report.items_processed = trimmed;
    report.items_failed = failed;

    if (trimmed > 0) {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.native_status = 0;
        std::string msg = "Trimmed " + std::to_string(trimmed) + " background process working set(s)";
        msg += " (" + std::to_string(protected_skipped) + " foreground/system protected";
        if (failed > 0) {
            msg += ", " + std::to_string(failed) + " inaccessible";
        }
        msg += ")";
        copy_message(report.message, msg);
    } else if (failed > 0 && last_denied == ERROR_ACCESS_DENIED) {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = static_cast<int32_t>(ERROR_ACCESS_DENIED);
        copy_message(report.message, "Access denied trimming protected processes (run elevated)");
    } else {
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = static_cast<int32_t>(GetLastError());
        copy_message(report.message, "No eligible background process working sets found");
    }

    return report;
}

jc_memory_op_report_t run_combined_page_list(
    const win::NativeMethods& methods,
    const win::WindowsVersion& os_ver
) {
    jc_memory_op_report_t report{};
    report.operation_flag = JC_MEM_OP_COMBINED_LIST;

    if ((os_ver.valid && !os_ver.is_win8_or_greater()) || !methods.nt_set_system_information) {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_message(report.message, "Combine Page List requires Windows 8 or newer");
        return report;
    }

    win::ScopedPrivilege prof_priv(L"SeProfileSingleProcessPrivilege");
    if (!prof_priv.is_enabled()) {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = static_cast<int32_t>(prof_priv.last_error());
        report.is_ntstatus = 0;
        copy_message(report.message, "SeProfileSingleProcessPrivilege required (run elevated)");
        return report;
    }

    win::MemoryCombineInformationEx combine_info{};
    win::NTSTATUS_T status = methods.nt_set_system_information(
        win::JC_SYS_COMBINE_PHYSICAL_MEMORY_INFORMATION,
        &combine_info,
        static_cast<ULONG>(sizeof(combine_info))
    );

    report.is_ntstatus = 1;
    report.native_status = static_cast<int32_t>(status);

    if (win::nt_success(status)) {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        uint64_t combined = static_cast<uint64_t>(combine_info.PagesCombined);
        report.items_processed = static_cast<uint32_t>(std::min<uint64_t>(combined, UINT32_MAX));
        copy_message(
            report.message,
            "Combined Page List completed (" + std::to_string(combined) + " pages combined)"
        );
    } else {
        report.op_status = classify_nt_failure(status);
        copy_message(report.message, describe_nt_failure("Combine Page List", status));
    }
    return report;
}

jc_memory_op_report_t run_registry_cache_flush(
    const win::NativeMethods& methods,
    const win::WindowsVersion& os_ver
) {
    jc_memory_op_report_t report{};
    report.operation_flag = JC_MEM_OP_REGISTRY_CACHE;

    if ((os_ver.valid && !os_ver.is_win81_or_greater()) || !methods.nt_set_system_information) {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_message(report.message, "Flush Registry Cache requires Windows 8.1 or newer");
        return report;
    }

    win::NTSTATUS_T status = methods.nt_set_system_information(
        win::JC_SYS_REGISTRY_RECONCILIATION_INFORMATION,
        nullptr,
        0
    );

    report.is_ntstatus = 1;
    report.native_status = static_cast<int32_t>(status);

    if (win::nt_success(status)) {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.items_processed = 1;
        copy_message(report.message, "Registry cache flushed (NTSTATUS 0x00000000)");
    } else {
        report.op_status = classify_nt_failure(status);
        copy_message(report.message, describe_nt_failure("Flush Registry Cache", status));
    }
    return report;
}

jc_memory_op_report_t run_modified_file_cache_flush(const win::WindowsVersion& os_ver) {
    jc_memory_op_report_t report{};
    report.operation_flag = JC_MEM_OP_MODIFIED_FILE_CACHE;

    if (os_ver.valid && !os_ver.is_xp_or_greater()) {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_message(report.message, "Modified File Cache flush requires Windows XP or newer");
        return report;
    }

    DWORD len = GetLogicalDriveStringsW(0, nullptr);
    if (len == 0) {
        DWORD err = GetLastError();
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = static_cast<int32_t>(err);
        copy_message(report.message, "Failed to enumerate drives (Win32 error " + std::to_string(err) + ")");
        return report;
    }

    std::vector<WCHAR> buf(static_cast<size_t>(len) + 2, L'\0');
    if (GetLogicalDriveStringsW(len + 1, buf.data()) == 0) {
        DWORD err = GetLastError();
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = static_cast<int32_t>(err);
        copy_message(report.message, "Failed to read drive strings (Win32 error " + std::to_string(err) + ")");
        return report;
    }

    uint32_t flushed = 0;
    uint32_t failed = 0;
    DWORD last_err = 0;

    for (const WCHAR* drive = buf.data(); *drive; drive += std::wcslen(drive) + 1) {
        if (GetDriveTypeW(drive) != DRIVE_FIXED) {
            continue;
        }
        std::wstring volume = L"\\\\.\\";
        volume.push_back(drive[0]);
        volume.push_back(L':');

        HANDLE hVol = CreateFileW(
            volume.c_str(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            nullptr,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_NO_BUFFERING,
            nullptr
        );
        if (hVol == INVALID_HANDLE_VALUE) {
            last_err = GetLastError();
            failed++;
            continue;
        }

        DWORD bytes_returned = 0;
        if (!os_ver.valid || os_ver.is_win7_or_greater()) {
            BYTE dummy = 0;
            DeviceIoControl(
                hVol,
                win::JC_FSCTL_RESET_WRITE_ORDER,
                &dummy,
                sizeof(dummy),
                nullptr,
                0,
                &bytes_returned,
                nullptr
            );
            if (!os_ver.valid || os_ver.is_win8_or_greater()) {
                DeviceIoControl(
                    hVol,
                    win::JC_FSCTL_DISCARD_VOLUME_CACHE,
                    nullptr,
                    0,
                    nullptr,
                    0,
                    &bytes_returned,
                    nullptr
                );
            }
        }

        if (FlushFileBuffers(hVol)) {
            flushed++;
        } else {
            last_err = GetLastError();
            failed++;
        }
        CloseHandle(hVol);
    }

    report.items_processed = flushed;
    report.items_failed = failed;

    if (flushed > 0) {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.native_status = 0;
        std::string msg = "Flushed file cache on " + std::to_string(flushed) + " fixed volume(s)";
        if (failed > 0) {
            msg += " (" + std::to_string(failed) + " skipped)";
        }
        copy_message(report.message, msg);
    } else if (last_err == ERROR_ACCESS_DENIED || last_err == ERROR_PRIVILEGE_NOT_HELD) {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = static_cast<int32_t>(last_err);
        copy_message(report.message, "Volume cache flush requires Administrator (Win32 error 5)");
    } else {
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = static_cast<int32_t>(last_err);
        copy_message(report.message, "Volume cache flush failed (Win32 error " + std::to_string(last_err) + ")");
    }
    return report;
}

template <typename Fn>
void execute_and_record(
    jc_memory_clean_ex_result_t* out_result,
    uint32_t op_flag,
    Fn&& fn
) {
    if (!out_result || out_result->op_report_count >= JC_MAX_MEMORY_OP_REPORTS) {
        return;
    }

    out_result->operations_attempted |= op_flag;

    jc_memory_details_t before_op{};
    before_op.struct_size = sizeof(before_op);
    before_op.abi_version = JC_CURRENT_ABI_VERSION;
    capture_memory_details(&before_op);

    auto start = std::chrono::steady_clock::now();
    jc_memory_op_report_t report = fn();
    auto end = std::chrono::steady_clock::now();

    jc_memory_details_t after_op{};
    after_op.struct_size = sizeof(after_op);
    after_op.abi_version = JC_CURRENT_ABI_VERSION;
    capture_memory_details(&after_op);

    report.operation_flag = op_flag;
    report.duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(end - start).count()
    );
    report.available_before_bytes = before_op.physical_available_bytes;
    report.available_after_bytes = after_op.physical_available_bytes;

    if (after_op.physical_available_bytes >= before_op.physical_available_bytes) {
        uint64_t diff = after_op.physical_available_bytes - before_op.physical_available_bytes;
        report.available_delta_bytes = static_cast<int64_t>(std::min<uint64_t>(diff, INT64_MAX));
    } else {
        uint64_t diff = before_op.physical_available_bytes - after_op.physical_available_bytes;
        report.available_delta_bytes = -static_cast<int64_t>(std::min<uint64_t>(diff, INT64_MAX));
    }

    if (report.op_status == JC_MEM_OP_STATUS_SUCCESS) {
        out_result->operations_succeeded |= op_flag;
    } else if (report.op_status == JC_MEM_OP_STATUS_UNSUPPORTED) {
        out_result->operations_unsupported |= op_flag;
    } else {
        out_result->operations_failed |= op_flag;
    }

    out_result->op_reports[out_result->op_report_count++] = report;
}

} // namespace

bool is_process_elevated() {
    HANDLE token = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) {
        return false;
    }

    TOKEN_ELEVATION elevation{};
    DWORD size = sizeof(elevation);
    BOOL res = GetTokenInformation(token, TokenElevation, &elevation, sizeof(elevation), &size);
    CloseHandle(token);

    return res && (elevation.TokenIsElevated != 0);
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

    uint64_t validity = JC_MEM_DETAIL_VALID_NONE;

    MEMORYSTATUSEX mem_status{};
    mem_status.dwLength = sizeof(mem_status);
    if (GlobalMemoryStatusEx(&mem_status)) {
        out_details->memory_load_percent = static_cast<uint32_t>(mem_status.dwMemoryLoad);
        out_details->physical_total_bytes = mem_status.ullTotalPhys;
        out_details->physical_available_bytes = mem_status.ullAvailPhys;
        out_details->pagefile_total_bytes = mem_status.ullTotalPageFile;
        out_details->pagefile_available_bytes = mem_status.ullAvailPageFile;
        validity |= JC_MEM_DETAIL_VALID_PHYS | JC_MEM_DETAIL_VALID_PAGEFILE;
    }

    PERFORMANCE_INFORMATION perf_info{};
    perf_info.cb = sizeof(perf_info);
    uint64_t page_size = 4096ULL;
    if (GetPerformanceInfo(&perf_info, sizeof(perf_info))) {
        page_size = static_cast<uint64_t>(perf_info.PageSize);
        out_details->page_size_bytes = static_cast<uint32_t>(page_size);
        out_details->commit_total_bytes = static_cast<uint64_t>(perf_info.CommitTotal) * page_size;
        out_details->commit_limit_bytes = static_cast<uint64_t>(perf_info.CommitLimit) * page_size;
        out_details->system_cache_bytes = static_cast<uint64_t>(perf_info.SystemCache) * page_size;
        validity |= JC_MEM_DETAIL_VALID_COMMIT | JC_MEM_DETAIL_VALID_SYSTEM_CACHE;
    }

    win::NativeMethods methods = win::NativeMethods::load();
    if (methods.nt_query_system_information) {
        win::SystemMemoryListInformation mem_list{};
        ULONG return_len = 0;
        win::NTSTATUS_T status = methods.nt_query_system_information(
            static_cast<ULONG>(win::JC_SYS_MEMORY_LIST_INFORMATION),
            &mem_list,
            sizeof(mem_list),
            &return_len
        );
        if (win::nt_success(status)) {
            uint64_t standby_pages = 0;
            for (size_t i = 0; i < 8; ++i) {
                standby_pages += static_cast<uint64_t>(mem_list.PageCountByPriority[i]);
            }
            out_details->zeroed_bytes = static_cast<uint64_t>(mem_list.ZeroPageCount) * page_size;
            out_details->free_bytes = static_cast<uint64_t>(mem_list.FreePageCount) * page_size;
            out_details->modified_bytes = static_cast<uint64_t>(mem_list.ModifiedPageCount) * page_size;
            out_details->standby_bytes = standby_pages * page_size;
            validity |= JC_MEM_DETAIL_VALID_MEMORY_LISTS;
        }
    }

    out_details->validity_flags = validity;
    return (validity & JC_MEM_DETAIL_VALID_PHYS) != 0;
}

jc_status_t execute_platform_memory_operations(
    uint32_t operations_mask,
    const std::vector<std::string>& excluded_processes,
    bool trim_own_working_set,
    jc_memory_clean_ex_result_t* out_result
) {
    if (!out_result || operations_mask == JC_MEM_OP_NONE) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    std::unordered_set<std::string> exclusion_set;
    for (const auto& name : excluded_processes) {
        std::string norm = normalize_process_name(name);
        if (!norm.empty()) {
            exclusion_set.insert(std::move(norm));
        }
    }

    win::NativeMethods methods = win::NativeMethods::load();
    win::WindowsVersion os_ver = win::detect_windows_version(methods);

    out_result->before_details.struct_size = sizeof(jc_memory_details_t);
    out_result->before_details.abi_version = JC_CURRENT_ABI_VERSION;
    capture_memory_details(&out_result->before_details);

    auto total_start = std::chrono::steady_clock::now();

    // WinMemoryCleaner execution sequence:
    // 1. Working Sets FIRST (empties pages to Modified/Standby before cache/standby flush)
    if (operations_mask & JC_MEM_OP_WORKING_SETS) {
        execute_and_record(out_result, JC_MEM_OP_WORKING_SETS, [&]() {
            return run_working_set_trim(exclusion_set, methods, os_ver);
        });
    }

    // 2. System File Cache
    if (operations_mask & JC_MEM_OP_SYSTEM_CACHE) {
        execute_and_record(out_result, JC_MEM_OP_SYSTEM_CACHE, [&]() {
            return run_system_file_cache_release(methods, os_ver);
        });
    }

    // 3. Flush Modified Page List (flushes dirty pages freed in step 1 & 2 into Standby)
    if (operations_mask & JC_MEM_OP_MODIFIED_LIST) {
        execute_and_record(out_result, JC_MEM_OP_MODIFIED_LIST, [&]() {
            return run_memory_list_command(
                JC_MEM_OP_MODIFIED_LIST,
                win::JcMemoryFlushModifiedList,
                "Flush Modified Page List",
                methods,
                os_ver
            );
        });
    }

    // 4. Purge Standby List & optional Low-Priority Standby List
    if (operations_mask & JC_MEM_OP_STANDBY_LIST) {
        execute_and_record(out_result, JC_MEM_OP_STANDBY_LIST, [&]() {
            return run_memory_list_command(
                JC_MEM_OP_STANDBY_LIST,
                win::JcMemoryPurgeStandbyList,
                "Purge Standby List",
                methods,
                os_ver
            );
        });
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LOW_PRIORITY) {
        execute_and_record(out_result, JC_MEM_OP_STANDBY_LOW_PRIORITY, [&]() {
            return run_memory_list_command(
                JC_MEM_OP_STANDBY_LOW_PRIORITY,
                win::JcMemoryPurgeLowPriorityStandbyList,
                "Purge Low-Priority Standby List",
                methods,
                os_ver
            );
        });
    }

    // 5. Combine Page List (physical page deduplication on Windows 8+)
    if (operations_mask & JC_MEM_OP_COMBINED_LIST) {
        execute_and_record(out_result, JC_MEM_OP_COMBINED_LIST, [&]() {
            return run_combined_page_list(methods, os_ver);
        });
    }

    // 6. Flush Registry Cache (Windows 8.1+)
    if (operations_mask & JC_MEM_OP_REGISTRY_CACHE) {
        execute_and_record(out_result, JC_MEM_OP_REGISTRY_CACHE, [&]() {
            return run_registry_cache_flush(methods, os_ver);
        });
    }

    // 7. Flush Modified File Cache across fixed volumes
    if (operations_mask & JC_MEM_OP_MODIFIED_FILE_CACHE) {
        execute_and_record(out_result, JC_MEM_OP_MODIFIED_FILE_CACHE, [&]() {
            return run_modified_file_cache_flush(os_ver);
        });
    }

    if (trim_own_working_set) {
        K32EmptyWorkingSet(GetCurrentProcess());
    }

    auto total_end = std::chrono::steady_clock::now();
    out_result->total_duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(total_end - total_start).count()
    );

    out_result->after_details.struct_size = sizeof(jc_memory_details_t);
    out_result->after_details.abi_version = JC_CURRENT_ABI_VERSION;
    capture_memory_details(&out_result->after_details);

    if (out_result->operations_attempted == 0) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    if (out_result->operations_succeeded == out_result->operations_attempted) {
        return JC_OK;
    }

    if (out_result->operations_succeeded != 0) {
        return JC_ERROR_PARTIAL_SUCCESS;
    }

    if (out_result->operations_unsupported == out_result->operations_attempted) {
        return JC_ERROR_UNSUPPORTED;
    }

    bool all_perm_denied = (out_result->op_report_count > 0);
    for (uint32_t i = 0; i < out_result->op_report_count; ++i) {
        if (out_result->op_reports[i].op_status != JC_MEM_OP_STATUS_PERMISSION_DENIED) {
            all_perm_denied = false;
            break;
        }
    }

    if (all_perm_denied || !is_process_elevated()) {
        return JC_ERROR_PERMISSION_DENIED;
    }

    return JC_ERROR_INTERNAL;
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

    jc_status_t status = execute_platform_memory_operations(
        operations_mask,
        {},
        false,
        &ex
    );

    detail.operations_attempted = ex.operations_attempted;
    detail.operations_succeeded = ex.operations_succeeded;
    detail.operations_failed = ex.operations_failed | ex.operations_unsupported;
    detail.operations_unsupported = ex.operations_unsupported;

    for (uint32_t i = 0; i < ex.op_report_count; ++i) {
        if (ex.op_reports[i].operation_flag == JC_MEM_OP_WORKING_SETS) {
            detail.processes_trimmed = ex.op_reports[i].items_processed;
            detail.processes_failed = ex.op_reports[i].items_failed;
        }
    }

    return status;
}

} // namespace junkscleaner::platform

#endif // _WIN32
