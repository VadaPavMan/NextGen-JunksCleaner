# Architecture Decision Records

Record material decisions here. Newest decisions go first. Use status: Proposed, Accepted, Superseded, or Rejected.

## ADR-0007: Migrate Native Operational Core from C/C++17 to Rust
- **Status:** Accepted (2026-12-13; Parts 1–9 complete, benchmarks verified, legacy C/C++ retired)
- **Context:** JunksCleaner's core engines (Disk Space analysis, multi-target Deep Cleanup, Large File & 3-stage Duplicate SHA-256 cleanup, 7-area WinMemoryCleaner parity + `jc_mem_helper.exe`, PDH/proc telemetry, and Geek-Uninstaller-grade Win32/MSI/WinRT-AppX & leftover engine) previously totaled ~13.3k lines of C/C++17 (`src/native/`). Moving these system-level backend operations to Rust provides compile-time memory/thread safety across path/buffer/WinRT/NT boundaries, typed WinRT `PackageManager` bindings (`windows` crate), fast native SHA-256 (`sha2`), and cleaner cross-platform maintainability while keeping the PySide6 UI untouched.
- **Decision:**
  1. **Workspace & Interface Continuity:** Implement the entire native core and `jc_mem_helper.exe` in a Rust 2024 Cargo workspace under `src/rust/` (`jc_abi`, `jc_core`, `jc_platform_windows`, `jc_platform_linux`, `jc_ffi`, `jc_mem_helper`) exporting the **exact same 38 C ABI functions and 68 `#[repr(C)]` types** consumed by `app/junkscleaner/native/ffi.py`.
  2. **UI Isolation:** Keep Python/PySide6 GUI, Qt workers, and Python service contracts unchanged throughout migration.
  3. **Safety & Dependencies:** Deny implicit `unsafe` inside `unsafe fn` (`#![deny(unsafe_op_in_unsafe_fn)]`), enforce `std::panic::catch_unwind` at every `extern "C"` boundary, preserve all `SECURITY.md` + `ADR-0005` + `ADR-0006` safeguards, and restrict crates to minimal permissive (`MIT OR Apache-2.0` / `MIT`) dependencies (`windows`, `libc`, `sha2`) documented in `docs/RUST_MIGRATION_PLAN.md`.
  4. **Cutover & Verification:** Completed across Parts 1–9 with controlled Rust vs C++ benchmarks, default Rust binary discovery in `ffi.py` and `services/memory.py`, GitHub Actions CI switched to Cargo + `pytest`, legacy `src/native/` + CMake files retired, and authoritative docs updated.
- **Conflicts Resolved:** `AGENTS.md`, `ARCHITECTURE.md`, `CODING_STANDARDS.md`, `DEVELOPMENT_SETUP.md`, `PRODUCT_SPEC.md`, `TESTING.md`, `API_CONTRACT.md`, `SECURITY.md`, `pyproject.toml`, and `.github/workflows/ci.yml` have all been updated to reflect the Rust Cargo native core.
- **Consequences:** Eliminates manual C++ COM vtable boilerplate (WinRT AppX), removes raw heap/bounds bugs across FFI/path/thread boundaries, unlocks safe parallel scanning/hashing, and preserves zero UI disruption during transition.

## ADR-0006: Disk Space Analysis, Deep Cleanup, Large File & Duplicate Cleanup Safety Model
- Status: Accepted
- Context: Users need full Disk Space management covering four capabilities beyond single-root `user_temp` cleaning: (1) Deep Cleanup (expanded system/app caches, logs, crash dumps, shader/thumbnail caches, Windows Update download cache, Recycle Bin opt-in, and closed-browser cache-only cleanup), (2) Disk Space Analysis across fixed local drives and folders, (3) Large File Cleanup across fixed drives or user-selected folders, and (4) Duplicate File Cleanup using multi-stage content hashing. Scanning whole fixed drives and user folders conflicts with the initial conservative rule in `SECURITY.md` that forbade any path outside narrow temp roots.
- Decision:
  1. **Mandatory Preview & Manual Selection:** Large File Cleanup and Duplicate Cleanup are read-only during scanning. Nothing is ever auto-deleted; duplicate groups expose all copies so users manually select which copies to keep vs delete (defaulting to keeping at least one copy unless explicitly overridden).
  2. **OS Recycle Bin / Trash Default:** Confirmed deletions in Large File Cleanup and Duplicate Cleanup default to moving files to the OS Recycle Bin (`SHFileOperationW` on Windows) or FreeDesktop Trash (`XDG_DATA_HOME/Trash` on Linux), with an explicit permanent-delete mode option.
  3. **Immutable OS & Program Blocklist:** Both scanning (by default) and execution (unconditionally) reject protected OS/program paths (`C:\Windows`, `Program Files`, `Program Files (x86)`, `WinSxS`, `System Volume Information`, `$Recycle.Bin`, `pagefile.sys`/`hiberfil.sys`/`swapfile.sys`, `NTUSER.DAT`, `/bin`, `/sbin`, `/usr`, `/lib*`, `/boot`, `/etc`, `/proc`, `/sys`, `/dev`, `/run`, `/snap`), symlinks/junctions/reparse points, and active databases/credentials (`Login Data`, `Cookies`, `Bookmarks`, `History`, `.sqlite`/`.db`).
  4. **Closed-Browser & Hardlink Safety:** Browser cache cleanup inspects active browser processes first, cleans only safe cache subdirectories (never profiles/credentials), and reports skipped running browsers. Duplicate detection checks filesystem hardlink identity (`(volume_id, file_index)` on Windows; `(st_dev, st_ino)` on Linux) and verifies partial hash + full SHA-256 so hardlinks are never misclassified as reclaimable duplicates.
