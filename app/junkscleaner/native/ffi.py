"""ctypes FFI wrapper for JunksCleaner native C ABI."""

import ctypes
import os
import platform
import sys
from collections.abc import Callable
from pathlib import Path

from .types import (
    JC_CURRENT_ABI_VERSION,
    JC_DISK_PROGRESS_CALLBACK,
    CTypesAppIcon,
    CTypesAppListOptions,
    CTypesAppListResult,
    CTypesCapabilities,
    CTypesCleanupItem,
    CTypesCleanupOptions,
    CTypesCleanupReport,
    CTypesDeepCleanOptions,
    CTypesDeepCleanupItem,
    CTypesDeepScanOptions,
    CTypesDeepScanResult,
    CTypesDeepTargetListResult,
    CTypesDeviceTelemetry,
    CTypesDuplicateScanOptions,
    CTypesDuplicateScanResult,
    CTypesHardwareInfo,
    CTypesLanScanOptions,
    CTypesLanScanResult,
    CTypesLargeFileScanOptions,
    CTypesLargeFileScanResult,
    CTypesLeftoverCleanOptions,
    CTypesLeftoverItem,
    CTypesLeftoverScanOptions,
    CTypesLeftoverScanResult,
    CTypesMemoryCleanExParams,
    CTypesMemoryCleanExResult,
    CTypesMemoryCleanParams,
    CTypesMemoryCleanResult,
    CTypesMemoryDetails,
    CTypesNetConnectionsResult,
    CTypesNetworkOverview,
    CTypesPathCleanItem,
    CTypesPathCleanOptions,
    CTypesPingOptions,
    CTypesPingResult,
    CTypesPortProbeOptions,
    CTypesPortProbeResult,
    CTypesRegistryCleanOptions,
    CTypesRegistryLeftoverItem,
    CTypesRegistryScanOptions,
    CTypesRegistryScanResult,
    CTypesScanOptions,
    CTypesScanResult,
    CTypesSpaceAnalysisOptions,
    CTypesSpaceAnalysisResult,
    CTypesSystemSnapshot,
    CTypesTracerouteOptions,
    CTypesTracerouteResult,
    CTypesUninstallOptions,
    CTypesUninstallResult,
    CTypesVersionInfo,
    CTypesVolumeListResult,
    JcAppHive,
    JcAppIcon,
    JcAppInstallerType,
    JcAppListResult,
    JcArchitecture,
    JcCapabilities,
    JcCapabilityFlags,
    JcCleanupItem,
    JcCleanupReport,
    JcDeepCleanupItem,
    JcDeepScanResult,
    JcDeepTargetInfo,
    JcDeleteMode,
    JcDeviceTelemetry,
    JcDeviceTelemetryValidityFlags,
    JcDiskInfo,
    JcDuplicateItem,
    JcDuplicateScanResult,
    JcHardwareInfo,
    JcInstalledApp,
    JcLanDevice,
    JcLanScanResult,
    JcLargeFileItem,
    JcLargeFileScanResult,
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
    JcNetAdapterKind,
    JcNetConnection,
    JcNetConnectionsResult,
    JcNetRiskLevel,
    JcNetworkAdapter,
    JcNetworkOverview,
    JcOsFamily,
    JcPathCleanItem,
    JcPingResult,
    JcPortProbeEntry,
    JcPortProbeResult,
    JcPortState,
    JcRegHive,
    JcRegistryLeftoverItem,
    JcRegistryScanResult,
    JcRiskLevel,
    JcScanResult,
    JcSnapshotValidityFlags,
    JcSpaceAnalysisResult,
    JcSpaceCategory,
    JcSpaceNode,
    JcStatus,
    JcSystemSnapshot,
    JcTracerouteHop,
    JcTracerouteResult,
    JcUninstallResult,
    JcVersionInfo,
    JcVolumeInfo,
)

_RISK_MAP = {e.value: e for e in JcRiskLevel}
_INSTALLER_TYPE_MAP = {e.value: e for e in JcAppInstallerType}
_APP_HIVE_MAP = {e.value: e for e in JcAppHive}
_REG_HIVE_MAP = {e.value: e for e in JcRegHive}
_LEFTOVER_CAT_MAP = {e.value: e for e in JcLeftoverCategory}
_NET_ADAPTER_KIND_MAP = {e.value: e for e in JcNetAdapterKind}
_PORT_STATE_MAP = {e.value: e for e in JcPortState}
_NET_RISK_MAP = {e.value: e for e in JcNetRiskLevel}


