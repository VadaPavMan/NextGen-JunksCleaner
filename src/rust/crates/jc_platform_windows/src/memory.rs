//! Windows physical/commit/cache memory telemetry & 7-area WinMemoryCleaner engine.
//!
//! Safety & policy alignment (`ADR-0005` / `docs/SECURITY.md`):
//! - Uses the explicitly owner-approved NT memory-list, system file-cache, page-combining, and
//!   registry-reconciliation classes matching WinMemoryCleaner parity (`21`, `80`, `130`, `155`).
//! - Token privileges (`SeProfileSingleProcessPrivilege`, `SeIncreaseQuotaPrivilege`,
//!   `SeDebugPrivilege`) are enabled strictly for the scope of an operation and restored on drop.
//! - Per-process working-set trimming protects critical OS processes, current process, foreground
//!   window owner, and normalized user exclusions.

use core::ffi::{c_int, c_void};
use core::mem::{size_of, transmute};
use core::ptr;
use jc_abi::copy_cstr;
use jc_abi::types::*;
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_NOT_ALL_ASSIGNED, ERROR_PRIVILEGE_NOT_HELD,
    ERROR_SUCCESS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LUID, SetLastError,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION, TOKEN_PRIVILEGES, TOKEN_QUERY, TokenElevation,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_NO_BUFFERING, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, FlushFileBuffers, GetDriveTypeW,
    GetLogicalDriveStringsW, GetVolumeNameForVolumeMountPointW, OPEN_EXISTING,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::SetSystemFileCacheSize;
