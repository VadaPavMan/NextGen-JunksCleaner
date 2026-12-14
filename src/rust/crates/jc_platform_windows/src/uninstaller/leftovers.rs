//! Scoped Windows leftover file, shortcut, and registry scanner and cleaner.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::ptr::null_mut;
use std::time::Instant;

use jc_abi::ffi::copy_cstr;
use jc_abi::types::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS,
    KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS,
    RegDeleteTreeW, RegDeleteValueW, RegQueryValueExW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
    IShellLinkW, SLGP_RAWPATH, ShellLink,
};
use windows::core::{Interface, PCWSTR};

use super::{
    ComGuard, RegKeyGuard, enumerate_registry_subkeys, get_current_user_sid, get_known_folder,
    is_safe_app_directory, normalize_path_key, normalized_key_no_canon, read_reg_string,
    strip_quotes, to_wide_z, wide_slice_to_string,
};
use crate::disk::enumerate_directory;
use crate::fs_ops::{is_file_locked, is_symlink_or_reparse_point};
use jc_abi::disk_model::DiskDirEntry;

const DEFAULT_LEFTOVER_MAX_DEPTH: u32 = 6;
const SHORTCUT_SCAN_DEPTH: u32 = 3;
const REG_DELETE_RIGHT: u32 = 0x0001_0000;

fn canonical_clean_path(path: &Path) -> Option<PathBuf> {
    let canon = fs::canonicalize(path).ok()?;
    let raw = canon.to_string_lossy();
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            format!(r"\\{unc}")
        } else {
            rest.to_string()
        }
    } else {
        raw.into_owned()
    };
    Some(PathBuf::from(stripped))
}

