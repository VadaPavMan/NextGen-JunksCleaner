use core::ffi::c_char;
use core::mem::{align_of, offset_of, size_of};
use jc_abi::types::*;
use jc_abi::{copy_cstr, ffi_guard, jc_status_to_cstr};

#[test]
fn c_abi_struct_sizes_and_alignments_match_gcc_header() {
    assert_eq!(
        (
            size_of::<jc_version_info_t>(),
            align_of::<jc_version_info_t>()
        ),
        (24, 4)
    );
    assert_eq!(
        (
            size_of::<jc_capabilities_t>(),
            align_of::<jc_capabilities_t>()
        ),
        (96, 8)
    );
    assert_eq!(
        (size_of::<jc_disk_info_t>(), align_of::<jc_disk_info_t>()),
        (56, 8)
    );
    assert_eq!(
        (
            size_of::<jc_system_snapshot_t>(),
            align_of::<jc_system_snapshot_t>()
        ),
        (568, 8)
    );
    assert_eq!(offset_of!(jc_system_snapshot_t, cpu_usage_percent), 24);
    assert_eq!(offset_of!(jc_system_snapshot_t, disks), 120);

    assert_eq!(
        (
            size_of::<jc_cleanup_item_t>(),
            align_of::<jc_cleanup_item_t>()
        ),
        (576, 8)
    );
    assert_eq!(offset_of!(jc_cleanup_item_t, size_bytes), 552);
    assert_eq!(
        (
            size_of::<jc_scan_options_t>(),
            align_of::<jc_scan_options_t>()
        ),
        (24, 8)
    );
    assert_eq!(
        (
            size_of::<jc_scan_result_t>(),
            align_of::<jc_scan_result_t>()
        ),
        (40, 8)
    );
    assert_eq!(offset_of!(jc_scan_result_t, items), 32);
    assert_eq!(
        (
            size_of::<jc_cleanup_options_t>(),
            align_of::<jc_cleanup_options_t>()
        ),
        (40, 8)
    );
    assert_eq!(offset_of!(jc_cleanup_options_t, items), 24);
    assert_eq!(
        (
            size_of::<jc_cleanup_report_t>(),
            align_of::<jc_cleanup_report_t>()
        ),
        (64, 8)
    );

    assert_eq!(
        (
            size_of::<jc_memory_clean_params_t>(),
            align_of::<jc_memory_clean_params_t>()
        ),
        (16, 4)
    );
    assert_eq!(
        (
            size_of::<jc_memory_clean_result_t>(),
            align_of::<jc_memory_clean_result_t>()
        ),
        (56, 8)
    );
    assert_eq!(
        (
            size_of::<jc_memory_details_t>(),
            align_of::<jc_memory_details_t>()
        ),
        (120, 8)
    );
    assert_eq!(offset_of!(jc_memory_details_t, physical_total_bytes), 32);
    assert_eq!(
        (
            size_of::<jc_memory_op_report_t>(),
            align_of::<jc_memory_op_report_t>()
        ),
        (216, 8)
    );
    assert_eq!(offset_of!(jc_memory_op_report_t, duration_ms), 16);
    assert_eq!(offset_of!(jc_memory_op_report_t, message), 56);
    assert_eq!(
        (
            size_of::<jc_memory_clean_ex_params_t>(),
            align_of::<jc_memory_clean_ex_params_t>()
        ),
        (32, 8)
    );
    assert_eq!(
        offset_of!(jc_memory_clean_ex_params_t, excluded_process_names),
        16
    );
    assert_eq!(
        (
            size_of::<jc_memory_clean_ex_result_t>(),
            align_of::<jc_memory_clean_ex_result_t>()
        ),
        (2008, 8)
    );
    assert_eq!(offset_of!(jc_memory_clean_ex_result_t, op_reports), 280);

    assert_eq!(
        (
            size_of::<jc_installed_app_t>(),
            align_of::<jc_installed_app_t>()
        ),
        (3776, 8)
    );
    assert_eq!(offset_of!(jc_installed_app_t, estimated_size_bytes), 3744);
    assert_eq!(
        (size_of::<jc_app_icon_t>(), align_of::<jc_app_icon_t>()),
        (4120, 4)
    );
    assert_eq!(offset_of!(jc_app_icon_t, rgba_pixels), 24);
    assert_eq!(
        (
            size_of::<jc_app_list_options_t>(),
            align_of::<jc_app_list_options_t>()
        ),
        (24, 8)
    );
    assert_eq!(offset_of!(jc_app_list_options_t, test_root_override), 16);
    assert_eq!(
        (
            size_of::<jc_app_list_result_t>(),
            align_of::<jc_app_list_result_t>()
        ),
        (24, 8)
    );
    assert_eq!(
        (
            size_of::<jc_uninstall_options_t>(),
            align_of::<jc_uninstall_options_t>()
        ),
        (40, 8)
    );
    assert_eq!(offset_of!(jc_uninstall_options_t, cancel_token), 32);
    assert_eq!(
        (
            size_of::<jc_uninstall_result_t>(),
            align_of::<jc_uninstall_result_t>()
        ),
        (296, 8)
    );
    assert_eq!(offset_of!(jc_uninstall_result_t, duration_ms), 32);

    assert_eq!(
        (
            size_of::<jc_leftover_item_t>(),
            align_of::<jc_leftover_item_t>()
        ),
        (1056, 8)
    );
    assert_eq!(offset_of!(jc_leftover_item_t, size_bytes), 1040);
    assert_eq!(
        (
            size_of::<jc_leftover_scan_options_t>(),
            align_of::<jc_leftover_scan_options_t>()
        ),
        (56, 8)
    );
    assert_eq!(offset_of!(jc_leftover_scan_options_t, max_depth), 40);
    assert_eq!(
        (
            size_of::<jc_leftover_scan_result_t>(),
            align_of::<jc_leftover_scan_result_t>()
        ),
        (32, 8)
    );
    assert_eq!(offset_of!(jc_leftover_scan_result_t, items), 24);
    assert_eq!(
        (
            size_of::<jc_leftover_clean_options_t>(),
            align_of::<jc_leftover_clean_options_t>()
        ),
        (40, 8)
    );

    assert_eq!(
        (
            size_of::<jc_registry_leftover_item_t>(),
            align_of::<jc_registry_leftover_item_t>()
        ),
        (904, 4)
    );
    assert_eq!(
        (
            size_of::<jc_registry_scan_options_t>(),
            align_of::<jc_registry_scan_options_t>()
        ),
        (72, 8)
    );
    assert_eq!(
        (
            size_of::<jc_registry_scan_result_t>(),
            align_of::<jc_registry_scan_result_t>()
        ),
        (24, 8)
    );
    assert_eq!(
        (
            size_of::<jc_registry_clean_options_t>(),
            align_of::<jc_registry_clean_options_t>()
        ),
        (40, 8)
    );

    assert_eq!(
        (
            size_of::<jc_hardware_info_t>(),
            align_of::<jc_hardware_info_t>()
        ),
        (536, 8)
    );
    assert_eq!(offset_of!(jc_hardware_info_t, total_memory_bytes), 16);
    assert_eq!(
        (
            size_of::<jc_device_telemetry_t>(),
            align_of::<jc_device_telemetry_t>()
        ),
        (128, 8)
    );
    assert_eq!(offset_of!(jc_device_telemetry_t, gpu_usage_percent), 16);
    assert_eq!(offset_of!(jc_device_telemetry_t, net_adapter_label), 64);

    assert_eq!(
        (
            size_of::<jc_volume_info_t>(),
            align_of::<jc_volume_info_t>()
        ),
        (328, 8)
    );
    assert_eq!(offset_of!(jc_volume_info_t, total_bytes), 288);
    assert_eq!(
        (
            size_of::<jc_volume_list_result_t>(),
            align_of::<jc_volume_list_result_t>()
        ),
        (24, 8)
    );
    assert_eq!(
        (
            size_of::<jc_deep_target_info_t>(),
            align_of::<jc_deep_target_info_t>()
        ),
        (960, 4)
    );
    assert_eq!(offset_of!(jc_deep_target_info_t, risk_level), 936);
    assert_eq!(
        (
            size_of::<jc_deep_target_list_result_t>(),
            align_of::<jc_deep_target_list_result_t>()
        ),
        (24, 8)
    );
    assert_eq!(
        (
            size_of::<jc_deep_scan_options_t>(),
            align_of::<jc_deep_scan_options_t>()
        ),
        (72, 8)
    );
    assert_eq!(offset_of!(jc_deep_scan_options_t, min_age_seconds), 24);
    assert_eq!(offset_of!(jc_deep_scan_options_t, progress_cb), 56);
    assert_eq!(
        (
            size_of::<jc_deep_cleanup_item_t>(),
            align_of::<jc_deep_cleanup_item_t>()
        ),
        (1400, 8)
    );
    assert_eq!(offset_of!(jc_deep_cleanup_item_t, size_bytes), 1368);
    assert_eq!(
        (
            size_of::<jc_deep_scan_result_t>(),
            align_of::<jc_deep_scan_result_t>()
        ),
        (48, 8)
    );
    assert_eq!(
        (
            size_of::<jc_deep_clean_options_t>(),
            align_of::<jc_deep_clean_options_t>()
        ),
        (56, 8)
    );
    assert_eq!(offset_of!(jc_deep_clean_options_t, items), 40);
    assert_eq!(
        (
            size_of::<jc_large_file_scan_options_t>(),
            align_of::<jc_large_file_scan_options_t>()
        ),
        (64, 8)
    );
    assert_eq!(
        (
            size_of::<jc_large_file_item_t>(),
            align_of::<jc_large_file_item_t>()
        ),
        (1400, 8)
    );
    assert_eq!(offset_of!(jc_large_file_item_t, size_bytes), 1368);
    assert_eq!(
        (
            size_of::<jc_large_file_scan_result_t>(),
            align_of::<jc_large_file_scan_result_t>()
        ),
        (56, 8)
    );
    assert_eq!(
        (
            size_of::<jc_duplicate_scan_options_t>(),
            align_of::<jc_duplicate_scan_options_t>()
        ),
        (72, 8)
    );
    assert_eq!(offset_of!(jc_duplicate_scan_options_t, max_groups), 40);
    assert_eq!(
        (
            size_of::<jc_duplicate_item_t>(),
            align_of::<jc_duplicate_item_t>()
        ),
        (1432, 8)
    );
    assert_eq!(offset_of!(jc_duplicate_item_t, size_bytes), 1400);
    assert_eq!(offset_of!(jc_duplicate_item_t, group_id), 1416);
    assert_eq!(
        (
            size_of::<jc_duplicate_scan_result_t>(),
            align_of::<jc_duplicate_scan_result_t>()
        ),
        (64, 8)
    );
    assert_eq!(
        (
            size_of::<jc_path_clean_item_t>(),
            align_of::<jc_path_clean_item_t>()
        ),
        (536, 8)
    );
    assert_eq!(
        (
            size_of::<jc_path_clean_options_t>(),
            align_of::<jc_path_clean_options_t>()
        ),
        (56, 8)
    );
    assert_eq!(
        (
            size_of::<jc_space_analysis_options_t>(),
            align_of::<jc_space_analysis_options_t>()
        ),
        (56, 8)
    );
    assert_eq!(offset_of!(jc_space_analysis_options_t, max_depth), 16);
    assert_eq!(
        (size_of::<jc_space_node_t>(), align_of::<jc_space_node_t>()),
        (1352, 8)
    );
    assert_eq!(offset_of!(jc_space_node_t, size_bytes), 1320);
    assert_eq!(offset_of!(jc_space_node_t, percent_of_root), 1344);
    assert_eq!(
        (
            size_of::<jc_space_category_t>(),
            align_of::<jc_space_category_t>()
        ),
        (56, 8)
    );
    assert_eq!(offset_of!(jc_space_category_t, size_bytes), 32);
    assert_eq!(
        (
            size_of::<jc_space_analysis_result_t>(),
            align_of::<jc_space_analysis_result_t>()
        ),
        (624, 8)
    );
    assert_eq!(
        offset_of!(jc_space_analysis_result_t, volume_total_bytes),
        528
    );
    assert_eq!(offset_of!(jc_space_analysis_result_t, nodes), 608);
}

#[test]
fn copy_cstr_never_splits_utf8_and_null_terminates() {
    let mut buf = [1 as c_char; 6];
    // "a" (1B) + "🚀" (4B) = 5B fits in 6-byte buffer with trailing null
    copy_cstr(&mut buf, "a\u{1F680}Z");
    assert_eq!(buf[0], b'a' as c_char);
    assert_eq!(buf[5], 0);

    // 5-byte buffer leaves only 4 bytes payload -> drops "🚀" rather than splitting it
    let mut small = [1 as c_char; 5];
    copy_cstr(&mut small, "a\u{1F680}");
    assert_eq!(small[0], b'a' as c_char);
    assert_eq!(small[1], 0);
}

#[test]
fn ffi_guard_catches_panics_and_status_strings_match() {
    let st = ffi_guard(|| panic!("simulated panic across FFI"));
    assert_eq!(st, JC_ERROR_INTERNAL);
    assert_eq!(jc_status_to_cstr(JC_OK).to_str().unwrap(), "Success");
    assert_eq!(
        jc_status_to_cstr(999).to_str().unwrap(),
        "Unknown status code"
    );
}
