"""Memory management orchestration service: native Rust Safe Core, scoped UAC helper,
foreground-protected exclusions, auto-optimization scheduler, and benchmarking.
"""

import ctypes
import gc
import json
import logging
import os
import platform
import shutil
import tempfile
import threading
import time
import uuid
from collections import deque
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from typing import Any
from unittest.mock import NonCallableMock

from junkscleaner.core.config import (
    DEFAULT_EXCLUDED_PROCESSES,
    WIN_MEMORY_CLEANER_DEFAULT_MASK,
    ConfigManager,
)
from junkscleaner.core.elevation import is_process_elevated, launch_elevated
from junkscleaner.native.ffi import NativeCore, get_native_core
from junkscleaner.native.types import (
    JcMemoryCleanExResult,
    JcMemoryCleanResult,
    JcMemoryDetails,
    JcMemoryDetailsValidityFlags,
    JcMemoryOperationFlags,
    JcMemoryOpReport,
    JcMemoryOpStatus,
    JcStatus,
    format_bytes,
    format_signed_bytes,
)
from junkscleaner.services.activity_store import get_default_activity_store

logger = logging.getLogger(__name__)

SAFE_CORE_DEFAULT_MASK: int = int(
    JcMemoryOperationFlags.MODIFIED_LIST
    | JcMemoryOperationFlags.STANDBY_LIST
    | JcMemoryOperationFlags.SYSTEM_CACHE
)

WINMEM_PARITY_DEFAULT_MASK: int = WIN_MEMORY_CLEANER_DEFAULT_MASK

# Mem Reduct REDUCT_MASK_DEFAULT parity: trims Working Sets, System File Cache,
# Low-Priority Standby List, Combined Page Lists, Registry Cache, Modified File Cache
# while avoiding full Standby/Modified freezes by default.
MEM_REDUCT_DEFAULT_MASK: int = int(
    JcMemoryOperationFlags.WORKING_SETS
    | JcMemoryOperationFlags.SYSTEM_CACHE
    | JcMemoryOperationFlags.STANDBY_LOW_PRIORITY
    | JcMemoryOperationFlags.COMBINED_LIST
    | JcMemoryOperationFlags.REGISTRY_CACHE
    | JcMemoryOperationFlags.MODIFIED_FILE_CACHE
)

PRIVILEGED_MEMORY_MASK: int = int(
    JcMemoryOperationFlags.WORKING_SETS
    | JcMemoryOperationFlags.SYSTEM_CACHE
    | JcMemoryOperationFlags.STANDBY_LIST
    | JcMemoryOperationFlags.MODIFIED_LIST
    | JcMemoryOperationFlags.COMBINED_LIST
    | JcMemoryOperationFlags.REGISTRY_CACHE
    | JcMemoryOperationFlags.MODIFIED_FILE_CACHE
    | JcMemoryOperationFlags.STANDBY_LOW_PRIORITY
)


def find_mem_helper(native_core: NativeCore | None = None) -> Path | None:
    """Locate the elevated UAC memory helper (jc_mem_helper.exe)."""
    if platform.system() != "Windows":
        return None

    candidates: list[Path] = []
    lib_path = getattr(native_core, "lib_path", None)
    if isinstance(lib_path, (Path, str)):
        candidates.append(Path(lib_path).parent / "jc_mem_helper.exe")

    env_dir = os.environ.get("JC_NATIVE_LIB_DIR")
    if env_dir:
        candidates.append(Path(env_dir) / "jc_mem_helper.exe")

    base = Path(__file__).resolve()
    repo_root = base.parents[3]
    candidates.extend(
        [
            base.parents[1] / "native" / "bin" / "jc_mem_helper.exe",
            repo_root / "src" / "rust" / "target" / "release" / "jc_mem_helper.exe",
            repo_root / "src" / "rust" / "target" / "debug" / "jc_mem_helper.exe",
            Path.cwd() / "src" / "rust" / "target" / "release" / "jc_mem_helper.exe",
            Path.cwd() / "src" / "rust" / "target" / "debug" / "jc_mem_helper.exe",
        ]
    )

    for cand in candidates:
        try:
            if cand.is_file():
                return cand.resolve()
        except OSError:
            continue
    return None


