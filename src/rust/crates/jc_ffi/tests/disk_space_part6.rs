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

fn write_filled(path: &Path, len: usize, fill: u8, special: Option<(usize, u8)>) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut data = vec![fill; len];
    if let Some((off, val)) = special
        && off < data.len()
    {
        data[off] = val;
    }
    fs::write(path, data).unwrap();
}

#[test]
fn large_files_toctou_trash_and_sha256_duplicates() {
    let base = std::env::temp_dir().join(format!("jc_rust_ds6_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let large_dir = base.join("large");
    let trash_dir = base.join("trash");
    let dup_dir = base.join("dups");
    fs::create_dir_all(large_dir.join("nested")).unwrap();
    fs::create_dir_all(&trash_dir).unwrap();
    fs::create_dir_all(dup_dir.join("a")).unwrap();
    fs::create_dir_all(dup_dir.join("b")).unwrap();

    unsafe {
        // 1. Large File Scanner + bounded heap + OS protection + TOCTOU + Trash
        let f_small = large_dir.join("small.txt");
        let f_med = large_dir.join("medium.bin");
        let f_vid = large_dir.join("nested").join("movie.mp4");
        let f_iso = large_dir.join("nested").join("archive.iso");
        write_filled(&f_small, 100, b's', None);
        write_filled(&f_med, 1500, b'm', None);
        write_filled(&f_vid, 4096, b'v', None);
        write_filled(&f_iso, 8192, b'i', None);

        let large_c = CString::new(large_dir.to_string_lossy().as_ref()).unwrap();
        let pcnt = AtomicU64::new(0);
        let mut lopts: jc_large_file_scan_options_t = core::mem::zeroed();
        lopts.struct_size = size_of::<jc_large_file_scan_options_t>() as u32;
        lopts.abi_version = JC_CURRENT_ABI_VERSION;
        lopts.roots_csv = large_c.as_ptr();
        lopts.min_size_bytes = 2000;
        lopts.max_results = 10;
        lopts.exclude_os_protected = 1;
        lopts.progress_cb = Some(count_progress);
        lopts.user_data = (&pcnt as *const AtomicU64).cast_mut().cast();

        let mut lres = ptr::null_mut();
        assert_eq!(jc_scan_large_files(&lopts, &mut lres), JC_OK);
        assert_eq!((*lres).item_count, 2);
        assert_eq!((*lres).total_matched_count, 2);
        assert_eq!((*lres).total_matched_bytes, 12288);
        let items = core::slice::from_raw_parts((*lres).items, (*lres).item_count as usize);
        assert_eq!(items[0].size_bytes, 8192);
        assert_eq!(cstr_buf(&items[0].category), "Archives & Images");
        assert_eq!(cstr_buf(&items[1].category), "Videos");
        assert!(pcnt.load(Ordering::Relaxed) >= 1);
        jc_free_large_file_scan_result(lres);

        // Bounded min-heap cap (max_results = 1)
        lopts.max_results = 1;
        let mut bounded = ptr::null_mut();
        assert_eq!(jc_scan_large_files(&lopts, &mut bounded), JC_OK);
        assert_eq!((*bounded).item_count, 1);
        assert_eq!((*bounded).total_matched_count, 2);
        assert_eq!((*(*bounded).items).size_bytes, 8192);
        jc_free_large_file_scan_result(bounded);

        // OS-protected path & TOCTOU size mismatch rejection
        let mut bad_items: [jc_path_clean_item_t; 2] = core::mem::zeroed();
        #[cfg(windows)]
        copy_cstr(
            &mut bad_items[0].full_path,
            r"C:\Windows\System32\notepad.exe",
        );
        #[cfg(not(windows))]
        copy_cstr(&mut bad_items[0].full_path, "/etc/passwd");
        copy_cstr(&mut bad_items[1].full_path, &f_vid.to_string_lossy());
        bad_items[1].expected_size_bytes = 999_999;

        let trash_c = CString::new(trash_dir.to_string_lossy().as_ref()).unwrap();
        let mut popts: jc_path_clean_options_t = core::mem::zeroed();
        popts.struct_size = size_of::<jc_path_clean_options_t>() as u32;
        popts.abi_version = JC_CURRENT_ABI_VERSION;
        popts.item_count = 2;
        popts.items = bad_items.as_ptr();
        popts.delete_mode = JC_DELETE_MODE_TRASH;
        popts.test_trash_dir_override = trash_c.as_ptr();

        let mut report: jc_cleanup_report_t = core::mem::zeroed();
        report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
        report.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_path_cleanup(&popts, &mut report),
            JC_ERROR_PARTIAL_SUCCESS
        );
        assert_eq!(report.deleted_count, 0);
        assert_eq!(report.skipped_count, 2);
        assert!(f_vid.exists());

        // Trash valid archive.iso with allowed_roots fence
        let mut valid_iso: jc_path_clean_item_t = core::mem::zeroed();
        copy_cstr(&mut valid_iso.full_path, &f_iso.to_string_lossy());
        valid_iso.expected_size_bytes = 8192;
        popts.allowed_roots_csv = large_c.as_ptr();
        popts.item_count = 1;
        popts.items = &valid_iso;
        assert_eq!(jc_execute_path_cleanup(&popts, &mut report), JC_OK);
        assert_eq!(report.deleted_count, 1);
        assert_eq!(report.actual_bytes_deleted, 8192);
        assert!(!f_iso.exists());

        // 2. Duplicate Finder: 3-copy match + partial-hash trap + hardlink elimination
        write_filled(&dup_dir.join("copy1.bin"), 5000, b'A', None);
        write_filled(&dup_dir.join("a").join("copy2.bin"), 5000, b'A', None);
        write_filled(&dup_dir.join("b").join("copy3.bin"), 5000, b'A', None);

        // Identical 4 KiB head & tail, differing middle byte -> must NOT falsely match
        write_filled(&dup_dir.join("near1.dat"), 16384, b'P', Some((8192, b'Q')));
        write_filled(&dup_dir.join("near2.dat"), 16384, b'P', Some((8192, b'R')));

        // Hardlink alias pair -> must NOT be counted as reclaimable duplicates
        let hl1 = dup_dir.join("hl_orig.dat");
        let hl2 = dup_dir.join("hl_alias.dat");
        write_filled(&hl1, 6000, b'H', None);
        let _ = fs::hard_link(&hl1, &hl2);

        let dup_c = CString::new(dup_dir.to_string_lossy().as_ref()).unwrap();
        let mut dopts: jc_duplicate_scan_options_t = core::mem::zeroed();
        dopts.struct_size = size_of::<jc_duplicate_scan_options_t>() as u32;
        dopts.abi_version = JC_CURRENT_ABI_VERSION;
        dopts.roots_csv = dup_c.as_ptr();
        dopts.min_size_bytes = 1000;
        dopts.exclude_os_protected = 1;

        let mut dres = ptr::null_mut();
        assert_eq!(jc_scan_duplicate_files(&dopts, &mut dres), JC_OK);
        assert_eq!((*dres).total_duplicate_groups, 1);
        assert_eq!((*dres).item_count, 3);
        assert_eq!((*dres).total_reclaimable_bytes, 10000);

        let dup_items = core::slice::from_raw_parts((*dres).items, (*dres).item_count as usize);
        let first_hash = cstr_buf(&dup_items[0].sha256_hex);
        assert_eq!(first_hash.len(), 64);
        let mut keep_cnt = 0;
        for it in dup_items {
            assert_eq!(cstr_buf(&it.sha256_hex), first_hash);
            if it.suggested_keep == 1 {
                keep_cnt += 1;
            }
        }
        assert_eq!(keep_cnt, 1);
        jc_free_duplicate_scan_result(dres);

        // Pre-cancelled check
        let mut cancel_flag: i32 = 1;
        dopts.cancel_token = &mut cancel_flag;
        let mut cdres = ptr::null_mut();
        assert_eq!(
            jc_scan_duplicate_files(&dopts, &mut cdres),
            JC_ERROR_CANCELLED
        );
        assert_eq!((*cdres).was_cancelled, 1);
        jc_free_duplicate_scan_result(cdres);
    }

    let _ = fs::remove_dir_all(&base);
}