fn has_parent_traversal(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

fn is_contained_within_root(candidate: &Path, root: &Path) -> bool {
    if has_parent_traversal(candidate) || has_parent_traversal(root) {
        return false;
    }
    let c_key = normalize_path_key(candidate);
    let r_key = normalize_path_key(root);
    if c_key.is_empty() || r_key.is_empty() {
        return false;
    }
    key_contained_within(&c_key, &r_key)
}

fn has_reparse_ancestor_within(leaf: &Path, root: &Path) -> bool {
    let Some(norm_root) = canonical_clean_path(root) else {
        return true;
    };
    let root_key = normalize_path_key(&norm_root);
    let mut cur = leaf.to_path_buf();
    loop {
        if is_symlink_or_reparse_point(&cur) {
            return true;
        }
        if normalize_path_key(&cur) == root_key {
            return false;
        }
        let Some(parent) = cur.parent() else {
            return false;
        };
        if parent == cur {
            return false;
        }
        cur = parent.to_path_buf();
    }
}

fn is_generic_name_token(lower_token: &str) -> bool {
    if lower_token.chars().count() < 4 {
        return true;
    }
    matches!(
        lower_token,
        "microsoft"
            | "windows"
            | "program"
            | "programs"
            | "common"
            | "system"
            | "default"
            | "users"
            | "user"
            | "appdata"
            | "local"
            | "roaming"
            | "programdata"
            | "software"
            | "installer"
            | "setup"
            | "update"
            | "updates"
            | "application"
            | "applications"
            | "corporation"
            | "inc."
            | "ltd."
            | "llc"
            | "gmbh"
            | "technologies"
            | "solutions"
    )
}

fn name_matches_app_folder(dir_name: &str, app_name: &str, publisher: &str) -> bool {
    let d = dir_name.trim().to_lowercase();
    let a = app_name.trim().to_lowercase();
    if d.is_empty() || is_generic_name_token(&d) {
        return false;
    }
    if !a.is_empty() && !is_generic_name_token(&a) {
        if d == a {
            return true;
        }
        if a.chars().count() >= 5 && d.contains(&a) {
            return true;
        }
    }
    let p = publisher.trim().to_lowercase();
    p.chars().count() >= 5 && !is_generic_name_token(&p) && d == p
}

struct ShortcutTargetResolver {
    link: IShellLinkW,
    persist: IPersistFile,
}

impl ShortcutTargetResolver {
    fn new() -> Option<Self> {
        // SAFETY: Creates ShellLink COM object within active STA apartment for batch `.lnk` loads.
        let link =
            unsafe { CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                .ok()?;
        let persist = link.cast::<IPersistFile>().ok()?;
        Some(Self { link, persist })
    }

    fn resolve(&self, lnk_path: &Path) -> String {
        let lnk_w = to_wide_z(&lnk_path.to_string_lossy());
        // SAFETY: `lnk_w` is NUL-terminated UTF-16 `.lnk` file path.
        if unsafe { self.persist.Load(PCWSTR(lnk_w.as_ptr()), STGM_READ) }.is_err() {
            return String::new();
        }
        let mut target_buf = [0u16; 520];
        // SAFETY: `target_buf` receives raw path target up to buffer capacity.
        if unsafe {
            self.link
                .GetPath(&mut target_buf, null_mut(), SLGP_RAWPATH.0 as u32)
        }
        .is_ok()
        {
            wide_slice_to_string(&target_buf).trim().to_string()
        } else {
            String::new()
        }
    }
}

fn key_contained_within(cand_key: &str, root_key: &str) -> bool {
    cand_key == root_key
        || (cand_key.starts_with(root_key)
            && cand_key.as_bytes().get(root_key.len()).copied() == Some(b'\\'))
}

struct FileScanCtx<'a> {
    is_cancelled: &'a dyn Fn() -> bool,
    items: Vec<jc_leftover_item_t>,
    seen_paths: HashSet<String>,
    total_bytes: u64,
    was_cancelled: bool,
}

fn collect_files_in_approved_dir(
    ctx: &mut FileScanCtx<'_>,
    dir_root: &Path,
    category: u32,
    max_depth: u32,
) {
    if !is_safe_app_directory(dir_root)
        || !dir_root.is_dir()
        || is_symlink_or_reparse_point(dir_root)
    {
        return;
    }
    let Some(norm_root) = canonical_clean_path(dir_root) else {
        return;
    };
    let approved_root_str = norm_root.to_string_lossy().into_owned();
    let norm_root_key = normalized_key_no_canon(&norm_root);

    let mut stack: Vec<(PathBuf, u32)> = vec![(norm_root, 0)];
    let mut dir_entries: Vec<DiskDirEntry> = Vec::with_capacity(64);
    while let Some((cur_dir, depth)) = stack.pop() {
        if (ctx.is_cancelled)() {
            ctx.was_cancelled = true;
            return;
        }
        if !enumerate_directory(&cur_dir, false, 0, &mut dir_entries, None) {
            continue;
        }
        for ent in dir_entries.drain(..) {
            if (ctx.is_cancelled)() {
                ctx.was_cancelled = true;
                return;
            }
            if ent.is_reparse_or_symlink || has_parent_traversal(&ent.full_path) {
                continue;
            }
            let key = normalized_key_no_canon(&ent.full_path);
            if !key_contained_within(&key, &norm_root_key) {
                continue;
            }
            if ent.is_directory {
                if depth < max_depth && !is_symlink_or_reparse_point(&ent.full_path) {
                    stack.push((ent.full_path, depth + 1));
                }
            } else if ent.is_regular_file {
                if !ctx.seen_paths.insert(key) {
                    continue;
                }
                // SAFETY: `jc_leftover_item_t` is a plain C ABI struct of integers and byte buffers.
                let mut item: jc_leftover_item_t = unsafe { std::mem::zeroed() };
                copy_cstr(&mut item.full_path, &ent.full_path.to_string_lossy());
                copy_cstr(&mut item.approved_root, &approved_root_str);
                item.size_bytes = ent.size_bytes;
                item.category = category;
                item.is_locked = u32::from(is_file_locked(&ent.full_path));
                ctx.items.push(item);
                ctx.total_bytes = ctx.total_bytes.saturating_add(ent.size_bytes);
            }
        }
    }
}

fn scan_appdata_base(
    ctx: &mut FileScanCtx<'_>,
    base_dir: &Path,
    category: u32,
    app_name: &str,
    publisher: &str,
    max_depth: u32,
) {
    if !base_dir.is_dir() || is_symlink_or_reparse_point(base_dir) {
        return;
    }
    let pub_trimmed = publisher.trim();
    let app_trimmed = app_name.trim();
    let mut entries = Vec::with_capacity(64);
    let _ = enumerate_directory(base_dir, false, 0, &mut entries, None);
    for ent in entries {
        if (ctx.is_cancelled)() {
            ctx.was_cancelled = true;
            return;
        }
        if !ent.is_directory
            || ent.is_reparse_or_symlink
            || is_symlink_or_reparse_point(&ent.full_path)
        {
            continue;
        }
        if name_matches_app_folder(&ent.name, app_name, "") {
            collect_files_in_approved_dir(ctx, &ent.full_path, category, max_depth);
        } else if !pub_trimmed.is_empty()
            && !is_generic_name_token(&pub_trimmed.to_lowercase())
            && ent.name.trim().eq_ignore_ascii_case(pub_trimmed)
            && !app_trimmed.is_empty()
        {
            let pub_sub = ent.full_path.join(app_trimmed);
            if pub_sub.is_dir() {
                collect_files_in_approved_dir(ctx, &pub_sub, category, max_depth);
            }
        }
        if ctx.was_cancelled {
            return;
        }
    }
}

fn scan_shortcuts_dir(
    ctx: &mut FileScanCtx<'_>,
    sc_root: &Path,
    app_name: &str,
    norm_install_loc: &str,
    max_depth: u32,
) {
    if !sc_root.is_dir() || is_symlink_or_reparse_point(sc_root) {
        return;
    }
    let Some(norm_root) = canonical_clean_path(sc_root) else {
        return;
    };
    let approved_root_str = norm_root.to_string_lossy().into_owned();
    let norm_root_key = normalized_key_no_canon(&norm_root);
    let app_trimmed_l = app_name.trim().to_lowercase();
    let mut resolver: Option<ShortcutTargetResolver> = None;
    let mut resolver_attempted = false;

    let mut stack: Vec<(PathBuf, u32)> = vec![(norm_root, 0)];
    let mut dir_entries: Vec<DiskDirEntry> = Vec::with_capacity(64);
    while let Some((cur_dir, depth)) = stack.pop() {
        if (ctx.is_cancelled)() {
            ctx.was_cancelled = true;
            return;
        }
        if !enumerate_directory(&cur_dir, false, 0, &mut dir_entries, None) {
            continue;
        }
        for ent in dir_entries.drain(..) {
            if (ctx.is_cancelled)() {
                ctx.was_cancelled = true;
                return;
            }
            if ent.is_reparse_or_symlink || has_parent_traversal(&ent.full_path) {
                continue;
            }
            let key = normalized_key_no_canon(&ent.full_path);
            if !key_contained_within(&key, &norm_root_key) {
                continue;
            }
            if ent.is_directory {
                if depth < max_depth && !is_symlink_or_reparse_point(&ent.full_path) {
                    stack.push((ent.full_path, depth + 1));
                }
                continue;
            }
            if !ent.is_regular_file {
                continue;
            }
            let is_lnk = ent
                .full_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            if !is_lnk {
                continue;
            }

            if !resolver_attempted {
                resolver = ShortcutTargetResolver::new();
                resolver_attempted = true;
            }

            let mut matched = false;
            let target = resolver
                .as_ref()
                .map(|r| r.resolve(&ent.full_path))
                .unwrap_or_default();
            if !target.is_empty()
                && !target.to_ascii_lowercase().contains("msiexec.exe")
                && !norm_install_loc.is_empty()
            {
                let norm_target = normalize_path_key(Path::new(&target));
                if key_contained_within(&norm_target, norm_install_loc) {
                    matched = true;
                }
            }
            if !matched
                && app_trimmed_l.chars().count() >= 5
                && !is_generic_name_token(&app_trimmed_l)
            {
                let stem = ent
                    .full_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if stem == app_trimmed_l {
                    matched = true;
                }
            }
            if !matched {
                continue;
            }

            if !ctx.seen_paths.insert(key) {
                continue;
            }
            // SAFETY: `jc_leftover_item_t` is a plain C ABI struct of integers and byte buffers.
            let mut item: jc_leftover_item_t = unsafe { std::mem::zeroed() };
            copy_cstr(&mut item.full_path, &ent.full_path.to_string_lossy());
            copy_cstr(&mut item.approved_root, &approved_root_str);
            item.size_bytes = ent.size_bytes;
            item.category = JC_LEFTOVER_SHORTCUT;
            item.is_locked = u32::from(is_file_locked(&ent.full_path));
            ctx.items.push(item);
            ctx.total_bytes = ctx.total_bytes.saturating_add(ent.size_bytes);
        }
    }
}

fn shortcut_parent_roots() -> &'static [String] {
    static ROOTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(|| {
        let _com = ComGuard::init_apartment();
        let mut out = Vec::new();
        for fid in [
            &FOLDERID_Programs,
            &FOLDERID_CommonPrograms,
            &FOLDERID_Desktop,
            &FOLDERID_PublicDesktop,
        ] {
            if let Some(p) = get_known_folder(fid) {
                let k = normalize_path_key(&p);
                if !k.is_empty() {
                    out.push(k);
                }
            }
        }
        out
    })
}