@dataclass(frozen=True)
class MemoryOperationSpec:
    """Metadata describing a Safe Core memory operation's API contract and trade-offs."""

    flag: JcMemoryOperationFlags
    label: str
    privilege_level: str
    is_advanced: bool
    api_summary: str
    description: str
    tradeoff_warning: str


MEMORY_OPERATION_SPECS: dict[JcMemoryOperationFlags, MemoryOperationSpec] = {
    JcMemoryOperationFlags.WORKING_SETS: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.WORKING_SETS,
        label="Trim Working Sets",
        privilege_level="Admin",
        is_advanced=True,
        api_summary="NtSetSystemInformation(80, MemoryEmptyWorkingSets=2) / EmptyWorkingSet",
        description=(
            "Moves pages out of all user & system working sets (when exclusions are empty) "
            "or non-excluded background apps into Modified/Standby."
        ),
        tradeoff_warning=(
            "Delivers maximum RAM % reduction; may cause brief page faults on next app focus."
        ),
    ),
    JcMemoryOperationFlags.SYSTEM_CACHE: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.SYSTEM_CACHE,
        label="Release System File Cache",
        privilege_level="Admin",
        is_advanced=False,
        api_summary="NtSetSystemInformation(21) & SetSystemFileCacheSize(-1, -1, 0)",
        description=(
            "Flushes the Windows kernel system file cache working set and resets cache limits."
        ),
        tradeoff_warning="May briefly increase disk reads when re-accessing cached files.",
    ),
    JcMemoryOperationFlags.MODIFIED_LIST: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.MODIFIED_LIST,
        label="Flush Modified Page List",
        privilege_level="Admin",
        is_advanced=False,
        api_summary="NtSetSystemInformation(SystemMemoryListInformation=80, cmd=3)",
        description=(
            "Writes dirty modified pages to storage/pagefile so trimmed pages become clean "
            "standby pages ready for purging."
        ),
        tradeoff_warning="Generates brief disk write I/O while flushing dirty buffers.",
    ),
    JcMemoryOperationFlags.STANDBY_LIST: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.STANDBY_LIST,
        label="Purge Standby List",
        privilege_level="Admin",
        is_advanced=False,
        api_summary="NtSetSystemInformation(SystemMemoryListInformation=80, cmd=4)",
        description=(
            "Releases all cached standby pages (all priorities) into Free physical memory."
        ),
        tradeoff_warning=(
            "Cached files will be re-read from disk if opened again (normal OS cache rebuild)."
        ),
    ),
    JcMemoryOperationFlags.STANDBY_LOW_PRIORITY: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.STANDBY_LOW_PRIORITY,
        label="Purge Low-Priority Standby List",
        privilege_level="Admin",
        is_advanced=False,
        api_summary="NtSetSystemInformation(SystemMemoryListInformation=80, cmd=5)",
        description=(
            "Gently releases only lowest-priority standby pages while keeping hot standby intact."
        ),
        tradeoff_warning="Not needed when full Purge Standby List is already enabled.",
    ),
    JcMemoryOperationFlags.COMBINED_LIST: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.COMBINED_LIST,
        label="Combine Page List",
        privilege_level="Admin",
        is_advanced=True,
        api_summary="NtSetSystemInformation(SystemCombinePhysicalMemoryInformation=130)",
        description=(
            "Combines identical physical memory pages across processes (Windows 8+ page merging)."
        ),
        tradeoff_warning="Windows 8+ only; consumes brief CPU to scan duplicate memory pages.",
    ),
    JcMemoryOperationFlags.REGISTRY_CACHE: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.REGISTRY_CACHE,
        label="Flush Registry Cache",
        privilege_level="Admin",
        is_advanced=True,
        api_summary="NtSetSystemInformation(SystemRegistryReconciliationInformation=155)",
        description=(
            "Flushes Windows registry hive buffers cached in kernel memory (Windows 8.1+)."
        ),
        tradeoff_warning="Windows 8.1+ only; registry reads will re-populate hive cache cleanly.",
    ),
    JcMemoryOperationFlags.MODIFIED_FILE_CACHE: MemoryOperationSpec(
        flag=JcMemoryOperationFlags.MODIFIED_FILE_CACHE,
        label="Flush Modified File Cache",
        privilege_level="Admin",
        is_advanced=True,
        api_summary="DeviceIoControl(FSCTL_DISCARD_VOLUME_CACHE) & FlushFileBuffers",
        description=(
            "Flushes fixed-volume filesystem write-order and file buffers directly to disk."
        ),
        tradeoff_warning="Flushes fixed drives cleanly; causes brief disk write activity.",
    ),
}

