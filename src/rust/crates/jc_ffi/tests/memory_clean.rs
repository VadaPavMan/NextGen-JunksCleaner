#[cfg(windows)]
use core::ffi::{CStr, c_char};
use core::mem::{MaybeUninit, size_of};
use core::ptr;
use jc_abi::types::*;
use junkscleaner_native::*;

#[test]
fn memory_clean_validation_and_details_contract() {
    unsafe {
        // 1. Null parameters / outputs
        let mut res: jc_memory_clean_result_t = MaybeUninit::zeroed().assume_init();
        res.struct_size = size_of::<jc_memory_clean_result_t>() as u32;
        res.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_memory_clean(ptr::null(), &mut res),
            JC_ERROR_INVALID_ARGUMENT
        );

        let params = jc_memory_clean_params_t {
            struct_size: size_of::<jc_memory_clean_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_WORKING_SETS,
            reserved: 0,
        };
        assert_eq!(
            jc_execute_memory_clean(&params, ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        // 2. Bad struct_size
        let mut bad_params = params;
        bad_params.struct_size -= 4;
        assert_eq!(
            jc_execute_memory_clean(&bad_params, &mut res),
            JC_ERROR_INVALID_ARGUMENT
        );

        let mut bad_res = res;
        bad_res.struct_size -= 4;
        assert_eq!(
            jc_execute_memory_clean(&params, &mut bad_res),
            JC_ERROR_INVALID_ARGUMENT
        );

        // 3. Bad ABI version
        let mut abi_bad = params;
        abi_bad.abi_version = 0xDEAD_BEEF;
        assert_eq!(
            jc_execute_memory_clean(&abi_bad, &mut res),
            JC_ERROR_ABI_MISMATCH
        );

        // 4. Empty operation mask
        let empty_params = jc_memory_clean_params_t {
            struct_size: size_of::<jc_memory_clean_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_NONE,
            reserved: 0,
        };
        assert_eq!(
            jc_execute_memory_clean(&empty_params, &mut res),
            JC_ERROR_INVALID_ARGUMENT
        );

        // 5. Detailed snapshot validation + read
        assert_eq!(
            jc_get_memory_details(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        let mut details: jc_memory_details_t = MaybeUninit::zeroed().assume_init();
        details.struct_size = (size_of::<jc_memory_details_t>() - 4) as u32;
        details.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_get_memory_details(&mut details),
            JC_ERROR_INVALID_ARGUMENT
        );

        details.struct_size = size_of::<jc_memory_details_t>() as u32;
        details.abi_version = 0x1234_5678;
        assert_eq!(jc_get_memory_details(&mut details), JC_ERROR_ABI_MISMATCH);

        details.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_get_memory_details(&mut details), JC_OK);
        assert_ne!(details.validity_flags & JC_MEM_DETAIL_VALID_PHYS, 0);
        assert!(details.physical_total_bytes > 0);
        assert!(details.physical_available_bytes > 0);
        assert!(details.memory_load_percent <= 100);

        // 6. Extended op parameter validation
        let bad_ex = jc_memory_clean_ex_params_t {
            struct_size: size_of::<jc_memory_clean_ex_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_WORKING_SETS,
            exclusion_count: 2,
            excluded_process_names: ptr::null(),
            trim_own_working_set: 0,
            reserved: 0,
        };
        let mut ex_res: jc_memory_clean_ex_result_t = MaybeUninit::zeroed().assume_init();
        ex_res.struct_size = size_of::<jc_memory_clean_ex_result_t>() as u32;
        ex_res.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_execute_memory_operations(&bad_ex, &mut ex_res),
            JC_ERROR_INVALID_ARGUMENT
        );
    }
}