use windows::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetPerformanceInfo, PERFORMANCE_INFORMATION,
};
use windows::Win32::System::SystemInformation::{
    GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{PCSTR, PCWSTR};

const DRIVE_FIXED: u32 = 3;

const JC_STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002_u32 as i32;
const JC_STATUS_INVALID_INFO_CLASS: i32 = 0xC000_0003_u32 as i32;
const JC_STATUS_ACCESS_DENIED: i32 = 0xC000_0022_u32 as i32;
const JC_STATUS_PRIVILEGE_NOT_HELD: i32 = 0xC000_0061_u32 as i32;

const JC_SYS_FILE_CACHE_INFORMATION: c_int = 21;
const JC_SYS_MEMORY_LIST_INFORMATION: c_int = 80;
const JC_SYS_FILE_CACHE_INFORMATION_EX: c_int = 81;
const JC_SYS_COMBINE_PHYSICAL_MEMORY_INFORMATION: c_int = 130;
const JC_SYS_REGISTRY_RECONCILIATION_INFORMATION: c_int = 155;

const JC_FSCTL_DISCARD_VOLUME_CACHE: u32 = 589_828;
const JC_FSCTL_RESET_WRITE_ORDER: u32 = 589_832;

const MEMORY_EMPTY_WORKING_SETS: c_int = 2;
const MEMORY_FLUSH_MODIFIED_LIST: c_int = 3;
const MEMORY_PURGE_STANDBY_LIST: c_int = 4;
const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: c_int = 5;

const CRITICAL_SYSTEM_PROCESSES: &[&str] = &[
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
    "fontdrvhost",
];

type NtSetSystemInformationFn = unsafe extern "system" fn(
    system_information_class: c_int,
    system_information: *mut c_void,
    system_information_length: u32,
) -> i32;

type NtQuerySystemInformationFn = unsafe extern "system" fn(
    system_information_class: u32,
    system_information: *mut c_void,
    system_information_length: u32,
    return_length: *mut u32,
) -> i32;

type RtlGetVersionFn = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

#[repr(C, packed(1))]
#[derive(Default)]
struct SystemFileCacheInformation {
    current_size: usize,
    peak_size: usize,
    page_fault_count: usize,
    minimum_working_set: isize,
    maximum_working_set: isize,
    current_size_including_transition_in_pages: usize,
    peak_size_including_transition_in_pages: usize,
    transition_repurpose_count: usize,
    flags: usize,
}

#[repr(C, packed(1))]
#[derive(Default)]
struct MemoryCombineInformationEx {
    handle: usize,
    pages_combined: usize,
    flags: i64,
}

#[repr(C)]
#[derive(Default)]
struct SystemMemoryListInformation {
    zero_page_count: usize,
    free_page_count: usize,
    modified_page_count: usize,
    modified_no_write_page_count: usize,
    bad_page_count: usize,
    page_count_by_priority: [usize; 8],
    repurposed_pages_by_priority: [usize; 8],
    modified_page_count_page_file: usize,
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn from_raw(h: HANDLE) -> Option<Self> {
        if h.is_invalid() || h.0.is_null() {
            None
        } else {
            Some(Self(h))
        }
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: Handle was returned as an owned Win32 handle by caller constructor.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct NtMemoryApi {
    nt_set_system_information: Option<NtSetSystemInformationFn>,
    nt_query_system_information: Option<NtQuerySystemInformationFn>,
    rtl_get_version: Option<RtlGetVersionFn>,
}

impl NtMemoryApi {
    fn load() -> Self {
        static CACHE: OnceLock<NtMemoryApi> = OnceLock::new();
        *CACHE.get_or_init(|| {
            const NTDLL_W: [u16; 10] = [
                b'n' as u16,
                b't' as u16,
                b'd' as u16,
                b'l' as u16,
                b'l' as u16,
                b'.' as u16,
                b'd' as u16,
                b'l' as u16,
                b'l' as u16,
                0,
            ];
            // SAFETY: `NTDLL_W` is a static null-terminated UTF-16 module name.
            let Ok(hmod) = (unsafe { GetModuleHandleW(PCWSTR(NTDLL_W.as_ptr())) }) else {
                return Self {
                    nt_set_system_information: None,
                    nt_query_system_information: None,
                    rtl_get_version: None,
                };
            };

            // SAFETY: `GetProcAddress` symbol names are null-terminated ASCII matching `ntdll.dll` exports.
            let nt_set_system_information = unsafe {
                GetProcAddress(hmod, PCSTR(c"NtSetSystemInformation".as_ptr().cast::<u8>()))
                    .map(|p| transmute::<_, NtSetSystemInformationFn>(p))
            };
            let nt_query_system_information = unsafe {
                GetProcAddress(
                    hmod,
                    PCSTR(c"NtQuerySystemInformation".as_ptr().cast::<u8>()),
                )
                .map(|p| transmute::<_, NtQuerySystemInformationFn>(p))
            };
            let rtl_get_version = unsafe {
                GetProcAddress(hmod, PCSTR(c"RtlGetVersion".as_ptr().cast::<u8>()))
                    .map(|p| transmute::<_, RtlGetVersionFn>(p))
            };

            Self {
                nt_set_system_information,
                nt_query_system_information,
                rtl_get_version,
            }
        })
    }
}

#[derive(Clone, Copy, Default)]
struct WindowsVersion {
    major: u32,
    minor: u32,
    valid: bool,
}

impl WindowsVersion {
    fn detect(api: &NtMemoryApi) -> Self {
        static CACHE: OnceLock<WindowsVersion> = OnceLock::new();
        *CACHE.get_or_init(|| {
            let Some(rtl_ver) = api.rtl_get_version else {
                return Self::default();
            };
            let mut rovi = OSVERSIONINFOW {
                dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
                ..Default::default()
            };
            // SAFETY: Initialized `OSVERSIONINFOW` with exact `dwOSVersionInfoSize`.
            if unsafe { rtl_ver(&mut rovi) } >= 0 {
                Self {
                    major: rovi.dwMajorVersion,
                    minor: rovi.dwMinorVersion,
                    valid: true,
                }
            } else {
                Self::default()
            }
        })
    }

    fn is_xp_or_greater(self) -> bool {
        self.valid && (self.major > 5 || (self.major == 5 && self.minor >= 1))
    }

    fn is_vista_or_greater(self) -> bool {
        self.valid && self.major >= 6
    }

    fn is_win7_or_greater(self) -> bool {
        self.valid && (self.major > 6 || (self.major == 6 && self.minor >= 1))
    }

    fn is_win8_or_greater(self) -> bool {
        self.valid && (self.major > 6 || (self.major == 6 && self.minor >= 2))
    }

    fn is_win81_or_greater(self) -> bool {
        self.valid && (self.major > 6 || (self.major == 6 && self.minor >= 3))
    }
}

struct ScopedPrivilege {
    token: Option<OwnedHandle>,
    prev_tp: TOKEN_PRIVILEGES,
    prev_len: u32,
    last_error: u32,
    enabled: bool,
}

impl ScopedPrivilege {
    fn acquire(privilege_name: &str) -> Self {
        let mut raw_token = HANDLE::default();
        // SAFETY: Current process pseudo-handle and output pointer are valid.
        if let Err(err) = unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                &mut raw_token,
            )
        } {
            return Self {
                token: None,
                prev_tp: TOKEN_PRIVILEGES::default(),
                prev_len: 0,
                last_error: win32_code_from_err(&err),
                enabled: false,
            };
        }
        let Some(token) = OwnedHandle::from_raw(raw_token) else {
            return Self {
                token: None,
                prev_tp: TOKEN_PRIVILEGES::default(),
                prev_len: 0,
                last_error: ERROR_ACCESS_DENIED.0,
                enabled: false,
            };
        };

        let mut luid = LUID::default();
        let mut priv_buf = [0u16; 64];
        let mut len = 0usize;
        for u in privilege_name.encode_utf16() {
            if len + 1 >= priv_buf.len() {
                return Self {
                    token: None,
                    prev_tp: TOKEN_PRIVILEGES::default(),
                    prev_len: 0,
                    last_error: ERROR_ACCESS_DENIED.0,
                    enabled: false,
                };
            }
            priv_buf[len] = u;
            len += 1;
        }
        priv_buf[len] = 0;
        // SAFETY: Null-terminated UTF-16 privilege string and valid `LUID` pointer.
        if let Err(err) =
            unsafe { LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(priv_buf.as_ptr()), &mut luid) }
        {
            return Self {
                token: None,
                prev_tp: TOKEN_PRIVILEGES::default(),
                prev_len: 0,
                last_error: win32_code_from_err(&err),
                enabled: false,
            };
        }

        let mut new_tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..Default::default()
        };
        new_tp.Privileges[0].Luid = luid;
        new_tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;

        let mut prev_tp = TOKEN_PRIVILEGES::default();
        let mut prev_len: u32 = 0;

        // SAFETY: Clear thread last-error so `ERROR_NOT_ALL_ASSIGNED` vs `ERROR_SUCCESS` is unambiguous.
        unsafe { SetLastError(ERROR_SUCCESS) };
        let ok = unsafe {
            AdjustTokenPrivileges(
                token.raw(),
                false,
                Some(&new_tp),
                size_of::<TOKEN_PRIVILEGES>() as u32,
                Some(&mut prev_tp),
                Some(&mut prev_len),
            )
        };
        let err = unsafe { GetLastError() };

        if ok.is_ok() && err != ERROR_NOT_ALL_ASSIGNED {
            Self {
                token: Some(token),
                prev_tp,
                prev_len,
                last_error: ERROR_SUCCESS.0,
                enabled: true,
            }
        } else {
            let reported_err = if err == ERROR_SUCCESS {
                ERROR_NOT_ALL_ASSIGNED.0
            } else {
                err.0
            };
            Self {
                token: None,
                prev_tp: TOKEN_PRIVILEGES::default(),
                prev_len: 0,
                last_error: reported_err,
                enabled: false,
            }
        }
    }
}

impl Drop for ScopedPrivilege {
    fn drop(&mut self) {
        if self.enabled
            && self.prev_len > 0
            && (self.prev_len as usize) <= size_of::<TOKEN_PRIVILEGES>()
            && let Some(ref token) = self.token
        {
            // SAFETY: Valid owned process token handle and saved `TOKEN_PRIVILEGES`.
            unsafe {
                let _ = AdjustTokenPrivileges(
                    token.raw(),
                    false,
                    Some(&self.prev_tp),
                    self.prev_len,
                    None,
                    None,
                );
            }
        }
    }
}