# Canonical execution order:
# Working Sets -> System File Cache -> Modified -> Standby -> Low-Priority Standby
# -> Combined Page List -> Registry Cache -> Modified File Cache
ORDERED_MEMORY_OPERATIONS: tuple[JcMemoryOperationFlags, ...] = (
    JcMemoryOperationFlags.WORKING_SETS,
    JcMemoryOperationFlags.SYSTEM_CACHE,
    JcMemoryOperationFlags.MODIFIED_LIST,
    JcMemoryOperationFlags.STANDBY_LIST,
    JcMemoryOperationFlags.STANDBY_LOW_PRIORITY,
    JcMemoryOperationFlags.COMBINED_LIST,
    JcMemoryOperationFlags.REGISTRY_CACHE,
    JcMemoryOperationFlags.MODIFIED_FILE_CACHE,
)


class ProcessExclusionList:
    """Manages normalized process exclusions for working-set trimming."""

    def __init__(self, initial_names: list[str] | None = None) -> None:
        source = initial_names if initial_names is not None else list(DEFAULT_EXCLUDED_PROCESSES)
        self._stem_keys: set[str] = set()
        self._names: list[str] = self._deduplicate_into_set(source, self._stem_keys)

    @staticmethod
    def normalize(name: str) -> str:
        return name.strip()

    @staticmethod
    def _stem_key(name: str) -> str:
        lower = name.strip().lower()
        if lower.endswith(".exe"):
            return lower[:-4]
        return lower

    @classmethod
    def _deduplicate_into_set(cls, names: list[str], seen_out: set[str]) -> list[str]:
        result: list[str] = []
        for raw in names:
            clean = cls.normalize(raw)
            if not clean:
                continue
            key = cls._stem_key(clean)
            if key not in seen_out:
                seen_out.add(key)
                result.append(clean)
        return result

    def items(self) -> list[str]:
        return list(self._names)

    def add(self, name: str) -> bool:
        clean = self.normalize(name)
        if not clean:
            return False
        key = self._stem_key(clean)
        if key in self._stem_keys:
            return False
        self._stem_keys.add(key)
        self._names.append(clean)
        return True

    def remove(self, name: str) -> bool:
        key = self._stem_key(name)
        if key not in self._stem_keys:
            return False
        self._stem_keys.discard(key)
        self._names = [item for item in self._names if self._stem_key(item) != key]
        return True

    def reset_defaults(self) -> None:
        self._stem_keys.clear()
        self._names = self._deduplicate_into_set(list(DEFAULT_EXCLUDED_PROCESSES), self._stem_keys)


@dataclass(frozen=True)
class MemoryCleanAuditEntry:
    """Historical audit entry for a memory optimization operation."""

    timestamp_iso: str
    result: JcMemoryCleanResult | JcMemoryCleanExResult
    status: str

    @property
    def summary_text(self) -> str:
        if isinstance(self.result, JcMemoryCleanExResult):
            avail_b = format_bytes(self.result.before_details.physical_available_bytes)
            avail_a = format_bytes(self.result.after_details.physical_available_bytes)
            delta = self.result.available_delta_display
            standby_b = self.result.before_details.standby_bytes
            standby_a = self.result.after_details.standby_bytes
            standby_info = ""
            if standby_b > 0 or standby_a > 0:
                standby_info = f" | Standby: {format_signed_bytes(standby_a - standby_b)}"
            return (
                f"{self.status} | Available: {avail_b} -> {avail_a} ({delta}){standby_info} "
                f"| Duration: {self.result.total_duration_ms} ms"
            )
        return (
            f"{self.status} | Reclaimed: {self.result.bytes_reclaimed_display} "
            f"| Used: {self.result.before_used_display} -> {self.result.after_used_display}"
        )


