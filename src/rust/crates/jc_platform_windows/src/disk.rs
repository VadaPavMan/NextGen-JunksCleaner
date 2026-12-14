//! Windows disk/volume enumeration, directory scanning, Trash/Recycle Bin batching,
//! OS subtree/path protection, and Deep Cleanup target catalog.

use crate::fs_ops::{
    ScopedComSta, is_file_locked as fs_is_file_locked, local_app_data_dir, normalize_cmp_path,
    program_data_dir, to_long_wide, user_profile_dir, windows_directory, with_long_wide,
};
use jc_abi::copy_cstr;
use jc_abi::disk_model::{DeepTargetSpec, DiskDirEntry, FileStatInfo};
use jc_abi::types::*;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
    ERROR_PRIVILEGE_NOT_HELD, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE, MAX_PATH,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, DeleteFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetFileAttributesExW, GetFileAttributesW,
    GetFileExInfoStandard, GetFileInformationByHandle, GetLogicalDriveStringsW,
    GetVolumeInformationW, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING, SetFileAttributesW,
    WIN32_FILE_ATTRIBUTE_DATA, WIN32_FIND_DATAW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT,
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHFILEOPSTRUCTW,
    SHFileOperationW, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::PCWSTR;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const TRASH_BATCH_SIZE: usize = 64;

struct FindGuard(HANDLE);

impl Drop for FindGuard {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.0.is_null() {
            // SAFETY: Valid search handle opened by FindFirstFileExW.
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: Valid owned Win32 handle.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn wide_z_to_string(slice: &[u16]) -> String {
    let nul = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..nul])
}

fn filetime_to_unix_ms(ft: FILETIME) -> u64 {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ticks < EPOCH_DIFF_100NS {
        0
    } else {
        (ticks - EPOCH_DIFF_100NS) / 10_000
    }
}

fn system_windows_dir_or_env() -> Option<PathBuf> {
    let mut buf = [0u16; MAX_PATH as usize];
    // SAFETY: Output buffer fits up to MAX_PATH UTF-16 chars.
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if len > 0 && len < buf.len() {
        Some(PathBuf::from(OsString::from_wide(&buf[..len])))
    } else {
        windows_directory()
    }
}

fn system_drive_prefix_lower() -> String {
    if let Some(sys_win) = system_windows_dir_or_env() {
        let s = sys_win.to_string_lossy();
        let bytes = s.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            return format!("{}:\\", (bytes[0] as char).to_ascii_lowercase());
        }
    }
    "c:\\".to_string()
}

