//! Scoped UAC elevated memory helper executable (`jc_mem_helper.exe`).

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    jc_mem_helper::run_cli()
}
