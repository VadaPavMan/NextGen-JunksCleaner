//! Linux platform adapters for host capabilities, /proc & /sys monitoring,
//! memory visibility, XDG Trash / disk operations, and capability stubs.

#[cfg(target_os = "linux")]
pub mod disk;
#[cfg(target_os = "linux")]
pub mod fs_ops;
#[cfg(target_os = "linux")]
pub mod host;
#[cfg(target_os = "linux")]
pub mod memory;
#[cfg(target_os = "linux")]
pub mod monitor;
#[cfg(target_os = "linux")]
pub mod network;
#[cfg(target_os = "linux")]
pub mod uninstaller;

#[cfg(target_os = "linux")]
pub use host::collect_host_info;
