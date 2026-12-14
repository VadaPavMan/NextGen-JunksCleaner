# Rust Backend Migration Plan (C/C++ → Rust)

- **Status:** Complete (Parts 1–9 Complete; Cutover Verified)
- **Target Architecture:** `PySide6 UI → Python Services & ctypes C ABI → Pure Rust Native Core & Helper → Windows / Linux OS APIs`
- **Tracking ADR:** `ADR-0007` (`Accepted`) in [`docs/DECISIONS.md`](DECISIONS.md)
- **Developer Quick Reference:** [`src/rust/README.md`](../src/rust/README.md)

---

## 1. Objective & Hard Invariants

Migrate **100% of the native C/C++ operational backend** (`src/native/`, ~13.3k lines across core engines, Windows/Linux adapters, and `jc_mem_helper.exe`) into a structured **Rust Cargo workspace (`src/rust/`)** while keeping the **PySide6 GUI, Qt workers, and Python services untouched**.

### Non-Negotiable Safety & Architecture Rules
1. **Binary C ABI Preservation (`jc_api.h` / `jc_types.h`):** All 38 exported `JC_API` symbols (`#[unsafe(no_mangle)] pub extern "C" fn ...`) and all 68 `#[repr(C)]` types keep identical memory layout, alignment, padding, enum discriminants, `struct_size` / `abi_version` checks, and `jc_free_*` ownership contracts so [`ffi.py`](../app/junkscleaner/native/ffi.py) and [`types.py`](../app/junkscleaner/native/types.py) work without breaking changes.
2. **Zero Unwind Across FFI:** Every exported `extern "C"` entrypoint wraps internal Rust execution in `std::panic::catch_unwind` and maps unexpected panics to `JC_ERROR_INTERNAL`.
3. **Unsafe Discipline:** Workspace enables `#![deny(unsafe_op_in_unsafe_fn)]`. Every `unsafe` OS FFI or pointer dereference requires pointer-null, slice-length, alignment, and UTF-8 validation invariants documented right at the call site.
4. **Immutable Security Guarantees ([`docs/SECURITY.md`](SECURITY.md) & `ADR-0006`):** Path traversal (`..`), symlinks/NTFS junctions/reparse points, mount-point escapes, protected OS/program subtrees, browser credentials/profiles/databases, hardlink duplicate aliasing, locked files, TOCTOU size/mtime races, and automated `WORKING_SETS` constraints stay strictly enforced.
5. **No Regressions During Migration:** Existing `build/bin/libjunkscleaner_native.dll` + CMake build remain functional until **Part 9** parity verification passes on both Windows and Linux. During Parts 1–8, Rust artifacts are validated natively via `cargo test` and against existing `pytest` suites using `JC_NATIVE_LIB_DIR`.

### Owner Domain Parity Mandates
Every migrated module must achieve full behavioral parity with its reference architecture (within [`docs/SECURITY.md`](SECURITY.md) guardrails):
- **Memory Cleaner → WinMemoryCleaner Parity (Part 4):** Exact 7-area operation set and execution order (`Working Sets` [`MemoryEmptyWorkingSets` or excluded per-process] → `System File Cache` [class `21` + `SetSystemFileCacheSize`] → `Modified Page List` → `Standby List` / `Low-Priority Standby` → `Combined Page List` [class `130`] → `Registry Cache` [class `155`] → `Modified File Cache` [`FlushFileBuffers` + fixed-volume FSCTLs]) plus `jc_mem_helper.exe` UAC fallback.
- **Junk & Deep Cleaner → CLI Junks Cleaner Reference Parity (Parts 2 & 5):** Full coverage of CLI cleanup semantics (`%TEMP%`, `%SystemRoot%\Temp`, `%LOCALAPPDATA%\Microsoft\Windows\INetCache`, prefetch/recent/caches, etc.) safely upgraded with symlink/reparse skipping, allow-listed root containment, preview, lock checks, and zero-silent-deletion guards.
- **Uninstaller → Reverse-Engineered Geek Uninstaller Parity (Parts 7 & 8):** Complete HKLM (64/32), HKCU, MSI `Installer\UserData` squished GUID mapping, quality-score deduplication, `32x32` RGBA icon extraction, child-tree-tracked uninstall execution, WinRT `PackageManager` Store/AppX enumeration & removal, Force Removal, and scoped deep file + registry leftover removal.
- **Stability & Reliability (All Parts):** Deterministic worker/cancellation behavior, COM STA hygiene, throttled progress callbacks, zero panics/crashes, and full Dark/Light UI compatibility.

