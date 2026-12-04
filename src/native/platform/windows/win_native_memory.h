#ifndef JUNKS_CLEANER_WIN_NATIVE_MEMORY_H
#define JUNKS_CLEANER_WIN_NATIVE_MEMORY_H

#if defined(_WIN32)

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <cstdint>
#include <cstdio>
#include <string>

namespace junkscleaner::platform::win {

using NTSTATUS_T = LONG;

inline bool nt_success(NTSTATUS_T status) {
    return status >= 0;
}

constexpr NTSTATUS_T JC_STATUS_SUCCESS             = static_cast<NTSTATUS_T>(0x00000000L);
constexpr NTSTATUS_T JC_STATUS_NOT_IMPLEMENTED     = static_cast<NTSTATUS_T>(0xC0000002L);
constexpr NTSTATUS_T JC_STATUS_INVALID_INFO_CLASS  = static_cast<NTSTATUS_T>(0xC0000003L);
constexpr NTSTATUS_T JC_STATUS_ACCESS_DENIED       = static_cast<NTSTATUS_T>(0xC0000022L);
constexpr NTSTATUS_T JC_STATUS_PRIVILEGE_NOT_HELD  = static_cast<NTSTATUS_T>(0xC0000061L);

using NtSetSystemInformationFn = NTSTATUS_T(NTAPI*)(
    INT SystemInformationClass,
    PVOID SystemInformation,
    ULONG SystemInformationLength
);

using NtQuerySystemInformationFn = NTSTATUS_T(NTAPI*)(
    ULONG SystemInformationClass,
    PVOID SystemInformation,
    ULONG SystemInformationLength,
    PULONG ReturnLength
);

using RtlGetVersionFn = NTSTATUS_T(NTAPI*)(PRTL_OSVERSIONINFOW VersionInformation);

// Windows NT SystemInformationClass constants matching WinMemoryCleaner
constexpr INT JC_SYS_FILE_CACHE_INFORMATION                 = 21;  // 0x15
constexpr INT JC_SYS_MEMORY_LIST_INFORMATION                = 80;  // 0x50
constexpr INT JC_SYS_COMBINE_PHYSICAL_MEMORY_INFORMATION    = 130; // 0x82
constexpr INT JC_SYS_REGISTRY_RECONCILIATION_INFORMATION    = 155; // 0x9B

// Windows fixed-volume IOCTL/FSCTL constants for Modified File Cache
constexpr DWORD JC_FSCTL_DISCARD_VOLUME_CACHE = 589828U; // 0x00090054
constexpr DWORD JC_FSCTL_RESET_WRITE_ORDER    = 589832U; // 0x000900F8

enum SystemMemoryListCommand : INT {
    JcMemoryEmptyWorkingSets            = 2,
    JcMemoryFlushModifiedList           = 3,
    JcMemoryPurgeStandbyList            = 4,
    JcMemoryPurgeLowPriorityStandbyList = 5
};

#pragma pack(push, 1)
struct SystemFileCacheInformation {
    ULONG_PTR CurrentSize;
    ULONG_PTR PeakSize;
    ULONG_PTR PageFaultCount;
    LONG_PTR  MinimumWorkingSet;
    LONG_PTR  MaximumWorkingSet;
    ULONG_PTR CurrentSizeIncludingTransitionInPages;
    ULONG_PTR PeakSizeIncludingTransitionInPages;
    ULONG_PTR TransitionRePurposeCount;
    ULONG_PTR Flags;
};

struct MemoryCombineInformationEx {
    HANDLE    Handle;
    ULONG_PTR PagesCombined;
    INT64     Flags;
};
#pragma pack(pop)

struct SystemMemoryListInformation {
    SIZE_T ZeroPageCount;
    SIZE_T FreePageCount;
    SIZE_T ModifiedPageCount;
    SIZE_T ModifiedNoWritePageCount;
    SIZE_T BadPageCount;
    SIZE_T PageCountByPriority[8];
    SIZE_T RepurposedPagesByPriority[8];
    SIZE_T ModifiedPageCountPageFile;
};

struct NativeMethods {
    NtSetSystemInformationFn   nt_set_system_information{nullptr};
    NtQuerySystemInformationFn nt_query_system_information{nullptr};
    RtlGetVersionFn            rtl_get_version{nullptr};

