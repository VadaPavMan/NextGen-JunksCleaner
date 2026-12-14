use std::ffi::OsString;
use std::process::ExitCode;

#[cfg(windows)]
#[test]
fn windows_helper_cli_json_schema_and_uac_manifest_embedded() {
    use jc_abi::types::JC_MEM_OP_WORKING_SETS;
    use jc_core::memory_cleaner::is_process_elevated;
    use std::fs;
    use std::process::Command;

    let tmp_dir = std::env::temp_dir().join(format!("jc_helper_contract_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);

    let excl_file = tmp_dir.join("exclusions.txt");
    fs::write(&excl_file, "System\n  explorer.exe\r\n\n").unwrap();

    let out_file = tmp_dir.join("result.json");
    fs::write(&out_file, "").unwrap();

    // 1. Validation rejects missing mask / output path with exit code 2
    let bad_code = jc_mem_helper::run_with_args(&[OsString::from("jc_mem_helper.exe")]);
    assert_eq!(bad_code, ExitCode::from(2));

    // 2. Single-pass JSON contract
    let args = vec![
        OsString::from("jc_mem_helper.exe"),
        OsString::from("--mask"),
        OsString::from(JC_MEM_OP_WORKING_SETS.to_string()),
        OsString::from("--exclusions-file"),
        excl_file.as_os_str().to_os_string(),
        OsString::from("--output-file"),
        out_file.as_os_str().to_os_string(),
    ];
    let code = jc_mem_helper::run_with_args(&args);
    assert_eq!(code, ExitCode::SUCCESS);

    let json_text = fs::read_to_string(&out_file).unwrap();
    assert!(json_text.starts_with('{'));
    assert!(json_text.contains("\"is_elevated\":"));
    assert!(json_text.contains("\"overall_status\":"));
    assert!(json_text.contains("\"before_details\":{"));
    assert!(json_text.contains("\"after_details\":{"));
    assert!(json_text.contains("\"op_reports\":[{"));
    assert!(json_text.contains("foreground/system protected"));

    // 3. Benchmark array JSON contract
    let bench_file = tmp_dir.join("bench.json");
    let mut bench_args = args;
    *bench_args.last_mut().unwrap() = bench_file.as_os_str().to_os_string();
    bench_args.push(OsString::from("--benchmark"));
    assert_eq!(jc_mem_helper::run_with_args(&bench_args), ExitCode::SUCCESS);
    let bench_text = fs::read_to_string(&bench_file).unwrap();
    assert!(bench_text.starts_with('[') && bench_text.ends_with(']'));
    assert!(bench_text.contains("\"operation_flag\":1"));

    // 4. Verify `requireAdministrator` manifest is physically embedded in compiled helper EXE
    let exe_path = env!("CARGO_BIN_EXE_jc_mem_helper");
    let pe_bytes = fs::read(exe_path).unwrap();
    let needle = b"requireAdministrator";
    assert!(
        pe_bytes.windows(needle.len()).any(|w| w == needle),
        "Compiled jc_mem_helper.exe must embed requireAdministrator manifest XML in .rsrc"
    );

    // If unprivileged, Windows CreateProcessW enforces UAC manifest via ERROR_ELEVATION_REQUIRED (740)
    if !is_process_elevated() {
        let spawn_err = Command::new(exe_path).spawn().unwrap_err();
        assert_eq!(
            spawn_err.raw_os_error(),
            Some(740),
            "Non-elevated spawn of jc_mem_helper.exe must trigger Win32 ERROR_ELEVATION_REQUIRED (740)"
        );
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[cfg(not(windows))]
#[test]
fn non_windows_helper_returns_invalid_args_stub() {
    assert_eq!(
        jc_mem_helper::run_with_args(&[OsString::from("jc_mem_helper")]),
        ExitCode::from(2)
    );
}
