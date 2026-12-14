//! Shared platform-neutral disk metadata & Deep Cleanup target descriptor models
//! used across platform adapters and `jc_core::disk_space`.

use std::path::PathBuf;

/// Normalized metadata for one directory entry yielded by a platform adapter.
#[derive(Clone, Debug, Default)]
pub struct DiskDirEntry {
    pub name: String,
    pub full_path: PathBuf,
    pub is_directory: bool,
    pub is_regular_file: bool,
    pub is_reparse_or_symlink: bool,
    pub is_read_only: bool,
    pub is_owned_by_current_user: bool,
    pub size_bytes: u64,
    pub last_modified_ms: u64,
    pub last_accessed_ms: u64,
    pub dev_id: u64,
    pub inode_id: u64,
    pub nlink: u64,
    pub has_identity: bool,
}

/// Platform-resolved Deep Cleanup target entry mapped to `jc_deep_target_info_t`.
#[derive(Clone, Debug)]
pub struct DeepTargetSpec {
    pub target_id: &'static str,
    pub category: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub roots: Vec<PathBuf>,
    pub allowed_filename_prefixes: &'static [&'static str],
    pub risk_level: u32,
    pub is_available: bool,
    pub requires_admin: bool,
    pub default_enabled: bool,
    pub is_browser_target: bool,
    pub browser_is_running: bool,
    pub is_virtual_recycle_bin: bool,
}

/// Platform-neutral stat probe result used for TOCTOU & safety checks before deletion.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileStatInfo {
    pub exists: bool,
    pub is_regular: bool,
    pub is_reparse_or_symlink: bool,
    pub size_bytes: u64,
    pub mtime_ms: u64,
}
