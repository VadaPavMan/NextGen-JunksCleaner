//! Typed WinRT `PackageManager` integration for Microsoft Store / AppX discovery
//! and cooperative-cancellable package removal.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use jc_abi::ffi::copy_cstr;
use jc_abi::types::*;
use windows::ApplicationModel::Package;
use windows::Foundation::AsyncStatus;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::{E_ACCESSDENIED, RPC_E_CHANGED_MODE};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::{HSTRING, PCWSTR};

use super::{AppRecord, get_current_user_sid, to_wide_z, wide_slice_to_string};

const DEFAULT_APPX_TIMEOUT_MS: u32 = 120_000;
const APPX_POLL_MS: u64 = 60;

struct RoGuard(bool);

impl RoGuard {
    fn init_multithreaded() -> Option<Self> {
        // SAFETY: Initializes Windows Runtime apartment; tolerates pre-initialized STA/MTA threads.
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Some(Self(true)),
            Err(err) if err.code() == RPC_E_CHANGED_MODE => Some(Self(false)),
            Err(_) => None,
        }
    }
}

impl Drop for RoGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Paired only when `RoInitialize` succeeded on this thread.
            unsafe { RoUninitialize() };
        }
    }
}

fn resolve_indirect_ms_resource(pkg_full_name: &str, value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if !trimmed.starts_with("ms-resource:") {
        return trimmed.to_string();
    }
    if pkg_full_name.is_empty() {
        return String::new();
    }
    let query = format!("@{{{pkg_full_name}?{trimmed}}}");
    let query_w = to_wide_z(&query);
    let mut out = [0u16; 512];
    // SAFETY: `query_w` is NUL-terminated UTF-16 and `out` receives the resolved indirect resource string.
    let hr = unsafe { SHLoadIndirectString(PCWSTR(query_w.as_ptr()), &mut out, None) };
    if hr.is_ok() {
        wide_slice_to_string(&out).trim().to_string()
    } else {
        String::new()
    }
}

fn extract_xml_tag_text<'a>(xml: &'a str, open_prefix: &str, close_tag: &str) -> &'a str {
    let mut search_from = 0;
    while let Some(rel_start) = xml[search_from..].find(open_prefix) {
        let tag_start = search_from + rel_start;
        let after_name = tag_start + open_prefix.len();
        let bytes = xml.as_bytes();
        if after_name >= bytes.len() {
            break;
        }
        let next_b = bytes[after_name];
        if next_b != b'>' && !next_b.is_ascii_whitespace() {
            search_from = after_name;
            continue;
        }
        let Some(gt_rel) = xml[after_name..].find('>') else {
            break;
        };
        if gt_rel > 0 && bytes[after_name + gt_rel - 1] == b'/' {
            search_from = after_name + gt_rel + 1;
            continue;
        }
        let content_start = after_name + gt_rel + 1;
        let Some(rel_end) = xml[content_start..].find(close_tag) else {
            return "";
        };
        return xml[content_start..content_start + rel_end].trim();
    }
    ""
}

