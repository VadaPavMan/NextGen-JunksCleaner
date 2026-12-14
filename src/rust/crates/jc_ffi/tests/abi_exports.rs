use core::ffi::CStr;
use core::mem::{MaybeUninit, size_of};
use core::ptr;
use jc_abi::types::*;
use junkscleaner_native::*;

#[test]
fn abi_and_library_version_contracts_match_c_tests() {
    unsafe {
        // Null pointer rejected
        assert_eq!(
            jc_get_abi_version(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        // Wrong struct_size rejected
        let mut bad = jc_version_info_t {
            struct_size: (size_of::<jc_version_info_t>() - 4) as u32,
            abi_version: 0,
            major: 0,
            minor: 0,
            patch: 0,
            reserved: 0,
        };
        assert_eq!(jc_get_abi_version(&mut bad), JC_ERROR_INVALID_ARGUMENT);

        // Valid ABI version
        let mut abi: jc_version_info_t = MaybeUninit::zeroed().assume_init();
        abi.struct_size = size_of::<jc_version_info_t>() as u32;
        assert_eq!(jc_get_abi_version(&mut abi), JC_OK);
        assert_eq!(abi.major, JC_ABI_VERSION_MAJOR);
        assert_eq!(abi.minor, JC_ABI_VERSION_MINOR);
        assert_eq!(abi.patch, JC_ABI_VERSION_PATCH);
        assert_eq!(abi.abi_version, JC_CURRENT_ABI_VERSION);

        // Valid library version
        let mut libv: jc_version_info_t = MaybeUninit::zeroed().assume_init();
        libv.struct_size = size_of::<jc_version_info_t>() as u32;
        assert_eq!(jc_get_library_version(&mut libv), JC_OK);
        assert_eq!(libv.major, JC_LIBRARY_VERSION_MAJOR);
        assert_eq!(libv.minor, JC_LIBRARY_VERSION_MINOR);
        assert_eq!(libv.patch, JC_LIBRARY_VERSION_PATCH);
    }
}

#[test]
fn capabilities_and_status_strings_match_host() {
    unsafe {
        let mut mismatch: jc_capabilities_t = MaybeUninit::zeroed().assume_init();
        mismatch.struct_size = size_of::<jc_capabilities_t>() as u32;
        mismatch.abi_version = 0x9999_9999;
        assert_eq!(jc_get_capabilities(&mut mismatch), JC_ERROR_ABI_MISMATCH);

        let mut caps: jc_capabilities_t = MaybeUninit::zeroed().assume_init();
        caps.struct_size = size_of::<jc_capabilities_t>() as u32;
        caps.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_get_capabilities(&mut caps), JC_OK);

        #[cfg(windows)]
        assert_eq!(caps.os_family, JC_OS_WINDOWS);
        #[cfg(target_os = "linux")]
        assert_eq!(caps.os_family, JC_OS_LINUX);

        assert_ne!(caps.architecture, JC_ARCH_UNKNOWN);
        assert_ne!(caps.supported_capabilities & JC_CAP_CPU_MONITORING, 0);
        assert_ne!(caps.supported_capabilities & JC_CAP_MEMORY_MONITORING, 0);
        assert_ne!(caps.supported_capabilities & JC_CAP_DISK_MONITORING, 0);
        assert_ne!(caps.supported_capabilities & JC_CAP_CLEANUP_TEMP_FILES, 0);

        let os_str = CStr::from_ptr(caps.os_version_string.as_ptr())
            .to_str()
            .expect("OS version string must be valid UTF-8");
        assert!(!os_str.is_empty());

        let ok_str = CStr::from_ptr(jc_status_to_string(JC_OK)).to_str().unwrap();
        assert_eq!(ok_str, "Success");

        // Null free functions are always safe no-ops
        jc_free_scan_result(ptr::null_mut());
        jc_free_app_list_result(ptr::null_mut());
        jc_free_leftover_scan_result(ptr::null_mut());
        jc_free_registry_scan_result(ptr::null_mut());
        jc_free_volume_list(ptr::null_mut());
        jc_free_deep_target_list(ptr::null_mut());
        jc_free_deep_scan_result(ptr::null_mut());
        jc_free_space_analysis_result(ptr::null_mut());
        jc_free_large_file_scan_result(ptr::null_mut());
        jc_free_duplicate_scan_result(ptr::null_mut());

        // All 38 C ABI functions are wired in Parts 1-8; verify Part 8 ABI header validation
        assert_eq!(
            jc_scan_app_registry_leftovers(ptr::null(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        let reg_opts: jc_registry_scan_options_t = jc_registry_scan_options_t {
            struct_size: size_of::<jc_registry_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION + 1,
            ..MaybeUninit::zeroed().assume_init()
        };
        let mut reg_res: *mut jc_registry_scan_result_t = ptr::null_mut();
        assert_eq!(
            jc_scan_app_registry_leftovers(&reg_opts, &mut reg_res),
            JC_ERROR_ABI_MISMATCH
        );
        assert!(reg_res.is_null());
    }
}
