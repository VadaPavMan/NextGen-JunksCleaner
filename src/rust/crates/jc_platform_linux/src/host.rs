//! Linux host identity and capability detection.

use core::ffi::CStr;
use jc_abi::types::*;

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

fn detect_linux_version_string() -> String {
    // SAFETY: zeroed libc::utsname is valid input to POSIX uname().
    let mut uts: libc::utsname = unsafe { core::mem::zeroed() };
    if unsafe { libc::uname(&mut uts) } == 0 {
        // SAFETY: kernel guarantees null-terminated strings inside utsname arrays.
        let sysname = unsafe { CStr::from_ptr(uts.sysname.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let release = unsafe { CStr::from_ptr(uts.release.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if !sysname.is_empty() && !release.is_empty() {
            return format!("{sysname} {release}");
        }
    }
    "Linux".to_string()
}

/// Populate Linux host identity and capability flags.
pub fn collect_host_info() -> (u32, u32, u64, u64, String) {
    let supported = JC_CAP_CPU_MONITORING
        | JC_CAP_MEMORY_MONITORING
        | JC_CAP_DISK_MONITORING
        | JC_CAP_CLEANUP_TEMP_FILES
        | JC_CAP_STORAGE_ANALYZER
        | JC_CAP_PROCESS_MONITORING
        | JC_CAP_DROP_CACHES_OPS
        | JC_CAP_DEEP_CLEANUP
        | JC_CAP_LARGE_FILE_SCAN
        | JC_CAP_DUPLICATE_SCAN;

    let elevated = JC_CAP_DROP_CACHES_OPS;
    (
        JC_OS_LINUX,
        detect_arch(),
        supported,
        elevated,
        detect_linux_version_string(),
    )
}