fn win32_code_from_err(err: &windows::core::Error) -> u32 {
    let raw = err.code().0 as u32;
    if raw & 0xFFFF_0000 == 0x8007_0000 {
        raw & 0xFFFF
    } else {
        raw
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn format_ntstatus_hex(status: i32) -> String {
    format!("0x{:08X}", status as u32)
}

fn normalize_process_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if out.len() > 4 && out.ends_with(".exe") {
        out.truncate(out.len() - 4);
    }
    out
}

fn wide_z_to_lower_stem(wide_z: &[u16]) -> String {
    let nul = wide_z.iter().position(|&c| c == 0).unwrap_or(wide_z.len());
    let utf8 = String::from_utf16_lossy(&wide_z[..nul]);
    normalize_process_name(&utf8)
}

#[inline]
fn is_process_protected_or_excluded(wide_z: &[u16], exclusions: &HashSet<String>) -> bool {
    let nul = wide_z.iter().position(|&c| c == 0).unwrap_or(wide_z.len());
    let slice = &wide_z[..nul];
    let mut ascii_buf = [0u8; 260];
    let mut len = 0usize;
    let mut all_ascii = true;

    for &unit in slice {
        if unit > 0x7F {
            all_ascii = false;
            break;
        }
        let b = unit as u8;
        if b.is_ascii_whitespace() {
            continue;
        }
        if len >= ascii_buf.len() {
            all_ascii = false;
            break;
        }
        ascii_buf[len] = b.to_ascii_lowercase();
        len += 1;
    }

    if all_ascii {
        if len > 4 && &ascii_buf[len - 4..len] == b".exe" {
            len -= 4;
        }
        let stem = core::str::from_utf8(&ascii_buf[..len]).unwrap_or("");
        return is_mandatory_system_process(stem) || exclusions.contains(stem);
    }

    let stem = wide_z_to_lower_stem(wide_z);
    is_mandatory_system_process(&stem) || exclusions.contains(&stem)
}

fn is_mandatory_system_process(stem: &str) -> bool {
    CRITICAL_SYSTEM_PROCESSES.contains(&stem)
}

fn classify_nt_failure(status: i32) -> jc_memory_op_status_t {
    if status == JC_STATUS_PRIVILEGE_NOT_HELD || status == JC_STATUS_ACCESS_DENIED {
        JC_MEM_OP_STATUS_PERMISSION_DENIED
    } else if status == JC_STATUS_NOT_IMPLEMENTED || status == JC_STATUS_INVALID_INFO_CLASS {
        JC_MEM_OP_STATUS_UNSUPPORTED
    } else {
        JC_MEM_OP_STATUS_FAILED
    }
}

fn describe_nt_failure(op_label: &str, status: i32) -> String {
    if status == JC_STATUS_PRIVILEGE_NOT_HELD || status == JC_STATUS_ACCESS_DENIED {
        format!(
            "{op_label} requires Administrator ({})",
            format_ntstatus_hex(status)
        )
    } else if status == JC_STATUS_NOT_IMPLEMENTED || status == JC_STATUS_INVALID_INFO_CLASS {
        format!(
            "{op_label} unsupported on this Windows build ({})",
            format_ntstatus_hex(status)
        )
    } else {
        format!(
            "{op_label} failed (NTSTATUS {})",
            format_ntstatus_hex(status)
        )
    }
}

fn make_zero_report(op_flag: u32) -> jc_memory_op_report_t {
    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut rep: jc_memory_op_report_t = unsafe { core::mem::zeroed() };
    rep.operation_flag = op_flag;
    rep
}

fn count_snapshot_processes() -> u32 {
    let mut perf_info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    // SAFETY: `cb` initialized to exact struct size; single cheap syscall returns active process count.
    if unsafe { GetPerformanceInfo(&mut perf_info, size_of::<PERFORMANCE_INFORMATION>() as u32) }
        .is_ok()
        && perf_info.ProcessCount > 0
    {
        return perf_info.ProcessCount;
    }

    // Fallback to Toolhelp snapshot only if `GetPerformanceInfo` fails.
    let Ok(snap_raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return 1;
    };
    if snap_raw == INVALID_HANDLE_VALUE {
        return 1;
    }
    let Some(_snap) = OwnedHandle::from_raw(snap_raw) else {
        return 1;
    };
    let mut pe32 = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut count: u32 = 0;
    // SAFETY: `pe32.dwSize` initialized cleanly; snapshot handle owned by `_snap`.
    if unsafe { Process32FirstW(snap_raw, &mut pe32) }.is_ok() {
        loop {
            count = count.saturating_add(1);
            if unsafe { Process32NextW(snap_raw, &mut pe32) }.is_err() {
                break;
            }
        }
    }
    count.max(1)
}

fn run_memory_list_command(
    op_flag: u32,
    command: c_int,
    op_label: &str,
    api: &NtMemoryApi,
    os_ver: WindowsVersion,
) -> jc_memory_op_report_t {
    let mut report = make_zero_report(op_flag);
    let Some(nt_set) = api.nt_set_system_information else {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            &format!("{op_label} requires Windows Vista or newer"),
        );
        return report;
    };
    if !os_ver.is_vista_or_greater() {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            &format!("{op_label} requires Windows Vista or newer"),
        );
        return report;
    }

    let prof_priv = ScopedPrivilege::acquire("SeProfileSingleProcessPrivilege");
    if !prof_priv.enabled {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = prof_priv.last_error as i32;
        report.is_ntstatus = 0;
        copy_cstr(
            &mut report.message,
            "SeProfileSingleProcessPrivilege required (run elevated)",
        );
        return report;
    }

    let mut cmd_val = command;
    // SAFETY: Class `80` accepts a `c_int` list command buffer of exact size 4 bytes.
    let status = unsafe {
        nt_set(
            JC_SYS_MEMORY_LIST_INFORMATION,
            (&mut cmd_val as *mut c_int).cast::<c_void>(),
            size_of::<c_int>() as u32,
        )
    };
    report.is_ntstatus = 1;
    report.native_status = status;

    if status >= 0 {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.items_processed = 1;
        copy_cstr(
            &mut report.message,
            &format!("{op_label} completed (NTSTATUS 0x00000000)"),
        );
    } else {
        report.op_status = classify_nt_failure(status);
        copy_cstr(&mut report.message, &describe_nt_failure(op_label, status));
    }
    report
}