fn is_safe_shortcut_parent(candidate: &Path, allow_custom_test_root: bool) -> bool {
    if candidate.as_os_str().is_empty() {
        return false;
    }
    let cand_key = normalize_path_key(candidate);
    if shortcut_parent_roots()
        .iter()
        .any(|base| key_contained_within(&cand_key, base))
    {
        return true;
    }
    allow_custom_test_root && is_safe_app_directory(candidate)
}

/// Scan allow-listed filesystem leftovers (validated InstallDir, AppData, ProgramData, Start Menu/Desktop).
pub fn scan_app_leftovers(
    app_name: &str,
    publisher: &str,
    install_location: &str,
    test_roots_override: Option<&str>,
    max_depth: u32,
    is_cancelled: &dyn Fn() -> bool,
) -> (Vec<jc_leftover_item_t>, u64, bool) {
    let effective_depth = if max_depth > 0 {
        max_depth
    } else {
        DEFAULT_LEFTOVER_MAX_DEPTH
    };

    let _com = ComGuard::init_apartment();
    let mut ctx = FileScanCtx {
        is_cancelled,
        items: Vec::new(),
        seen_paths: HashSet::new(),
        total_bytes: 0,
        was_cancelled: false,
    };
    let mut norm_install_loc = String::new();

    if !install_location.is_empty() {
        let cleaned = strip_quotes(install_location);
        let ipath = Path::new(&cleaned);
        if is_safe_app_directory(ipath) {
            norm_install_loc = normalize_path_key(ipath);
            collect_files_in_approved_dir(
                &mut ctx,
                ipath,
                JC_LEFTOVER_INSTALL_DIR,
                effective_depth,
            );
        }
    }

    if !ctx.was_cancelled {
        if let Some(override_roots) = test_roots_override.filter(|s| !s.is_empty()) {
            for token in override_roots.split(';') {
                let root_str = token.trim();
                if root_str.is_empty() {
                    continue;
                }
                let rpath = Path::new(root_str);
                if !is_safe_app_directory(rpath) {
                    continue;
                }
                scan_appdata_base(
                    &mut ctx,
                    rpath,
                    JC_LEFTOVER_APPDATA_LOCAL,
                    app_name,
                    publisher,
                    effective_depth,
                );
                if ctx.was_cancelled {
                    break;
                }
                scan_shortcuts_dir(
                    &mut ctx,
                    rpath,
                    app_name,
                    &norm_install_loc,
                    effective_depth,
                );
                if ctx.was_cancelled {
                    break;
                }
            }
        } else {
            for (env_name, category) in [
                ("LOCALAPPDATA", JC_LEFTOVER_APPDATA_LOCAL),
                ("APPDATA", JC_LEFTOVER_APPDATA_ROAMING),
                ("ProgramData", JC_LEFTOVER_PROGRAM_DATA),
            ] {
                if ctx.was_cancelled {
                    break;
                }
                if let Ok(dir) = std::env::var(env_name)
                    && !dir.is_empty()
                {
                    scan_appdata_base(
                        &mut ctx,
                        Path::new(&dir),
                        category,
                        app_name,
                        publisher,
                        effective_depth,
                    );
                }
            }

            for fid in [
                &FOLDERID_Programs,
                &FOLDERID_CommonPrograms,
                &FOLDERID_Desktop,
                &FOLDERID_PublicDesktop,
            ] {
                if ctx.was_cancelled {
                    break;
                }
                if let Some(sc_dir) = get_known_folder(fid) {
                    scan_shortcuts_dir(
                        &mut ctx,
                        &sc_dir,
                        app_name,
                        &norm_install_loc,
                        SHORTCUT_SCAN_DEPTH,
                    );
                }
            }
        }
    }

    (ctx.items, ctx.total_bytes, ctx.was_cancelled)
}

