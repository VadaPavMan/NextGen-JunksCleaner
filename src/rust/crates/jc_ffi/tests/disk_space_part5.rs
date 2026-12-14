use core::ffi::{CStr, c_char, c_void};
use core::mem::size_of;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};
use jc_abi::copy_cstr;
use jc_abi::types::*;
use junkscleaner_native::*;
use std::ffi::CString;
use std::fs;
use std::path::Path;

unsafe extern "C" fn count_progress(
    _files: u64,
    _bytes: u64,
    _path: *const c_char,
    user_data: *mut c_void,
) {
    if !user_data.is_null() {
        // SAFETY: Test passes `&AtomicU64` as opaque `user_data`.
        let cnt = unsafe { &*(user_data as *const AtomicU64) };
        cnt.fetch_add(1, Ordering::Relaxed);
    }
}

fn cstr_buf(buf: &[c_char]) -> String {
    // SAFETY: Fixed C ABI buffers are always null-terminated.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn make_symlink_file(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link).is_ok()
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

#[test]
fn disk_space_part5_volumes_catalog_deep_batch_and_analysis() {
    let base = std::env::temp_dir().join(format!("jc_rust_ds5_{}", std::process::id()));
    let sandbox = base.join("sandbox");
    let canary_dir = base.join("canary");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&sandbox).unwrap();
    fs::create_dir_all(&canary_dir).unwrap();
    let canary_file = canary_dir.join("canary_keep.txt");
    fs::write(&canary_file, vec![b'Z'; 128]).unwrap();

    unsafe {
        // 1. ABI validation, volumes & Deep Cleanup target catalog
        assert_eq!(jc_list_volumes(ptr::null_mut()), JC_ERROR_INVALID_ARGUMENT);
        assert_eq!(
            jc_list_deep_cleanup_targets(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        let mut bad_opts: jc_space_analysis_options_t = core::mem::zeroed();
        bad_opts.struct_size = (size_of::<jc_space_analysis_options_t>() - 4) as u32;
        bad_opts.abi_version = JC_CURRENT_ABI_VERSION;
        let mut bad_res = ptr::null_mut();
        assert_eq!(
            jc_analyze_disk_space(&bad_opts, &mut bad_res),
            JC_ERROR_INVALID_ARGUMENT
        );

        bad_opts.struct_size = size_of::<jc_space_analysis_options_t>() as u32;
        bad_opts.abi_version = 0xDEAD_BEEF;
        assert_eq!(
            jc_analyze_disk_space(&bad_opts, &mut bad_res),
            JC_ERROR_ABI_MISMATCH
        );

        let mut vols = ptr::null_mut();
        assert_eq!(jc_list_volumes(&mut vols), JC_OK);
        assert!(!vols.is_null());
        assert!((*vols).count >= 1);
        jc_free_volume_list(vols);

        let mut tgts = ptr::null_mut();
        assert_eq!(jc_list_deep_cleanup_targets(&mut tgts), JC_OK);
        assert!(!tgts.is_null());
        let tgt_slice = core::slice::from_raw_parts((*tgts).targets, (*tgts).count as usize);
        let ids: Vec<String> = tgt_slice.iter().map(|t| cstr_buf(&t.target_id)).collect();
        assert!(ids.iter().any(|id| id == "user_temp"));
        assert!(ids.iter().any(|id| id == "browser_cache"));
        assert!(ids.iter().any(|id| id == "recycle_bin"));
        jc_free_deep_target_list(tgts);

        // 2. Deep Cleanup sandbox (excludes .db & symlink, enforces canonical root fence)
        let deep_dir = sandbox.join("deep");
        fs::create_dir_all(deep_dir.join("nested")).unwrap();
        let f_tmp = deep_dir.join("a.tmp");
        let f_log = deep_dir.join("nested").join("b.log");
        let f_db = deep_dir.join("cache.db");
        fs::write(&f_tmp, vec![b'T'; 300]).unwrap();
        fs::write(&f_log, vec![b'L'; 450]).unwrap();
        fs::write(&f_db, vec![b'D'; 500]).unwrap();
        let _ = make_symlink_file(&canary_file, &deep_dir.join("sym_escape.tmp"));

        let deep_c = CString::new(deep_dir.to_string_lossy().as_ref()).unwrap();
        let mut sopts: jc_deep_scan_options_t = core::mem::zeroed();
        sopts.struct_size = size_of::<jc_deep_scan_options_t>() as u32;
        sopts.abi_version = JC_CURRENT_ABI_VERSION;
        sopts.test_root_override = deep_c.as_ptr();
        sopts.max_depth = 5;

        let mut sres = ptr::null_mut();
        assert_eq!(jc_scan_deep_cleanup(&sopts, &mut sres), JC_OK);
        assert_eq!((*sres).item_count, 2);
        assert_eq!((*sres).total_estimated_bytes, 750);

        let mut rogue: jc_deep_cleanup_item_t = core::mem::zeroed();
        copy_cstr(&mut rogue.target_id, "user_temp");
        copy_cstr(&mut rogue.full_path, &canary_file.to_string_lossy());
        copy_cstr(&mut rogue.approved_root, &deep_dir.to_string_lossy());
        rogue.size_bytes = 128;

        let mut report: jc_cleanup_report_t = core::mem::zeroed();
        report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        report.abi_version = JC_CURRENT_ABI_VERSION;

        let mut esc_opts: jc_deep_clean_options_t = core::mem::zeroed();
        esc_opts.struct_size = size_of::<jc_deep_clean_options_t>() as u32;
        esc_opts.abi_version = JC_CURRENT_ABI_VERSION;
        esc_opts.test_root_override = deep_c.as_ptr();
        esc_opts.item_count = 1;
        esc_opts.items = &rogue;
        esc_opts.delete_mode = JC_DELETE_MODE_PERMANENT;
        assert_eq!(
            jc_execute_deep_cleanup(&esc_opts, &mut report),
            JC_ERROR_PARTIAL_SUCCESS
        );
        assert_eq!(report.deleted_count, 0);
        assert_eq!(report.skipped_count, 1);
        assert!(canary_file.exists());

        let mut copts: jc_deep_clean_options_t = core::mem::zeroed();
        copts.struct_size = size_of::<jc_deep_clean_options_t>() as u32;
        copts.abi_version = JC_CURRENT_ABI_VERSION;
        copts.test_root_override = deep_c.as_ptr();
        copts.item_count = (*sres).item_count;
        copts.items = (*sres).items;
        copts.is_dry_run = 1;
        copts.delete_mode = JC_DELETE_MODE_PERMANENT;
        assert_eq!(jc_execute_deep_cleanup(&copts, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 2);
        assert!(f_tmp.exists());

        copts.is_dry_run = 0;
        assert_eq!(jc_execute_deep_cleanup(&copts, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 2);
        assert_eq!(report.actual_bytes_deleted, 750);
        assert!(!f_tmp.exists() && !f_log.exists());
        assert!(f_db.exists() && canary_file.exists());

        let mut cancel_flag: i32 = 1;
        sopts.cancel_token = &mut cancel_flag;
        let mut cres = ptr::null_mut();
        assert_eq!(jc_scan_deep_cleanup(&sopts, &mut cres), JC_ERROR_CANCELLED);
        assert_eq!((*cres).was_cancelled, 1);
        jc_free_deep_scan_result(cres);
        jc_free_deep_scan_result(sres);

        // 3. Disk Space Analysis rollup, categories, symlink skip, progress & cancellation
        let space_dir = sandbox.join("space");
        fs::create_dir_all(space_dir.join("dir_a").join("sub")).unwrap();
        fs::create_dir_all(space_dir.join("dir_b")).unwrap();
        fs::write(
            space_dir.join("dir_a").join("sub").join("clip.mp4"),
            vec![b'V'; 6000],
        )
        .unwrap();
        fs::write(space_dir.join("dir_b").join("notes.pdf"), vec![b'D'; 2000]).unwrap();
        fs::write(space_dir.join("root.zip"), vec![b'Z'; 1000]).unwrap();
        let _ = make_symlink_file(&canary_file, &space_dir.join("sym_out"));

        let space_c = CString::new(space_dir.to_string_lossy().as_ref()).unwrap();
        let prog_calls = AtomicU64::new(0);
        let mut aopts: jc_space_analysis_options_t = core::mem::zeroed();
        aopts.struct_size = size_of::<jc_space_analysis_options_t>() as u32;
        aopts.abi_version = JC_CURRENT_ABI_VERSION;
        aopts.root_path = space_c.as_ptr();
        aopts.max_depth = 2;
        aopts.max_nodes = 100;
        aopts.skip_os_protected_subtrees = 1;
        aopts.progress_cb = Some(count_progress);
        aopts.user_data = (&prog_calls as *const AtomicU64).cast_mut().cast();

        let mut ares = ptr::null_mut();
        assert_eq!(jc_analyze_disk_space(&aopts, &mut ares), JC_OK);
        assert_eq!((*ares).total_scanned_bytes, 9000);
        assert_eq!((*ares).total_files_scanned, 3);
        assert_eq!((*ares).category_count, 3);
        assert!(prog_calls.load(Ordering::Relaxed) >= 1);

        let nodes = core::slice::from_raw_parts((*ares).nodes, (*ares).node_count as usize);
        let dir_a = nodes
            .iter()
            .find(|n| cstr_buf(&n.name) == "dir_a")
            .expect("dir_a present");
        assert_eq!(dir_a.size_bytes, 6000);
        jc_free_space_analysis_result(ares);

        let mut cancel_ana: i32 = 1;
        aopts.cancel_token = &mut cancel_ana;
        let mut cares = ptr::null_mut();
        assert_eq!(
            jc_analyze_disk_space(&aopts, &mut cares),
            JC_ERROR_CANCELLED
        );
        jc_free_space_analysis_result(cares);

        // 4. Batched 75-file Trash cleanup (> 64 boundary) & dot-dot escape rejection
        let batch_dir = sandbox.join("batch_deep");
        let batch_trash = sandbox.join("batch_trash");
        fs::create_dir_all(batch_dir.join("sub")).unwrap();
        fs::create_dir_all(&batch_trash).unwrap();

        for idx in 0..75u32 {
            fs::write(
                batch_dir.join("sub").join(format!("tmp_{idx}.tmp")),
                vec![b'A' + (idx % 26) as u8; 64],
            )
            .unwrap();
        }
        let batch_c = CString::new(batch_dir.to_string_lossy().as_ref()).unwrap();
        let trash_c = CString::new(batch_trash.to_string_lossy().as_ref()).unwrap();

        let mut bsopts: jc_deep_scan_options_t = core::mem::zeroed();
        bsopts.struct_size = size_of::<jc_deep_scan_options_t>() as u32;
        bsopts.abi_version = JC_CURRENT_ABI_VERSION;
        bsopts.test_root_override = batch_c.as_ptr();
        let mut bsres = ptr::null_mut();
        assert_eq!(jc_scan_deep_cleanup(&bsopts, &mut bsres), JC_OK);
        assert_eq!((*bsres).item_count, 75);

        let mut trav: jc_deep_cleanup_item_t = core::mem::zeroed();
        copy_cstr(&mut trav.target_id, "user_temp");
        let esc_path = batch_dir
            .join("..")
            .join("..")
            .join("canary")
            .join("canary_keep.txt");
        copy_cstr(&mut trav.full_path, &esc_path.to_string_lossy());

        let mut trav_opts: jc_deep_clean_options_t = core::mem::zeroed();
        trav_opts.struct_size = size_of::<jc_deep_clean_options_t>() as u32;
        trav_opts.abi_version = JC_CURRENT_ABI_VERSION;
        trav_opts.test_root_override = batch_c.as_ptr();
        trav_opts.test_trash_dir_override = trash_c.as_ptr();
        trav_opts.item_count = 1;
        trav_opts.items = &trav;
        trav_opts.delete_mode = JC_DELETE_MODE_TRASH;
        assert_eq!(
            jc_execute_deep_cleanup(&trav_opts, &mut report),
            JC_ERROR_PARTIAL_SUCCESS
        );
        assert_eq!(report.deleted_count, 0);
        assert_eq!(report.skipped_count, 1);
        assert!(canary_file.exists());

        let mut bcopts: jc_deep_clean_options_t = core::mem::zeroed();
        bcopts.struct_size = size_of::<jc_deep_clean_options_t>() as u32;
        bcopts.abi_version = JC_CURRENT_ABI_VERSION;
        bcopts.test_root_override = batch_c.as_ptr();
        bcopts.test_trash_dir_override = trash_c.as_ptr();
        bcopts.item_count = (*bsres).item_count;
        bcopts.items = (*bsres).items;
        bcopts.delete_mode = JC_DELETE_MODE_TRASH;
        assert_eq!(jc_execute_deep_cleanup(&bcopts, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 75);
        assert_eq!(report.actual_bytes_deleted, 75 * 64);
        for idx in 0..75u32 {
            assert!(
                !batch_dir
                    .join("sub")
                    .join(format!("tmp_{idx}.tmp"))
                    .exists()
            );
        }
        jc_free_deep_scan_result(bsres);
    }

    let _ = fs::remove_dir_all(&base);
}