fn run_system_file_cache_release(
    api: &NtMemoryApi,
    os_ver: WindowsVersion,
) -> jc_memory_op_report_t {
    let mut report = make_zero_report(JC_MEM_OP_SYSTEM_CACHE);

    if os_ver.valid && !os_ver.is_xp_or_greater() {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            "Release System File Cache requires Windows XP or newer",
        );
        return report;
    }

    let quota_priv = ScopedPrivilege::acquire("SeIncreaseQuotaPrivilege");
    if !quota_priv.enabled {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = quota_priv.last_error as i32;
        report.is_ntstatus = 0;
        copy_cstr(
            &mut report.message,
            "SeIncreaseQuotaPrivilege required (run elevated)",
        );
        return report;
    }

    let mut nt_cache_ok = false;
    let mut nt_err: Option<i32> = None;

    if let Some(nt_set) = api.nt_set_system_information {
        let limit: isize = if size_of::<usize>() == 8 {
            -1
        } else {
            i32::MAX as isize
        };
        let mut sfci = SystemFileCacheInformation {
            minimum_working_set: limit,
            maximum_working_set: limit,
            ..Default::default()
        };
        // SAFETY: Class `21` (WinMemoryCleaner) & `81` (Mem Reduct Ex) accept `SystemFileCacheInformation`.
        let mut st = unsafe {
            nt_set(
                JC_SYS_FILE_CACHE_INFORMATION,
                (&mut sfci as *mut SystemFileCacheInformation).cast::<c_void>(),
                size_of::<SystemFileCacheInformation>() as u32,
            )
        };
        if st < 0 && st != JC_STATUS_PRIVILEGE_NOT_HELD && st != JC_STATUS_ACCESS_DENIED {
            let st_ex = unsafe {
                nt_set(
                    JC_SYS_FILE_CACHE_INFORMATION_EX,
                    (&mut sfci as *mut SystemFileCacheInformation).cast::<c_void>(),
                    size_of::<SystemFileCacheInformation>() as u32,
                )
            };
            if st_ex >= 0 {
                st = st_ex;
            }
        }
        if st >= 0 {
            nt_cache_ok = true;
        } else {
            if st == JC_STATUS_PRIVILEGE_NOT_HELD || st == JC_STATUS_ACCESS_DENIED {
                report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
                report.native_status = st;
                report.is_ntstatus = 1;
                copy_cstr(
                    &mut report.message,
                    &describe_nt_failure("System File Cache info reset", st),
                );
                return report;
            }
            nt_err = Some(st);
        }
    }

    // SAFETY: Standard Win32 `SetSystemFileCacheSize(-1, -1, 0)` cache working-set flush.
    match unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) } {
        Ok(()) => {
            report.op_status = JC_MEM_OP_STATUS_SUCCESS;
            report.native_status = 0;
            report.items_processed = 1;
            copy_cstr(
                &mut report.message,
                "System file cache released via NtSetSystemInformation(21/81) & SetSystemFileCacheSize",
            );
        }
        Err(err) if nt_cache_ok => {
            let _ = err;
            report.op_status = JC_MEM_OP_STATUS_SUCCESS;
            report.native_status = 0;
            report.is_ntstatus = 1;
            report.items_processed = 1;
            copy_cstr(
                &mut report.message,
                "System file cache released via NtSetSystemInformation(21/81)",
            );
        }
        Err(err) => {
            let code = win32_code_from_err(&err);
            if let Some(st) = nt_err {
                report.op_status = classify_nt_failure(st);
                report.native_status = st;
                report.is_ntstatus = 1;
                copy_cstr(
                    &mut report.message,
                    &describe_nt_failure("System File Cache info reset", st),
                );
            } else {
                report.op_status =
                    if code == ERROR_ACCESS_DENIED.0 || code == ERROR_PRIVILEGE_NOT_HELD.0 {
                        JC_MEM_OP_STATUS_PERMISSION_DENIED
                    } else {
                        JC_MEM_OP_STATUS_FAILED
                    };
                report.native_status = code as i32;
                report.is_ntstatus = 0;
                copy_cstr(
                    &mut report.message,
                    &format!("SetSystemFileCacheSize failed (Win32 error {code})"),
                );
            }
        }
    }
    report
}