fn dir_exists_no_reparse(path: &Path) -> bool {
    if path.as_os_str().is_empty() {
        return false;
    }
    let wide = to_long_wide(path);
    // SAFETY: Null-terminated UTF-16 path string.
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    attrs != INVALID_FILE_ATTRIBUTES
        && (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0
        && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0
}

fn starts_with_path_lower(path_lower: &str, prefix_lower: &str) -> bool {
    if prefix_lower.is_empty() || path_lower.len() < prefix_lower.len() {
        return false;
    }
    if !path_lower.starts_with(prefix_lower) {
        return false;
    }
    if path_lower.len() == prefix_lower.len() {
        return true;
    }
    prefix_lower.ends_with('\\') || path_lower.as_bytes()[prefix_lower.len()] == b'\\'
}

fn win32_code(err: &windows::core::Error) -> u32 {
    let raw = err.code().0 as u32;
    if raw & 0xFFFF_0000 == 0x8007_0000 {
        raw & 0xFFFF
    } else {
        raw
    }
}

fn sanitize_shfileop_wide(path: &Path) -> Vec<u16> {
    let mut s = path.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    s.encode_utf16().collect()
}

fn snapshot_running_process_names_lower() -> HashSet<String> {
    let mut names = HashSet::new();
    // SAFETY: Standard Toolhelp process snapshot.
    let Ok(snap_raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return names;
    };
    if snap_raw == INVALID_HANDLE_VALUE || snap_raw.0.is_null() {
        return names;
    }
    let _guard = OwnedHandle(snap_raw);
    let mut pe = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: Valid Toolhelp handle and sized PROCESSENTRY32W buffer.
    if unsafe { Process32FirstW(snap_raw, &mut pe) }.is_ok() {
        loop {
            names.insert(wide_z_to_string(&pe.szExeFile).to_ascii_lowercase());
            if unsafe { Process32NextW(snap_raw, &mut pe) }.is_err() {
                break;
            }
        }
    }
    names
}

fn push_if_dir_exists(dest: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !candidate.as_os_str().is_empty() && dir_exists_no_reparse(&candidate) {
        dest.push(candidate);
    }
}

fn collect_chromium_cache_roots(user_data_dir: &Path, out_roots: &mut Vec<PathBuf>) {
    if !dir_exists_no_reparse(user_data_dir) {
        return;
    }
    let mut entries = Vec::new();
    if !enumerate_directory(user_data_dir, false, 0, &mut entries, None) {
        return;
    }
    for ent in entries {
        if !ent.is_directory || ent.is_reparse_or_symlink {
            continue;
        }
        let lower_name = ent.name.to_ascii_lowercase();
        if lower_name != "default" && !lower_name.starts_with("profile ") {
            continue;
        }
        let profile_dir = ent.full_path;
        let cache_data = profile_dir.join("Cache").join("Cache_Data");
        if dir_exists_no_reparse(&cache_data) {
            out_roots.push(cache_data);
        } else {
            push_if_dir_exists(out_roots, profile_dir.join("Cache"));
        }
        for sub in [
            "Code Cache",
            "GPUCache",
            "DawnGraphiteCache",
            "DawnWebGPUCache",
        ] {
            push_if_dir_exists(out_roots, profile_dir.join(sub));
        }
    }
}

fn collect_firefox_cache_roots(profiles_dir: &Path, out_roots: &mut Vec<PathBuf>) {
    if !dir_exists_no_reparse(profiles_dir) {
        return;
    }
    let mut entries = Vec::new();
    if !enumerate_directory(profiles_dir, false, 0, &mut entries, None) {
        return;
    }
    for ent in entries {
        if !ent.is_directory || ent.is_reparse_or_symlink {
            continue;
        }
        push_if_dir_exists(out_roots, ent.full_path.join("cache2").join("entries"));
    }
}

/// Enumerate fixed and removable storage volumes on Windows.
pub fn enumerate_volumes() -> Vec<jc_volume_info_t> {
    let mut result = Vec::new();
    let mut drives_buf = [0u16; 1024];
    // SAFETY: Buffer large enough for all drive root strings.
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut drives_buf)) } as usize;
    if len == 0 {
        return result;
    }

    let sys_drive = system_drive_prefix_lower();
    let mut pos = 0usize;
    while pos < len && drives_buf[pos] != 0 {
        let end = pos
            + drives_buf[pos..]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(len - pos);
        let slice = &drives_buf[pos..=end.min(drives_buf.len() - 1)];
        pos = end + 1;

        // SAFETY: Null-terminated UTF-16 drive root string.
        let dtype = unsafe { GetDriveTypeW(PCWSTR(slice.as_ptr())) };
        if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE {
            continue;
        }
        let (mut avail, mut total, mut free_b) = (0u64, 0u64, 0u64);
        // SAFETY: Valid drive root pointer and output integers.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(slice.as_ptr()),
                Some(&mut avail),
                Some(&mut total),
                Some(&mut free_b),
            )
        };
        if ok.is_ok() && total > 0 {
            // SAFETY: Plain `#[repr(C)]` zeroable struct.
            let mut info: jc_volume_info_t = unsafe { core::mem::zeroed() };
            let mp = wide_z_to_string(slice);
            copy_cstr(&mut info.mount_point, &mp);

            let mut label_w = [0u16; MAX_PATH as usize];
            let mut fs_w = [0u16; MAX_PATH as usize];
            // SAFETY: Querying volume metadata into stack UTF-16 buffers.
            if unsafe {
                GetVolumeInformationW(
                    PCWSTR(slice.as_ptr()),
                    Some(&mut label_w),
                    None,
                    None,
                    None,
                    Some(&mut fs_w),
                )
            }
            .is_ok()
            {
                copy_cstr(&mut info.volume_label, &wide_z_to_string(&label_w));
                copy_cstr(&mut info.filesystem_type, &wide_z_to_string(&fs_w));
            }
            info.total_bytes = total;
            info.free_bytes = free_b;
            info.available_bytes = avail;
            info.used_bytes = total.saturating_sub(free_b);
            info.is_system_drive = if mp.to_ascii_lowercase() == sys_drive {
                1
            } else {
                0
            };
            info.is_removable = if dtype == DRIVE_REMOVABLE { 1 } else { 0 };
            result.push(info);
        }
    }
    result
}

/// Default storage root used for Disk Space Analysis when no custom root is provided.
pub fn get_default_analysis_root() -> PathBuf {
    PathBuf::from(system_drive_prefix_lower().to_ascii_uppercase())
}

/// Fast non-reparse directory enumeration using `FindFirstFileExW(..., FIND_FIRST_EX_LARGE_FETCH)`.
pub fn enumerate_directory(
    dir_path: &Path,
    _check_root_device: bool,
    _expected_dev_id: u64,
    out_entries: &mut Vec<DiskDirEntry>,
    out_permission_denied: Option<&mut bool>,
) -> bool {
    out_entries.clear();
    if let Some(pd) = out_permission_denied {
        *pd = false;
        return enumerate_directory_inner(dir_path, out_entries, Some(pd));
    }
    enumerate_directory_inner(dir_path, out_entries, None)
}

