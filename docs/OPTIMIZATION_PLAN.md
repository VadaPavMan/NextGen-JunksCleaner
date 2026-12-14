# JunksCleaner — Operational Logic Optimization Master Plan

**Goal:** Deeply optimize every performance-, syscall-, memory-, and UI-latency bottleneck across JunksCleaner's Rust core (`src/rust/`), Windows/Linux platform adapters, C ABI / Python FFI layer, background workers, and PySide6 UI views—without changing any of the 38 C ABI symbol signatures, weakening any `docs/SECURITY.md` / `ADR-0005` / `ADR-0006` / `ADR-0007` safety guarantees, altering existing visual themes/UX, or adding unapproved third-party dependencies (`std::thread::scope` provides zero-dependency bounded Rust parallelism).

**Benchmark Harness:** `bench_opt.py` (executed in sandbox directories inside `<Artifact Directory Path>/scratch/` against Cargo `--release` artifacts; real user files are never touched).

---

## Multi-Part Execution Tracker

- [x] **Part 1 — Core Path/Syscall Deduplication, Hardware & COM Caching, and Walk Guard Hygiene** *(Verified)*
- [x] **Part 2 — Disk Space Engine Throughput, Zero-Alloc Filtering & Bounded Parallel Hashing** *(Verified)*
- [x] **Part 3 — Memory Cleaner & Live System/PDH Telemetry Optimization** *(Verified)*
- [x] **Part 4 — Uninstaller Discovery, Directory Sizing, Icon Extraction & Leftover Scan** *(Verified)*
- [x] **Part 5 — Linux Platform Adapter Parity (`/proc` Single-Pass & POSIX `disk.rs`)** *(Verified)*
- [x] **Part 6 — Python FFI Marshaling, Selection Models, Workers & PySide6 UI Batching** *(Verified)*

---

## Pre-Part-1 Baseline vs. Final Post-Part-6 Benchmarks (Windows 11, Cargo `--release`)

| Benchmark Workload | Pre-Part-1 Median | Post-Part-1 Median | Post-Part-2 Median | Post-Part-3 Median | Post-Part-4 Median | Post-Part-6 Median | Total Speedup |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `get_hardware_info` (x200 calls) | `21.38 ms` | `0.93 ms` | `0.95 ms` | `0.94 ms` | `0.95 ms` | `0.94 ms` | `22.7x` |
| `get_system_snapshot` (x200 calls) | `13.68 ms` | `13.77 ms` | `14.47 ms` | `14.69 ms` | `13.21 ms` | `12.86 ms` | `1.06x` |
| `get_device_telemetry` (x100 calls) | `87.61 ms` | `86.93 ms` | `87.89 ms` | `84.86 ms` | `87.70 ms` | `86.77 ms` | `1.01x` |
| `extract_app_icon` (x50 `shell32.dll,0`) | `26.27 ms` | `27.67 ms` | `27.94 ms` | `26.16 ms` | `26.01 ms` | `25.38 ms` | `1.04x` |
| `scan_cleanup_targets` (1,000 files, 40 subdirs) | `288.96 ms` | `103.17 ms` | `101.99 ms` | `100.99 ms` | `99.82 ms` | `99.29 ms` | `2.91x` |
| `scan_large_files` (3,600 files, 480 matches) | `153.33 ms` | `35.70 ms` | `35.93 ms` | `36.61 ms` | `36.09 ms` | `36.36 ms` | `4.22x` |
| `analyze_disk_space` (3,600 files, `max_depth=4`) | `741.69 ms` | `27.44 ms` | `20.59 ms` | `20.90 ms` | `20.02 ms` | `20.74 ms` | `35.8x` |
| `scan_duplicate_files` (480 files / ~30 MB) | `149.42 ms` | `48.58 ms` | `27.31 ms` | `27.11 ms` | `27.45 ms` | `27.43 ms` | `5.45x` |
| `scan_app_leftovers` (40 app files + 60 `.lnk`) | `72.60 ms` | `37.31 ms` | `38.31 ms` | `38.10 ms` | `37.30 ms` | `37.94 ms` | `1.91x` |