fn find_scaled_png_asset(install_dir: &Path, rel_logo: &str) -> String {
    if install_dir.as_os_str().is_empty() || rel_logo.is_empty() {
        return String::new();
    }
    let trimmed = rel_logo.trim_start_matches(['/', '\\']);
    if trimmed.is_empty() {
        return String::new();
    }

    let direct = install_dir.join(trimmed);
    if direct.is_file() {
        return direct.to_string_lossy().into_owned();
    }

    let Some(parent) = direct.parent() else {
        return String::new();
    };
    let stem = direct.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let ext = direct.extension().and_then(|e| e.to_str()).unwrap_or("");
    if stem.is_empty() || ext.is_empty() || !parent.is_dir() {
        return String::new();
    }

    for suffix in [
        ".scale-100",
        ".scale-125",
        ".scale-150",
        ".scale-200",
        ".scale-400",
        ".targetsize-48",
        ".targetsize-32",
        ".targetsize-24",
        ".targetsize-32_altform-unplated",
        ".targetsize-48_altform-unplated",
    ] {
        let cand = parent.join(format!("{stem}{suffix}.{ext}"));
        if cand.is_file() {
            return cand.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn is_system_store_package_prefix(short_name: &str) -> bool {
    let lower = short_name.to_ascii_lowercase();
    [
        "microsoft.vclibs",
        "microsoft.net.",
        "microsoft.ui.xaml",
        "microsoft.windowsappruntime",
        "microsoft.services.store",
        "microsoftwindows.",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn convert_appx_package(pkg: &Package, include_system_components: bool) -> Option<AppRecord> {
    let pid = pkg.Id().ok()?;
    let full_name = pid.FullName().ok()?.to_string_lossy();
    if full_name.is_empty() {
        return None;
    }

    let short_name = pid.Name().map(|s| s.to_string_lossy()).unwrap_or_default();
    let ver = pid.Version().ok()?;
    let version_str = format!("{}.{}.{}.{}", ver.Major, ver.Minor, ver.Build, ver.Revision);

    let inst_loc = pkg
        .InstalledLocation()
        .and_then(|f| f.Path())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    let mut dname = pkg
        .DisplayName()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let mut pub_name = pkg
        .PublisherDisplayName()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let mut logo_rel = pkg
        .Logo()
        .and_then(|u| u.Path())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    if (dname.is_empty() || logo_rel.is_empty()) && !inst_loc.is_empty() {
        let man_path = Path::new(&inst_loc).join("AppxManifest.xml");
        if let Ok(xml) = fs::read_to_string(man_path) {
            if dname.is_empty() {
                let text = extract_xml_tag_text(&xml, "<DisplayName", "</DisplayName>");
                if !text.is_empty() {
                    dname = text.to_string();
                }
            }
            if pub_name.is_empty() {
                let text =
                    extract_xml_tag_text(&xml, "<PublisherDisplayName", "</PublisherDisplayName>");
                if !text.is_empty() {
                    pub_name = text.to_string();
                }
            }
            if logo_rel.is_empty() {
                let text = extract_xml_tag_text(&xml, "<Logo", "</Logo>");
                if !text.is_empty() {
                    logo_rel = text.to_string();
                }
            }
        }
    }

    dname = resolve_indirect_ms_resource(&full_name, &dname);
    pub_name = resolve_indirect_ms_resource(&full_name, &pub_name);
    if dname.is_empty() {
        dname = short_name.clone();
    }
    if dname.is_empty() {
        return None;
    }

    let is_framework = pkg.IsFramework().unwrap_or(false);
    let is_sys = is_framework || is_system_store_package_prefix(&short_name);
    if !include_system_components && is_sys {
        return None;
    }

    let resolved_icon_source = if !logo_rel.is_empty() && !inst_loc.is_empty() {
        find_scaled_png_asset(Path::new(&inst_loc), &logo_rel)
    } else {
        String::new()
    };

    Some(AppRecord {
        subkey_name: short_name,
        app_id: format!(r"APPX\{full_name}"),
        display_name: dname,
        publisher: pub_name,
        display_version: version_str,
        install_location: inst_loc,
        resolved_icon_source,
        package_full_name: full_name,
        installer_type: JC_INSTALLER_APPX,
        hive: JC_HIVE_APPX,
        is_system_component: is_sys,
        can_uninstall: true,
        is_store_app: true,
        ..Default::default()
    })
}

/// Enumerate Microsoft Store / AppX packages via `Windows::Management::Deployment::PackageManager`.
pub fn enumerate_store_apps(include_system_components: bool, out_records: &mut Vec<AppRecord>) {
    let Some(_ro) = RoGuard::init_multithreaded() else {
        return;
    };
    let Ok(pm) = PackageManager::new() else {
        return;
    };

    let sid = get_current_user_sid().unwrap_or_default();
    let packages = if !sid.is_empty() {
        let h_sid = HSTRING::from(&sid);
        pm.FindPackagesByUserSecurityId(&h_sid)
            .or_else(|_| pm.FindPackages())
    } else {
        pm.FindPackages()
    };

    let Ok(iterable) = packages else {
        return;
    };
    for pkg in iterable {
        if let Some(rec) = convert_appx_package(&pkg, include_system_components) {
            out_records.push(rec);
        }
    }
}

/// Remove an AppX / Microsoft Store package asynchronously via `PackageManager::RemovePackageAsync`,
/// enforcing cooperative cancellation and timeout deadlines.
pub fn remove_store_app_package(
    package_full_name: &str,
    timeout_ms: u32,
    is_cancelled: &dyn Fn() -> bool,
    out_result: &mut jc_uninstall_result_t,
) -> jc_status_t {
    let t0 = Instant::now();
    out_result.launched = 0;
    out_result.exited = 0;
    out_result.exit_code = -1;
    out_result.timed_out = 0;
    out_result.was_cancelled = 0;
    out_result.child_processes_waited = 0;
    out_result.duration_ms = 0;
    out_result.message.fill(0);

    if package_full_name.is_empty() {
        copy_cstr(
            &mut out_result.message,
            "Invalid or empty Store package name.",
        );
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let Some(_ro) = RoGuard::init_multithreaded() else {
        copy_cstr(
            &mut out_result.message,
            "WinRT runtime initialization failed.",
        );
        return JC_ERROR_UNSUPPORTED;
    };

    let Ok(pm) = PackageManager::new() else {
        copy_cstr(
            &mut out_result.message,
            "Failed to activate WinRT PackageManager.",
        );
        return JC_ERROR_UNSUPPORTED;
    };

    let h_pkg = HSTRING::from(package_full_name);
    let Ok(op) = pm.RemovePackageAsync(&h_pkg) else {
        copy_cstr(
            &mut out_result.message,
            "Failed to invoke Store package removal.",
        );
        out_result.duration_ms = t0.elapsed().as_millis() as u64;
        return JC_ERROR_IO_ERROR;
    };

    out_result.launched = 1;
    let limit = Duration::from_millis(u64::from(if timeout_ms > 0 {
        timeout_ms
    } else {
        DEFAULT_APPX_TIMEOUT_MS
    }));
    let deadline = t0 + limit;

    let mut final_status = AsyncStatus::Started;
    loop {
        if is_cancelled() {
            let _ = op.Cancel();
            out_result.was_cancelled = 1;
            out_result.duration_ms = t0.elapsed().as_millis() as u64;
            copy_cstr(&mut out_result.message, "Store app removal cancelled.");
            return JC_ERROR_CANCELLED;
        }
        if Instant::now() >= deadline {
            out_result.timed_out = 1;
            out_result.duration_ms = t0.elapsed().as_millis() as u64;
            copy_cstr(
                &mut out_result.message,
                "Timed out waiting for Store app removal.",
            );
            return JC_ERROR_IO_ERROR;
        }

        match op.Status() {
            Ok(AsyncStatus::Started) => thread::sleep(Duration::from_millis(APPX_POLL_MS)),
            Ok(st) => {
                final_status = st;
                break;
            }
            Err(_) => break,
        }
    }

    let status = match final_status {
        AsyncStatus::Completed => match op.GetResults() {
            Ok(dres) => {
                let ext = dres
                    .ExtendedErrorCode()
                    .unwrap_or(windows::core::HRESULT(0));
                out_result.exited = 1;
                out_result.exit_code = ext.0;
                if ext.is_ok() {
                    copy_cstr(&mut out_result.message, "Store app removed cleanly.");
                    JC_OK
                } else {
                    let err_txt = dres
                        .ErrorText()
                        .map(|s| s.to_string_lossy())
                        .unwrap_or_default();
                    let msg = if err_txt.is_empty() {
                        "Store package removal returned error."
                    } else {
                        &err_txt
                    };
                    copy_cstr(&mut out_result.message, msg);
                    if ext == E_ACCESSDENIED {
                        JC_ERROR_PERMISSION_DENIED
                    } else {
                        JC_ERROR_IO_ERROR
                    }
                }
            }
            Err(_) => {
                copy_cstr(
                    &mut out_result.message,
                    "Failed to retrieve Store removal result.",
                );
                JC_ERROR_IO_ERROR
            }
        },
        AsyncStatus::Canceled => {
            out_result.was_cancelled = 1;
            copy_cstr(&mut out_result.message, "Store app removal cancelled.");
            JC_ERROR_CANCELLED
        }
        _ => {
            let hr = op.ErrorCode().unwrap_or(windows::core::HRESULT(-1));
            out_result.exited = 1;
            out_result.exit_code = hr.0;
            copy_cstr(&mut out_result.message, "Store deployment error.");
            if hr == E_ACCESSDENIED {
                JC_ERROR_PERMISSION_DENIED
            } else {
                JC_ERROR_IO_ERROR
            }
        }
    };

    out_result.duration_ms = t0.elapsed().as_millis() as u64;
    status
}
