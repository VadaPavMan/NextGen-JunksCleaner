# JunksCleaner Native Rust Backend (`src/rust/`)

> **Status:** Complete (Parts 1–9 Complete) — see [`docs/RUST_MIGRATION_PLAN.md`](../../docs/RUST_MIGRATION_PLAN.md) for the full 9-part specification, security rules, crate approvals, and verification gates.

## Why This Directory Exists

JunksCleaner is migrating its native operational core (currently C/C++17 under `src/native/`) to **Rust (2024 edition)** while keeping the **PySide6 GUI (`app/`) untouched** across the existing C ABI (`jc_api.h` / `jc_types.h`).

## Planned Cargo Workspace Structure

```text
src/rust/
├── Cargo.toml                  # Workspace manifest (resolver = "3")
├── README.md                   # This file
└── crates/
    ├── jc_abi/                 # #[repr(C)] ABI structs, enums, C string copy, panic guard, offset tests
    ├── jc_core/                # Platform-agnostic cleanup, disk space, monitor, memory, uninstaller logic
    ├── jc_platform_windows/    # #[cfg(windows)] Win32, NT classes 21/80/130/155, PDH, Shell COM, Registry, WinRT AppX
    ├── jc_platform_linux/      # #[cfg(target_os = "linux")] /proc, /sys, statvfs, XDG Trash, lstat
    ├── jc_ffi/                 # cdylib ("junkscleaner_native"): exports all 38 JC_API symbols
    └── jc_mem_helper/          # bin ("jc_mem_helper"): UAC requireAdministrator helper EXE (Windows)
```

## Toolchain & Cross-Target Commands

Local Windows toolchain installed (`stable-x86_64-pc-windows-gnu` paired with `C:\mingw64\bin` GCC 14.2.0):

```powershell
# Format & strict lint
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings

# Native unit & safety tests
cargo test --workspace

# Cross-verify Linux compilation from Windows
cargo check --workspace --target x86_64-unknown-linux-gnu --exclude jc_mem_helper

# Build Release DLL / SO + Helper EXE and test with existing Python suite
cargo build --workspace --release
$env:JC_NATIVE_LIB_DIR = "$PWD\target\release"
pytest tests/python/ -v
```

*(Note: Rust builds produce `junkscleaner_native.dll` / `libjunkscleaner_native.so`; `app/junkscleaner/native/ffi.py` already searches for both `libjunkscleaner_native.dll` and `junkscleaner_native.dll`.)*

## Non-Negotiable FFI Rules

1. **Zero ABI Drift:** `#[repr(C)]` types in `jc_abi` must match `src/native/include/junkscleaner/jc_types.h` byte-for-byte (`struct_size`, `abi_version`, alignment, enum discriminants, `jc_free_*` ownership).
2. **No Panics Across `extern "C"`:** Wrap every exported `jc_*` entry point in `std::panic::catch_unwind` and return `JC_ERROR_INTERNAL` if hit.
3. **Eager Symbol Presence:** `NativeCore` (`ffi.py`) binds all 38 `jc_*` symbols on load; Part 1 creates all 38 exports immediately (returning `JC_ERROR_UNSUPPORTED` for later Parts until migrated).
4. **Safety Policy Parity:** Obey every rule in [`docs/SECURITY.md`](../../docs/SECURITY.md) (`ADR-0005`, `ADR-0006`). Never run destructive tests against real user or OS paths.

## Migration Part Tracker

- [x] **Part 1:** Cargo workspace, exact C ABI layer (`jc_abi`), `ffi_guard`, ABI layout tests & version/capability exports
- [x] **Part 2:** Path safety engine & legacy Quick Junk Cleaner (`jc_scan_cleanup_targets`, `jc_execute_cleanup`)
- [x] **Part 3:** System snapshot, hardware info & PDH/proc device telemetry (`jc_get_system_snapshot`, `jc_get_hardware_info`, `jc_get_device_telemetry`)
- [x] **Part 4:** Memory cleaner (WinMemoryCleaner 7-area NT parity + Linux `/proc`) & `jc_mem_helper.exe`
- [x] **Part 5:** Disk Space volumes, multi-target Deep Cleanup (batched Trash / COM STA) & Disk Space Analysis
- [x] **Part 6:** Large File bounded min-heap scanner, 3-stage SHA-256 Duplicate Finder (hardlink dedup) & TOCTOU Path Cleanup
- [x] **Part 7:** Uninstaller app discovery (HKLM/HKCU/MSI UserData), 32x32 RGBA icon extraction, dir size & process execution
- [x] **Part 8:** WinRT Store/AppX enumeration/removal + scoped file & registry leftover engine
- [x] **Part 9:** Benchmarks, `ffi.py`/`memory.py` default load path, CI workflow, doc updates (`ADR-0007` Accepted) & C++ retirement
