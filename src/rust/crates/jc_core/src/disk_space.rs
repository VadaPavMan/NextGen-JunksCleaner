//! Core Disk Space engine: volume catalog, multi-target Deep Cleanup scanner/executor,
//! CanonicalRootFence with memoized reparse checks, batched Trash flush, and Disk Space Analyzer.

use crate::path_safety::{is_linux_runtime_protected_name, normalize_cmp_path, weakly_canonical};
use core::cmp::{Ordering, Reverse};
use core::ffi::{CStr, c_char, c_void};
use core::mem::size_of;
use core::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use jc_abi::disk_model::{DeepTargetSpec, DiskDirEntry, FileStatInfo};
use jc_abi::types::*;
use jc_abi::{alloc_c_array, cancel_requested, copy_cstr, into_raw_box};
use sha2::{Digest, Sha256};
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use jc_platform_windows::disk as plat_disk;

#[cfg(target_os = "linux")]
use jc_platform_linux::disk as plat_disk;

#[cfg(not(any(windows, target_os = "linux")))]
mod plat_disk {
    use jc_abi::disk_model::{DeepTargetSpec, FileStatInfo};
    use jc_abi::types::jc_volume_info_t;
    use std::path::{Path, PathBuf};

    pub fn enumerate_volumes() -> Vec<jc_volume_info_t> {
        Vec::new()
    }
    pub fn get_default_analysis_root() -> PathBuf {
        PathBuf::from("/")
    }
    pub fn enumerate_directory(
        _dir: &Path,
        _check_dev: bool,
        _expected_dev: u64,
        out: &mut Vec<DiskDirEntry>,
        _pd: Option<&mut bool>,
    ) -> bool {
        out.clear();
        false
    }
    pub fn get_file_identity(_p: &Path) -> Option<(u64, u64, u64)> {
        None
    }
    pub fn get_file_stats(_p: &Path) -> Option<FileStatInfo> {
        None
    }
    pub fn is_file_locked(_p: &Path) -> bool {
        true
    }
    pub fn is_root_or_home_directory(_p: &Path) -> bool {
        true
    }
    pub fn has_reparse_point_component(_p: &Path) -> bool {
        true
    }
    pub fn is_protected_system_subtree(_p: &Path) -> bool {
        true
    }
    pub fn is_protected_system_path(_p: &Path) -> bool {
        true
    }
    pub fn is_protected_leaf_file(_p: &Path, _name: &str) -> bool {
        true
    }
    pub fn move_batch_to_trash(paths: &[PathBuf], _override: Option<&Path>) -> Vec<bool> {
        vec![false; paths.len()]
    }
    pub fn delete_file_permanent(_p: &Path) -> bool {
        false
    }
    pub fn query_recycle_bin() -> Option<(u64, u64)> {
        None
    }
    pub fn empty_recycle_bin() -> bool {
        false
    }
    pub fn get_deep_cleanup_targets() -> Vec<DeepTargetSpec> {
        Vec::new()
    }
}

const TRASH_BATCH_FLUSH_SIZE: usize = 64;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

unsafe fn opt_cstr_lossy(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: Caller verified valid C string pointer for duration of FFI call.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn cstr_array_lossy(buf: &[c_char]) -> String {
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let bytes: Vec<u8> = buf[..nul].iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn split_tokens_csv(csv: &str) -> Vec<String> {
    csv.split([',', ';', '|', '\n'])
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn is_path_prefix(candidate_norm: &str, root_norm: &str) -> bool {
    if root_norm.is_empty() || candidate_norm.len() < root_norm.len() {
        return false;
    }
    if !candidate_norm.starts_with(root_norm) {
        return false;
    }
    if candidate_norm.len() == root_norm.len() {
        return true;
    }
    #[cfg(windows)]
    {
        root_norm.ends_with('\\') || candidate_norm.as_bytes()[root_norm.len()] == b'\\'
    }
    #[cfg(not(windows))]
    {
        root_norm == "/" || candidate_norm.as_bytes()[root_norm.len()] == b'/'
    }
}

fn has_dotdot_component(path: &Path) -> bool {
    path.components()
        .any(|comp| matches!(comp, Component::ParentDir))
        || path
            .to_string_lossy()
            .split(['/', '\\'])
            .any(|seg| seg == "..")
}

struct FenceRoot {
    raw_norm: String,
    canon_norm: String,
}

/// Fast canonical containment guard caching parent-directory reparse checks per batch.
struct CanonicalRootFence {
    roots: Vec<FenceRoot>,
    dir_cache: HashMap<String, bool>,
}

impl CanonicalRootFence {
    fn new() -> Self {
        Self {
            roots: Vec::new(),
            dir_cache: HashMap::new(),
        }
    }

    fn add_root(&mut self, raw_root: &Path) {
        if raw_root.as_os_str().is_empty() {
            return;
        }
        let raw_norm = normalize_cmp_path(raw_root);
        let Ok(canon) = weakly_canonical(raw_root) else {
            return;
        };
        let canon_norm = normalize_cmp_path(&canon);
        if !raw_norm.is_empty() && !canon_norm.is_empty() {
            self.roots.push(FenceRoot {
                raw_norm,
                canon_norm,
            });
        }
    }

    fn contains(&mut self, candidate_path: &Path) -> bool {
        if candidate_path.as_os_str().is_empty() || self.roots.is_empty() {
            return false;
        }
        if has_dotdot_component(candidate_path) {
            return self.contains_canonical(candidate_path);
        }

        let cand_norm = normalize_cmp_path(candidate_path);
        let lex_match = self.roots.iter().any(|r| {
            is_path_prefix(&cand_norm, &r.raw_norm) || is_path_prefix(&cand_norm, &r.canon_norm)
        });
        if !lex_match {
            return false;
        }

        let Some(parent_path) = candidate_path.parent() else {
            return self.contains_canonical(candidate_path);
        };
        let parent_key = normalize_cmp_path(parent_path);
        if parent_key.is_empty() {
            return self.contains_canonical(candidate_path);
        }

        if let Some(&cached_ok) = self.dir_cache.get(&parent_key) {
            return cached_ok;
        }

        let parent_ok = if !plat_disk::has_reparse_point_component(parent_path) {
            true
        } else {
            self.contains_canonical(parent_path)
        };
        self.dir_cache.insert(parent_key, parent_ok);
        parent_ok
    }

    fn contains_canonical(&self, p: &Path) -> bool {
        let Ok(canon) = weakly_canonical(p) else {
            return false;
        };
        let p_norm = normalize_cmp_path(&canon);
        self.roots
            .iter()
            .any(|r| is_path_prefix(&p_norm, &r.canon_norm))
    }
}

fn deduplicate_roots(raw_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut items: Vec<(PathBuf, String)> = raw_roots
        .iter()
        .filter_map(|r| {
            let c = normalize_cmp_path(r);
            if c.is_empty() {
                None
            } else {
                Some((r.clone(), c))
            }
        })
        .collect();
    items.sort_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| a.1.cmp(&b.1)));

    let mut kept_raw = Vec::new();
    let mut kept_cmp: Vec<String> = Vec::new();
    for (raw, cmp) in items {
        if !kept_cmp.iter().any(|kc| is_path_prefix(&cmp, kc)) {
            kept_raw.push(raw);
            kept_cmp.push(cmp);
        }
    }
    kept_raw
}

const CATEGORY_NAMES: [&str; 8] = [
    "Videos",
    "Archives & Images",
    "Photos & Graphics",
    "Apps & Installers",
    "Documents",
    "Audio",
    "Temp & Logs",
    "Other",
];

fn get_extension_lower(filename: &str) -> String {
    let Some(dot) = filename.rfind('.') else {
        return String::new();
    };
    if dot == 0 || dot + 1 >= filename.len() {
        return String::new();
    }
    filename[dot..].to_ascii_lowercase()
}

#[inline]
fn classify_category_id(ext_lower: &str) -> usize {
    match ext_lower {
        ".mp4" | ".mkv" | ".avi" | ".mov" | ".wmv" | ".flv" | ".webm" | ".m4v" | ".mpg"
        | ".mpeg" | ".ts" => 0,
        ".zip" | ".rar" | ".7z" | ".tar" | ".gz" | ".bz2" | ".xz" | ".zst" | ".iso" | ".img"
        | ".dmg" | ".vhd" | ".vhdx" | ".vmdk" | ".cab" => 1,
        ".jpg" | ".jpeg" | ".png" | ".gif" | ".bmp" | ".webp" | ".tiff" | ".tif" | ".raw"
        | ".cr2" | ".nef" | ".heic" | ".svg" | ".psd" => 2,
        ".exe" | ".msi" | ".msix" | ".appx" | ".deb" | ".rpm" | ".appimage" | ".apk" | ".jar"
        | ".dll" | ".so" | ".bin" => 3,
        ".pdf" | ".doc" | ".docx" | ".xls" | ".xlsx" | ".ppt" | ".pptx" | ".txt" | ".csv"
        | ".md" | ".epub" | ".json" | ".xml" => 4,
        ".mp3" | ".flac" | ".wav" | ".aac" | ".ogg" | ".m4a" | ".wma" | ".opus" | ".aiff" => 5,
        ".tmp" | ".temp" | ".log" | ".dmp" | ".mdmp" | ".etl" | ".bak" | ".old" | ".cache" => 6,
        _ => 7,
    }
}

#[inline]
fn classify_filename_category_id(filename: &str) -> usize {
    let Some(dot) = filename.rfind('.') else {
        return 7;
    };
    if dot == 0 || dot + 1 >= filename.len() {
        return 7;
    }
    let ext_bytes = &filename.as_bytes()[dot..];
    if ext_bytes.len() > 16 {
        return 7;
    }
    let mut buf = [0u8; 16];
    for (dst, &src) in buf.iter_mut().zip(ext_bytes.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    let ext_str = core::str::from_utf8(&buf[..ext_bytes.len()]).unwrap_or("");
    classify_category_id(ext_str)
}

#[inline]
fn classify_filename_category(filename: &str) -> &'static str {
    CATEGORY_NAMES[classify_filename_category_id(filename)]
}

fn is_excluded_deep_cleanup_file(spec: &DeepTargetSpec, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "login data"
            | "login data for account"
            | "cookies"
            | "bookmarks"
            | "history"
            | "web data"
            | "top sites"
            | "favicons"
            | "preferences"
            | "secure preferences"
            | "places.sqlite"
            | "cookies.sqlite"
            | "key4.db"
            | "key3.db"
            | "logins.json"
            | "cert9.db"
            | "ntuser.dat"
            | "usrclass.dat"
            | "desktop.ini"
            | "thumbs.db"
    ) {
        return true;
    }

    if !spec.allowed_filename_prefixes.is_empty() {
        return !spec
            .allowed_filename_prefixes
            .iter()
            .any(|p| lower.starts_with(p));
    }

    let ext = get_extension_lower(&lower);
    matches!(
        ext.as_str(),
        ".db" | ".sqlite" | ".sqlite3" | ".ldb" | ".edb" | ".sys" | ".ini"
    ) || is_linux_runtime_protected_name(&lower)
}