fn cbuf_to_str(buf: &[std::ffi::c_char]) -> &str {
    // SAFETY: Caller / C ABI guarantees fixed char buffers are NUL-terminated UTF-8.
    unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
        .to_str()
        .unwrap_or("")
}

/// Execute preview-confirmed leftover file cleanup with containment, reparse, lock, and dry-run checks.
pub fn execute_leftover_cleanup(
    items: &[jc_leftover_item_t],
    is_dry_run: bool,
    remove_empty_dirs: bool,
    is_cancelled: &dyn Fn() -> bool,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    let t0 = Instant::now();
    out_report.selected_count = items.len() as u64;
    out_report.deleted_count = 0;
    out_report.skipped_count = 0;
    out_report.failed_count = 0;
    out_report.actual_bytes_deleted = 0;
    out_report.was_cancelled = 0;

    let mut candidate_empty_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut safe_dir_roots: BTreeSet<PathBuf> = BTreeSet::new();
    let mut safe_app_cache: HashMap<&str, bool> = HashMap::new();
    let mut safe_shortcut_cache: HashMap<&str, bool> = HashMap::new();
    let mut was_cancelled = false;

    for item in items {
        if is_cancelled() {
            was_cancelled = true;
            break;
        }
        let full_str = cbuf_to_str(&item.full_path).trim();
        let root_str = cbuf_to_str(&item.approved_root).trim();
        if full_str.is_empty() || root_str.is_empty() {
            out_report.skipped_count += 1;
            continue;
        }

        let full_path = Path::new(full_str);
        let approved_root = Path::new(root_str);
        let is_shortcut = item.category == JC_LEFTOVER_SHORTCUT;

        if is_shortcut {
            let ext = full_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let shortcut_ok = if ext != "lnk" {
                false
            } else {
                let sc_root = *safe_shortcut_cache
                    .entry(root_str)
                    .or_insert_with(|| is_safe_shortcut_parent(approved_root, true));
                sc_root
                    || *safe_app_cache
                        .entry(root_str)
                        .or_insert_with(|| is_safe_app_directory(approved_root))
            };
            if !shortcut_ok {
                out_report.skipped_count += 1;
                continue;
            }
        } else {
            let app_ok = *safe_app_cache
                .entry(root_str)
                .or_insert_with(|| is_safe_app_directory(approved_root));
            if !app_ok {
                out_report.skipped_count += 1;
                continue;
            }
        }

        if !is_contained_within_root(full_path, approved_root)
            || !full_path.exists()
            || has_reparse_ancestor_within(full_path, approved_root)
        {
            out_report.skipped_count += 1;
            continue;
        }

        let Ok(meta) = fs::symlink_metadata(full_path) else {
            out_report.skipped_count += 1;
            continue;
        };
        if !meta.file_type().is_file() {
            out_report.skipped_count += 1;
            continue;
        }

        if is_dry_run {
            out_report.deleted_count += 1;
            out_report.actual_bytes_deleted += item.size_bytes;
            continue;
        }

        if is_file_locked(full_path) {
            out_report.skipped_count += 1;
            continue;
        }

        match fs::remove_file(full_path) {
            Ok(()) => {
                out_report.deleted_count += 1;
                out_report.actual_bytes_deleted += item.size_bytes;
                if remove_empty_dirs && !is_shortcut {
                    safe_dir_roots.insert(approved_root.to_path_buf());
                    if let Some(parent) = full_path.parent() {
                        candidate_empty_dirs.insert(parent.to_path_buf());
                    }
                }
            }
            Err(_) => {
                out_report.failed_count += 1;
            }
        }
    }

    if !was_cancelled && !is_dry_run && remove_empty_dirs {
        let mut validated_roots: Vec<String> = Vec::new();
        for root in &safe_dir_roots {
            if !is_safe_app_directory(root) {
                continue;
            }
            if let Some(norm_root) = canonical_clean_path(root) {
                validated_roots.push(normalize_path_key(&norm_root));
            }
        }
        let mut dirs_to_prune = Vec::new();
        for start_dir in &candidate_empty_dirs {
            let Some(canon_start) = canonical_clean_path(start_dir) else {
                continue;
            };
            for norm_root_key in &validated_roots {
                let mut cur = canon_start.clone();
                loop {
                    if is_symlink_or_reparse_point(&cur) {
                        break;
                    }
                    let cur_key = normalized_key_no_canon(&cur);
                    if cur_key == *norm_root_key {
                        dirs_to_prune.push(cur);
                        break;
                    }
                    if !key_contained_within(&cur_key, norm_root_key) {
                        break;
                    }
                    dirs_to_prune.push(cur.clone());
                    let Some(parent) = cur.parent() else {
                        break;
                    };
                    if parent == cur {
                        break;
                    }
                    cur = parent.to_path_buf();
                }
            }
        }

        dirs_to_prune.sort_by_key(|a| std::cmp::Reverse(a.as_os_str().len()));
        dirs_to_prune.dedup();
        for dir in dirs_to_prune {
            if dir.is_dir() && !is_symlink_or_reparse_point(&dir) {
                let _ = fs::remove_dir(&dir);
            }
        }
    }

    out_report.duration_ms = t0.elapsed().as_millis() as u64;
    if was_cancelled {
        out_report.was_cancelled = 1;
        return JC_ERROR_CANCELLED;
    }
    if out_report.failed_count > 0 || out_report.skipped_count > 0 {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    JC_OK
}

fn is_hex_32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn squish_msi_guid(guid: &str) -> Option<String> {
    let clean: String = guid
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if clean.len() != 32 {
        return None;
    }
    let b = clean.as_bytes();
    let mut sq = String::with_capacity(32);
    for i in (0..8).rev() {
        sq.push(b[i] as char);
    }
    for i in (8..12).rev() {
        sq.push(b[i] as char);
    }
    for i in (12..16).rev() {
        sq.push(b[i] as char);
    }
    for pair in (16..32).step_by(2) {
        sq.push(b[pair + 1] as char);
        sq.push(b[pair] as char);
    }
    Some(sq)
}

fn reg_hive_root(hive: u32) -> Option<(HKEY, u32)> {
    match hive {
        JC_REG_HIVE_HKLM_64 => Some((HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY.0)),
        JC_REG_HIVE_HKLM_32 => Some((HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY.0)),
        JC_REG_HIVE_HKCU_64 => Some((HKEY_CURRENT_USER, KEY_WOW64_64KEY.0)),
        JC_REG_HIVE_HKCU_32 => Some((HKEY_CURRENT_USER, KEY_WOW64_32KEY.0)),
        JC_REG_HIVE_HKCR => Some((HKEY_CLASSES_ROOT, 0)),
        _ => None,
    }
}

fn reg_key_exists(root: HKEY, wow64: u32, subkey: &str) -> bool {
    RegKeyGuard::open(root, subkey, wow64).is_some()
}

fn reg_value_exists(root: HKEY, wow64: u32, subkey: &str, value_name: &str) -> bool {
    let Some(hkey) = RegKeyGuard::open(root, subkey, wow64) else {
        return false;
    };
    let val_w = to_wide_z(value_name);
    // SAFETY: Queries presence of named registry value without reading buffer.
    unsafe { RegQueryValueExW(hkey.raw(), PCWSTR(val_w.as_ptr()), None, None, None, None) }.is_ok()
}

fn is_safe_registry_target(
    item: &jc_registry_leftover_item_t,
    test_reg_root_override: Option<&str>,
) -> bool {
    let hive = item.hive;
    if hive == JC_REG_HIVE_UNKNOWN {
        return false;
    }
    let kp = cbuf_to_str(&item.key_path).trim();
    if kp.is_empty() || kp.contains('/') || kp.contains("..") {
        return false;
    }
    let segs: Vec<&str> = kp.split('\\').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return false;
    }
    let norm_kp = segs
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("\\");

    if let Some(override_root) = test_reg_root_override.filter(|s| !s.is_empty()) {
        if hive != JC_REG_HIVE_HKCU_64 && hive != JC_REG_HIVE_HKCU_32 {
            return false;
        }
        let base_segs: Vec<&str> = override_root
            .split('\\')
            .filter(|s| !s.is_empty())
            .collect();
        if base_segs.len() < 2 {
            return false;
        }
        let base_norm = base_segs
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join("\\");
        return segs.len() > base_segs.len() && norm_kp.starts_with(&format!("{base_norm}\\"));
    }

    // 1. Uninstall\<Subkey> (depth == 6)
    if segs.len() == 6
        && norm_kp.starts_with(r"software\microsoft\windows\currentversion\uninstall\")
        && hive != JC_REG_HIVE_HKCR
    {
        return true;
    }

    // 2. MSI Installer UserData\<SID>\Products\<32-hex> (depth == 9)
    if hive == JC_REG_HIVE_HKLM_64
        && segs.len() == 9
        && norm_kp.starts_with(r"software\microsoft\windows\currentversion\installer\userdata\")
        && segs[7].eq_ignore_ascii_case("products")
        && is_hex_32(segs[8])
    {
        return true;
    }

    // 3. HKCR\Installer\Products\<32-hex> (depth == 3)
    if hive == JC_REG_HIVE_HKCR
        && segs.len() == 3
        && segs[0].eq_ignore_ascii_case("installer")
        && segs[1].eq_ignore_ascii_case("products")
        && is_hex_32(segs[2])
    {
        return true;
    }

    // 4. App Paths\<foo.exe> (depth == 6)
    if segs.len() == 6
        && norm_kp.starts_with(r"software\microsoft\windows\currentversion\app paths\")
        && hive != JC_REG_HIVE_HKCR
    {
        let leaf = segs[5].to_ascii_lowercase();
        return leaf.len() > 4 && leaf.ends_with(".exe");
    }

    // 5. SOFTWARE\<App> or SOFTWARE\<Publisher>\<App> (depth >= 2)
    if hive != JC_REG_HIVE_HKCR && segs.len() >= 2 && segs[0].eq_ignore_ascii_case("software") {
        let s1 = segs[1].to_lowercase();
        if is_generic_name_token(&s1)
            || matches!(
                s1.as_str(),
                "classes"
                    | "policies"
                    | "clients"
                    | "registeredapplications"
                    | "wow6432node"
                    | "odbc"
                    | "intel"
                    | "amd"
                    | "nvidia corporation"
            )
        {
            return false;
        }
        return true;
    }

    false
}

struct RegScanCtx<'a> {
    items: Vec<jc_registry_leftover_item_t>,
    seen: HashSet<String>,
    test_override: Option<&'a str>,
}

fn push_reg_item(
    ctx: &mut RegScanCtx<'_>,
    hive: u32,
    is_value: bool,
    key_path: &str,
    value_name: &str,
    reason: &str,
) {
    // SAFETY: Plain C ABI struct initialized safely before filling buffers.
    let mut item: jc_registry_leftover_item_t = unsafe { std::mem::zeroed() };
    item.hive = hive;
    item.is_value = u32::from(is_value);
    copy_cstr(&mut item.key_path, key_path);
    copy_cstr(&mut item.value_name, value_name);
    copy_cstr(&mut item.reason, reason);

    if !is_safe_registry_target(&item, ctx.test_override) {
        return;
    }
    let uniq = format!(
        "{hive}|{}|{}|{}",
        if is_value { "V" } else { "K" },
        key_path.to_lowercase(),
        value_name.to_lowercase()
    );
    if ctx.seen.insert(uniq) {
        ctx.items.push(item);
    }
}

fn is_fs_reg_fixture(override_root: &str) -> bool {
    let bytes = override_root.as_bytes();
    bytes.len() >= 3 && bytes[1] == b':' && bytes[2] == b'\\'
}

/// Scan scoped per-application registry leftovers (sandbox directory, HKCU test key, or live hives).
#[allow(clippy::too_many_arguments)]
pub fn scan_app_registry_leftovers(
    app_name: &str,
    publisher: &str,
    install_location: &str,
    registry_key_path: &str,
    product_code: &str,
    source_hive: u32,
    is_force_removal: bool,
    test_reg_root_override: Option<&str>,
    is_cancelled: &dyn Fn() -> bool,
) -> (Vec<jc_registry_leftover_item_t>, bool) {
    let app_t = app_name.trim();
    let pub_t = publisher.trim();
    let install_cleaned = strip_quotes(install_location);
    let install_l = normalized_key_no_canon(Path::new(install_cleaned.trim()));
    let reg_key = registry_key_path.trim();
    let pcode = product_code.trim();
    let test_ovr = test_reg_root_override
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut ctx = RegScanCtx {
        items: Vec::new(),
        seen: HashSet::new(),
        test_override: test_ovr,
    };

    if let Some(override_root) = test_ovr {
        let sw_app = format!(r"{override_root}\{app_t}");
        let pub_app = (!pub_t.is_empty() && !app_t.is_empty())
            .then(|| format!(r"{override_root}\{pub_t}\{app_t}"));
        let uninst_sub = format!(r"{override_root}\Uninstall\{app_t}");

        if is_fs_reg_fixture(override_root) {
            if !app_t.is_empty()
                && !is_generic_name_token(&app_t.to_lowercase())
                && Path::new(&sw_app).is_dir()
            {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKCU_64,
                    false,
                    &sw_app,
                    "",
                    "Application Settings Key",
                );
            }
            if let Some(pa) = pub_app.as_deref()
                && !is_generic_name_token(&pub_t.to_lowercase())
                && Path::new(pa).is_dir()
            {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKCU_64,
                    false,
                    pa,
                    "",
                    "Publisher/App Settings Key",
                );
            }
            if is_force_removal && Path::new(&uninst_sub).is_dir() {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKCU_64,
                    false,
                    &uninst_sub,
                    "",
                    "Uninstall Registration Key",
                );
            }
            return (ctx.items, false);
        }

        if RegKeyGuard::open(HKEY_CURRENT_USER, override_root, KEY_WOW64_64KEY.0).is_some() {
            if !app_t.is_empty()
                && !is_generic_name_token(&app_t.to_lowercase())
                && reg_key_exists(HKEY_CURRENT_USER, KEY_WOW64_64KEY.0, &sw_app)
            {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKCU_64,
                    false,
                    &sw_app,
                    "",
                    "Application Settings Key",
                );
            }
            if let Some(pa) = pub_app.as_deref()
                && !is_generic_name_token(&pub_t.to_lowercase())
                && reg_key_exists(HKEY_CURRENT_USER, KEY_WOW64_64KEY.0, pa)
            {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKCU_64,
                    false,
                    pa,
                    "",
                    "Publisher/App Settings Key",
                );
            }
            if is_force_removal && reg_key_exists(HKEY_CURRENT_USER, KEY_WOW64_64KEY.0, &uninst_sub)
            {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKCU_64,
                    false,
                    &uninst_sub,
                    "",
                    "Uninstall Registration Key",
                );
            }
        }
        return (ctx.items, false);
    }

    // 1. Registered Uninstall / UserData key if still present
    if !reg_key.is_empty() {
        let r_hive = match source_hive {
            JC_HIVE_HKLM_64 | JC_HIVE_MSI_USERDATA => JC_REG_HIVE_HKLM_64,
            JC_HIVE_HKLM_32 => JC_REG_HIVE_HKLM_32,
            JC_HIVE_HKCU => JC_REG_HIVE_HKCU_64,
            _ => JC_REG_HIVE_UNKNOWN,
        };
        if let Some((root, w64)) = reg_hive_root(r_hive)
            && reg_key_exists(root, w64, reg_key)
        {
            push_reg_item(
                &mut ctx,
                r_hive,
                false,
                reg_key,
                "",
                if is_force_removal {
                    "Uninstall Registration Key"
                } else {
                    "Orphaned Uninstall Key"
                },
            );
        }
    }

    // 2. MSI installer traces for ProductCode
    if !pcode.is_empty()
        && let Some(sq) = squish_msi_guid(pcode)
    {
        let hkcr_prod = format!(r"Installer\Products\{sq}");
        if reg_key_exists(HKEY_CLASSES_ROOT, 0, &hkcr_prod) {
            push_reg_item(
                &mut ctx,
                JC_REG_HIVE_HKCR,
                false,
                &hkcr_prod,
                "",
                "MSI Product Class Entry",
            );
        }
        let mut sids = Vec::new();
        if let Some(cur) = get_current_user_sid() {
            sids.push(cur);
        }
        if !sids.iter().any(|s| s == "S-1-5-18") {
            sids.push("S-1-5-18".to_string());
        }
        for sid in sids {
            let uprod = format!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\{sid}\Products\{sq}"
            );
            if reg_key_exists(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY.0, &uprod) {
                push_reg_item(
                    &mut ctx,
                    JC_REG_HIVE_HKLM_64,
                    false,
                    &uprod,
                    "",
                    "MSI Installer UserData Entry",
                );
            }
        }
    }

    if is_cancelled() {
        return (ctx.items, true);
    }

    // 3. Per-app SOFTWARE\<App> and SOFTWARE\<Publisher>\<App>
    let valid_app = app_t.chars().count() >= 4 && !is_generic_name_token(&app_t.to_lowercase());
    let valid_pub = pub_t.chars().count() >= 4 && !is_generic_name_token(&pub_t.to_lowercase());
    for h in [
        JC_REG_HIVE_HKCU_64,
        JC_REG_HIVE_HKLM_64,
        JC_REG_HIVE_HKLM_32,
    ] {
        let Some((root, w64)) = reg_hive_root(h) else {
            continue;
        };
        if valid_app {
            let kp = format!(r"SOFTWARE\{app_t}");
            if reg_key_exists(root, w64, &kp) {
                push_reg_item(&mut ctx, h, false, &kp, "", "Application Registry Key");
            }
        }
        if valid_pub && valid_app {
            let kp = format!(r"SOFTWARE\{pub_t}\{app_t}");
            if reg_key_exists(root, w64, &kp) {
                push_reg_item(
                    &mut ctx,
                    h,
                    false,
                    &kp,
                    "",
                    "Vendor/Application Registry Key",
                );
            }
        }
    }

    // 4. App Paths entries referencing validated InstallLocation
    if install_l.len() >= 8 {
        const AP_BASE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
        for h in [
            JC_REG_HIVE_HKLM_64,
            JC_REG_HIVE_HKLM_32,
            JC_REG_HIVE_HKCU_64,
        ] {
            let Some((root, w64)) = reg_hive_root(h) else {
                continue;
            };
            let Some(h_ap) = RegKeyGuard::open(root, AP_BASE, w64) else {
                continue;
            };
            for exe_key in enumerate_registry_subkeys(h_ap.raw()) {
                let Some(h_sub) = RegKeyGuard::open(h_ap.raw(), &exe_key, w64) else {
                    continue;
                };
                let def_val = read_reg_string(h_sub.raw(), "");
                let path_val = read_reg_string(h_sub.raw(), "Path");
                if app_paths_matches_install_dir(&def_val, &install_l)
                    || app_paths_matches_install_dir(&path_val, &install_l)
                {
                    push_reg_item(
                        &mut ctx,
                        h,
                        false,
                        &format!(r"{AP_BASE}\{exe_key}"),
                        "",
                        "App Paths Reference",
                    );
                }
            }
        }
    }

    (ctx.items, false)
}

