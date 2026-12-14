//! Windows Geek-parity application discovery, HICON RGBA8888 extraction,
//! bounded directory sizing, and direct process uninstaller orchestration.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use jc_abi::ffi::copy_cstr;
use jc_abi::types::*;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, ERROR_MORE_DATA, FILETIME, HANDLE,
    HLOCAL, HWND, LocalFree, MAX_PATH, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_FLAGS_AND_ATTRIBUTES, GetFileAttributesW,
    INVALID_FILE_ATTRIBUTES, SearchPathW,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JobObjectBasicProcessIdList, QueryInformationJobObject,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    REG_DWORD, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegQueryValueExW,
};
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{
    CreateProcessW, GetCurrentProcess, GetExitCodeProcess, GetProcessId, OpenProcess,
    OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, STARTUPINFOW, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs,
    FOLDERID_PublicDesktop, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW, SHGetKnownFolderPath,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DestroyIcon, DrawIconEx, HICON, PrivateExtractIconsW, SW_SHOWNORMAL,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::disk::enumerate_directory;
use crate::fs_ops::{is_symlink_or_reparse_point, windows_directory};

mod appx;
mod leftovers;

pub use leftovers::{
    execute_leftover_cleanup, execute_registry_cleanup, scan_app_leftovers,
    scan_app_registry_leftovers,
};

const MAX_INSTALL_DEPTH: u32 = 8;
const DEFAULT_UNINSTALL_TIMEOUT_MS: u32 = 300_000;
const WAIT_POLL_MS: u32 = 100;

struct HandleGuard(HANDLE);

impl HandleGuard {
    fn new(handle: HANDLE) -> Option<Self> {
        if handle.is_invalid() || handle.0.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: Owned Win32 kernel handle closed once on drop.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

pub(super) struct RegKeyGuard(HKEY);

impl RegKeyGuard {
    pub(super) fn open_with_access(
        root: HKEY,
        subkey: &str,
        access: windows::Win32::System::Registry::REG_SAM_FLAGS,
    ) -> Option<Self> {
        let mut hkey = HKEY::default();
        // SAFETY: `wide` is NUL-terminated UTF-16 and `hkey` receives an opened registry key.
        let status = with_wide_z(subkey, |wide| unsafe {
            RegOpenKeyExW(root, wide, Some(0), access, &mut hkey)
        });
        if status.is_ok() {
            Some(Self(hkey))
        } else {
            None
        }
    }

    pub(super) fn open(root: HKEY, subkey: &str, wow64_flag: u32) -> Option<Self> {
        Self::open_with_access(
            root,
            subkey,
            KEY_READ | windows::Win32::System::Registry::REG_SAM_FLAGS(wow64_flag),
        )
    }

    pub(super) fn raw(&self) -> HKEY {
        self.0
    }
}

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Valid HKEY handle opened by RegOpenKeyExW.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }
}

pub(super) struct ComGuard(bool);

impl ComGuard {
    pub(super) fn init_apartment() -> Self {
        // SAFETY: Initializes COM STA for Shell/icon extraction calls on current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Paired only when CoInitializeEx succeeded on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct IconGuard(HICON);

impl IconGuard {
    fn raw(&self) -> HICON {
        self.0
    }
}

impl Drop for IconGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: HICON extracted cleanly and owned exclusively by this wrapper.
            let _ = unsafe { DestroyIcon(self.0) };
        }
    }
}

struct ScreenDcGuard(HDC);

impl ScreenDcGuard {
    fn acquire() -> Option<Self> {
        // SAFETY: Acquires display DC for offscreen compatible DCs/DIB sections.
        let dc = unsafe { GetDC(None) };
        if dc.0.is_null() { None } else { Some(Self(dc)) }
    }
}

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Releases screen DC acquired via GetDC(None).
            unsafe { ReleaseDC(None, self.0) };
        }
    }
}

struct CompatDcGuard(HDC);

impl CompatDcGuard {
    fn create(screen: HDC) -> Option<Self> {
        // SAFETY: Creates compatible memory DC paired with Drop.
        let dc = unsafe { CreateCompatibleDC(Some(screen)) };
        if dc.0.is_null() { None } else { Some(Self(dc)) }
    }
}

impl Drop for CompatDcGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Deletes memory DC created via CreateCompatibleDC.
            let _ = unsafe { DeleteDC(self.0) };
        }
    }
}

struct BitmapGuard(HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Deletes HBITMAP created by CreateDIBSection.
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

#[derive(Default)]
pub(super) struct AppRecord {
    subkey_name: String,
    app_id: String,
    display_name: String,
    publisher: String,
    display_version: String,
    install_date: String,
    install_location: String,
    uninstall_string: String,
    quiet_uninstall_string: String,
    display_icon: String,
    resolved_icon_source: String,
    registry_key_path: String,
    product_code: String,
    package_full_name: String,
    estimated_size_bytes: u64,
    installer_type: u32,
    hive: u32,
    is_windows_installer: bool,
    is_system_component: bool,
    is_update: bool,
    can_uninstall: bool,
    is_store_app: bool,
}

impl AppRecord {
    fn quality_score(&self) -> i32 {
        let mut score = 0;
        if self.hive != JC_HIVE_MSI_USERDATA {
            score += 6;
        }
        if !self.uninstall_string.is_empty() {
            score += 4;
        }
        if !self.quiet_uninstall_string.is_empty() {
            score += 2;
        }
        if !self.install_location.is_empty() {
            score += 4;
        }
        if !self.resolved_icon_source.is_empty() {
            score += 2;
        }
        if !self.publisher.is_empty() {
            score += 1;
        }
        if !self.display_version.is_empty() {
            score += 1;
        }
        if self.estimated_size_bytes > 0 {
            score += 1;
        }
        if self.hive == JC_HIVE_HKLM_64 {
            score += 2;
        } else if self.hive == JC_HIVE_HKCU {
            score += 1;
        }
        score
    }
}

pub(super) fn with_wide_z<R>(s: &str, f: impl FnOnce(PCWSTR) -> R) -> R {
    let mut stack = [0u16; 260];
    let mut len = 0usize;
    for unit in OsStr::new(s).encode_wide() {
        if len + 1 >= stack.len() {
            let heap = to_wide_z(s);
            return f(PCWSTR(heap.as_ptr()));
        }
        stack[len] = unit;
        len += 1;
    }
    stack[len] = 0;
    f(PCWSTR(stack.as_ptr()))
}

pub(super) fn to_wide_z(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(super) fn wide_slice_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&ch| ch == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

pub(super) fn strip_quotes(raw: &str) -> String {
    let s = raw.trim();
    let stripped = if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else {
        s
    };
    stripped.trim().to_string()
}

fn expand_env_vars(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() || !trimmed.contains('%') {
        return trimmed.to_string();
    }
    with_wide_z(trimmed, |src_w| {
        let mut stack_buf = [0u16; 512];
        // SAFETY: `src_w` is NUL-terminated UTF-16 and `stack_buf` receives expanded path cleanly.
        let len = unsafe { ExpandEnvironmentStringsW(src_w, Some(&mut stack_buf)) };
        if len == 0 {
            trimmed.to_string()
        } else if (len as usize) <= stack_buf.len() {
            wide_slice_to_string(&stack_buf).trim().to_string()
        } else {
            let mut heap_buf = vec![0u16; len as usize + 2];
            let len2 = unsafe { ExpandEnvironmentStringsW(src_w, Some(&mut heap_buf)) };
            if len2 > 0 && (len2 as usize) <= heap_buf.len() {
                wide_slice_to_string(&heap_buf).trim().to_string()
            } else {
                trimmed.to_string()
            }
        }
    })
}

fn file_exists_non_dir(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    // SAFETY: `with_wide_z` passes NUL-terminated UTF-16 pointer.
    let attrs = with_wide_z(path, |wide| unsafe { GetFileAttributesW(wide) });
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_DIRECTORY.0) == 0
}

pub(super) fn normalized_key_no_canon(resolved: &Path) -> String {
    let raw = resolved.to_string_lossy();
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if let Some(unc_tail) = rest.strip_prefix("UNC\\") {
            format!(r"\\{unc_tail}")
        } else {
            rest.to_string()
        }
    } else {
        raw.into_owned()
    };
    let mut key = stripped.replace('/', r"\");
    while key.len() > 3 && key.ends_with('\\') {
        key.pop();
    }
    key.to_lowercase()
}

pub(super) fn normalize_path_key(path: &Path) -> String {
    match fs::canonicalize(path) {
        Ok(canon) => normalized_key_no_canon(&canon),
        Err(_) => normalized_key_no_canon(path),
    }
}

fn windows_dir_key() -> Option<&'static str> {
    static WIN_KEY: OnceLock<Option<String>> = OnceLock::new();
    WIN_KEY
        .get_or_init(|| get_windows_dir_path().map(|p| normalize_path_key(&p)))
        .as_deref()
}

pub(super) fn get_known_folder(folder_id: &GUID) -> Option<PathBuf> {
    // SAFETY: `folder_id` is a valid KNOWNFOLDERID GUID and result is freed via CoTaskMemFree.
    let pwstr = unsafe { SHGetKnownFolderPath(folder_id, Default::default(), None) }.ok()?;
    // SAFETY: `pwstr` is valid NUL-terminated UTF-16 returned by Shell.
    let s = unsafe { pwstr.to_string() }.ok();
    // SAFETY: Paired CoTaskMemFree on Shell-allocated string pointer.
    unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
    s.filter(|p| !p.is_empty()).map(PathBuf::from)
}

