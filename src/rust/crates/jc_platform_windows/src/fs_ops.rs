//! Windows path safety, reparse/lock detection, and CLI-parity Quick Cleaner roots.

use jc_abi::types::*;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
    GetFileAttributesW, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_ProgramData, SHGetKnownFolderPath,
};
use windows::core::{GUID, PCWSTR};

pub(crate) struct ScopedComSta(bool);

impl ScopedComSta {
    pub(crate) fn enter() -> Self {
        // SAFETY: Thread-local COM apartment initialization on current worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self(hr.is_ok())
    }
}

impl Drop for ScopedComSta {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Paired with S_OK/S_FALSE from CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

/// Encode a Windows path as null-terminated UTF-16 on the stack when under 247 units,
/// falling back to `to_long_wide` for longer paths cleanly with zero heap allocation on fast paths.
#[inline]
pub fn with_long_wide<R>(path: &Path, f: impl FnOnce(PCWSTR) -> R) -> R {
    let mut stack = [0u16; 256];
    let mut len = 0usize;
    for unit in path.as_os_str().encode_wide() {
        if len >= 247 {
            let heap = to_long_wide(path);
            return f(PCWSTR(heap.as_ptr()));
        }
        stack[len] = unit;
        len += 1;
    }
    stack[len] = 0;
    f(PCWSTR(stack.as_ptr()))
}

/// Encode a Windows path as null-terminated UTF-16, applying `\\?\` only if >= MAX_PATH.
pub fn to_long_wide(path: &Path) -> Vec<u16> {
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    if raw.len() < 248 || raw.starts_with(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16])
    {
        let mut out = raw;
        out.push(0);
        return out;
    }
    let mut prefixed = Vec::with_capacity(raw.len() + 6);
    if raw.starts_with(&[b'\\' as u16, b'\\' as u16]) {
        // UNC path \\server\share -> \\?\UNC\server\share
        prefixed.extend_from_slice(&[
            b'\\' as u16,
            b'\\' as u16,
            b'?' as u16,
            b'\\' as u16,
            b'U' as u16,
            b'N' as u16,
            b'C' as u16,
            b'\\' as u16,
        ]);
        prefixed.extend_from_slice(&raw[2..]);
    } else {
        prefixed.extend_from_slice(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16]);
        prefixed.extend_from_slice(&raw);
    }
    prefixed.push(0);
    prefixed
}

/// Strip Windows `\\?\` / `\\?\UNC\` verbatim prefix and lowercase ASCII separators cleanly.
pub fn normalize_cmp_path(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s.to_ascii_lowercase()
}

/// Check if `path` is a symbolic link or Windows reparse point (junction/mount/symlink).
#[inline]
pub fn is_symlink_or_reparse_point(path: &Path) -> bool {
    // SAFETY: `with_long_wide` supplies a valid NUL-terminated UTF-16 path pointer.
    let attrs = with_long_wide(path, |wide| unsafe { GetFileAttributesW(wide) });
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
}

/// Check if `path` is locked by another process or inaccessible (never traverses reparse points).
pub fn is_file_locked(path: &Path) -> bool {
    with_long_wide(path, |wide| {
        // SAFETY: `wide` is null-terminated UTF-16; handle is closed cleanly below.
        let h = unsafe {
            CreateFileW(
                wide,
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
        };
        match h {
            Ok(handle) => {
                // SAFETY: Valid handle returned by CreateFileW.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                false
            }
            Err(err) => {
                let code = err.code().0 as u32 & 0xFFFF;
                if code == ERROR_SHARING_VIOLATION.0 || code == ERROR_LOCK_VIOLATION.0 {
                    return true;
                }
                if code == ERROR_ACCESS_DENIED.0 {
                    // Retry DELETE access without traversing reparse points so harmless read-only files
                    // can still be checked accurately vs truly ACL/locked files.
                    // SAFETY: `wide` is null-terminated UTF-16.
                    let hd: Result<HANDLE, _> = unsafe {
                        CreateFileW(
                            wide,
                            DELETE.0,
                            FILE_SHARE_NONE,
                            None,
                            OPEN_EXISTING,
                            FILE_FLAG_OPEN_REPARSE_POINT,
                            None,
                        )
                    };
                    return match hd {
                        Ok(hdel) => {
                            unsafe {
                                let _ = CloseHandle(hdel);
                            }
                            false
                        }
                        Err(derr) => {
                            let dcode = derr.code().0 as u32 & 0xFFFF;
                            dcode == ERROR_SHARING_VIOLATION.0
                                || dcode == ERROR_LOCK_VIOLATION.0
                                || dcode == ERROR_ACCESS_DENIED.0
                        }
                    };
                }
                false
            }
        }
    })
}

fn known_folder(folder_id: &GUID) -> Option<PathBuf> {
    let _com = ScopedComSta::enter();
    // SAFETY: `folder_id` is a valid KNOWNFOLDERID GUID and result is freed via CoTaskMemFree.
    let pwstr = unsafe { SHGetKnownFolderPath(folder_id, Default::default(), None) }.ok()?;
    let mut len = 0usize;
    unsafe {
        while *pwstr.0.add(len) != 0 {
            len += 1;
        }
        let slice = core::slice::from_raw_parts(pwstr.0, len);
        let path = PathBuf::from(std::ffi::OsString::from_wide(slice));
        CoTaskMemFree(Some(pwstr.0.cast()));
        Some(path)
    }
}

/// Resolve `%SystemRoot%` (e.g. `C:\Windows`).
pub fn windows_directory() -> Option<PathBuf> {
    let mut buf = [0u16; 320];
    // SAFETY: Buffer fits path length <= 320 wide chars.
    let len = unsafe { GetWindowsDirectoryW(Some(&mut buf)) } as usize;
    if len > 0 && len < buf.len() {
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
    } else {
        std::env::var_os("SystemRoot").map(PathBuf::from)
    }
}

/// Resolve user local AppData folder.
pub fn local_app_data_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
}