- Consequences: Enables complete, modern disk cleanup across Windows and Linux inside the C++ core while preserving TOCTOU revalidation, zero-silent-deletion guarantees, and strict OS integrity protection.

## ADR-0005: Windows startup UAC elevation & full WinMemoryCleaner C++ parity
- Status: Accepted (supersedes ADR-0004)
- Context: Running with Safe Core defaults (Working Sets OFF, excluding critical processes, retiring `CombinedPageList`/`RegistryCache`/`ModifiedFileCache`, and invoking per-action UAC helper) yielded smaller RAM drops (~60% to 50%) than WinMemoryCleaner (~60% to 25%), triggered repeated UAC prompts, and hit Windows `OWNER RIGHTS` Temp ACL permission errors (`Errno 13`) reading elevated helper output back into an unelevated GUI.
- Decision:
  1. Elevate JunksCleaner once at startup on Windows via `ShellExecuteExW("runas")` with a `--jc-uac-attempted` loop guard (respecting `--no-elevate` / test environments and falling back cleanly to Standard User mode if UAC is declined), while also fixing helper Temp ACL inheritance so standard-mode helper IPC remains reliable.
  2. Implement complete WinMemoryCleaner 7-area parity natively in C++ (`platform_memory_windows.cpp`) in the exact execution order: `Working Sets` (`MemoryEmptyWorkingSets` command `2` when exclusion list is empty; per-process `EmptyWorkingSet` when exclusions exist) -> `System File Cache` (`SystemFileCacheInformation` class `21` + `SetSystemFileCacheSize(-1, -1, 0)`) -> `Modified Page List` -> `Standby List` / `Standby Low-Priority` -> `Combined Page List` (class `130`, Win8+) -> `Registry Cache` (class `155`, Win8.1+) -> `Modified File Cache` (`FlushFileBuffers` + fixed-volume write-order/discard FSCTLs), defaulting `memory_areas_mask = 127` and empty exclusion list (`[]`) to match WinMemoryCleaner defaults.
- Consequences: Matches WinMemoryCleaner deep memory reclamation natively in C++ with zero external .NET dependencies and at most one UAC prompt at startup. Trade-off is temporary page-fault I/O after full working-set trimming and elevated GUI process lifetime on Windows.

## ADR-0004: Pure C++ Safe Core memory cleaner with scoped native UAC helper
- Status: Superseded by ADR-0005
- Context: Users need true Windows memory-list management (Flush Modified Page List, Purge Standby List, Purge Low-Priority Standby List, Release System File Cache, plus optional foreground-safe Working-Set trimming) while adhering to `AGENTS.md` (Python/PySide6 UI + C/C++ native core, never elevating the entire GUI process, no undocumented/unverified kernel hacks, no external .NET/GPL-3.0 runtime dependencies).
- Decision: Implement the Safe Core engine purely in C++ (`platform_memory_windows.cpp`) behind the C ABI (`jc_api.h`), paired with a lightweight native Win32 C++ elevated helper executable (`jc_mem_helper.exe` with `requireAdministrator` manifest, built from the same C++ source via CMake) invoked strictly on demand via `ShellExecuteExW("runas")` only when unprivileged sessions request privileged Standby/Modified/File-Cache operations. Foreground window PID and critical OS processes (`Idle`, `System`, `Registry`, `csrss`, `wininit`, `services`, `lsass`, `smss`, `winlogon`) are protected during optional Working-Set trimming. Retire unverified `CombinedPageList`, `RegistryCache`, and volume `DeviceIoControl` FSCTL calls (`JC_MEM_OP_STATUS_UNSUPPORTED`).
- Alternatives: C#/.NET sidecar replicating WinMemoryCleaner verbatim (superseded cleanly by pure C++ per `AGENTS.md` and safety spec).
- Consequences: Zero external runtime/license dependencies, unprivileged GUI by default, single scoped UAC prompt only when needed, and standard-user Working-Set trimming works without elevation.

## ADR-0001: Python GUI and native core
- Status: Proposed
- Context: Project requires a desktop GUI and native system operations across Windows/Linux.
- Decision: PySide6 UI with a C-compatible ABI over a C++ implementation.
- Consequences: Clear separation and testability; ABI and packaging complexity must be managed.

## ADR-0002: Unprivileged GUI by default
- Status: Proposed
- Context: Most UI and monitoring should not need elevated privileges.
- Decision: Run the GUI unprivileged. Request narrowly scoped elevation only for operations that require it.
- Consequences: Some features may be unavailable in normal mode; privileged helper design requires separate security review.

## ADR-0003: Preview before destructive cleanup
- Status: Proposed
- Context: Cleanup can destroy user data if target discovery is incorrect.
- Decision: Every destructive cleanup uses scan, preview, explicit approval, and execution-time revalidation.
- Consequences: More user interaction, substantially safer behaviour.

## ADR template
### ADR-NNNN: Title
- Status:
- Date:
- Context:
- Decision:
- Alternatives:
- Security implications:
- Performance implications:
- Compatibility implications:
- Consequences:
