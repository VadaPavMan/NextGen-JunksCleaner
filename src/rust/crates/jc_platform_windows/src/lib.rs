//! Windows platform adapters for host capabilities, monitoring, memory management,
//! disk cleanup/analysis, and application uninstallers.

#[cfg(windows)]
pub mod disk;
#[cfg(windows)]
pub mod fs_ops;
#[cfg(windows)]
pub mod host;
#[cfg(windows)]
pub mod memory;
#[cfg(windows)]
pub mod monitor;
#[cfg(windows)]
pub mod network;
#[cfg(windows)]
pub mod uninstaller;

#[cfg(windows)]
pub use host::collect_host_info;