fn run_working_set_trim(
    exclusions: &HashSet<String>,
    api: &NtMemoryApi,
    os_ver: WindowsVersion,
) -> jc_memory_op_report_t {
    let mut report = make_zero_report(JC_MEM_OP_WORKING_SETS);

    // WinMemoryCleaner parity: when exclusions are empty and SeProfileSingleProcessPrivilege
    // is held, issue `NtSetSystemInformation(80, MemoryEmptyWorkingSets=2)`.
    if exclusions.is_empty()
        && let Some(nt_set) = api.nt_set_system_information
        && (!os_ver.valid || os_ver.is_xp_or_greater())
    {
        let prof_priv = ScopedPrivilege::acquire("SeProfileSingleProcessPrivilege");
        if prof_priv.enabled {
            let mut cmd_val = MEMORY_EMPTY_WORKING_SETS;
            // SAFETY: Class `80` accepts a 4-byte `c_int` list command.
            let st = unsafe {
                nt_set(
                    JC_SYS_MEMORY_LIST_INFORMATION,
                    (&mut cmd_val as *mut c_int).cast::<c_void>(),
                    size_of::<c_int>() as u32,
                )
            };
            report.is_ntstatus = 1;
            report.native_status = st;
            if st >= 0 {
                report.op_status = JC_MEM_OP_STATUS_SUCCESS;
                report.items_processed = count_snapshot_processes();
                copy_cstr(
                    &mut report.message,
                    "Emptied all process & system working sets (MemoryEmptyWorkingSets, NTSTATUS 0x00000000)",
                );
                return report;
            }
            if st == JC_STATUS_PRIVILEGE_NOT_HELD || st == JC_STATUS_ACCESS_DENIED {
                report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
                copy_cstr(
                    &mut report.message,
                    &describe_nt_failure("Empty All Working Sets", st),
                );
                return report;
            }
        }
    }

    // Exclusion-list path or standard-user per-process fallback: skip self, foreground window,
    // critical OS processes, and user-configured exclusions.
    let _debug_priv = ScopedPrivilege::acquire("SeDebugPrivilege");

    let snap_raw = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) if h != INVALID_HANDLE_VALUE => h,
        Ok(_) => {
            report.op_status = JC_MEM_OP_STATUS_FAILED;
            report.native_status = unsafe { GetLastError().0 as i32 };
            copy_cstr(
                &mut report.message,
                &format!(
                    "Process snapshot failed (Win32 error {})",
                    report.native_status
                ),
            );
            return report;
        }
        Err(err) => {
            let code = win32_code_from_err(&err);
            report.op_status = JC_MEM_OP_STATUS_FAILED;
            report.native_status = code as i32;
            copy_cstr(
                &mut report.message,
                &format!("Process snapshot failed (Win32 error {code})"),
            );
            return report;
        }
    };
    let Some(_snap_guard) = OwnedHandle::from_raw(snap_raw) else {
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        copy_cstr(
            &mut report.message,
            "Process snapshot returned invalid handle",
        );
        return report;
    };

    // SAFETY: Standard Win32 process/window ID queries.
    let current_pid = unsafe { GetCurrentProcessId() };
    let mut foreground_pid: u32 = 0;
    let fg_hwnd = unsafe { GetForegroundWindow() };
    if !fg_hwnd.0.is_null() {
        unsafe {
            let _ = GetWindowThreadProcessId(fg_hwnd, Some(&mut foreground_pid));
        }
    }

    let mut trimmed: u32 = 0;
    let mut failed: u32 = 0;
    let mut protected_skipped: u32 = 0;
    let mut last_denied: u32 = 0;
    let mut last_err: u32 = 0;

    let mut pe32 = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    // SAFETY: `pe32.dwSize` set cleanly and snapshot owned by `_snap_guard`.
    if unsafe { Process32FirstW(snap_raw, &mut pe32) }.is_ok() {
        loop {
            let pid = pe32.th32ProcessID;
            if pid <= 4
                || pid == current_pid
                || (foreground_pid != 0 && pid == foreground_pid)
                || is_process_protected_or_excluded(&pe32.szExeFile, exclusions)
            {
                protected_skipped = protected_skipped.saturating_add(1);
            } else {
                match unsafe {
                    OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                        false,
                        pid,
                    )
                } {
                    Ok(h_raw) => {
                        if let Some(h_proc) = OwnedHandle::from_raw(h_raw) {
                            // SAFETY: Owned process handle opened with `PROCESS_SET_QUOTA`.
                            if unsafe { EmptyWorkingSet(h_proc.raw()) }.is_ok() {
                                trimmed = trimmed.saturating_add(1);
                            } else {
                                let err = unsafe { GetLastError().0 };
                                last_err = err;
                                if err == ERROR_ACCESS_DENIED.0 {
                                    last_denied = err;
                                }
                                failed = failed.saturating_add(1);
                            }
                        } else {
                            failed = failed.saturating_add(1);
                        }
                    }
                    Err(err) => {
                        let code = win32_code_from_err(&err);
                        last_err = code;
                        if code == ERROR_ACCESS_DENIED.0 {
                            last_denied = code;
                        }
                        failed = failed.saturating_add(1);
                    }
                }
            }

            if unsafe { Process32NextW(snap_raw, &mut pe32) }.is_err() {
                break;
            }
        }
    }

    report.items_processed = trimmed;
    report.items_failed = failed;

    if trimmed > 0 {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.native_status = 0;
        let mut msg = format!(
            "Trimmed {trimmed} background process working set(s) ({protected_skipped} foreground/system protected"
        );
        if failed > 0 {
            msg.push_str(&format!(", {failed} inaccessible"));
        }
        msg.push(')');
        copy_cstr(&mut report.message, &msg);
    } else if failed > 0 && last_denied == ERROR_ACCESS_DENIED.0 {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = ERROR_ACCESS_DENIED.0 as i32;
        copy_cstr(
            &mut report.message,
            "Access denied trimming protected processes (run elevated)",
        );
    } else {
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = last_err as i32;
        copy_cstr(
            &mut report.message,
            "No eligible background process working sets found",
        );
    }

    report
}

fn run_combined_page_list(api: &NtMemoryApi, os_ver: WindowsVersion) -> jc_memory_op_report_t {
    let mut report = make_zero_report(JC_MEM_OP_COMBINED_LIST);
    let Some(nt_set) = api.nt_set_system_information else {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            "Combine Page List requires Windows 8 or newer",
        );
        return report;
    };
    if os_ver.valid && !os_ver.is_win8_or_greater() {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            "Combine Page List requires Windows 8 or newer",
        );
        return report;
    }

    let prof_priv = ScopedPrivilege::acquire("SeProfileSingleProcessPrivilege");
    if !prof_priv.enabled {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = prof_priv.last_error as i32;
        report.is_ntstatus = 0;
        copy_cstr(
            &mut report.message,
            "SeProfileSingleProcessPrivilege required (run elevated)",
        );
        return report;
    }

    let mut combine_info = MemoryCombineInformationEx::default();
    // SAFETY: Class `130` accepts zeroed `MemoryCombineInformationEx` struct.
    let status = unsafe {
        nt_set(
            JC_SYS_COMBINE_PHYSICAL_MEMORY_INFORMATION,
            (&mut combine_info as *mut MemoryCombineInformationEx).cast::<c_void>(),
            size_of::<MemoryCombineInformationEx>() as u32,
        )
    };

    report.is_ntstatus = 1;
    report.native_status = status;

    if status >= 0 {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        let combined = combine_info.pages_combined as u64;
        report.items_processed = combined.min(u32::MAX as u64) as u32;
        copy_cstr(
            &mut report.message,
            &format!("Combined Page List completed ({combined} pages combined)"),
        );
    } else {
        report.op_status = classify_nt_failure(status);
        copy_cstr(
            &mut report.message,
            &describe_nt_failure("Combine Page List", status),
        );
    }
    report
}

fn run_registry_cache_flush(api: &NtMemoryApi, os_ver: WindowsVersion) -> jc_memory_op_report_t {
    let mut report = make_zero_report(JC_MEM_OP_REGISTRY_CACHE);
    let Some(nt_set) = api.nt_set_system_information else {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            "Flush Registry Cache requires Windows 8.1 or newer",
        );
        return report;
    };
    if os_ver.valid && !os_ver.is_win81_or_greater() {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            "Flush Registry Cache requires Windows 8.1 or newer",
        );
        return report;
    }

    // SAFETY: Class `155` triggers registry reconciliation with null buffer and zero length.
    let status = unsafe {
        nt_set(
            JC_SYS_REGISTRY_RECONCILIATION_INFORMATION,
            ptr::null_mut(),
            0,
        )
    };
    report.is_ntstatus = 1;
    report.native_status = status;

    if status >= 0 {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.items_processed = 1;
        copy_cstr(
            &mut report.message,
            "Registry cache flushed (NTSTATUS 0x00000000)",
        );
    } else {
        report.op_status = classify_nt_failure(status);
        copy_cstr(
            &mut report.message,
            &describe_nt_failure("Flush Registry Cache", status),
        );
    }
    report
}

