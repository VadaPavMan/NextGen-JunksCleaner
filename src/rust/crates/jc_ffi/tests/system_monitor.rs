use core::ffi::CStr;
use core::mem::{MaybeUninit, size_of};
use core::ptr;
use jc_abi::types::*;
use junkscleaner_native::*;

#[test]
fn system_snapshot_and_contract_validation() {
    unsafe {
        assert_eq!(
            jc_get_system_snapshot(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        let mut bad_sz: jc_system_snapshot_t = MaybeUninit::zeroed().assume_init();
        bad_sz.struct_size = (size_of::<jc_system_snapshot_t>() - 8) as u32;
        bad_sz.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_get_system_snapshot(&mut bad_sz),
            JC_ERROR_INVALID_ARGUMENT
        );

        let mut bad_abi: jc_system_snapshot_t = MaybeUninit::zeroed().assume_init();
        bad_abi.struct_size = size_of::<jc_system_snapshot_t>() as u32;
        bad_abi.abi_version = 0x1234_5678;
        assert_eq!(jc_get_system_snapshot(&mut bad_abi), JC_ERROR_ABI_MISMATCH);

        let mut snap: jc_system_snapshot_t = MaybeUninit::zeroed().assume_init();
        snap.struct_size = size_of::<jc_system_snapshot_t>() as u32;
        snap.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_get_system_snapshot(&mut snap), JC_OK);

        assert!(snap.timestamp_ms > 0);
        assert_ne!(snap.validity_flags, JC_SNAPSHOT_VALID_NONE);
        assert_ne!(snap.validity_flags & JC_SNAPSHOT_VALID_CPU_CORES, 0);
        assert!(snap.logical_cpu_cores >= 1);
        if (snap.validity_flags & JC_SNAPSHOT_VALID_CPU_USAGE) != 0 {
            assert!((0.0..=100.0).contains(&snap.cpu_usage_percent));
        }

        assert_ne!(snap.validity_flags & JC_SNAPSHOT_VALID_MEM_TOTAL, 0);
        assert_ne!(snap.validity_flags & JC_SNAPSHOT_VALID_MEM_AVAILABLE, 0);
        assert_ne!(snap.validity_flags & JC_SNAPSHOT_VALID_MEM_USED, 0);
        assert!(snap.memory_total_bytes > 0);
        assert!(snap.memory_available_bytes > 0);
        assert!(snap.memory_used_bytes > 0);

        assert_ne!(snap.validity_flags & JC_SNAPSHOT_VALID_PRIMARY_DISK, 0);
        assert!(snap.disk_count >= 1);
        for d in snap.disks.iter().take(snap.disk_count as usize) {
            let mp = CStr::from_ptr(d.mount_point.as_ptr()).to_str().unwrap();
            assert!(!mp.is_empty());
            assert!(d.total_bytes > 0);
        }
    }
}

#[test]
fn hardware_info_and_device_telemetry_contracts() {
    unsafe {
        assert_eq!(
            jc_get_hardware_info(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        let mut hw: jc_hardware_info_t = MaybeUninit::zeroed().assume_init();
        hw.struct_size = size_of::<jc_hardware_info_t>() as u32;
        hw.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_get_hardware_info(&mut hw), JC_OK);
        assert!(hw.cpu_logical_threads >= 1);
        assert!(hw.total_memory_bytes > 0);
        assert!(
            !CStr::from_ptr(hw.device_name.as_ptr())
                .to_str()
                .unwrap()
                .is_empty()
        );
        assert!(
            !CStr::from_ptr(hw.cpu_name.as_ptr())
                .to_str()
                .unwrap()
                .is_empty()
        );
        assert!(
            !CStr::from_ptr(hw.os_display.as_ptr())
                .to_str()
                .unwrap()
                .is_empty()
        );

        assert_eq!(
            jc_get_device_telemetry(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        let mut tel: jc_device_telemetry_t = MaybeUninit::zeroed().assume_init();
        tel.struct_size = size_of::<jc_device_telemetry_t>() as u32;
        tel.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_get_device_telemetry(&mut tel), JC_OK);
        if (tel.validity_flags & JC_TELEM_VALID_GPU) != 0 {
            assert!((0.0..=100.0).contains(&tel.gpu_usage_percent));
        }
    }
}