struct ProgressThrottler {
    cb: jc_disk_progress_callback_t,
    user_data: *mut c_void,
    min_interval: Duration,
    last_emit: Option<Instant>,
}

impl ProgressThrottler {
    fn new(cb: jc_disk_progress_callback_t, user_data: *mut c_void) -> Self {
        Self {
            cb,
            user_data,
            min_interval: Duration::from_millis(60),
            last_emit: None,
        }
    }

    fn maybe_emit(&mut self, files_scanned: u64, bytes_scanned: u64, path: &Path) {
        let Some(cb_fn) = self.cb else {
            return;
        };
        let now = Instant::now();
        let should_emit = match self.last_emit {
            None => true,
            Some(prev) => now.duration_since(prev) >= self.min_interval,
        };
        if should_emit {
            self.last_emit = Some(now);
            let sanitized = path.to_string_lossy().replace('\0', "");
            if let Ok(c_path) = CString::new(sanitized) {
                // SAFETY: Caller supplies thread-safe callback + opaque `user_data`.
                unsafe {
                    cb_fn(
                        files_scanned,
                        bytes_scanned,
                        c_path.as_ptr(),
                        self.user_data,
                    );
                }
            }
        }
    }
}

struct PendingTrashEntry {
    full_path: PathBuf,
    size_bytes: u64,
}

fn flush_pending_trash_batch(
    pending_trash: &mut Vec<PendingTrashEntry>,
    test_trash_dir_override: Option<&Path>,
    cancel_token: *const i32,
    out_report: &mut jc_cleanup_report_t,
    out_cancelled: &mut bool,
) {
    if pending_trash.is_empty() {
        return;
    }
    // SAFETY: Caller passed optional `cancel_token` valid for this call.
    if unsafe { cancel_requested(cancel_token) } {
        *out_cancelled = true;
        return;
    }

    let paths: Vec<PathBuf> = pending_trash.iter().map(|e| e.full_path.clone()).collect();
    let moved = plat_disk::move_batch_to_trash(&paths, test_trash_dir_override);
    for (idx, entry) in pending_trash.iter().enumerate() {
        if moved.get(idx).copied().unwrap_or(false) {
            out_report.deleted_count += 1;
            out_report.actual_bytes_deleted = out_report
                .actual_bytes_deleted
                .saturating_add(entry.size_bytes);
        } else {
            out_report.failed_count += 1;
        }
    }
    pending_trash.clear();
}

#[allow(clippy::too_many_arguments)]
fn enqueue_or_execute_removal(
    full_path: PathBuf,
    size_bytes: u64,
    delete_mode: u32,
    is_dry_run: bool,
    trash_override: Option<&Path>,
    cancel_token: *const i32,
    pending_trash: &mut Vec<PendingTrashEntry>,
    out_report: &mut jc_cleanup_report_t,
    out_cancelled: &mut bool,
) {
    if is_dry_run {
        out_report.deleted_count += 1;
        out_report.actual_bytes_deleted =
            out_report.actual_bytes_deleted.saturating_add(size_bytes);
        return;
    }
    if delete_mode == JC_DELETE_MODE_PERMANENT {
        if plat_disk::delete_file_permanent(&full_path) {
            out_report.deleted_count += 1;
            out_report.actual_bytes_deleted =
                out_report.actual_bytes_deleted.saturating_add(size_bytes);
        } else {
            out_report.failed_count += 1;
        }
        return;
    }
    pending_trash.push(PendingTrashEntry {
        full_path,
        size_bytes,
    });
    if pending_trash.len() >= TRASH_BATCH_FLUSH_SIZE {
        flush_pending_trash_batch(
            pending_trash,
            trash_override,
            cancel_token,
            out_report,
            out_cancelled,
        );
    }
}

/// Enumerate mounted local/removable storage volumes into an owned C ABI list.
pub fn list_volumes() -> *mut jc_volume_list_result_t {
    let vols = plat_disk::enumerate_volumes();
    let (volumes_ptr, count) = alloc_c_array(vols);
    into_raw_box(jc_volume_list_result_t {
        struct_size: size_of::<jc_volume_list_result_t>() as u32,
        abi_version: JC_CURRENT_ABI_VERSION,
        count,
        reserved: 0,
        volumes: volumes_ptr,
    })
}

/// Enumerate platform Deep Cleanup targets into an owned C ABI target list.
pub fn list_deep_targets() -> *mut jc_deep_target_list_result_t {
    let specs = plat_disk::get_deep_cleanup_targets();
    let mut c_targets = Vec::with_capacity(specs.len());
    for s in specs {
        // SAFETY: Plain `#[repr(C)]` zeroable struct.
        let mut dst: jc_deep_target_info_t = unsafe { core::mem::zeroed() };
        copy_cstr(&mut dst.target_id, s.target_id);
        copy_cstr(&mut dst.category, s.category);
        copy_cstr(&mut dst.display_name, s.display_name);
        copy_cstr(&mut dst.description, s.description);

        let joined = s
            .roots
            .iter()
            .map(|r| r.to_string_lossy())
            .collect::<Vec<_>>()
            .join(";");
        copy_cstr(&mut dst.resolved_roots, &joined);
        dst.risk_level = s.risk_level;
        dst.is_available = if s.is_available { 1 } else { 0 };
        dst.requires_admin = if s.requires_admin { 1 } else { 0 };
        dst.default_enabled = if s.default_enabled { 1 } else { 0 };
        dst.is_browser_target = if s.is_browser_target { 1 } else { 0 };
        dst.browser_is_running = if s.browser_is_running { 1 } else { 0 };
        c_targets.push(dst);
    }

    let (targets_ptr, count) = alloc_c_array(c_targets);
    into_raw_box(jc_deep_target_list_result_t {
        struct_size: size_of::<jc_deep_target_list_result_t>() as u32,
        abi_version: JC_CURRENT_ABI_VERSION,
        count,
        reserved: 0,
        targets: targets_ptr,
    })
}