    static NativeMethods load() {
        NativeMethods methods;
        HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
        if (!ntdll) {
            return methods;
        }
#if defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wcast-function-type"
#endif
        methods.nt_set_system_information = reinterpret_cast<NtSetSystemInformationFn>(
            GetProcAddress(ntdll, "NtSetSystemInformation")
        );
        methods.nt_query_system_information = reinterpret_cast<NtQuerySystemInformationFn>(
            GetProcAddress(ntdll, "NtQuerySystemInformation")
        );
        methods.rtl_get_version = reinterpret_cast<RtlGetVersionFn>(
            GetProcAddress(ntdll, "RtlGetVersion")
        );
#if defined(__GNUC__)
#pragma GCC diagnostic pop
#endif
        return methods;
    }
};

struct WindowsVersion {
    DWORD major{0};
    DWORD minor{0};
    DWORD build{0};
    bool valid{false};

    bool is_xp_or_greater() const {
        return valid && (major > 5 || (major == 5 && minor >= 1));
    }

    bool is_vista_or_greater() const {
        return valid && (major >= 6);
    }

    bool is_win7_or_greater() const {
        return valid && (major > 6 || (major == 6 && minor >= 1));
    }

    bool is_win8_or_greater() const {
        return valid && (major > 6 || (major == 6 && minor >= 2));
    }

    bool is_win81_or_greater() const {
        return valid && (major > 6 || (major == 6 && minor >= 3));
    }
};

inline WindowsVersion detect_windows_version(const NativeMethods& methods) {
    WindowsVersion ver;
    if (!methods.rtl_get_version) {
        return ver;
    }
    RTL_OSVERSIONINFOW rovi{};
    rovi.dwOSVersionInfoSize = sizeof(rovi);
    if (nt_success(methods.rtl_get_version(&rovi))) {
        ver.major = rovi.dwMajorVersion;
        ver.minor = rovi.dwMinorVersion;
        ver.build = rovi.dwBuildNumber;
        ver.valid = true;
    }
    return ver;
}

/**
 * Enables a single requested token privilege for the lifetime of this scope
 * and restores the previous privilege state on destruction.
 */
class ScopedPrivilege {
public:
    explicit ScopedPrivilege(LPCWSTR privilege_name) {
        if (!OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &token_)) {
            error_ = GetLastError();
            return;
        }

        LUID luid{};
        if (!LookupPrivilegeValueW(nullptr, privilege_name, &luid)) {
            error_ = GetLastError();
            CloseHandle(token_);
            token_ = nullptr;
            return;
        }

        TOKEN_PRIVILEGES new_tp{};
        new_tp.PrivilegeCount = 1;
        new_tp.Privileges[0].Luid = luid;
        new_tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;

        DWORD prev_len = 0;
        BOOL ok = AdjustTokenPrivileges(
            token_,
            FALSE,
            &new_tp,
            sizeof(prev_tp_),
            &prev_tp_,
            &prev_len
        );
        error_ = GetLastError();

        if (ok && error_ != ERROR_NOT_ALL_ASSIGNED) {
            enabled_ = true;
            prev_len_ = prev_len;
        } else {
            if (error_ == ERROR_SUCCESS) {
                error_ = ERROR_NOT_ALL_ASSIGNED;
            }
            CloseHandle(token_);
            token_ = nullptr;
        }
    }

    ~ScopedPrivilege() {
        if (token_) {
            if (enabled_ && prev_len_ > 0 && prev_len_ <= sizeof(prev_tp_)) {
                AdjustTokenPrivileges(token_, FALSE, &prev_tp_, prev_len_, nullptr, nullptr);
            }
            CloseHandle(token_);
            token_ = nullptr;
        }
    }

    ScopedPrivilege(const ScopedPrivilege&) = delete;
    ScopedPrivilege& operator=(const ScopedPrivilege&) = delete;

    bool is_enabled() const { return enabled_; }
    DWORD last_error() const { return error_; }

private:
    HANDLE token_{nullptr};
    TOKEN_PRIVILEGES prev_tp_{};
    DWORD prev_len_{0};
    DWORD error_{ERROR_SUCCESS};
    bool enabled_{false};
};

inline std::string format_ntstatus_hex(NTSTATUS_T status) {
    char buf[32]{};
    std::snprintf(buf, sizeof(buf), "0x%08X", static_cast<unsigned int>(static_cast<uint32_t>(status)));
    return std::string(buf);
}

} // namespace junkscleaner::platform::win

#endif // _WIN32

#endif // JUNKS_CLEANER_WIN_NATIVE_MEMORY_H
