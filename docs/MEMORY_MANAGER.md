# Memory Manager Specification

## 1. Purpose
Provide accurate memory visibility and a small set of clearly explained, optional maintenance actions. Monitoring is the primary feature; optimization is secondary.

## 2. Metrics
Use platform-specific sources and label them correctly:
- Physical memory total, in-use, available, and memory load percentage (`GlobalMemoryStatusEx`).
- System cache, committed memory, and commit limit (`GetPerformanceInfo` on Windows, `/proc/meminfo` on Linux).
- Standby, modified, free, and zeroed page lists where exposed by `NtQuerySystemInformation(SystemMemoryListInformation)` (never inferred from `GlobalMemoryStatusEx`).
- Swap/pagefile use and capacity.

Do not merge unlike metrics into one "RAM used" value without explanation.

## 3. Windows operations
- **Trim selected process working sets (`JC_MEM_OP_WORKING_SETS`)**: Uses documented Win32 `CreateToolhelp32Snapshot` + `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA)` + `EmptyWorkingSet()`, honoring configurable process exclusions and recording per-process results without terminating or altering process priorities.
- **Trim system file cache (`JC_MEM_OP_SYSTEM_CACHE`)**: Uses documented `SetSystemFileCacheSize((SIZE_T)-1, (SIZE_T)-1, 0)` with scoped `SeIncreaseQuotaPrivilege`.
- **Purge standby list / low-priority standby list (`JC_MEM_OP_STANDBY_LIST`, `JC_MEM_OP_STANDBY_LOW_PRIORITY`)**: Opt-in advanced operations using `NtSetSystemInformation(SystemMemoryListInformation)` with scoped `SeProfileSingleProcessPrivilege` (Windows Vista+).
- **Flush modified page list (`JC_MEM_OP_MODIFIED_LIST`)**: Opt-in advanced operation flushing dirty pages to backing store via `NtSetSystemInformation(SystemMemoryListInformation, MemoryFlushModifiedList)` with scoped `SeProfileSingleProcessPrivilege` (Windows Vista+).
- **Combine identical memory pages (`JC_MEM_OP_COMBINED_LIST`)**: Opt-in specialized operation via `NtSetSystemInformation(SystemCombinePhysicalMemoryInformation)` with scoped `SeProfileSingleProcessPrivilege` (Windows 8+).
- **Reconcile registry hive buffers (`JC_MEM_OP_REGISTRY_CACHE`)**: Opt-in specialized operation via `NtSetSystemInformation(SystemRegistryReconciliationInformation)` (Windows 8.1+, elevated). Does not delete or clean registry entries.
- **Flush volume file-system buffers (`JC_MEM_OP_MODIFIED_FILE_CACHE`)**: Opt-in storage flush using documented `CreateFileW` + `FlushFileBuffers()` on fixed volumes (requires Administrator privileges). Not a general RAM purge.

## 4. Linux operations
Monitoring uses `/proc/meminfo` with documented parsing and fallback. `drop_caches` is opt-in and requires root privileges; it is never enabled by default. Windows-only operations (`WORKING_SETS`, `COMBINED_LIST`, `REGISTRY_CACHE`) explicitly return `JC_MEM_OP_STATUS_UNSUPPORTED` / `JC_ERROR_UNSUPPORTED`.

## 5. UX language & opt-in safety
- Only low-risk working-set trimming is checked by default; all advanced cache/native NT operations require explicit user opt-in and confirmation.
- Avoid misleading labels such as "Boost", "Delete junk RAM", "Permanently free all RAM", or guaranteed speed/FPS claims.
- Explain clearly that standby and file-system cache are useful caches whose purging may cause temporary disk I/O and slower launches.

## 6. Measurement & benchmarking
Capture before/after `jc_memory_details_t` snapshots around every individual operation. `BenchmarkRunner` executes each selected operation independently, recording duration, native status, and available/standby/cache deltas while noting that concurrent OS activity affects observed numbers.

## 7. Automation
Automatic memory optimization remains disabled by default.