/// Scan allow-listed Deep Cleanup targets (or sandbox `test_root_override`).
///
/// # Safety
/// Pointers inside `options` (`target_ids_csv`, `test_root_override`, `cancel_token`,
/// `progress_cb`, `user_data`) must uphold C ABI validity rules for this call.
pub unsafe fn scan_deep_cleanup(
    options: &jc_deep_scan_options_t,
) -> (*mut jc_deep_scan_result_t, jc_status_t) {
    let t0 = Instant::now();
    let max_depth = if options.max_depth > 0 {
        options.max_depth
    } else {
        6
    };
    let max_items = if options.max_items > 0 {
        options.max_items as usize
    } else {
        5000
    };
    let now_ms = now_epoch_ms();
    let cutoff_ms = if options.min_age_seconds > 0 {
        now_ms.saturating_sub(options.min_age_seconds.saturating_mul(1000))
    } else {
        0
    };

    // SAFETY: Optional C string pointers validated non-null inside `opt_cstr_lossy`.
    let test_override = unsafe { opt_cstr_lossy(options.test_root_override) };
    let target_ids_csv = unsafe { opt_cstr_lossy(options.target_ids_csv) };

    let mut selected_targets = Vec::new();
    if !test_override.is_empty() {
        selected_targets.push(DeepTargetSpec {
            target_id: "user_temp",
            category: "System Temp",
            display_name: "Test Temp Sandbox",
            description: "Sandbox test temp override.",
            roots: vec![PathBuf::from(&test_override)],
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            is_available: true,
            requires_admin: false,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    } else {
        let all_targets = plat_disk::get_deep_cleanup_targets();
        let req_set: HashSet<String> = split_tokens_csv(&target_ids_csv).into_iter().collect();

        for spec in all_targets {
            if !req_set.is_empty() {
                if req_set.contains(&spec.target_id.to_ascii_lowercase()) {
                    selected_targets.push(spec);
                }
            } else {
                if spec.target_id == "browser_cache" && options.include_browser_caches == 0 {
                    continue;
                }
                if spec.target_id == "recycle_bin" {
                    if options.include_recycle_bin != 0 {
                        selected_targets.push(spec);
                    }
                    continue;
                }
                if spec.default_enabled {
                    selected_targets.push(spec);
                }
            }
        }
    }

    let mut found_items: Vec<jc_deep_cleanup_item_t> = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut locked_count: u32 = 0;
    let mut cancelled = false;
    let mut files_visited: u64 = 0;
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut throttler = ProgressThrottler::new(options.progress_cb, options.user_data);

    for spec in &selected_targets {
        // SAFETY: Caller supplies optional cancel token valid during scan.
        if unsafe { cancel_requested(options.cancel_token) } {
            cancelled = true;
            break;
        }
        if spec.is_virtual_recycle_bin {
            if let Some((rb_bytes, rb_count)) = plat_disk::query_recycle_bin()
                && (rb_bytes > 0 || rb_count > 0)
            {
                // SAFETY: Plain `#[repr(C)]` zeroable struct.
                let mut item: jc_deep_cleanup_item_t = unsafe { core::mem::zeroed() };
                copy_cstr(&mut item.target_id, spec.target_id);
                copy_cstr(&mut item.category, spec.category);
                copy_cstr(
                    &mut item.display_name,
                    &format!("Recycle Bin ({rb_count} items)"),
                );
                copy_cstr(&mut item.full_path, "shell:RecycleBinFolder");
                copy_cstr(&mut item.approved_root, "shell:RecycleBinFolder");
                item.risk_level = spec.risk_level;
                item.size_bytes = rb_bytes;
                item.last_modified_ms = now_ms;
                item.is_virtual_recycle_bin = 1;
                total_bytes = total_bytes.saturating_add(rb_bytes);
                found_items.push(item);
            }
            continue;
        }

        for root in deduplicate_roots(&spec.roots) {
            // SAFETY: Caller supplies optional cancel token valid during scan.
            if unsafe { cancel_requested(options.cancel_token) } {
                cancelled = true;
                break;
            }
            if found_items.len() >= max_items {
                break;
            }
            if test_override.is_empty() && plat_disk::is_root_or_home_directory(&root) {
                continue;
            }

            let root_str = root.to_string_lossy().into_owned();
            let mut stack: Vec<(PathBuf, u32)> = vec![(root, 0)];

            while let Some((cur_dir, depth)) = stack.pop() {
                // SAFETY: Cooperative cancel polling inside DFS.
                if unsafe { cancel_requested(options.cancel_token) } {
                    cancelled = true;
                    break;
                }
                if found_items.len() >= max_items {
                    break;
                }
                throttler.maybe_emit(files_visited, total_bytes, &cur_dir);

                let mut entries = Vec::new();
                if !plat_disk::enumerate_directory(&cur_dir, false, 0, &mut entries, None) {
                    continue;
                }

                for ent in entries {
                    // SAFETY: Cooperative cancel polling per entry.
                    if unsafe { cancel_requested(options.cancel_token) } {
                        cancelled = true;
                        break;
                    }
                    if ent.is_reparse_or_symlink {
                        continue;
                    }
                    if ent.is_directory {
                        if depth < max_depth {
                            stack.push((ent.full_path, depth + 1));
                        }
                        continue;
                    }
                    if !ent.is_regular_file || !ent.is_owned_by_current_user {
                        continue;
                    }
                    if is_excluded_deep_cleanup_file(spec, &ent.name) {
                        continue;
                    }
                    if cutoff_ms > 0 && ent.last_modified_ms > cutoff_ms {
                        continue;
                    }
                    let cmp_key = normalize_cmp_path(&ent.full_path);
                    if !seen_paths.insert(cmp_key) {
                        continue;
                    }

                    files_visited = files_visited.saturating_add(1);
                    let locked = plat_disk::is_file_locked(&ent.full_path);
                    if locked {
                        locked_count = locked_count.saturating_add(1);
                    }

                    // SAFETY: Plain `#[repr(C)]` zeroable struct.
                    let mut item: jc_deep_cleanup_item_t = unsafe { core::mem::zeroed() };
                    copy_cstr(&mut item.target_id, spec.target_id);
                    copy_cstr(&mut item.category, spec.category);
                    copy_cstr(&mut item.display_name, &ent.name);
                    copy_cstr(&mut item.full_path, &ent.full_path.to_string_lossy());
                    copy_cstr(&mut item.approved_root, &root_str);
                    item.risk_level = spec.risk_level;
                    item.size_bytes = ent.size_bytes;
                    item.last_modified_ms = ent.last_modified_ms;
                    item.is_locked = if locked { 1 } else { 0 };
                    item.requires_admin = if spec.requires_admin { 1 } else { 0 };
                    item.is_virtual_recycle_bin = 0;

                    total_bytes = total_bytes.saturating_add(ent.size_bytes);
                    if found_items.len() < max_items {
                        found_items.push(item);
                    }
                }
            }
            if cancelled {
                break;
            }
        }
    }

    let (items_ptr, item_count) = alloc_c_array(found_items);
    let res_ptr = into_raw_box(jc_deep_scan_result_t {
        struct_size: size_of::<jc_deep_scan_result_t>() as u32,
        abi_version: JC_CURRENT_ABI_VERSION,
        total_estimated_bytes: total_bytes,
        duration_ms: t0.elapsed().as_millis() as u64,
        item_count,
        skipped_locked_count: locked_count,
        was_cancelled: if cancelled { 1 } else { 0 },
        reserved: 0,
        items: items_ptr,
    });
    (res_ptr, if cancelled { JC_ERROR_CANCELLED } else { JC_OK })
}

/// Execute validated user-approved Deep Cleanup deletions with canonical root fencing & batching.
///
/// # Safety
/// `options` pointers (`items`, `test_root_override`, `test_trash_dir_override`, `cancel_token`)
/// must satisfy C ABI validity rules for the call.
pub unsafe fn execute_deep_cleanup(
    options: &jc_deep_clean_options_t,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    if options.item_count > 0 && (options.items.is_null() || !options.items.is_aligned()) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let t0 = Instant::now();
    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    *out_report = unsafe { core::mem::zeroed() };
    out_report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
    out_report.abi_version = JC_CURRENT_ABI_VERSION;
    out_report.selected_count = options.item_count as u64;

    if options.item_count == 0 {
        return JC_OK;
    }

    // SAFETY: Optional C string pointers validated non-null inside `opt_cstr_lossy`.
    let test_override = unsafe { opt_cstr_lossy(options.test_root_override) };
    let trash_override_str = unsafe { opt_cstr_lossy(options.test_trash_dir_override) };
    let trash_override =
        (!trash_override_str.is_empty()).then(|| PathBuf::from(&trash_override_str));
    let is_dry_run = options.is_dry_run != 0;

    let mut test_fence = CanonicalRootFence::new();
    let mut target_map: HashMap<String, (DeepTargetSpec, CanonicalRootFence)> = HashMap::new();
    if !test_override.is_empty() {
        test_fence.add_root(Path::new(&test_override));
    } else {
        for spec in plat_disk::get_deep_cleanup_targets() {
            let key = spec.target_id.to_ascii_lowercase();
            let mut fence = CanonicalRootFence::new();
            for root in &spec.roots {
                if !plat_disk::is_root_or_home_directory(root) {
                    fence.add_root(root);
                }
            }
            target_map.insert(key, (spec, fence));
        }
    }

    // SAFETY: Caller validated non-null, aligned `items` array of length `item_count`.
    let items_slice =
        unsafe { core::slice::from_raw_parts(options.items, options.item_count as usize) };
    let mut seen_batch_paths = HashSet::new();
    let mut pending_trash = Vec::new();
    let mut cancelled = false;

    for item in items_slice {
        // SAFETY: Caller supplies optional cancel token valid during cleanup.
        if unsafe { cancel_requested(options.cancel_token) } {
            cancelled = true;
            break;
        }

        let target_id = cstr_array_lossy(&item.target_id).to_ascii_lowercase();
        let full_path_str = cstr_array_lossy(&item.full_path);
        let full_path = PathBuf::from(&full_path_str);

        if item.is_virtual_recycle_bin != 0 {
            if !test_override.is_empty() || target_id != "recycle_bin" {
                out_report.skipped_count += 1;
                continue;
            }
            if is_dry_run || plat_disk::empty_recycle_bin() {
                out_report.deleted_count += 1;
                out_report.actual_bytes_deleted = out_report
                    .actual_bytes_deleted
                    .saturating_add(item.size_bytes);
            } else {
                out_report.failed_count += 1;
            }
            continue;
        }

        let allowed = if !test_override.is_empty() {
            test_fence.contains(&full_path)
        } else if let Some((spec, fence)) = target_map.get_mut(&target_id) {
            if !fence.contains(&full_path) {
                false
            } else {
                let fname = full_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                !is_excluded_deep_cleanup_file(spec, fname)
            }
        } else {
            false
        };

        if !allowed {
            out_report.skipped_count += 1;
            continue;
        }

        let cmp_key = normalize_cmp_path(&full_path);
        if !seen_batch_paths.insert(cmp_key) {
            out_report.skipped_count += 1;
            continue;
        }

        let Some(st): Option<FileStatInfo> = plat_disk::get_file_stats(&full_path) else {
            out_report.failed_count += 1;
            continue;
        };
        if !st.exists
            || !st.is_regular
            || st.is_reparse_or_symlink
            || plat_disk::is_file_locked(&full_path)
        {
            out_report.skipped_count += 1;
            continue;
        }

        enqueue_or_execute_removal(
            full_path,
            st.size_bytes,
            options.delete_mode,
            is_dry_run,
            trash_override.as_deref(),
            options.cancel_token,
            &mut pending_trash,
            out_report,
            &mut cancelled,
        );
        if cancelled {
            break;
        }
    }

    if !cancelled {
        flush_pending_trash_batch(
            &mut pending_trash,
            trash_override.as_deref(),
            options.cancel_token,
            out_report,
            &mut cancelled,
        );
    }

    out_report.duration_ms = t0.elapsed().as_millis() as u64;
    if cancelled {
        out_report.was_cancelled = 1;
        return JC_ERROR_CANCELLED;
    }
    if out_report.failed_count > 0 || out_report.skipped_count > 0 {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    JC_OK
}

/// Analyze folder tree (up to `max_depth` and `max_nodes`) & file-category disk usage.
///
/// # Safety
/// Pointers inside `options` (`root_path`, `cancel_token`, `progress_cb`, `user_data`)
/// must uphold C ABI validity rules for this call.
pub unsafe fn analyze_disk_space(
    options: &jc_space_analysis_options_t,
) -> Result<(*mut jc_space_analysis_result_t, jc_status_t), jc_status_t> {
    let t0 = Instant::now();
    // SAFETY: Caller verified optional C string pointer.
    let raw_root = unsafe { opt_cstr_lossy(options.root_path) };
    let root = if raw_root.is_empty() {
        plat_disk::get_default_analysis_root()
    } else {
        PathBuf::from(&raw_root)
    };
    let max_depth = if options.max_depth > 0 {
        options.max_depth
    } else {
        3
    };
    let max_nodes = if options.max_nodes > 0 {
        options.max_nodes as usize
    } else {
        300
    };
    let skip_os = options.skip_os_protected_subtrees != 0;

    let Ok(root_meta) = fs::symlink_metadata(&root) else {
        return Err(JC_ERROR_INVALID_ARGUMENT);
    };
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() {
        return Err(JC_ERROR_INVALID_ARGUMENT);
    }

    #[cfg(target_os = "linux")]
    let (check_dev, root_dev) = match plat_disk::get_file_identity(&root) {
        Some((dev, _, _)) if dev != 0 => (true, dev),
        _ => (false, 0),
    };
    #[cfg(not(target_os = "linux"))]
    let (check_dev, root_dev) = (false, 0u64);

    let root_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| root.to_string_lossy().into_owned());

    let root_has_reparse = plat_disk::has_reparse_point_component(&root);
    let root_protected = plat_disk::is_protected_system_subtree(&root);

    struct DfsItem {
        full_path: PathBuf,
        depth: u32,
        is_protected_subtree: bool,
        nearest_display_idx: Option<usize>,
    }

    #[derive(Eq, PartialEq)]
    struct SpaceFileCandidate {
        depth: u32,
        size_bytes: u64,
        is_protected: bool,
        name: String,
        full_path: PathBuf,
        parent_path: String,
    }

    // Max-heap by `(depth asc, size_bytes desc)` reversed -> `peek()` is the WORST entry to evict.
    impl Ord for SpaceFileCandidate {
        fn cmp(&self, other: &Self) -> Ordering {
            self.depth
                .cmp(&other.depth)
                .then_with(|| other.size_bytes.cmp(&self.size_bytes))
        }
    }

    impl PartialOrd for SpaceFileCandidate {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    let mut cat_totals: [(u64, u64); 8] = [(0, 0); 8];
    let mut total_files: u64 = 0;
    let mut total_dirs: u64 = 0;
    let mut skipped_cnt: u64 = 0;
    let mut cancelled = false;
    let mut root_total_bytes: u64 = 0;
    let mut display_nodes: Vec<jc_space_node_t> = Vec::with_capacity(max_nodes.min(512));
    let mut parent_of: Vec<Option<usize>> = Vec::with_capacity(max_nodes.min(512));
    let mut file_heap: BinaryHeap<SpaceFileCandidate> =
        BinaryHeap::with_capacity(max_nodes.saturating_add(1).min(4096));
    let mut dfs = vec![DfsItem {
        full_path: root.clone(),
        depth: 0,
        is_protected_subtree: root_protected,
        nearest_display_idx: None,
    }];
    let mut entries = Vec::with_capacity(128);
    let mut throttler = ProgressThrottler::new(options.progress_cb, options.user_data);

    let _unused_root_name = root_name;
    while let Some(cur) = dfs.pop() {
        // SAFETY: Cooperative cancel polling inside DFS.
        if unsafe { cancel_requested(options.cancel_token) } {
            cancelled = true;
            break;
        }
        throttler.maybe_emit(total_files, root_total_bytes, &cur.full_path);

        let mut perm_denied = false;
        if !plat_disk::enumerate_directory(
            &cur.full_path,
            check_dev,
            root_dev,
            &mut entries,
            Some(&mut perm_denied),
        ) {
            if perm_denied {
                skipped_cnt = skipped_cnt.saturating_add(1);
            }
            continue;
        }

        let cur_path_needed = cur.depth < max_depth;
        let cur_path_str = if cur_path_needed {
            cur.full_path.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        let mut dir_self_bytes: u64 = 0;
        let mut dir_self_files: u64 = 0;
        let mut dir_self_dirs: u64 = 0;

        for ent in entries.drain(..) {
            // SAFETY: Cooperative cancel polling per entry.
            if unsafe { cancel_requested(options.cancel_token) } {
                cancelled = true;
                break;
            }
            if ent.is_reparse_or_symlink {
                skipped_cnt = skipped_cnt.saturating_add(1);
                continue;
            }
            if ent.is_directory {
                dir_self_dirs += 1;
                total_dirs += 1;
                let prot = plat_disk::is_protected_system_subtree(&ent.full_path);
                if skip_os && prot {
                    skipped_cnt = skipped_cnt.saturating_add(1);
                    if cur.depth < max_depth {
                        // SAFETY: Plain `#[repr(C)]` zeroable struct.
                        let mut dn: jc_space_node_t = unsafe { core::mem::zeroed() };
                        copy_cstr(&mut dn.name, &ent.name);
                        copy_cstr(&mut dn.full_path, &ent.full_path.to_string_lossy());
                        copy_cstr(&mut dn.parent_path, &cur_path_str);
                        dn.depth = cur.depth + 1;
                        dn.is_directory = 1;
                        dn.is_protected = 1;
                        display_nodes.push(dn);
                        parent_of.push(None);
                    }
                    continue;
                }

                let child_display_idx = if cur.depth < max_depth {
                    // SAFETY: Plain `#[repr(C)]` zeroable struct.
                    let mut dn: jc_space_node_t = unsafe { core::mem::zeroed() };
                    copy_cstr(&mut dn.name, &ent.name);
                    copy_cstr(&mut dn.full_path, &ent.full_path.to_string_lossy());
                    copy_cstr(&mut dn.parent_path, &cur_path_str);
                    dn.depth = cur.depth + 1;
                    dn.is_directory = 1;
                    dn.is_protected = if prot { 1 } else { 0 };
                    let new_idx = display_nodes.len();
                    display_nodes.push(dn);
                    parent_of.push(cur.nearest_display_idx);
                    Some(new_idx)
                } else {
                    cur.nearest_display_idx
                };
                dfs.push(DfsItem {
                    full_path: ent.full_path,
                    depth: cur.depth + 1,
                    is_protected_subtree: cur.is_protected_subtree || prot,
                    nearest_display_idx: child_display_idx,
                });
            } else if ent.is_regular_file {
                dir_self_files += 1;
                dir_self_bytes = dir_self_bytes.saturating_add(ent.size_bytes);
                total_files += 1;

                let cat_id = classify_filename_category_id(&ent.name);
                cat_totals[cat_id].0 = cat_totals[cat_id].0.saturating_add(ent.size_bytes);
                cat_totals[cat_id].1 += 1;

                if cur.depth < max_depth && ent.size_bytes > 0 {
                    let cand_depth = cur.depth + 1;
                    let should_keep = match file_heap.peek() {
                        None => true,
                        Some(_) if file_heap.len() < max_nodes => true,
                        Some(worst) => {
                            cand_depth < worst.depth
                                || (cand_depth == worst.depth && ent.size_bytes > worst.size_bytes)
                        }
                    };
                    if should_keep {
                        if file_heap.len() >= max_nodes {
                            file_heap.pop();
                        }
                        let is_prot = cur.is_protected_subtree
                            || root_has_reparse
                            || plat_disk::is_protected_leaf_file(&ent.full_path, &ent.name);
                        file_heap.push(SpaceFileCandidate {
                            depth: cand_depth,
                            size_bytes: ent.size_bytes,
                            is_protected: is_prot,
                            name: ent.name,
                            full_path: ent.full_path,
                            parent_path: cur_path_str.clone(),
                        });
                    }
                }
            }
        }

        root_total_bytes = root_total_bytes.saturating_add(dir_self_bytes);
        if let Some(idx) = cur.nearest_display_idx {
            display_nodes[idx].size_bytes =
                display_nodes[idx].size_bytes.saturating_add(dir_self_bytes);
            display_nodes[idx].file_count += dir_self_files;
            display_nodes[idx].dir_count += dir_self_dirs;
        }
    }

    // Propagate subtree totals bottom-up across directory display nodes cleanly in O(dirs).
    for i in (0..display_nodes.len()).rev() {
        if let Some(p_idx) = parent_of[i] {
            let add_bytes = display_nodes[i].size_bytes;
            let add_files = display_nodes[i].file_count;
            let add_dirs = display_nodes[i].dir_count;
            display_nodes[p_idx].size_bytes =
                display_nodes[p_idx].size_bytes.saturating_add(add_bytes);
            display_nodes[p_idx].file_count += add_files;
            display_nodes[p_idx].dir_count += add_dirs;
        }
    }

    for fc in file_heap {
        // SAFETY: Plain `#[repr(C)]` zeroable struct.
        let mut fn_node: jc_space_node_t = unsafe { core::mem::zeroed() };
        copy_cstr(&mut fn_node.name, &fc.name);
        copy_cstr(&mut fn_node.full_path, &fc.full_path.to_string_lossy());
        copy_cstr(&mut fn_node.parent_path, &fc.parent_path);
        fn_node.depth = fc.depth;
        fn_node.is_directory = 0;
        fn_node.is_protected = u32::from(fc.is_protected);
        fn_node.size_bytes = fc.size_bytes;
        fn_node.file_count = 1;
        fn_node.dir_count = 0;
        display_nodes.push(fn_node);
    }

    for dn in &mut display_nodes {
        if root_total_bytes > 0 {
            dn.percent_of_root = (dn.size_bytes as f64 * 100.0) / (root_total_bytes as f64);
        }
    }
    display_nodes.sort_by(|a, b| {
        a.depth
            .cmp(&b.depth)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });
    if display_nodes.len() > max_nodes {
        display_nodes.truncate(max_nodes);
    }

    let mut categories: Vec<jc_space_category_t> = cat_totals
        .into_iter()
        .enumerate()
        .filter(|&(_idx, (bytes, files))| bytes > 0 || files > 0)
        .map(|(idx, (bytes, files))| {
            // SAFETY: Plain `#[repr(C)]` zeroable struct.
            let mut cat: jc_space_category_t = unsafe { core::mem::zeroed() };
            copy_cstr(&mut cat.category, CATEGORY_NAMES[idx]);
            cat.size_bytes = bytes;
            cat.file_count = files;
            if root_total_bytes > 0 {
                cat.percent_of_scanned = (bytes as f64 * 100.0) / (root_total_bytes as f64);
            }
            cat
        })
        .collect();
    categories.sort_by_key(|a| core::cmp::Reverse(a.size_bytes));

    let (mut vol_total, mut vol_used, mut vol_avail) = (0u64, 0u64, 0u64);
    let root_cmp = normalize_cmp_path(&root);
    let mut best_mp_len = 0usize;
    for v in plat_disk::enumerate_volumes() {
        let mp_str = cstr_array_lossy(&v.mount_point);
        if mp_str.is_empty() {
            continue;
        }
        let vcmp = normalize_cmp_path(Path::new(&mp_str));
        if !vcmp.is_empty() && is_path_prefix(&root_cmp, &vcmp) && vcmp.len() >= best_mp_len {
            best_mp_len = vcmp.len();
            vol_total = v.total_bytes;
            vol_used = v.used_bytes;
            vol_avail = v.available_bytes;
        }
    }

    let (nodes_ptr, node_count) = alloc_c_array(display_nodes);
    let (cats_ptr, category_count) = alloc_c_array(categories);

    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    let mut res: jc_space_analysis_result_t = unsafe { core::mem::zeroed() };
    res.struct_size = size_of::<jc_space_analysis_result_t>() as u32;
    res.abi_version = JC_CURRENT_ABI_VERSION;
    copy_cstr(&mut res.root_path, &root.to_string_lossy());
    res.volume_total_bytes = vol_total;
    res.volume_used_bytes = vol_used;
    res.volume_available_bytes = vol_avail;
    res.total_scanned_bytes = root_total_bytes;
    res.total_files_scanned = total_files;
    res.total_dirs_scanned = total_dirs;
    res.skipped_count = skipped_cnt;
    res.duration_ms = t0.elapsed().as_millis() as u64;
    res.node_count = node_count;
    res.category_count = category_count;
    res.was_cancelled = if cancelled { 1 } else { 0 };
    res.nodes = nodes_ptr;
    res.categories = cats_ptr;

    Ok((
        into_raw_box(res),
        if cancelled { JC_ERROR_CANCELLED } else { JC_OK },
    ))
}

fn split_roots_csv(csv: &str) -> Vec<PathBuf> {
    csv.split([';', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn resolve_scan_roots(roots_csv: &str) -> Vec<PathBuf> {
    let mut raw = split_roots_csv(roots_csv);
    if raw.is_empty() {
        for v in plat_disk::enumerate_volumes() {
            if v.is_removable == 0 {
                let mp = cstr_array_lossy(&v.mount_point);
                if !mp.is_empty() {
                    raw.push(PathBuf::from(mp));
                }
            }
        }
        if raw.is_empty() {
            let def = plat_disk::get_default_analysis_root();
            if !def.as_os_str().is_empty() {
                raw.push(def);
            }
        }
    }
    deduplicate_roots(&raw)
}

fn matches_extension_filter(ext_lower: &str, allowed_exts: &[String]) -> bool {
    if allowed_exts.is_empty() {
        return true;
    }
    allowed_exts.iter().any(|raw_f| {
        if raw_f.starts_with('.') {
            ext_lower == raw_f
        } else {
            ext_lower.len() == raw_f.len() + 1
                && ext_lower.starts_with('.')
                && &ext_lower[1..] == raw_f
        }
    })
}

fn matches_filename_extension_filter(filename: &str, allowed_exts: &[String]) -> bool {
    if allowed_exts.is_empty() {
        return true;
    }
    let Some(dot) = filename.rfind('.') else {
        return false;
    };
    if dot == 0 || dot + 1 >= filename.len() {
        return false;
    }
    let ext_bytes = &filename.as_bytes()[dot..];
    if ext_bytes.len() <= 32 {
        let mut buf = [0u8; 32];
        for (dst, &src) in buf.iter_mut().zip(ext_bytes.iter()) {
            *dst = src.to_ascii_lowercase();
        }
        let ext_str = core::str::from_utf8(&buf[..ext_bytes.len()]).unwrap_or("");
        return matches_extension_filter(ext_str, allowed_exts);
    }
    let ext_lower = filename[dot..].to_ascii_lowercase();
    matches_extension_filter(&ext_lower, allowed_exts)
}

#[derive(Copy, Clone)]
struct CancelTokenRef(*const i32);

// SAFETY: `cancel_requested` reads `*const i32` purely through `AtomicI32::from_ptr(..., Acquire)`
// while the enclosing C ABI call keeps the caller-supplied pointer valid.
unsafe impl Send for CancelTokenRef {}
// SAFETY: Shared read-only atomic cancel polling across scoped worker threads within one call.
unsafe impl Sync for CancelTokenRef {}

impl CancelTokenRef {
    #[inline]
    fn is_cancelled(self) -> bool {
        // SAFETY: Valid only inside active FFI scope.
        unsafe { cancel_requested(self.0) }
    }
}

#[inline]
fn bounded_hash_workers(task_count: usize) -> usize {
    if task_count < 6 {
        return 1;
    }
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4)
        .min(task_count)
}

/// Run an indexed work item across a bounded `std::thread::scope` pool (reusing one
/// thread-local scratch state per worker) while preserving deterministic slot order.
fn run_scoped_indexed<R, S, InitS, WorkFn>(
    len: usize,
    cancel_ref: CancelTokenRef,
    init_state: InitS,
    work: WorkFn,
) -> (Vec<Option<R>>, bool)
where
    R: Send,
    InitS: Fn() -> S + Sync,
    WorkFn: Fn(usize, &mut S) -> Result<R, bool> + Sync,
{
    let workers = bounded_hash_workers(len);
    let mut results: Vec<Option<R>> = (0..len).map(|_| None).collect();
    if len == 0 {
        return (results, false);
    }
    let mut was_cancelled = false;
    if workers == 1 {
        let mut state = init_state();
        for (i, slot) in results.iter_mut().enumerate() {
            if cancel_ref.is_cancelled() {
                was_cancelled = true;
                break;
            }
            match work(i, &mut state) {
                Ok(val) => *slot = Some(val),
                Err(true) => {
                    was_cancelled = true;
                    break;
                }
                Err(false) => {}
            }
        }
        return (results, was_cancelled);
    }

    let next_idx = AtomicUsize::new(0);
    let mut per_thread: Vec<(Vec<(usize, R)>, bool)> = Vec::with_capacity(workers);
    thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(s.spawn(|| {
                let mut state = init_state();
                let mut out = Vec::new();
                let mut cancelled_here = false;
                loop {
                    if cancel_ref.is_cancelled() {
                        cancelled_here = true;
                        break;
                    }
                    let i = next_idx.fetch_add(1, AtomicOrdering::Relaxed);
                    if i >= len {
                        break;
                    }
                    match work(i, &mut state) {
                        Ok(val) => out.push((i, val)),
                        Err(true) => {
                            cancelled_here = true;
                            break;
                        }
                        Err(false) => {}
                    }
                }
                (out, cancelled_here)
            }));
        }
        for h in handles {
            if let Ok(res) = h.join() {
                per_thread.push(res);
            }
        }
    });
    for (chunk, c_here) in per_thread {
        if c_here {
            was_cancelled = true;
        }
        for (i, val) in chunk {
            results[i] = Some(val);
        }
    }
    (results, was_cancelled)
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[((b >> 4) & 0x0F) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0usize;
    while total < buf.len() {
        match file.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

fn compute_partial_hash_raw(
    file_path: &Path,
    file_size: u64,
    buf: &mut [u8; 4096],
) -> Option<[u8; 32]> {
    let mut file = File::open(file_path).ok()?;
    let mut sha = Sha256::new();
    sha.update(file_size.to_le_bytes());

    const CHUNK: u64 = 4096;
    let head_len = file_size.min(CHUNK) as usize;
    if head_len > 0 {
        let got = read_up_to(&mut file, &mut buf[..head_len]).ok()?;
        if got > 0 {
            sha.update(&buf[..got]);
        }
    }
    if file_size > CHUNK {
        let tail_offset = if file_size > CHUNK * 2 {
            file_size - CHUNK
        } else {
            CHUNK
        };
        let tail_len = (file_size - tail_offset) as usize;
        file.seek(SeekFrom::Start(tail_offset)).ok()?;
        if tail_len > 0 {
            let got = read_up_to(&mut file, &mut buf[..tail_len]).ok()?;
            if got > 0 {
                sha.update(&buf[..got]);
            }
        }
    }
    Some(sha.finalize().into())
}

fn compute_full_sha256_raw(
    file_path: &Path,
    buf: &mut [u8],
    cancel_ref: CancelTokenRef,
) -> Result<[u8; 32], bool> {
    let mut file = File::open(file_path).map_err(|_| false)?;
    let mut sha = Sha256::new();

    loop {
        if cancel_ref.is_cancelled() {
            return Err(true);
        }
        match file.read(buf) {
            Ok(0) => break,
            Ok(n) => sha.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(false),
        }
    }

    Ok(sha.finalize().into())
}

#[allow(clippy::too_many_arguments)]
fn walk_files_recursive<F>(
    root_dir: &Path,
    exclude_os_protected: bool,
    allowed_exts: &[String],
    min_size: u64,
    max_size: u64,
    cancel_token: *const i32,
    progress_cb: jc_disk_progress_callback_t,
    user_data: *mut c_void,
    files_scanned: &mut u64,
    bytes_scanned: &mut u64,
    cancelled: &mut bool,
    on_match: &mut F,
) where
    F: FnMut(&DiskDirEntry, &Path),
{
    if exclude_os_protected
        && (plat_disk::has_reparse_point_component(root_dir)
            || plat_disk::is_protected_system_subtree(root_dir))
    {
        return;
    }

    let mut stack = vec![root_dir.to_path_buf()];
    let mut entries = Vec::with_capacity(128);
    let mut throttler = ProgressThrottler::new(progress_cb, user_data);

    while let Some(cur_dir) = stack.pop() {
        // SAFETY: Cooperative cancellation inside traversal.
        if unsafe { cancel_requested(cancel_token) } {
            *cancelled = true;
            return;
        }
        throttler.maybe_emit(*files_scanned, *bytes_scanned, &cur_dir);

        if !plat_disk::enumerate_directory(&cur_dir, false, 0, &mut entries, None) {
            continue;
        }

        for ent in entries.drain(..) {
            // SAFETY: Cooperative cancellation per entry.
            if unsafe { cancel_requested(cancel_token) } {
                *cancelled = true;
                return;
            }
            if ent.is_reparse_or_symlink {
                continue;
            }
            if ent.is_directory {
                if exclude_os_protected && plat_disk::is_protected_system_subtree(&ent.full_path) {
                    continue;
                }
                stack.push(ent.full_path);
                continue;
            }
            if !ent.is_regular_file {
                continue;
            }

            *files_scanned = files_scanned.saturating_add(1);
            *bytes_scanned = bytes_scanned.saturating_add(ent.size_bytes);

            if ent.size_bytes < min_size {
                continue;
            }
            if max_size > 0 && ent.size_bytes > max_size {
                continue;
            }
            if exclude_os_protected && plat_disk::is_protected_leaf_file(&ent.full_path, &ent.name)
            {
                continue;
            }
            if !matches_filename_extension_filter(&ent.name, allowed_exts) {
                continue;
            }
            on_match(&ent, &cur_dir);
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
struct LargeCandidate {
    full_path: PathBuf,
    name: String,
    size_bytes: u64,
    mtime_ms: u64,
    atime_ms: u64,
    is_read_only: bool,
}

impl Ord for LargeCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.size_bytes
            .cmp(&other.size_bytes)
            .then_with(|| other.full_path.cmp(&self.full_path))
    }
}

impl PartialOrd for LargeCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Locate the top-N largest files above `min_size_bytes` using a bounded min-heap.
///
/// # Safety
/// Pointers inside `options` (`roots_csv`, `extension_filter_csv`, `cancel_token`,
/// `progress_cb`, `user_data`) must uphold C ABI validity rules for this call.
pub unsafe fn scan_large_files(
    options: &jc_large_file_scan_options_t,
) -> (*mut jc_large_file_scan_result_t, jc_status_t) {
    let t0 = Instant::now();
    let min_size = if options.min_size_bytes > 0 {
        options.min_size_bytes
    } else {
        100 * 1024 * 1024
    };
    let max_results = if options.max_results > 0 {
        options.max_results as usize
    } else {
        500
    };
    let exclude_os = options.exclude_os_protected != 0;

    // SAFETY: Caller supplies optional valid C string pointers.
    let roots_csv = unsafe { opt_cstr_lossy(options.roots_csv) };
    let ext_csv = unsafe { opt_cstr_lossy(options.extension_filter_csv) };
    let allowed_exts = split_tokens_csv(&ext_csv);
    let roots = resolve_scan_roots(&roots_csv);

    let mut top_heap: BinaryHeap<Reverse<LargeCandidate>> =
        BinaryHeap::with_capacity(max_results.saturating_add(1).min(4096));
    let mut total_files_scanned: u64 = 0;
    let mut total_bytes_scanned: u64 = 0;
    let mut total_matched_count: u64 = 0;
    let mut total_matched_bytes: u64 = 0;
    let mut cancelled = false;

    for root in &roots {
        if cancelled {
            break;
        }
        walk_files_recursive(
            root,
            exclude_os,
            &allowed_exts,
            min_size,
            0,
            options.cancel_token,
            options.progress_cb,
            options.user_data,
            &mut total_files_scanned,
            &mut total_bytes_scanned,
            &mut cancelled,
            &mut |ent, _parent_dir| {
                total_matched_count = total_matched_count.saturating_add(1);
                total_matched_bytes = total_matched_bytes.saturating_add(ent.size_bytes);

                let should_push = match top_heap.peek() {
                    None => true,
                    Some(Reverse(smallest)) => {
                        top_heap.len() < max_results || ent.size_bytes > smallest.size_bytes
                    }
                };
                if should_push {
                    if top_heap.len() >= max_results {
                        top_heap.pop();
                    }
                    top_heap.push(Reverse(LargeCandidate {
                        full_path: ent.full_path.clone(),
                        name: ent.name.clone(),
                        size_bytes: ent.size_bytes,
                        mtime_ms: ent.last_modified_ms,
                        atime_ms: ent.last_accessed_ms,
                        is_read_only: ent.is_read_only,
                    }));
                }
            },
        );
    }

    let mut top_items: Vec<(String, LargeCandidate)> = top_heap
        .into_iter()
        .map(|r| {
            let s = r.0.full_path.to_string_lossy().into_owned();
            (s, r.0)
        })
        .collect();
    top_items.sort_by(|a, b| {
        b.1.size_bytes
            .cmp(&a.1.size_bytes)
            .then_with(|| a.0.cmp(&b.0))
    });

    let c_items: Vec<jc_large_file_item_t> = top_items
        .into_iter()
        .map(|(full_path_str, src)| {
            // SAFETY: Plain `#[repr(C)]` zeroable struct.
            let mut dst: jc_large_file_item_t = unsafe { core::mem::zeroed() };
            copy_cstr(&mut dst.full_path, &full_path_str);
            copy_cstr(&mut dst.file_name, &src.name);
            let parent_dir_str = src
                .full_path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            copy_cstr(&mut dst.parent_dir, &parent_dir_str);
            let ext_lower = get_extension_lower(&src.name);
            copy_cstr(&mut dst.extension, &ext_lower);
            copy_cstr(&mut dst.category, classify_filename_category(&src.name));
            dst.is_locked = u32::from(plat_disk::is_file_locked(&src.full_path));
            dst.size_bytes = src.size_bytes;
            dst.last_modified_ms = src.mtime_ms;
            dst.last_accessed_ms = src.atime_ms;
            dst.is_read_only = u32::from(src.is_read_only);
            dst
        })
        .collect();

    let (items_ptr, item_count) = alloc_c_array(c_items);
    let res_ptr = into_raw_box(jc_large_file_scan_result_t {
        struct_size: size_of::<jc_large_file_scan_result_t>() as u32,
        abi_version: JC_CURRENT_ABI_VERSION,
        total_files_scanned,
        total_matched_count,
        total_matched_bytes,
        duration_ms: t0.elapsed().as_millis() as u64,
        item_count,
        was_cancelled: if cancelled { 1 } else { 0 },
        items: items_ptr,
    });
    (res_ptr, if cancelled { JC_ERROR_CANCELLED } else { JC_OK })
}

struct DupCandidate {
    full_path: PathBuf,
    size_bytes: u64,
    mtime_ms: u64,
    dev_id: u64,
    inode_id: u64,
    has_identity: bool,
}

struct DupMaterialized {
    full_path: PathBuf,
    full_path_str: String,
    sha256: [u8; 32],
    size_bytes: u64,
    mtime_ms: u64,
}

/// 3-stage duplicate detection: byte-size bucketing -> parallel hardlink dedup & 4 KiB
/// head/tail partial SHA-256 -> bounded parallel chunked full SHA-256 verification.
///
/// # Safety
/// Pointers inside `options` (`roots_csv`, `extension_filter_csv`, `cancel_token`,
/// `progress_cb`, `user_data`) must uphold C ABI validity rules for this call.
pub unsafe fn scan_duplicate_files(
    options: &jc_duplicate_scan_options_t,
) -> (*mut jc_duplicate_scan_result_t, jc_status_t) {
    let t0 = Instant::now();
    let min_size = if options.min_size_bytes > 0 {
        options.min_size_bytes
    } else {
        4096
    };
    let max_size = options.max_size_bytes;
    let max_groups = if options.max_groups > 0 {
        options.max_groups as usize
    } else {
        1000
    };
    let exclude_os = options.exclude_os_protected != 0;

    // SAFETY: Caller supplies optional valid C string pointers.
    let roots_csv = unsafe { opt_cstr_lossy(options.roots_csv) };
    let ext_csv = unsafe { opt_cstr_lossy(options.extension_filter_csv) };
    let allowed_exts = split_tokens_csv(&ext_csv);
    let roots = resolve_scan_roots(&roots_csv);

    let mut size_buckets: HashMap<u64, Vec<DupCandidate>> = HashMap::new();
    let use_seen_paths = roots.len() > 1;
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut total_files_scanned: u64 = 0;
    let mut total_bytes_scanned: u64 = 0;
    let mut cancelled = false;
    let cancel_ref = CancelTokenRef(options.cancel_token);

    for root in &roots {
        if cancelled {
            break;
        }
        walk_files_recursive(
            root,
            exclude_os,
            &allowed_exts,
            min_size,
            max_size,
            options.cancel_token,
            options.progress_cb,
            options.user_data,
            &mut total_files_scanned,
            &mut total_bytes_scanned,
            &mut cancelled,
            &mut |ent, _parent_dir| {
                if use_seen_paths {
                    let cmp_key = normalize_cmp_path(&ent.full_path);
                    if !seen_paths.insert(cmp_key) {
                        return;
                    }
                }
                size_buckets
                    .entry(ent.size_bytes)
                    .or_default()
                    .push(DupCandidate {
                        full_path: ent.full_path.clone(),
                        size_bytes: ent.size_bytes,
                        mtime_ms: ent.last_modified_ms,
                        dev_id: ent.dev_id,
                        inode_id: ent.inode_id,
                        has_identity: ent.has_identity,
                    });
            },
        );
    }

    // Stage 2A: Hardlink alias elimination (bounded parallel file identity lookup on Windows).
    let mut multi_buckets: Vec<Vec<DupCandidate>> = Vec::new();
    let mut id_coords: Vec<(usize, usize)> = Vec::new();
    for (_sz, group) in size_buckets {
        if group.len() >= 2 {
            let g_idx = multi_buckets.len();
            for (c_idx, cand) in group.iter().enumerate() {
                if !cand.has_identity {
                    id_coords.push((g_idx, c_idx));
                }
            }
            multi_buckets.push(group);
        }
    }

    if !cancelled && !id_coords.is_empty() {
        let (ids, id_cancelled) = run_scoped_indexed(
            id_coords.len(),
            cancel_ref,
            || (),
            |idx, _| {
                let (g_idx, c_idx) = id_coords[idx];
                Ok(plat_disk::get_file_identity(
                    &multi_buckets[g_idx][c_idx].full_path,
                ))
            },
        );
        if id_cancelled {
            cancelled = true;
        }
        for ((g_idx, c_idx), id_res) in id_coords.into_iter().zip(ids) {
            if let Some(Some((dev, ino, _nlink))) = id_res {
                let cand = &mut multi_buckets[g_idx][c_idx];
                cand.dev_id = dev;
                cand.inode_id = ino;
                cand.has_identity = true;
            }
        }
    }

    let mut partial_cands: Vec<DupCandidate> = Vec::new();
    if !cancelled {
        for group in multi_buckets {
            if cancel_ref.is_cancelled() {
                cancelled = true;
                break;
            }
            let mut seen_inodes: HashSet<(u64, u64)> = HashSet::with_capacity(group.len());
            let mut distinct_physical = Vec::with_capacity(group.len());
            for cand in group {
                if cand.has_identity
                    && cand.inode_id != 0
                    && !seen_inodes.insert((cand.dev_id, cand.inode_id))
                {
                    continue;
                }
                distinct_physical.push(cand);
            }
            if distinct_physical.len() >= 2 {
                partial_cands.extend(distinct_physical);
            }
        }
    }

    // Stage 2B: Parallel 4 KiB head/tail partial SHA-256 fingerprint using raw `[u8; 32]` digests.
    let mut partial_buckets: HashMap<(u64, [u8; 32]), Vec<DupCandidate>> = HashMap::new();
    if !cancelled && !partial_cands.is_empty() {
        let (p_hashes, p_cancelled) = run_scoped_indexed(
            partial_cands.len(),
            cancel_ref,
            || [0u8; 4096],
            |idx, buf| {
                let cand = &partial_cands[idx];
                compute_partial_hash_raw(&cand.full_path, cand.size_bytes, buf).ok_or(false)
            },
        );
        if p_cancelled {
            cancelled = true;
        } else {
            for (cand, h_opt) in partial_cands.into_iter().zip(p_hashes) {
                if let Some(p_digest) = h_opt {
                    partial_buckets
                        .entry((cand.size_bytes, p_digest))
                        .or_default()
                        .push(cand);
                }
            }
        }
    }

    // Stage 3: Bounded parallel chunked SHA-256 verification with caller-thread progress updates.
    struct ConfirmedGroup {
        reclaimable_bytes: u64,
        files: Vec<DupMaterialized>,
    }
    let mut confirmed_groups: Vec<ConfirmedGroup> = Vec::new();

    if !cancelled {
        let mut full_cands: Vec<DupCandidate> = Vec::new();
        for (_pkey, pgroup) in partial_buckets {
            if pgroup.len() >= 2 {
                full_cands.extend(pgroup);
            }
        }

        let mut full_buckets: HashMap<(u64, [u8; 32]), Vec<DupCandidate>> = HashMap::new();
        let mut hashed_files: u64 = 0;
        let mut hash_throttler = ProgressThrottler::new(options.progress_cb, options.user_data);

        const FULL_BATCH_SIZE: usize = 32;
        let mut drain_iter = full_cands.into_iter();
        loop {
            if cancel_ref.is_cancelled() {
                cancelled = true;
                break;
            }
            let batch_vec: Vec<DupCandidate> = drain_iter.by_ref().take(FULL_BATCH_SIZE).collect();
            if batch_vec.is_empty() {
                break;
            }
            hashed_files = hashed_files.saturating_add(1);
            hash_throttler.maybe_emit(hashed_files, total_bytes_scanned, &batch_vec[0].full_path);

            let (batch_res, batch_cancelled) = run_scoped_indexed(
                batch_vec.len(),
                cancel_ref,
                || vec![0u8; 256 * 1024],
                |local_idx, buf| {
                    compute_full_sha256_raw(&batch_vec[local_idx].full_path, buf, cancel_ref)
                },
            );
            if batch_cancelled {
                cancelled = true;
                break;
            }
            hashed_files = hashed_files.saturating_add((batch_vec.len() - 1) as u64);

            for (cand, r_opt) in batch_vec.into_iter().zip(batch_res) {
                if let Some(digest) = r_opt {
                    full_buckets
                        .entry((cand.size_bytes, digest))
                        .or_default()
                        .push(cand);
                }
            }
        }

        if !cancelled {
            for ((_sz, digest), fgroup) in full_buckets {
                if fgroup.len() < 2 {
                    continue;
                }
                let mut mat: Vec<DupMaterialized> = fgroup
                    .into_iter()
                    .map(|f| {
                        let full_path_str = f.full_path.to_string_lossy().into_owned();
                        DupMaterialized {
                            full_path: f.full_path,
                            full_path_str,
                            sha256: digest,
                            size_bytes: f.size_bytes,
                            mtime_ms: f.mtime_ms,
                        }
                    })
                    .collect();
                mat.sort_by(|a, b| {
                    a.mtime_ms
                        .cmp(&b.mtime_ms)
                        .then_with(|| a.full_path_str.len().cmp(&b.full_path_str.len()))
                        .then_with(|| a.full_path_str.cmp(&b.full_path_str))
                });
                let reclaimable = mat[0].size_bytes.saturating_mul((mat.len() - 1) as u64);
                confirmed_groups.push(ConfirmedGroup {
                    reclaimable_bytes: reclaimable,
                    files: mat,
                });
            }
        }
    }

    confirmed_groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| b.files.len().cmp(&a.files.len()))
    });

    let total_dup_groups = confirmed_groups.len() as u64;
    let total_dup_files: u64 = confirmed_groups.iter().map(|g| g.files.len() as u64).sum();
    let total_reclaimable: u64 = confirmed_groups.iter().map(|g| g.reclaimable_bytes).sum();

    if confirmed_groups.len() > max_groups {
        confirmed_groups.truncate(max_groups);
    }

    let mut flat_items: Vec<jc_duplicate_item_t> = Vec::new();
    for (idx_g, cg) in confirmed_groups.into_iter().enumerate() {
        let gid = (idx_g + 1) as u32;
        let copy_cnt = cg.files.len() as u32;
        let hex = cg
            .files
            .first()
            .map(|f| encode_hex_lower(&f.sha256))
            .unwrap_or_default();
        for (idx_f, f) in cg.files.into_iter().enumerate() {
            // SAFETY: Plain `#[repr(C)]` zeroable struct.
            let mut item: jc_duplicate_item_t = unsafe { core::mem::zeroed() };
            copy_cstr(&mut item.full_path, &f.full_path_str);
            let fname = f
                .full_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            copy_cstr(&mut item.file_name, &fname);
            let pdir = f
                .full_path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            copy_cstr(&mut item.parent_dir, &pdir);
            copy_cstr(&mut item.sha256_hex, &hex);
            copy_cstr(&mut item.category, classify_filename_category(&fname));
            item.size_bytes = f.size_bytes;
            item.last_modified_ms = f.mtime_ms;
            item.group_id = gid;
            item.group_copy_count = copy_cnt;
            item.suggested_keep = u32::from(idx_f == 0);
            item.is_locked = u32::from(plat_disk::is_file_locked(&f.full_path));
            flat_items.push(item);
        }
    }

    let (items_ptr, item_count) = alloc_c_array(flat_items);
    let res_ptr = into_raw_box(jc_duplicate_scan_result_t {
        struct_size: size_of::<jc_duplicate_scan_result_t>() as u32,
        abi_version: JC_CURRENT_ABI_VERSION,
        total_files_scanned,
        total_duplicate_groups: total_dup_groups,
        total_duplicate_files: total_dup_files,
        total_reclaimable_bytes: total_reclaimable,
        duration_ms: t0.elapsed().as_millis() as u64,
        item_count,
        was_cancelled: if cancelled { 1 } else { 0 },
        items: items_ptr,
    });
    (res_ptr, if cancelled { JC_ERROR_CANCELLED } else { JC_OK })
}

/// Execute validated user-selected path cleanup (Large File / Duplicate) with OS protection,
/// optional canonical root fence, TOCTOU size/mtime verification, lock check, and Trash batching.
///
/// # Safety
/// Pointers inside `options` (`items`, `allowed_roots_csv`, `test_trash_dir_override`,
/// `cancel_token`) must uphold C ABI validity rules for this call.
pub unsafe fn execute_path_cleanup(
    options: &jc_path_clean_options_t,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    if options.item_count > 0 && (options.items.is_null() || !options.items.is_aligned()) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let t0 = Instant::now();
    // SAFETY: Plain `#[repr(C)]` zeroable struct.
    *out_report = unsafe { core::mem::zeroed() };
    out_report.struct_size = size_of::<jc_cleanup_report_t>() as u32;
    out_report.abi_version = JC_CURRENT_ABI_VERSION;
    out_report.selected_count = options.item_count as u64;

    if options.item_count == 0 {
        return JC_OK;
    }

    // SAFETY: Caller supplies optional valid C string pointers.
    let allowed_csv = unsafe { opt_cstr_lossy(options.allowed_roots_csv) };
    let allowed_roots = split_roots_csv(&allowed_csv);
    let mut allowed_fence = CanonicalRootFence::new();
    for r in &allowed_roots {
        allowed_fence.add_root(r);
    }

    let trash_override_str = unsafe { opt_cstr_lossy(options.test_trash_dir_override) };
    let trash_override =
        (!trash_override_str.is_empty()).then(|| PathBuf::from(&trash_override_str));
    let is_dry_run = options.is_dry_run != 0;

    // SAFETY: Caller validated non-null, aligned `items` slice of length `item_count`.
    let items_slice =
        unsafe { core::slice::from_raw_parts(options.items, options.item_count as usize) };
    let mut seen_batch_paths = HashSet::new();
    let mut pending_trash = Vec::new();
    let mut cancelled = false;

    for item in items_slice {
        // SAFETY: Cooperative cancel polling per item.
        if unsafe { cancel_requested(options.cancel_token) } {
            cancelled = true;
            break;
        }

        let full_path_str = cstr_array_lossy(&item.full_path);
        if full_path_str.is_empty() {
            out_report.skipped_count += 1;
            continue;
        }
        let full_path = PathBuf::from(&full_path_str);

        if plat_disk::is_protected_system_path(&full_path) {
            out_report.skipped_count += 1;
            continue;
        }
        if !allowed_roots.is_empty() && !allowed_fence.contains(&full_path) {
            out_report.skipped_count += 1;
            continue;
        }

        let cmp_key = normalize_cmp_path(&full_path);
        if !seen_batch_paths.insert(cmp_key) {
            out_report.skipped_count += 1;
            continue;
        }

        let Some(st) = plat_disk::get_file_stats(&full_path) else {
            out_report.failed_count += 1;
            continue;
        };
        if !st.exists || !st.is_regular || st.is_reparse_or_symlink {
            out_report.skipped_count += 1;
            continue;
        }
        if item.expected_size_bytes > 0 && st.size_bytes != item.expected_size_bytes {
            out_report.skipped_count += 1;
            continue;
        }
        if item.expected_mtime_ms > 0 && st.mtime_ms != item.expected_mtime_ms {
            out_report.skipped_count += 1;
            continue;
        }
        if plat_disk::is_file_locked(&full_path) {
            out_report.skipped_count += 1;
            continue;
        }

        enqueue_or_execute_removal(
            full_path,
            st.size_bytes,
            options.delete_mode,
            is_dry_run,
            trash_override.as_deref(),
            options.cancel_token,
            &mut pending_trash,
            out_report,
            &mut cancelled,
        );
        if cancelled {
            break;
        }
    }

    if !cancelled {
        flush_pending_trash_batch(
            &mut pending_trash,
            trash_override.as_deref(),
            options.cancel_token,
            out_report,
            &mut cancelled,
        );
    }

    out_report.duration_ms = t0.elapsed().as_millis() as u64;
    if cancelled {
        out_report.was_cancelled = 1;
        return JC_ERROR_CANCELLED;
    }
    if out_report.failed_count > 0 || out_report.skipped_count > 0 {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    JC_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_category_and_ext_filter_handle_edge_cases() {
        assert_eq!(classify_filename_category("MOVIE.MKV"), "Videos");
        assert_eq!(
            classify_filename_category("Archive.TAR.Gz"),
            "Archives & Images"
        );
        assert_eq!(
            classify_filename_category("setup.AppImage"),
            "Apps & Installers"
        );
        assert_eq!(classify_filename_category(".hidden"), "Other");
        assert_eq!(classify_filename_category("trailing."), "Other");
        assert_eq!(
            classify_filename_category("file.verylongextensionbeyondsixteenbytes"),
            "Other"
        );

        let exts = vec![".mkv".to_string(), "zip".to_string()];
        assert!(matches_filename_extension_filter("Clip.MKV", &exts));
        assert!(matches_filename_extension_filter("bundle.ZIP", &exts));
        assert!(!matches_filename_extension_filter(".mkv", &exts));
        assert!(!matches_filename_extension_filter("notes.txt", &exts));
    }

    #[test]
    fn parallel_duplicate_and_space_rollup_preserve_accuracy() {
        let base = std::env::temp_dir().join(format!("jc_core_ds_p2_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let sub_a = base.join("alpha");
        let sub_b = base.join("beta").join("deep");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();

        // 12 candidate files (>= 6 triggers multi-threaded scoped worker pool):
        // 3 groups x 3 identical files (8 KiB) + 3 distinct-content 8 KiB files
        let p_g1_1 = sub_a.join("g1_keep.bin");
        let p_g1_2 = sub_b.join("g1_dup_b.bin");
        let p_g1_3 = base.join("g1_dup_c.bin");
        let payload1 = vec![0x11u8; 8192];
        let payload2 = vec![0x22u8; 8192];
        let payload3 = vec![0x33u8; 8192];
        for (i, payload) in [payload1, payload2, payload3].into_iter().enumerate() {
            let paths = [
                base.join(format!("grp{i}_copy0.dat")),
                sub_a.join(format!("grp{i}_copy1.dat")),
                sub_b.join(format!("grp{i}_copy2.dat")),
            ];
            for p in &paths {
                fs::write(p, &payload).unwrap();
            }
        }
        // Decoy files with identical head/tail 4 KiB but different middle byte at offset 4096 (for 12 KiB)
        let mut d1 = vec![0x44u8; 12288];
        let mut d2 = vec![0x44u8; 12288];
        d1[5000] = 0xAA;
        d2[5000] = 0xBB;
        fs::write(&p_g1_1, &d1).unwrap();
        fs::write(&p_g1_2, &d2).unwrap();
        fs::write(&p_g1_3, vec![0x55u8; 8192]).unwrap();

        let root_c = CString::new(base.to_string_lossy().as_ref()).unwrap();
        let mut dup_opts: jc_duplicate_scan_options_t = unsafe { core::mem::zeroed() };
        dup_opts.struct_size = size_of::<jc_duplicate_scan_options_t>() as u32;
        dup_opts.abi_version = JC_CURRENT_ABI_VERSION;
        dup_opts.roots_csv = root_c.as_ptr();
        dup_opts.min_size_bytes = 4096;
        dup_opts.max_groups = 100;
        dup_opts.exclude_os_protected = 1;

        let (dup_res, st) = unsafe { scan_duplicate_files(&dup_opts) };
        assert_eq!(st, JC_OK);
        unsafe {
            assert_eq!((*dup_res).total_duplicate_groups, 3);
            assert_eq!((*dup_res).total_duplicate_files, 9);
            assert_eq!((*dup_res).total_reclaimable_bytes, 3 * 2 * 8192);
            let items =
                core::slice::from_raw_parts((*dup_res).items, (*dup_res).item_count as usize);
            let keep_cnt = items.iter().filter(|it| it.suggested_keep != 0).count();
            assert_eq!(keep_cnt, 3);
            jc_abi::free_c_array((*dup_res).items, (*dup_res).item_count);
            jc_abi::free_c_boxed(dup_res);
        }

        let mut space_opts: jc_space_analysis_options_t = unsafe { core::mem::zeroed() };
        space_opts.struct_size = size_of::<jc_space_analysis_options_t>() as u32;
        space_opts.abi_version = JC_CURRENT_ABI_VERSION;
        space_opts.root_path = root_c.as_ptr();
        space_opts.max_depth = 3;
        space_opts.max_nodes = 100;
        space_opts.skip_os_protected_subtrees = 1;

        let (sp_res, sp_st) = unsafe { analyze_disk_space(&space_opts) }.unwrap();
        assert_eq!(sp_st, JC_OK);
        unsafe {
            assert_eq!((*sp_res).total_files_scanned, 12);
            assert_eq!((*sp_res).total_scanned_bytes, 10 * 8192 + 2 * 12288);
            let nodes = core::slice::from_raw_parts((*sp_res).nodes, (*sp_res).node_count as usize);
            let beta_node = nodes
                .iter()
                .find(|n| n.is_directory != 0 && cstr_array_lossy(&n.name) == "beta")
                .expect("beta folder must appear in display nodes");
            // beta contains beta/deep with 3*8192 + 1*12288 = 36864 bytes across 4 files
            assert_eq!(beta_node.size_bytes, 3 * 8192 + 12288);
            assert_eq!(beta_node.file_count, 4);
            assert_eq!(beta_node.dir_count, 1);
            jc_abi::free_c_array((*sp_res).nodes, (*sp_res).node_count);
            jc_abi::free_c_array((*sp_res).categories, (*sp_res).category_count);
            jc_abi::free_c_boxed(sp_res);
        }

        let _ = fs::remove_dir_all(&base);
    }
}