---

## 2. Document Conflicts & Policy Alignment (Per `AGENTS.md`)

Per `AGENTS.md` authority rules, shifting the backend from C/C++17 to Rust conflicts with the current C++-specific wording in:
- [`AGENTS.md`](../AGENTS.md) ("native C/C++ core")
- [`docs/ARCHITECTURE.md`](ARCHITECTURE.md) (CMake & C++17 layer diagram)
- [`docs/CODING_STANDARDS.md`](CODING_STANDARDS.md) (C++17 / `clang-format` section)
- [`docs/PRODUCT_SPEC.md`](PRODUCT_SPEC.md) §5 ("C++ engine")
- [`docs/TESTING.md`](TESTING.md) §4 (`clang-tidy`, GoogleTest/CTest)
- [`pyproject.toml`](../pyproject.toml) (`Programming Language :: C++`) & [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)

**Resolution strategy:** These documents remain accurate descriptions of the active C++ baseline until **Part 9**, when CI, docs, and `ADR-0007` flip to `Accepted` upon full test & benchmark parity.

---

## 3. Planned Crate Layout (`src/rust/`)

```text
src/rust/
├── Cargo.toml                     # Workspace manifest (resolver = "3", edition = "2024")
├── README.md                      # Quick workspace guide & live status tracker
├── rustfmt.toml                   # Formatting rules
└── crates/
    ├── jc_abi/                    # #[repr(C)] types, status/capability enums, FFI string/buffer helpers, layout tests
    ├── jc_core/                   # Platform-neutral core engines (path_safety, cleanup, monitor, memory, disk_space, uninstaller)
    ├── jc_platform_windows/       # #[cfg(windows)] Win32, NT Native API, PDH, Shell COM, Registry, MSI, WinRT AppX
    ├── jc_platform_linux/         # #[cfg(target_os = "linux")] /proc, /sys, statvfs, XDG Trash, lstat adapters
    ├── jc_ffi/                    # cdylib crate ("junkscleaner_native"): 38 exported C ABI symbols + catch_unwind guard
    └── jc_mem_helper/             # bin crate ("jc_mem_helper"): UAC-manifested Win32 helper + JSON IPC
```

### Target Dependency Matrix (Minimal, Pinned, Permissive Licenses)

| Crate | Version Spec | License | Purpose | Size / Security Impact | Alternative Considered |
|---|---|---|---|---|---|
| `windows` | `0.101.0` (strict minimal features) | `MIT OR Apache-2.0` | Typed COM (`IFileOperation`, `IShellFolder`), WinRT (`PackageManager` for AppX), Registry, PDH, NT/Process Win32 calls | Compile-time bindings generated directly from official Microsoft WinMD metadata; replaces manual `combase.dll` C vtable structs | Raw hand-written `#[link]` FFI or `windows-sys` alone (higher COM/WinRT boilerplate & vtable risk) |
| `windows-sys` | `0.101.0` (only if needed cleanly alongside `windows`) | `MIT OR Apache-2.0` | Zero-overhead raw Win32 C structs where typed wrappers aren't needed | Minimal overhead, zero macro bloat if features kept minimal | Using `windows::Win32` throughout (`windows` crate covers both raw & COM cleanly) |
| `libc` | `0.2.191` | `MIT OR Apache-2.0` | Linux POSIX calls (`statvfs`, `lstat`, `uname`, `setmntent`/`getmntent`, `unlink`) | Standard Rust POSIX interface; tiny compile cost | Raw `syscall!` inline wrappers (fragile across arches) |
| `sha2` | `0.10.9` | `MIT OR Apache-2.0` | Hardware-accelerated Stage-3 Duplicate partial & full SHA-256 verification | Audit-grade RustCrypto implementation; replaces custom hand-rolled SHA-256 in `disk_space.cpp` | Re-writing SHA-256 manually in pure Rust (unnecessary cryptographic risk) |
| Zero-dep `build.rs` manifest embed | Built-in (`windres` GNU / `/MANIFESTINPUT` MSVC) | MIT/Apache-2.0 workspace | Embeds `jc_mem_helper.manifest` (`requireAdministrator`) into `jc_mem_helper.exe` without third-party build crates | Zero extra crates / zero runtime cost | `winresource` crate (`0.1.34`, optional fallback) |

*(No async runtime, serde macro bloat, or GPL crates required — `jc_mem_helper` JSON parsing/emission is tiny ~60 lines matching `jc_mem_helper.cpp` safely with zero extra dependencies.)*

---

## 4. Toolchain & Cross-Verification Environment

- **Local Windows Host (`AMD64`):** `stable-x86_64-pc-windows-gnu` (`rustc 1.100.1`, `cargo 1.100.1`, `clippy 0.1.100`, `rustfmt 1.11.0`) linked with installed MinGW-w64 GCC 14.2.0 (`C:\mingw64\bin`).
- **Cross-Targets Installed:**
  - `x86_64-unknown-linux-gnu` → enables `cargo check --target x86_64-unknown-linux-gnu` and `cargo clippy --target x86_64-unknown-linux-gnu` directly from Windows before every push.
  - `x86_64-pc-windows-msvc` → verifies MSVC compatibility (`windows-latest` CI target).
- **Important Eager Binding Constraint:** `NativeCore.__init__()` in `app/junkscleaner/native/ffi.py` binds **all 38 `jc_*` symbols at load time**. Therefore, **Part 1** defines all 38 C ABI symbols in `crates/jc_ffi` (unimplemented domain endpoints cleanly return `JC_ERROR_UNSUPPORTED` until their respective Part completes).

---

## 5. Phased Implementation Roadmap (Parts 1–9)

### Part 1 — Cargo Workspace, C ABI Mirror (`jc_abi`) & Core Identity/Capabilities
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - `src/rust/Cargo.toml` workspace + crate skeletons (`jc_abi`, `jc_core`, `jc_platform_windows`, `jc_platform_linux`, `jc_ffi`).
  - Complete `#[repr(C)]` definitions for all 68 enums/structs in `jc_types.h`, fixed-width string copy helpers (`copy_cstr`), `ffi_guard` (`catch_unwind`), and `AtomicI32` cancellation wrapper.
  - Compile/unit layout verification suite verifying `size_of`, `align_of`, and field offsets against C ABI expectations (zero layout drift).
  - Full implementations of `jc_get_abi_version`, `jc_get_library_version`, `jc_get_capabilities`, `jc_status_to_string`; stub exports returning `JC_ERROR_UNSUPPORTED` for Parts 2–8 symbols so `NativeCore` loads immediately.
  - Windows host detection (`ntdll!RtlGetVersion`, architecture, `supported_capabilities`, `elevated_capabilities`) and Linux host detection (`uname`, `/etc/os-release`, capabilities).
- **Replaces (at Part 9):** `version.cpp`, `status.cpp`, `platform_windows.cpp`, `platform_linux.cpp`, `jc_export.h`/`jc_version.h`/`jc_types.h`/`jc_api.h` consumers.
- **Verification Gate:**
  - `cargo test --workspace` + `cargo clippy --workspace --all-targets -- -D warnings` + `cargo fmt --check`
  - `cargo check --target x86_64-unknown-linux-gnu`
  - `$env:JC_NATIVE_LIB_DIR="src\rust\target\release"; pytest tests/python/test_native_abi.py -v`

