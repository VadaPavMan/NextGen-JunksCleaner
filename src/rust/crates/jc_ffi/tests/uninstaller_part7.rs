#[cfg(windows)]
use core::ffi::{CStr, c_char};
use core::mem::{MaybeUninit, size_of};
use core::ptr;
#[cfg(windows)]
use std::ffi::CString;
#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::PathBuf;

use jc_abi::types::*;
use junkscleaner_native::*;

#[cfg(windows)]
struct TempDirGuard(PathBuf);

#[cfg(windows)]
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let mut dir = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        dir.push(format!("{prefix}_{pid}_{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create isolated temp workspace");
        Self(dir)
    }
}

#[cfg(windows)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
fn cstr_buf_to_str(buf: &[c_char]) -> &str {
    // SAFETY: Native library guarantees NUL-terminated UTF-8 inside fixed char arrays.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_str()
        .unwrap_or("")
}

#[test]
fn uninstaller_part7_abi_guards() {
    unsafe {
        // List apps: null checks & wrong abi_version
        let mut list_res: *mut jc_app_list_result_t = ptr::null_mut();
        assert_eq!(
            jc_list_installed_apps(ptr::null(), &mut list_res),
            JC_ERROR_INVALID_ARGUMENT
        );

        let opts_bad_ver = jc_app_list_options_t {
            struct_size: size_of::<jc_app_list_options_t>() as u32,
            abi_version: 999,
            include_system_components: 0,
            calculate_missing_sizes: 0,
            test_root_override: ptr::null(),
        };
        assert_eq!(
            jc_list_installed_apps(&opts_bad_ver, &mut list_res),
            JC_ERROR_ABI_MISMATCH
        );
        assert_eq!(
            jc_list_installed_apps(&opts_bad_ver, ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        // Icon extraction: null out_icon invalid, empty/null icon_source returns JC_OK + has_icon=0
        assert_eq!(
            jc_extract_app_icon(c"dummy.exe".as_ptr(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        let mut icon: jc_app_icon_t = MaybeUninit::zeroed().assume_init();
        icon.struct_size = size_of::<jc_app_icon_t>() as u32;
        icon.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_extract_app_icon(ptr::null(), &mut icon), JC_OK);
        assert_eq!(icon.has_icon, 0);
        assert_eq!(icon.width, JC_APP_ICON_SIZE as u32);
        assert_eq!(icon.height, JC_APP_ICON_SIZE as u32);

        // Size estimation: null pointers rejected
        let mut sz: u64 = 123;
        assert_eq!(
            jc_estimate_app_size(ptr::null(), &mut sz),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_estimate_app_size(c"C:\\Temp".as_ptr(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        // Runner: empty cmd + pkg rejected
        let uopts_empty = jc_uninstall_options_t {
            struct_size: size_of::<jc_uninstall_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            uninstall_command: ptr::null(),
            package_full_name: ptr::null(),
            wait_for_children: 1,
            timeout_ms: 1000,
            cancel_token: ptr::null_mut(),
        };
        let mut ures: jc_uninstall_result_t = MaybeUninit::zeroed().assume_init();
        ures.struct_size = size_of::<jc_uninstall_result_t>() as u32;
        ures.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_run_app_uninstaller(&uopts_empty, &mut ures),
            JC_ERROR_INVALID_ARGUMENT
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn uninstaller_part7_linux_returns_explicit_unsupported() {
    unsafe {
        let opts = jc_app_list_options_t {
            struct_size: size_of::<jc_app_list_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            include_system_components: 0,
            calculate_missing_sizes: 0,
            test_root_override: ptr::null(),
        };
        let mut res: *mut jc_app_list_result_t = ptr::null_mut();
        assert_eq!(
            jc_list_installed_apps(&opts, &mut res),
            JC_ERROR_UNSUPPORTED
        );

        let mut icon: jc_app_icon_t = MaybeUninit::zeroed().assume_init();
        icon.struct_size = size_of::<jc_app_icon_t>() as u32;
        icon.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_extract_app_icon(c"/usr/bin/env".as_ptr(), &mut icon),
            JC_ERROR_UNSUPPORTED
        );

        let mut bytes: u64 = 0;
        assert_eq!(
            jc_estimate_app_size(c"/tmp".as_ptr(), &mut bytes),
            JC_ERROR_UNSUPPORTED
        );
    }
}

#[cfg(windows)]
#[test]
fn uninstaller_part7_fixtures_icon_size_and_runner() {
    let ws = TempDirGuard::new("jc_rust_uninst_p7");
    let fixture_dir = ws.0.join("fixtures");
    let install_dir = ws.0.join("SampleApp");
    let other_dir = ws.0.join("CanaryDir");
    fs::create_dir_all(&fixture_dir).unwrap();
    fs::create_dir_all(&install_dir).unwrap();
    fs::create_dir_all(&other_dir).unwrap();

    fs::write(install_dir.join("app.bin"), b"123456").unwrap();
    fs::write(other_dir.join("canary.txt"), b"keep_canary_1234").unwrap();

    let inst_str = install_dir.to_string_lossy().into_owned();
    let app32 = "DisplayName=Test Sample App\nPublisher=Acme Software\nDisplayVersion=1.0.1\nHive=HKLM32\nUninstallString=\"C:\\NonExistent\\uninst.exe\" /S\n";
    let app64 = format!(
        "DisplayName=Test Sample App\nPublisher=Acme Software\nDisplayVersion=1.0.1\nHive=HKLM64\nInstallLocation={inst_str}\nUninstallString=\"C:\\NonExistent\\uninst.exe\" /S\nQuietUninstallString=\"C:\\NonExistent\\uninst.exe\" /S\n"
    );
    let app_v2 = "DisplayName=Test Sample App\nPublisher=Acme Software\nDisplayVersion=2.0.0\nHive=HKLM64\nUninstallString=\"C:\\NonExistent\\uninst_v2.exe\" /S\n";
    let app_broken =
        "DisplayName=Broken Legacy Utility\nPublisher=Legacy Corp\nDisplayVersion=0.9\nHive=HKCU\n";
    let app_sys =
        "DisplayName=Hidden System Driver\nSystemComponent=1\nUninstallString=rundll32.exe\n";
    let app_upd =
        "DisplayName=Security Hotfix KB999\nReleaseType=Update\nUninstallString=rundll32.exe\n";
    let app_msi = "Subkey={11111111-2222-3333-4444-555555555555}\nDisplayName=Sample MSI Product\nPublisher=MSI Vendor\nWindowsInstaller=1\nInstallLocation=C:\\Windows\\System32\n";

    fs::write(fixture_dir.join("app_32.app"), app32).unwrap();
    fs::write(fixture_dir.join("app_64.app"), app64).unwrap();
    fs::write(fixture_dir.join("app_v2.app"), app_v2).unwrap();
    fs::write(fixture_dir.join("broken.app"), app_broken).unwrap();
    fs::write(fixture_dir.join("sys.app"), app_sys).unwrap();
    fs::write(fixture_dir.join("upd.ini"), app_upd).unwrap();
    fs::write(fixture_dir.join("msi.app"), app_msi).unwrap();

    let fix_c = CString::new(fixture_dir.to_string_lossy().as_bytes()).unwrap();
    unsafe {
        // 1. Fixture discovery (exclude system & update entries)
        let opts = jc_app_list_options_t {
            struct_size: size_of::<jc_app_list_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            include_system_components: 0,
            calculate_missing_sizes: 1,
            test_root_override: fix_c.as_ptr(),
        };
        let mut res: *mut jc_app_list_result_t = ptr::null_mut();
        assert_eq!(jc_list_installed_apps(&opts, &mut res), JC_OK);
        assert!(!res.is_null());
        let list = &*res;
        assert_eq!(list.app_count, 4);
        let apps = std::slice::from_raw_parts(list.apps, list.app_count as usize);

        let msi = apps
            .iter()
            .find(|a| cstr_buf_to_str(&a.display_name) == "Sample MSI Product")
            .expect("MSI fixture present");
        assert_eq!(msi.installer_type, JC_INSTALLER_MSI);
        assert_eq!(
            cstr_buf_to_str(&msi.product_code),
            "{11111111-2222-3333-4444-555555555555}"
        );
        assert!(
            cstr_buf_to_str(&msi.uninstall_string)
                .contains("/X{11111111-2222-3333-4444-555555555555}")
        );
        assert_eq!(msi.can_uninstall, 1);
        assert!(cstr_buf_to_str(&msi.install_location).is_empty());

        let v1 = apps
            .iter()
            .find(|a| {
                cstr_buf_to_str(&a.display_name) == "Test Sample App"
                    && cstr_buf_to_str(&a.display_version) == "1.0.1"
            })
            .expect("v1.0.1 present");
        assert_eq!(v1.hive, JC_HIVE_HKLM_64);
        assert_eq!(v1.has_quiet_uninstall, 1);
        assert_eq!(v1.can_uninstall, 1);
        assert!(v1.estimated_size_bytes >= 6);

        let v2 = apps
            .iter()
            .find(|a| {
                cstr_buf_to_str(&a.display_name) == "Test Sample App"
                    && cstr_buf_to_str(&a.display_version) == "2.0.0"
            })
            .expect("side-by-side v2.0.0 preserved");
        assert_eq!(v2.can_uninstall, 1);

        let broken = apps
            .iter()
            .find(|a| cstr_buf_to_str(&a.display_name) == "Broken Legacy Utility")
            .expect("broken app preserved");
        assert_eq!(broken.can_uninstall, 0);
        jc_free_app_list_result(res);

        // Including system components reveals all 6 non-duplicate fixtures
        let opts_all = jc_app_list_options_t {
            include_system_components: 1,
            ..opts
        };
        let mut res_all: *mut jc_app_list_result_t = ptr::null_mut();
        assert_eq!(jc_list_installed_apps(&opts_all, &mut res_all), JC_OK);
        assert_eq!((*res_all).app_count, 6);
        jc_free_app_list_result(res_all);

        // 2. Live Registry + MSI UserData enumeration smoke test
        let opts_live = jc_app_list_options_t {
            struct_size: size_of::<jc_app_list_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            include_system_components: 0,
            calculate_missing_sizes: 0,
            test_root_override: ptr::null(),
        };
        let mut res_live: *mut jc_app_list_result_t = ptr::null_mut();
        assert_eq!(jc_list_installed_apps(&opts_live, &mut res_live), JC_OK);
        assert!(!res_live.is_null());
        if (*res_live).app_count > 0 {
            let live_apps =
                std::slice::from_raw_parts((*res_live).apps, (*res_live).app_count as usize);
            for a in live_apps {
                assert!(
                    !cstr_buf_to_str(&a.install_location)
                        .eq_ignore_ascii_case("C:\\Windows\\System32")
                );
            }
        }
        jc_free_app_list_result(res_live);

        // 3. Icon extraction (shell32.dll,0, negative ID, and missing file)
        let mut icon: jc_app_icon_t = MaybeUninit::zeroed().assume_init();
        icon.struct_size = size_of::<jc_app_icon_t>() as u32;
        icon.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_extract_app_icon(c"C:\\Windows\\System32\\shell32.dll,0".as_ptr(), &mut icon),
            JC_OK
        );
        assert_eq!(icon.width, JC_APP_ICON_SIZE as u32);
        assert_eq!(icon.height, JC_APP_ICON_SIZE as u32);
        assert_eq!(icon.has_icon, 1);
        assert!(icon.rgba_pixels[3..].iter().step_by(4).any(|&a| a != 0));

        let mut neg_icon: jc_app_icon_t = MaybeUninit::zeroed().assume_init();
        neg_icon.struct_size = size_of::<jc_app_icon_t>() as u32;
        neg_icon.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_extract_app_icon(
                c"C:\\Windows\\System32\\shell32.dll,-4".as_ptr(),
                &mut neg_icon
            ),
            JC_OK
        );
        assert_eq!(neg_icon.has_icon, 1);

        let mut missing_icon: jc_app_icon_t = MaybeUninit::zeroed().assume_init();
        missing_icon.struct_size = size_of::<jc_app_icon_t>() as u32;
        missing_icon.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_extract_app_icon(
                c"C:\\NonExistent\\missing.exe,0".as_ptr(),
                &mut missing_icon
            ),
            JC_OK
        );
        assert_eq!(missing_icon.has_icon, 0);

        // 4. Directory size safety
        let safe_c = CString::new(other_dir.to_string_lossy().as_bytes()).unwrap();
        let mut safe_sz: u64 = 0;
        assert_eq!(jc_estimate_app_size(safe_c.as_ptr(), &mut safe_sz), JC_OK);
        assert_eq!(safe_sz, 16);

        let mut sys_sz: u64 = 0;
        assert_eq!(
            jc_estimate_app_size(c"C:\\Windows\\System32".as_ptr(), &mut sys_sz),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_estimate_app_size(c"C:\\".as_ptr(), &mut sys_sz),
            JC_ERROR_INVALID_ARGUMENT
        );

        // 5. Safe uninstaller runner: benign exit, timeout, cancel token, Store unsupported stub
        let uopts = jc_uninstall_options_t {
            struct_size: size_of::<jc_uninstall_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            uninstall_command: c"C:\\Windows\\System32\\where.exe /Q cmd.exe".as_ptr(),
            package_full_name: ptr::null(),
            wait_for_children: 1,
            timeout_ms: 5000,
            cancel_token: ptr::null_mut(),
        };
        let mut ures: jc_uninstall_result_t = MaybeUninit::zeroed().assume_init();
        ures.struct_size = size_of::<jc_uninstall_result_t>() as u32;
        ures.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_run_app_uninstaller(&uopts, &mut ures), JC_OK);
        assert_eq!(ures.launched, 1);
        assert_eq!(ures.exited, 1);
        assert_eq!(ures.exit_code, 0);

        let mut cancel_flag: i32 = 1;
        let uopts_cancel = jc_uninstall_options_t {
            struct_size: size_of::<jc_uninstall_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            uninstall_command: c"C:\\Windows\\System32\\PING.EXE -n 2 127.0.0.1".as_ptr(),
            package_full_name: ptr::null(),
            wait_for_children: 0,
            timeout_ms: 5000,
            cancel_token: &mut cancel_flag,
        };
        let mut ures_cancel: jc_uninstall_result_t = MaybeUninit::zeroed().assume_init();
        ures_cancel.struct_size = size_of::<jc_uninstall_result_t>() as u32;
        ures_cancel.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_run_app_uninstaller(&uopts_cancel, &mut ures_cancel),
            JC_ERROR_CANCELLED
        );
        assert_eq!(ures_cancel.launched, 1);
        assert_eq!(ures_cancel.was_cancelled, 1);

        let uopts_timeout = jc_uninstall_options_t {
            struct_size: size_of::<jc_uninstall_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            uninstall_command: c"C:\\Windows\\System32\\PING.EXE -n 2 127.0.0.1".as_ptr(),
            package_full_name: ptr::null(),
            wait_for_children: 0,
            timeout_ms: 80,
            cancel_token: ptr::null_mut(),
        };
        let mut ures_to: jc_uninstall_result_t = MaybeUninit::zeroed().assume_init();
        ures_to.struct_size = size_of::<jc_uninstall_result_t>() as u32;
        ures_to.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_run_app_uninstaller(&uopts_timeout, &mut ures_to),
            JC_ERROR_IO_ERROR
        );
        assert_eq!(ures_to.launched, 1);
        assert_eq!(ures_to.timed_out, 1);

        let mut store_cancel: i32 = 1;
        let uopts_store = jc_uninstall_options_t {
            struct_size: size_of::<jc_uninstall_options_t>() as u32,
            abi_version: JC_CURRENT_ABI_VERSION,
            uninstall_command: ptr::null(),
            package_full_name: c"Example.StoreApp_1.0.0.0_x64__8wekyb3d8bbwe".as_ptr(),
            wait_for_children: 1,
            timeout_ms: 5000,
            cancel_token: &mut store_cancel,
        };
        let mut ures_store: jc_uninstall_result_t = MaybeUninit::zeroed().assume_init();
        ures_store.struct_size = size_of::<jc_uninstall_result_t>() as u32;
        ures_store.abi_version = JC_CURRENT_ABI_VERSION;
        assert_ne!(
            jc_run_app_uninstaller(&uopts_store, &mut ures_store),
            JC_ERROR_UNSUPPORTED
        );
    }
}