@dataclass(frozen=True)
class MemoryBenchmarkEntry:
    """Independent benchmark measurement for a single memory operation."""

    operation: JcMemoryOperationFlags
    label: str
    report: JcMemoryOpReport
    standby_before_bytes: int
    standby_after_bytes: int
    modified_before_bytes: int
    modified_after_bytes: int
    cache_before_bytes: int
    cache_after_bytes: int
    note: str

    @property
    def standby_delta_display(self) -> str:
        return format_signed_bytes(self.standby_after_bytes - self.standby_before_bytes)

    @property
    def cache_delta_display(self) -> str:
        return format_signed_bytes(self.cache_after_bytes - self.cache_before_bytes)


class MemoryAutoOptimizer:
    """Evaluates opt-in interval and low-memory triggers (excluding working-set trims on timers)."""

    LOW_MEMORY_COOLDOWN_SECONDS: float = 300.0

    def __init__(self, now: float | None = None) -> None:
        base = time.monotonic() if now is None else now
        self.last_interval_run: float = base
        self.last_low_mem_run: float = base

    def reset_timers(self, now: float | None = None) -> None:
        base = time.monotonic() if now is None else now
        self.last_interval_run = base
        self.last_low_mem_run = base

    def evaluate(
        self,
        free_percent: float,
        interval_hours: int,
        low_free_percent: int,
        now: float | None = None,
    ) -> str | None:
        """Return 'Schedule' or 'LowMemory' if an optimization trigger fires, else None."""
        cur = time.monotonic() if now is None else now

        if interval_hours > 0 and (cur - self.last_interval_run) >= interval_hours * 3600.0:
            self.last_interval_run = cur
            return "Schedule"

        if (
            low_free_percent > 0
            and free_percent < float(low_free_percent)
            and (cur - self.last_low_mem_run) >= self.LOW_MEMORY_COOLDOWN_SECONDS
        ):
            self.last_low_mem_run = cur
            return "LowMemory"

        return None


class BenchmarkRunner:
    """Measures each selected memory operation independently with before/after snapshots."""

    DYNAMIC_NOTE = (
        "Memory metrics are dynamic; concurrent OS or application allocations "
        "may affect observed deltas. Released cache may be repopulated by Windows."
    )

    def __init__(
        self,
        native_core: NativeCore,
        execute_fn: Any | None = None,
    ) -> None:
        self._native_core = native_core
        self._execute_fn = execute_fn

    def run(
        self,
        operations: JcMemoryOperationFlags | int,
        excluded_processes: list[str] | None = None,
    ) -> list[MemoryBenchmarkEntry]:
        mask = JcMemoryOperationFlags(operations)
        entries: list[MemoryBenchmarkEntry] = []

        for op in ORDERED_MEMORY_OPERATIONS:
            if not (mask & op):
                continue
            if self._execute_fn is not None:
                ex_res = self._execute_fn(
                    operations=op,
                    excluded_processes=excluded_processes,
                    trim_own_working_set=False,
                )
            else:
                ex_res = self._native_core.execute_memory_operations(
                    operations_mask=op,
                    excluded_processes=excluded_processes,
                    trim_own_working_set=False,
                )
            if ex_res is None or not ex_res.op_reports:
                continue
            rep = ex_res.op_reports[0]
            spec = MEMORY_OPERATION_SPECS.get(op)
            label = spec.label if spec else op.name or str(int(op))
            entries.append(
                MemoryBenchmarkEntry(
                    operation=op,
                    label=label,
                    report=rep,
                    standby_before_bytes=ex_res.before_details.standby_bytes,
                    standby_after_bytes=ex_res.after_details.standby_bytes,
                    modified_before_bytes=ex_res.before_details.modified_bytes,
                    modified_after_bytes=ex_res.after_details.modified_bytes,
                    cache_before_bytes=ex_res.before_details.system_cache_bytes,
                    cache_after_bytes=ex_res.after_details.system_cache_bytes,
                    note=self.DYNAMIC_NOTE,
                )
            )
        return entries


