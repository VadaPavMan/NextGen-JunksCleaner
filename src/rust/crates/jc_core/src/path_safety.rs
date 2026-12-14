//! Cross-platform path safety invariants: canonical containment, symlink/reparse
//! rejection, relative traversal prevention, lock probing, and OS root guards.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(windows)]
use jc_platform_windows::fs_ops as plat_fs;

#[cfg(target_os = "linux")]
use jc_platform_linux::fs_ops as plat_fs;

#[cfg(not(any(windows, target_os = "linux")))]
mod plat_fs {
    use std::path::{Path, PathBuf};
    pub fn normalize_cmp_path(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }
    pub fn is_symlink_or_reparse_point(_p: &Path) -> bool {
        false
    }
    pub fn is_file_locked(_p: &Path) -> bool {
        true
    }
    pub fn is_forbidden_os_root(_p: &Path) -> bool {
        true
    }
    pub fn quick_clean_targets() -> Vec<(&'static str, &'static str, PathBuf, u32)> {
        Vec::new()
    }
}

/// Normalize path string across platform differences (strips `\\?\` and normalizes case on Windows).
pub fn normalize_cmp_path(path: &Path) -> String {
    plat_fs::normalize_cmp_path(path)
}

/// Returns `true` if `path` is a symbolic link or Windows reparse point (junction/mount).
pub fn is_symlink_or_reparse_point(path: &Path) -> bool {
    plat_fs::is_symlink_or_reparse_point(path)
}

/// Returns `true` if `path` is locked by another process or inaccessible (no symlink following).
pub fn is_file_locked(path: &Path) -> bool {
    plat_fs::is_file_locked(path)
}

/// Resolve CLI-parity allow-listed Quick Junk Cleaner targets for the current host OS.
pub fn platform_quick_clean_targets() -> Vec<(&'static str, &'static str, PathBuf, u32)> {
    plat_fs::quick_clean_targets()
}

/// Equivalent to C++17 `std::filesystem::weakly_canonical`: canonicalizes the deepest
/// existing ancestor (resolving symlinks) and lexically appends non-existent components.
pub fn weakly_canonical(path: &Path) -> io::Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty path"));
    }
    if fs::symlink_metadata(path).is_ok() {
        return fs::canonicalize(path);
    }

    let mut cur = path.to_path_buf();
    let mut suffix: VecDeque<std::ffi::OsString> = VecDeque::new();
    loop {
        if fs::symlink_metadata(&cur).is_ok() {
            let mut resolved = fs::canonicalize(&cur)?;
            for seg in suffix {
                if seg == "." {
                    continue;
                } else if seg == ".." {
                    resolved.pop();
                } else {
                    resolved.push(seg);
                }
            }
            return Ok(resolved);
        }
        match cur.file_name().map(|s| s.to_os_string()) {
            Some(name) => {
                suffix.push_front(name);
                if !cur.pop() {
                    break;
                }
            }
            None => break,
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no existing ancestor directory",
    ))
}

/// Verify `root` is safe to register as a cleanup target root (never drive root, OS core, or home).
pub fn is_safe_cleanup_root(root: &Path) -> bool {
    if root.as_os_str().is_empty() || is_symlink_or_reparse_point(root) {
        return false;
    }
    let Ok(canon) = weakly_canonical(root) else {
        return false;
    };
    if canon.parent().is_none() {
        return false;
    }
    !plat_fs::is_forbidden_os_root(&canon)
}

/// Validate a caller-supplied relative path string: rejects empty, NUL bytes, drive prefixes,
/// leading slashes, or `..` traversal components.
pub fn validate_relative_path(rel: &str) -> Option<PathBuf> {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || (rel.len() >= 2 && rel.as_bytes()[1] == b':')
    {
        return None;
    }

    let mut out = PathBuf::new();
    let mut has_normal = false;
    // Normalize Windows separators as component boundaries uniformly on all OSes so
    // an adversarial `..\secret` string cannot slip through even on POSIX.
    for raw_part in rel.split(['/', '\\']) {
        if raw_part.is_empty() || raw_part == "." {
            continue;
        }
        if raw_part == ".." {
            return None;
        }
        for comp in Path::new(raw_part).components() {
            match comp {
                Component::Normal(s) => {
                    if s == ".." {
                        return None;
                    }
                    has_normal = true;
                    out.push(s);
                }
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            }
        }
    }
    if has_normal { Some(out) } else { None }
}

/// Verify canonical `candidate` lies strictly beneath `approved_root` (not equal to root itself).
pub fn is_contained_within_root(candidate: &Path, approved_root: &Path) -> bool {
    if candidate.as_os_str().is_empty() || approved_root.as_os_str().is_empty() {
        return false;
    }
    let Ok(canon_root) = weakly_canonical(approved_root) else {
        return false;
    };
    let Ok(canon_cand) = weakly_canonical(candidate) else {
        return false;
    };
    is_canon_prefix_strict(&canon_cand, &canon_root)
}

/// Compare two canonicalized paths checking `canon_cand` is strictly a descendant of `canon_root`.
pub fn is_canon_prefix_strict(canon_cand: &Path, canon_root: &Path) -> bool {
    let c = normalize_cmp_path(canon_cand);
    let r = normalize_cmp_path(canon_root);
    if c.len() <= r.len() || !c.starts_with(&r) {
        return false;
    }
    if r == "/" {
        return true;
    }
    matches!(c.as_bytes().get(r.len()), Some(b'/' | b'\\'))
}

/// Check that no intermediate parent component inside `root` is a symlink/reparse point.
pub fn has_reparse_ancestor_inside(candidate: &Path, root: &Path) -> bool {
    let Ok(rel) = candidate.strip_prefix(root) else {
        return true;
    };
    let mut cur = root.to_path_buf();
    let mut parts = rel.components().peekable();
    while let Some(comp) = parts.next() {
        let Component::Normal(seg) = comp else {
            return true;
        };
        cur.push(seg);
        if parts.peek().is_some() && is_symlink_or_reparse_point(&cur) {
            return true;
        }
    }
    false
}

/// Policy filter protecting databases, active locks, OS boot/hive files, and Windows metadata.
pub fn is_excluded_junk_filename(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "desktop.ini"
            | "thumbs.db"
            | "layout.ini"
            | "ntuser.dat"
            | "usrclass.dat"
            | "index.dat"
            | "container.dat"
    ) {
        return true;
    }
    for ext in [".db", ".sqlite", ".sqlite3", ".ldb", ".lock", ".wal"] {
        if lower.ends_with(ext) {
            return true;
        }
    }
    false
}

/// On Linux `/tmp` & `/var/tmp`, protect live desktop/SSH/systemd IPC sockets and folders.
pub fn is_linux_runtime_protected_name(name: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let lower = name.to_ascii_lowercase();
        lower.starts_with("ssh-")
            || lower.starts_with("dbus-")
            || lower.starts_with("systemd-")
            || lower.starts_with(".x")
            || lower.starts_with(".ice")
            || lower.starts_with(".font-unix")
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = name;
        false
    }
}