fn get_windows_dir_path() -> Option<PathBuf> {
    static WIN_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    WIN_DIR
        .get_or_init(|| {
            if let Some(dir) = windows_directory() {
                return Some(dir);
            }
            let mut buf = [0u16; MAX_PATH as usize];
            // SAFETY: `buf` receives system Windows directory path.
            let len = unsafe { GetWindowsDirectoryW(Some(&mut buf)) };
            if len == 0 || (len as usize) > buf.len() {
                None
            } else {
                Some(PathBuf::from(wide_slice_to_string(&buf)))
            }
        })
        .clone()
}

fn get_system_dir_path() -> Option<PathBuf> {
    static SYS_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    SYS_DIR
        .get_or_init(|| {
            let mut buf = [0u16; MAX_PATH as usize];
            // SAFETY: `buf` receives System32 directory path.
            let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) };
            if len == 0 || (len as usize) > buf.len() {
                None
            } else {
                Some(PathBuf::from(wide_slice_to_string(&buf)))
            }
        })
        .clone()
}

fn forbidden_install_roots() -> &'static [String] {
    static FORBIDDEN: OnceLock<Vec<String>> = OnceLock::new();
    FORBIDDEN.get_or_init(|| {
        let _com = ComGuard::init_apartment();
        let mut roots = Vec::new();
        let mut push_path = |p: &Path| {
            if !p.as_os_str().is_empty() {
                roots.push(normalize_path_key(p));
            }
        };

        if let Some(win_dir) = get_windows_dir_path() {
            push_path(&win_dir);
            push_path(&win_dir.join("System32"));
            push_path(&win_dir.join("SysWOW64"));
            push_path(&win_dir.join("WinSxS"));
        }

        for env_name in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "CommonProgramFiles",
            "CommonProgramFiles(x86)",
            "ProgramData",
            "ALLUSERSPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "USERPROFILE",
            "TEMP",
            "TMP",
        ] {
            if let Ok(val) = std::env::var(env_name)
                && !val.is_empty()
            {
                let path = PathBuf::from(&val);
                push_path(&path);
                if env_name == "LOCALAPPDATA" {
                    push_path(&path.join("Programs"));
                }
            }
        }

        for fid in [
            &FOLDERID_Programs,
            &FOLDERID_CommonPrograms,
            &FOLDERID_Desktop,
            &FOLDERID_PublicDesktop,
        ] {
            if let Some(p) = get_known_folder(fid) {
                push_path(&p);
                if (fid == &FOLDERID_Programs || fid == &FOLDERID_CommonPrograms)
                    && let Some(parent) = p.parent()
                {
                    push_path(parent);
                }
            }
        }

        roots.sort();
        roots.dedup();
        roots
    })
}

pub(super) fn is_safe_app_directory(candidate: &Path) -> bool {
    if candidate.as_os_str().is_empty() {
        return false;
    }
    let norm = match fs::canonicalize(candidate) {
        Ok(p) => p,
        Err(_) => return false,
    };
    if norm.parent().is_none()
        || is_symlink_or_reparse_point(candidate)
        || is_symlink_or_reparse_point(&norm)
    {
        return false;
    }

    let norm_key = normalized_key_no_canon(&norm);
    if norm_key.len() <= 3 {
        return false;
    }
    if forbidden_install_roots().iter().any(|f| f == &norm_key) {
        return false;
    }

    if let Some(win_key) = windows_dir_key()
        && (norm_key == win_key
            || (norm_key.starts_with(win_key)
                && norm_key.as_bytes().get(win_key.len()).copied() == Some(b'\\')))
    {
        return false;
    }
    true
}

fn is_generic_runner_exe(exe_path: &str) -> bool {
    let fname = Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        fname.as_str(),
        "msiexec.exe"
            | "msiexec"
            | "rundll32.exe"
            | "regsvr32.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "wscript.exe"
            | "cscript.exe"
    )
}

fn resolve_bare_or_msi_command(mut exe: String, mut args: String) -> (String, String) {
    if !exe.contains(['\\', '/'])
        && let Some(resolved) = search_exe_on_path(&exe)
    {
        exe = resolved.to_string_lossy().into_owned();
    }

    if exe.to_ascii_lowercase().ends_with(".msi") {
        let msiexec = get_system_dir_path()
            .map(|d| d.join("msiexec.exe").to_string_lossy().into_owned())
            .unwrap_or_else(|| "msiexec.exe".to_string());
        let quoted_msi = format!("\"{exe}\"");
        args = if args.is_empty() {
            format!("/x {quoted_msi}")
        } else if args.to_ascii_lowercase().contains("/x") {
            args
        } else {
            format!("/x {quoted_msi} {args}")
        };
        exe = msiexec;
    } else if is_msiexec_exe(&exe) {
        args = normalize_msi_uninstall_args(&args);
    }
    (exe, args)
}

fn is_msiexec_exe(exe_path: &str) -> bool {
    let fname = Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    fname.eq_ignore_ascii_case("msiexec.exe") || fname.eq_ignore_ascii_case("msiexec")
}

/// Convert `MsiExec.exe /I{GUID}` repair/modify commands to `/X{GUID}` uninstall cleanly.
fn normalize_msi_uninstall_args(args: &str) -> String {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    if tokens.is_empty() {
        return String::new();
    }
    let has_explicit_x = tokens.iter().any(|t| {
        let tl = t.to_ascii_lowercase();
        tl == "/x"
            || tl == "-x"
            || tl.starts_with("/x{")
            || tl.starts_with("-x{")
            || tl == "/uninstall"
            || tl == "-uninstall"
    });
    if has_explicit_x {
        return args.trim().to_string();
    }

    let mut changed = false;
    let mut rebuilt = Vec::with_capacity(tokens.len());
    for tok in tokens {
        let tb = tok.as_bytes();
        if tb.len() >= 2
            && (tb[0] == b'/' || tb[0] == b'-')
            && (tb[1] == b'i' || tb[1] == b'I')
            && (tb.len() == 2 || tb[2] == b'{')
        {
            let mut fixed = tok.to_string();
            // SAFETY: Replacing ASCII 'i'/'I' byte at offset 1 with ASCII 'X'.
            unsafe {
                fixed.as_bytes_mut()[1] = b'X';
            }
            rebuilt.push(fixed);
            changed = true;
        } else {
            rebuilt.push(tok.to_string());
        }
    }
    if changed {
        rebuilt.join(" ")
    } else {
        args.trim().to_string()
    }
}

fn split_command_and_args(raw_cmd: &str) -> Option<(String, String)> {
    let cmd = expand_env_vars(raw_cmd);
    if cmd.is_empty() {
        return None;
    }

    if let Some(after_open) = cmd.strip_prefix('"') {
        let close_idx = after_open.find('"')?;
        let exe = after_open[..close_idx].trim().to_string();
        let args = after_open[close_idx + 1..].trim().to_string();
        return if exe.is_empty() {
            None
        } else {
            Some(resolve_bare_or_msi_command(exe, args))
        };
    }

    let lower = cmd.to_ascii_lowercase();
    if lower == "msiexec" || lower.starts_with("msiexec ") || lower.starts_with("msiexec.exe") {
        let exe = get_system_dir_path()
            .map(|d| d.join("msiexec.exe").to_string_lossy().into_owned())
            .unwrap_or_else(|| "msiexec.exe".to_string());
        let args = cmd
            .find([' ', '\t'])
            .map(|sp| cmd[sp + 1..].trim().to_string())
            .unwrap_or_default();
        return Some(resolve_bare_or_msi_command(exe, args));
    }

    let bytes = cmd.as_bytes();
    for pos in 0..=bytes.len() {
        if pos == bytes.len() || bytes[pos] == b' ' || bytes[pos] == b'\t' {
            if !cmd.is_char_boundary(pos) {
                continue;
            }
            let cand = cmd[..pos].trim();
            let cand_lower = cand.to_ascii_lowercase();
            let looks_exec = cand_lower.ends_with(".exe")
                || cand_lower.ends_with(".bat")
                || cand_lower.ends_with(".cmd")
                || cand_lower.ends_with(".msi");
            if (looks_exec || pos == bytes.len()) && file_exists_non_dir(cand) {
                let args = if pos < bytes.len() {
                    cmd[pos + 1..].trim().to_string()
                } else {
                    String::new()
                };
                return Some(resolve_bare_or_msi_command(cand.to_string(), args));
            }
        }
    }

    let (exe, args) = match cmd.find([' ', '\t']) {
        Some(sp) => (
            cmd[..sp].trim().to_string(),
            cmd[sp + 1..].trim().to_string(),
        ),
        None => (cmd, String::new()),
    };
    if exe.is_empty() {
        None
    } else {
        Some(resolve_bare_or_msi_command(exe, args))
    }
}

fn sanitize_icon_path(raw_icon: &str) -> String {
    let mut s = strip_quotes(raw_icon);
    if let Some(comma) = s.rfind(',') {
        let tail = &s[comma + 1..];
        if !tail.is_empty()
            && tail
                .chars()
                .all(|c| c.is_ascii_digit() || c == '-' || c.is_whitespace())
        {
            s = s[..comma].trim().to_string();
        }
    }
    strip_quotes(&s)
}