/// Resolve current user profile directory.
pub fn user_profile_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_Profile).or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

/// Resolve Windows ProgramData directory.
pub(crate) fn program_data_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_ProgramData)
        .or_else(|| std::env::var_os("ProgramData").map(PathBuf::from))
}

/// Reject dangerous root, OS core, Program Files, and user personal folders for cleanup roots.
pub fn is_forbidden_os_root(canon_path: &Path) -> bool {
    let norm = normalize_cmp_path(canon_path);
    if norm.is_empty() || (norm.len() <= 3 && norm.as_bytes().get(1) == Some(&b':')) {
        return true;
    }

    if let Some(win_dir) = windows_directory() {
        let win_cmp = normalize_cmp_path(&win_dir);
        let sys32_cmp = normalize_cmp_path(&win_dir.join("System32"));
        let winsxs_cmp = normalize_cmp_path(&win_dir.join("WinSxS"));
        if norm == win_cmp || norm == sys32_cmp || norm == winsxs_cmp {
            return true;
        }
    }

    for env_var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(pf) = std::env::var_os(env_var) {
            let pf_cmp = normalize_cmp_path(Path::new(&pf));
            if norm == pf_cmp {
                return true;
            }
        }
    }

    if let Some(profile) = user_profile_dir() {
        let prof_cmp = normalize_cmp_path(&profile);
        if norm == prof_cmp {
            return true;
        }
        for protected_sub in [
            "Desktop",
            "Documents",
            "Pictures",
            "Downloads",
            "Videos",
            "Music",
        ] {
            if norm == normalize_cmp_path(&profile.join(protected_sub)) {
                return true;
            }
        }
    }

    false
}

/// Resolve CLI-parity Quick Junk Cleaner target catalog `(target_id, label, root_dir, risk_level)`.
pub fn quick_clean_targets() -> Vec<(&'static str, &'static str, PathBuf, u32)> {
    let mut list = Vec::new();

    // 1. User Temp (%TEMP% / %TMP% / %LOCALAPPDATA%\Temp)
    let user_temp = std::env::temp_dir();
    if !user_temp.as_os_str().is_empty() {
        list.push(("user_temp", "User Temp", user_temp, JC_RISK_LOW));
    }

    // 2. Windows System Temp & Prefetch & Legacy SystemRoot subdirs (CLI Junks Cleaner parity)
    if let Some(win_dir) = windows_directory() {
        list.push((
            "system_temp",
            "Windows Temp",
            win_dir.join("Temp"),
            JC_RISK_LOW,
        ));
        let sys32_temp = win_dir.join("System32").join("temp");
        if sys32_temp.is_dir() {
            list.push(("sys32_temp", "System32 Temp", sys32_temp, JC_RISK_LOW));
        }
        list.push((
            "prefetch",
            "Windows Prefetch",
            win_dir.join("Prefetch"),
            JC_RISK_MEDIUM,
        ));

        let legacy_win_inet = win_dir.join("INetCache");
        if legacy_win_inet.is_dir() {
            list.push((
                "win_inet",
                "Windows INetCache",
                legacy_win_inet,
                JC_RISK_LOW,
            ));
        }
        let legacy_tif = win_dir.join("Temporary Internet Files");
        if legacy_tif.is_dir() {
            list.push((
                "win_tif",
                "Temporary Internet Files",
                legacy_tif,
                JC_RISK_LOW,
            ));
        }
    }

    // 3. Modern Windows INetCache & Windows Error Reports under LocalAppData
    if let Some(local) = local_app_data_dir() {
        let inet = local.join("Microsoft").join("Windows").join("INetCache");
        if inet.is_dir() {
            list.push(("inet_cache", "INetCache", inet, JC_RISK_LOW));
        }
        let wer_archive = local
            .join("Microsoft")
            .join("Windows")
            .join("WER")
            .join("ReportArchive");
        if wer_archive.is_dir() {
            list.push(("wer_archive", "WER ReportArchive", wer_archive, JC_RISK_LOW));
        }
        let wer_queue = local
            .join("Microsoft")
            .join("Windows")
            .join("WER")
            .join("ReportQueue");
        if wer_queue.is_dir() {
            list.push(("wer_queue", "WER ReportQueue", wer_queue, JC_RISK_LOW));
        }
    }

    list
}