fn enumerate_directory_inner(
    dir_path: &Path,
    out_entries: &mut Vec<DiskDirEntry>,
    out_permission_denied: Option<&mut bool>,
) -> bool {
    let raw_lossy = dir_path.to_string_lossy();
    let mut base_owned = if raw_lossy.contains('/') {
        raw_lossy.replace('/', "\\")
    } else {
        raw_lossy.into_owned()
    };
    while base_owned.len() > 3 && base_owned.ends_with('\\') {
        base_owned.pop();
    }
    if base_owned.is_empty() {
        return false;
    }

    let mut pat_stack = [0u16; 256];
    let mut pat_len = 0usize;
    let mut pat_overflow = false;
    for unit in base_owned.encode_utf16() {
        if pat_len >= 245 {
            pat_overflow = true;
            break;
        }
        pat_stack[pat_len] = unit;
        pat_len += 1;
    }
    let mut ffd = WIN32_FIND_DATAW::default();
    let find_res = if !pat_overflow {
        if pat_len > 0 && pat_stack[pat_len - 1] != b'\\' as u16 {
            pat_stack[pat_len] = b'\\' as u16;
            pat_len += 1;
        }
        pat_stack[pat_len] = b'*' as u16;
        pat_len += 1;
        pat_stack[pat_len] = 0;
        // SAFETY: `pat_stack` holds a valid NUL-terminated UTF-16 wildcard search pattern.
        unsafe {
            FindFirstFileExW(
                PCWSTR(pat_stack.as_ptr()),
                FindExInfoBasic,
                (&mut ffd as *mut WIN32_FIND_DATAW).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        }
    } else {
        let pattern_path = if base_owned.ends_with('\\') {
            PathBuf::from(format!("{base_owned}*"))
        } else {
            PathBuf::from(format!("{base_owned}\\*"))
        };
        let pattern_w = to_long_wide(&pattern_path);
        // SAFETY: Valid null-terminated UTF-16 search pattern and WIN32_FIND_DATAW output struct.
        unsafe {
            FindFirstFileExW(
                PCWSTR(pattern_w.as_ptr()),
                FindExInfoBasic,
                (&mut ffd as *mut WIN32_FIND_DATAW).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        }
    };

    let handle = match find_res {
        Ok(h) if h != INVALID_HANDLE_VALUE => h,
        Ok(_) => return false,
        Err(err) => {
            let code = win32_code(&err);
            if let Some(pd) = out_permission_denied
                && (code == ERROR_ACCESS_DENIED.0 || code == ERROR_PRIVILEGE_NOT_HELD.0)
            {
                *pd = true;
            }
            return false;
        }
    };
    let _guard = FindGuard(handle);
    let base_pb = PathBuf::from(&base_owned);

    loop {
        let name = wide_z_to_string(&ffd.cFileName);
        if name != "." && name != ".." {
            let attrs = ffd.dwFileAttributes;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            let size_bytes = ((ffd.nFileSizeHigh as u64) << 32) | (ffd.nFileSizeLow as u64);

            out_entries.push(DiskDirEntry {
                full_path: base_pb.join(&name),
                name,
                is_directory: is_dir && !is_reparse,
                is_regular_file: !is_dir && !is_reparse,
                is_reparse_or_symlink: is_reparse,
                is_read_only: (attrs & FILE_ATTRIBUTE_READONLY.0) != 0,
                is_owned_by_current_user: true,
                size_bytes,
                last_modified_ms: filetime_to_unix_ms(ffd.ftLastWriteTime),
                last_accessed_ms: filetime_to_unix_ms(ffd.ftLastAccessTime),
                dev_id: 0,
                inode_id: 0,
                nlink: 1,
                has_identity: false,
            });
        }

        // SAFETY: Valid active FindFirstFileExW handle.
        if unsafe { FindNextFileW(handle, &mut ffd) }.is_err() {
            break;
        }
    }

    true
}

/// Query Windows volume serial number + NTFS file index + link count without traversing symlinks.
pub fn get_file_identity(file_path: &Path) -> Option<(u64, u64, u64)> {
    // SAFETY: Metadata-only handle opened with `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT`.
    let h = with_long_wide(file_path, |wpath| unsafe {
        CreateFileW(
            wpath,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    })
    .ok()?;
    let _guard = OwnedHandle(h);
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: Valid file handle and output BY_HANDLE_FILE_INFORMATION.
    if unsafe { GetFileInformationByHandle(h, &mut info) }.is_ok() {
        let dev = info.dwVolumeSerialNumber as u64;
        let ino = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
        let nlink = info.nNumberOfLinks as u64;
        Some((dev, ino, nlink))
    } else {
        None
    }
}

/// Query basic file existence, reparse status, size, and mtime (`Some(FileStatInfo)` or `None` on I/O failure).
pub fn get_file_stats(file_path: &Path) -> Option<FileStatInfo> {
    let mut fad = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: Standard Win32 GetFileAttributesExW call.
    if let Err(err) = with_long_wide(file_path, |wpath| unsafe {
        GetFileAttributesExW(
            wpath,
            GetFileExInfoStandard,
            (&mut fad as *mut WIN32_FILE_ATTRIBUTE_DATA).cast(),
        )
    }) {
        let code = win32_code(&err);
        if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
            return Some(FileStatInfo::default());
        }
        return None;
    }

    let is_reparse = (fad.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
    let is_dir = (fad.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
    Some(FileStatInfo {
        exists: true,
        is_regular: !is_dir && !is_reparse,
        is_reparse_or_symlink: is_reparse,
        size_bytes: ((fad.nFileSizeHigh as u64) << 32) | (fad.nFileSizeLow as u64),
        mtime_ms: filetime_to_unix_ms(fad.ftLastWriteTime),
    })
}

/// Check if a file is currently locked via non-traversing exclusive open probe.
pub fn is_file_locked(path: &Path) -> bool {
    fs_is_file_locked(path)
}

fn user_profile_norm() -> Option<&'static str> {
    static PROF_NORM: OnceLock<Option<String>> = OnceLock::new();
    PROF_NORM
        .get_or_init(|| user_profile_dir().map(|p| normalize_cmp_path(&p)))
        .as_deref()
}

fn protected_subtree_prefixes() -> &'static [String] {
    static PREFIXES: OnceLock<Vec<String>> = OnceLock::new();
    PREFIXES.get_or_init(|| {
        let _com = ScopedComSta::enter();
        let mut out = Vec::new();
        if let Some(sys_win) = system_windows_dir_or_env() {
            out.push(normalize_cmp_path(&sys_win));
        }
        for env_var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(pf) = std::env::var_os(env_var) {
                out.push(normalize_cmp_path(Path::new(&pf)));
            }
        }
        if let Some(pd) = program_data_dir() {
            let pd_norm = normalize_cmp_path(&pd);
            out.push(format!("{pd_norm}\\microsoft"));
            out.push(format!("{pd_norm}\\package cache"));
        }
        if let Some(la) = local_app_data_dir() {
            let la_norm = normalize_cmp_path(&la);
            out.push(format!("{la_norm}\\packages"));
            out.push(format!("{la_norm}\\microsoft\\windows"));
        }
        if let Some(ra) = std::env::var_os("APPDATA") {
            let ra_norm = normalize_cmp_path(Path::new(&ra));
            out.push(format!("{ra_norm}\\microsoft\\windows"));
        }
        out.sort();
        out.dedup();
        out
    })
}

/// Returns `true` if `path` is a volume root, UNC root, or `USERPROFILE`.
pub fn is_root_or_home_directory(path: &Path) -> bool {
    let norm = normalize_cmp_path(path);
    if norm.is_empty()
        || norm == "\\"
        || norm == "\\\\"
        || (norm.len() <= 3 && norm.len() >= 2 && norm.as_bytes()[1] == b':')
    {
        return true;
    }
    if let Some(prof_norm) = user_profile_norm()
        && norm == prof_norm
    {
        return true;
    }
    false
}

/// Check if any existing component along `path` is a reparse point / junction / symlink.
pub fn has_reparse_point_component(path: &Path) -> bool {
    let mut stack = [0u16; 256];
    let mut len = 0usize;
    let mut has_long = false;
    for unit in path.as_os_str().encode_wide() {
        if len >= 247 {
            has_long = true;
            break;
        }
        stack[len] = if unit == b'/' as u16 {
            b'\\' as u16
        } else {
            unit
        };
        len += 1;
    }

    if !has_long
        && len > 3
        && stack[1] == b':' as u16
        && stack[2] == b'\\' as u16
        && stack[0] != b'\\' as u16
    {
        // Fast stack walk for standard `X:\dir\...` paths without per-segment heap allocations.
        let mut seg_start = 3usize;
        let mut has_parent_ref = false;
        let mut idx = 3usize;
        while idx <= len {
            if idx == len || stack[idx] == b'\\' as u16 {
                let seg_len = idx - seg_start;
                if seg_len == 2
                    && stack[seg_start] == b'.' as u16
                    && stack[seg_start + 1] == b'.' as u16
                {
                    has_parent_ref = true;
                    break;
                }
                seg_start = idx + 1;
            }
            idx += 1;
        }
        if !has_parent_ref {
            stack[len] = 0;
            let mut seg_start = 3usize;
            let mut idx = 3usize;
            while idx <= len {
                if idx == len || stack[idx] == b'\\' as u16 {
                    let seg_len = idx - seg_start;
                    let is_dot = seg_len == 1 && stack[seg_start] == b'.' as u16;
                    if seg_len > 0 && !is_dot {
                        let saved = stack[idx];
                        stack[idx] = 0;
                        // SAFETY: `stack[..=idx]` is NUL-terminated UTF-16 prefix path.
                        let attrs = unsafe { GetFileAttributesW(PCWSTR(stack.as_ptr())) };
                        stack[idx] = saved;
                        if attrs != INVALID_FILE_ATTRIBUTES
                            && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
                        {
                            return true;
                        }
                    }
                    seg_start = idx + 1;
                }
                idx += 1;
            }
            return false;
        }
    }

    let raw = normalize_cmp_path(path);
    if raw.is_empty() {
        return false;
    }
    let mut partial = PathBuf::new();
    for comp in Path::new(&raw).components() {
        partial.push(comp);
        match comp {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(_) => {
                let s = partial.to_string_lossy();
                if s.len() <= 3 {
                    continue;
                }
                let attrs = with_long_wide(&partial, |wide| unsafe { GetFileAttributesW(wide) });
                if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
                {
                    return true;
                }
            }
            Component::CurDir | Component::ParentDir => {}
        }
    }
    false
}

/// Returns `true` for OS directories, AppData/ProgramData system trees, and reparse points.
pub fn is_protected_system_subtree(dir_path: &Path) -> bool {
    let norm = normalize_cmp_path(dir_path);
    if norm.is_empty() {
        return true;
    }

    // SAFETY: Null-terminated UTF-16 directory path via stack/heap `with_long_wide`.
    let attrs = with_long_wide(dir_path, |wide| unsafe { GetFileAttributesW(wide) });
    if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return true;
    }

    for pref in protected_subtree_prefixes() {
        if starts_with_path_lower(&norm, pref) {
            return true;
        }
    }

    if norm.len() >= 3 && norm.as_bytes()[1] == b':' && norm.as_bytes()[2] == b'\\' {
        let tail = &norm[3..];
        for pref in [
            "system volume information",
            "$recycle.bin",
            "recovery",
            "boot",
            "efi",
            "config.msi",
            "msocache",
            "windows",
        ] {
            if starts_with_path_lower(tail, pref) {
                return true;
            }
        }
    }

    false
}