#[cfg(windows)]
#[test]
fn windows_memory_clean_and_winmem_parity_order() {
    unsafe {
        // Basic working-set clean
        let params = jc_memory_clean_params_t {
            struct_size: size_of::<jc_memory_clean_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_WORKING_SETS,
            reserved: 0,
        };
        let mut res: jc_memory_clean_result_t = MaybeUninit::zeroed().assume_init();
        res.struct_size = size_of::<jc_memory_clean_result_t>() as u32;
        res.abi_version = JC_CURRENT_ABI_VERSION;
        let st = jc_execute_memory_clean(&params, &mut res);
        assert!(
            st == JC_OK || st == JC_ERROR_PARTIAL_SUCCESS || st == JC_ERROR_PERMISSION_DENIED,
            "unexpected status {st}"
        );
        assert_ne!(res.operations_attempted & JC_MEM_OP_WORKING_SETS, 0);
        assert!(res.before_used_bytes > 0);
        assert!(res.after_used_bytes > 0);
        if st == JC_OK {
            assert!(res.processes_trimmed > 0);
        }

        // Exclusions working-set trim check
        let exclusions: [*const c_char; 3] = [
            c"System".as_ptr(),
            c"svchost.exe".as_ptr(),
            c"explorer.exe".as_ptr(),
        ];
        let ex_params = jc_memory_clean_ex_params_t {
            struct_size: size_of::<jc_memory_clean_ex_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_WORKING_SETS,
            exclusion_count: exclusions.len() as u32,
            excluded_process_names: exclusions.as_ptr(),
            trim_own_working_set: 0,
            reserved: 0,
        };
        let mut ex_res: jc_memory_clean_ex_result_t = MaybeUninit::zeroed().assume_init();
        ex_res.struct_size = size_of::<jc_memory_clean_ex_result_t>() as u32;
        ex_res.abi_version = JC_CURRENT_ABI_VERSION;
        let ex_st = jc_execute_memory_operations(&ex_params, &mut ex_res);
        assert!(ex_st == JC_OK || ex_st == JC_ERROR_PARTIAL_SUCCESS);
        assert_eq!(ex_res.op_report_count, 1);
        assert_eq!(ex_res.op_reports[0].operation_flag, JC_MEM_OP_WORKING_SETS);
        assert_eq!(ex_res.op_reports[0].op_status, JC_MEM_OP_STATUS_SUCCESS);
        assert!(ex_res.op_reports[0].items_processed > 0);
        let msg = CStr::from_ptr(ex_res.op_reports[0].message.as_ptr())
            .to_str()
            .unwrap();
        assert!(msg.contains("foreground/system protected"), "msg={msg}");

        // Exact WinMemoryCleaner 8-flag canonical execution order
        let full_mask = JC_MEM_OP_WORKING_SETS
            | JC_MEM_OP_SYSTEM_CACHE
            | JC_MEM_OP_MODIFIED_LIST
            | JC_MEM_OP_STANDBY_LIST
            | JC_MEM_OP_STANDBY_LOW_PRIORITY
            | JC_MEM_OP_COMBINED_LIST
            | JC_MEM_OP_REGISTRY_CACHE
            | JC_MEM_OP_MODIFIED_FILE_CACHE;
        let ord_params = jc_memory_clean_ex_params_t {
            struct_size: size_of::<jc_memory_clean_ex_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: full_mask,
            exclusion_count: exclusions.len() as u32,
            excluded_process_names: exclusions.as_ptr(),
            trim_own_working_set: 0,
            reserved: 0,
        };
        let mut ord_res: jc_memory_clean_ex_result_t = MaybeUninit::zeroed().assume_init();
        ord_res.struct_size = size_of::<jc_memory_clean_ex_result_t>() as u32;
        ord_res.abi_version = JC_CURRENT_ABI_VERSION;
        let ord_st = jc_execute_memory_operations(&ord_params, &mut ord_res);
        assert!(
            ord_st == JC_OK
                || ord_st == JC_ERROR_PARTIAL_SUCCESS
                || ord_st == JC_ERROR_PERMISSION_DENIED,
            "unexpected WinMemoryCleaner pass status {ord_st}"
        );
        assert_eq!(ord_res.op_report_count, 8);
        assert_eq!(ord_res.operations_attempted, full_mask);
        let expected_order = [
            JC_MEM_OP_WORKING_SETS,
            JC_MEM_OP_SYSTEM_CACHE,
            JC_MEM_OP_MODIFIED_LIST,
            JC_MEM_OP_STANDBY_LIST,
            JC_MEM_OP_STANDBY_LOW_PRIORITY,
            JC_MEM_OP_COMBINED_LIST,
            JC_MEM_OP_REGISTRY_CACHE,
            JC_MEM_OP_MODIFIED_FILE_CACHE,
        ];
        for (idx, expected) in expected_order.iter().enumerate() {
            assert_eq!(ord_res.op_reports[idx].operation_flag, *expected);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_memory_clean_and_unsupported_semantics() {
    unsafe {
        let sync_params = jc_memory_clean_params_t {
            struct_size: size_of::<jc_memory_clean_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_MODIFIED_LIST,
            reserved: 0,
        };
        let mut res: jc_memory_clean_result_t = MaybeUninit::zeroed().assume_init();
        res.struct_size = size_of::<jc_memory_clean_result_t>() as u32;
        res.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_execute_memory_clean(&sync_params, &mut res), JC_OK);
        assert_ne!(res.operations_attempted & JC_MEM_OP_MODIFIED_LIST, 0);

        let ws_params = jc_memory_clean_params_t {
            struct_size: size_of::<jc_memory_clean_params_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            operations_mask: JC_MEM_OP_WORKING_SETS,
            reserved: 0,
        };
        assert_eq!(
            jc_execute_memory_clean(&ws_params, &mut res),
            JC_ERROR_UNSUPPORTED
        );
    }
}