*Host read-only uninstaller microbenchmark (146 installed Windows/Store apps, Cargo `--release`, after Part 4): `list_installed_apps(include_system_components=false, calculate_missing_sizes=false)` median `796.62 ms` (`min=715.12 ms`), real 40-icon batch `extract_app_icon` `464.38 ms` (`11.610 ms/icon`, 30 hits).*

*Python Layer Selection Microbenchmarks (2,000 items / 1,000 duplicate groups): `LargeFileSelectionModel` toggle+summary loop `11.977 ms -> 0.222 ms` (`53.9x`); `DuplicateSelectionModel` group-keep+guard loop `95.043 ms -> 2.222 ms` (`42.8x`).*

---

## Part 1 — Core Path/Syscall Deduplication, Hardware & COM Caching, and Walk Guard Hygiene

**Target crates/modules:**
- `src/rust/crates/jc_platform_windows/src/fs_ops.rs`
- `src/rust/crates/jc_platform_windows/src/disk.rs`
- `src/rust/crates/jc_platform_windows/src/monitor.rs`
- `src/rust/crates/jc_platform_windows/src/uninstaller.rs`
- `src/rust/crates/jc_platform_windows/src/uninstaller/leftovers.rs`
- `src/rust/crates/jc_core/src/cleanup_engine.rs`
- `src/rust/crates/jc_core/src/disk_space.rs`