/// Returns `true` if a file path touches protected OS locations, page/boot files, registry hives,
/// or traverses any reparse point.
pub fn is_protected_system_path(path: &Path) -> bool {
    if is_root_or_home_directory(path) || has_reparse_point_component(path) {
        return true;
    }
    if is_protected_system_subtree(path) {
        return true;
    }

    let norm = normalize_cmp_path(path);
    if norm.len() >= 3 && norm.as_bytes()[1] == b':' && norm.as_bytes()[2] == b'\\' {
        let tail = &norm[3..];
        if matches!(
            tail,
            "pagefile.sys"
                | "hiberfil.sys"
                | "swapfile.sys"
                | "bootmgr"
                | "bootnxt"
                | "bootsect.bak"
                | "dumpstack.log.tmp"
        ) {
            return true;
        }
    }

    if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
        let fl = fname.to_ascii_lowercase();
        if matches!(fl.as_str(), "ntuser.dat" | "usrclass.dat" | "ntuser.ini") {
            return true;
        }
    }

    false
}

/// Zero-syscall leaf protection check for regular files traversed inside a root/subtree whose
/// ancestors have already been verified reparse-free and non-protected.
#[inline]
pub fn is_protected_leaf_file(path: &Path, file_name: &str) -> bool {
    if file_name.eq_ignore_ascii_case("ntuser.dat")
        || file_name.eq_ignore_ascii_case("usrclass.dat")
        || file_name.eq_ignore_ascii_case("ntuser.ini")
    {
        return true;
    }
    let is_root_sys_file = file_name.eq_ignore_ascii_case("pagefile.sys")
        || file_name.eq_ignore_ascii_case("hiberfil.sys")
        || file_name.eq_ignore_ascii_case("swapfile.sys")
        || file_name.eq_ignore_ascii_case("bootmgr")
        || file_name.eq_ignore_ascii_case("bootnxt")
        || file_name.eq_ignore_ascii_case("bootsect.bak")
        || file_name.eq_ignore_ascii_case("dumpstack.log.tmp");
    if is_root_sys_file && let Some(parent) = path.parent() {
        let p_norm = normalize_cmp_path(parent);
        if p_norm.len() <= 3 && p_norm.as_bytes().get(1) == Some(&b':') {
            return true;
        }
    }
    false
}

