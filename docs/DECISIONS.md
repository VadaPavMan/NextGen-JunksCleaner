# Architecture Decision Records

Record material decisions here. Newest decisions go first. Use status: Proposed, Accepted, Superseded, or Rejected.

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