class MemoryCleanerService:
    """Orchestrates native C++ Safe Core memory ops and scoped UAC helper execution."""

    def __init__(
        self,
        native_core: NativeCore | None = None,
        config_mgr: ConfigManager | None = None,
        max_audit_history: int = 100,
        helper_path: Path | None = None,
    ) -> None:
        self._native_core = native_core or get_native_core()
        self._config_mgr = config_mgr
        self._lock = threading.Lock()
        self._audit_history: deque[MemoryCleanAuditEntry] = deque(maxlen=max(10, max_audit_history))

        if config_mgr is not None and config_mgr.config.memory_excluded_processes is not None:
            initial_exclusions = list(config_mgr.config.memory_excluded_processes)
        else:
            initial_exclusions = []
        self._exclusions = ProcessExclusionList(initial_exclusions)

        is_mock = isinstance(self._native_core, NonCallableMock)
        if helper_path is not None:
            self._helper_path: Path | None = Path(helper_path)
        elif is_mock:
            self._helper_path = None
        else:
            self._helper_path = find_mem_helper(self._native_core)

    def has_mem_helper(self) -> bool:
        """Return True when the native elevated UAC helper executable is present."""
        return (
            platform.system() == "Windows"
            and self._helper_path is not None
            and self._helper_path.is_file()
        )

    _WIN_OWN_TRIM_FNS: tuple[Any, Any] | None = None

    @classmethod
    def _get_win_own_trim_fns(cls) -> tuple[Any, Any] | None:
        if cls._WIN_OWN_TRIM_FNS is None and platform.system() == "Windows":
            from ctypes import wintypes

            k32 = ctypes.WinDLL("kernel32", use_last_error=True)
            psapi = ctypes.WinDLL("psapi", use_last_error=True)
            k32.GetCurrentProcess.restype = wintypes.HANDLE
            psapi.EmptyWorkingSet.argtypes = [wintypes.HANDLE]
            psapi.EmptyWorkingSet.restype = wintypes.BOOL
            cls._WIN_OWN_TRIM_FNS = (k32.GetCurrentProcess, psapi.EmptyWorkingSet)
        return cls._WIN_OWN_TRIM_FNS

    @classmethod
    def release_own_memory(cls) -> None:
        """Trim this application's own managed heap and working set safely."""
        gc.collect()
        if platform.system() == "Windows":
            try:
                fns = cls._get_win_own_trim_fns()
                if fns is not None:
                    get_curr, empty_ws = fns
                    empty_ws(get_curr())
            except Exception:
                pass

    def is_elevated(self) -> bool:
        """Check whether the current application process has Administrator / root privileges."""
        return is_process_elevated()

    def get_memory_details(self) -> JcMemoryDetails:
        """Retrieve detailed physical, commit/pagefile, cache, and memory-list metrics."""
        return self._native_core.get_memory_details()

    def get_excluded_processes(self) -> list[str]:
        """Return configured process exclusions for optional working-set trimming."""
        with self._lock:
            return self._exclusions.items()

    def add_excluded_process(self, name: str) -> bool:
        """Add a process name to the exclusion list and persist if configured."""
        with self._lock:
            added = self._exclusions.add(name)
            if added:
                self._persist_exclusions()
            return added

    def remove_excluded_process(self, name: str) -> bool:
        """Remove a process name from the exclusion list and persist if configured."""
        with self._lock:
            removed = self._exclusions.remove(name)
            if removed:
                self._persist_exclusions()
            return removed

    def reset_excluded_processes(self) -> list[str]:
        """Populate critical Windows OS process exclusions (conservative per-process mode)."""
        with self._lock:
            self._exclusions.reset_defaults()
            self._persist_exclusions()
            return self._exclusions.items()

    def clear_excluded_processes(self) -> list[str]:
        """Clear all exclusions to enable full MemoryEmptyWorkingSets trimming."""
        with self._lock:
            self._exclusions = ProcessExclusionList([])
            self._persist_exclusions()
            return self._exclusions.items()

    def _persist_exclusions(self) -> None:
        if self._config_mgr is not None:
            self._config_mgr.config.memory_excluded_processes = self._exclusions.items()
            self._config_mgr.save()

    @staticmethod
    def _derive_ex_status_label(result: JcMemoryCleanExResult) -> str:
        if (
            result.operations_succeeded
            and not result.operations_failed
            and not result.operations_unsupported
        ):
            return "Success"
        if result.operations_succeeded:
            return "Partial Success"
        if result.operations_unsupported == result.operations_attempted:
            return "Unsupported"
        if all(r.op_status == JcMemoryOpStatus.PERMISSION_DENIED for r in result.op_reports):
            return "Permission Denied"
        return "Failed"

    @staticmethod
    def _decode_helper_details(raw: dict[str, Any]) -> JcMemoryDetails:
        return JcMemoryDetails(
            timestamp_ms=int(raw.get("timestamp_ms", 0)),
            validity_flags=JcMemoryDetailsValidityFlags(int(raw.get("validity_flags", 0))),
            memory_load_percent=int(raw.get("memory_load_percent", 0)),
            page_size_bytes=int(raw.get("page_size_bytes", 4096)),
            physical_total_bytes=int(raw.get("physical_total_bytes", 0)),
            physical_available_bytes=int(raw.get("physical_available_bytes", 0)),
            pagefile_total_bytes=int(raw.get("pagefile_total_bytes", 0)),
            pagefile_available_bytes=int(raw.get("pagefile_available_bytes", 0)),
            commit_total_bytes=int(raw.get("commit_total_bytes", 0)),
            commit_limit_bytes=int(raw.get("commit_limit_bytes", 0)),
            system_cache_bytes=int(raw.get("system_cache_bytes", 0)),
            standby_bytes=int(raw.get("standby_bytes", 0)),
            modified_bytes=int(raw.get("modified_bytes", 0)),
            free_bytes=int(raw.get("free_bytes", 0)),
            zeroed_bytes=int(raw.get("zeroed_bytes", 0)),
        )

    @staticmethod
    def _run_elevated_uac_helper(
        exe_path: Path, params: list[str], timeout_ms: int = 120000
    ) -> None:
        """Launch native jc_mem_helper.exe with UAC elevation scoped strictly to one pass."""
        launch_elevated(
            exe_path=exe_path,
            params=params,
            working_dir=exe_path.parent,
            wait_timeout_ms=timeout_ms,
            show_cmd=0,
        )

    @classmethod
    def _decode_helper_result(cls, payload: dict[str, Any]) -> JcMemoryCleanExResult:
        reports: list[JcMemoryOpReport] = []
        for raw_op in payload.get("op_reports", []):
            reports.append(
                JcMemoryOpReport(
                    operation_flag=JcMemoryOperationFlags(int(raw_op.get("operation_flag", 0))),
                    op_status=JcMemoryOpStatus(int(raw_op.get("op_status", 1))),
                    native_status=int(raw_op.get("native_status", 0)),
                    is_ntstatus=bool(raw_op.get("is_ntstatus", False)),
                    duration_ms=int(raw_op.get("duration_ms", 0)),
                    available_before_bytes=int(raw_op.get("available_before_bytes", 0)),
                    available_after_bytes=int(raw_op.get("available_after_bytes", 0)),
                    available_delta_bytes=int(raw_op.get("available_delta_bytes", 0)),
                    items_processed=int(raw_op.get("items_processed", 0)),
                    items_failed=int(raw_op.get("items_failed", 0)),
                    message=str(raw_op.get("message", "")),
                )
            )

        return JcMemoryCleanExResult(
            overall_status=JcStatus(int(payload.get("overall_status", 0))),
            before_details=cls._decode_helper_details(payload.get("before_details", {})),
            after_details=cls._decode_helper_details(payload.get("after_details", {})),
            total_duration_ms=int(payload.get("total_duration_ms", 0)),
            operations_attempted=JcMemoryOperationFlags(
                int(payload.get("operations_attempted", 0))
            ),
            operations_succeeded=JcMemoryOperationFlags(
                int(payload.get("operations_succeeded", 0))
            ),
            operations_failed=JcMemoryOperationFlags(int(payload.get("operations_failed", 0))),
            operations_unsupported=JcMemoryOperationFlags(
                int(payload.get("operations_unsupported", 0))
            ),
            op_reports=reports,
        )

    def _invoke_helper_json(
        self,
        flags: JcMemoryOperationFlags,
        exclusions: list[str],
        trim_own_working_set: bool,
        benchmark: bool = False,
    ) -> Any:
        if not self._helper_path:
            raise FileNotFoundError("Native jc_mem_helper.exe not found.")

        # Use inherited %TEMP% ACLs (avoid tempfile.TemporaryDirectory's 0o700 OWNER RIGHTS,
        # which prevents an unelevated process from reading files created by Administrators)
        # and pre-create result.json owned by the current user before launching UAC helper.
        tmp_path = Path(tempfile.gettempdir()) / f"jc_mem_{uuid.uuid4().hex[:12]}"
        tmp_path.mkdir(parents=True, exist_ok=True)
        try:
            excl_file = tmp_path / "exclusions.txt"
            excl_file.write_text("\n".join(exclusions), encoding="utf-8")
            out_file = tmp_path / "result.json"
            out_file.write_text("", encoding="utf-8")

            args = [
                "--mask",
                str(int(flags)),
                "--exclusions-file",
                str(excl_file),
                "--output-file",
                str(out_file),
            ]
            if trim_own_working_set:
                args.append("--trim-own")
            if benchmark:
                args.append("--benchmark")

            self._run_elevated_uac_helper(self._helper_path, args)

            if not out_file.is_file():
                raise RuntimeError("Elevated memory helper did not write a result report.")
            raw_text = out_file.read_text(encoding="utf-8").strip()
            if not raw_text:
                raise RuntimeError("Elevated memory helper wrote an empty result report.")
            return json.loads(raw_text)
        finally:
            shutil.rmtree(tmp_path, ignore_errors=True)

    def _execute_via_uac_helper(
        self,
        flags: JcMemoryOperationFlags,
        exclusions: list[str],
        trim_own_working_set: bool,
    ) -> JcMemoryCleanExResult:
        payload = self._invoke_helper_json(
            flags=flags,
            exclusions=exclusions,
            trim_own_working_set=trim_own_working_set,
            benchmark=False,
        )
        if trim_own_working_set:
            self.release_own_memory()
        return self._decode_helper_result(payload)

    def clean_detailed(
        self,
        operations: JcMemoryOperationFlags | int,
        excluded_processes: list[str] | None = None,
        trim_own_working_set: bool | None = None,
        allow_uac_elevation: bool = False,
        reason: str = "Manual",
    ) -> JcMemoryCleanExResult:
        """Execute Safe Core memory ops natively, elevating only the scoped helper when needed."""
        flags = JcMemoryOperationFlags(operations)

        # Safety rule §8.1: never run Working Set trimming on automated timers.
        if reason in ("Schedule", "LowMemory"):
            flags &= ~JcMemoryOperationFlags.WORKING_SETS
            if flags == JcMemoryOperationFlags.NONE:
                flags = JcMemoryOperationFlags.STANDBY_LIST

        exclusions = (
            list(excluded_processes)
            if excluded_processes is not None
            else self.get_excluded_processes()
        )
        if trim_own_working_set is not None:
            trim_own = bool(trim_own_working_set)
        elif self._config_mgr is not None:
            trim_own = self._config_mgr.config.memory_trim_own_working_set
        else:
            trim_own = True

        needs_admin = bool(int(flags) & PRIVILEGED_MEMORY_MASK)
        use_helper = (
            allow_uac_elevation
            and needs_admin
            and platform.system() == "Windows"
            and not self.is_elevated()
            and self.has_mem_helper()
        )

        logger.info(
            "Executing memory operations mask=%s exclusions=%d reason=%s helper_uac=%s",
            flags.name,
            len(exclusions),
            reason,
            use_helper,
        )

        if use_helper:
            result = self._execute_via_uac_helper(
                flags=flags,
                exclusions=exclusions,
                trim_own_working_set=trim_own,
            )
        else:
            result = self._native_core.execute_memory_operations(
                operations_mask=flags,
                excluded_processes=exclusions,
                trim_own_working_set=trim_own,
            )
            if trim_own:
                self.release_own_memory()

        status_label = self._derive_ex_status_label(result)
        for rep in result.op_reports:
            logger.info(
                "Memory op %s -> %s (%s) duration=%dms delta=%s msg=%s",
                rep.operation_flag.name,
                rep.op_status.name,
                rep.native_status_display,
                rep.duration_ms,
                rep.available_delta_display,
                rep.message,
            )

        entry = MemoryCleanAuditEntry(
            timestamp_iso=datetime.now(UTC).isoformat(),
            result=result,
            status=f"{status_label} ({reason})" if reason != "Manual" else status_label,
        )
        with self._lock:
            self._audit_history.append(entry)

        avail_delta = max(
            0,
            result.after_details.physical_available_bytes
            - result.before_details.physical_available_bytes,
        )
        get_default_activity_store().append(
            category="memory",
            bytes_reclaimed=avail_delta,
            operation_count=max(1, len(result.op_reports)),
            status=status_label,
        )

        return result

    def clean(self, operations: JcMemoryOperationFlags | int) -> JcMemoryCleanResult:
        """Execute requested memory operations via legacy summary C ABI with audit logging."""
        flags = JcMemoryOperationFlags(operations)
        logger.info("Executing memory optimization with operations mask: %s", flags.name)

        result = self._native_core.execute_memory_clean(flags)

        status_label = "Success"
        if result.operations_failed:
            if result.operations_succeeded:
                status_label = "Partial Success"
            else:
                status_label = "Failed"

        entry = MemoryCleanAuditEntry(
            timestamp_iso=datetime.now(UTC).isoformat(),
            result=result,
            status=status_label,
        )

        with self._lock:
            self._audit_history.append(entry)

        get_default_activity_store().append(
            category="memory",
            bytes_reclaimed=result.bytes_reclaimed,
            operation_count=1,
            status=status_label,
        )

        return result

    def run_benchmark(
        self,
        operations: JcMemoryOperationFlags | int,
        excluded_processes: list[str] | None = None,
        allow_uac_elevation: bool = False,
    ) -> list[MemoryBenchmarkEntry]:
        """Benchmark each selected Safe Core operation independently."""
        exclusions = (
            list(excluded_processes)
            if excluded_processes is not None
            else self.get_excluded_processes()
        )
        flags = JcMemoryOperationFlags(operations)
        needs_admin = bool(int(flags) & PRIVILEGED_MEMORY_MASK)
        use_helper = (
            allow_uac_elevation
            and needs_admin
            and platform.system() == "Windows"
            and not self.is_elevated()
            and self.has_mem_helper()
        )

        if use_helper:
            # Single UAC prompt executes all per-op passes in one helper invocation
            raw_list = self._invoke_helper_json(
                flags=flags,
                exclusions=exclusions,
                trim_own_working_set=False,
                benchmark=True,
            )
            by_op: dict[int, JcMemoryCleanExResult] = {}
            for item in raw_list:
                decoded = self._decode_helper_result(item)
                if decoded.op_reports:
                    by_op[int(decoded.op_reports[0].operation_flag)] = decoded

            def _exec(
                operations: JcMemoryOperationFlags,
                excluded_processes: list[str] | None,
                trim_own_working_set: bool,
            ) -> JcMemoryCleanExResult:
                del excluded_processes, trim_own_working_set
                return by_op.get(int(operations))

            runner = BenchmarkRunner(self._native_core, execute_fn=_exec)
        else:
            runner = BenchmarkRunner(self._native_core)

        return runner.run(operations, excluded_processes=exclusions)

    def get_audit_history(self) -> list[MemoryCleanAuditEntry]:
        """Return audit history records of all executed memory optimizations."""
        with self._lock:
            return list(self._audit_history)

    def clear_audit_history(self) -> None:
        """Clear historical memory audit logs."""
        with self._lock:
            self._audit_history.clear()
