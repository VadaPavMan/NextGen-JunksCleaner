//! Version and host capability discovery shared across Windows and Linux.

use jc_abi::copy_cstr;
use jc_abi::types::*;

/// Fill caller's `jc_version_info_t` with compiled C ABI version numbers.
pub fn fill_abi_version(out: &mut jc_version_info_t) -> JcStatus {
    out.abi_version = JC_CURRENT_ABI_VERSION;
    out.major = JC_ABI_VERSION_MAJOR;
    out.minor = JC_ABI_VERSION_MINOR;
    out.patch = JC_ABI_VERSION_PATCH;
    out.reserved = 0;
    JC_OK
}

/// Fill caller's `jc_version_info_t` with library implementation version numbers.
pub fn fill_library_version(out: &mut jc_version_info_t) -> JcStatus {
    out.abi_version = JC_CURRENT_ABI_VERSION;
    out.major = JC_LIBRARY_VERSION_MAJOR;
    out.minor = JC_LIBRARY_VERSION_MINOR;
    out.patch = JC_LIBRARY_VERSION_PATCH;
    out.reserved = 0;
    JC_OK
}

/// Populate host OS, architecture, capability bitmasks, and human-readable OS string.
pub fn fill_capabilities(out: &mut jc_capabilities_t) -> JcStatus {
    #[cfg(windows)]
    let (os_family, arch, supported, elevated, ver_str) = jc_platform_windows::collect_host_info();

    #[cfg(target_os = "linux")]
    let (os_family, arch, supported, elevated, ver_str) = jc_platform_linux::collect_host_info();

    #[cfg(not(any(windows, target_os = "linux")))]
    let (os_family, arch, supported, elevated, ver_str) = (
        JC_OS_UNKNOWN,
        JC_ARCH_UNKNOWN,
        JC_CAP_NONE,
        JC_CAP_NONE,
        "Unknown OS".to_string(),
    );

    out.os_family = os_family;
    out.architecture = arch;
    out.supported_capabilities = supported;
    out.elevated_capabilities = elevated;
    copy_cstr(&mut out.os_version_string, &ver_str);
    JC_OK
}
