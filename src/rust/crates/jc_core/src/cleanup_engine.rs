//! Quick Junk Cleaner engine combining CLI-parity targets with strict preview/TOCTOU safety.

use core::ffi::c_char;
use core::mem::size_of;
use core::slice;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use jc_abi::types::*;
use jc_abi::{alloc_c_array, cancel_requested, copy_cstr, cstr_to_str, into_raw_box};

use crate::path_safety::{
    has_reparse_ancestor_inside, is_canon_prefix_strict, is_excluded_junk_filename, is_file_locked,
    is_linux_runtime_protected_name, is_safe_cleanup_root, is_symlink_or_reparse_point,
    normalize_cmp_path, platform_quick_clean_targets, validate_relative_path, weakly_canonical,
};

const QUICK_CLEAN_MAX_ITEMS: usize = 5000;

struct ResolvedTarget {
    target_id: &'static str,
    label: Option<&'static str>,
    raw_root: PathBuf,
    canon_root: PathBuf,
    risk_level: u32,
}

fn c_char_buf_to_str(buf: &[c_char]) -> &str {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let bytes: &[u8] = unsafe { slice::from_raw_parts(buf.as_ptr().cast::<u8>(), len) };
    core::str::from_utf8(bytes).unwrap_or("")
}

fn system_time_to_epoch_ms(st: SystemTime) -> u64 {
    st.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn resolve_scan_targets(
    custom_root_override: Option<&str>,
) -> Result<Vec<ResolvedTarget>, JcStatus> {
    if let Some(raw_override) = custom_root_override
        && !raw_override.is_empty()
    {
        let root = PathBuf::from(raw_override);
        if !is_safe_cleanup_root(&root) {
            return Err(JC_ERROR_INVALID_ARGUMENT);
        }
        if !root.exists() || !root.is_dir() {
            return Err(JC_ERROR_IO_ERROR);
        }
        let canon = weakly_canonical(&root).map_err(|_| JC_ERROR_IO_ERROR)?;
        return Ok(vec![ResolvedTarget {
            target_id: "user_temp",
            label: None,
            raw_root: root,
            canon_root: canon,
            risk_level: JC_RISK_LOW,
        }]);
    }

    let mut targets = Vec::new();
    let mut seen_canon_roots = HashSet::new();
    for (target_id, label, raw_root, risk_level) in platform_quick_clean_targets() {
        if !raw_root.exists() || !raw_root.is_dir() || !is_safe_cleanup_root(&raw_root) {
            continue;
        }
        let Ok(canon_root) = weakly_canonical(&raw_root) else {
            continue;
        };
        let key = normalize_cmp_path(&canon_root);
        if !seen_canon_roots.insert(key) {
            continue;
        }
        targets.push(ResolvedTarget {
            target_id,
            label: Some(label),
            raw_root,
            canon_root,
            risk_level,
        });
    }

    if targets.is_empty() {
        return Err(JC_ERROR_IO_ERROR);
    }
    Ok(targets)
}

#[allow(clippy::too_many_arguments)]
fn scan_dir_recursive(
    target: &ResolvedTarget,
    current_dir: &Path,
    current_depth: u32,
    max_depth: u32,
    min_age_seconds: u32,
    now_sys: SystemTime,
    seen_files: &mut HashSet<String>,
    out_items: &mut Vec<jc_cleanup_item_t>,
    out_total_bytes: &mut u64,
) {
    if current_depth > max_depth || out_items.len() >= QUICK_CLEAN_MAX_ITEMS {
        return;
    }

    let Ok(entries) = fs::read_dir(current_dir) else {
        return;
    };

    for entry in entries.flatten() {
        if out_items.len() >= QUICK_CLEAN_MAX_ITEMS {
            break;
        }
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if is_linux_runtime_protected_name(fname) {
            continue;
        }
        // NEVER follow symlinks or Windows reparse points (junctions / mount points)
        if is_symlink_or_reparse_point(&path) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };

        if meta.is_dir() {
            // Re-verify canonical containment when descending into subdirectories; regular files
            // inside an already-verified non-reparse directory cannot escape without traversal.
            let Ok(canon_sub) = weakly_canonical(&path) else {
                continue;
            };
            if !is_canon_prefix_strict(&canon_sub, &target.canon_root) {
                continue;
            }
            scan_dir_recursive(
                target,
                &path,
                current_depth + 1,
                max_depth,
                min_age_seconds,
                now_sys,
                seen_files,
                out_items,
                out_total_bytes,
            );
            continue;
        }

        if !meta.is_file() || is_excluded_junk_filename(fname) {
            continue;
        }

        let Ok(modified) = meta.modified() else {
            continue;
        };
        if min_age_seconds > 0 {
            let age_secs = now_sys
                .duration_since(modified)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if age_secs < u64::from(min_age_seconds) {
                continue;
            }
        }

        let Ok(rel_path) = path.strip_prefix(&target.raw_root) else {
            continue;
        };
        let rel_str = rel_path.to_string_lossy();
        if rel_str.is_empty() {
            continue;
        }

        let file_key = normalize_cmp_path(&path);
        if !seen_files.insert(file_key) {
            continue;
        }

        let size_bytes = meta.len();
        let locked = is_file_locked(&path);

        let mut item = jc_cleanup_item_t {
            target_id: [0; 32],
            relative_path: [0; 260],
            display_path: [0; 260],
            size_bytes,
            last_modified_ms: system_time_to_epoch_ms(modified),
            risk_level: target.risk_level,
            is_locked: if locked { 1 } else { 0 },
        };
        copy_cstr(&mut item.target_id, target.target_id);
        copy_cstr(&mut item.relative_path, &rel_str);
        match target.label {
            Some(lbl) => copy_cstr(&mut item.display_path, &format!("[{lbl}] {fname}")),
            None => copy_cstr(&mut item.display_path, fname),
        }

        *out_total_bytes = out_total_bytes.saturating_add(size_bytes);
        out_items.push(item);
    }
}