fn parse_icon_spec(raw_spec: &str) -> Option<(String, i32)> {
    let mut s = raw_spec.trim().to_string();
    if s.is_empty() {
        return None;
    }
    let mut index = 0i32;
    if let Some(comma) = s.rfind(',') {
        let tail = s[comma + 1..].trim();
        if !tail.is_empty()
            && let Ok(parsed) = tail.parse::<i32>()
        {
            index = parsed;
            s = s[..comma].trim().to_string();
        }
    }
    let file_path = expand_env_vars(&strip_quotes(&s));
    if file_path.is_empty() {
        None
    } else {
        Some((file_path, index))
    }
}

fn accept_safe_dir(dir: &Path) -> Option<String> {
    if dir.as_os_str().is_empty() || !dir.is_dir() || is_symlink_or_reparse_point(dir) {
        return None;
    }
    if !is_safe_app_directory(dir) {
        return None;
    }
    let canon = fs::canonicalize(dir)
        .map(|p| {
            let s = p.to_string_lossy();
            s.strip_prefix(r"\\?\")
                .map(str::to_string)
                .unwrap_or_else(|| s.into_owned())
        })
        .unwrap_or_else(|_| dir.to_string_lossy().into_owned());
    Some(canon)
}

fn search_exe_on_path(exe: &str) -> Option<PathBuf> {
    let mut out = [0u16; MAX_PATH as usize];
    let len = with_wide_z(exe, |exe_w| {
        with_wide_z(".exe", |ext_w| unsafe {
            // SAFETY: `exe_w` and `ext_w` are NUL-terminated UTF-16 and `out` has MAX_PATH slots.
            SearchPathW(None, exe_w, ext_w, Some(&mut out), None)
        })
    });
    if len == 0 || (len as usize) >= out.len() {
        None
    } else {
        Some(PathBuf::from(wide_slice_to_string(&out)))
    }
}

fn find_safe_install_location(
    reg_install_loc: &str,
    uninstall_str: &str,
    display_icon: &str,
    display_name: &str,
    publisher: &str,
) -> String {
    if !reg_install_loc.is_empty() {
        let expanded = expand_env_vars(&strip_quotes(reg_install_loc));
        if let Some(ok) = accept_safe_dir(Path::new(&expanded)) {
            return ok;
        }
    }

    if !uninstall_str.is_empty()
        && !uninstall_str
            .to_ascii_lowercase()
            .contains("--uninstall-app-id=")
        && let Some((exe, _)) = split_command_and_args(uninstall_str)
        && !is_generic_runner_exe(&exe)
    {
        let p = PathBuf::from(&exe);
        let abs = if p.is_absolute() {
            Some(p)
        } else {
            search_exe_on_path(&exe)
        };
        if let Some(parent) = abs.as_deref().and_then(Path::parent)
            && let Some(ok) = accept_safe_dir(parent)
        {
            return ok;
        }
    }

    if !display_icon.is_empty() {
        let icon = expand_env_vars(&sanitize_icon_path(display_icon));
        if !icon.is_empty() {
            let p = Path::new(&icon);
            if p.is_absolute()
                && !is_generic_runner_exe(&icon)
                && let Some(parent) = p.parent()
                && let Some(ok) = accept_safe_dir(parent)
            {
                return ok;
            }
        }
    }

    if display_name.chars().count() >= 3 {
        let mut bases = Vec::new();
        for env_name in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(val) = std::env::var(env_name)
                && !val.is_empty()
            {
                let base = if env_name == "LOCALAPPDATA" {
                    PathBuf::from(val).join("Programs")
                } else {
                    PathBuf::from(val)
                };
                bases.push(base);
            }
        }
        for base in bases {
            if let Some(ok) = accept_safe_dir(&base.join(display_name)) {
                return ok;
            }
            if publisher.chars().count() >= 3
                && let Some(ok) = accept_safe_dir(&base.join(publisher).join(display_name))
            {
                return ok;
            }
        }
    }

    String::new()
}

fn calculate_dir_size_bounded(root: &Path, max_depth: u32) -> u64 {
    if is_symlink_or_reparse_point(root) {
        return 0;
    }
    let mut total: u64 = 0;
    let mut stack: Vec<(PathBuf, u32)> = vec![(root.to_path_buf(), 0)];
    let mut entries = Vec::with_capacity(128);
    while let Some((dir, depth)) = stack.pop() {
        if !enumerate_directory(&dir, false, 0, &mut entries, None) {
            continue;
        }
        for entry in entries.drain(..) {
            if entry.is_reparse_or_symlink {
                continue;
            }
            if entry.is_regular_file {
                total = total.saturating_add(entry.size_bytes);
            } else if entry.is_directory && depth < max_depth {
                stack.push((entry.full_path, depth + 1));
            }
        }
    }
    total
}

fn detect_installer_type(
    is_msi: bool,
    uninstall_str: &str,
    quiet_str: &str,
    subkey_name: &str,
) -> u32 {
    let uninst_l = uninstall_str.to_ascii_lowercase();
    let quiet_l = quiet_str.to_ascii_lowercase();
    let sub_l = subkey_name.to_ascii_lowercase();

    if is_msi || uninst_l.contains("msiexec") {
        JC_INSTALLER_MSI
    } else if uninst_l.contains("unins0") || quiet_l.contains("/verysilent") {
        JC_INSTALLER_INNO
    } else if uninst_l.contains("uninst.exe") || quiet_l.contains("/s") || sub_l.contains("nsis") {
        JC_INSTALLER_NSIS
    } else {
        JC_INSTALLER_WIN32
    }
}

fn is_guid_subkey(name: &str) -> bool {
    name.len() >= 38 && name.starts_with('{') && name.ends_with('}')
}

fn extract_guid_from_string(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' && i + 38 <= bytes.len() {
            let cand = &s[i..i + 38];
            let cb = cand.as_bytes();
            if cb[37] == b'}'
                && cb[9] == b'-'
                && cb[14] == b'-'
                && cb[19] == b'-'
                && cb[24] == b'-'
                && cb[1..37]
                    .iter()
                    .enumerate()
                    .all(|(idx, &b)| matches!(idx, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
            {
                return cand.to_string();
            }
        }
        i += 1;
    }
    String::new()
}

fn unsquish_msi_guid(sq: &str) -> Option<String> {
    let b = sq.as_bytes();
    if b.len() != 32 || !b.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut out = String::with_capacity(38);
    out.push('{');
    for i in (0..8).rev() {
        out.push(b[i] as char);
    }
    out.push('-');
    for i in (8..12).rev() {
        out.push(b[i] as char);
    }
    out.push('-');
    for i in (12..16).rev() {
        out.push(b[i] as char);
    }
    out.push('-');
    for pair in (16..20).step_by(2) {
        out.push(b[pair + 1] as char);
        out.push(b[pair] as char);
    }
    out.push('-');
    for pair in (20..32).step_by(2) {
        out.push(b[pair + 1] as char);
        out.push(b[pair] as char);
    }
    out.push('}');
    Some(out)
}

fn resolve_icon_source(
    display_icon: &str,
    install_location: &str,
    uninstall_string: &str,
    display_name: &str,
    subkey_name: &str,
    is_windows_installer: bool,
) -> String {
    if !display_icon.is_empty()
        && let Some((path, idx)) = parse_icon_spec(display_icon)
        && file_exists_non_dir(&path)
    {
        return if idx != 0 {
            format!("{path},{idx}")
        } else {
            path
        };
    }

    if is_windows_installer
        && is_guid_subkey(subkey_name)
        && let Some(win_dir) = get_windows_dir_path()
    {
        let msi_dir = win_dir.join("Installer").join(subkey_name);
        if msi_dir.is_dir() {
            let mut fallback_exe: Option<String> = None;
            let mut msi_entries = Vec::with_capacity(16);
            if enumerate_directory(&msi_dir, false, 0, &mut msi_entries, None) {
                for ent in msi_entries.drain(..) {
                    if !ent.is_regular_file {
                        continue;
                    }
                    let ext = ent
                        .full_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("");
                    if ext.eq_ignore_ascii_case("ico") {
                        return ent.full_path.to_string_lossy().into_owned();
                    }
                    if ext.eq_ignore_ascii_case("exe") && fallback_exe.is_none() {
                        fallback_exe = Some(ent.full_path.to_string_lossy().into_owned());
                    }
                }
            }
            if let Some(exe) = fallback_exe {
                return exe;
            }
        }
    }

    if !install_location.is_empty() {
        let idir = Path::new(install_location);
        if idir.is_dir() {
            let lower_name = display_name.to_lowercase();
            let mut best_exe: Option<String> = None;
            let mut best_size: u64 = 0;
            let mut dir_entries = Vec::with_capacity(64);
            if enumerate_directory(idir, false, 0, &mut dir_entries, None) {
                for ent in dir_entries.drain(..) {
                    if !ent.is_regular_file {
                        continue;
                    }
                    let fname = ent.name.to_lowercase();
                    let ext = ent
                        .full_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("");
                    if ext.eq_ignore_ascii_case("ico") && !fname.contains("uninst") {
                        return ent.full_path.to_string_lossy().into_owned();
                    }
                    if !ext.eq_ignore_ascii_case("exe")
                        || fname.contains("uninst")
                        || fname.contains("unins0")
                        || fname.contains("setup")
                    {
                        continue;
                    }
                    let stem = ent
                        .full_path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if lower_name.chars().count() >= 4
                        && stem.chars().count() >= 3
                        && lower_name.contains(&stem)
                    {
                        return ent.full_path.to_string_lossy().into_owned();
                    }
                    if ent.size_bytes >= best_size {
                        best_size = ent.size_bytes;
                        best_exe = Some(ent.full_path.to_string_lossy().into_owned());
                    }
                }
            }
            if let Some(exe) = best_exe {
                return exe;
            }
        }
    }

    if !uninstall_string.is_empty()
        && let Some((exe, _)) = split_command_and_args(uninstall_string)
        && !is_generic_runner_exe(&exe)
        && file_exists_non_dir(&exe)
    {
        return exe;
    }

    String::new()
}