fn move_to_override_dir(file_path: &Path, trash_dir: &Path) -> bool {
    let base_name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "item".to_string());
    let mut dst = trash_dir.join(&base_name);
    let mut suffix = 1u32;
    while dst.exists() {
        dst = trash_dir.join(format!("{base_name}_{suffix}"));
        suffix += 1;
    }
    if fs::rename(file_path, &dst).is_ok() {
        return true;
    }
    if fs::copy(file_path, &dst).is_ok() {
        return fs::remove_file(file_path).is_ok();
    }
    false
}

/// Move one file to sandbox override directory OR Windows Recycle Bin via `SHFileOperationW`.
pub fn move_to_trash(file_path: &Path, test_trash_dir_override: Option<&Path>) -> bool {
    if let Some(trash_dir) = test_trash_dir_override.filter(|p| !p.as_os_str().is_empty()) {
        if fs::create_dir_all(trash_dir).is_err() {
            return false;
        }
        return move_to_override_dir(file_path, trash_dir);
    }

    let wpath = sanitize_shfileop_wide(file_path);
    if wpath.is_empty() {
        return false;
    }
    let _com = ScopedComSta::enter();
    let mut double_null = wpath;
    double_null.push(0);
    double_null.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: Default::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(double_null.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOF_NOCONFIRMMKDIR)
            .0 as u16,
        fAnyOperationsAborted: Default::default(),
        hNameMappings: core::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };

    // SAFETY: `pFrom` is double-null-terminated UTF-16 and `op` lives for the call.
    let res = unsafe { SHFileOperationW(&mut op) };
    if res != 0 || op.fAnyOperationsAborted.as_bool() {
        return false;
    }

    let check_w = to_long_wide(file_path);
    // SAFETY: Valid null-terminated UTF-16 path.
    unsafe { GetFileAttributesW(PCWSTR(check_w.as_ptr())) == INVALID_FILE_ATTRIBUTES }
}