def _encode_cstr(text: str, max_bytes: int) -> bytes:
    """Encode string to UTF-8 capped at `max_bytes` without splitting a code point."""
    raw = text.encode("utf-8")
    if len(raw) <= max_bytes:
        return raw
    cut = max_bytes
    while cut > 0 and (raw[cut] & 0xC0) == 0x80:
        cut -= 1
    return raw[:cut]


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
        names = ["junkscleaner_native.dll", "libjunkscleaner_native.dll"]
    elif system == "Darwin":
        names = ["libjunkscleaner_native.dylib"]
    else:
        names = ["libjunkscleaner_native.so"]

    repo_root = Path(__file__).resolve().parents[3]
    # Search paths in order of preference (explicit env -> packaged bin -> Rust Cargo outputs)
    search_dirs = [
        # Explicit env override
        os.environ.get("JC_NATIVE_LIB_DIR"),
        # Package native lib directory
        Path(__file__).resolve().parent / "bin",
        # Rust Cargo workspace outputs (primary backend)
        repo_root / "src" / "rust" / "target" / "release",
        repo_root / "src" / "rust" / "target" / "debug",
        Path.cwd() / "src" / "rust" / "target" / "release",
        Path.cwd() / "src" / "rust" / "target" / "debug",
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

        self._jc_get_hardware_info = self._lib.jc_get_hardware_info
        self._jc_get_hardware_info.argtypes = [ctypes.POINTER(CTypesHardwareInfo)]
        self._jc_get_hardware_info.restype = ctypes.c_int

        self._jc_get_device_telemetry = self._lib.jc_get_device_telemetry
        self._jc_get_device_telemetry.argtypes = [ctypes.POINTER(CTypesDeviceTelemetry)]
        self._jc_get_device_telemetry.restype = ctypes.c_int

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

        # Disk Space, Deep Cleanup, Large File & Duplicate Cleanup APIs
        self._jc_list_volumes = self._lib.jc_list_volumes
        self._jc_list_volumes.argtypes = [ctypes.POINTER(ctypes.POINTER(CTypesVolumeListResult))]
        self._jc_list_volumes.restype = ctypes.c_int

        self._jc_free_volume_list = self._lib.jc_free_volume_list
        self._jc_free_volume_list.argtypes = [ctypes.POINTER(CTypesVolumeListResult)]
        self._jc_free_volume_list.restype = None

        self._jc_list_deep_cleanup_targets = self._lib.jc_list_deep_cleanup_targets
        self._jc_list_deep_cleanup_targets.argtypes = [
            ctypes.POINTER(ctypes.POINTER(CTypesDeepTargetListResult)),
        ]
        self._jc_list_deep_cleanup_targets.restype = ctypes.c_int

        self._jc_free_deep_target_list = self._lib.jc_free_deep_target_list
        self._jc_free_deep_target_list.argtypes = [ctypes.POINTER(CTypesDeepTargetListResult)]
        self._jc_free_deep_target_list.restype = None

        self._jc_scan_deep_cleanup = self._lib.jc_scan_deep_cleanup
        self._jc_scan_deep_cleanup.argtypes = [
            ctypes.POINTER(CTypesDeepScanOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesDeepScanResult)),
        ]
        self._jc_scan_deep_cleanup.restype = ctypes.c_int

        self._jc_free_deep_scan_result = self._lib.jc_free_deep_scan_result
        self._jc_free_deep_scan_result.argtypes = [ctypes.POINTER(CTypesDeepScanResult)]
        self._jc_free_deep_scan_result.restype = None

        self._jc_execute_deep_cleanup = self._lib.jc_execute_deep_cleanup
        self._jc_execute_deep_cleanup.argtypes = [
            ctypes.POINTER(CTypesDeepCleanOptions),
            ctypes.POINTER(CTypesCleanupReport),
        ]
        self._jc_execute_deep_cleanup.restype = ctypes.c_int

        self._jc_analyze_disk_space = self._lib.jc_analyze_disk_space
        self._jc_analyze_disk_space.argtypes = [
            ctypes.POINTER(CTypesSpaceAnalysisOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesSpaceAnalysisResult)),
        ]
        self._jc_analyze_disk_space.restype = ctypes.c_int

        self._jc_free_space_analysis_result = self._lib.jc_free_space_analysis_result
        self._jc_free_space_analysis_result.argtypes = [ctypes.POINTER(CTypesSpaceAnalysisResult)]
        self._jc_free_space_analysis_result.restype = None

        self._jc_scan_large_files = self._lib.jc_scan_large_files
        self._jc_scan_large_files.argtypes = [
            ctypes.POINTER(CTypesLargeFileScanOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesLargeFileScanResult)),
        ]
        self._jc_scan_large_files.restype = ctypes.c_int

        self._jc_free_large_file_scan_result = self._lib.jc_free_large_file_scan_result
        self._jc_free_large_file_scan_result.argtypes = [ctypes.POINTER(CTypesLargeFileScanResult)]
        self._jc_free_large_file_scan_result.restype = None

        self._jc_scan_duplicate_files = self._lib.jc_scan_duplicate_files
        self._jc_scan_duplicate_files.argtypes = [
            ctypes.POINTER(CTypesDuplicateScanOptions),
            ctypes.POINTER(ctypes.POINTER(CTypesDuplicateScanResult)),
        ]
        self._jc_scan_duplicate_files.restype = ctypes.c_int

        self._jc_free_duplicate_scan_result = self._lib.jc_free_duplicate_scan_result
        self._jc_free_duplicate_scan_result.argtypes = [ctypes.POINTER(CTypesDuplicateScanResult)]
        self._jc_free_duplicate_scan_result.restype = None

        self._jc_execute_path_cleanup = self._lib.jc_execute_path_cleanup
        self._jc_execute_path_cleanup.argtypes = [
            ctypes.POINTER(CTypesPathCleanOptions),
            ctypes.POINTER(CTypesCleanupReport),
        ]
        self._jc_execute_path_cleanup.restype = ctypes.c_int

        # Network Monitor, Speed Test Support, Diagnostics, LAN & Security APIs
        self._jc_get_network_overview = self._lib.jc_get_network_overview
        self._jc_get_network_overview.argtypes = [ctypes.POINTER(CTypesNetworkOverview)]
        self._jc_get_network_overview.restype = ctypes.c_int

        self._jc_free_network_overview = self._lib.jc_free_network_overview
        self._jc_free_network_overview.argtypes = [ctypes.POINTER(CTypesNetworkOverview)]
        self._jc_free_network_overview.restype = None

        self._jc_ping_host = self._lib.jc_ping_host
        self._jc_ping_host.argtypes = [
            ctypes.POINTER(CTypesPingOptions),
            ctypes.POINTER(CTypesPingResult),
        ]
        self._jc_ping_host.restype = ctypes.c_int

        self._jc_trace_route = self._lib.jc_trace_route
        self._jc_trace_route.argtypes = [
            ctypes.POINTER(CTypesTracerouteOptions),
            ctypes.POINTER(CTypesTracerouteResult),
        ]
        self._jc_trace_route.restype = ctypes.c_int

        self._jc_free_traceroute_result = self._lib.jc_free_traceroute_result
        self._jc_free_traceroute_result.argtypes = [ctypes.POINTER(CTypesTracerouteResult)]
        self._jc_free_traceroute_result.restype = None

        self._jc_scan_lan_devices = self._lib.jc_scan_lan_devices
        self._jc_scan_lan_devices.argtypes = [
            ctypes.POINTER(CTypesLanScanOptions),
            ctypes.POINTER(CTypesLanScanResult),
        ]
        self._jc_scan_lan_devices.restype = ctypes.c_int

        self._jc_free_lan_scan_result = self._lib.jc_free_lan_scan_result
        self._jc_free_lan_scan_result.argtypes = [ctypes.POINTER(CTypesLanScanResult)]
        self._jc_free_lan_scan_result.restype = None

        self._jc_probe_lan_ports = self._lib.jc_probe_lan_ports
        self._jc_probe_lan_ports.argtypes = [
            ctypes.POINTER(CTypesPortProbeOptions),
            ctypes.POINTER(CTypesPortProbeResult),
        ]
        self._jc_probe_lan_ports.restype = ctypes.c_int

        self._jc_free_port_probe_result = self._lib.jc_free_port_probe_result
        self._jc_free_port_probe_result.argtypes = [ctypes.POINTER(CTypesPortProbeResult)]
        self._jc_free_port_probe_result.restype = None

        self._jc_list_network_connections = self._lib.jc_list_network_connections
        self._jc_list_network_connections.argtypes = [ctypes.POINTER(CTypesNetConnectionsResult)]
        self._jc_list_network_connections.restype = ctypes.c_int

        self._jc_free_net_connections_result = self._lib.jc_free_net_connections_result
        self._jc_free_net_connections_result.argtypes = [ctypes.POINTER(CTypesNetConnectionsResult)]
        self._jc_free_net_connections_result.restype = None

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

    def get_hardware_info(self) -> JcHardwareInfo:
        """Query static host hardware inventory."""
        info = CTypesHardwareInfo()
        info.struct_size = ctypes.sizeof(CTypesHardwareInfo)
        info.abi_version = JC_CURRENT_ABI_VERSION
        res = self._jc_get_hardware_info(ctypes.byref(info))
        status = JcStatus(res)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        return JcHardwareInfo(
            cpu_physical_cores=info.cpu_physical_cores,
            cpu_logical_threads=info.cpu_logical_threads,
            total_memory_bytes=info.total_memory_bytes,
            device_name=info.device_name.decode("utf-8", errors="replace"),
            cpu_name=info.cpu_name.decode("utf-8", errors="replace"),
            gpu_name=info.gpu_name.decode("utf-8", errors="replace"),
            os_display=info.os_display.decode("utf-8", errors="replace"),
        )

    def get_device_telemetry(self) -> JcDeviceTelemetry:
        """Sample GPU utilization, thermal sensor, disk & network I/O rates."""
        tel = CTypesDeviceTelemetry()
        tel.struct_size = ctypes.sizeof(CTypesDeviceTelemetry)
        tel.abi_version = JC_CURRENT_ABI_VERSION
        res = self._jc_get_device_telemetry(ctypes.byref(tel))
        status = JcStatus(res)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        return JcDeviceTelemetry(
            validity_flags=JcDeviceTelemetryValidityFlags(tel.validity_flags),
            gpu_usage_percent=tel.gpu_usage_percent,
            cpu_temp_celsius=tel.cpu_temp_celsius,
            net_upload_bps=tel.net_upload_bps,
            net_download_bps=tel.net_download_bps,
            disk_read_bps=tel.disk_read_bps,
            disk_write_bps=tel.disk_write_bps,
            net_adapter_label=tel.net_adapter_label.decode("utf-8", errors="replace") or "Network",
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
            count = res.item_count
            items: list[JcCleanupItem] = []
            if count > 0:
                dec = bytes.decode
                cls = JcCleanupItem
                risk_map = _RISK_MAP
                items = [
                    cls(
                        target_id=dec(c_item.target_id, "utf-8", "replace"),
                        relative_path=dec(c_item.relative_path, "utf-8", "replace"),
                        display_path=dec(c_item.display_path, "utf-8", "replace"),
                        size_bytes=c_item.size_bytes,
                        last_modified_ms=c_item.last_modified_ms,
                        risk_level=(
                            rv
                            if (rv := risk_map.get(c_item.risk_level)) is not None
                            else JcRiskLevel(c_item.risk_level)
                        ),
                        is_locked=bool(c_item.is_locked),
                    )
                    for c_item in res.items[:count]
                ]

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

        if items:
            c_items_array = (CTypesCleanupItem * len(items))()
            enc = _encode_cstr
            for c_item, item in zip(c_items_array, items, strict=True):
                c_item.target_id = enc(item.target_id, 31)
                c_item.relative_path = enc(item.relative_path, 259)
                c_item.display_path = enc(item.display_path, 259)
                c_item.size_bytes = item.size_bytes
                c_item.last_modified_ms = item.last_modified_ms
                c_item.risk_level = item.risk_level.value
                c_item.is_locked = 1 if item.is_locked else 0
            opts.items = ctypes.cast(c_items_array, ctypes.POINTER(CTypesCleanupItem))
        else:
            opts.items = None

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
            count = res.app_count
            if count <= 0:
                return JcAppListResult(apps=[])
            dec = bytes.decode
            cls = JcInstalledApp
            inst_map = _INSTALLER_TYPE_MAP
            hive_map = _APP_HIVE_MAP
            apps = [
                cls(
                    app_id=dec(a.app_id, "utf-8", "replace"),
                    display_name=dec(a.display_name, "utf-8", "replace"),
                    publisher=dec(a.publisher, "utf-8", "replace"),
                    display_version=dec(a.display_version, "utf-8", "replace"),
                    install_date=dec(a.install_date, "utf-8", "replace"),
                    install_location=dec(a.install_location, "utf-8", "replace"),
                    uninstall_string=dec(a.uninstall_string, "utf-8", "replace"),
                    quiet_uninstall_string=dec(a.quiet_uninstall_string, "utf-8", "replace"),
                    estimated_size_bytes=a.estimated_size_bytes,
                    installer_type=(
                        iv
                        if (iv := inst_map.get(a.installer_type)) is not None
                        else JcAppInstallerType(a.installer_type)
                    ),
                    hive=(
                        hv
                        if (hv := hive_map.get(a.hive)) is not None
                        else JcAppHive(a.hive)
                    ),
                    is_windows_installer=bool(a.is_windows_installer),
                    has_quiet_uninstall=bool(a.has_quiet_uninstall),
                    icon_source=dec(a.icon_source, "utf-8", "replace"),
                    registry_key_path=dec(a.registry_key_path, "utf-8", "replace"),
                    product_code=dec(a.product_code, "utf-8", "replace"),
                    package_full_name=dec(a.package_full_name, "utf-8", "replace"),
                    can_uninstall=bool(a.can_uninstall),
                    is_store_app=bool(a.is_store_app),
                )
                for a in res.apps[:count]
            ]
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
            count = res.item_count
            items: list[JcLeftoverItem] = []
            if count > 0:
                dec = bytes.decode
                cls = JcLeftoverItem
                cat_map = _LEFTOVER_CAT_MAP
                items = [
                    cls(
                        full_path=dec(it.full_path, "utf-8", "replace"),
                        approved_root=dec(it.approved_root, "utf-8", "replace"),
                        size_bytes=it.size_bytes,
                        category=(
                            cv
                            if (cv := cat_map.get(it.category)) is not None
                            else JcLeftoverCategory(it.category)
                        ),
                        is_locked=bool(it.is_locked),
                    )
                    for it in res.items[:count]
                ]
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

        if items:
            c_items_array = (CTypesLeftoverItem * len(items))()
            enc = _encode_cstr
            for c_it, item in zip(c_items_array, items, strict=True):
                c_it.full_path = enc(item.full_path, 519)
                c_it.approved_root = enc(item.approved_root, 519)
                c_it.size_bytes = item.size_bytes
                c_it.category = item.category.value
                c_it.is_locked = 1 if item.is_locked else 0
            opts.items = ctypes.cast(c_items_array, ctypes.POINTER(CTypesLeftoverItem))
        else:
            opts.items = None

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
            count = res.item_count
            items: list[JcRegistryLeftoverItem] = []
            if count > 0:
                dec = bytes.decode
                cls = JcRegistryLeftoverItem
                reg_map = _REG_HIVE_MAP
                items = [
                    cls(
                        hive=(
                            rv
                            if (rv := reg_map.get(it.hive)) is not None
                            else JcRegHive(it.hive)
                        ),
                        is_value=bool(it.is_value),
                        key_path=dec(it.key_path, "utf-8", "replace"),
                        value_name=dec(it.value_name, "utf-8", "replace"),
                        reason=dec(it.reason, "utf-8", "replace"),
                    )
                    for it in res.items[:count]
                ]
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

        if items:
            c_items_array = (CTypesRegistryLeftoverItem * len(items))()
            enc = _encode_cstr
            for c_it, item in zip(c_items_array, items, strict=True):
                c_it.hive = item.hive.value
                c_it.is_value = 1 if item.is_value else 0
                c_it.key_path = enc(item.key_path, 511)
                c_it.value_name = enc(item.value_name, 255)
                c_it.reason = enc(item.reason, 127)
            opts.items = ctypes.cast(c_items_array, ctypes.POINTER(CTypesRegistryLeftoverItem))
        else:
            opts.items = None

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

    @staticmethod
    def _make_disk_progress_cb(
        progress_callback: Callable[[int, int, str], None] | None,
    ):
        """Create a GC-safe C callback trampoline wrapping Python progress listener."""
        if progress_callback is None:
            return None, None

        def _trampoline(
            files_scanned: int,
            bytes_scanned: int,
            current_path: bytes | None,
            _user_data: int | None,
        ) -> None:
            try:
                path_str = current_path.decode("utf-8", errors="replace") if current_path else ""
                progress_callback(int(files_scanned), int(bytes_scanned), path_str)
            except Exception:
                pass

        c_cb = JC_DISK_PROGRESS_CALLBACK(_trampoline)
        cb_ptr = ctypes.cast(c_cb, ctypes.c_void_p)
        return c_cb, cb_ptr

    def list_volumes(self) -> list[JcVolumeInfo]:
        """Enumerate mounted fixed and removable local storage volumes."""
        res_ptr = ctypes.POINTER(CTypesVolumeListResult)()
        ret = self._jc_list_volumes(ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        try:
            res = res_ptr.contents
            items: list[JcVolumeInfo] = []
            for i in range(res.count):
                v = res.volumes[i]
                items.append(
                    JcVolumeInfo(
                        mount_point=v.mount_point.decode("utf-8", errors="replace"),
                        volume_label=v.volume_label.decode("utf-8", errors="replace"),
                        filesystem_type=v.filesystem_type.decode("utf-8", errors="replace"),
                        total_bytes=v.total_bytes,
                        free_bytes=v.free_bytes,
                        available_bytes=v.available_bytes,
                        used_bytes=v.used_bytes,
                        is_system_drive=bool(v.is_system_drive),
                        is_removable=bool(v.is_removable),
                    )
                )
            return items
        finally:
            self._jc_free_volume_list(res_ptr)

    def list_deep_cleanup_targets(self) -> list[JcDeepTargetInfo]:
        """Return all Deep Cleanup targets, availability, and browser status."""
        res_ptr = ctypes.POINTER(CTypesDeepTargetListResult)()
        ret = self._jc_list_deep_cleanup_targets(ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        try:
            res = res_ptr.contents
            targets: list[JcDeepTargetInfo] = []
            for i in range(res.count):
                t = res.targets[i]
                raw_roots = t.resolved_roots.decode("utf-8", errors="replace")
                roots = [r for r in raw_roots.split(";") if r]
                targets.append(
                    JcDeepTargetInfo(
                        target_id=t.target_id.decode("utf-8", errors="replace"),
                        category=t.category.decode("utf-8", errors="replace"),
                        display_name=t.display_name.decode("utf-8", errors="replace"),
                        description=t.description.decode("utf-8", errors="replace"),
                        resolved_roots=roots,
                        risk_level=JcRiskLevel(t.risk_level),
                        is_available=bool(t.is_available),
                        requires_admin=bool(t.requires_admin),
                        default_enabled=bool(t.default_enabled),
                        is_browser_target=bool(t.is_browser_target),
                        browser_is_running=bool(t.browser_is_running),
                    )
                )
            return targets
        finally:
            self._jc_free_deep_target_list(res_ptr)

    def scan_deep_cleanup(
        self,
        target_ids: list[str] | None = None,
        test_root_override: str | None = None,
        min_age_seconds: int = 0,
        max_depth: int = 6,
        max_items: int = 5000,
        include_browser_caches: bool = True,
        include_recycle_bin: bool = False,
        cancel_token: ctypes.c_int32 | None = None,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcDeepScanResult:
        """Scan Deep Cleanup target categories for preview."""
        opts = CTypesDeepScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesDeepScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.target_ids_csv = ",".join(target_ids).encode("utf-8") if target_ids else None
        opts.test_root_override = (
            test_root_override.encode("utf-8") if test_root_override else None
        )
        opts.min_age_seconds = max(0, min_age_seconds)
        opts.max_depth = max(1, max_depth)
        opts.max_items = max(1, max_items)
        opts.include_browser_caches = 1 if include_browser_caches else 0
        opts.include_recycle_bin = 1 if include_recycle_bin else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        _cb_ref, cb_ptr = self._make_disk_progress_cb(progress_callback)
        opts.progress_cb = cb_ptr
        opts.user_data = None

        res_ptr = ctypes.POINTER(CTypesDeepScanResult)()
        ret = self._jc_scan_deep_cleanup(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            res = res_ptr.contents
            count = res.item_count
            items: list[JcDeepCleanupItem] = []
            if count > 0:
                dec = bytes.decode
                cls = JcDeepCleanupItem
                risk_map = _RISK_MAP
                items = [
                    cls(
                        target_id=dec(it.target_id, "utf-8", "replace"),
                        category=dec(it.category, "utf-8", "replace"),
                        display_name=dec(it.display_name, "utf-8", "replace"),
                        full_path=dec(it.full_path, "utf-8", "replace"),
                        approved_root=dec(it.approved_root, "utf-8", "replace"),
                        risk_level=(
                            rv
                            if (rv := risk_map.get(it.risk_level)) is not None
                            else JcRiskLevel(it.risk_level)
                        ),
                        size_bytes=it.size_bytes,
                        last_modified_ms=it.last_modified_ms,
                        is_locked=bool(it.is_locked),
                        requires_admin=bool(it.requires_admin),
                        is_virtual_recycle_bin=bool(it.is_virtual_recycle_bin),
                    )
                    for it in res.items[:count]
                ]
            return JcDeepScanResult(
                total_estimated_bytes=res.total_estimated_bytes,
                duration_ms=res.duration_ms,
                skipped_locked_count=res.skipped_locked_count,
                was_cancelled=bool(res.was_cancelled),
                items=items,
            )
        finally:
            self._jc_free_deep_scan_result(res_ptr)

    def execute_deep_cleanup(
        self,
        items: list[JcDeepCleanupItem],
        delete_mode: JcDeleteMode = JcDeleteMode.PERMANENT,
        is_dry_run: bool = False,
        test_root_override: str | None = None,
        test_trash_dir_override: str | None = None,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcCleanupReport:
        """Execute user-confirmed Deep Cleanup items."""
        opts = CTypesDeepCleanOptions()
        opts.struct_size = ctypes.sizeof(CTypesDeepCleanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.test_root_override = (
            test_root_override.encode("utf-8") if test_root_override else None
        )
        opts.test_trash_dir_override = (
            test_trash_dir_override.encode("utf-8") if test_trash_dir_override else None
        )
        opts.item_count = len(items)
        opts.is_dry_run = 1 if is_dry_run else 0
        opts.delete_mode = delete_mode.value
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        if items:
            c_arr = (CTypesDeepCleanupItem * len(items))()
            enc = _encode_cstr
            for c_it, item in zip(c_arr, items, strict=True):
                c_it.target_id = enc(item.target_id, 31)
                c_it.category = enc(item.category, 31)
                c_it.display_name = enc(item.display_name, 259)
                c_it.full_path = enc(item.full_path, 519)
                c_it.approved_root = enc(item.approved_root, 519)
                c_it.risk_level = item.risk_level.value
                c_it.size_bytes = item.size_bytes
                c_it.last_modified_ms = item.last_modified_ms
                c_it.is_locked = 1 if item.is_locked else 0
                c_it.requires_admin = 1 if item.requires_admin else 0
                c_it.is_virtual_recycle_bin = 1 if item.is_virtual_recycle_bin else 0
            opts.items = ctypes.cast(c_arr, ctypes.POINTER(CTypesDeepCleanupItem))
        else:
            opts.items = None

        report = CTypesCleanupReport()
        report.struct_size = ctypes.sizeof(CTypesCleanupReport)
        report.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_deep_cleanup(ctypes.byref(opts), ctypes.byref(report))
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

    def analyze_disk_space(
        self,
        root_path: str | None = None,
        max_depth: int = 3,
        max_nodes: int = 300,
        skip_os_protected_subtrees: bool = True,
        cancel_token: ctypes.c_int32 | None = None,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcSpaceAnalysisResult:
        """Analyze directory tree and file-type space usage for a drive or folder."""
        opts = CTypesSpaceAnalysisOptions()
        opts.struct_size = ctypes.sizeof(CTypesSpaceAnalysisOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.root_path = root_path.encode("utf-8") if root_path else None
        opts.max_depth = max(1, max_depth)
        opts.max_nodes = max(1, max_nodes)
        opts.skip_os_protected_subtrees = 1 if skip_os_protected_subtrees else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        _cb_ref, cb_ptr = self._make_disk_progress_cb(progress_callback)
        opts.progress_cb = cb_ptr
        opts.user_data = None

        res_ptr = ctypes.POINTER(CTypesSpaceAnalysisResult)()
        ret = self._jc_analyze_disk_space(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            res = res_ptr.contents
            dec = bytes.decode
            n_count = res.node_count
            nodes: list[JcSpaceNode] = []
            if n_count > 0:
                n_cls = JcSpaceNode
                nodes = [
                    n_cls(
                        name=dec(n.name, "utf-8", "replace"),
                        full_path=dec(n.full_path, "utf-8", "replace"),
                        parent_path=dec(n.parent_path, "utf-8", "replace"),
                        depth=n.depth,
                        is_directory=bool(n.is_directory),
                        is_protected=bool(n.is_protected),
                        size_bytes=n.size_bytes,
                        file_count=n.file_count,
                        dir_count=n.dir_count,
                        percent_of_root=n.percent_of_root,
                    )
                    for n in res.nodes[:n_count]
                ]
            c_count = res.category_count
            categories: list[JcSpaceCategory] = []
            if c_count > 0:
                c_cls = JcSpaceCategory
                categories = [
                    c_cls(
                        category=dec(c.category, "utf-8", "replace"),
                        size_bytes=c.size_bytes,
                        file_count=c.file_count,
                        percent_of_scanned=c.percent_of_scanned,
                    )
                    for c in res.categories[:c_count]
                ]
            return JcSpaceAnalysisResult(
                root_path=dec(res.root_path, "utf-8", "replace"),
                volume_total_bytes=res.volume_total_bytes,
                volume_used_bytes=res.volume_used_bytes,
                volume_available_bytes=res.volume_available_bytes,
                total_scanned_bytes=res.total_scanned_bytes,
                total_files_scanned=res.total_files_scanned,
                total_dirs_scanned=res.total_dirs_scanned,
                skipped_count=res.skipped_count,
                duration_ms=res.duration_ms,
                was_cancelled=bool(res.was_cancelled),
                nodes=nodes,
                categories=categories,
            )
        finally:
            self._jc_free_space_analysis_result(res_ptr)

    def scan_large_files(
        self,
        roots: list[str] | None = None,
        extension_filter: list[str] | None = None,
        min_size_bytes: int = 100 * 1024 * 1024,
        max_results: int = 500,
        exclude_os_protected: bool = True,
        cancel_token: ctypes.c_int32 | None = None,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcLargeFileScanResult:
        """Scan drives or folders for large files sorted largest-first."""
        opts = CTypesLargeFileScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesLargeFileScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.roots_csv = ";".join(roots).encode("utf-8") if roots else None
        opts.extension_filter_csv = (
            ";".join(extension_filter).encode("utf-8") if extension_filter else None
        )
        opts.min_size_bytes = max(0, min_size_bytes)
        opts.max_results = max(1, max_results)
        opts.exclude_os_protected = 1 if exclude_os_protected else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        _cb_ref, cb_ptr = self._make_disk_progress_cb(progress_callback)
        opts.progress_cb = cb_ptr
        opts.user_data = None

        res_ptr = ctypes.POINTER(CTypesLargeFileScanResult)()
        ret = self._jc_scan_large_files(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            res = res_ptr.contents
            count = res.item_count
            items: list[JcLargeFileItem] = []
            if count > 0:
                dec = bytes.decode
                cls = JcLargeFileItem
                items = [
                    cls(
                        full_path=dec(it.full_path, "utf-8", "replace"),
                        file_name=dec(it.file_name, "utf-8", "replace"),
                        parent_dir=dec(it.parent_dir, "utf-8", "replace"),
                        extension=dec(it.extension, "utf-8", "replace"),
                        category=dec(it.category, "utf-8", "replace"),
                        is_locked=bool(it.is_locked),
                        size_bytes=it.size_bytes,
                        last_modified_ms=it.last_modified_ms,
                        last_accessed_ms=it.last_accessed_ms,
                        is_read_only=bool(it.is_read_only),
                    )
                    for it in res.items[:count]
                ]
            return JcLargeFileScanResult(
                total_files_scanned=res.total_files_scanned,
                total_matched_count=res.total_matched_count,
                total_matched_bytes=res.total_matched_bytes,
                duration_ms=res.duration_ms,
                was_cancelled=bool(res.was_cancelled),
                items=items,
            )
        finally:
            self._jc_free_large_file_scan_result(res_ptr)

    def scan_duplicate_files(
        self,
        roots: list[str] | None = None,
        extension_filter: list[str] | None = None,
        min_size_bytes: int = 4096,
        max_size_bytes: int = 0,
        max_groups: int = 1000,
        exclude_os_protected: bool = True,
        cancel_token: ctypes.c_int32 | None = None,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcDuplicateScanResult:
        """Scan drives or folders for exact SHA-256 duplicate file groups."""
        opts = CTypesDuplicateScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesDuplicateScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.roots_csv = ";".join(roots).encode("utf-8") if roots else None
        opts.extension_filter_csv = (
            ";".join(extension_filter).encode("utf-8") if extension_filter else None
        )
        opts.min_size_bytes = max(0, min_size_bytes)
        opts.max_size_bytes = max(0, max_size_bytes)
        opts.max_groups = max(1, max_groups)
        opts.exclude_os_protected = 1 if exclude_os_protected else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        _cb_ref, cb_ptr = self._make_disk_progress_cb(progress_callback)
        opts.progress_cb = cb_ptr
        opts.user_data = None

        res_ptr = ctypes.POINTER(CTypesDuplicateScanResult)()
        ret = self._jc_scan_duplicate_files(ctypes.byref(opts), ctypes.byref(res_ptr))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            res = res_ptr.contents
            count = res.item_count
            items: list[JcDuplicateItem] = []
            if count > 0:
                dec = bytes.decode
                cls = JcDuplicateItem
                items = [
                    cls(
                        full_path=dec(it.full_path, "utf-8", "replace"),
                        file_name=dec(it.file_name, "utf-8", "replace"),
                        parent_dir=dec(it.parent_dir, "utf-8", "replace"),
                        sha256_hex=dec(it.sha256_hex, "utf-8", "replace"),
                        category=dec(it.category, "utf-8", "replace"),
                        size_bytes=it.size_bytes,
                        last_modified_ms=it.last_modified_ms,
                        group_id=it.group_id,
                        group_copy_count=it.group_copy_count,
                        suggested_keep=bool(it.suggested_keep),
                        is_locked=bool(it.is_locked),
                    )
                    for it in res.items[:count]
                ]
            return JcDuplicateScanResult(
                total_files_scanned=res.total_files_scanned,
                total_duplicate_groups=res.total_duplicate_groups,
                total_duplicate_files=res.total_duplicate_files,
                total_reclaimable_bytes=res.total_reclaimable_bytes,
                duration_ms=res.duration_ms,
                was_cancelled=bool(res.was_cancelled),
                items=items,
            )
        finally:
            self._jc_free_duplicate_scan_result(res_ptr)

    def execute_path_cleanup(
        self,
        items: list[JcPathCleanItem],
        delete_mode: JcDeleteMode = JcDeleteMode.TRASH,
        is_dry_run: bool = False,
        allowed_roots: list[str] | None = None,
        test_trash_dir_override: str | None = None,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcCleanupReport:
        """Trash or delete user-selected Large File / Duplicate paths with TOCTOU safety."""
        opts = CTypesPathCleanOptions()
        opts.struct_size = ctypes.sizeof(CTypesPathCleanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.allowed_roots_csv = ";".join(allowed_roots).encode("utf-8") if allowed_roots else None
        opts.test_trash_dir_override = (
            test_trash_dir_override.encode("utf-8") if test_trash_dir_override else None
        )
        opts.item_count = len(items)
        opts.delete_mode = delete_mode.value
        opts.is_dry_run = 1 if is_dry_run else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None

        if items:
            c_arr = (CTypesPathCleanItem * len(items))()
            enc = _encode_cstr
            for c_it, item in zip(c_arr, items, strict=True):
                c_it.full_path = enc(item.full_path, 519)
                c_it.expected_size_bytes = item.expected_size_bytes
                c_it.expected_mtime_ms = item.expected_mtime_ms
            opts.items = ctypes.cast(c_arr, ctypes.POINTER(CTypesPathCleanItem))
        else:
            opts.items = None

        report = CTypesCleanupReport()
        report.struct_size = ctypes.sizeof(CTypesCleanupReport)
        report.abi_version = JC_CURRENT_ABI_VERSION

        ret = self._jc_execute_path_cleanup(ctypes.byref(opts), ctypes.byref(report))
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

    # ── Network Monitor, Diagnostics & Local Security Inspection ──────

    def get_network_overview(self) -> JcNetworkOverview:
        """Retrieve active adapters, Wi-Fi link/security info, DNS, gateway, and host."""
        ov = CTypesNetworkOverview()
        ov.struct_size = ctypes.sizeof(CTypesNetworkOverview)
        ov.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_get_network_overview(ctypes.byref(ov))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        try:
            dec = bytes.decode
            kind_map = _NET_ADAPTER_KIND_MAP
            adapters: list[JcNetworkAdapter] = []
            if ov.adapter_count > 0 and ov.adapters:
                for a in ov.adapters[: ov.adapter_count]:
                    adapters.append(
                        JcNetworkAdapter(
                            adapter_kind=kind_map.get(a.adapter_kind, JcNetAdapterKind.OTHER),
                            is_up=bool(a.is_up),
                            is_default=bool(a.is_default),
                            has_wifi=bool(a.has_wifi),
                            dhcp_enabled=bool(a.dhcp_enabled),
                            ipv4_prefix_len=a.ipv4_prefix_len,
                            mtu=a.mtu,
                            wifi_signal_percent=a.wifi_signal_percent,
                            wifi_rssi_dbm=a.wifi_rssi_dbm,
                            wifi_channel=a.wifi_channel,
                            wifi_freq_mhz=a.wifi_freq_mhz,
                            tx_link_mbps=a.tx_link_mbps,
                            rx_link_mbps=a.rx_link_mbps,
                            name=dec(a.name, "utf-8", "replace"),
                            description=dec(a.description, "utf-8", "replace"),
                            mac_address=dec(a.mac_address, "utf-8", "replace"),
                            mac_vendor=dec(a.mac_vendor, "utf-8", "replace"),
                            ipv4_address=dec(a.ipv4_address, "utf-8", "replace"),
                            subnet_mask=dec(a.subnet_mask, "utf-8", "replace"),
                            ipv6_address=dec(a.ipv6_address, "utf-8", "replace"),
                            gateway_ipv4=dec(a.gateway_ipv4, "utf-8", "replace"),
                            dhcp_server=dec(a.dhcp_server, "utf-8", "replace"),
                            dns_servers=dec(a.dns_servers, "utf-8", "replace"),
                            wifi_ssid=dec(a.wifi_ssid, "utf-8", "replace"),
                            wifi_bssid=dec(a.wifi_bssid, "utf-8", "replace"),
                            wifi_phy_type=dec(a.wifi_phy_type, "utf-8", "replace"),
                            wifi_band=dec(a.wifi_band, "utf-8", "replace"),
                            wifi_auth=dec(a.wifi_auth, "utf-8", "replace"),
                            wifi_cipher=dec(a.wifi_cipher, "utf-8", "replace"),
                            security_note=dec(a.security_note, "utf-8", "replace"),
                        )
                    )
            return JcNetworkOverview(
                has_default_route=bool(ov.has_default_route),
                primary_index=ov.primary_index,
                timestamp_ms=ov.timestamp_ms,
                primary_gateway=dec(ov.primary_gateway, "utf-8", "replace"),
                primary_dns=dec(ov.primary_dns, "utf-8", "replace"),
                hostname=dec(ov.hostname, "utf-8", "replace"),
                adapters=adapters,
            )
        finally:
            self._jc_free_network_overview(ctypes.byref(ov))

    def ping_host(
        self,
        host: str,
        count: int = 5,
        timeout_ms: int = 1500,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcPingResult:
        """Execute native ICMP ping series measuring RTT stats, jitter, loss %, and DNS."""
        opts = CTypesPingOptions()
        opts.struct_size = ctypes.sizeof(CTypesPingOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.count = max(1, min(20, int(count)))
        opts.timeout_ms = max(100, min(10000, int(timeout_ms)))
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        opts.host = _encode_cstr(host, 255)

        res = CTypesPingResult()
        res.struct_size = ctypes.sizeof(CTypesPingResult)
        res.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_ping_host(ctypes.byref(opts), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED, JcStatus.ERROR_IO_ERROR):
            raise JcNativeError(status, self.get_status_message(status))
        dec = bytes.decode
        return JcPingResult(
            host=dec(res.host, "utf-8", "replace"),
            resolved_ip=dec(res.resolved_ip, "utf-8", "replace"),
            dns_resolve_ms=res.dns_resolve_ms,
            probes_sent=res.probes_sent,
            probes_received=res.probes_received,
            packet_loss_percent=res.packet_loss_percent,
            min_rtt_ms=res.min_rtt_ms,
            avg_rtt_ms=res.avg_rtt_ms,
            max_rtt_ms=res.max_rtt_ms,
            jitter_ms=res.jitter_ms,
            last_ttl=res.last_ttl,
            was_cancelled=bool(res.was_cancelled),
            error_message=dec(res.error_message, "utf-8", "replace"),
        )

    def trace_route(
        self,
        host: str,
        max_hops: int = 20,
        timeout_ms: int = 1200,
        cancel_token: ctypes.c_int32 | None = None,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcTracerouteResult:
        """Run unprivileged hop-by-hop ICMP traceroute."""
        opts = CTypesTracerouteOptions()
        opts.struct_size = ctypes.sizeof(CTypesTracerouteOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.max_hops = max(1, min(30, int(max_hops)))
        opts.timeout_ms = max(150, min(5000, int(timeout_ms)))
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        _cb_ref, cb_ptr = self._make_disk_progress_cb(progress_callback)
        opts.progress_cb = cb_ptr
        opts.user_data = None
        opts.host = _encode_cstr(host, 255)

        res = CTypesTracerouteResult()
        res.struct_size = ctypes.sizeof(CTypesTracerouteResult)
        res.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_trace_route(ctypes.byref(opts), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED, JcStatus.ERROR_IO_ERROR):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            dec = bytes.decode
            hops: list[JcTracerouteHop] = []
            if res.hop_count > 0 and res.hops:
                hops = [
                    JcTracerouteHop(
                        hop_number=h.hop_number,
                        timed_out=bool(h.timed_out),
                        rtt_ms=h.rtt_ms,
                        ip_address=dec(h.ip_address, "utf-8", "replace"),
                        hostname=dec(h.hostname, "utf-8", "replace"),
                    )
                    for h in res.hops[: res.hop_count]
                ]
            return JcTracerouteResult(
                resolved_ip=dec(res.resolved_ip, "utf-8", "replace"),
                reached_target=bool(res.reached_target),
                was_cancelled=bool(res.was_cancelled),
                error_message=dec(res.error_message, "utf-8", "replace"),
                hops=hops,
            )
        finally:
            self._jc_free_traceroute_result(ctypes.byref(res))

    def scan_lan_devices(
        self,
        subnet_cidr: str = "",
        timeout_ms: int = 250,
        include_ping_rtt: bool = True,
        cancel_token: ctypes.c_int32 | None = None,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcLanScanResult:
        """Scan active local `/24` subnet for connected Wi-Fi/LAN devices."""
        opts = CTypesLanScanOptions()
        opts.struct_size = ctypes.sizeof(CTypesLanScanOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.timeout_ms = max(80, min(1000, int(timeout_ms)))
        opts.include_ping_rtt = 1 if include_ping_rtt else 0
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        _cb_ref, cb_ptr = self._make_disk_progress_cb(progress_callback)
        opts.progress_cb = cb_ptr
        opts.user_data = None
        opts.subnet_cidr = _encode_cstr(subnet_cidr.strip(), 63)

        res = CTypesLanScanResult()
        res.struct_size = ctypes.sizeof(CTypesLanScanResult)
        res.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_scan_lan_devices(ctypes.byref(opts), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            dec = bytes.decode
            devices: list[JcLanDevice] = []
            if res.device_count > 0 and res.devices:
                devices = [
                    JcLanDevice(
                        is_gateway=bool(d.is_gateway),
                        is_local_host=bool(d.is_local_host),
                        is_reachable=bool(d.is_reachable),
                        rtt_ms=d.rtt_ms,
                        ip_address=dec(d.ip_address, "utf-8", "replace"),
                        mac_address=dec(d.mac_address, "utf-8", "replace"),
                        vendor=dec(d.vendor, "utf-8", "replace"),
                        hostname=dec(d.hostname, "utf-8", "replace"),
                        device_role=dec(d.device_role, "utf-8", "replace"),
                    )
                    for d in res.devices[: res.device_count]
                ]
            return JcLanScanResult(
                subnet_cidr=dec(res.subnet_cidr, "utf-8", "replace"),
                gateway_ip=dec(res.gateway_ip, "utf-8", "replace"),
                local_ip=dec(res.local_ip, "utf-8", "replace"),
                hosts_probed=res.hosts_probed,
                duration_ms=res.duration_ms,
                was_cancelled=bool(res.was_cancelled),
                devices=devices,
            )
        finally:
            self._jc_free_lan_scan_result(ctypes.byref(res))

    def probe_lan_ports(
        self,
        target_ip: str,
        custom_ports: list[int] | None = None,
        timeout_ms: int = 350,
        cancel_token: ctypes.c_int32 | None = None,
    ) -> JcPortProbeResult:
        """Probe common service ports strictly on local RFC1918/loopback targets."""
        opts = CTypesPortProbeOptions()
        opts.struct_size = ctypes.sizeof(CTypesPortProbeOptions)
        opts.abi_version = JC_CURRENT_ABI_VERSION
        opts.timeout_ms = max(80, min(2000, int(timeout_ms)))
        opts.cancel_token = ctypes.pointer(cancel_token) if cancel_token is not None else None
        opts.target_ip = _encode_cstr(target_ip.strip(), 63)

        if custom_ports:
            valid_ports = [int(p) for p in custom_ports if 1 <= int(p) <= 65535][:256]
            c_ports = (ctypes.c_uint16 * len(valid_ports))(*valid_ports)
            opts.custom_port_count = len(valid_ports)
            opts.custom_ports = ctypes.cast(c_ports, ctypes.POINTER(ctypes.c_uint16))
        else:
            c_ports = None
            opts.custom_port_count = 0
            opts.custom_ports = None

        res = CTypesPortProbeResult()
        res.struct_size = ctypes.sizeof(CTypesPortProbeResult)
        res.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_probe_lan_ports(ctypes.byref(opts), ctypes.byref(res))
        status = JcStatus(ret)
        if status not in (JcStatus.OK, JcStatus.ERROR_CANCELLED):
            raise JcNativeError(status, self.get_status_message(status))
        try:
            dec = bytes.decode
            st_map = _PORT_STATE_MAP
            rk_map = _NET_RISK_MAP
            entries: list[JcPortProbeEntry] = []
            if res.entry_count > 0 and res.entries:
                entries = [
                    JcPortProbeEntry(
                        port=e.port,
                        state=st_map.get(e.state, JcPortState.CLOSED),
                        risk_level=rk_map.get(e.risk_level, JcNetRiskLevel.INFO),
                        service_name=dec(e.service_name, "utf-8", "replace"),
                        banner=dec(e.banner, "utf-8", "replace"),
                        risk_note=dec(e.risk_note, "utf-8", "replace"),
                    )
                    for e in res.entries[: res.entry_count]
                ]
            return JcPortProbeResult(
                target_ip=dec(res.target_ip, "utf-8", "replace"),
                open_count=res.open_count,
                duration_ms=res.duration_ms,
                was_cancelled=bool(res.was_cancelled),
                entries=entries,
            )
        finally:
            self._jc_free_port_probe_result(ctypes.byref(res))

    def list_network_connections(self) -> JcNetConnectionsResult:
        """List active TCP/UDP sockets and owning processes on the local host."""
        res = CTypesNetConnectionsResult()
        res.struct_size = ctypes.sizeof(CTypesNetConnectionsResult)
        res.abi_version = JC_CURRENT_ABI_VERSION
        ret = self._jc_list_network_connections(ctypes.byref(res))
        status = JcStatus(ret)
        if status != JcStatus.OK:
            raise JcNativeError(status, self.get_status_message(status))
        try:
            dec = bytes.decode
            conns: list[JcNetConnection] = []
            if res.connection_count > 0 and res.connections:
                conns = [
                    JcNetConnection(
                        pid=c.pid,
                        local_port=c.local_port,
                        remote_port=c.remote_port,
                        is_listening=bool(c.is_listening),
                        protocol=dec(c.protocol, "utf-8", "replace"),
                        local_addr=dec(c.local_addr, "utf-8", "replace"),
                        remote_addr=dec(c.remote_addr, "utf-8", "replace"),
                        state=dec(c.state, "utf-8", "replace"),
                        process_name=dec(c.process_name, "utf-8", "replace"),
                    )
                    for c in res.connections[: res.connection_count]
                ]
            return JcNetConnectionsResult(
                tcp_established_count=res.tcp_established_count,
                tcp_listening_count=res.tcp_listening_count,
                udp_endpoint_count=res.udp_endpoint_count,
                connections=conns,
            )
        finally:
            self._jc_free_net_connections_result(ctypes.byref(res))


_global_instance: NativeCore | None = None


def get_native_core() -> NativeCore:
    """Return a singleton instance of NativeCore."""
    global _global_instance
    if _global_instance is None:
        _global_instance = NativeCore()
    return _global_instance
