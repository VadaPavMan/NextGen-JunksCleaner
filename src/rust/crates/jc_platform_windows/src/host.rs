//! Windows host identity and capability detection.

use core::ffi::c_char;
use core::mem::{size_of, transmute};
use jc_abi::types::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::core::{PCSTR, PCWSTR};

type RtlGetVersionFn = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

fn detect_arch() -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        JC_ARCH_X86_64
    }
    #[cfg(target_arch = "aarch64")]
    {
        JC_ARCH_AARCH64
    }
    #[cfg(target_arch = "x86")]
    {
        JC_ARCH_X86
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "x86")))]
    {
        JC_ARCH_UNKNOWN
    }
}

fn detect_windows_version_string() -> String {
    const NTDLL: &[u16] = &[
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
    // SAFETY: NTDLL is null-terminated UTF-16 and RtlGetVersion signature matches ntdll.dll.
    let module = unsafe { GetModuleHandleW(PCWSTR(NTDLL.as_ptr())) };
    if let Ok(hmod) = module {
        let proc_addr =
            unsafe { GetProcAddress(hmod, PCSTR(c"RtlGetVersion".as_ptr().cast::<u8>())) };
        if let Some(raw_fn) = proc_addr {
            // SAFETY: RtlGetVersion accepts initialized OSVERSIONINFOW with dwOSVersionInfoSize set.
            let rtl_get_version: RtlGetVersionFn = unsafe { transmute(raw_fn) };
            let mut info = OSVERSIONINFOW {
                dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
                ..Default::default()
            };
            if unsafe { rtl_get_version(&mut info) } == 0 {
                return format!(
                    "Windows {}.{} (Build {})",
                    info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
                );
            }
        }
    }
    let _ = size_of::<c_char>();
    "Windows".to_string()
}

/// Populate Windows host identity and capability flags.
pub fn collect_host_info() -> (u32, u32, u64, u64, String) {
    let supported = JC_CAP_CPU_MONITORING
        | JC_CAP_MEMORY_MONITORING
        | JC_CAP_DISK_MONITORING
        | JC_CAP_CLEANUP_TEMP_FILES
        | JC_CAP_STORAGE_ANALYZER
        | JC_CAP_PROCESS_MONITORING
        | JC_CAP_STANDBY_LIST_OPS
        | JC_CAP_APP_UNINSTALLER
        | JC_CAP_DEEP_CLEANUP
        | JC_CAP_LARGE_FILE_SCAN
        | JC_CAP_DUPLICATE_SCAN;

    let elevated = JC_CAP_STANDBY_LIST_OPS;
    (
        JC_OS_WINDOWS,
        detect_arch(),
        supported,
        elevated,
        detect_windows_version_string(),
    )
}