---

### Part 2 — Path Safety Engine & Quick Junk Cleaner (`cleanup_engine`)
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - `jc_core::path_safety` + platform path adapters: UTF-8 ↔ OS wide paths, `..` traversal rejection, drive/profile/`/` root protection (`is_root_or_home_directory`), immutable Windows/Linux protected OS blocklists, `CanonicalRootFence` with per-directory memoized reparse checks, TOCTOU file metadata validation, file lock detection (`CreateFileW(..., FILE_FLAG_OPEN_REPARSE_POINT)` sharing checks on Windows; `lstat`/open checks on Linux).
  - `jc_core::cleanup_engine`: conservative allow-listed target catalog, depth-bounded traversal, dry-run & deletion execution with cooperative cancellation token.
  - Wired C ABI exports: `jc_scan_cleanup_targets`, `jc_free_scan_result`, `jc_execute_cleanup`.
- **Replaces:** `path_safety.cpp`/`.h`, `cleanup_engine.cpp`/`.h`, `cleanup_api.cpp`.
- **Verification Gate:**
  - Adversarial Rust safety tests (traversal escapes, symlink/junction escapes, locked file skip, canary intact, cancel mid-scan).
  - `JC_NATIVE_LIB_DIR=... pytest tests/python/test_safe_cleanup.py -v`

---

### Part 3 — System Monitoring, Hardware Inventory & Device Telemetry
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - Windows (`jc_platform_windows::monitor`):
    - `GlobalMemoryStatusEx`, `GetPerformanceInfo`, `GetSystemTimes` CPU utilization deltas, processor count/brand via Registry.
    - Fixed volume capacity snapshot (`<= 8` disks via `GetLogicalDriveStringsW` / `GetDiskFreeSpaceExW`).
    - Process/thread totals (`CreateToolhelp32Snapshot`).
    - Dynamic `pdh.dll` multi-sample session (`PdhOpenQueryW`, `PdhAddEnglishCounterW` / `PdhCollectQueryData`) for GPU 3D usage %, ACPI thermal temperature (Kelvin → °C with explicit unsupported fallback), network upload/download B/s, disk read/write B/s, plus GPU model/OS version inventory.
  - Linux (`jc_platform_linux::monitor`): `/proc/stat` deltas, `/proc/meminfo`, `/proc/cpuinfo`, `statvfs` volumes, `/sys/class/thermal`, `/proc/net/dev`, `/proc/diskstats`, `/proc` process/thread count, `/sys/class/drm` GPU info.
  - Wired C ABI exports: `jc_get_system_snapshot`, `jc_get_hardware_info`, `jc_get_device_telemetry`.
- **Replaces:** `snapshot.cpp`, `platform_monitor_windows.cpp`, `platform_monitor_linux.cpp`.
- **Verification Gate:**
  - Native range & validity-bitmask unit tests (including graceful unavailability when sensors/PDH missing).
  - `JC_NATIVE_LIB_DIR=... pytest tests/python/test_system_monitor.py -v`

---

### Part 4 — Memory Cleaner Engine & UAC Helper (`jc_mem_helper.exe`)
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - Windows (`jc_platform_windows::memory`):
    - Token privilege adjuster (`SeProfileSingleProcessPrivilege`, `SeIncreaseQuotaPrivilege`, `SeDebugPrivilege`) restoring previous `TOKEN_PRIVILEGES` on drop.
    - `NtQuerySystemInformation(SystemMemoryListInformation = 80)` + `GlobalMemoryStatusEx` + `GetPerformanceInfo` populating `jc_memory_details_t`.
    - Exact 7-area WinMemoryCleaner execution order + per-op `jc_memory_op_report_t` diagnostics:
      1. `WORKING_SETS` (`NtSetSystemInformation(80, cmd=2)` when exclusions empty & privilege held; `CreateToolhelp32Snapshot` + `OpenProcess` + `EmptyWorkingSet` honoring excluded names, foreground PID, and critical OS processes).
      2. `SYSTEM_CACHE` (`NtSetSystemInformation(21)` + `SetSystemFileCacheSize(-1, -1, 0)`).
      3. `MODIFIED_LIST` (`NtSetSystemInformation(80, cmd=3)`).
      4. `STANDBY_LIST` (`NtSetSystemInformation(80, cmd=4)`).
      5. `STANDBY_LOW_PRIORITY` (`NtSetSystemInformation(80, cmd=5)`).
      6. `COMBINED_LIST` (`NtSetSystemInformation(130)` Win8+).
      7. `REGISTRY_CACHE` (`NtSetSystemInformation(155)` Win8.1+).
      8. `MODIFIED_FILE_CACHE` (`CreateFileW` + `DeviceIoControl` `589832`/`589828` + `FlushFileBuffers` across fixed volumes).
  - Linux (`jc_platform_linux::memory`): `/proc/meminfo` metric capture, explicit `JC_MEM_OP_STATUS_UNSUPPORTED` for Windows-only operations, `sync()` for modified/file cache, explicit opt-in root-only `/proc/sys/vm/drop_caches`.
  - Standalone `crates/jc_mem_helper` (`jc_mem_helper.exe` embedding [`jc_mem_helper.manifest`](../src/rust/crates/jc_mem_helper/jc_mem_helper.manifest) `requireAdministrator` via `build.rs`), preserving exact CLI flags (`--mask`, `--exclusions-file`, `--output-file`, `--trim-own`, `--benchmark`), ACL-safe truncation of pre-created output files, and JSON schema consumed by [`services/memory.py`](../app/junkscleaner/services/memory.py).
  - Wired C ABI exports: `jc_get_memory_details`, `jc_execute_memory_clean`, `jc_execute_memory_operations`.
- **Replaces:** `memory_cleaner.cpp`, `platform_memory_windows.cpp`, `win_native_memory.h`, `platform_memory_linux.cpp`, `jc_mem_helper.cpp`, `jc_mem_helper.rc`.
- **Verification Gate:**
  - `crates/jc_ffi/tests/memory_clean.rs` + `crates/jc_mem_helper/tests/helper_contract.rs` (verifying JSON schema, `requireAdministrator` manifest bytes, and Win32 error 740 UAC enforcement).
  - `JC_NATIVE_LIB_DIR=... pytest tests/python/test_memory_cleaner.py -v`

---

### Part 5 — Disk Space Analysis & Multi-Target Deep Cleanup
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - Fixed/removable volume discovery (`jc_list_volumes`, `jc_free_volume_list`).
  - Deep Cleanup target catalog (`jc_list_deep_cleanup_targets`, `jc_free_deep_target_list`): `user_temp`, `system_temp`, `win_update_cache`, `wer_reports`, `memory_dumps`, `thumb_cache`, `shader_cache`, closed-browser cache-only targets (`Cache`, `Cache_Data`, `Code Cache`, `GPUCache`, `cache2`; never cookies/logins/history/running browsers), opt-in Recycle Bin / FreeDesktop XDG Trash (`.trashinfo`).
  - Bounded Deep Cleanup scanner (`jc_scan_deep_cleanup`, `jc_free_deep_scan_result`) + throttled progress (`ProgressThrottler` >= 60 ms) + cancellation + locked-file counting.
  - Safe Deep Cleanup executor (`jc_execute_deep_cleanup`): pre-canonicalized `CanonicalRootFence`, RAII COM STA (`CoInitializeEx`) + batched Recycle Bin removal (`IFileOperation` / 64-path chunked `SHFileOperationW` with per-item fallback) or sandbox `test_trash_dir_override`, `SHEmptyRecycleBinW` virtual Recycle Bin handling.
  - Bounded-depth Disk Space Analyzer (`jc_analyze_disk_space`, `jc_free_space_analysis_result`) rolling up subdirectory totals, file counts, category distributions, and respecting mount boundaries & symlinks.
