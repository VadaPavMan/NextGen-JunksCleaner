//! Scoped UAC elevated memory helper core CLI & JSON IPC formatter.

#[cfg(windows)]
mod win_app {
    use core::ffi::CStr;
    use core::mem::{size_of, zeroed};
    use jc_abi::types::*;
    use jc_core::memory_cleaner::{execute_memory_operations_slice, is_process_elevated};
    use std::ffi::OsString;
    use std::fmt::Write as _;
    use std::fs::{self, OpenOptions};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;

    const ORDERED_FLAGS: &[u32] = &[
        JC_MEM_OP_WORKING_SETS,
        JC_MEM_OP_SYSTEM_CACHE,
        JC_MEM_OP_MODIFIED_LIST,
        JC_MEM_OP_STANDBY_LIST,
        JC_MEM_OP_STANDBY_LOW_PRIORITY,
        JC_MEM_OP_COMBINED_LIST,
        JC_MEM_OP_REGISTRY_CACHE,
        JC_MEM_OP_MODIFIED_FILE_CACHE,
    ];

    fn push_json_escaped(out: &mut String, raw: &str) {
        for ch in raw.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) >= 0x20 => out.push(c),
                _ => {}
            }
        }
    }

    fn write_details_json(out: &mut String, d: &jc_memory_details_t) {
        let _ = write!(
            out,
            "{{\"timestamp_ms\":{},\"validity_flags\":{},\"memory_load_percent\":{},\"page_size_bytes\":{},\"physical_total_bytes\":{},\"physical_available_bytes\":{},\"pagefile_total_bytes\":{},\"pagefile_available_bytes\":{},\"commit_total_bytes\":{},\"commit_limit_bytes\":{},\"system_cache_bytes\":{},\"standby_bytes\":{},\"modified_bytes\":{},\"free_bytes\":{},\"zeroed_bytes\":{}}}",
            d.timestamp_ms,
            d.validity_flags,
            d.memory_load_percent,
            d.page_size_bytes,
            d.physical_total_bytes,
            d.physical_available_bytes,
            d.pagefile_total_bytes,
            d.pagefile_available_bytes,
            d.commit_total_bytes,
            d.commit_limit_bytes,
            d.system_cache_bytes,
            d.standby_bytes,
            d.modified_bytes,
            d.free_bytes,
            d.zeroed_bytes,
        );
    }

    fn cstr_array_to_string(buf: &[core::ffi::c_char]) -> String {
        // SAFETY: `buf` comes from `jc_memory_op_report_t::message`, always null-terminated by `copy_cstr`.
        let cstr = unsafe { CStr::from_ptr(buf.as_ptr()) };
        cstr.to_string_lossy().into_owned()
    }

    fn write_ex_result_json(
        out: &mut String,
        elevated: bool,
        st: jc_status_t,
        res: &jc_memory_clean_ex_result_t,
    ) {
        let _ = write!(
            out,
            "{{\"is_elevated\":{},\"overall_status\":{},\"total_duration_ms\":{},\"operations_attempted\":{},\"operations_succeeded\":{},\"operations_failed\":{},\"operations_unsupported\":{},\"before_details\":",
            if elevated { "true" } else { "false" },
            st,
            res.total_duration_ms,
            res.operations_attempted,
            res.operations_succeeded,
            res.operations_failed,
            res.operations_unsupported,
        );
        write_details_json(out, &res.before_details);
        out.push_str(",\"after_details\":");
        write_details_json(out, &res.after_details);
        out.push_str(",\"op_reports\":[");

        let count = (res.op_report_count as usize).min(JC_MAX_MEMORY_OP_REPORTS);
        for (idx, r) in res.op_reports[..count].iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"operation_flag\":{},\"op_status\":{},\"native_status\":{},\"is_ntstatus\":{},\"duration_ms\":{},\"available_before_bytes\":{},\"available_after_bytes\":{},\"available_delta_bytes\":{},\"items_processed\":{},\"items_failed\":{},\"message\":\"",
                r.operation_flag,
                r.op_status,
                r.native_status,
                if r.is_ntstatus != 0 { "true" } else { "false" },
                r.duration_ms,
                r.available_before_bytes,
                r.available_after_bytes,
                r.available_delta_bytes,
                r.items_processed,
                r.items_failed,
            );
            let msg = cstr_array_to_string(&r.message);
            push_json_escaped(out, &msg);
            out.push_str("\"}");
        }
        out.push_str("]}");
    }

    fn load_exclusions(path: &Path) -> Vec<String> {
        if path.as_os_str().is_empty() {
            return Vec::new();
        }
        let Ok(bytes) = fs::read(path) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    fn new_ex_result() -> jc_memory_clean_ex_result_t {
        // SAFETY: Plain `#[repr(C)]` zeroable struct.
        let mut res: jc_memory_clean_ex_result_t = unsafe { zeroed() };
        res.struct_size = size_of::<jc_memory_clean_ex_result_t>() as u32;
        res.abi_version = JC_CURRENT_ABI_VERSION;
        res
    }

    pub fn run_with_args(args: &[OsString]) -> ExitCode {
        let mut mask: u32 = 0;
        let mut trim_own = false;
        let mut benchmark = false;
        let mut exclusions_path: Option<PathBuf> = None;
        let mut output_path: Option<PathBuf> = None;

        let mut i = 1usize;
        while i < args.len() {
            let arg = args[i].to_string_lossy();
            if arg == "--mask" && i + 1 < args.len() {
                i += 1;
                if let Ok(parsed) = args[i].to_string_lossy().trim().parse::<u32>() {
                    mask = parsed;
                }
            } else if arg == "--exclusions-file" && i + 1 < args.len() {
                i += 1;
                exclusions_path = Some(PathBuf::from(&args[i]));
            } else if arg == "--output-file" && i + 1 < args.len() {
                i += 1;
                output_path = Some(PathBuf::from(&args[i]));
            } else if arg == "--trim-own" {
                trim_own = true;
            } else if arg == "--benchmark" {
                benchmark = true;
            }
            i += 1;
        }

        let Some(out_path) = output_path.filter(|p| !p.as_os_str().is_empty()) else {
            return ExitCode::from(2);
        };
        if mask == 0 {
            return ExitCode::from(2);
        }

        let exclusions = exclusions_path
            .as_deref()
            .map(load_exclusions)
            .unwrap_or_default();
        let elevated = is_process_elevated();

        let mut json = String::with_capacity(4096);
        if benchmark {
            json.push('[');
            let mut first = true;
            for &op in ORDERED_FLAGS {
                if (mask & op) == 0 {
                    continue;
                }
                let mut res = new_ex_result();
                let st = execute_memory_operations_slice(op, &exclusions, false, &mut res);
                if !first {
                    json.push(',');
                }
                first = false;
                write_ex_result_json(&mut json, elevated, st, &res);
            }
            json.push(']');
        } else {
            let mut res = new_ex_result();
            let st = execute_memory_operations_slice(mask, &exclusions, trim_own, &mut res);
            write_ex_result_json(&mut json, elevated, st, &res);
        }

        // Open/truncate pre-created output file cleanly to preserve standard-user read ACLs.
        let Ok(mut file) = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&out_path)
        else {
            return ExitCode::from(3);
        };
        if file.write_all(json.as_bytes()).is_err() || file.flush().is_err() {
            return ExitCode::from(3);
        }

        ExitCode::SUCCESS
    }
}

/// Execute helper CLI workflow with explicit arguments (testable without UAC spawn).
pub fn run_with_args(args: &[std::ffi::OsString]) -> std::process::ExitCode {
    #[cfg(windows)]
    {
        win_app::run_with_args(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        std::process::ExitCode::from(2)
    }
}

/// Execute helper CLI workflow using process environment arguments.
pub fn run_cli() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    run_with_args(&args)
}
