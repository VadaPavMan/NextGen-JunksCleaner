#[cfg(windows)]
use core::ffi::{CStr, c_char};
use core::mem::{MaybeUninit, size_of};
use core::ptr;
#[cfg(windows)]
use std::ffi::CString;
#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::PathBuf;

#[cfg(windows)]
use jc_abi::ffi::copy_cstr;
use jc_abi::types::*;
use junkscleaner_native::*;

#[cfg(windows)]
struct TempDirGuard(PathBuf);

#[cfg(windows)]
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let mut dir = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        dir.push(format!("{prefix}_{pid}_{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create isolated temp workspace");
        Self(dir)
    }
}

#[cfg(windows)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
fn cstr_buf_to_str(buf: &[c_char]) -> &str {
    // SAFETY: C ABI guarantees fixed char buffers are NUL-terminated UTF-8.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_str()
        .unwrap_or("")
}

#[test]
fn uninstaller_part8_abi_guards() {
    unsafe {
        let mut lres: *mut jc_leftover_scan_result_t = ptr::null_mut();
        assert_eq!(
            jc_scan_app_leftovers(ptr::null(), &mut lres),
            JC_ERROR_INVALID_ARGUMENT
        );

        let mut report: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        report.abi_version = JC_CURRENT_ABI_VERSION;

        let bad_lclean = jc_leftover_clean_options_t {
            struct_size: size_of::<jc_leftover_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            item_count: 1,
            is_dry_run: 0,
            remove_empty_dirs: 0,
            reserved: 0,
            items: ptr::null(),
            cancel_token: ptr::null_mut(),
        };
        assert_eq!(
            jc_execute_leftover_cleanup(&bad_lclean, &mut report),
            JC_ERROR_INVALID_ARGUMENT
        );

        let mut rres: *mut jc_registry_scan_result_t = ptr::null_mut();
        assert_eq!(
            jc_scan_app_registry_leftovers(ptr::null(), &mut rres),
            JC_ERROR_INVALID_ARGUMENT
        );

        let bad_rclean = jc_registry_clean_options_t {
            struct_size: size_of::<jc_registry_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            item_count: 1,
            is_dry_run: 0,
            items: ptr::null(),
            test_reg_root_override: ptr::null(),
            cancel_token: ptr::null_mut(),
        };
        assert_eq!(
            jc_execute_registry_cleanup(&bad_rclean, &mut report),
            JC_ERROR_INVALID_ARGUMENT
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn uninstaller_part8_linux_returns_explicit_unsupported() {
    unsafe {
        let lopts = jc_leftover_scan_options_t {
            struct_size: size_of::<jc_leftover_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            app_name: c"SampleApp".as_ptr(),
            ..MaybeUninit::zeroed().assume_init()
        };
        let mut lres: *mut jc_leftover_scan_result_t = ptr::null_mut();
        assert_eq!(
            jc_scan_app_leftovers(&lopts, &mut lres),
            JC_ERROR_UNSUPPORTED
        );

        let lclean = jc_leftover_clean_options_t {
            struct_size: size_of::<jc_leftover_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            ..MaybeUninit::zeroed().assume_init()
        };
        let mut rep: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        rep.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        rep.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_leftover_cleanup(&lclean, &mut rep),
            JC_ERROR_UNSUPPORTED
        );

        let ropts = jc_registry_scan_options_t {
            struct_size: size_of::<jc_registry_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            app_name: c"SampleApp".as_ptr(),
            ..MaybeUninit::zeroed().assume_init()
        };
        let mut rres: *mut jc_registry_scan_result_t = ptr::null_mut();
        assert_eq!(
            jc_scan_app_registry_leftovers(&ropts, &mut rres),
            JC_ERROR_UNSUPPORTED
        );

        let rclean = jc_registry_clean_options_t {
            struct_size: size_of::<jc_registry_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            ..MaybeUninit::zeroed().assume_init()
        };
        assert_eq!(
            jc_execute_registry_cleanup(&rclean, &mut rep),
            JC_ERROR_UNSUPPORTED
        );
    }
}

#[cfg(windows)]
#[test]
fn uninstaller_part8_store_enumeration_and_leftover_safety() {
    let ws = TempDirGuard::new("jc_rust_uninst_p8");
    let install_dir = ws.0.join("ProgramRoot").join("TestSampleApp");
    let search_root = ws.0.join("SearchRoot");
    let leftover_app_dir = search_root.join("TestSampleApp");
    let unrelated_app_dir = search_root.join("UnrelatedApp");
    let generic_dir = search_root.join("Microsoft");
    let external_dir = ws.0.join("External");
    let reg_sandbox = ws.0.join("RegSandbox");

    fs::create_dir_all(install_dir.join("bin")).unwrap();
    fs::create_dir_all(leftover_app_dir.join("logs")).unwrap();
    fs::create_dir_all(&unrelated_app_dir).unwrap();
    fs::create_dir_all(&generic_dir).unwrap();
    fs::create_dir_all(&external_dir).unwrap();
    fs::create_dir_all(
        reg_sandbox
            .join("Acme Software")
            .join("TestSampleApp")
            .join("Config"),
    )
    .unwrap();
    fs::create_dir_all(reg_sandbox.join("TestSampleApp").join("Settings")).unwrap();
    fs::create_dir_all(reg_sandbox.join("Uninstall").join("TestSampleApp")).unwrap();
    fs::create_dir_all(reg_sandbox.join("UnrelatedVendor").join("KeepProduct")).unwrap();

    let canary = external_dir.join("canary.txt");
    let keep_other = unrelated_app_dir.join("keep.dat");
    let keep_generic = generic_dir.join("system.dat");
    let bin_file = install_dir.join("bin").join("app.dll");
    let cache_file = leftover_app_dir.join("logs").join("trace.log");

    fs::write(&canary, b"DO_NOT_DELETE").unwrap();
    fs::write(&keep_other, b"KEEP_UNRELATED").unwrap();
    fs::write(&keep_generic, b"KEEP_GENERIC").unwrap();
    fs::write(&bin_file, b"123456").unwrap();
    fs::write(&cache_file, b"1234567890").unwrap();

    unsafe {
        // 1. Live Store AppX enumeration smoke check
        let opts_live = jc_app_list_options_t {
            struct_size: size_of::<jc_app_list_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            include_system_components: 0,
            calculate_missing_sizes: 0,
            test_root_override: ptr::null(),
        };
        let mut live_res: *mut jc_app_list_result_t = ptr::null_mut();
        assert_eq!(jc_list_installed_apps(&opts_live, &mut live_res), JC_OK);
        assert!(!live_res.is_null());
        if (*live_res).app_count > 0 {
            let apps = std::slice::from_raw_parts((*live_res).apps, (*live_res).app_count as usize);
            for a in apps.iter().filter(|a| a.is_store_app != 0) {
                assert_eq!(a.installer_type, JC_INSTALLER_APPX);
                assert_eq!(a.hive, JC_HIVE_APPX);
                assert_eq!(a.can_uninstall, 1);
                assert!(!cstr_buf_to_str(&a.package_full_name).is_empty());
            }
        }
        jc_free_app_list_result(live_res);

        // 2. Store removal cooperative cancel check (no real package mutated)
        let mut store_cancel: i32 = 1;
        let uopts_store = jc_uninstall_options_t {
            struct_size: size_of::<jc_uninstall_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            uninstall_command: ptr::null(),
            package_full_name: c"Contoso.SampleNotes_1.0.0.0_x64__8wekyb3d8bbwe".as_ptr(),
            wait_for_children: 1,
            timeout_ms: 5000,
            cancel_token: &mut store_cancel,
        };
        let mut ures_store: jc_uninstall_result_t = MaybeUninit::zeroed().assume_init();
        ures_store.struct_size = size_of::<jc_uninstall_result_t>() as u32;
        ures_store.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_run_app_uninstaller(&uopts_store, &mut ures_store),
            JC_ERROR_CANCELLED
        );
        assert_eq!(ures_store.launched, 1);
        assert_eq!(ures_store.was_cancelled, 1);

        // 3. Leftover file scan, generic-token protection, dry-run, spoof check & cleanup
        let inst_c = CString::new(install_dir.to_string_lossy().as_bytes()).unwrap();
        let sr_c = CString::new(search_root.to_string_lossy().as_bytes()).unwrap();

        let scan_opts = jc_leftover_scan_options_t {
            struct_size: size_of::<jc_leftover_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            app_name: c"TestSampleApp".as_ptr(),
            publisher: c"Acme Software".as_ptr(),
            install_location: inst_c.as_ptr(),
            test_roots_override: sr_c.as_ptr(),
            max_depth: 6,
            reserved: 0,
            cancel_token: ptr::null_mut(),
        };
        let mut lres: *mut jc_leftover_scan_result_t = ptr::null_mut();
        assert_eq!(jc_scan_app_leftovers(&scan_opts, &mut lres), JC_OK);
        assert!(!lres.is_null());
        assert_eq!((*lres).item_count, 2);
        assert_eq!((*lres).total_estimated_bytes, 16);

        // Pre-set cancel returns JC_ERROR_CANCELLED cleanly
        let mut cancel_scan: i32 = 1;
        let scan_cancel_opts = jc_leftover_scan_options_t {
            cancel_token: &mut cancel_scan,
            ..scan_opts
        };
        let mut lres_cancel: *mut jc_leftover_scan_result_t = ptr::null_mut();
        assert_eq!(
            jc_scan_app_leftovers(&scan_cancel_opts, &mut lres_cancel),
            JC_ERROR_CANCELLED
        );
        assert!(!lres_cancel.is_null());
        assert_eq!((*lres_cancel).was_cancelled, 1);
        jc_free_leftover_scan_result(lres_cancel);

        // Dry-run preserves files
        let mut report: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        report.abi_version = JC_CURRENT_ABI_VERSION;
        let dry_clean = jc_leftover_clean_options_t {
            struct_size: size_of::<jc_leftover_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            item_count: (*lres).item_count,
            is_dry_run: 1,
            remove_empty_dirs: 1,
            reserved: 0,
            items: (*lres).items,
            cancel_token: ptr::null_mut(),
        };
        assert_eq!(jc_execute_leftover_cleanup(&dry_clean, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 2);
        assert!(bin_file.exists() && cache_file.exists());

        // Adversarial spoofed approved_root skipped cleanly
        let mut spoof: jc_leftover_item_t = MaybeUninit::zeroed().assume_init();
        copy_cstr(&mut spoof.full_path, &canary.to_string_lossy());
        copy_cstr(&mut spoof.approved_root, r"C:\Windows\System32");
        spoof.category = JC_LEFTOVER_INSTALL_DIR;
        let bad_clean = jc_leftover_clean_options_t {
            item_count: 1,
            is_dry_run: 0,
            items: &spoof,
            ..dry_clean
        };
        let mut bad_rep: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        bad_rep.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        bad_rep.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_leftover_cleanup(&bad_clean, &mut bad_rep),
            JC_ERROR_PARTIAL_SUCCESS
        );
        assert_eq!(bad_rep.skipped_count, 1);
        assert!(canary.exists());

        // Confirmed cleanup deletes leftovers and prunes empty app dirs
        let real_clean = jc_leftover_clean_options_t {
            is_dry_run: 0,
            ..dry_clean
        };
        assert_eq!(jc_execute_leftover_cleanup(&real_clean, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 2);
        assert_eq!(report.actual_bytes_deleted, 16);
        assert!(!bin_file.exists() && !cache_file.exists());
        assert!(!leftover_app_dir.exists());
        assert!(keep_other.exists());
        assert!(keep_generic.exists());
        assert!(canary.exists());
        jc_free_leftover_scan_result(lres);

        // Generic app token "Microsoft" must NOT scan or delete `SearchRoot\Microsoft`
        let generic_opts = jc_leftover_scan_options_t {
            app_name: c"Microsoft".as_ptr(),
            publisher: c"Microsoft".as_ptr(),
            install_location: ptr::null(),
            test_roots_override: sr_c.as_ptr(),
            max_depth: 6,
            reserved: 0,
            cancel_token: ptr::null_mut(),
            struct_size: size_of::<jc_leftover_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
        };
        let mut lres_gen: *mut jc_leftover_scan_result_t = ptr::null_mut();
        assert_eq!(jc_scan_app_leftovers(&generic_opts, &mut lres_gen), JC_OK);
        assert_eq!((*lres_gen).item_count, 0);
        assert!(keep_generic.exists());
        jc_free_leftover_scan_result(lres_gen);

        // 4. Registry leftover sandbox scan, dry-run, OS blocklist & cleanup
        let reg_c = CString::new(reg_sandbox.to_string_lossy().as_bytes()).unwrap();
        let fake_uninst = reg_sandbox.join("Uninstall").join("TestSampleApp");
        let fake_uninst_c = CString::new(fake_uninst.to_string_lossy().as_bytes()).unwrap();

        let rscan = jc_registry_scan_options_t {
            struct_size: size_of::<jc_registry_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            app_name: c"TestSampleApp".as_ptr(),
            publisher: c"Acme Software".as_ptr(),
            install_location: ptr::null(),
            registry_key_path: fake_uninst_c.as_ptr(),
            product_code: ptr::null(),
            source_hive: JC_HIVE_HKCU,
            is_force_removal: 1,
            test_reg_root_override: reg_c.as_ptr(),
            cancel_token: ptr::null_mut(),
        };
        let mut rres: *mut jc_registry_scan_result_t = ptr::null_mut();
        assert_eq!(jc_scan_app_registry_leftovers(&rscan, &mut rres), JC_OK);
        assert!(!rres.is_null());
        assert_eq!((*rres).item_count, 3);
        let ritems = std::slice::from_raw_parts((*rres).items, (*rres).item_count as usize);
        assert!(
            ritems
                .iter()
                .all(|it| !cstr_buf_to_str(&it.key_path).contains("UnrelatedVendor"))
        );

        let dry_rclean = jc_registry_clean_options_t {
            struct_size: size_of::<jc_registry_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            item_count: (*rres).item_count,
            is_dry_run: 1,
            items: (*rres).items,
            test_reg_root_override: reg_c.as_ptr(),
            cancel_token: ptr::null_mut(),
        };
        let mut dry_rrep: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        dry_rrep.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        dry_rrep.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_registry_cleanup(&dry_rclean, &mut dry_rrep),
            JC_OK
        );
        assert_eq!(dry_rrep.deleted_count, 3);
        assert!(
            reg_sandbox
                .join("Acme Software")
                .join("TestSampleApp")
                .join("Config")
                .exists()
        );

        // Production allow-list rejects protected Windows Run key
        let mut spoof_reg: jc_registry_leftover_item_t = MaybeUninit::zeroed().assume_init();
        spoof_reg.hive = JC_REG_HIVE_HKLM_64;
        copy_cstr(
            &mut spoof_reg.key_path,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        );
        let bad_rclean = jc_registry_clean_options_t {
            struct_size: size_of::<jc_registry_clean_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            item_count: 1,
            is_dry_run: 0,
            items: &spoof_reg,
            test_reg_root_override: ptr::null(),
            cancel_token: ptr::null_mut(),
        };
        let mut bad_rrep: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        bad_rrep.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        bad_rrep.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_registry_cleanup(&bad_rclean, &mut bad_rrep),
            JC_ERROR_PARTIAL_SUCCESS
        );
        assert_eq!(bad_rrep.skipped_count, 1);

        let real_rclean = jc_registry_clean_options_t {
            is_dry_run: 0,
            ..dry_rclean
        };
        let mut real_rrep: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        real_rrep.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        real_rrep.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_registry_cleanup(&real_rclean, &mut real_rrep),
            JC_OK
        );
        assert_eq!(real_rrep.deleted_count, 3);
        assert_eq!(real_rrep.failed_count, 0);
        assert!(
            !reg_sandbox
                .join("Acme Software")
                .join("TestSampleApp")
                .exists()
        );
        assert!(!reg_sandbox.join("TestSampleApp").exists());
        assert!(!reg_sandbox.join("Uninstall").join("TestSampleApp").exists());
        assert!(
            reg_sandbox
                .join("UnrelatedVendor")
                .join("KeepProduct")
                .exists()
        );
        jc_free_registry_scan_result(rres);
    }
}