- **Replaces:** Volume, Deep Cleanup, and Analysis halves of `disk_space.cpp`/`.h`, `disk_space_api.cpp`, `platform_disk_windows.cpp`, `platform_disk_linux.cpp`.
- **Verification Gate:**
  - Native tests: >64-file Trash chunk batch test, dot-dot/reparse escape rejection, running browser skip, Disk Space rollup & cancel test.

---

### Part 6 — Large File Finder, 3-Stage SHA-256 Duplicate Engine & Safe Path Cleanup
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - Bounded `BinaryHeap<Reverse<...>>` Large File Finder (`jc_scan_large_files`, `jc_free_large_file_scan_result`) with OS protection, extension filtering, top-N largest-first ordering, and throttled progress.
  - 3-stage Duplicate File Engine (`jc_scan_duplicate_files`, `jc_free_duplicate_scan_result`):
    1. Exact byte-size bucketing (`>= min_size`, optional `max_size`).
    2. Hardware/FS hardlink deduplication (`GetFileInformationByHandle` `(volume_serial, file_index)` on Windows; `(st_dev, st_ino)` on Linux) + 4 KiB head + 4 KiB tail partial `sha2::Sha256` hash.
    3. Cancellable 64 KiB chunked full-file `sha2::Sha256` verification + deterministic `suggested_keep` ordering (oldest mtime → shortest path). Can evaluate `std::thread::scope` multi-threaded hashing benchmark in Part 9 safely.
  - Safe Path Cleanup executor (`jc_execute_path_cleanup`): immutable OS path blocklist, optional `allowed_roots_csv` `CanonicalRootFence`, duplicate-in-batch suppression, TOCTOU `expected_size_bytes` + `expected_mtime_ms` validation, lock check, dry-run & batched Trash / permanent deletion (`JC_DELETE_MODE_TRASH` / `JC_DELETE_MODE_PERMANENT`).
- **Replaces:** Remaining Disk Space halves in `disk_space.cpp`, `disk_space_api.cpp`, `platform_disk_windows.cpp`, `platform_disk_linux.cpp`.
- **Verification Gate:**
  - Native tests: hardlink dedup, partial-hash collision resolution, TOCTOU mismatch skip, Trash vs permanent delete.
  - `JC_NATIVE_LIB_DIR=... pytest tests/python/test_disk_space.py tests/python/test_disk_space_ui.py -v`

---

### Part 7 — Geek-Level Uninstaller Core: App Discovery, Icon Extraction & Safe Uninstall Execution
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - Windows app inventory (`jc_list_installed_apps`, `jc_free_app_list_result`):
    - Multi-hive enumeration: `HKLM` (64-bit & WOW6432Node), `HKCU`, and `MSI_USERDATA` (`Installer\UserData\<SID>\Products`) with squished/unsquished MSI GUID decoding and quality-score deduplication.
    - Safe `InstallLocation` inference, display/version/size heuristics, icon path parsing (`.exe,.ico,.dll,idx`).
  - Icon extraction (`jc_extract_app_icon`) converting HICON (`SHGetFileInfoW`, `ExtractIconExW`) / PNG assets cleanly to `32x32` RGBA8888 pixel buffers (`GetDIBits`).
  - Bounded install-directory size calculation (`jc_estimate_app_size`).
  - Safe uninstaller runner (`jc_run_app_uninstaller`): parsed command invocation (`CreateProcessW` — no `cmd /c` injection), silent flag support where safe, child-tree tracking (`JobObject` / `CreateToolhelp32Snapshot`), configurable timeout, and cancel token polling.
  - Explicit `JC_ERROR_UNSUPPORTED` Linux implementation for Windows-only uninstaller features.
- **Replaces:** `uninstaller_api.cpp` (enum/icon/exec), `platform_uninstaller_windows.cpp`, MSI/icon parts of `platform_uninstaller_win_extra.cpp`, `platform_uninstaller_linux.cpp`.
- **Verification Gate:**
  - Native fixture registry & sandbox dir tests, icon extraction buffer test, process timeout/cancel test.

