# Architecture

## 1. High-level design
Use a layered architecture:

`PySide6 UI -> Python application/services -> stable C ABI -> native Rust core -> OS adapters`
`(with Windows startup UAC elevation and a scoped native Rust helper EXE fallback for unprivileged sessions)`

The GUI must not call platform APIs directly. The native core must not depend on Qt or Python. The C ABI is the only supported in-process boundary.

## 2. Proposed repository structure
```text
JunksCleaner/
├── AGENTS.md
├── README.md
├── pyproject.toml
├── src/
│   └── rust/
│       ├── Cargo.toml
│       ├── Cargo.lock
│       └── crates/
│           ├── jc_abi/              # #[repr(C)] types, panic/ABI guards, UTF-8 copy
│           ├── jc_core/             # Platform-neutral engines (cleanup, disk, monitor, memory, uninstaller)
│           ├── jc_platform_windows/ # Win32, NT classes 21/80/130/155, PDH, Shell, Registry, WinRT AppX
│           ├── jc_platform_linux/   # /proc, /sys, statvfs, XDG Trash, lstat
│           ├── jc_ffi/              # cdylib ("junkscleaner_native") exporting 38 C ABI symbols
│           └── jc_mem_helper/       # UAC requireAdministrator helper EXE (Windows)
├── app/
│   └── junkscleaner/
│       ├── main.py
│       ├── bootstrap/
│       ├── core/
│       ├── services/
│       ├── native/
│       ├── models/
│       ├── viewmodels/
│       ├── views/
│       ├── widgets/
│       ├── resources/
│       └── workers/
├── tests/
│   ├── python/
│   ├── integration/
│   ├── fixtures/
│   └── safety/
├── docs/
├── scripts/
├── packaging/
└── .github/workflows/
```

This is a proposal. Keep the actual initial implementation smaller if that improves delivery, but preserve module boundaries.

## 3. Layer responsibilities
### UI
Pages, dialogs, widgets, accessibility, theme, translations, and rendering. No filesystem deletion or OS calls in widgets.

### Python application layer
Use cases, orchestration, validation, task lifecycle, configuration, and mapping native results into UI models. It may use worker threads for blocking native calls.

### Native API facade
Python wrapper around the C ABI. Owns native library loading, ABI version checks, memory ownership rules, and conversion of native error codes.

### Native core
Platform-independent data types, policy checks, cleanup orchestration, progress callbacks, error model, and shared logic.

### Platform adapters
Windows/Linux implementations. They report capabilities and unsupported operations explicitly.

## 4. Concurrency
- Never perform filesystem scans, deletion, or long native operations on the GUI thread.
- Python worker orchestration must support cancellation and progress.
- Native callbacks must not call Qt directly.
- Define callback lifetime and thread affinity explicitly.
- Do not hold global locks while invoking user callbacks.
- Avoid detached native threads; task ownership and shutdown must be deterministic.

## 5. Process and privilege model
On Windows, per [ADR-0005](DECISIONS.md), the application requests UAC Administrator elevation once at startup (`main.py` via `ShellExecuteExW("runas")` with loop protection) so all Windows NT memory-management operations (`SeProfileSingleProcessPrivilege`, `SeIncreaseQuotaPrivilege`, `SeDebugPrivilege`) and HKLM tasks run without per-operation UAC prompts. If UAC is declined (or in automated `--no-elevate` / headless runs), the GUI runs cleanly in Standard User mode and falls back to the native `jc_mem_helper.exe` helper where needed. On Linux, the GUI runs unprivileged by default.

## 6. Error handling
Use explicit result types and error codes. Never panic or unwind across the C ABI (`ffi_guard` / `catch_unwind`). Preserve OS error codes and provide safe human-readable messages.

## 7. Dependency direction
UI -> application -> native wrapper -> native API -> core/platform.
Lower layers must not import higher layers. Platform adapters must not depend on GUI code.

## 8. Build boundaries
Cargo builds the native shared library (`junkscleaner_native.dll` / `libjunkscleaner_native.so`), `jc_mem_helper.exe`, and native Rust tests from `src/rust/`. Python packaging builds the UI application and bundles the matching native library. Build architecture (`x64`/`ARM64`) and platform must match. Do not assume one binary works on both Windows and Linux.

## 9. Design decisions to record
Use `docs/DECISIONS.md` for ADRs. Record changes to ABI, privilege model, dependency choices, data locations, supported platforms, and packaging.
