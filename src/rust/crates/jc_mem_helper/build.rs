//! Embeds `jc_mem_helper.manifest` (`requireAdministrator`) into `jc_mem_helper.exe` on Windows.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn clean_win_path(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('\\', "/");
    raw.strip_prefix("//?/").unwrap_or(&raw).to_string()
}

fn main() {
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let manifest_rel = manifest_dir.join("jc_mem_helper.manifest");
    assert!(
        manifest_rel.is_file(),
        "Missing manifest at {}",
        manifest_rel.display()
    );
    let manifest_abs = manifest_rel
        .canonicalize()
        .unwrap_or_else(|_| manifest_rel.clone());
    let manifest_str = clean_win_path(&manifest_abs);

    println!("cargo:rerun-if-changed={manifest_str}");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        println!("cargo:rustc-link-arg-bin=jc_mem_helper=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=jc_mem_helper=/MANIFESTUAC:NO");
        println!("cargo:rustc-link-arg-bin=jc_mem_helper=/MANIFESTINPUT:{manifest_str}");
        return;
    }

    if target_env == "gnu" {
        let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
        let rc_path = out_dir.join("jc_mem_helper.rc");
        let obj_path = out_dir.join("jc_mem_helper_res.o");

        let rc_content = format!("1 24 \"{manifest_str}\"\n");
        fs::write(&rc_path, rc_content).expect("write generated .rc resource file");

        let windres_candidates = [
            env::var("WINDRES").ok(),
            Some("windres".to_string()),
            Some("x86_64-w64-mingw32-windres".to_string()),
        ];

        let mut compiled = false;
        for candidate in windres_candidates.into_iter().flatten() {
            let status = Command::new(&candidate)
                .arg("-J")
                .arg("rc")
                .arg("-O")
                .arg("coff")
                .arg("-i")
                .arg(&rc_path)
                .arg("-o")
                .arg(&obj_path)
                .status();
            if let Ok(st) = status
                && st.success()
            {
                compiled = true;
                break;
            }
        }
        assert!(
            compiled,
            "Failed to compile Windows UAC manifest resource with windres"
        );
        println!(
            "cargo:rustc-link-arg-bin=jc_mem_helper={}",
            obj_path.display()
        );
    }
}
