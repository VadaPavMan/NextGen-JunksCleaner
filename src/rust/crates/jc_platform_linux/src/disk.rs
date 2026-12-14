//! Linux disk/mount enumeration, non-symlink directory scanning, FreeDesktop XDG Trash,
//! protected path guards, and Deep Cleanup target catalog.

use crate::fs_ops::{
    normalize_cmp_path, normalize_cmp_path_cow, read_proc_or_sys_bytes, with_c_path,
};
use jc_abi::copy_cstr;
use jc_abi::disk_model::{DeepTargetSpec, DiskDirEntry, FileStatInfo};
use jc_abi::types::*;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::CStr;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::mem::zeroed;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

const SUPPORTED_DISK_FS: &[&str] = &[
    "ext2", "ext3", "ext4", "btrfs", "xfs", "zfs", "f2fs", "jfs", "reiserfs", "ntfs", "ntfs3",
    "vfat", "msdos", "exfat", "fuseblk",
];

const PROTECTED_PREFIXES: &[&str] = &[
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/usr",
    "/etc",
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/run",
    "/snap",
    "/var/lib",
    "/var/run",
    "/lost+found",
    "/root",
];

fn get_env_str(name: &str) -> String {
    std::env::var_os(name)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn get_home_dir() -> Option<PathBuf> {
    let raw = std::env::var_os("HOME")?;
    if raw.is_empty() {
        None
    } else {
        Some(PathBuf::from(normalize_cmp_path(Path::new(&raw))))
    }
}

fn dir_exists_no_symlink(p: &Path) -> bool {
    with_c_path(p, |c_path| {
        // SAFETY: `c_path` is NUL-terminated; `lstat` never follows symlinks.
        let mut st: libc::stat = unsafe { zeroed() };
        unsafe {
            libc::lstat(c_path.as_ptr(), &mut st) == 0
                && (st.st_mode & libc::S_IFMT) == libc::S_IFDIR
        }
    })
    .unwrap_or(false)
}

fn starts_with_prefix_dir(path: &str, prefix: &str) -> bool {
    if prefix.is_empty() || path.len() < prefix.len() || !path.starts_with(prefix) {
        return false;
    }
    if path.len() == prefix.len() {
        return true;
    }
    prefix == "/" || path.as_bytes()[prefix.len()] == b'/'
}

#[derive(Default)]
struct RunningLinuxBrowsers {
    chrome: bool,
    chromium: bool,
    brave: bool,
    firefox: bool,
}

fn read_proc_comm_stack(pid_bytes: &[u8], out_buf: &mut [u8; 64]) -> Option<usize> {
    // `/proc/` (6) + pid + `/comm\0` (6) fits easily inside 48 bytes.
    if pid_bytes.is_empty() || pid_bytes.len() > 24 || !pid_bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut path_buf = [0u8; 48];
    path_buf[..6].copy_from_slice(b"/proc/");
    let after_pid = 6 + pid_bytes.len();
    path_buf[6..after_pid].copy_from_slice(pid_bytes);
    path_buf[after_pid..after_pid + 5].copy_from_slice(b"/comm");
    // path_buf[after_pid + 5] is already 0 (NUL terminator).

    // SAFETY: Stack-built NUL-terminated path passed to `open`/`read`/`close`.
    let fd = unsafe { libc::open(path_buf.as_ptr().cast(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mut total = 0usize;
    while total < out_buf.len() {
        let n = unsafe {
            libc::read(
                fd,
                out_buf[total..].as_mut_ptr().cast(),
                out_buf.len() - total,
            )
        };
        if n <= 0 {
            break;
        }
        total += n as usize;
    }
    unsafe {
        libc::close(fd);
    }
    Some(total)
}

fn snapshot_running_browsers() -> RunningLinuxBrowsers {
    let mut flags = RunningLinuxBrowsers::default();
    let Ok(entries) = fs::read_dir("/proc") else {
        return flags;
    };
    let mut comm_buf = [0u8; 64];
    for ent in entries.flatten() {
        let fname = ent.file_name();
        let pid_bytes = fname.as_bytes();
        let Some(n) = read_proc_comm_stack(pid_bytes, &mut comm_buf) else {
            continue;
        };
        let mut end = n;
        while end > 0 && comm_buf[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let comm = &comm_buf[..end];
        if comm.eq_ignore_ascii_case(b"chrome") {
            flags.chrome = true;
        } else if comm.eq_ignore_ascii_case(b"chromium")
            || comm.eq_ignore_ascii_case(b"chromium-browse")
        {
            flags.chromium = true;
        } else if comm.eq_ignore_ascii_case(b"brave") {
            flags.brave = true;
        } else if comm.eq_ignore_ascii_case(b"firefox") || comm.eq_ignore_ascii_case(b"firefox-bin")
        {
            flags.firefox = true;
        }
        if flags.chrome && flags.chromium && flags.brave && flags.firefox {
            break;
        }
    }
    flags
}

fn push_if_dir(dest: &mut Vec<PathBuf>, p: PathBuf) {
    if dir_exists_no_symlink(&p) {
        dest.push(p);
    }
}

fn collect_linux_chromium_caches(base_cache: &Path, out_roots: &mut Vec<PathBuf>) {
    if !dir_exists_no_symlink(base_cache) {
        return;
    }
    let Ok(entries) = fs::read_dir(base_cache) else {
        return;
    };
    for ent in entries.flatten() {
        let nm = ent.file_name().to_string_lossy().into_owned();
        if nm != "Default" && !nm.starts_with("Profile ") {
            continue;
        }
        let pdir = ent.path();
        push_if_dir(out_roots, pdir.join("Cache"));
        push_if_dir(out_roots, pdir.join("Code Cache"));
        push_if_dir(out_roots, pdir.join("GPUCache"));
    }
}

fn collect_linux_firefox_caches(ff_cache_base: &Path, out_roots: &mut Vec<PathBuf>) {
    if !dir_exists_no_symlink(ff_cache_base) {
        return;
    }
    let Ok(entries) = fs::read_dir(ff_cache_base) else {
        return;
    };
    for ent in entries.flatten() {
        push_if_dir(out_roots, ent.path().join("cache2").join("entries"));
    }
}

fn get_xdg_trash_dir() -> Option<PathBuf> {
    let xdg_data = get_env_str("XDG_DATA_HOME");
    let base = if !xdg_data.is_empty() {
        xdg_data
    } else {
        let home = get_home_dir()?;
        format!("{}/.local/share", normalize_cmp_path(&home))
    };
    Some(PathBuf::from(format!(
        "{}/Trash",
        normalize_cmp_path(Path::new(&base))
    )))
}

fn url_encode_path(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[((b >> 4) & 0x0F) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

fn format_local_iso8601_now() -> String {
    // SAFETY: Standard POSIX time/localtime_r/strftime into stack buffers.
    unsafe {
        let now_t = libc::time(core::ptr::null_mut());
        let mut tm_now: libc::tm = zeroed();
        libc::localtime_r(&now_t, &mut tm_now);
        let mut buf = [0i8; 32];
        let n = libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%Y-%m-%dT%H:%M:%S".as_ptr(),
            &tm_now,
        );
        if n == 0 {
            return "1970-01-01T00:00:00".to_string();
        }
        CStr::from_ptr(buf.as_ptr().cast())
            .to_string_lossy()
            .into_owned()
    }
}

fn unescape_proc_mount_field(raw: &str) -> Cow<'_, str> {
    if !raw.contains('\\') {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && (b'0'..=b'3').contains(&bytes[i + 1])
            && (b'0'..=b'7').contains(&bytes[i + 2])
            && (b'0'..=b'7').contains(&bytes[i + 3])
        {
            let val =
                ((bytes[i + 1] - b'0') << 6) | ((bytes[i + 2] - b'0') << 3) | (bytes[i + 3] - b'0');
            out.push(val);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}

fn parse_proc_mounts_bytes(raw: &[u8]) -> Vec<(String, String)> {
    let text = core::str::from_utf8(raw).unwrap_or("");
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let mut cols = line.split_whitespace();
        let Some(_spec) = cols.next() else { continue };
        let Some(mp_raw) = cols.next() else { continue };
        let Some(fstype) = cols.next() else { continue };
        if !SUPPORTED_DISK_FS.contains(&fstype) {
            continue;
        }
        let mp = unescape_proc_mount_field(mp_raw);
        if mp.is_empty() || !seen.insert(mp.as_ref().to_string()) {
            continue;
        }
        out.push((mp.into_owned(), fstype.to_string()));
    }
    out
}

/// Enumerate real local/removable Linux filesystems from `/proc/mounts` + `statvfs`.
pub fn enumerate_volumes() -> Vec<jc_volume_info_t> {
    let mut result = Vec::new();
    let Some(raw) = read_proc_or_sys_bytes::<8192>("/proc/mounts") else {
        return result;
    };

    for (mp, fstype) in parse_proc_mounts_bytes(raw.as_bytes()) {
        // SAFETY: `with_c_path` supplies NUL-terminated path to `libc::statvfs`.
        let vfs_opt = with_c_path(Path::new(&mp), |c_mp| {
            let mut vfs: libc::statvfs = unsafe { zeroed() };
            if unsafe { libc::statvfs(c_mp.as_ptr(), &mut vfs) } == 0 && vfs.f_blocks > 0 {
                Some(vfs)
            } else {
                None
            }
        })
        .flatten();
        let Some(vfs) = vfs_opt else {
            continue;
        };

        // SAFETY: Plain `#[repr(C)]` zeroable struct.
        let mut info: jc_volume_info_t = unsafe { zeroed() };
        copy_cstr(&mut info.mount_point, &mp);
        copy_cstr(&mut info.filesystem_type, &fstype);
        copy_cstr(
            &mut info.volume_label,
            if mp == "/" { "Root Filesystem" } else { &mp },
        );

        #[allow(clippy::unnecessary_cast)]
        let (bsize, total_bytes, free_bytes, available_bytes) = {
            let bs = if vfs.f_frsize > 0 {
                vfs.f_frsize as u64
            } else {
                vfs.f_bsize as u64
            };
            (
                bs,
                (vfs.f_blocks as u64).saturating_mul(bs),
                (vfs.f_bfree as u64).saturating_mul(bs),
                (vfs.f_bavail as u64).saturating_mul(bs),
            )
        };
        let _ = bsize;
        info.total_bytes = total_bytes;
        info.free_bytes = free_bytes;
        info.available_bytes = available_bytes;
        info.used_bytes = info.total_bytes.saturating_sub(info.free_bytes);
        info.is_system_drive = u32::from(mp == "/");
        info.is_removable = u32::from(
            starts_with_prefix_dir(&mp, "/media")
                || starts_with_prefix_dir(&mp, "/run/media")
                || starts_with_prefix_dir(&mp, "/mnt"),
        );
        result.push(info);
    }

    result
}

/// Default root used when Disk Space Analysis omits a custom path on Linux.
pub fn get_default_analysis_root() -> PathBuf {
    if let Some(home) = get_home_dir()
        && dir_exists_no_symlink(&home)
    {
        return home;
    }
    PathBuf::from("/")
}

/// Enumerate directory entries without traversing symlinks, honoring optional mount boundary.
pub fn enumerate_directory(
    dir_path: &Path,
    check_root_device: bool,
    expected_dev_id: u64,
    out_entries: &mut Vec<DiskDirEntry>,
    out_permission_denied: Option<&mut bool>,
) -> bool {
    out_entries.clear();
    if let Some(pd) = out_permission_denied {
        *pd = false;
        return enumerate_directory_inner(
            dir_path,
            check_root_device,
            expected_dev_id,
            out_entries,
            Some(pd),
        );
    }
    enumerate_directory_inner(
        dir_path,
        check_root_device,
        expected_dev_id,
        out_entries,
        None,
    )
}

fn enumerate_directory_inner(
    dir_path: &Path,
    check_root_device: bool,
    expected_dev_id: u64,
    out_entries: &mut Vec<DiskDirEntry>,
    out_permission_denied: Option<&mut bool>,
) -> bool {
    let rd = match fs::read_dir(dir_path) {
        Ok(r) => r,
        Err(err) => {
            if let Some(pd) = out_permission_denied
                && err.kind() == ErrorKind::PermissionDenied
            {
                *pd = true;
            }
            return false;
        }
    };

    // SAFETY: `getuid()` has no invariants and never fails.
    let current_uid = unsafe { libc::getuid() };

    for ent in rd.flatten() {
        let Ok(meta) = ent.metadata() else {
            continue;
        };
        if check_root_device && expected_dev_id != 0 && meta.dev() != expected_dev_id {
            continue;
        }
        let fname = ent.file_name();
        let name = fname.to_string_lossy().into_owned();
        let full_path = dir_path.join(&fname);
        let is_sym = meta.file_type().is_symlink();
        let is_dir = meta.is_dir() && !is_sym;
        let is_reg = meta.is_file() && !is_sym;
        let mtime_sec = u64::try_from(meta.mtime()).unwrap_or(0);
        let mtime_nsec = u64::try_from(meta.mtime_nsec()).unwrap_or(0);
        let mtime_ms = mtime_sec
            .saturating_mul(1000)
            .saturating_add(mtime_nsec / 1_000_000);
        let atime_sec = u64::try_from(meta.atime()).unwrap_or(0);
        let atime_nsec = u64::try_from(meta.atime_nsec()).unwrap_or(0);
        let atime_ms = atime_sec
            .saturating_mul(1000)
            .saturating_add(atime_nsec / 1_000_000);

        out_entries.push(DiskDirEntry {
            name,
            full_path,
            is_directory: is_dir,
            is_regular_file: is_reg,
            is_reparse_or_symlink: is_sym,
            is_read_only: (meta.mode() & 0o222) == 0,
            is_owned_by_current_user: meta.uid() == current_uid,
            size_bytes: if is_reg { meta.size() } else { 0 },
            last_modified_ms: mtime_ms,
            last_accessed_ms: atime_ms,
            dev_id: meta.dev(),
            inode_id: meta.ino(),
            nlink: meta.nlink(),
            has_identity: true,
        });
    }

    true
}

/// Query POSIX `(dev_id, inode_id, nlink)` using `symlink_metadata` (`lstat`).
pub fn get_file_identity(file_path: &Path) -> Option<(u64, u64, u64)> {
    let meta = fs::symlink_metadata(file_path).ok()?;
    Some((meta.dev(), meta.ino(), meta.nlink()))
}

/// Query existence, regular file type, symlink status, byte size, and mtime (`lstat`).
pub fn get_file_stats(file_path: &Path) -> Option<FileStatInfo> {
    match fs::symlink_metadata(file_path) {
        Ok(meta) => {
            let is_sym = meta.file_type().is_symlink();
            let is_reg = meta.is_file() && !is_sym;
            let mtime_sec = u64::try_from(meta.mtime()).unwrap_or(0);
            let mtime_nsec = u64::try_from(meta.mtime_nsec()).unwrap_or(0);
            let mtime_ms = mtime_sec
                .saturating_mul(1000)
                .saturating_add(mtime_nsec / 1_000_000);
            Some(FileStatInfo {
                exists: true,
                is_regular: is_reg,
                is_reparse_or_symlink: is_sym,
                size_bytes: meta.size(),
                mtime_ms,
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Some(FileStatInfo::default()),
        Err(_) => None,
    }
}

/// Check if a file is write-locked without following symlinks (`O_RDONLY | O_NONBLOCK | O_NOFOLLOW` + `F_GETLK`).
pub fn is_file_locked(file_path: &Path) -> bool {
    let Some(res) = with_c_path(file_path, |c_path| {
        // SAFETY: Null-terminated path; descriptor closed cleanly below.
        let fd = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            let err = std::io::Error::last_os_error().raw_os_error();
            return matches!(err, Some(libc::ETXTBSY | libc::EBUSY));
        }
        // SAFETY: Zeroed `flock` passed to `fcntl(F_GETLK)`.
        let mut fl: libc::flock = unsafe { zeroed() };
        fl.l_type = libc::F_WRLCK as i16;
        fl.l_whence = libc::SEEK_SET as i16;
        let locked = unsafe { libc::fcntl(fd, libc::F_GETLK, &mut fl) } == 0
            && fl.l_type != (libc::F_UNLCK as i16);
        unsafe {
            libc::close(fd);
        }
        locked
    }) else {
        return true;
    };
    res
}

/// Returns `true` if `path` is empty, `/`, or `$HOME`.
pub fn is_root_or_home_directory(path: &Path) -> bool {
    let norm = normalize_cmp_path_cow(path);
    if norm.is_empty() || norm == "/" {
        return true;
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        let home_norm = normalize_cmp_path_cow(Path::new(&home));
        if norm == home_norm {
            return true;
        }
    }
    false
}

/// Returns `true` if any existing path component is a symbolic link (`lstat` stack walk).
pub fn has_reparse_point_component(path: &Path) -> bool {
    let raw = path.as_os_str().as_bytes();
    if raw.is_empty() || raw.contains(&0) {
        return true;
    }
    let mut trimmed_len = raw.len();
    while trimmed_len > 1 && raw[trimmed_len - 1] == b'/' {
        trimmed_len -= 1;
    }
    let trimmed = &raw[..trimmed_len];
    let has_parent_ref = trimmed.split(|&b| b == b'/').any(|seg| seg == b"..");

    if raw[0] == b'/' && trimmed_len < 512 && !has_parent_ref {
        if trimmed_len == 1 {
            return false;
        }
        let mut buf = [0u8; 512];
        buf[..trimmed_len].copy_from_slice(trimmed);
        let mut st: libc::stat = unsafe { zeroed() };

        for i in 1..trimmed_len {
            if buf[i] == b'/' && buf[i - 1] != b'/' {
                buf[i] = 0;
                // SAFETY: `buf` is NUL-terminated at `i`; `lstat` never follows symlinks.
                let rc = unsafe { libc::lstat(buf.as_ptr().cast(), &mut st) };
                buf[i] = b'/';
                if rc == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
                    return true;
                }
            }
        }
        // SAFETY: `buf[trimmed_len]` is 0; checks final component.
        let rc = unsafe { libc::lstat(buf.as_ptr().cast(), &mut st) };
        return rc == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFLNK;
    }

    let norm = normalize_cmp_path_cow(path);
    let mut partial = PathBuf::new();
    for comp in Path::new(norm.as_ref()).components() {
        partial.push(comp);
        if matches!(comp, Component::RootDir) {
            continue;
        }
        if fs::symlink_metadata(&partial)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

/// Returns `true` if `dir_path` is a symlink or protected OS tree (`/bin`, `/usr`, `/etc`, etc.).
pub fn is_protected_system_subtree(dir_path: &Path) -> bool {
    let norm = normalize_cmp_path_cow(dir_path);
    if norm.is_empty() {
        return true;
    }
    if crate::fs_ops::is_symlink_or_reparse_point(Path::new(norm.as_ref())) {
        return true;
    }
    PROTECTED_PREFIXES
        .iter()
        .any(|pref| starts_with_prefix_dir(norm.as_ref(), pref))
}

/// Returns `true` for root, home, symlink traversal, or protected POSIX system trees.
pub fn is_protected_system_path(path: &Path) -> bool {
    let norm = normalize_cmp_path_cow(path);
    if norm.is_empty() || is_root_or_home_directory(path) || has_reparse_point_component(path) {
        return true;
    }
    PROTECTED_PREFIXES
        .iter()
        .any(|pref| starts_with_prefix_dir(norm.as_ref(), pref))
}

/// Fast leaf check used inside recursive traversals whose ancestors already passed
/// non-symlink and non-protected-subtree verification.
#[inline]
pub fn is_protected_leaf_file(_path: &Path, _file_name: &str) -> bool {
    false
}

fn ensure_trash_subdirs(test_trash_dir_override: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let trash_base = test_trash_dir_override
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| PathBuf::from(normalize_cmp_path(p)))
        .or_else(get_xdg_trash_dir)?;

    let files_dir = trash_base.join("files");
    let info_dir = trash_base.join("info");
    if fs::create_dir_all(&files_dir).is_err() || fs::create_dir_all(&info_dir).is_err() {
        return None;
    }
    Some((files_dir, info_dir))
}

fn move_single_to_trash(file_path: &Path, files_dir: &Path, info_dir: &Path) -> bool {
    let base_name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "item".to_string());
    let mut candidate_name = base_name.clone();
    let mut suffix = 1u32;
    let mut dst_info = info_dir.join(format!("{candidate_name}.trashinfo"));
    while files_dir.join(&candidate_name).exists() || dst_info.exists() {
        candidate_name = format!("{base_name}_{suffix}");
        dst_info = info_dir.join(format!("{candidate_name}.trashinfo"));
        suffix += 1;
    }

    let dst_file = files_dir.join(&candidate_name);
    let encoded_path = url_encode_path(&file_path.to_string_lossy());
    let deleted_at = format_local_iso8601_now();

    if let Ok(mut inf) = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&dst_info)
    {
        if write!(
            inf,
            "[Trash Info]\nPath={encoded_path}\nDeletionDate={deleted_at}\n"
        )
        .is_err()
            || inf.flush().is_err()
        {
            let _ = fs::remove_file(&dst_info);
            return false;
        }
    } else {
        return false;
    }

    if fs::rename(file_path, &dst_file).is_ok() {
        return true;
    }
    if fs::copy(file_path, &dst_file).is_ok() && fs::remove_file(file_path).is_ok() {
        return true;
    }
    let _ = fs::remove_file(&dst_file);
    let _ = fs::remove_file(&dst_info);
    false
}

/// Move a file to FreeDesktop XDG Trash (or sandbox `test_trash_dir_override`).
pub fn move_to_trash(file_path: &Path, test_trash_dir_override: Option<&Path>) -> bool {
    let Some((files_dir, info_dir)) = ensure_trash_subdirs(test_trash_dir_override) else {
        return false;
    };
    move_single_to_trash(file_path, &files_dir, &info_dir)
}

/// Move a batch of files to FreeDesktop XDG Trash cleanly (creates Trash dirs once).
pub fn move_batch_to_trash(
    file_paths: &[PathBuf],
    test_trash_dir_override: Option<&Path>,
) -> Vec<bool> {
    let Some((files_dir, info_dir)) = ensure_trash_subdirs(test_trash_dir_override) else {
        return vec![false; file_paths.len()];
    };
    file_paths
        .iter()
        .map(|p| move_single_to_trash(p, &files_dir, &info_dir))
        .collect()
}

/// Unlink a regular file directly without following symlinks.
pub fn delete_file_permanent(file_path: &Path) -> bool {
    with_c_path(file_path, |c_path| {
        // SAFETY: Valid null-terminated path passed to POSIX `unlink`.
        unsafe { libc::unlink(c_path.as_ptr()) == 0 }
    })
    .unwrap_or(false)
}

/// Query FreeDesktop XDG Trash size and item count cleanly.
pub fn query_recycle_bin() -> Option<(u64, u64)> {
    let Some(trash_base) = get_xdg_trash_dir() else {
        return Some((0, 0));
    };
    let files_dir = trash_base.join("files");
    if !dir_exists_no_symlink(&files_dir) {
        return Some((0, 0));
    }
    let mut entries = Vec::new();
    if !enumerate_directory(&files_dir, false, 0, &mut entries, None) {
        return None;
    }
    let mut bytes = 0u64;
    let mut cnt = 0u64;
    for e in entries {
        if e.is_regular_file {
            bytes = bytes.saturating_add(e.size_bytes);
            cnt = cnt.saturating_add(1);
        } else if e.is_directory {
            cnt = cnt.saturating_add(1);
        }
    }
    Some((bytes, cnt))
}

/// Empty FreeDesktop XDG Trash contents (`files/` and `info/`).
pub fn empty_recycle_bin() -> bool {
    let Some(trash_base) = get_xdg_trash_dir() else {
        return true;
    };
    for sub in [trash_base.join("files"), trash_base.join("info")] {
        if let Ok(entries) = fs::read_dir(&sub) {
            for ent in entries.flatten() {
                let p = ent.path();
                if ent.metadata().map(|m| m.is_dir()).unwrap_or(false) {
                    let _ = fs::remove_dir_all(&p);
                } else {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
    true
}

/// Build the Linux Deep Cleanup target catalog (5 allow-listed categories).
pub fn get_deep_cleanup_targets() -> Vec<DeepTargetSpec> {
    let home = get_home_dir();
    let xdg_cache_str = get_env_str("XDG_CACHE_HOME");
    let xdg_cache = if !xdg_cache_str.is_empty() {
        Some(PathBuf::from(xdg_cache_str))
    } else {
        home.as_ref().map(|h| h.join(".cache"))
    };
    let running = snapshot_running_browsers();

    let mut list = Vec::with_capacity(5);

    // 1. Thumbnail Cache
    {
        let mut roots = Vec::new();
        if let Some(ref xc) = xdg_cache {
            push_if_dir(&mut roots, xc.join("thumbnails"));
        }
        list.push(DeepTargetSpec {
            target_id: "thumb_cache",
            category: "Graphics & Caches",
            display_name: "Thumbnail Cache",
            description: "Desktop thumbnail cache under ~/.cache/thumbnails.",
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

    // 2. Shader Caches
    {
        let mut roots = Vec::new();
        if let Some(ref xc) = xdg_cache {
            push_if_dir(&mut roots, xc.join("mesa_shader_cache"));
            push_if_dir(&mut roots, xc.join("mesa_shader_cache_db"));
            push_if_dir(&mut roots, xc.join("radv_builtin_shaders"));
            push_if_dir(&mut roots, xc.join("nvidia").join("GLCache"));
        }
        list.push(DeepTargetSpec {
            target_id: "shader_cache",
            category: "Graphics & Caches",
            display_name: "GPU Shader Caches",
            description: "Mesa, Vulkan, and NVIDIA shader cache directories.",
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

    // 3. User Temp
    {
        let mut roots = Vec::new();
        let tmpdir = get_env_str("TMPDIR");
        if !tmpdir.is_empty() {
            push_if_dir(
                &mut roots,
                PathBuf::from(normalize_cmp_path(Path::new(&tmpdir))),
            );
        }
        if roots.is_empty() {
            push_if_dir(&mut roots, PathBuf::from("/tmp"));
        }
        list.push(DeepTargetSpec {
            target_id: "user_temp",
            category: "System Temp",
            display_name: "User Temporary Files",
            description: "User temporary directory files owned by your account.",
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

    // 4. Browser Caches
    {
        let chrome_up = running.chrome;
        let chromium_up = running.chromium;
        let brave_up = running.brave;
        let ff_up = running.firefox;
        let browser_is_running = chrome_up || chromium_up || brave_up || ff_up;

        let mut roots = Vec::new();
        if let Some(ref xc) = xdg_cache {
            if !chrome_up {
                collect_linux_chromium_caches(&xc.join("google-chrome"), &mut roots);
            }
            if !chromium_up {
                collect_linux_chromium_caches(&xc.join("chromium"), &mut roots);
            }
            if !brave_up {
                collect_linux_chromium_caches(
                    &xc.join("BraveSoftware").join("Brave-Browser"),
                    &mut roots,
                );
            }
            if !ff_up {
                collect_linux_firefox_caches(&xc.join("mozilla").join("firefox"), &mut roots);
            }
        }
        list.push(DeepTargetSpec {
            target_id: "browser_cache",
            category: "Browser Caches",
            display_name: "Web Browser Caches (Closed Browsers)",
            description: "Cache directories only for closed browsers; never touches logins, cookies, or bookmarks.",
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

    // 5. FreeDesktop Trash (Opt-in)
    {
        let mut roots = Vec::new();
        if let Some(trash) = get_xdg_trash_dir() {
            push_if_dir(&mut roots, trash.join("files"));
        }
        list.push(DeepTargetSpec {
            target_id: "recycle_bin",
            category: "Recycle Bin",
            display_name: "Trash Bin (Opt-In)",
            description: "Permanently empty items stored in FreeDesktop Trash.",
            roots,
            allowed_filename_prefixes: &[],
            risk_level: JC_RISK_MEDIUM,
            is_available: true,
            requires_admin: false,
            default_enabled: false,
            is_browser_target: false,
            browser_is_running: false,
            is_virtual_recycle_bin: true,
        });
    }

    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_parser_and_unescape_handle_spaces_and_dedup() {
        let raw = b"\
proc /proc proc rw 0 0\n\
/dev/nvme0n1p2 / ext4 rw,relatime 0 0\n\
/dev/sda1 /mnt/My\\040Drive ntfs3 rw 0 0\n\
/dev/sda1 /mnt/My\\040Drive ntfs3 rw 0 0\n\
tmpfs /run tmpfs rw 0 0\n";
        let mounts = parse_proc_mounts_bytes(raw);
        assert_eq!(
            mounts,
            vec![
                ("/".to_string(), "ext4".to_string()),
                ("/mnt/My Drive".to_string(), "ntfs3".to_string()),
            ]
        );
    }

    #[test]
    fn protected_prefixes_and_trash_encoding() {
        assert!(starts_with_prefix_dir("/etc/passwd", "/etc"));
        assert!(!starts_with_prefix_dir("/etcetera/foo", "/etc"));
        assert_eq!(
            url_encode_path("/tmp/My File#1.txt"),
            "/tmp/My%20File%231.txt"
        );
    }
}
