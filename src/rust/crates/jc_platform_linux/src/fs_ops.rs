//! Linux path safety, symlink/flock detection, and Quick Cleaner roots.

use jc_abi::types::*;
use std::borrow::Cow;
use std::ffi::{CStr, CString};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub(crate) enum SmallFileBytes<const N: usize> {
    Stack([u8; N], usize),
    Heap(Vec<u8>),
}

impl<const N: usize> SmallFileBytes<N> {
    pub(crate) fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Stack(buf, len) => &buf[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

/// Read an entire proc/sys file into a fixed stack buffer, seamlessly falling back to heap if larger.
pub(crate) fn read_proc_or_sys_bytes<const N: usize>(path: &str) -> Option<SmallFileBytes<N>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut stack = [0u8; N];
    let mut total = 0usize;
    while total < N {
        match file.read(&mut stack[total..]) {
            Ok(0) => return Some(SmallFileBytes::Stack(stack, total)),
            Ok(n) => total += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    let mut heap = Vec::with_capacity(N * 2);
    heap.extend_from_slice(&stack[..total]);
    if file.read_to_end(&mut heap).is_err() {
        return None;
    }
    Some(SmallFileBytes::Heap(heap))
}

/// Read only through the first newline of a proc file (e.g. `/proc/stat` aggregate line).
pub(crate) fn read_proc_first_line<const N: usize>(path: &str) -> Option<SmallFileBytes<N>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut stack = [0u8; N];
    let mut total = 0usize;
    while total < N {
        match file.read(&mut stack[total..]) {
            Ok(0) => return Some(SmallFileBytes::Stack(stack, total)),
            Ok(n) => {
                if let Some(nl_rel) = stack[total..total + n].iter().position(|&b| b == b'\n') {
                    return Some(SmallFileBytes::Stack(stack, total + nl_rel));
                }
                total += n;
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    let mut heap = Vec::with_capacity(N * 2);
    heap.extend_from_slice(&stack[..total]);
    let mut chunk = [0u8; 256];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(nl_rel) = chunk[..n].iter().position(|&b| b == b'\n') {
                    heap.extend_from_slice(&chunk[..nl_rel]);
                    break;
                }
                heap.extend_from_slice(&chunk[..n]);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some(SmallFileBytes::Heap(heap))
}

/// Pass a NUL-terminated POSIX path using a stack `[u8; 512]` buffer when possible.
pub(crate) fn with_c_path<R>(path: &Path, f: impl FnOnce(&CStr) -> R) -> Option<R> {
    let raw = path.as_os_str().as_bytes();
    if raw.is_empty() || raw.contains(&0) {
        return None;
    }
    if raw.len() < 512 {
        let mut stack = [0u8; 512];
        stack[..raw.len()].copy_from_slice(raw);
        // SAFETY: `raw` contains no interior NULs and `stack[raw.len()]` is 0.
        let cstr = unsafe { CStr::from_ptr(stack.as_ptr().cast()) };
        return Some(f(cstr));
    }
    let c_path = CString::new(raw).ok()?;
    Some(f(&c_path))
}

/// Normalize path string cleanly for comparison on POSIX (`Cow::Borrowed` when no trailing slash).
pub fn normalize_cmp_path_cow(path: &Path) -> Cow<'_, str> {
    match path.to_str() {
        Some(s) => {
            let trimmed = s.trim_end_matches('/');
            if trimmed.is_empty() && s.starts_with('/') {
                Cow::Borrowed("/")
            } else {
                Cow::Borrowed(trimmed)
            }
        }
        None => {
            let mut s = path.to_string_lossy().into_owned();
            while s.len() > 1 && s.ends_with('/') {
                s.pop();
            }
            Cow::Owned(s)
        }
    }
}

/// Normalize path string cleanly for comparison on POSIX.
pub fn normalize_cmp_path(path: &Path) -> String {
    normalize_cmp_path_cow(path).into_owned()
}

/// Check if `path` is a symlink (`lstat` never follows symlinks).
pub fn is_symlink_or_reparse_point(path: &Path) -> bool {
    with_c_path(path, |c_path| {
        // SAFETY: `c_path` is NUL-terminated; `libc::lstat` does not follow symlinks.
        let mut st: libc::stat = unsafe { core::mem::zeroed() };
        unsafe {
            libc::lstat(c_path.as_ptr(), &mut st) == 0
                && (st.st_mode & libc::S_IFMT) == libc::S_IFLNK
        }
    })
    .unwrap_or(false)
}

/// Check if `path` is busy/locked via `O_RDWR | O_NOFOLLOW` + POSIX `F_SETLK` probe.
pub fn is_file_locked(path: &Path) -> bool {
    let Some(res) = with_c_path(path, |c_path| {
        // SAFETY: `c_path` is null-terminated; descriptor closed before return.
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_NOFOLLOW) };
        if fd == -1 {
            let err = std::io::Error::last_os_error().raw_os_error();
            return matches!(err, Some(libc::ETXTBSY | libc::EACCES));
        }
        // SAFETY: Zeroed flock struct with F_WRLCK and SEEK_SET matching POSIX fcntl contract.
        let mut fl: libc::flock = unsafe { core::mem::zeroed() };
        fl.l_type = libc::F_WRLCK as i16;
        fl.l_whence = libc::SEEK_SET as i16;
        let rc = unsafe { libc::fcntl(fd, libc::F_SETLK, &fl) };
        let errno = std::io::Error::last_os_error().raw_os_error();
        unsafe {
            libc::close(fd);
        }
        rc == -1 && matches!(errno, Some(libc::EACCES | libc::EAGAIN))
    }) else {
        return true;
    };
    res
}

/// Reject dangerous Linux system directories and user home/document folders.
pub fn is_forbidden_os_root(canon_path: &Path) -> bool {
    let s = normalize_cmp_path_cow(canon_path);
    if matches!(
        s.as_ref(),
        "" | "/"
            | "/home"
            | "/root"
            | "/etc"
            | "/bin"
            | "/sbin"
            | "/usr"
            | "/var"
            | "/lib"
            | "/lib64"
            | "/boot"
            | "/dev"
            | "/proc"
            | "/sys"
            | "/run"
            | "/snap"
    ) {
        return true;
    }

    if let Some(home) = std::env::var_os("HOME") {
        let home_path = Path::new(&home);
        let home_norm = normalize_cmp_path_cow(home_path);
        if !home_norm.is_empty()
            && let Some(suffix) = s.as_ref().strip_prefix(home_norm.as_ref())
        {
            return matches!(
                suffix,
                "" | "/Desktop" | "/Documents" | "/Pictures" | "/Downloads" | "/Videos" | "/Music"
            );
        }
    }
    false
}

/// Resolve CLI-parity Linux Quick Cleaner roots `(target_id, label, root_dir, risk_level)`.
pub fn quick_clean_targets() -> Vec<(&'static str, &'static str, PathBuf, u32)> {
    let mut list = Vec::new();
    let user_tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    list.push(("user_temp", "User Temp", user_tmp, JC_RISK_LOW));

    let var_tmp = PathBuf::from("/var/tmp");
    if var_tmp.is_dir() {
        list.push(("var_tmp", "Var Temp", var_tmp, JC_RISK_LOW));
    }

    let thumb_dir = std::env::var_os("XDG_CACHE_HOME")
        .map(|d| PathBuf::from(d).join("thumbnails"))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache").join("thumbnails"))
        });
    if let Some(td) = thumb_dir
        && td.is_dir()
    {
        list.push(("thumb_cache", "Thumbnail Cache", td, JC_RISK_LOW));
    }
    list
}
