//! Platform-neutral snapshot, hardware inventory, and live telemetry dispatchers.

use jc_abi::types::*;

/// Capture real-time system snapshot (CPU, RAM, commit/pagefile, process/thread, fixed disks).
pub fn capture_system_snapshot(out: &mut jc_system_snapshot_t) -> JcStatus {
    #[cfg(windows)]
    let ok = jc_platform_windows::monitor::capture_system_snapshot(out);
    #[cfg(target_os = "linux")]
    let ok = jc_platform_linux::monitor::capture_system_snapshot(out);
    #[cfg(not(any(windows, target_os = "linux")))]
    let ok = {
        let _ = out;
        false
    };
    if ok { JC_OK } else { JC_ERROR_INTERNAL }
}

/// Capture host hardware inventory (device name, CPU model/cores, RAM, primary GPU, OS).
pub fn capture_hardware_info(out: &mut jc_hardware_info_t) -> JcStatus {
    #[cfg(windows)]
    let ok = jc_platform_windows::monitor::capture_hardware_info(out);
    #[cfg(target_os = "linux")]
    let ok = jc_platform_linux::monitor::capture_hardware_info(out);
    #[cfg(not(any(windows, target_os = "linux")))]
    let ok = {
        let _ = out;
        false
    };
    if ok { JC_OK } else { JC_ERROR_INTERNAL }
}

/// Capture live device telemetry (GPU %, ACPI/thermal zone temp, Disk/Network I/O throughput).
pub fn capture_device_telemetry(out: &mut jc_device_telemetry_t) -> JcStatus {
    #[cfg(windows)]
    let ok = jc_platform_windows::monitor::capture_device_telemetry(out);
    #[cfg(target_os = "linux")]
    let ok = jc_platform_linux::monitor::capture_device_telemetry(out);
    #[cfg(not(any(windows, target_os = "linux")))]
    let ok = {
        let _ = out;
        false
    };
    if ok { JC_OK } else { JC_ERROR_INTERNAL }
}