/// Move a batch of files to Recycle Bin in 64-item `SHFileOperationW` chunks with per-file fallback.
pub fn move_batch_to_trash(
    file_paths: &[PathBuf],
    test_trash_dir_override: Option<&Path>,
) -> Vec<bool> {
    let mut moved = vec![false; file_paths.len()];
    if file_paths.is_empty() {
        return moved;
    }
    if let Some(override_dir) = test_trash_dir_override.filter(|p| !p.as_os_str().is_empty()) {
        if fs::create_dir_all(override_dir).is_err() {
            return moved;
        }
        for (i, p) in file_paths.iter().enumerate() {
            moved[i] = move_to_override_dir(p, override_dir);
        }
        return moved;
    }

    let _com = ScopedComSta::enter();
    for chunk in file_paths
        .iter()
        .enumerate()
        .collect::<Vec<_>>()
        .chunks(TRASH_BATCH_SIZE)
    {
        let mut chunk_indices = Vec::with_capacity(chunk.len());
        let mut double_null: Vec<u16> = Vec::new();
        for &(orig_idx, p) in chunk {
            let wp = sanitize_shfileop_wide(p);
            if wp.is_empty() {
                continue;
            }
            chunk_indices.push(orig_idx);
            double_null.extend_from_slice(&wp);
            double_null.push(0);
        }
        if chunk_indices.is_empty() {
            continue;
        }
        double_null.push(0);

        let mut op = SHFILEOPSTRUCTW {
            hwnd: Default::default(),
            wFunc: FO_DELETE,
            pFrom: PCWSTR(double_null.as_ptr()),
            pTo: PCWSTR::null(),
            fFlags: (FOF_ALLOWUNDO
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOF_SILENT
                | FOF_NOCONFIRMMKDIR)
                .0 as u16,
            fAnyOperationsAborted: Default::default(),
            hNameMappings: core::ptr::null_mut(),
            lpszProgressTitle: PCWSTR::null(),
        };

        // SAFETY: `pFrom` is double-null-terminated UTF-16 and `op` is initialized cleanly.
        let res = unsafe { SHFileOperationW(&mut op) };
        if res == 0 && !op.fAnyOperationsAborted.as_bool() {
            for &orig_idx in &chunk_indices {
                let check_w = to_long_wide(&file_paths[orig_idx]);
                // SAFETY: Valid null-terminated UTF-16 path.
                let gone = unsafe {
                    GetFileAttributesW(PCWSTR(check_w.as_ptr())) == INVALID_FILE_ATTRIBUTES
                };
                moved[orig_idx] = gone;
            }
        } else {
            for &orig_idx in &chunk_indices {
                moved[orig_idx] = move_to_trash(&file_paths[orig_idx], None);
            }
        }
    }
    moved
}

/// Permanently delete a regular file (clearing `FILE_ATTRIBUTE_READONLY` if needed on `ERROR_ACCESS_DENIED`).
pub fn delete_file_permanent(file_path: &Path) -> bool {
    let wpath = to_long_wide(file_path);
    if wpath.is_empty() {
        return false;
    }
    // SAFETY: Null-terminated UTF-16 file path.
    if unsafe { DeleteFileW(PCWSTR(wpath.as_ptr())) }.is_ok() {
        return true;
    }
    // SAFETY: Check GetLastError right after DeleteFileW failure.
    if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
        // SAFETY: Query attributes before stripping READONLY bit.
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wpath.as_ptr())) };
        if attrs != INVALID_FILE_ATTRIBUTES
            && (attrs & FILE_ATTRIBUTE_READONLY.0) != 0
            && unsafe {
                SetFileAttributesW(
                    PCWSTR(wpath.as_ptr()),
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(
                        attrs & !FILE_ATTRIBUTE_READONLY.0,
                    ),
                )
            }
            .is_ok()
        {
            return unsafe { DeleteFileW(PCWSTR(wpath.as_ptr())) }.is_ok();
        }
    }
    false
}