fn app_paths_matches_install_dir(raw_val: &str, install_key: &str) -> bool {
    let cleaned = strip_quotes(raw_val);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || install_key.is_empty() {
        return false;
    }
    let val_key = normalized_key_no_canon(Path::new(trimmed));
    key_contained_within(&val_key, install_key)
}

/// Delete preview-confirmed registry leftovers inside sandbox roots or allow-listed keys.
pub fn execute_registry_cleanup(
    items: &[jc_registry_leftover_item_t],
    is_dry_run: bool,
    test_reg_root_override: Option<&str>,
    is_cancelled: &dyn Fn() -> bool,
    out_report: &mut jc_cleanup_report_t,
) -> jc_status_t {
    let t0 = Instant::now();
    out_report.selected_count = items.len() as u64;
    out_report.deleted_count = 0;
    out_report.skipped_count = 0;
    out_report.failed_count = 0;
    out_report.actual_bytes_deleted = 0;
    out_report.was_cancelled = 0;

    let test_ovr = test_reg_root_override
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let fs_fixture_mode = test_ovr.is_some_and(is_fs_reg_fixture);
    let mut was_cancelled = false;

    for item in items {
        if is_cancelled() {
            was_cancelled = true;
            break;
        }
        if !is_safe_registry_target(item, test_ovr) {
            out_report.skipped_count += 1;
            continue;
        }
        let Some((root, wow64)) = reg_hive_root(item.hive) else {
            out_report.skipped_count += 1;
            continue;
        };

        let kp = cbuf_to_str(&item.key_path).trim();
        let vn = cbuf_to_str(&item.value_name).trim();

        if fs_fixture_mode {
            let target_p = Path::new(kp);
            if !target_p.exists() {
                out_report.skipped_count += 1;
                continue;
            }
            if is_dry_run {
                out_report.deleted_count += 1;
                continue;
            }
            match fs::remove_dir_all(target_p) {
                Ok(()) => out_report.deleted_count += 1,
                Err(_) => out_report.failed_count += 1,
            }
            continue;
        }

        if item.is_value != 0 {
            if !reg_value_exists(root, wow64, kp, vn) {
                out_report.skipped_count += 1;
                continue;
            }
            if is_dry_run {
                out_report.deleted_count += 1;
                continue;
            }
            if let Some(h_open) =
                RegKeyGuard::open_with_access(root, kp, KEY_SET_VALUE | REG_SAM_FLAGS(wow64))
            {
                let vn_w = to_wide_z(vn);
                // SAFETY: `h_open` is valid and closed automatically on drop.
                let dst = unsafe { RegDeleteValueW(h_open.raw(), PCWSTR(vn_w.as_ptr())) };
                if dst == ERROR_SUCCESS {
                    out_report.deleted_count += 1;
                } else {
                    out_report.failed_count += 1;
                }
            } else {
                out_report.failed_count += 1;
            }
        } else {
            if !reg_key_exists(root, wow64, kp) {
                out_report.skipped_count += 1;
                continue;
            }
            if is_dry_run {
                out_report.deleted_count += 1;
                continue;
            }

            let (parent_kp, child_kp) = match kp.rfind('\\') {
                Some(idx) => (&kp[..idx], &kp[idx + 1..]),
                None => ("", kp),
            };
            let child_w = to_wide_z(child_kp);
            if parent_kp.is_empty() {
                // SAFETY: `RegDeleteTreeW` deletes allow-listed child subtree cleanly.
                let dst = unsafe { RegDeleteTreeW(root, PCWSTR(child_w.as_ptr())) };
                if dst == ERROR_SUCCESS {
                    out_report.deleted_count += 1;
                } else {
                    out_report.failed_count += 1;
                }
            } else {
                let access = REG_SAM_FLAGS(
                    REG_DELETE_RIGHT | KEY_ENUMERATE_SUB_KEYS.0 | KEY_QUERY_VALUE.0 | wow64,
                );
                if let Some(h_parent) = RegKeyGuard::open_with_access(root, parent_kp, access) {
                    // SAFETY: `h_parent` is valid and closed automatically on drop.
                    let dst = unsafe { RegDeleteTreeW(h_parent.raw(), PCWSTR(child_w.as_ptr())) };
                    if dst == ERROR_SUCCESS {
                        out_report.deleted_count += 1;
                    } else {
                        out_report.failed_count += 1;
                    }
                } else {
                    out_report.failed_count += 1;
                }
            }
        }
    }

    out_report.duration_ms = t0.elapsed().as_millis() as u64;
    if was_cancelled {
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

    fn reg_item(hive: u32, key: &str) -> jc_registry_leftover_item_t {
        // SAFETY: Zeroed plain C ABI struct with UTF-8 string path.
        let mut item: jc_registry_leftover_item_t = unsafe { std::mem::zeroed() };
        item.hive = hive;
        copy_cstr(&mut item.key_path, key);
        item
    }

    #[test]
    fn registry_allowlist_and_blocklist_enforced() {
        // Allowed production targets
        assert!(is_safe_registry_target(
            &reg_item(
                JC_REG_HIVE_HKLM_64,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\DemoApp"
            ),
            None
        ));
        assert!(is_safe_registry_target(
            &reg_item(
                JC_REG_HIVE_HKLM_64,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\S-1-5-18\Products\0123456789ABCDEF0123456789ABCDEF"
            ),
            None
        ));
        assert!(is_safe_registry_target(
            &reg_item(
                JC_REG_HIVE_HKCR,
                r"Installer\Products\0123456789ABCDEF0123456789ABCDEF"
            ),
            None
        ));
        assert!(is_safe_registry_target(
            &reg_item(
                JC_REG_HIVE_HKLM_64,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\demo.exe"
            ),
            None
        ));
        assert!(is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKCU_64, r"SOFTWARE\AcmeSoftware\DemoApp"),
            None
        ));

        // Forbidden / protected keys rejected
        assert!(!is_safe_registry_target(
            &reg_item(
                JC_REG_HIVE_HKLM_64,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
            ),
            None
        ));
        assert!(!is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKLM_64, r"SOFTWARE\Classes\Something"),
            None
        ));
        assert!(!is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKLM_64, r"SOFTWARE\WOW6432Node\Vendor"),
            None
        ));
        assert!(!is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKCU_64, r"SOFTWARE\..\System"),
            None
        ));
        assert!(!is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKLM_64, r"SYSTEM\CurrentControlSet\Services"),
            None
        ));
        assert!(!is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKLM_64, r"C:\Sandbox\Vendor\App"),
            Some(r"C:\Sandbox")
        ));
        assert!(!is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKCU_64, r"C:\Sandbox"),
            Some(r"C:\Sandbox")
        ));
        assert!(is_safe_registry_target(
            &reg_item(JC_REG_HIVE_HKCU_64, r"C:\Sandbox\Vendor\App"),
            Some(r"C:\Sandbox")
        ));
    }

    #[test]
    fn app_paths_boundary_enforced() {
        let install_key = normalized_key_no_canon(Path::new(r"C:\Program Files\DemoApp\"));
        assert_eq!(install_key, r"c:\program files\demoapp");
        assert!(app_paths_matches_install_dir(
            r#""C:\Program Files\DemoApp\demo.exe""#,
            &install_key
        ));
        assert!(app_paths_matches_install_dir(
            r"C:\Program Files\DemoApp\",
            &install_key
        ));
        assert!(!app_paths_matches_install_dir(
            r#""C:\Program Files\DemoApp2\demo.exe""#,
            &install_key
        ));
        assert!(!app_paths_matches_install_dir("", &install_key));
    }
}