---

### Part 8 — Microsoft Store (WinRT AppX) & Scoped Deep File + Registry Leftover Engine
- **Status:** `[x] Complete`
- **Rust Deliverables:**
  - Typed WinRT `PackageManager` integration via `windows` crate (`Windows::Management::Deployment::PackageManager` + `SHLoadIndirectStringW` for `ms-resource:` strings + async operation polling/cancellation for `RemovePackageAsync`), eliminating brittle C `combase.dll` manual vtable bindings (`platform_uninstaller_win_appx.c`).
  - Scoped file leftover scanner & cleaner (`jc_scan_app_leftovers`, `jc_free_leftover_scan_result`, `jc_execute_leftover_cleanup`): vendor/product token rules with strict generic-name blacklists, risk scoring, Force Removal safety rules, TOCTOU/containment validation.
  - Scoped per-app registry leftover scanner & cleaner (`jc_scan_app_registry_leftovers`, `jc_free_registry_scan_result`, `jc_execute_registry_cleanup`): supports `test_reg_root_override` isolated test hives, `is_safe_registry_target` whitelist (`Uninstall`, vendor/app `Software` keys), and protects system hives.
- **Replaces:** `platform_uninstaller_win_appx.c`, leftover & registry modules of `platform_uninstaller_windows.cpp` & `platform_uninstaller_win_extra.cpp`.
- **Verification Gate:**
  - Native isolated registry leftover & generic-token rejection tests + AppX enumeration smoke test.
  - `JC_NATIVE_LIB_DIR=... pytest tests/python/test_uninstaller.py -v` (all 7 tests passing).

---

### Part 9 — Benchmarks, Full Integration Cutover, CI/Build Switch & Legacy C++ Retirement
- **Status:** `[x] Complete`
- **Deliverables:**
  - Update [`ffi.py`](../app/junkscleaner/native/ffi.py) (`find_native_library`) and [`memory.py`](../app/junkscleaner/services/memory.py) (`find_mem_helper`) search paths so Cargo artifacts (`src/rust/target/release`, `app/junkscleaner/native/bin`) load cleanly by default without needing `JC_NATIVE_LIB_DIR`.
  - Benchmark Rust vs legacy C++ on identical controlled workloads (Large File walk, Duplicate SHA-256 pipeline, Deep Cleanup batching, memory snapshot latency) and explore safe bounded parallelism where measurements justify it.
  - Update [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) (Windows MSVC + Ubuntu Linux Rust builds, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `ruff`, `pytest`).
  - Update authoritative docs ([`AGENTS.md`](../AGENTS.md), [`ARCHITECTURE.md`](ARCHITECTURE.md), [`CODING_STANDARDS.md`](CODING_STANDARDS.md), [`DEVELOPMENT_SETUP.md`](DEVELOPMENT_SETUP.md), [`TESTING.md`](TESTING.md), [`PRODUCT_SPEC.md`](PRODUCT_SPEC.md), [`README.md`](../README.md), [`pyproject.toml`](../pyproject.toml), [`.antigravity/context.md`](../.antigravity/context.md)), flip `ADR-0007` to `Accepted`, and retire legacy C/C++ files cleanly once full Windows + Linux CI & all Python/GUI tests pass.

---

## 6. Session Continuity Protocol

When resuming implementation in any future session:
1. Read `docs/RUST_MIGRATION_PLAN.md` + `src/rust/README.md` + `AGENTS.md` + `docs/SECURITY.md`.
2. Execute **one Part at a time** in order (Parts 1 → 9).
3. Update the Part status in `docs/RUST_MIGRATION_PLAN.md`, `src/rust/README.md`, and `docs/CHANGELOG.md` after passing that Part's exact Rust + `pytest` gate.
4. Keep PySide6 views and Python business workflows untouched unless a verified ABI or build-discovery fix is strictly required.
