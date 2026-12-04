"""ctypes FFI wrapper for JunksCleaner native C ABI."""

import ctypes
import os
import platform
import sys
from pathlib import Path

from .types import (
    JC_CURRENT_ABI_VERSION,
    CTypesAppIcon,
    CTypesAppListOptions,
    CTypesAppListResult,
    CTypesCapabilities,
    CTypesCleanupItem,
    CTypesCleanupOptions,
    CTypesCleanupReport,
    CTypesLeftoverCleanOptions,
    CTypesLeftoverItem,
    CTypesLeftoverScanOptions,
    CTypesLeftoverScanResult,
    CTypesMemoryCleanExParams,
    CTypesMemoryCleanExResult,
    CTypesMemoryCleanParams,
    CTypesMemoryCleanResult,
    CTypesMemoryDetails,
    CTypesRegistryCleanOptions,
    CTypesRegistryLeftoverItem,
    CTypesRegistryScanOptions,
    CTypesRegistryScanResult,
    CTypesScanOptions,
    CTypesScanResult,
    CTypesSystemSnapshot,
    CTypesUninstallOptions,
    CTypesUninstallResult,
    CTypesVersionInfo,
    JcAppHive,
    JcAppIcon,
    JcAppInstallerType,
    JcAppListResult,
    JcArchitecture,
    JcCapabilities,
    JcCapabilityFlags,
    JcCleanupItem,
    JcCleanupReport,
    JcDiskInfo,
    JcInstalledApp,
    JcLeftoverCategory,
    JcLeftoverItem,
    JcLeftoverScanResult,
    JcMemoryCleanExResult,
    JcMemoryCleanResult,
    JcMemoryDetails,
    JcMemoryDetailsValidityFlags,
    JcMemoryOperationFlags,
    JcMemoryOpReport,
    JcMemoryOpStatus,
    JcOsFamily,
    JcRegHive,
    JcRegistryLeftoverItem,
    JcRegistryScanResult,
    JcRiskLevel,
    JcScanResult,
    JcSnapshotValidityFlags,
    JcStatus,
    JcSystemSnapshot,
    JcUninstallResult,
    JcVersionInfo,
)


class JcNativeError(Exception):
    """Raised when a native operation returns a non-OK status."""

    def __init__(self, status: JcStatus, message: str) -> None:
        super().__init__(f"Native error {status.name} ({status.value}): {message}")
        self.status = status
        self.message = message


class JcAbiMismatchError(JcNativeError):
    """Raised when the loaded native library ABI version does not match the Python client."""


def find_native_library() -> Path:
    """Locate the native shared library on the local filesystem."""
    system = platform.system()
    if system == "Windows":
        names = ["libjunkscleaner_native.dll", "junkscleaner_native.dll"]
    elif system == "Darwin":
        names = ["libjunkscleaner_native.dylib"]
    else:
        names = ["libjunkscleaner_native.so"]

    # Search paths in order of preference
    search_dirs = [
        # Explicit env override
        os.environ.get("JC_NATIVE_LIB_DIR"),
        # Package native lib directory
        Path(__file__).parent / "bin",
        # Typical CMake build outputs
        Path(__file__).parents[2] / "build" / "bin",
        Path(__file__).parents[2] / "build" / "bin" / "Release",
        Path(__file__).parents[2] / "build" / "bin" / "Debug",
        Path(__file__).parents[2] / "build" / "src" / "native",
        Path(__file__).parents[2] / "build" / "windows-ninja" / "bin",
        Path(__file__).parents[2] / "build" / "linux-ninja" / "bin",
        Path.cwd() / "build" / "bin",
        Path.cwd() / "build" / "bin" / "Release",
        Path.cwd() / "build" / "bin" / "Debug",
    ]

    for d in search_dirs:
        if not d:
            continue
        directory = Path(d)
        if not directory.is_dir():
            continue
        for name in names:
            candidate = directory / name
            if candidate.is_file():
                return candidate.resolve()

    raise FileNotFoundError(
        f"Could not find JunksCleaner native library ({', '.join(names)}) in search paths."
    )