pub(super) fn read_reg_string(hkey: HKEY, value_name: &str) -> String {
    with_wide_z(value_name, |val_w| {
        let mut val_type = REG_VALUE_TYPE(0);
        let mut stack_buf = [0u16; 512];
        let mut byte_len = std::mem::size_of_val(&stack_buf) as u32;
        // SAFETY: Single-call stack query handles nearly all registry strings with 0 heap allocs.
        let st = unsafe {
            RegQueryValueExW(
                hkey,
                val_w,
                None,
                Some(&mut val_type),
                Some(stack_buf.as_mut_ptr().cast::<u8>()),
                Some(&mut byte_len),
            )
        };
        let raw = if st.is_ok() {
            if (val_type != REG_SZ && val_type != REG_EXPAND_SZ) || byte_len == 0 {
                return String::new();
            }
            let valid_u16 = (byte_len as usize / 2).min(stack_buf.len());
            wide_slice_to_string(&stack_buf[..valid_u16])
        } else if st == ERROR_MORE_DATA && byte_len > 0 {
            if val_type != REG_SZ && val_type != REG_EXPAND_SZ {
                return String::new();
            }
            let wchar_len = (byte_len as usize).div_ceil(2) + 2;
            let mut buf = vec![0u16; wchar_len];
            let mut read_bytes = byte_len;
            // SAFETY: Reads oversized UTF-16 string bytes into heap `buf`.
            let st2 = unsafe {
                RegQueryValueExW(
                    hkey,
                    val_w,
                    None,
                    Some(&mut val_type),
                    Some(buf.as_mut_ptr().cast::<u8>()),
                    Some(&mut read_bytes),
                )
            };
            if st2.is_err() {
                return String::new();
            }
            wide_slice_to_string(&buf)
        } else {
            return String::new();
        };

        if val_type == REG_EXPAND_SZ && !raw.is_empty() {
            expand_env_vars(&raw)
        } else {
            raw.trim().to_string()
        }
    })
}

fn read_reg_dword(hkey: HKEY, value_name: &str) -> Option<u32> {
    let mut val_type = REG_VALUE_TYPE(0);
    let mut value: u32 = 0;
    let mut byte_len = size_of::<u32>() as u32;
    // SAFETY: Queries a 4-byte REG_DWORD into `value`.
    let st = with_wide_z(value_name, |val_w| unsafe {
        RegQueryValueExW(
            hkey,
            val_w,
            None,
            Some(&mut val_type),
            Some((&mut value as *mut u32).cast::<u8>()),
            Some(&mut byte_len),
        )
    });
    if st.is_ok() && val_type == REG_DWORD {
        Some(value)
    } else {
        None
    }
}

pub(super) fn get_current_user_sid() -> Option<String> {
    static CACHED_SID: OnceLock<Option<String>> = OnceLock::new();
    CACHED_SID
        .get_or_init(|| {
            let mut token = HANDLE::default();
            // SAFETY: Opens current process access token with TOKEN_QUERY.
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.ok()?;
            let _token_guard = HandleGuard::new(token)?;

            let mut needed: u32 = 0;
            // SAFETY: First probe call returns required buffer size in `needed`.
            let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
            if needed == 0 {
                return None;
            }

            let mut buf = vec![0u8; needed as usize];
            // SAFETY: Reads `TOKEN_USER` structure into buffer.
            unsafe {
                GetTokenInformation(
                    token,
                    TokenUser,
                    Some(buf.as_mut_ptr().cast()),
                    needed,
                    &mut needed,
                )
            }
            .ok()?;

            if buf.len() < size_of::<TOKEN_USER>() {
                return None;
            }
            // SAFETY: Buffer contains valid `TOKEN_USER` written by `GetTokenInformation`.
            let token_user = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<TOKEN_USER>()) };
            let mut sid_pwstr = PWSTR::null();
            // SAFETY: Converts valid PSID to allocated wide SID string freed via LocalFree.
            unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr) }.ok()?;
            // SAFETY: `sid_pwstr` is valid NUL-terminated UTF-16 from Advapi32.
            let sid_str = unsafe { sid_pwstr.to_string() }.ok();
            if !sid_pwstr.0.is_null() {
                // SAFETY: Paired LocalFree for ConvertSidToStringSidW output.
                let _ = unsafe { LocalFree(Some(HLOCAL(sid_pwstr.0.cast()))) };
            }
            sid_str
        })
        .clone()
}

fn finalize_record(
    rec: &mut AppRecord,
    raw_install_location: &str,
    size_kb: Option<u64>,
    icon_subkey_hint: &str,
    calculate_missing_sizes: bool,
) {
    if rec.is_windows_installer && rec.uninstall_string.is_empty() && !rec.product_code.is_empty() {
        rec.uninstall_string = format!("msiexec.exe /X{}", rec.product_code);
    }
    rec.can_uninstall = !rec.uninstall_string.is_empty() || !rec.quiet_uninstall_string.is_empty();
    rec.install_location = find_safe_install_location(
        raw_install_location,
        &rec.uninstall_string,
        &rec.display_icon,
        &rec.display_name,
        &rec.publisher,
    );
    if let Some(kb) = size_kb.filter(|&k| k > 0) {
        rec.estimated_size_bytes = kb.saturating_mul(1024);
    } else if calculate_missing_sizes && !rec.install_location.is_empty() {
        rec.estimated_size_bytes =
            calculate_dir_size_bounded(Path::new(&rec.install_location), MAX_INSTALL_DEPTH);
    }
    if rec.installer_type == JC_INSTALLER_UNKNOWN {
        rec.installer_type = detect_installer_type(
            rec.is_windows_installer,
            &rec.uninstall_string,
            &rec.quiet_uninstall_string,
            &rec.subkey_name,
        );
    }
    rec.resolved_icon_source = resolve_icon_source(
        &rec.display_icon,
        &rec.install_location,
        &rec.uninstall_string,
        &rec.display_name,
        icon_subkey_hint,
        rec.is_windows_installer,
    );
}

pub(super) fn enumerate_registry_subkeys(parent: HKEY) -> Vec<String> {
    let mut subkey_count: u32 = 0;
    let mut max_subkey_len: u32 = 0;
    // SAFETY: Queries number of child keys and longest child name length.
    let st = unsafe {
        RegQueryInfoKeyW(
            parent,
            None,
            None,
            None,
            Some(&mut subkey_count),
            Some(&mut max_subkey_len),
            None,
            None,
            None,
            None,
            None,
            None,
        )
    };
    if st.is_err() {
        return Vec::new();
    }
    let mut names = Vec::with_capacity(subkey_count as usize);
    let mut name_buf = vec![0u16; max_subkey_len as usize + 4];
    for idx in 0..subkey_count {
        let mut name_len = max_subkey_len + 2;
        // SAFETY: Enumerates child subkey `idx` into `name_buf`.
        let st_enum = unsafe {
            RegEnumKeyExW(
                parent,
                idx,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None::<*mut FILETIME>,
            )
        };
        if st_enum.is_ok() {
            names.push(wide_slice_to_string(&name_buf[..name_len as usize]));
        }
    }
    names
}

struct HiveSpec<'a> {
    root_key: HKEY,
    base_subkey: &'a str,
    wow64_flag: u32,
    hive_enum: u32,
    hive_prefix: &'a str,
}

fn enumerate_registry_hive(
    spec: &HiveSpec<'_>,
    include_system_components: bool,
    calculate_missing_sizes: bool,
    out_records: &mut Vec<AppRecord>,
) {
    let Some(parent) = RegKeyGuard::open(spec.root_key, spec.base_subkey, spec.wow64_flag) else {
        return;
    };

    for subkey in enumerate_registry_subkeys(parent.raw()) {
        let Some(app_key) = RegKeyGuard::open(parent.raw(), &subkey, spec.wow64_flag) else {
            continue;
        };
        let display_name = read_reg_string(app_key.raw(), "DisplayName");
        if display_name.is_empty() {
            continue;
        }

        let is_system_component = read_reg_dword(app_key.raw(), "SystemComponent") == Some(1);
        let parent_key = read_reg_string(app_key.raw(), "ParentKeyName");
        let release_type = read_reg_string(app_key.raw(), "ReleaseType").to_ascii_lowercase();
        let is_update = !parent_key.is_empty()
            || matches!(
                release_type.as_str(),
                "update" | "hotfix" | "security update"
            );

        if !include_system_components && (is_system_component || is_update) {
            continue;
        }

        let is_windows_installer = read_reg_dword(app_key.raw(), "WindowsInstaller") == Some(1);
        let uninstall_string = read_reg_string(app_key.raw(), "UninstallString");
        let quiet_uninstall_string = read_reg_string(app_key.raw(), "QuietUninstallString");
        let product_code = if is_guid_subkey(&subkey) {
            subkey.clone()
        } else {
            extract_guid_from_string(&uninstall_string)
        };

        let mut rec = AppRecord {
            subkey_name: subkey.clone(),
            app_id: format!(r"{}\{subkey}", spec.hive_prefix),
            display_name,
            publisher: read_reg_string(app_key.raw(), "Publisher"),
            display_version: read_reg_string(app_key.raw(), "DisplayVersion"),
            install_date: read_reg_string(app_key.raw(), "InstallDate"),
            uninstall_string,
            quiet_uninstall_string,
            display_icon: read_reg_string(app_key.raw(), "DisplayIcon"),
            registry_key_path: format!(r"{}\{subkey}", spec.base_subkey),
            product_code,
            hive: spec.hive_enum,
            is_windows_installer,
            is_system_component,
            is_update,
            ..Default::default()
        };
        let raw_loc = read_reg_string(app_key.raw(), "InstallLocation");
        let size_kb = read_reg_dword(app_key.raw(), "EstimatedSize").map(u64::from);
        finalize_record(
            &mut rec,
            &raw_loc,
            size_kb,
            &subkey,
            calculate_missing_sizes,
        );
        out_records.push(rec);
    }
}

