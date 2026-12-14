use core::ffi::c_char;
use core::mem::{MaybeUninit, size_of};
use core::ptr;
use jc_abi::copy_cstr;
use jc_abi::types::*;
use jc_core::path_safety::{
    is_safe_cleanup_root, platform_quick_clean_targets, validate_relative_path,
};
use junkscleaner_native::*;
use std::ffi::CString;
#[cfg(windows)]
use std::fs::OpenOptions;
use std::fs::{self};
#[cfg(windows)]
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn mkdirp(p: &std::path::Path) {
    fs::create_dir_all(p).unwrap();
}

#[test]
fn safe_cleanup_end_to_end_adversarial_locking_and_cancel() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("jc_rust_safe_clean_{stamp}"));
    let test_root = base.join("sandbox");
    let ext_dir = base.join("canary_ext");
    mkdirp(&test_root.join("subdir"));
    mkdirp(&ext_dir);

    let canary_file = ext_dir.join("canary_keep.txt");
    fs::write(&canary_file, b"CANARY_DATA_DO_NOT_DELETE").unwrap();

    let f1 = test_root.join("temp1.tmp");
    let f2 = test_root.join("subdir").join("temp2.log");
    let f_db = test_root.join("cache.db");
    let f_ini = test_root.join("layout.ini");
    fs::write(&f1, b"1234567890").unwrap(); // 10 bytes
    fs::write(&f2, b"abcdefghij12345").unwrap(); // 15 bytes
    fs::write(&f_db, b"SQLITE_HEADER").unwrap();
    fs::write(&f_ini, b"[ShellClassInfo]").unwrap();

    // Symlink inside sandbox pointing outside (best-effort on Windows without Developer Mode)
    #[cfg(windows)]
    let _ = std::os::windows::fs::symlink_file(&canary_file, test_root.join("sym_escape.tmp"));
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(&canary_file, test_root.join("sym_escape.tmp"));

    let c_root = CString::new(test_root.to_string_lossy().as_ref()).unwrap();

    unsafe {
        // 1. Scan sandbox
        let scan_opts = jc_scan_options_t {
            struct_size: size_of::<jc_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            custom_root_override: c_root.as_ptr(),
            min_age_seconds: 0,
            max_depth: 3,
        };
        let mut res_ptr: *mut jc_scan_result_t = ptr::null_mut();
        assert_eq!(jc_scan_cleanup_targets(&scan_opts, &mut res_ptr), JC_OK);
        assert!(!res_ptr.is_null());

        let res = &*res_ptr;
        assert_eq!(res.item_count, 2);
        assert_eq!(res.total_candidates_count, 2);
        assert_eq!(res.total_estimated_bytes, 25);

        // 2. Dry run keeps files intact
        let mut report: jc_cleanup_report_t = MaybeUninit::zeroed().assume_init();
        report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        report.abi_version = JC_CURRENT_ABI_VERSION;

        let mut clean_opts = jc_cleanup_options_t {
            struct_size: size_of::<jc_cleanup_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            custom_root_override: c_root.as_ptr(),
            item_count: res.item_count,
            is_dry_run: 1,
            items: res.items,
            cancel_token: ptr::null(),
        };
        assert_eq!(jc_execute_cleanup(&clean_opts, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 2);
        assert_eq!(report.actual_bytes_deleted, 25);
        assert!(f1.exists() && f2.exists());

        // 3. Path traversal / absolute override / unknown target_id must be skipped cleanly
        let mut evil_items: [jc_cleanup_item_t; 3] = MaybeUninit::zeroed().assume_init();
        for it in &mut evil_items {
            copy_cstr(&mut it.target_id, "user_temp");
        }
        copy_cstr(
            &mut evil_items[0].relative_path,
            "../canary_ext/canary_keep.txt",
        );
        copy_cstr(
            &mut evil_items[1].relative_path,
            canary_file.to_str().unwrap(),
        );
        copy_cstr(&mut evil_items[2].target_id, "bogus_target");
        copy_cstr(&mut evil_items[2].relative_path, "temp1.tmp");

        let attack_opts = jc_cleanup_options_t {
            struct_size: size_of::<jc_cleanup_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            custom_root_override: c_root.as_ptr(),
            item_count: 3,
            is_dry_run: 0,
            items: evil_items.as_ptr(),
            cancel_token: ptr::null(),
        };
        assert_eq!(
            jc_execute_cleanup(&attack_opts, &mut report),
            JC_ERROR_PARTIAL_SUCCESS
        );
        assert_eq!(report.deleted_count, 0);
        assert_eq!(report.skipped_count, 3);
        assert!(canary_file.exists());

        // 4. Real deletion removes temp1 & temp2 while leaving db, ini & canary intact
        clean_opts.is_dry_run = 0;
        assert_eq!(jc_execute_cleanup(&clean_opts, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 2);
        assert_eq!(report.actual_bytes_deleted, 25);
        assert!(!f1.exists() && !f2.exists());
        assert!(f_db.exists() && f_ini.exists() && canary_file.exists());

        // 5. Exclusive locked file is skipped on Windows rather than failing/force-closing
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let locked_path = test_root.join("in_use.tmp");
            fs::write(&locked_path, b"LOCKED").unwrap();
            let _guard = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&locked_path)
                .unwrap();

            let mut locked_item: jc_cleanup_item_t = MaybeUninit::zeroed().assume_init();
            copy_cstr(&mut locked_item.target_id, "user_temp");
            copy_cstr(&mut locked_item.relative_path, "in_use.tmp");
            locked_item.size_bytes = 6;

            let lock_opts = jc_cleanup_options_t {
                struct_size: size_of::<jc_cleanup_options_t>() as u32,
                abi_version: JC_CURRENT_ABI_VERSION,
                custom_root_override: c_root.as_ptr(),
                item_count: 1,
                is_dry_run: 0,
                items: &locked_item,
                cancel_token: ptr::null(),
            };
            assert_eq!(
                jc_execute_cleanup(&lock_opts, &mut report),
                JC_ERROR_PARTIAL_SUCCESS
            );
            assert_eq!(report.skipped_count, 1);
            assert_eq!(report.deleted_count, 0);
            assert!(locked_path.exists());
        }

        // 6. Cooperative cancellation stops immediately
        let cancel_flag: i32 = 1;
        clean_opts.cancel_token = &cancel_flag;
        assert_eq!(
            jc_execute_cleanup(&clean_opts, &mut report),
            JC_ERROR_CANCELLED
        );
        assert_eq!(report.was_cancelled, 1);

        jc_free_scan_result(res_ptr);
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn dangerous_os_and_profile_roots_are_rejected() {
    #[cfg(windows)]
    {
        assert!(!is_safe_cleanup_root(std::path::Path::new(r"C:\")));
        assert!(!is_safe_cleanup_root(std::path::Path::new(r"C:\Windows")));
        assert!(!is_safe_cleanup_root(std::path::Path::new(
            r"C:\Windows\System32"
        )));
        if let Some(prof) = std::env::var_os("USERPROFILE") {
            let p = PathBuf::from(prof);
            assert!(!is_safe_cleanup_root(&p));
            assert!(!is_safe_cleanup_root(&p.join("Downloads")));
            assert!(!is_safe_cleanup_root(&p.join("Documents")));
        }

        let c_win = CString::new(r"C:\Windows").unwrap();
        let scan_opts = jc_scan_options_t {
            struct_size: size_of::<jc_scan_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            custom_root_override: c_win.as_ptr(),
            min_age_seconds: 0,
            max_depth: 2,
        };
        let mut out: *mut jc_scan_result_t = ptr::null_mut();
        assert_eq!(
            unsafe { jc_scan_cleanup_targets(&scan_opts, &mut out) },
            JC_ERROR_INVALID_ARGUMENT
        );
        assert!(out.is_null());
    }

    #[cfg(target_os = "linux")]
    {
        assert!(!is_safe_cleanup_root(std::path::Path::new("/")));
        assert!(!is_safe_cleanup_root(std::path::Path::new("/etc")));
        assert!(!is_safe_cleanup_root(std::path::Path::new("/usr")));
    }

    assert!(validate_relative_path("../secret.txt").is_none());
    assert!(validate_relative_path(r"..\secret.txt").is_none());
    assert!(validate_relative_path("/etc/passwd").is_none());
    assert!(validate_relative_path(r"C:\Windows\win.ini").is_none());
    assert!(validate_relative_path("sub/cache.tmp").is_some());

    // CLI-parity Quick Cleaner catalog always resolves at least user_temp
    let targets = platform_quick_clean_targets();
    assert!(targets.iter().any(|(id, _, _, _)| *id == "user_temp"));
    let _ = core::mem::size_of::<c_char>();
}