class NativeCore:
    """Thread-safe facade over the JunksCleaner C ABI."""

    def __init__(self, lib_path: Path | None = None) -> None:
        self.lib_path = (lib_path or find_native_library()).resolve()
        if sys.platform == "win32" and hasattr(os, "add_dll_directory"):
            try:
                os.add_dll_directory(str(self.lib_path.parent))
            except (OSError, ValueError):
                pass
        self._lib = ctypes.CDLL(str(self.lib_path))
        self._bind_functions()
        self._verify_abi()

    def _bind_functions(self) -> None:
        """Bind function prototypes with strict ctypes signatures."""
        self._jc_get_abi_version = self._lib.jc_get_abi_version
        self._jc_get_abi_version.argtypes = [ctypes.POINTER(CTypesVersionInfo)]
        self._jc_get_abi_version.restype = ctypes.c_int

        self._jc_get_library_version = self._lib.jc_get_library_version
        self._jc_get_library_version.argtypes = [ctypes.POINTER(CTypesVersionInfo)]
        self._jc_get_library_version.restype = ctypes.c_int

        self._jc_get_capabilities = self._lib.jc_get_capabilities
        self._jc_get_capabilities.argtypes = [ctypes.POINTER(CTypesCapabilities)]
        self._jc_get_capabilities.restype = ctypes.c_int

        self._jc_get_system_snapshot = self._lib.jc_get_system_snapshot
        self._jc_get_system_snapshot.argtypes = [ctypes.POINTER(CTypesSystemSnapshot)]
        self._jc_get_system_snapshot.restype = ctypes.c_int

        self._jc_scan_cleanup_targets = self._lib.jc_scan_cleanup_targets
        self._jc_scan_cleanup_targets.argtypes = [
            ctypes.POINTER(CTypesScanOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesScanResult)),
        ]
        self._jc_scan_cleanup_targets.restype = ctypes.c_int

        self._jc_free_scan_result = self._lib.jc_free_scan_result
        self._jc_free_scan_result.argtypes = [ctypes.POINTER(CTypesScanResult)]
        self._jc_free_scan_result.restype = None

        self._jc_execute_cleanup = self._lib.jc_execute_cleanup
        self._jc_execute_cleanup.argtypes = [
            ctypes.POINTER(CTypesCleanupOptions),
            ctypes.POINTER(CTypesCleanupReport),
        ]
        self._jc_execute_cleanup.restype = ctypes.c_int

        self._jc_execute_memory_clean = self._lib.jc_execute_memory_clean
        self._jc_execute_memory_clean.argtypes = [
            ctypes.POINTER(CTypesMemoryCleanParams),
            ctypes.POINTER(CTypesMemoryCleanResult),
        ]
        self._jc_execute_memory_clean.restype = ctypes.c_int

        self._jc_get_memory_details = self._lib.jc_get_memory_details
        self._jc_get_memory_details.argtypes = [ctypes.POINTER(CTypesMemoryDetails)]
        self._jc_get_memory_details.restype = ctypes.c_int

        self._jc_execute_memory_operations = self._lib.jc_execute_memory_operations
        self._jc_execute_memory_operations.argtypes = [
            ctypes.POINTER(CTypesMemoryCleanExParams),
            ctypes.POINTER(CTypesMemoryCleanExResult),
        ]
        self._jc_execute_memory_operations.restype = ctypes.c_int

        self._jc_status_to_string = self._lib.jc_status_to_string
        self._jc_status_to_string.argtypes = [ctypes.c_int]
        self._jc_status_to_string.restype = ctypes.c_char_p

        self._jc_list_installed_apps = self._lib.jc_list_installed_apps
        self._jc_list_installed_apps.argtypes = [
            ctypes.POINTER(CTypesAppListOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesAppListResult)),
        ]
        self._jc_list_installed_apps.restype = ctypes.c_int

        self._jc_free_app_list_result = self._lib.jc_free_app_list_result
        self._jc_free_app_list_result.argtypes = [ctypes.POINTER(CTypesAppListResult)]
        self._jc_free_app_list_result.restype = None

        self._jc_extract_app_icon = self._lib.jc_extract_app_icon
        self._jc_extract_app_icon.argtypes = [
            ctypes.c_char_p,
            ctypes.POINTER(CTypesAppIcon),
        ]
        self._jc_extract_app_icon.restype = ctypes.c_int

        self._jc_estimate_app_size = self._lib.jc_estimate_app_size
        self._jc_estimate_app_size.argtypes = [
            ctypes.c_char_p,
            ctypes.POINTER(ctypes.c_uint64),
        ]
        self._jc_estimate_app_size.restype = ctypes.c_int

        self._jc_run_app_uninstaller = self._lib.jc_run_app_uninstaller
        self._jc_run_app_uninstaller.argtypes = [
            ctypes.POINTER(CTypesUninstallOptions),
            ctypes.POINTER(CTypesUninstallResult),
        ]
        self._jc_run_app_uninstaller.restype = ctypes.c_int

        self._jc_scan_app_leftovers = self._lib.jc_scan_app_leftovers
        self._jc_scan_app_leftovers.argtypes = [
            ctypes.POINTER(CTypesLeftoverScanOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesLeftoverScanResult)),
        ]
        self._jc_scan_app_leftovers.restype = ctypes.c_int

        self._jc_free_leftover_scan_result = self._lib.jc_free_leftover_scan_result
        self._jc_free_leftover_scan_result.argtypes = [ctypes.POINTER(CTypesLeftoverScanResult)]
        self._jc_free_leftover_scan_result.restype = None

        self._jc_execute_leftover_cleanup = self._lib.jc_execute_leftover_cleanup
        self._jc_execute_leftover_cleanup.argtypes = [
            ctypes.POINTER(CTypesLeftoverCleanOptions),
            ctypes.POINTER(CTypesCleanupReport),
        ]
        self._jc_execute_leftover_cleanup.restype = ctypes.c_int

        self._jc_scan_app_registry_leftovers = self._lib.jc_scan_app_registry_leftovers
        self._jc_scan_app_registry_leftovers.argtypes = [
            ctypes.POINTER(CTypesRegistryScanOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesRegistryScanResult)),
        ]
        self._jc_scan_app_registry_leftovers.restype = ctypes.c_int

        self._jc_free_registry_scan_result = self._lib.jc_free_registry_scan_result
        self._jc_free_registry_scan_result.argtypes = [
            ctypes.POINTER(CTypesRegistryScanResult),
        ]
        self._jc_free_registry_scan_result.restype = None

        self._jc_execute_registry_cleanup = self._lib.jc_execute_registry_cleanup
        self._jc_execute_registry_cleanup.argtypes = [
            ctypes.POINTER(CTypesRegistryCleanOptions),
            ctypes.POINTER(CTypesCleanupReport),
        ]
        self._jc_execute_registry_cleanup.restype = ctypes.c_int

    def get_status_message(self, status: JcStatus) -> str:
        """Get the human-readable description for a status code."""
        ptr = self._jc_status_to_string(status.value)
        if ptr:
            return ptr.decode("utf-8", errors="replace")
        return "Unknown status"

    def _verify_abi(self) -> None:
        """Verify that the native library's ABI version matches our expectation."""
        abi_info = self.get_abi_version()
        expected_major = (JC_CURRENT_ABI_VERSION >> 24) & 0xFF
        if abi_info.major != expected_major:
            msg = (
                f"Native ABI version major {abi_info.major} is incompatible "
                f"with Python expectations {expected_major}."
            )
            raise JcAbiMismatchError(JcStatus.ERROR_ABI_MISMATCH, msg)

    def get_abi_version(self) -> JcVersionInfo:
        """Retrieve ABI version from native library."""
        info = CTypesVersionInfo()
        info.struct_size = ctypes.sizeof(CTypesVersionInfo)
        res = self._jc_get_abi_version(ctypes.byref(info))
        status = JcStatus(res)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        return JcVersionInfo(
            major=info.major,
            minor=info.minor,
            patch=info.patch,
            abi_version=info.abi_version,
        )

    def get_library_version(self) -> JcVersionInfo:
        """Retrieve library release version from native library."""
        info = CTypesVersionInfo()
        info.struct_size = ctypes.sizeof(CTypesVersionInfo)
        res = self._jc_get_library_version(ctypes.byref(info))
        status = JcStatus(res)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        return JcVersionInfo(
            major=info.major,
            minor=info.minor,
            patch=info.patch,
            abi_version=info.abi_version,
        )

    def get_capabilities(self) -> JcCapabilities:
        """Query platform and system capabilities."""
        caps = CTypesCapabilities()
        caps.struct_size = ctypes.sizeof(CTypesCapabilities)
        caps.abi_version = JC_CURRENT_ABI_VERSION
        res = self._jc_get_capabilities(ctypes.byref(caps))
        status = JcStatus(res)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))

        return JcCapabilities(
            os_family=JcOsFamily(caps.os_family),
            architecture=JcArchitecture(caps.architecture),
            supported_capabilities=JcCapabilityFlags(caps.supported_capabilities),
            elevated_capabilities=JcCapabilityFlags(caps.elevated_capabilities),
            os_version_string=caps.os_version_string.decode("utf-8", errors="replace"),
        )

    def get_system_snapshot(self) -> JcSystemSnapshot:
        """Capture real-time system metrics snapshot."""
        snap = CTypesSystemSnapshot()
        snap.struct_size = ctypes.sizeof(CTypesSystemSnapshot)
        snap.abi_version = JC_CURRENT_ABI_VERSION
        res = self._jc_get_system_snapshot(ctypes.byref(snap))
        status = JcStatus(res)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))

        disks: list[JcDiskInfo] = []
        for i in range(snap.disk_count):
            d = snap.disks[i]
            mount_str = d.mount_point.decode("utf-8", errors="replace")
            disks.append(
                JcDiskInfo(
                    mount_point=mount_str,
                    total_bytes=d.total_bytes,
                    free_bytes=d.free_bytes,
                    available_bytes=d.available_bytes,
                )
            )

        return JcSystemSnapshot(
            timestamp_ms=snap.timestamp_ms,
            validity_flags=JcSnapshotValidityFlags(snap.validity_flags),
            cpu_usage_percent=snap.cpu_usage_percent,
            logical_cpu_cores=snap.logical_cpu_cores,
            physical_cpu_cores=snap.physical_cpu_cores,
            memory_total_bytes=snap.memory_total_bytes,
            memory_used_bytes=snap.memory_used_bytes,
            memory_available_bytes=snap.memory_available_bytes,
            memory_cached_bytes=snap.memory_cached_bytes,
            memory_committed_bytes=snap.memory_committed_bytes,
            memory_commit_limit_bytes=snap.memory_commit_limit_bytes,
            swap_total_bytes=snap.swap_total_bytes,
            swap_used_bytes=snap.swap_used_bytes,
            process_count=snap.process_count,
            thread_count=snap.thread_count,
            disks=disks,
        )

    def scan_cleanup_targets(
        self,
        custom_root_override: str | None = None,
        min_age_seconds: int = 0,
        max_depth: int = 5,
    ) -> JcScanResult:
        """Scan allow-listed cleanup targets to discover disposable candidate files."""
        opts = CTypesScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.custom_root_override = (
            custom_root_override.encode("utf-8") if custom_root_override else None
        )
        opts.min_age_seconds = min_age_seconds
        opts.max_depth = max_depth

        res_ptr = ctypes.POINTER(CTypesScanResult)()
        ret = self._jc_scan_cleanup_targets(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))

        try:
            res = res_ptr.contents
            items: list[JcCleanupItem] = []
            for i in range(res.item_count):
                c_item = res.items[i]
                items.append(
                    JcCleanupItem(
                        target_id=c_item.target_id.decode("utf-8", errors="replace"),
                        relative_path=c_item.relative_path.decode("utf-8", errors="replace"),
                        display_path=c_item.display_path.decode("utf-8", errors="replace"),
                        size_bytes=c_item.size_bytes,
                        last_modified_ms=c_item.last_modified_ms,
                        risk_level=JcRiskLevel(c_item.risk_level),
                        is_locked=bool(c_item.is_locked),
                    )
                )

            return JcScanResult(
                total_candidates_count=res.total_candidates_count,
                total_estimated_bytes=res.total_estimated_bytes,
                items=items,
            )
        finally:
            self._jc_free_scan_result(res_ptr)

    def execute_cleanup(
        self,
        items: list[JcCleanupItem],
        custom_root_override: str | None = None,
        is_dry_run: bool = False,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcCleanupReport:
        """Execute cleanup deletion of user-approved candidate items."""
        opts = CTypesCleanupOptions()
        opts.struct_size = ctypes.sizeof(CTypesCleanupOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.custom_root_override = (
            custom_root_override.encode("utf-8") if custom_root_override else None
        )
        opts.item_count = len(items)
        opts.is_dry_run = 1 if is_dry_run else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        c_items_array = (CTypesCleanupItem * len(items))()
        for i, item in enumerate(items):
            c_items_array[i].target_id = item.target_id.encode("utf-8")[:31]
            c_items_array[i].relative_path = item.relative_path.encode("utf-8")[:259]
            c_items_array[i].display_path = item.display_path.encode("utf-8")[:259]
            c_items_array[i].size_bytes = item.size_bytes
            c_items_array[i].last_modified_ms = item.last_modified_ms
            c_items_array[i].risk_level = item.risk_level.value
            c_items_array[i].is_locked = 1 if item.is_locked else 0

        opts.items = ctypes.cast(c_items_array, ctypes.POINTER(CTypesCleanupItem))

        report = CTypesCleanupReport()
        report.struct_size = ctypes.sizeof(CTypesCleanupReport)
        report.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_cleanup(ctypes.byref(opts), ctypes.byref(report))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_PARTIAL_SUCCESS, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))

        return JcCleanupReport(
            duration_ms=report.duration_ms,
            selected_count=report.selected_count,
            deleted_count=report.deleted_count,
            skipped_count=report.skipped_count,
            failed_count=report.failed_count,
            actual_bytes_deleted=report.actual_bytes_deleted,
            was_cancelled=bool(report.was_cancelled),
        )

    def execute_memory_clean(
        self,
        operations_mask: JcMemoryOperationFlags | int,
    ) -> JcMemoryCleanResult:
        """Execute memory optimization operations (working set, cache, standby, modified)."""
        params = CTypesMemoryCleanParams()
        params.struct_size = ctypes.sizeof(CTypesMemoryCleanParams)
        params.abi_version = JC_CURRENT_ABI_VERSION
        params.operations_mask = int(operations_mask)

        res = CTypesMemoryCleanResult()
        res.struct_size = ctypes.sizeof(CTypesMemoryCleanResult)
        res.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_memory_clean(ctypes.byref(params), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_PARTIAL_SUCCESS):
            raise JcNativeError(status, self.get_status_message(status))

        return JcMemoryCleanResult(
            before_used_bytes=res.before_used_bytes,
            after_used_bytes=res.after_used_bytes,
            bytes_reclaimed=res.bytes_reclaimed,
            operations_attempted=JcMemoryOperationFlags(res.operations_attempted),
            operations_succeeded=JcMemoryOperationFlags(res.operations_succeeded),
            operations_failed=JcMemoryOperationFlags(res.operations_failed),
            processes_trimmed=res.processes_trimmed,
            processes_failed=res.processes_failed,
        )

    @staticmethod
    def _decode_memory_details(c_det: CTypesMemoryDetails) -> JcMemoryDetails:
        return JcMemoryDetails(
            timestamp_ms=c_det.timestamp_ms,
            validity_flags=JcMemoryDetailsValidityFlags(c_det.validity_flags),
            memory_load_percent=c_det.memory_load_percent,
            page_size_bytes=c_det.page_size_bytes,
            physical_total_bytes=c_det.physical_total_bytes,
            physical_available_bytes=c_det.physical_available_bytes,
            pagefile_total_bytes=c_det.pagefile_total_bytes,
            pagefile_available_bytes=c_det.pagefile_available_bytes,
            commit_total_bytes=c_det.commit_total_bytes,
            commit_limit_bytes=c_det.commit_limit_bytes,
            system_cache_bytes=c_det.system_cache_bytes,
            standby_bytes=c_det.standby_bytes,
            modified_bytes=c_det.modified_bytes,
            free_bytes=c_det.free_bytes,
            zeroed_bytes=c_det.zeroed_bytes,
        )

    def get_memory_details(self) -> JcMemoryDetails:
        """Capture detailed physical, commit/pagefile, cache, and memory-list metrics."""
        details = CTypesMemoryDetails()
        details.struct_size = ctypes.sizeof(CTypesMemoryDetails)
        details.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_get_memory_details(ctypes.byref(details))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        return self._decode_memory_details(details)

    def execute_memory_operations(
        self,
        operations_mask: JcMemoryOperationFlags | int,
        excluded_processes: list[str] | None = None,
        trim_own_working_set: bool = False,
    ) -> JcMemoryCleanExResult:
        """Execute selected memory operations with exclusions and per-operation diagnostics."""
        params = CTypesMemoryCleanExParams()
        params.struct_size = ctypes.sizeof(CTypesMemoryCleanExParams)
        params.abi_version = JC_CURRENT_ABI_VERSION
        params.operations_mask = int(operations_mask)
        params.trim_own_working_set = 1 if trim_own_working_set else 0

        encoded_exclusions: list[bytes] = []
        c_exclusions = None
        if excluded_processes:
            encoded_exclusions = [
                name.strip().encode("utf-8") for name in excluded_processes if name.strip()
            ]
        if encoded_exclusions:
            c_exclusions = (ctypes.c_char_p * len(encoded_exclusions))(*encoded_exclusions)
            params.exclusion_count = len(encoded_exclusions)
            params.excluded_process_names = ctypes.cast(
                c_exclusions, ctypes.POINTER(ctypes.c_char_p)
            )
        else:
            params.exclusion_count = 0
            params.excluded_process_names = None

        res = CTypesMemoryCleanExResult()
        res.struct_size = ctypes.sizeof(CTypesMemoryCleanExResult)
        res.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_memory_operations(ctypes.byref(params), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (
            JcStatus.OK,
            JcStatus.ERROR_PARTIAL_SUCCESS,
            JcStatus.ERROR_PERMISSION_DENIED,
            JcStatus.ERROR_UNSUPPORTED,
        ):
            raise JcNativeError(status, self.get_status_message(status))

        reports: list[JcMemoryOpReport] = []
        for i in range(res.op_report_count):
            c_rep = res.op_reports[i]
            reports.append(
                JcMemoryOpReport(
                    operation_flag=JcMemoryOperationFlags(c_rep.operation_flag),
                    op_status=JcMemoryOpStatus(c_rep.op_status),
                    native_status=c_rep.native_status,
                    is_ntstatus=bool(c_rep.is_ntstatus),
                    duration_ms=c_rep.duration_ms,
                    available_before_bytes=c_rep.available_before_bytes,
                    available_after_bytes=c_rep.available_after_bytes,
                    available_delta_bytes=c_rep.available_delta_bytes,
                    items_processed=c_rep.items_processed,
                    items_failed=c_rep.items_failed,
                    message=c_rep.message.decode("utf-8", errors="replace"),
                )
            )

        return JcMemoryCleanExResult(
            overall_status=status,
            before_details=self._decode_memory_details(res.before_details),
            after_details=self._decode_memory_details(res.after_details),
            total_duration_ms=res.total_duration_ms,
            operations_attempted=JcMemoryOperationFlags(res.operations_attempted),
            operations_succeeded=JcMemoryOperationFlags(res.operations_succeeded),
            operations_failed=JcMemoryOperationFlags(res.operations_failed),
            operations_unsupported=JcMemoryOperationFlags(res.operations_unsupported),
            op_reports=reports,
        )

    def list_installed_apps(
        self,
        include_system_components: bool = False,
        calculate_missing_sizes: bool = False,
        test_root_override: str | None = None,
    ) -> JcAppListResult:
        """Enumerate installed desktop applications using OS-native registries."""
        opts = CTypesAppListOptions()
        opts.struct_size = ctypes.sizeof(CTypesAppListOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.include_system_components = 1 if include_system_components else 0
        opts.calculate_missing_sizes = 1 if calculate_missing_sizes else 0
        opts.test_root_override = (
            test_root_override.encode("utf-8") if test_root_override else None
        )

        res_ptr = ctypes.POINTER(CTypesAppListResult)()
        ret = self._jc_list_installed_apps(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))

        try:
            res = res_ptr.contents
            apps: list[JcInstalledApp] = []
            for i in range(res.app_count):
                a = res.apps[i]
                apps.append(
                    JcInstalledApp(
                        app_id=a.app_id.decode("utf-8", errors="replace"),
                        display_name=a.display_name.decode("utf-8", errors="replace"),
                        publisher=a.publisher.decode("utf-8", errors="replace"),
                        display_version=a.display_version.decode("utf-8", errors="replace"),
                        install_date=a.install_date.decode("utf-8", errors="replace"),
                        install_location=a.install_location.decode("utf-8", errors="replace"),
                        uninstall_string=a.uninstall_string.decode("utf-8", errors="replace"),
                        quiet_uninstall_string=a.quiet_uninstall_string.decode(
                            "utf-8", errors="replace"
                        ),
                        estimated_size_bytes=a.estimated_size_bytes,
                        installer_type=JcAppInstallerType(a.installer_type),
                        hive=JcAppHive(a.hive),
                        is_windows_installer=bool(a.is_windows_installer),
                        has_quiet_uninstall=bool(a.has_quiet_uninstall),
                        icon_source=a.icon_source.decode("utf-8", errors="replace"),
                        registry_key_path=a.registry_key_path.decode("utf-8", errors="replace"),
                        product_code=a.product_code.decode("utf-8", errors="replace"),
                        package_full_name=a.package_full_name.decode("utf-8", errors="replace"),
                        can_uninstall=bool(a.can_uninstall),
                        is_store_app=bool(a.is_store_app),
                    )
                )
            return JcAppListResult(apps=apps)
        finally:
            self._jc_free_app_list_result(res_ptr)

    def extract_app_icon(self, icon_source: str) -> JcAppIcon:
        """Extract a 32x32 RGBA8888 bitmap from a resolved Windows icon specification."""
        c_icon = CTypesAppIcon()
        c_icon.struct_size = ctypes.sizeof(CTypesAppIcon)
        c_icon.abi_version = JC_CURRENT_ABI_VERSION
        raw_src = icon_source.encode("utf-8") if icon_source else None
        ret = self._jc_extract_app_icon(raw_src, ctypes.byref(c_icon))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        pixels = bytes(c_icon.rgba_pixels) if c_icon.has_icon else b""
        return JcAppIcon(
            width=c_icon.width,
            height=c_icon.height,
            has_icon=bool(c_icon.has_icon),
            rgba_pixels=pixels,
        )

    def estimate_app_size(self, install_location: str) -> int:
        """Measure total regular-file bytes inside a verified safe install directory."""
        size_out = ctypes.c_uint64(0)
        ret = self._jc_estimate_app_size(
            install_location.encode("utf-8"), ctypes.byref(size_out)
        )
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        return int(size_out.value)

    def run_app_uninstaller(
        self,
        uninstall_command: str = "",
        wait_for_children: bool = True,
        timeout_ms: int = 300000,
        cancel_token: ctypes.c_int32 | None = None,
        package_full_name: str | None = None,
    ) -> JcUninstallResult:
        """Execute a native uninstaller command or Store AppX removal without a shell."""
        opts = CTypesUninstallOptions()
        opts.struct_size = ctypes.sizeof(CTypesUninstallOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.uninstall_command = uninstall_command.encode("utf-8") if uninstall_command else None
        opts.package_full_name = package_full_name.encode("utf-8") if package_full_name else None
        opts.wait_for_children = 1 if wait_for_children else 0
        opts.timeout_ms = timeout_ms
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        res = CTypesUninstallResult()
        res.struct_size = ctypes.sizeof(CTypesUninstallResult)
        res.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_run_app_uninstaller(ctypes.byref(opts), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            msg = res.message.decode("utf-8", errors="replace") or self.get_status_message(status)
            raise JcNativeError(status, msg)

        return JcUninstallResult(
            launched=bool(res.launched),
            exited=bool(res.exited),
            exit_code=res.exit_code,
            timed_out=bool(res.timed_out),
            was_cancelled=bool(res.was_cancelled),
            child_processes_waited=res.child_processes_waited,
            duration_ms=res.duration_ms,
            message=res.message.decode("utf-8", errors="replace"),
        )

    def scan_app_leftovers(
        self,
        app_name: str,
        publisher: str = "",
        install_location: str = "",
        test_roots_override: str | None = None,
        max_depth: int = 6,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcLeftoverScanResult:
        """Scan allow-listed filesystem roots for leftover files belonging to an application."""
        opts = CTypesLeftoverScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesLeftoverScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.app_name = app_name.encode("utf-8")
        opts.publisher = publisher.encode("utf-8") if publisher else None
        opts.install_location = install_location.encode("utf-8") if install_location else None
        opts.test_roots_override = (
            test_roots_override.encode("utf-8") if test_roots_override else None
        )
        opts.max_depth = max_depth
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        res_ptr = ctypes.POINTER(CTypesLeftoverScanResult)()
        ret = self._jc_scan_app_leftovers(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))

        try:
            res = res_ptr.contents
            items: list[JcLeftoverItem] = []
            for i in range(res.item_count):
                it = res.items[i]
                items.append(
                    JcLeftoverItem(
                        full_path=it.full_path.decode("utf-8", errors="replace"),
                        approved_root=it.approved_root.decode("utf-8", errors="replace"),
                        size_bytes=it.size_bytes,
                        category=JcLeftoverCategory(it.category),
                        is_locked=bool(it.is_locked),
                    )
                )
            return JcLeftoverScanResult(
                total_estimated_bytes=res.total_estimated_bytes,
                was_cancelled=bool(res.was_cancelled),
                items=items,
            )
        finally:
            self._jc_free_leftover_scan_result(res_ptr)

    def execute_leftover_cleanup(
        self,
        items: list[JcLeftoverItem],
        is_dry_run: bool = False,
        remove_empty_dirs: bool = True,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcCleanupReport:
        """Execute user-confirmed file leftover cleanup with TOCTOU path revalidation."""
        opts = CTypesLeftoverCleanOptions()
        opts.struct_size = ctypes.sizeof(CTypesLeftoverCleanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.item_count = len(items)
        opts.is_dry_run = 1 if is_dry_run else 0
        opts.remove_empty_dirs = 1 if remove_empty_dirs else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        c_items_array = (CTypesLeftoverItem * len(items))()
        for i, item in enumerate(items):
            c_items_array[i].full_path = item.full_path.encode("utf-8")[:519]
            c_items_array[i].approved_root = item.approved_root.encode("utf-8")[:519]
            c_items_array[i].size_bytes = item.size_bytes
            c_items_array[i].category = item.category.value
            c_items_array[i].is_locked = 1 if item.is_locked else 0

        opts.items = (
            ctypes.cast(c_items_array, ctypes.POINTER(CTypesLeftoverItem))
            if items
            else None
        )

        report = CTypesCleanupReport()
        report.struct_size = ctypes.sizeof(CTypesCleanupReport)
        report.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_leftover_cleanup(ctypes.byref(opts), ctypes.byref(report))
        status = JcStatus(ret)
        if status not in (
            JcStatus.OK,
            JcStatus.ERROR_PARTIAL_SUCCESS,
            JcStatus.ERROR_CANCELLED,
        ):
            raise JcNativeError(status, self.get_status_message(status))

        return JcCleanupReport(
            duration_ms=report.duration_ms,
            selected_count=report.selected_count,
            deleted_count=report.deleted_count,
            skipped_count=report.skipped_count,
            failed_count=report.failed_count,
            actual_bytes_deleted=report.actual_bytes_deleted,
            was_cancelled=bool(report.was_cancelled),
        )

    def scan_app_registry_leftovers(
        self,
        app_name: str,
        publisher: str = "",
        install_location: str = "",
        registry_key_path: str = "",
        product_code: str = "",
        source_hive: JcAppHive = JcAppHive.UNKNOWN,
        is_force_removal: bool = False,
        test_reg_root_override: str | None = None,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcRegistryScanResult:
        """Scan allow-listed registry locations for leftovers belonging to an uninstalled app."""
        opts = CTypesRegistryScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesRegistryScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.app_name = app_name.encode("utf-8")
        opts.publisher = publisher.encode("utf-8") if publisher else None
        opts.install_location = install_location.encode("utf-8") if install_location else None
        opts.registry_key_path = registry_key_path.encode("utf-8") if registry_key_path else None
        opts.product_code = product_code.encode("utf-8") if product_code else None
        opts.source_hive = source_hive.value
        opts.is_force_removal = 1 if is_force_removal else 0
        opts.test_reg_root_override = (
            test_reg_root_override.encode("utf-8") if test_reg_root_override else None
        )
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        res_ptr = ctypes.POINTER(CTypesRegistryScanResult)()
        ret = self._jc_scan_app_registry_leftovers(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))

        try:
            res = res_ptr.contents
            items: list[JcRegistryLeftoverItem] = []
            for i in range(res.item_count):
                it = res.items[i]
                items.append(
                    JcRegistryLeftoverItem(
                        hive=JcRegHive(it.hive),
                        is_value=bool(it.is_value),
                        key_path=it.key_path.decode("utf-8", errors="replace"),
                        value_name=it.value_name.decode("utf-8", errors="replace"),
                        reason=it.reason.decode("utf-8", errors="replace"),
                    )
                )
            return JcRegistryScanResult(was_cancelled=bool(res.was_cancelled), items=items)
        finally:
            self._jc_free_registry_scan_result(res_ptr)

    def execute_registry_cleanup(
        self,
        items: list[JcRegistryLeftoverItem],
        is_dry_run: bool = False,
        test_reg_root_override: str | None = None,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcCleanupReport:
        """Execute user-confirmed per-app registry leftover cleanup with allow-list revalidation."""
        opts = CTypesRegistryCleanOptions()
        opts.struct_size = ctypes.sizeof(CTypesRegistryCleanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.item_count = len(items)
        opts.is_dry_run = 1 if is_dry_run else 0
        opts.test_reg_root_override = (
            test_reg_root_override.encode("utf-8") if test_reg_root_override else None
        )
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        c_items_array = (CTypesRegistryLeftoverItem * len(items))()
        for i, item in enumerate(items):
            c_items_array[i].hive = item.hive.value
            c_items_array[i].is_value = 1 if item.is_value else 0
            c_items_array[i].key_path = item.key_path.encode("utf-8")[:511]
            c_items_array[i].value_name = item.value_name.encode("utf-8")[:255]
            c_items_array[i].reason = item.reason.encode("utf-8")[:127]

        opts.items = (
            ctypes.cast(c_items_array, ctypes.POINTER(CTypesRegistryLeftoverItem))
            if items
            else None
        )

        report = CTypesCleanupReport()
        report.struct_size = ctypes.sizeof(CTypesCleanupReport)
        report.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_registry_cleanup(ctypes.byref(opts), ctypes.byref(report))
        status = JcStatus(ret)
        if status not in (
            JcStatus.OK,
            JcStatus.ERROR_PARTIAL_SUCCESS,
            JcStatus.ERROR_CANCELLED,
        ):
            raise JcNativeError(status, self.get_status_message(status))

        return JcCleanupReport(
            duration_ms=report.duration_ms,
            selected_count=report.selected_count,
            deleted_count=report.deleted_count,
            skipped_count=report.skipped_count,
            failed_count=report.failed_count,
            actual_bytes_deleted=report.actual_bytes_deleted,
            was_cancelled=bool(report.was_cancelled),
        )


_global_instance: NativeCore | None = None


def get_native_core() -> NativeCore:
    """Return a singleton instance of NativeCore."""
    global _global_instance
    if _global_instance is None:
        _global_instance = NativeCore()
    return _global_instance