/// Scan allow-listed Quick Cleaner targets into a C ABI heap result.
///
/// # Safety
/// Option pointers validated by caller via `with_in_struct`.
pub fn scan_cleanup_targets(
    options: &jc_scan_options_t,
) -> Result<*mut jc_scan_result_t, JcStatus> {
    let custom_override = unsafe { cstr_to_str(options.custom_root_override) };
    if !options.custom_root_override.is_null() && custom_override.is_none() {
        return Err(JC_ERROR_INVALID_ARGUMENT);
    }

    let targets = resolve_scan_targets(custom_override)?;
    let max_depth = if options.max_depth > 0 {
        options.max_depth
    } else {
        5
    };
    let now_sys = SystemTime::now();

    let mut items = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut seen_files = HashSet::new();

    for target in &targets {
        if items.len() >= QUICK_CLEAN_MAX_ITEMS {
            break;
        }
        scan_dir_recursive(
            target,
            &target.raw_root,
            1,
            max_depth,
            options.min_age_seconds,
            now_sys,
            &mut seen_files,
            &mut items,
            &mut total_bytes,
        );
    }

    let total_candidates = items.len() as u64;
    let (items_ptr, item_count) = alloc_c_array(items);
    let res = jc_scan_result_t {
        struct_size: size_of::<jc_scan_result_t>() as u32,
        abi_version: JC_CURRENT_ABI_VERSION,
        total_candidates_count: total_candidates,
        total_estimated_bytes: total_bytes,
        item_count,
        reserved: 0,
        items: items_ptr,
    };
    Ok(into_raw_box(res))
}

/// Execute user-confirmed deletion across validated Quick Cleaner candidates.
///
/// # Safety
/// Caller guarantees `options` is validated via `with_in_struct`.
pub fn execute_cleanup(
    options: &jc_cleanup_options_t,
    out_report: &mut jc_cleanup_report_t,
) -> JcStatus {
    let start = Instant::now();

    out_report.selected_count = u64::from(options.item_count);
    out_report.deleted_count = 0;
    out_report.skipped_count = 0;
    out_report.failed_count = 0;
    out_report.actual_bytes_deleted = 0;
    out_report.was_cancelled = 0;
    out_report.reserved = 0;

    if options.item_count > 0 && (options.items.is_null() || !options.items.is_aligned()) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let custom_override = unsafe { cstr_to_str(options.custom_root_override) };
    if !options.custom_root_override.is_null() && custom_override.is_none() {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let targets = match resolve_scan_targets(custom_override) {
        Ok(t) => t,
        Err(st) => return st,
    };
    let target_map: HashMap<&str, ResolvedTarget> =
        targets.into_iter().map(|t| (t.target_id, t)).collect();

    let items: &[jc_cleanup_item_t] = if options.item_count == 0 {
        &[]
    } else {
        // SAFETY: Non-null, aligned pointer and count checked above.
        unsafe { slice::from_raw_parts(options.items, options.item_count as usize) }
    };

    let mut cancelled = false;
    for item in items {
        // SAFETY: cancel_token checked for non-null & aligned inside cancel_requested.
        if unsafe { cancel_requested(options.cancel_token) } {
            cancelled = true;
            break;
        }

        let target_id = c_char_buf_to_str(&item.target_id);
        let rel_raw = c_char_buf_to_str(&item.relative_path);

        let Some(target) = target_map.get(target_id) else {
            out_report.skipped_count += 1;
            continue;
        };
        let Some(rel_path) = validate_relative_path(rel_raw) else {
            out_report.skipped_count += 1;
            continue;
        };

        let full_path = target.raw_root.join(&rel_path);
        if has_reparse_ancestor_inside(&full_path, &target.raw_root) {
            out_report.skipped_count += 1;
            continue;
        }
        let Ok(canon_cand) = weakly_canonical(&full_path) else {
            out_report.skipped_count += 1;
            continue;
        };
        if !is_canon_prefix_strict(&canon_cand, &target.canon_root) {
            out_report.skipped_count += 1;
            continue;
        }

        if is_symlink_or_reparse_point(&full_path) {
            out_report.skipped_count += 1;
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&full_path) else {
            out_report.skipped_count += 1;
            continue;
        };
        if !meta.is_file() {
            out_report.skipped_count += 1;
            continue;
        }
        let Some(fname) = full_path.file_name().and_then(|s| s.to_str()) else {
            out_report.skipped_count += 1;
            continue;
        };
        if is_excluded_junk_filename(fname) || is_linux_runtime_protected_name(fname) {
            out_report.skipped_count += 1;
            continue;
        }

        if options.is_dry_run != 0 {
            out_report.deleted_count += 1;
            out_report.actual_bytes_deleted += item.size_bytes;
        } else {
            if is_file_locked(&full_path) {
                out_report.skipped_count += 1;
                continue;
            }
            match fs::remove_file(&full_path) {
                Ok(()) => {
                    out_report.deleted_count += 1;
                    out_report.actual_bytes_deleted += meta.len();
                }
                Err(_) => {
                    out_report.failed_count += 1;
                }
            }
        }
    }

    out_report.duration_ms = start.elapsed().as_millis() as u64;
    if cancelled {
        out_report.was_cancelled = 1;
        return JC_ERROR_CANCELLED;
    }
    if out_report.failed_count > 0 || out_report.skipped_count > 0 {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    JC_OK
}