/// Query Windows Recycle Bin size and item count across all fixed drives.
pub fn query_recycle_bin() -> Option<(u64, u64)> {
    let _com = ScopedComSta::enter();
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Valid `cbSize`-initialized `SHQUERYRBINFO` and null root for all fixed drives.
    if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.is_err() {
        return None;
    }
    let bytes = if info.i64Size > 0 {
        info.i64Size as u64
    } else {
        0
    };
    let count = if info.i64NumItems > 0 {
        info.i64NumItems as u64
    } else {
        0
    };
    Some((bytes, count))
}

/// Permanently empty Windows Recycle Bin silently without confirmation prompts.
pub fn empty_recycle_bin() -> bool {
    let _com = ScopedComSta::enter();
    if let Some((bytes, count)) = query_recycle_bin()
        && bytes == 0
        && count == 0
    {
        return true;
    }
    // SAFETY: Null parent window & null drive path empties all Recycle Bins silently.
    unsafe {
        SHEmptyRecycleBinW(
            None,
            PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    }
    .is_ok()
}

/// Build the full Windows Deep Cleanup target catalog (8 allow-listed categories).
pub fn get_deep_cleanup_targets() -> Vec<DeepTargetSpec> {
    let _com = ScopedComSta::enter();
    let local_app = local_app_data_dir();
    let program_data = program_data_dir();
    let win_dir = system_windows_dir_or_env();
    let running = snapshot_running_process_names_lower();

    let mut list = Vec::with_capacity(8);

    // 1. User Temp
    {
        let mut roots = Vec::new();
        let env_temp = std::env::temp_dir();
        let env_temp_low = normalize_cmp_path(&env_temp);
        push_if_dir_exists(&mut roots, env_temp);
        if let Some(ref la) = local_app {
            let lt = la.join("Temp");
            if normalize_cmp_path(&lt) != env_temp_low {
                push_if_dir_exists(&mut roots, lt);
            }
        }
        list.push(DeepTargetSpec {
            target_id: "user_temp",
            category: "System Temp",
            display_name: "User Temporary Files",
            description: "Disposable temporary files in your user Temp folder.",
            is_available: !roots.is_empty(),
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            requires_admin: false,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    }

    // 2. System Temp (includes System32\temp for CLI Junks Cleaner parity if present)
    {
        let mut roots = Vec::new();
        if let Some(ref wd) = win_dir {
            push_if_dir_exists(&mut roots, wd.join("Temp"));
            let sys32_temp = wd.join("System32").join("temp");
            if dir_exists_no_reparse(&sys32_temp) {
                roots.push(sys32_temp);
            }
        }
        list.push(DeepTargetSpec {
            target_id: "system_temp",
            category: "System Temp",
            display_name: "Windows System Temp",
            description: "System-wide temporary working files in Windows\\Temp.",
            is_available: !roots.is_empty(),
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            requires_admin: true,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    }

    // 3. Windows Update Cache
    {
        let mut roots = Vec::new();
        if let Some(ref wd) = win_dir {
            push_if_dir_exists(&mut roots, wd.join("SoftwareDistribution").join("Download"));
        }
        list.push(DeepTargetSpec {
            target_id: "win_update_cache",
            category: "Update & Installer",
            display_name: "Windows Update Cache",
            description: "Downloaded Windows Update installer packages in SoftwareDistribution\\Download.",
            is_available: !roots.is_empty(),
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            requires_admin: true,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    }

    // 4. Error Reports & Crash Dumps
    {
        let mut roots = Vec::new();
        if let Some(ref la) = local_app {
            push_if_dir_exists(&mut roots, la.join("CrashDumps"));
            push_if_dir_exists(&mut roots, la.join("Microsoft").join("Windows").join("WER"));
        }
        if let Some(ref pd) = program_data {
            let wer = pd.join("Microsoft").join("Windows").join("WER");
            push_if_dir_exists(&mut roots, wer.join("ReportArchive"));
            push_if_dir_exists(&mut roots, wer.join("ReportQueue"));
            push_if_dir_exists(&mut roots, wer.join("Temp"));
        }
        if let Some(ref wd) = win_dir {
            push_if_dir_exists(&mut roots, wd.join("Minidump"));
        }
        list.push(DeepTargetSpec {
            target_id: "wer_reports",
            category: "Diagnostics & Dumps",
            display_name: "Error Reports & Crash Dumps",
            description: "Windows Error Reporting archives, CrashDumps, and kernel Minidump files.",
            is_available: !roots.is_empty(),
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            requires_admin: false,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    }

    // 5. Thumbnail & Icon Cache
    {
        let mut roots = Vec::new();
        if let Some(ref la) = local_app {
            push_if_dir_exists(
                &mut roots,
                la.join("Microsoft").join("Windows").join("Explorer"),
            );
        }
        list.push(DeepTargetSpec {
            target_id: "thumb_cache",
            category: "Graphics & Caches",
            display_name: "Thumbnail & Icon Cache",
            description: "Explorer thumbnail and icon database caches (rebuilt automatically as needed).",
            is_available: !roots.is_empty(),
            roots,
            allowed_filename_prefixes: &["thumbcache_", "iconcache_"],
            risk_level: JC_RISK_LOW,
            requires_admin: false,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    }

    // 6. DirectX & GPU Shader Caches
    {
        let mut roots = Vec::new();
        if let Some(ref la) = local_app {
            push_if_dir_exists(&mut roots, la.join("D3DSCache"));
            push_if_dir_exists(&mut roots, la.join("NVIDIA").join("DXCache"));
            push_if_dir_exists(&mut roots, la.join("NVIDIA").join("GLCache"));
            push_if_dir_exists(&mut roots, la.join("AMD").join("DxCache"));
            push_if_dir_exists(&mut roots, la.join("Intel").join("ShaderCache"));
        }
        list.push(DeepTargetSpec {
            target_id: "shader_cache",
            category: "Graphics & Caches",
            display_name: "DirectX & GPU Shader Caches",
            description: "Compiled DirectX, NVIDIA, AMD, and Intel shader caches.",
            is_available: !roots.is_empty(),
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            requires_admin: false,
            default_enabled: true,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: false,
        });
    }

    // 7. Browser Caches (Closed browsers only; cache subdirs only)
    {
        let chrome_up = running.contains("chrome.exe");
        let edge_up = running.contains("msedge.exe");
        let brave_up = running.contains("brave.exe");
        let ff_up = running.contains("firefox.exe");
        let browser_is_running = chrome_up || edge_up || brave_up || ff_up;

        let mut roots = Vec::new();
        if let Some(ref la) = local_app {
            if !chrome_up {
                collect_chromium_cache_roots(
                    &la.join("Google").join("Chrome").join("User Data"),
                    &mut roots,
                );
            }
            if !edge_up {
                collect_chromium_cache_roots(
                    &la.join("Microsoft").join("Edge").join("User Data"),
                    &mut roots,
                );
            }
            if !brave_up {
                collect_chromium_cache_roots(
                    &la.join("BraveSoftware")
                        .join("Brave-Browser")
                        .join("User Data"),
                    &mut roots,
                );
            }
            if !ff_up {
                collect_firefox_cache_roots(
                    &la.join("Mozilla").join("Firefox").join("Profiles"),
                    &mut roots,
                );
            }
        }
        list.push(DeepTargetSpec {
            target_id: "browser_cache",
            category: "Browser Caches",
            display_name: "Web Browser Caches (Closed Browsers)",
            description: "Cache subdirectories only for closed browsers; never touches logins, cookies, or bookmarks.",
            is_available: !roots.is_empty() || browser_is_running,
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_LOW,
            requires_admin: false,
            default_enabled: true,
            is_browser_target: true,
            browser_is_running,
            is_virtual_recycle_bin: false,
        });
    }

    // 8. Windows Recycle Bin (Opt-in)
    list.push(DeepTargetSpec {
        target_id: "recycle_bin",
        category: "Recycle Bin",
        display_name: "Windows Recycle Bin (Opt-In)",
        description: "Permanently empty items currently stored in Windows Recycle Bin.",
        roots: Vec::new(),
        allowed_filename_prefixes: &[],
        risk_level: JC_RISK_MEDIUM,
        is_available: true,
        requires_admin: false,
        default_enabled: false,
        is_browser_target: false,
        browser_is_running: false,
        is_virtual_recycle_bin: true,
    });

    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_protection_and_stack_reparse_walk_match_safety_contract() {
        assert!(is_protected_leaf_file(
            Path::new(r"C:\Users\alice\NTUSER.DAT"),
            "NTUSER.DAT"
        ));
        assert!(is_protected_leaf_file(
            Path::new(r"C:\Users\alice\AppData\Local\Microsoft\Windows\UsrClass.dat"),
            "UsrClass.dat"
        ));
        assert!(is_protected_leaf_file(
            Path::new(r"C:\pagefile.sys"),
            "pagefile.sys"
        ));
        assert!(is_protected_leaf_file(
            Path::new(r"D:\hiberfil.sys"),
            "hiberfil.sys"
        ));
        assert!(!is_protected_leaf_file(
            Path::new(r"C:\Users\alice\temp\pagefile.sys"),
            "pagefile.sys"
        ));
        assert!(!is_protected_leaf_file(
            Path::new(r"C:\Users\alice\temp\archive.zip"),
            "archive.zip"
        ));

        let temp_dir = std::env::temp_dir().join("jc_part1_test.dir");
        assert!(!has_reparse_point_component(&temp_dir.join("file.dat")));
    }
}
