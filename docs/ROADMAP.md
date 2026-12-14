# Development Roadmap

Roadmap is milestone-based. Do not begin later milestones by building UI placeholders that imply working functionality.

## M0 — Repository and engineering foundation
- [x] Establish repository structure and license decision.
- [x] Add AGENTS.md and architecture docs.
- [x] Set up CMake and Python packaging.
- [x] Add formatting, lint, and CI skeleton.
- [x] Create native ABI version and capability discovery.
- [x] Add test harness and safe temporary fixture utilities.

**Exit:** Clean builds on Windows and Linux CI; ABI smoke test passes. [PASSED]

## M1 — Native platform and monitoring foundation
- [x] OS/architecture detection.
- [x] System snapshot API.
- [x] CPU, memory, disk metrics.
- [x] Python native wrapper.
- [x] Dashboard with metric unavailable states.
- [x] Unit and integration tests.

**Exit:** Accurate, labelled metrics on declared supported platforms. [PASSED]

## M2 — Safe cleanup MVP
- [x] Cleanup target registry.
- [x] Conservative temp-file discovery.
- [x] Candidate validation and path containment.
- [x] Preview model.
- [x] User confirmation.
- [x] Safe deletion and partial-result reporting.
- [x] Cancellation and audit history.

**Exit:** Safety tests pass; no out-of-scope deletion possible in test suite. [PASSED]

## M3 — GUI product foundation
- [x] Main window and navigation.
- [x] Dashboard, cleaner and activity pages.
- [x] Settings persistence.
- [x] Theme and accessibility pass.
- [x] Background workers and graceful shutdown.

**Exit:** Complete end-to-end scan/preview/clean flow on Windows and Linux. [PASSED]

## M4 — Storage analyzer, Disk Space cleanup & process visibility
- [x] Volume overview.
- [x] Directory size scan & category breakdown with exclusions and cancellation.
- [x] Deep Cleanup multi-target backend, Large File Cleanup backend, and 3-stage SHA-256 Duplicate Cleanup backend.
- [ ] Process list/basic metrics with permission handling.
- [x] Disk Space GUI page integration.

**Exit:** Bounded resource usage and tested filesystem boundary handling.

## M5 — Advanced memory operations research
- [x] Research each Windows operation and API support.
- [x] Research Linux semantics; do not assume drop_caches is beneficial.
- [x] Define operation-specific risk, privilege and UX.
- [x] Benchmark on controlled workloads.
- [x] Implement only justified, safe, testable operations.

**Exit:** Evidence-based feature decision; unsupported operations remain unavailable. [PASSED]

## M6 — Packaging and release
- [ ] Windows portable/package build.
- [ ] Linux AppImage or distribution packages.
- [ ] Clean VM install/upgrade/uninstall tests.
- [ ] Code signing strategy and checksums.
- [ ] Release QA report and support matrix.

## M7 — Optional later features
- [ ] Tray mode.
- [ ] Scheduled cleanup.
- [ ] Browser/app cache cleaners with explicit per-app rules.
- [ ] Startup manager (read-only first).
- [ ] CLI mode using shared services.
- [x] Application Uninstaller & safe leftover scanner (Windows; Win32, MSI/UserData, Store/AppX, Force Removal, and scoped preview-first file & per-app registry leftover cleanup).

## M8 — Native Core Migration (C/C++ to Rust — Complete)
See [`docs/RUST_MIGRATION_PLAN.md`](RUST_MIGRATION_PLAN.md) (`ADR-0007` Accepted):
- [x] Part 1: Rust Cargo workspace, full `#[repr(C)]` C ABI mirror & capability/version exports
- [x] Part 2: Path safety engine & Quick Junk Cleaner
- [x] Part 3: System snapshot, hardware inventory & PDH/`/proc` telemetry
- [x] Part 4: Native memory cleaner (7-area WinMemoryCleaner parity + Linux) & `jc_mem_helper.exe`
- [x] Part 5: Disk Space volumes, multi-target Deep Cleanup & Disk Space Analysis
- [x] Part 6: Large File finder, 3-stage SHA-256 Duplicate engine & TOCTOU Path Cleanup
- [x] Part 7: Uninstaller core (Win32/MSI discovery, RGBA icon extraction, dir size, safe process exec)
- [x] Part 8: Microsoft Store (WinRT `PackageManager`) AppX & deep file/registry leftover engine
- [x] Part 9: Benchmarks, `ffi.py`/`memory.py` default load path switch, CI/docs cutover & legacy C++ retirement