struct VolumeFindGuard(HANDLE);

impl Drop for VolumeFindGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: Handle came from `FindFirstVolumeW`.
            unsafe {
                let _ = FindVolumeClose(self.0);
            }
        }
    }
}

fn flush_volume_target(vol_path_z: &[u16], os_ver: WindowsVersion) -> Result<(), u32> {
    let h_raw = unsafe {
        CreateFileW(
            PCWSTR(vol_path_z.as_ptr()),
            (0x8000_0000_u32) | (0x4000_0000_u32), // GENERIC_READ | GENERIC_WRITE
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_NO_BUFFERING,
            None,
        )
    }
    .map_err(|err| win32_code_from_err(&err))?;

    let Some(h_vol) = OwnedHandle::from_raw(h_raw) else {
        return Err(0);
    };

    let mut bytes_returned: u32 = 0;
    if !os_ver.valid || os_ver.is_win7_or_greater() {
        let mut dummy: u8 = 0;
        // SAFETY: Valid volume handle opened for fixed disk cache flush.
        unsafe {
            let _ = DeviceIoControl(
                h_vol.raw(),
                JC_FSCTL_RESET_WRITE_ORDER,
                Some((&mut dummy as *mut u8).cast::<c_void>()),
                size_of::<u8>() as u32,
                None,
                0,
                Some(&mut bytes_returned),
                None,
            );
        }
        if !os_ver.valid || os_ver.is_win8_or_greater() {
            unsafe {
                let _ = DeviceIoControl(
                    h_vol.raw(),
                    JC_FSCTL_DISCARD_VOLUME_CACHE,
                    None,
                    0,
                    None,
                    0,
                    Some(&mut bytes_returned),
                    None,
                );
            }
        }
    }

    // SAFETY: Flush modified file cache buffers on volume handle.
    unsafe { FlushFileBuffers(h_vol.raw()) }.map_err(|_| unsafe { GetLastError().0 })
}

fn run_modified_file_cache_flush(os_ver: WindowsVersion) -> jc_memory_op_report_t {
    let mut report = make_zero_report(JC_MEM_OP_MODIFIED_FILE_CACHE);

    if os_ver.valid && !os_ver.is_xp_or_greater() {
        report.op_status = JC_MEM_OP_STATUS_UNSUPPORTED;
        copy_cstr(
            &mut report.message,
            "Modified File Cache flush requires Windows XP or newer",
        );
        return report;
    }

    let mut stack_drives = [0u16; 260];
    let mut heap_drives: Vec<u16> = Vec::new();
    // SAFETY: Stack drive enumeration buffer handles common systems with zero heap allocation.
    let first_written = unsafe { GetLogicalDriveStringsW(Some(&mut stack_drives)) };
    let buf: &[u16] = if first_written == 0 {
        let err = unsafe { GetLastError().0 };
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = err as i32;
        copy_cstr(
            &mut report.message,
            &format!("Failed to enumerate drives (Win32 error {err})"),
        );
        return report;
    } else if (first_written as usize) < stack_drives.len() {
        &stack_drives[..first_written as usize + 1]
    } else {
        heap_drives.resize(first_written as usize + 2, 0);
        let written = unsafe { GetLogicalDriveStringsW(Some(&mut heap_drives)) };
        if written == 0 {
            let err = unsafe { GetLastError().0 };
            report.op_status = JC_MEM_OP_STATUS_FAILED;
            report.native_status = err as i32;
            copy_cstr(
                &mut report.message,
                &format!("Failed to read drive strings (Win32 error {err})"),
            );
            return report;
        }
        &heap_drives
    };

    let mut flushed: u32 = 0;
    let mut failed: u32 = 0;
    let mut last_err: u32 = 0;
    let mut seen_volume_guids: HashSet<String> = HashSet::new();

    // 1. WinMemoryCleaner pass: fixed drive-letter volumes (`\\.\X:`)
    let mut pos: usize = 0;
    while pos < buf.len() && buf[pos] != 0 {
        let end = pos
            + buf[pos..]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(buf.len() - pos);
        let drive_slice = &buf[pos..=end.min(buf.len() - 1)];
        pos = end + 1;

        // SAFETY: `drive_slice` is null-terminated drive root string.
        if unsafe { GetDriveTypeW(PCWSTR(drive_slice.as_ptr())) } != DRIVE_FIXED {
            continue;
        }
        let mut guid_buf = [0u16; 128];
        if unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(drive_slice.as_ptr()), &mut guid_buf) }
            .is_ok()
        {
            let g_nul = guid_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(guid_buf.len());
            let g_str = String::from_utf16_lossy(&guid_buf[..g_nul]).to_ascii_lowercase();
            seen_volume_guids.insert(g_str);
        }

        let letter_u16 = drive_slice[0];
        let vol_w: [u16; 7] = [
            b'\\' as u16,
            b'\\' as u16,
            b'.' as u16,
            b'\\' as u16,
            letter_u16,
            b':' as u16,
            0,
        ];

        match flush_volume_target(&vol_w, os_ver) {
            Ok(()) => flushed = flushed.saturating_add(1),
            Err(code) => {
                if code != 0 {
                    last_err = code;
                }
                failed = failed.saturating_add(1);
            }
        }
    }

    // 2. Mem Reduct pass: remaining mounted fixed volumes (`\\?\Volume{GUID}`) without drive letters
    let mut vol_name_buf = [0u16; 128];
    if let Ok(h_find) = unsafe { FindFirstVolumeW(&mut vol_name_buf) } {
        let _find_guard = VolumeFindGuard(h_find);
        loop {
            if unsafe { GetDriveTypeW(PCWSTR(vol_name_buf.as_ptr())) } == DRIVE_FIXED {
                let nul = vol_name_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(vol_name_buf.len());
                let key = String::from_utf16_lossy(&vol_name_buf[..nul]).to_ascii_lowercase();
                if seen_volume_guids.insert(key) {
                    // Strip trailing `\` so `CreateFileW` opens the volume device, not root dir
                    let mut open_len = nul;
                    while open_len > 0 && vol_name_buf[open_len - 1] == b'\\' as u16 {
                        open_len -= 1;
                    }
                    if open_len > 4 {
                        let mut dev_buf = [0u16; 128];
                        dev_buf[..open_len].copy_from_slice(&vol_name_buf[..open_len]);
                        dev_buf[open_len] = 0;
                        if flush_volume_target(&dev_buf[..=open_len], os_ver).is_ok() {
                            flushed = flushed.saturating_add(1);
                        }
                    }
                }
            }
            if unsafe { FindNextVolumeW(h_find, &mut vol_name_buf) }.is_err() {
                break;
            }
        }
    }

    report.items_processed = flushed;
    report.items_failed = failed;

    if flushed > 0 {
        report.op_status = JC_MEM_OP_STATUS_SUCCESS;
        report.native_status = 0;
        let mut msg = format!("Flushed file cache on {flushed} fixed volume(s)");
        if failed > 0 {
            msg.push_str(&format!(" ({failed} skipped)"));
        }
        copy_cstr(&mut report.message, &msg);
    } else if last_err == ERROR_ACCESS_DENIED.0 || last_err == ERROR_PRIVILEGE_NOT_HELD.0 {
        report.op_status = JC_MEM_OP_STATUS_PERMISSION_DENIED;
        report.native_status = last_err as i32;
        copy_cstr(
            &mut report.message,
            "Volume cache flush requires Administrator (Win32 error 5)",
        );
    } else {
        report.op_status = JC_MEM_OP_STATUS_FAILED;
        report.native_status = last_err as i32;
        copy_cstr(
            &mut report.message,
            &format!("Volume cache flush failed (Win32 error {last_err})"),
        );
    }
    report
}

fn execute_and_record<F>(out_result: &mut jc_memory_clean_ex_result_t, op_flag: u32, f: F)
where
    F: FnOnce() -> jc_memory_op_report_t,
{
    if (out_result.op_report_count as usize) >= JC_MAX_MEMORY_OP_REPORTS {
        return;
    }
    out_result.operations_attempted |= op_flag;

    let mut before_op = new_details_struct();
    capture_memory_details(&mut before_op);

    let start = Instant::now();
    let mut report = f();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    let mut after_op = new_details_struct();
    capture_memory_details(&mut after_op);

    report.operation_flag = op_flag;
    report.duration_ms = elapsed_ms;
    report.available_before_bytes = before_op.physical_available_bytes;
    report.available_after_bytes = after_op.physical_available_bytes;

    if after_op.physical_available_bytes >= before_op.physical_available_bytes {
        let diff = after_op.physical_available_bytes - before_op.physical_available_bytes;
        report.available_delta_bytes = diff.min(i64::MAX as u64) as i64;
    } else {
        let diff = before_op.physical_available_bytes - after_op.physical_available_bytes;
        report.available_delta_bytes = -(diff.min(i64::MAX as u64) as i64);
    }

    if report.op_status == JC_MEM_OP_STATUS_SUCCESS {
        out_result.operations_succeeded |= op_flag;
    } else if report.op_status == JC_MEM_OP_STATUS_UNSUPPORTED {
        out_result.operations_unsupported |= op_flag;
    } else {
        out_result.operations_failed |= op_flag;
    }

    let idx = out_result.op_report_count as usize;
    out_result.op_reports[idx] = report;
    out_result.op_report_count += 1;
}

fn new_details_struct() -> jc_memory_details_t {
    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut d: jc_memory_details_t = unsafe { core::mem::zeroed() };
    d.struct_size = size_of::<jc_memory_details_t>() as u32;
    d.abi_version = JC_CURRENT_ABI_VERSION;
    d
}

/// Check whether the current Windows process holds an elevated Administrator token.
pub fn is_process_elevated() -> bool {
    let mut raw_token = HANDLE::default();
    // SAFETY: Standard Win32 `OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY)`.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) }.is_err() {
        return false;
    }
    let Some(token) = OwnedHandle::from_raw(raw_token) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: Valid token handle and initialized `TOKEN_ELEVATION` output buffer.
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

/// Capture physical, commit, system-cache, and NT memory-list breakdown into `out_details`.
pub fn capture_memory_details(out_details: &mut jc_memory_details_t) -> bool {
    let saved_size = out_details.struct_size;
    let saved_abi = out_details.abi_version;
    // SAFETY: Plain `#[repr(C)]` zeroable struct; preserving caller header right away.
    *out_details = unsafe { core::mem::zeroed() };
    out_details.struct_size = saved_size;
    out_details.abi_version = saved_abi;
    out_details.timestamp_ms = now_epoch_ms();

    let mut validity = JC_MEM_DETAIL_VALID_NONE;

    let mut mem_status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` initialized cleanly.
    if unsafe { GlobalMemoryStatusEx(&mut mem_status) }.is_ok() {
        out_details.memory_load_percent = mem_status.dwMemoryLoad;
        out_details.physical_total_bytes = mem_status.ullTotalPhys;
        out_details.physical_available_bytes = mem_status.ullAvailPhys;
        out_details.pagefile_total_bytes = mem_status.ullTotalPageFile;
        out_details.pagefile_available_bytes = mem_status.ullAvailPageFile;
        validity |= JC_MEM_DETAIL_VALID_PHYS | JC_MEM_DETAIL_VALID_PAGEFILE;
    }

    let mut perf_info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    let mut page_size: u64 = 4096;
    // SAFETY: `cb` initialized cleanly.
    if unsafe { GetPerformanceInfo(&mut perf_info, size_of::<PERFORMANCE_INFORMATION>() as u32) }
        .is_ok()
    {
        page_size = perf_info.PageSize as u64;
        out_details.page_size_bytes = page_size as u32;
        out_details.commit_total_bytes = (perf_info.CommitTotal as u64).saturating_mul(page_size);
        out_details.commit_limit_bytes = (perf_info.CommitLimit as u64).saturating_mul(page_size);
        out_details.system_cache_bytes = (perf_info.SystemCache as u64).saturating_mul(page_size);
        validity |= JC_MEM_DETAIL_VALID_COMMIT | JC_MEM_DETAIL_VALID_SYSTEM_CACHE;
    }

    let api = NtMemoryApi::load();
    if let Some(nt_query) = api.nt_query_system_information {
        let mut mem_list = SystemMemoryListInformation::default();
        let mut return_len: u32 = 0;
        // SAFETY: Class `80` writes `SystemMemoryListInformation` into buffer of exact size.
        let status = unsafe {
            nt_query(
                JC_SYS_MEMORY_LIST_INFORMATION as u32,
                (&mut mem_list as *mut SystemMemoryListInformation).cast::<c_void>(),
                size_of::<SystemMemoryListInformation>() as u32,
                &mut return_len,
            )
        };
        if status >= 0 {
            let standby_pages: u64 = mem_list
                .page_count_by_priority
                .iter()
                .map(|&p| p as u64)
                .sum();
            out_details.zeroed_bytes = (mem_list.zero_page_count as u64).saturating_mul(page_size);
            out_details.free_bytes = (mem_list.free_page_count as u64).saturating_mul(page_size);
            out_details.modified_bytes =
                (mem_list.modified_page_count as u64).saturating_mul(page_size);
            out_details.standby_bytes = standby_pages.saturating_mul(page_size);
            validity |= JC_MEM_DETAIL_VALID_MEMORY_LISTS;
        }
    }

    out_details.validity_flags = validity;
    (validity & JC_MEM_DETAIL_VALID_PHYS) != 0
}

/// Execute ordered WinMemoryCleaner 7-area memory operations on Windows.
pub fn execute_memory_operations(
    operations_mask: u32,
    excluded_processes: &[String],
    trim_own_working_set: bool,
    out_result: &mut jc_memory_clean_ex_result_t,
) -> jc_status_t {
    if operations_mask == JC_MEM_OP_NONE {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let mut exclusion_set = HashSet::new();
    if (operations_mask & JC_MEM_OP_WORKING_SETS) != 0 && !excluded_processes.is_empty() {
        exclusion_set.reserve(excluded_processes.len());
        for raw in excluded_processes {
            let norm = normalize_process_name(raw);
            if !norm.is_empty() {
                exclusion_set.insert(norm);
            }
        }
    }

    let api = NtMemoryApi::load();
    let os_ver = WindowsVersion::detect(&api);

    out_result.before_details = new_details_struct();
    capture_memory_details(&mut out_result.before_details);

    let total_start = Instant::now();

    // Exact WinMemoryCleaner execution order:
    // 1. Working Sets -> 2. System File Cache -> 3. Modified List -> 4. Standby / Low-Prio Standby
    // -> 5. Combined Page List -> 6. Registry Cache -> 7. Modified File Cache
    if (operations_mask & JC_MEM_OP_WORKING_SETS) != 0 {
        execute_and_record(out_result, JC_MEM_OP_WORKING_SETS, || {
            run_working_set_trim(&exclusion_set, &api, os_ver)
        });
    }
    if (operations_mask & JC_MEM_OP_SYSTEM_CACHE) != 0 {
        execute_and_record(out_result, JC_MEM_OP_SYSTEM_CACHE, || {
            run_system_file_cache_release(&api, os_ver)
        });
    }
    if (operations_mask & JC_MEM_OP_MODIFIED_LIST) != 0 {
        execute_and_record(out_result, JC_MEM_OP_MODIFIED_LIST, || {
            run_memory_list_command(
                JC_MEM_OP_MODIFIED_LIST,
                MEMORY_FLUSH_MODIFIED_LIST,
                "Flush Modified Page List",
                &api,
                os_ver,
            )
        });
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LIST) != 0 {
        execute_and_record(out_result, JC_MEM_OP_STANDBY_LIST, || {
            run_memory_list_command(
                JC_MEM_OP_STANDBY_LIST,
                MEMORY_PURGE_STANDBY_LIST,
                "Purge Standby List",
                &api,
                os_ver,
            )
        });
    }
    if (operations_mask & JC_MEM_OP_STANDBY_LOW_PRIORITY) != 0 {
        execute_and_record(out_result, JC_MEM_OP_STANDBY_LOW_PRIORITY, || {
            run_memory_list_command(
                JC_MEM_OP_STANDBY_LOW_PRIORITY,
                MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST,
                "Purge Low-Priority Standby List",
                &api,
                os_ver,
            )
        });
    }
    if (operations_mask & JC_MEM_OP_COMBINED_LIST) != 0 {
        execute_and_record(out_result, JC_MEM_OP_COMBINED_LIST, || {
            run_combined_page_list(&api, os_ver)
        });
    }
    if (operations_mask & JC_MEM_OP_REGISTRY_CACHE) != 0 {
        execute_and_record(out_result, JC_MEM_OP_REGISTRY_CACHE, || {
            run_registry_cache_flush(&api, os_ver)
        });
    }
    if (operations_mask & JC_MEM_OP_MODIFIED_FILE_CACHE) != 0 {
        execute_and_record(out_result, JC_MEM_OP_MODIFIED_FILE_CACHE, || {
            run_modified_file_cache_flush(os_ver)
        });
    }

    if trim_own_working_set {
        // SAFETY: Trimming the calling process working set cleanly at the end of the pass.
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }

    out_result.total_duration_ms = total_start.elapsed().as_millis() as u64;
    out_result.after_details = new_details_struct();
    capture_memory_details(&mut out_result.after_details);

    if out_result.operations_attempted == 0 {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    if out_result.operations_succeeded == out_result.operations_attempted {
        return JC_OK;
    }
    if out_result.operations_succeeded != 0 {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    if out_result.operations_unsupported == out_result.operations_attempted {
        return JC_ERROR_UNSUPPORTED;
    }

    let cnt = out_result.op_report_count as usize;
    let all_perm_denied = cnt > 0
        && out_result.op_reports[..cnt]
            .iter()
            .all(|r| r.op_status == JC_MEM_OP_STATUS_PERMISSION_DENIED);

    if all_perm_denied || !is_process_elevated() {
        return JC_ERROR_PERMISSION_DENIED;
    }

    JC_ERROR_INTERNAL
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    #[test]
    fn stack_process_exclusion_matching_and_count_work() {
        let mut exclusions = HashSet::new();
        exclusions.insert(normalize_process_name("MyApp.exe"));
        exclusions.insert(normalize_process_name("Code"));

        assert!(is_process_protected_or_excluded(
            &utf16_z("csrss.exe"),
            &exclusions
        ));
        assert!(is_process_protected_or_excluded(
            &utf16_z("MYAPP.EXE"),
            &exclusions
        ));
        assert!(is_process_protected_or_excluded(
            &utf16_z(" Code.exe "),
            &exclusions
        ));
        assert!(!is_process_protected_or_excluded(
            &utf16_z("notepad.exe"),
            &exclusions
        ));
        assert!(!is_process_protected_or_excluded(
            &utf16_z("ÜnicodeApp.exe"),
            &exclusions
        ));
        assert!(count_snapshot_processes() >= 1);
    }
}