**Planned optimizations (preserving exact safety semantics):**
1. **Single-syscall `is_symlink_or_reparse_point` (`fs_ops.rs`):** Eliminate redundant `std::fs::symlink_metadata(path)` before `GetFileAttributesW`; on Windows `FILE_ATTRIBUTE_REPARSE_POINT` cleanly detects symlinks, junctions, mount points, and AppExecLinks in one Win32 call (with UTF-16 stack/small-vec optimization when `< 248` chars).
2. **Fast non-allocating `has_reparse_point_component` & leaf-only walk protection (`disk.rs`, `disk_space.rs`):**
   - Rewrite `has_reparse_point_component` to reuse a single normalized UTF-16 buffer (truncating/restoring trailing NUL at each `\`) instead of allocating `PathBuf` + `String` + `Vec<u16>` per path segment.
   - Add `plat_disk::is_protected_leaf_filename` / root-prechecked subtree protection so `walk_files_recursive` and `analyze_disk_space` validate `root_dir` once at entry (`has_reparse_point_component` + `is_protected_system_subtree`) and skip redundant ancestor re-walks per matched file when every directory along the DFS path already passed `!ent.is_reparse_or_symlink` and `!is_protected_system_subtree`!
   - Hoist the `Vec<DiskDirEntry>` buffer outside the DFS `while let Some(...)` loops in `walk_files_recursive` and `analyze_disk_space` so directories reuse capacity instead of allocating a fresh vector per folder.
3. **Eliminate redundant per-entry syscalls in Quick Cleaner (`cleanup_engine.rs`):**
   - `scan_dir_recursive` currently performs 4–5 metadata/canonicalize calls per entry (`is_symlink_or_reparse_point` + `fs::symlink_metadata` + `is_contained_within_root` [`fs::canonicalize`!] + `is_file_locked`).
   - Verify `target.canon_root` containment cleanly via `fs::symlink_metadata`: since `current_dir` is already canonical-verified and `!meta.file_type().is_symlink() && !is_symlink_or_reparse_point(&path)`, check reparse attributes once (`GetFileAttributesW` + `symlink_metadata` or `file_type`), keep canonical containment fallback strictly for root/uncertain cases, and eliminate redundant `fs::canonicalize` on every regular leaf file inside an already-fenced non-reparse directory!
4. **Static hardware & Windows directory `OnceLock` caching (`monitor.rs`, `uninstaller.rs`):**
   - Cache static host/SMBIOS/CPU/GPU/OS inventory + physical/logical core counts in `OnceLock` inside `capture_hardware_info` (refreshing only `GlobalMemoryStatusEx` total memory if needed, or keeping fast single struct copy).
   - Cache `get_windows_dir_path()` normalized key in `OnceLock` and avoid double `fs::canonicalize` inside `is_safe_app_directory` (`normalize_path_key(&norm)` already had `norm` canonicalized).
5. **Cached shortcut Known Folders & single-activation COM `ShellLink` resolver (`uninstaller/leftovers.rs`):**
   - Cache normalized `FOLDERID_Programs`, `FOLDERID_CommonPrograms`, `FOLDERID_Desktop`, and `FOLDERID_PublicDesktop` roots in `OnceLock` instead of invoking `SHGetKnownFolderPath` + `CoTaskMemFree` 4 times per `is_safe_shortcut_parent` call.
   - Construct a reusable `ShortcutTargetResolver` holding one `IShellLinkW` + `IPersistFile` instance across `scan_shortcuts_dir` instead of calling `CoCreateInstance(&ShellLink)` inside the inner loop for every `.lnk` file.

---

## Part 2 — Disk Space Engine Throughput, Zero-Alloc Filtering & Bounded Parallel Hashing

**Target crates/modules:** `src/rust/crates/jc_core/src/disk_space.rs`, `src/rust/crates/jc_platform_windows/src/disk.rs`

**Planned optimizations:**
1. **`analyze_disk_space` memory & CPU overhaul:**
   - Replace per-directory `ancestor_display_indices: Vec<usize>` cloning with a compact parent-link table (`display_nodes` parent indices propagated once bottom-up or via small parent chain without heap clones).
   - Replace heap-allocated `get_extension_lower(&ent.name)` (`String`) with stack/byte-slice ASCII lowercase extension classification (`classify_filename_category(&ent.name)`) avoiding 1 heap allocation per scanned file!
   - Defer building display string structs or keep bounded heap pruning for files at `depth < max_depth` so non-top files don't force `is_protected_system_path` / `copy_cstr` before truncation (while preserving exact directory rollup bytes/file_count/dir_count).
2. **`scan_large_files` allocation reduction:**
   - Avoid creating `PathBuf` + `String` clones (`full_path_str`, `parent_dir_str`) for non-top-K heap candidates that will be evicted immediately; check `ent.size_bytes` against current full min-heap top *before* allocating strings/checking locks!
   - Run lock status (`plat_disk::is_file_locked`) only on final surviving top-`max_results` items (`<= max_results` calls instead of every size-matching file ever seen!).
3. **`scan_duplicate_files` zero-alloc Stage 1 + bounded `std::thread::scope` Stage 2 & Stage 3:**
   - **Stage 1:** Group lightweight `(PathBuf, u64 size, u64 mtime_ms)` by exact `size_bytes`; defer `full_path_str`, `name`, `parent_dir_str`, `category` formatting strictly to size buckets with `len >= 2` (eliminating ~85–95% of allocations on typical disks).
   - **Stage 2 & Stage 3:** Use raw `[u8; 32]` SHA-256 digests (`HashMap<(u64, [u8; 32]), ...>`) instead of 64-byte hex `String`s until final output formatting; check `is_file_locked` only on final top-`max_groups` duplicate output items; parallelize NTFS `get_file_identity`, 4 KiB head/tail partial hashing, and chunked 256 KiB full SHA-256 across a bounded `std::thread::scope` pool (`min(available_parallelism, 4)`) with shared `AtomicUsize` work index and lock-free `cancel_requested` cooperative polling.

---

## Part 3 — Memory Cleaner & Live System/PDH Telemetry Optimization

**Target crates/modules:** `src/rust/crates/jc_platform_windows/src/memory.rs`, `src/rust/crates/jc_platform_windows/src/monitor.rs`, `app/junkscleaner/services/memory.py`

**Planned optimizations:**
1. **`memory.rs` (`jc_platform_windows`):**
   - Stack/slice ASCII lowercase stem extraction (`stem_matches_ignored_ci`) inside `run_working_set_trim`’s Toolhelp32 process loop without allocating two heap `String`s per process (`szExeFile` comparison directly against lowercased `HashSet` entries).
   - Reuse pre-normalized exclusion `HashSet` + avoid unnecessary `CreateToolhelp32Snapshot` in `count_snapshot_processes` when `GetPerformanceInfo` (`ProcessCount`) already gives exact system process count in one lightweight syscall!
   - Optimize `run_modified_file_cache_flush` stack buffer / fixed drive iteration (`[u16; 512]` instead of heap `vec![]` query + alloc when buffer fits).
2. **`monitor.rs` (`jc_platform_windows`):**
   - Replace double-syscall `read_hklm_string` or repeated `QueryPerformanceCounter`/PDH formatting overhead; audit `sample_disks` (`GetLogicalDriveStringsW` + `GetDriveTypeW` + `GetDiskFreeSpaceExW`) and `capture_system_snapshot` so 1s dashboard polling minimizes kernel & heap churn.
3. **`services/memory.py`:**
   - Optimize exclusion normalization & timer checks (`AutoOptimizeScheduler`), helper JSON decode fast paths.

---

## Part 4 — Uninstaller Discovery, Directory Sizing, Icon Extraction & Leftover Scan

**Target crates/modules:** `src/rust/crates/jc_platform_windows/src/uninstaller.rs`, `uninstaller/appx.rs`, `uninstaller/leftovers.rs`

**Planned optimizations:**
1. **`uninstaller.rs` registry & size hot paths:**
   - Avoid repeated `normalize_path_key` (`fs::canonicalize`) when checking `is_safe_app_directory` during bulk enumeration (use fast lexical normalized key + single canonicalize per candidate directory, deduplicating queries for identical install roots).
   - Hoist reusable `Vec<DiskDirEntry>` in `calculate_dir_size_bounded` (BFS/DFS stack) instead of allocating a new `Vec` per subdirectory.
   - Cache current user SID (`get_current_user_sid`) in `OnceLock` instead of querying process token + `ConvertSidToStringSidW` on every call.
2. **Icon extraction GDI batch hygiene (`render_hicon_to_rgba32` / `extract_app_icon`):**
   - Minimize GDI object churn (`CreateDIBSection` / `FillRect`) or reuse buffer cleanly; measure per-icon cost and skip redundant `GetIconInfo` work where possible.
3. **AppX & Leftovers (`appx.rs`, `leftovers.rs`):**
   - Single-pass XML attribute/tag scan on `AppxManifest.xml` without intermediate string allocations.
   - Hoist `Vec<DiskDirEntry>` across `collect_files_in_approved_dir` and `scan_appdata_base`; cache `normalize_path_key(&norm_install_loc)`.

---

## Part 5 — Linux Platform Adapter Parity

**Target crates/modules:** `src/rust/crates/jc_platform_linux/src/{disk.rs, fs_ops.rs, memory.rs, monitor.rs}`

**Verified optimizations & cross-target lint fixes (`cargo clippy --target x86_64-unknown-linux-gnu --all-targets -- -D warnings`):**
1. **`fs_ops.rs` & `memory.rs`:**
   - Added stack-buffered proc/sys readers (`read_proc_or_sys_bytes`, `read_proc_first_line`) and stack C-path helper (`with_c_path` `[u8; 512]` fast path) in `fs_ops.rs` for zero-alloc `is_symlink_or_reparse_point` (`lstat`), `is_file_locked`, and clean `Cow<'_, str>` `normalize_cmp_path_cow` / `is_forbidden_os_root` prefix checks.
   - Consolidated `/proc/meminfo` parsing into shared single-pass `memory::parse_meminfo_bytes` with bitmask early-exit (`break` as soon as target fields are seen) reused across `capture_memory_details`, `sample_memory`, and `capture_hardware_info`; resolved `clippy::too_many_arguments` in `add_report` cleanly via `OpReportSpec`.
2. **`monitor.rs` (`/proc`, `/sys`, and hardware cache):**
   - Replaced `fs::read_to_string("/proc/stat")` + `Vec<u64>` with `read_proc_first_line::<256>` + scalar `parse_proc_stat_bytes` (stopping after line 1); eliminated per-line `Vec` / `String` allocations in `read_net_totals` (`/proc/net/dev`) and `read_disk_totals` (`/proc/diskstats`), and fixed `clippy::manual_strip` plus `xvda`/`mmcblk` matching in `is_whole_block_device`.
   - Cached static hardware inventory (`CACHED_HW` `OnceLock` in `capture_hardware_info` with early exit in `/proc/cpuinfo`) and resolved GPU (`card0..3`) / CPU thermal sensor paths (`x86_pkg_temp`/`k10temp`/`coretemp`/`zenpower` priority, fallback `thermal_zone0`) in `OnceLock` reading values on stack `[u8; 64]` buffers.
3. **`disk.rs` (POSIX walk, mounts & XDG Trash):**
   - Replaced per-component `PathBuf` allocations in `has_reparse_point_component` with an in-place `[u8; 512]` `libc::lstat` prefix walk (keeping `PathBuf` fallback for `..`, relative, or >= 512-byte paths); switched `enumerate_directory_inner` to `dir_path.join(ent.file_name())` (preserving non-UTF-8 POSIX names and safe non-negative timestamps).
   - Replaced global non-thread-safe `setmntent`/`getmntent` in `enumerate_volumes` with thread-safe `parse_proc_mounts_bytes` + octal mount-path unescaping (`\040`), replaced per-`/proc/<pid>` `HashSet<String>` allocation with zero-alloc stack `snapshot_running_browsers`, hoisted XDG Trash directory creation once per `move_batch_to_trash` with streamed `.trashinfo` writes, and fixed `clippy::question_mark` and `statvfs` target casts.

---

## Part 6 — Python FFI Boundary, Selection Models, Workers & PySide6 UI Batching

**Target modules:** `app/junkscleaner/native/ffi.py`, `app/junkscleaner/services/disk_space.py`, `app/junkscleaner/views/{cleaner_page.py, uninstaller_page.py, disk_space_tabs/*.py}`

**Verified optimizations:**
1. **FFI marshaling (`ffi.py`):**
   - Added UTF-8 boundary-safe `_encode_cstr`, switched batch C struct array encoding loops to `zip(c_arr, items, strict=True)` (one ctypes proxy per item, skipping array creation when `items` is empty), and switched batch decoding loops (`scan_*`, `list_installed_apps`, `analyze_disk_space`, `scan_app_*`) to bounded pointer slices (`res.items[:count]` when `count > 0`) with locally bound `bytes.decode` and cached enum maps.
2. **Selection models (`services/disk_space.py`):**
   - Maintained incremental `_selected_bytes`, `total_count`, `total_group_count`, `selected_count()`, `_group_by_id`, `_group_selected_counts`, and `_full_delete_groups` in `LargeFileSelectionModel` (`11.977 ms -> 0.222 ms`, `53.9x`) and `DuplicateSelectionModel` (`95.043 ms -> 2.222 ms`, `42.8x`).
3. **PySide6 UI update batching (`cleaner_page.py`, `uninstaller_page.py`, `disk_space_tabs/*.py`):**
   - Wrapped bulk `QTableWidget` / `QTreeWidget` population, batch updates, and select/deselect operations in `setUpdatesEnabled(False)` + `blockSignals(True)` + `setSortingEnabled(False)` (`try ... finally` restored); indexed `UninstallerPage` rows by `_app_row_items` (`item.row()`) and `_items_by_icon_source` for $O(1)$ enrichment updates; eliminated per-row `QColor` creation and redundant badge `unpolish`/`polish` repaints; avoided throwaway list copies across summary methods.