fn enumerate_msi_userdata(
    include_system_components: bool,
    calculate_missing_sizes: bool,
    out_records: &mut Vec<AppRecord>,
) {
    let mut sids = Vec::new();
    if let Some(cur) = get_current_user_sid() {
        sids.push(cur);
    }
    if !sids.iter().any(|s| s == "S-1-5-18") {
        sids.push("S-1-5-18".to_string());
    }

    for sid in sids {
        let prod_root =
            format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\{sid}\Products");
        let Some(h_prods) = RegKeyGuard::open(HKEY_LOCAL_MACHINE, &prod_root, KEY_WOW64_64KEY.0)
        else {
            continue;
        };

        for sq in enumerate_registry_subkeys(h_prods.raw()) {
            let props_sub = format!(r"{sq}\InstallProperties");
            let Some(h_props) = RegKeyGuard::open(h_prods.raw(), &props_sub, KEY_WOW64_64KEY.0)
            else {
                continue;
            };
            let display_name = read_reg_string(h_props.raw(), "DisplayName");
            if display_name.is_empty() {
                continue;
            }
            let is_sys = read_reg_dword(h_props.raw(), "SystemComponent") == Some(1);
            if !include_system_components && is_sys {
                continue;
            }

            let guid = unsquish_msi_guid(&sq).unwrap_or_default();
            let icon_hint = if guid.is_empty() {
                sq.clone()
            } else {
                guid.clone()
            };
            let mut rec = AppRecord {
                subkey_name: sq.clone(),
                product_code: guid,
                app_id: format!(r"MSI\{sid}\{sq}"),
                registry_key_path: format!(r"{prod_root}\{sq}"),
                hive: JC_HIVE_MSI_USERDATA,
                display_name,
                publisher: read_reg_string(h_props.raw(), "Publisher"),
                display_version: read_reg_string(h_props.raw(), "DisplayVersion"),
                install_date: read_reg_string(h_props.raw(), "InstallDate"),
                display_icon: read_reg_string(h_props.raw(), "DisplayIcon"),
                uninstall_string: read_reg_string(h_props.raw(), "UninstallString"),
                is_windows_installer: true,
                is_system_component: is_sys,
                installer_type: JC_INSTALLER_MSI,
                ..Default::default()
            };
            let raw_loc = read_reg_string(h_props.raw(), "InstallLocation");
            let size_kb = read_reg_dword(h_props.raw(), "EstimatedSize").map(u64::from);
            finalize_record(
                &mut rec,
                &raw_loc,
                size_kb,
                &icon_hint,
                calculate_missing_sizes,
            );
            out_records.push(rec);
        }
    }
}

fn enumerate_test_fixtures(
    fixture_dir: &Path,
    include_system_components: bool,
    calculate_missing_sizes: bool,
    out_records: &mut Vec<AppRecord>,
) {
    let Ok(entries) = fs::read_dir(fixture_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "app" && ext != "ini" {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };

        let mut rec = AppRecord {
            subkey_name: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string(),
            hive: JC_HIVE_HKLM_64,
            ..Default::default()
        };
        let mut raw_install_loc = String::new();
        let mut size_kb: Option<u64> = None;

        for raw_line in content.lines() {
            let line = raw_line
                .trim_start_matches('\u{feff}')
                .trim_end_matches('\r');
            let Some((k, v_raw)) = line.split_once('=') else {
                continue;
            };
            let v = v_raw.trim();
            match k {
                "AppId" => rec.app_id = v.to_string(),
                "DisplayName" => rec.display_name = v.to_string(),
                "Publisher" => rec.publisher = v.to_string(),
                "DisplayVersion" => rec.display_version = v.to_string(),
                "InstallDate" => rec.install_date = v.to_string(),
                "InstallLocation" => raw_install_loc = v.to_string(),
                "DisplayIcon" => rec.display_icon = v.to_string(),
                "UninstallString" => rec.uninstall_string = v.to_string(),
                "QuietUninstallString" => rec.quiet_uninstall_string = v.to_string(),
                "Subkey" => rec.subkey_name = v.to_string(),
                "Hive" => {
                    rec.hive = match v {
                        "HKLM32" => JC_HIVE_HKLM_32,
                        "HKCU" => JC_HIVE_HKCU,
                        _ => JC_HIVE_HKLM_64,
                    };
                }
                "SystemComponent" => rec.is_system_component = v == "1",
                "WindowsInstaller" => rec.is_windows_installer = v == "1",
                "ReleaseType" => {
                    let lv = v.to_ascii_lowercase();
                    rec.is_update = matches!(lv.as_str(), "update" | "hotfix" | "security update");
                }
                "EstimatedSizeKB" => {
                    if let Ok(kb) = v.parse::<u64>() {
                        size_kb = Some(kb);
                    }
                }
                _ => {}
            }
        }

        if rec.display_name.is_empty() {
            continue;
        }
        if !include_system_components && (rec.is_system_component || rec.is_update) {
            continue;
        }
        if rec.app_id.is_empty() {
            rec.app_id = format!(r"TEST\{}", rec.subkey_name);
        }
        rec.product_code = if is_guid_subkey(&rec.subkey_name) {
            rec.subkey_name.clone()
        } else {
            extract_guid_from_string(&rec.uninstall_string)
        };

        let icon_hint = rec.subkey_name.clone();
        finalize_record(
            &mut rec,
            &raw_install_loc,
            size_kb,
            &icon_hint,
            calculate_missing_sizes,
        );
        out_records.push(rec);
    }
}

fn merge_complementary_fields(winner: &mut AppRecord, loser: &AppRecord) {
    if winner.install_location.is_empty() && !loser.install_location.is_empty() {
        winner.install_location = loser.install_location.clone();
    }
    if winner.estimated_size_bytes == 0 && loser.estimated_size_bytes > 0 {
        winner.estimated_size_bytes = loser.estimated_size_bytes;
    }
    if winner.resolved_icon_source.is_empty() && !loser.resolved_icon_source.is_empty() {
        winner.resolved_icon_source = loser.resolved_icon_source.clone();
    }
    if winner.registry_key_path.is_empty() && !loser.registry_key_path.is_empty() {
        winner.registry_key_path = loser.registry_key_path.clone();
    }
}

fn deduplicate_and_sort(records: Vec<AppRecord>) -> Vec<AppRecord> {
    let mut best: HashMap<String, AppRecord> = HashMap::with_capacity(records.len());
    for mut rec in records {
        let key = if !rec.product_code.is_empty() {
            format!("MSI|{}", rec.product_code.to_ascii_lowercase())
        } else if rec.is_store_app && !rec.package_full_name.is_empty() {
            format!("APPX|{}", rec.package_full_name.to_lowercase())
        } else {
            format!(
                "WIN32|{}|{}|{}|{}",
                rec.display_name.to_lowercase(),
                rec.publisher.to_lowercase(),
                rec.display_version.to_lowercase(),
                rec.uninstall_string.trim().to_lowercase()
            )
        };

        match best.get_mut(&key) {
            None => {
                best.insert(key, rec);
            }
            Some(cur) => {
                if rec.quality_score() > cur.quality_score() {
                    merge_complementary_fields(&mut rec, cur);
                    *cur = rec;
                } else {
                    merge_complementary_fields(cur, &rec);
                }
            }
        }
    }

    let mut result: Vec<AppRecord> = best.into_values().collect();
    result.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
    result
}

/// Enumerate installed desktop/MSI applications from Registry or sandboxed `.app`/`.ini` fixtures.
pub fn list_installed_apps(
    include_system_components: bool,
    calculate_missing_sizes: bool,
    test_root_override: Option<&str>,
) -> Result<Vec<jc_installed_app_t>, jc_status_t> {
    let _com = ComGuard::init_apartment();
    let mut records = Vec::new();

    if let Some(override_dir) = test_root_override.filter(|s| !s.is_empty()) {
        enumerate_test_fixtures(
            Path::new(override_dir),
            include_system_components,
            calculate_missing_sizes,
            &mut records,
        );
    } else {
        const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        let hives = [
            HiveSpec {
                root_key: HKEY_LOCAL_MACHINE,
                base_subkey: UNINSTALL_KEY,
                wow64_flag: KEY_WOW64_64KEY.0,
                hive_enum: JC_HIVE_HKLM_64,
                hive_prefix: "HKLM64",
            },
            HiveSpec {
                root_key: HKEY_LOCAL_MACHINE,
                base_subkey: UNINSTALL_KEY,
                wow64_flag: KEY_WOW64_32KEY.0,
                hive_enum: JC_HIVE_HKLM_32,
                hive_prefix: "HKLM32",
            },
            HiveSpec {
                root_key: HKEY_CURRENT_USER,
                base_subkey: UNINSTALL_KEY,
                wow64_flag: KEY_WOW64_64KEY.0,
                hive_enum: JC_HIVE_HKCU,
                hive_prefix: "HKCU64",
            },
            HiveSpec {
                root_key: HKEY_CURRENT_USER,
                base_subkey: UNINSTALL_KEY,
                wow64_flag: KEY_WOW64_32KEY.0,
                hive_enum: JC_HIVE_HKCU,
                hive_prefix: "HKCU32",
            },
        ];
        for spec in &hives {
            enumerate_registry_hive(
                spec,
                include_system_components,
                calculate_missing_sizes,
                &mut records,
            );
        }
        enumerate_msi_userdata(
            include_system_components,
            calculate_missing_sizes,
            &mut records,
        );
        appx::enumerate_store_apps(include_system_components, &mut records);
    }

    let sorted = deduplicate_and_sort(records);
    let mut out_apps = Vec::with_capacity(sorted.len());
    for rec in sorted {
        // SAFETY: `jc_installed_app_t` is a C ABI zero-initialized struct of integer/char arrays.
        let mut item: jc_installed_app_t = unsafe { std::mem::zeroed() };
        copy_cstr(&mut item.app_id, &rec.app_id);
        copy_cstr(&mut item.display_name, &rec.display_name);
        copy_cstr(&mut item.publisher, &rec.publisher);
        copy_cstr(&mut item.display_version, &rec.display_version);
        copy_cstr(&mut item.install_date, &rec.install_date);
        copy_cstr(&mut item.install_location, &rec.install_location);
        copy_cstr(&mut item.uninstall_string, &rec.uninstall_string);
        copy_cstr(
            &mut item.quiet_uninstall_string,
            &rec.quiet_uninstall_string,
        );
        copy_cstr(&mut item.icon_source, &rec.resolved_icon_source);
        copy_cstr(&mut item.registry_key_path, &rec.registry_key_path);
        copy_cstr(&mut item.product_code, &rec.product_code);
        copy_cstr(&mut item.package_full_name, &rec.package_full_name);
        item.estimated_size_bytes = rec.estimated_size_bytes;
        item.installer_type = rec.installer_type;
        item.hive = rec.hive;
        item.is_windows_installer = u32::from(rec.is_windows_installer);
        item.has_quiet_uninstall = u32::from(!rec.quiet_uninstall_string.is_empty());
        item.can_uninstall = u32::from(rec.can_uninstall);
        item.is_store_app = u32::from(rec.is_store_app);
        out_apps.push(item);
    }
    Ok(out_apps)
}

fn render_hicon_to_rgba32(hicon: HICON, out_rgba: &mut [u8]) -> bool {
    if hicon.is_invalid() || hicon.0.is_null() || out_rgba.len() < JC_APP_ICON_BYTES {
        return false;
    }

    let w = JC_APP_ICON_SIZE as i32;
    let h = JC_APP_ICON_SIZE as i32;
    let px_count = (w * h) as usize;
    let byte_count = px_count * 4;

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // Top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: Default::default(),
    };

    let Some(screen) = ScreenDcGuard::acquire() else {
        return false;
    };
    let Some(dc) = CompatDcGuard::create(screen.0) else {
        return false;
    };

    let mut bits_ptr: *mut std::ffi::c_void = null_mut();
    // SAFETY: Creates one reusable top-down 32bpp DIBSection for sequential black & white draws.
    let bmp =
        unsafe { CreateDIBSection(Some(screen.0), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
            .ok()
            .map(BitmapGuard);

    let Some(_bmp_guard) = &bmp else {
        return false;
    };
    if bits_ptr.is_null() {
        return false;
    }

    // SAFETY: Select DIB into compatible memory DC; restored before BitmapGuard drops.
    let old_bmp = unsafe { SelectObject(dc.0, HGDIOBJ(_bmp_guard.0.0)) };

    // Pass 1: Draw icon over solid black and copy pixels into stack buffer.
    let mut black_bits = [0u8; JC_APP_ICON_BYTES];
    // SAFETY: Zeroes `byte_count` pixels cleanly.
    unsafe { std::ptr::write_bytes(bits_ptr.cast::<u8>(), 0, byte_count) };
    let drawn_black = unsafe { DrawIconEx(dc.0, 0, 0, hicon, w, h, 0, None, DI_NORMAL) }.is_ok();
    let mut any_opaque = false;

    if drawn_black {
        // SAFETY: Flushes GDI draw before reading DIB memory.
        let _ = unsafe { GdiFlush() };
        // SAFETY: `bits_ptr` spans `JC_APP_ICON_BYTES` initialized bytes.
        let pb = unsafe { std::slice::from_raw_parts(bits_ptr.cast::<u8>(), JC_APP_ICON_BYTES) };
        black_bits.copy_from_slice(pb);

        // Pass 2: Paint solid white into the same DIB and draw the icon again.
        // SAFETY: `bits_ptr` is 4-byte aligned with `px_count` DWORDs.
        let white_u32 = unsafe { std::slice::from_raw_parts_mut(bits_ptr.cast::<u32>(), px_count) };
        white_u32.fill(0x00FF_FFFF);

        if unsafe { DrawIconEx(dc.0, 0, 0, hicon, w, h, 0, None, DI_NORMAL) }.is_ok() {
            let _ = unsafe { GdiFlush() };
            // SAFETY: `bits_ptr` holds white-composited BGRA pixels.
            let pw =
                unsafe { std::slice::from_raw_parts(bits_ptr.cast::<u8>(), JC_APP_ICON_BYTES) };

            for i in 0..px_count {
                let idx = i * 4;
                let (bb, gb, rb) = (
                    i32::from(black_bits[idx]),
                    i32::from(black_bits[idx + 1]),
                    i32::from(black_bits[idx + 2]),
                );
                let (bw, gw, rw) = (
                    i32::from(pw[idx]),
                    i32::from(pw[idx + 1]),
                    i32::from(pw[idx + 2]),
                );

                let diff = ((rw - rb) + (gw - gb) + (bw - bb)) / 3;
                let alpha = (255 - diff).clamp(0, 255);
                let (mut r_out, mut g_out, mut b_out) = (0u8, 0u8, 0u8);
                if alpha > 0 {
                    any_opaque = true;
                    r_out = ((rb * 255 + alpha / 2) / alpha).clamp(0, 255) as u8;
                    g_out = ((gb * 255 + alpha / 2) / alpha).clamp(0, 255) as u8;
                    b_out = ((bb * 255 + alpha / 2) / alpha).clamp(0, 255) as u8;
                }
                out_rgba[idx] = r_out;
                out_rgba[idx + 1] = g_out;
                out_rgba[idx + 2] = b_out;
                out_rgba[idx + 3] = alpha as u8;
            }
        }
    }

    // SAFETY: Restores default bitmap before memory DC and DIB drop.
    unsafe {
        let _ = SelectObject(dc.0, old_bmp);
    }
    any_opaque
}

/// Extract a 32x32 RGBA8888 icon from `.exe,.dll,.ico[,idx]` specifications.
pub fn extract_app_icon(icon_source: &str, out_icon: &mut jc_app_icon_t) -> jc_status_t {
    out_icon.width = JC_APP_ICON_SIZE as u32;
    out_icon.height = JC_APP_ICON_SIZE as u32;
    out_icon.has_icon = 0;
    out_icon.rgba_pixels.fill(0);

    let Some((file_path, icon_index)) = parse_icon_spec(icon_source) else {
        return JC_OK;
    };
    if !file_exists_non_dir(&file_path) {
        return JC_OK;
    }

    let _com = ComGuard::init_apartment();
    let wide = to_wide_z(&file_path);
    let mut extracted: Option<IconGuard> = None;

    // 1. Exact-size 32x32 lookup (supports negative resource IDs cleanly within MAX_PATH).
    if wide.len() <= MAX_PATH as usize {
        let mut path_fixed = [0u16; MAX_PATH as usize];
        path_fixed[..wide.len()].copy_from_slice(&wide);
        let mut icons = [HICON::default(); 1];
        let mut icon_id: u32 = 0;
        // SAFETY: `path_fixed` is NUL-terminated `[u16; 260]` and `icons` receives up to 1 HICON.
        let count = unsafe {
            PrivateExtractIconsW(
                &path_fixed,
                icon_index,
                JC_APP_ICON_SIZE as i32,
                JC_APP_ICON_SIZE as i32,
                Some(&mut icons),
                Some(&mut icon_id),
                0,
            )
        };
        if count != 0 && count != u32::MAX && !icons[0].is_invalid() && !icons[0].0.is_null() {
            extracted = Some(IconGuard(icons[0]));
        }
    }

    // 2. Fallback to ExtractIconExW (handles long paths too).
    if extracted.is_none() {
        let mut hicon = HICON::default();
        // SAFETY: Extracts 1 large icon at `icon_index` from `wide`.
        let count =
            unsafe { ExtractIconExW(PCWSTR(wide.as_ptr()), icon_index, Some(&mut hicon), None, 1) };
        if count > 0 && !hicon.is_invalid() && !hicon.0.is_null() {
            extracted = Some(IconGuard(hicon));
        }
    }

    // 3. Fallback to SHGetFileInfoW (`.ico` or default executable association icon).
    if extracted.is_none() {
        let mut sfi = SHFILEINFOW::default();
        // SAFETY: Queries large shell icon for `wide`.
        let ok = unsafe {
            SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        if ok != 0 && !sfi.hIcon.is_invalid() && !sfi.hIcon.0.is_null() {
            extracted = Some(IconGuard(sfi.hIcon));
        }
    }

    if let Some(guard) = extracted
        && render_hicon_to_rgba32(guard.raw(), &mut out_icon.rgba_pixels)
    {
        out_icon.has_icon = 1;
    }
    JC_OK
}

/// Calculate bounded install-directory size after safety verification.
pub fn estimate_app_size(install_location: &str) -> Result<u64, jc_status_t> {
    let expanded = expand_env_vars(&strip_quotes(install_location));
    if expanded.is_empty() {
        return Err(JC_ERROR_INVALID_ARGUMENT);
    }
    let dir = Path::new(&expanded);
    if !dir.exists() || !dir.is_dir() {
        return Ok(0);
    }
    if !is_safe_app_directory(dir) {
        return Err(JC_ERROR_INVALID_ARGUMENT);
    }
    Ok(calculate_dir_size_bounded(dir, MAX_INSTALL_DEPTH))
}

fn query_job_active_pids(job_opt: Option<&HandleGuard>) -> Vec<u32> {
    let Some(jg) = job_opt else {
        return Vec::new();
    };
    let mut buf = [0usize; 66];
    let mut ret_len: u32 = 0;
    // SAFETY: `buf` is usize-aligned with room for header + up to 64 PIDs.
    let ok = unsafe {
        QueryInformationJobObject(
            Some(jg.raw()),
            JobObjectBasicProcessIdList,
            buf.as_mut_ptr().cast(),
            (buf.len() * size_of::<usize>()) as u32,
            Some(&mut ret_len),
        )
    };
    if ok.is_err() {
        return Vec::new();
    }
    // SAFETY: `buf` was initialized by `QueryInformationJobObject(JobObjectBasicProcessIdList)`.
    let list_hdr = unsafe { &*(buf.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>()) };
    let cnt = (list_hdr.NumberOfProcessIdsInList as usize).min(64);
    let first_pid_ptr = std::ptr::addr_of!(list_hdr.ProcessIdList).cast::<usize>();
    // SAFETY: `cnt <= 64` fits within `[0usize; 66]` after the 2-u32 header word.
    let pids = unsafe { std::slice::from_raw_parts(first_pid_ptr, cnt) };
    pids.iter()
        .filter_map(|&p| (p != 0).then_some(p as u32))
        .collect()
}

fn find_child_pids(tracked_parents: &[u32], exe_dir_lower: &str) -> Vec<u32> {
    let mut children = Vec::new();
    // SAFETY: Takes snapshot of running process table.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok();
    let Some(snap_handle) = snap.and_then(HandleGuard::new) else {
        return children;
    };

    let mut pe = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: Iterates snapshot processes via `Process32FirstW`/`Process32NextW`.
    if unsafe { Process32FirstW(snap_handle.raw(), &mut pe) }.is_ok() {
        loop {
            let pid = pe.th32ProcessID;
            if pid != 0 && !tracked_parents.contains(&pid) {
                if tracked_parents.contains(&pe.th32ParentProcessID) {
                    children.push(pid);
                } else if !exe_dir_lower.is_empty()
                    && let Some(h) =
                        // SAFETY: Queries limited image name metadata for child process matching.
                        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
                                .ok()
                                .and_then(HandleGuard::new)
                {
                    let mut path_buf = [0u16; MAX_PATH as usize];
                    let mut sz = MAX_PATH;
                    // SAFETY: Writes full image path into `path_buf`.
                    if unsafe {
                        QueryFullProcessImageNameW(
                            h.raw(),
                            Default::default(),
                            PWSTR(path_buf.as_mut_ptr()),
                            &mut sz,
                        )
                    }
                    .is_ok()
                    {
                        let img = wide_slice_to_string(&path_buf[..sz as usize]).to_lowercase();
                        if img.starts_with(exe_dir_lower) && img.contains("uninst") {
                            children.push(pid);
                        }
                    }
                }
            }
            // SAFETY: Advances snapshot enumeration.
            if unsafe { Process32NextW(snap_handle.raw(), &mut pe) }.is_err() {
                break;
            }
        }
    }
    children
}

fn wait_handle_with_cancel(
    proc_handle: HANDLE,
    is_cancelled: &dyn Fn() -> bool,
    deadline: Instant,
) -> Result<(), bool> {
    loop {
        if is_cancelled() {
            return Err(true);
        }
        if Instant::now() >= deadline {
            return Err(false);
        }
        // SAFETY: Waits up to 100ms on owned process handle.
        let wr = unsafe { WaitForSingleObject(proc_handle, WAIT_POLL_MS) };
        if wr == WAIT_OBJECT_0 {
            return Ok(());
        }
        if wr != WAIT_TIMEOUT {
            return Err(false);
        }
    }
}

/// Launch a non-Store uninstaller directly via `CreateProcessW` (with `runas` fallback if UAC is required,
/// or Shell `open` for validated non-symlink `.bat`/`.cmd` scripts) and wait for the process tree up to
/// `timeout_ms` or cancellation.
pub fn run_app_uninstaller(
    uninstall_command: Option<&str>,
    package_full_name: Option<&str>,
    wait_for_children: bool,
    timeout_ms: u32,
    is_cancelled: &dyn Fn() -> bool,
    out_result: &mut jc_uninstall_result_t,
) -> jc_status_t {
    let t0 = Instant::now();
    out_result.launched = 0;
    out_result.exited = 0;
    out_result.exit_code = -1;
    out_result.timed_out = 0;
    out_result.was_cancelled = 0;
    out_result.child_processes_waited = 0;
    out_result.duration_ms = 0;
    out_result.message.fill(0);

    if let Some(pkg) = package_full_name.filter(|s| !s.is_empty()) {
        return appx::remove_store_app_package(pkg, timeout_ms, is_cancelled, out_result);
    }

    let raw_cmd = uninstall_command.unwrap_or("");
    let Some((exe_path, args)) = split_command_and_args(raw_cmd) else {
        copy_cstr(
            &mut out_result.message,
            "Invalid or empty uninstall command.",
        );
        return JC_ERROR_INVALID_ARGUMENT;
    };

    let is_batch_script = {
        let low = exe_path.to_ascii_lowercase();
        (low.ends_with(".bat") || low.ends_with(".cmd"))
            && file_exists_non_dir(&exe_path)
            && !is_symlink_or_reparse_point(Path::new(&exe_path))
    };

    let work_dir_str = if !is_generic_runner_exe(&exe_path) {
        Path::new(&exe_path)
            .parent()
            .filter(|p| p.is_dir())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let work_dir_w = (!work_dir_str.is_empty()).then(|| to_wide_z(&work_dir_str));
    let work_dir_ptr = work_dir_w
        .as_ref()
        .map_or(PCWSTR(null()), |w| PCWSTR(w.as_ptr()));

    let full_cmdline = if args.is_empty() {
        format!("\"{exe_path}\"")
    } else {
        format!("\"{exe_path}\" {args}")
    };

    let exe_w = to_wide_z(&exe_path);
    let args_w = to_wide_z(&args);
    let mut cmd_w = to_wide_z(&full_cmdline);

    // SAFETY: Creates an unnamed JobObject to associate spawned child processes.
    let job_guard = unsafe { CreateJobObjectW(None, None) }
        .ok()
        .and_then(HandleGuard::new);

    let launch_via_shell = |verb: &str| -> Result<(Option<HandleGuard>, u32), jc_status_t> {
        let verb_w = to_wide_z(verb);
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: HWND::default(),
            lpVerb: PCWSTR(verb_w.as_ptr()),
            lpFile: PCWSTR(exe_w.as_ptr()),
            lpParameters: if args.is_empty() {
                PCWSTR(null())
            } else {
                PCWSTR(args_w.as_ptr())
            },
            lpDirectory: work_dir_ptr,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: Invokes Windows Shell for verified binary (`runas`) or batch script (`open`).
        if let Err(se_err) = unsafe { ShellExecuteExW(&mut sei) } {
            let se_code = se_err.code().0 as u32 & 0xFFFF;
            if se_code == ERROR_CANCELLED.0 {
                return Err(JC_ERROR_CANCELLED);
            }
            return Err(JC_ERROR_PERMISSION_DENIED);
        }
        let guard = HandleGuard::new(sei.hProcess);
        let pid = guard
            .as_ref()
            // SAFETY: Retrieves PID for owned process handle returned by ShellExecuteExW.
            .map_or(0, |pg| unsafe { GetProcessId(pg.raw()) });
        Ok((guard, pid))
    };

    let (mut proc_guard, root_pid) = if is_batch_script {
        match launch_via_shell("open") {
            Ok(pair) => pair,
            Err(JC_ERROR_CANCELLED) => {
                out_result.was_cancelled = 1;
                out_result.duration_ms = t0.elapsed().as_millis() as u64;
                copy_cstr(
                    &mut out_result.message,
                    "Script elevation prompt was cancelled by the user.",
                );
                return JC_ERROR_CANCELLED;
            }
            Err(st) => {
                out_result.duration_ms = t0.elapsed().as_millis() as u64;
                copy_cstr(
                    &mut out_result.message,
                    "Failed to launch uninstaller script.",
                );
                return st;
            }
        }
    } else {
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();

        // SAFETY: Direct `CreateProcessW` invocation without cmd.exe shell parsing.
        let created = unsafe {
            CreateProcessW(
                PCWSTR(exe_w.as_ptr()),
                Some(PWSTR(cmd_w.as_mut_ptr())),
                None,
                None,
                false,
                Default::default(),
                None,
                work_dir_ptr,
                &si,
                &mut pi,
            )
        };

        match created {
            Ok(()) => {
                if !pi.hThread.is_invalid() && !pi.hThread.0.is_null() {
                    // SAFETY: Close unused initial thread handle immediately.
                    let _ = unsafe { CloseHandle(pi.hThread) };
                }
                let pid = pi.dwProcessId;
                let guard = HandleGuard::new(pi.hProcess);
                if let (Some(pg), Some(jg)) = (&guard, &job_guard) {
                    // SAFETY: Assign root process to JobObject so Inno/NSIS temp stubs remain tracked.
                    let _ = unsafe { AssignProcessToJobObject(jg.raw(), pg.raw()) };
                }
                (guard, pid)
            }
            Err(err) => {
                let win_err = err.code().0 as u32 & 0xFFFF;
                if win_err == ERROR_ELEVATION_REQUIRED.0 {
                    match launch_via_shell("runas") {
                        Ok(pair) => pair,
                        Err(JC_ERROR_CANCELLED) => {
                            out_result.was_cancelled = 1;
                            out_result.duration_ms = t0.elapsed().as_millis() as u64;
                            copy_cstr(
                                &mut out_result.message,
                                "UAC elevation prompt was cancelled by the user.",
                            );
                            return JC_ERROR_CANCELLED;
                        }
                        Err(_) => {
                            out_result.duration_ms = t0.elapsed().as_millis() as u64;
                            copy_cstr(
                                &mut out_result.message,
                                "Failed to launch elevated uninstaller.",
                            );
                            return JC_ERROR_PERMISSION_DENIED;
                        }
                    }
                } else {
                    out_result.duration_ms = t0.elapsed().as_millis() as u64;
                    copy_cstr(
                        &mut out_result.message,
                        &format!("Failed to start uninstaller executable (Win32 error {win_err})."),
                    );
                    return JC_ERROR_IO_ERROR;
                }
            }
        }
    };

    out_result.launched = 1;
    let effective_timeout = if timeout_ms > 0 {
        timeout_ms
    } else {
        DEFAULT_UNINSTALL_TIMEOUT_MS
    };
    let deadline = t0 + Duration::from_millis(u64::from(effective_timeout));

    let mut cancelled = false;
    let mut timed_out = false;
    let exe_dir_lower = work_dir_str.to_lowercase();

    if let Some(pg) = proc_guard.take() {
        match wait_handle_with_cancel(pg.raw(), is_cancelled, deadline) {
            Ok(()) => {
                let mut code: u32 = 0;
                // SAFETY: Process has signaled completion; read exit code.
                if unsafe { GetExitCodeProcess(pg.raw(), &mut code) }.is_ok() {
                    out_result.exit_code = code as i32;
                }
                out_result.exited = 1;
            }
            Err(was_cancel) => {
                if was_cancel {
                    cancelled = true;
                } else {
                    timed_out = true;
                }
            }
        }
    }

    if !cancelled && !timed_out && wait_for_children && (root_pid != 0 || job_guard.is_some()) {
        let mut waited_pids: HashSet<u32> = HashSet::new();
        let mut tracked_parents: Vec<u32> = if root_pid != 0 {
            vec![root_pid]
        } else {
            Vec::new()
        };
        for _pass in 0..6 {
            let mut candidates = query_job_active_pids(job_guard.as_ref());
            for cpid in find_child_pids(&tracked_parents, &exe_dir_lower) {
                if !candidates.contains(&cpid) {
                    candidates.push(cpid);
                }
            }
            let mut waited_any = false;
            for cpid in candidates {
                if cpid == root_pid || !waited_pids.insert(cpid) {
                    continue;
                }
                tracked_parents.push(cpid);
                let ch =
                    // SAFETY: Opens spawned child/descendant PID to wait for uninstaller subtree exit.
                    unsafe {
                        OpenProcess(
                            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                            false,
                            cpid,
                        )
                    }
                    .ok()
                    .and_then(HandleGuard::new);
                let Some(ch_guard) = ch else {
                    continue;
                };
                waited_any = true;
                out_result.child_processes_waited += 1;
                if let Err(was_cancel) =
                    wait_handle_with_cancel(ch_guard.raw(), is_cancelled, deadline)
                {
                    if was_cancel {
                        cancelled = true;
                    } else {
                        timed_out = true;
                    }
                    break;
                }
            }
            if cancelled || timed_out || !waited_any {
                break;
            }
        }
    }

    out_result.duration_ms = t0.elapsed().as_millis() as u64;
    if cancelled {
        out_result.was_cancelled = 1;
        copy_cstr(
            &mut out_result.message,
            "Uninstaller monitoring was cancelled.",
        );
        return JC_ERROR_CANCELLED;
    }
    if timed_out {
        out_result.timed_out = 1;
        copy_cstr(
            &mut out_result.message,
            "Timed out waiting for uninstaller process.",
        );
        return JC_ERROR_IO_ERROR;
    }

    copy_cstr(&mut out_result.message, "Uninstaller completed.");
    JC_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_msi_uninstall_args_converts_i_to_x() {
        assert_eq!(
            normalize_msi_uninstall_args("/I{12345678-1234-1234-1234-1234567890AB}"),
            "/X{12345678-1234-1234-1234-1234567890AB}"
        );
        assert_eq!(
            normalize_msi_uninstall_args("-i {12345678-1234-1234-1234-1234567890AB} /qb"),
            "-X {12345678-1234-1234-1234-1234567890AB} /qb"
        );
        assert_eq!(
            normalize_msi_uninstall_args("/X{12345678-1234-1234-1234-1234567890AB} /qn"),
            "/X{12345678-1234-1234-1234-1234567890AB} /qn"
        );
        assert_eq!(
            normalize_msi_uninstall_args("/I{GUID} INSTALLDIR=C:\\i\\x"),
            "/X{GUID} INSTALLDIR=C:\\i\\x"
        );
    }

    #[test]
    fn split_command_and_args_resolves_bare_msi_and_rundll() {
        let (exe_msi, args_msi) =
            split_command_and_args("MsiExec.exe /I{00000000-0000-0000-0000-000000000001}")
                .expect("msiexec should resolve");
        assert!(is_msiexec_exe(&exe_msi));
        assert!(Path::new(&exe_msi).is_absolute());
        assert_eq!(args_msi, "/X{00000000-0000-0000-0000-000000000001}");

        let (exe_pkg, args_pkg) =
            split_command_and_args(r#""C:\ProgramData\Cache\Demo Installer.msi" /qn"#)
                .expect(".msi package should rewrite to msiexec");
        assert!(is_msiexec_exe(&exe_pkg));
        assert_eq!(
            args_pkg,
            r#"/x "C:\ProgramData\Cache\Demo Installer.msi" /qn"#
        );

        let (exe_rundll, args_rundll) = split_command_and_args(
            "rundll32.exe dfshim.dll,ShArpMaintain Demo.application, Culture=neutral",
        )
        .expect("rundll32 should resolve on System32/PATH");
        assert!(Path::new(&exe_rundll).is_absolute());
        assert!(exe_rundll.to_ascii_lowercase().ends_with("rundll32.exe"));
        assert!(args_rundll.starts_with("dfshim.dll,"));

        let (quoted_exe, quoted_args) = split_command_and_args(
            r#""C:\Program Files\Acme App\unins000.exe" /SILENT /NORESTART"#,
        )
        .expect("quoted path should parse");
        assert_eq!(quoted_exe, r"C:\Program Files\Acme App\unins000.exe");
        assert_eq!(quoted_args, "/SILENT /NORESTART");
    }

    #[test]
    fn expand_env_vars_fast_and_expanded() {
        assert_eq!(expand_env_vars("  C:\\Demo\\app.exe  "), r"C:\Demo\app.exe");
        let sys_root = expand_env_vars("%SystemRoot%\\System32\\cmd.exe");
        assert!(!sys_root.contains('%'));
        assert!(
            sys_root
                .to_ascii_lowercase()
                .ends_with(r"\system32\cmd.exe")
        );
    }

    #[test]
    fn detect_installer_types_and_squished_guid() {
        assert_eq!(
            detect_installer_type(true, "MsiExec.exe /X{ABC}", "", "{ABC}"),
            JC_INSTALLER_MSI
        );
        assert_eq!(
            detect_installer_type(
                false,
                r#""C:\App\unins000.exe""#,
                r#""C:\App\unins000.exe" /VERYSILENT"#,
                "Acme_is1",
            ),
            JC_INSTALLER_INNO
        );
        assert_eq!(
            detect_installer_type(
                false,
                r#""C:\App\Uninstall.exe""#,
                r#""C:\App\Uninstall.exe" /S"#,
                "Acme",
            ),
            JC_INSTALLER_NSIS
        );
        assert_eq!(
            detect_installer_type(false, r#""C:\App\remove.exe""#, "", "Acme"),
            JC_INSTALLER_WIN32
        );
        // Squished GUID round-trip sample (known Microsoft format)
        assert_eq!(
            unsquish_msi_guid("876543214321432121431032547698BA").as_deref(),
            Some("{12345678-1234-1234-1234-0123456789AB}")
        );
        assert_eq!(unsquish_msi_guid("invalid"), None);
    }
}
