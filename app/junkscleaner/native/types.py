"""Type definitions and ctypes structures matching jc_types.h."""

import ctypes
from dataclasses import dataclass
from enum import IntEnum, IntFlag

JC_ABI_VERSION_MAJOR: int = 1
JC_ABI_VERSION_MINOR: int = 0
JC_ABI_VERSION_PATCH: int = 0

JC_CURRENT_ABI_VERSION: int = (
    (JC_ABI_VERSION_MAJOR << 24) | (JC_ABI_VERSION_MINOR << 16) | JC_ABI_VERSION_PATCH
)


class JcStatus(IntEnum):
    """Status and error codes matching jc_status_t."""

    OK = 0
    ERROR_INVALID_ARGUMENT = 1
    ERROR_UNSUPPORTED = 2
    ERROR_PERMISSION_DENIED = 3
    ERROR_CANCELLED = 4
    ERROR_PARTIAL_SUCCESS = 5
    ERROR_IO_ERROR = 6
    ERROR_INTERNAL = 7
    ERROR_ABI_MISMATCH = 8
    ERROR_BUFFER_TOO_SMALL = 9


class JcOsFamily(IntEnum):
    """OS family enum matching jc_os_family_t."""

    UNKNOWN = 0
    WINDOWS = 1
    LINUX = 2


class JcArchitecture(IntEnum):
    """Architecture enum matching jc_architecture_t."""

    UNKNOWN = 0
    X86_64 = 1
    AARCH64 = 2
    X86 = 3


class JcCapabilityFlags(IntFlag):
    """Capability flags matching jc_capability_flags_t."""

    NONE = 0
    CPU_MONITORING = 1 << 0
    MEMORY_MONITORING = 1 << 1
    DISK_MONITORING = 1 << 2
    CLEANUP_TEMP_FILES = 1 << 3
    STORAGE_ANALYZER = 1 << 4
    PROCESS_MONITORING = 1 << 5
    STANDBY_LIST_OPS = 1 << 6
    DROP_CACHES_OPS = 1 << 7
    APP_UNINSTALLER = 1 << 8


class JcSnapshotValidityFlags(IntFlag):
    """Validity bitmask flags for system snapshot fields."""

    NONE = 0
    CPU_USAGE = 1 << 0
    CPU_CORES = 1 << 1
    MEM_TOTAL = 1 << 2
    MEM_USED = 1 << 3
    MEM_AVAILABLE = 1 << 4
    MEM_CACHED = 1 << 5
    MEM_COMMITTED = 1 << 6
    MEM_COMMIT_LIMIT = 1 << 7
    SWAP_TOTAL = 1 << 8
    SWAP_USED = 1 << 9
    PRIMARY_DISK = 1 << 10
    PROCESS_COUNT = 1 << 11
    THREAD_COUNT = 1 << 12


JC_MAX_SNAPSHOT_DISKS: int = 8


def format_bytes(num_bytes: int) -> str:
    """Format bytes into binary prefix string (B, KiB, MiB, GiB, TiB)."""
    if num_bytes < 1024:
        return f"{num_bytes} B"
    units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]
    val = float(num_bytes)
    for u in units:
        if val < 1024.0 or u == units[-1]:
            return f"{val:.2f} {u}"
        val /= 1024.0
    return f"{num_bytes} B"


class CTypesDiskInfo(ctypes.Structure):
    """Internal ctypes structure for jc_disk_info_t."""

    _fields_ = [
        ("mount_point", ctypes.c_char * 32),
        ("total_bytes", ctypes.c_uint64),
        ("free_bytes", ctypes.c_uint64),
        ("available_bytes", ctypes.c_uint64),
    ]


class CTypesSystemSnapshot(ctypes.Structure):
    """Internal ctypes structure for jc_system_snapshot_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("timestamp_ms", ctypes.c_uint64),
        ("validity_flags", ctypes.c_uint64),
        ("cpu_usage_percent", ctypes.c_double),
        ("logical_cpu_cores", ctypes.c_uint32),
        ("physical_cpu_cores", ctypes.c_uint32),
        ("memory_total_bytes", ctypes.c_uint64),
        ("memory_used_bytes", ctypes.c_uint64),
        ("memory_available_bytes", ctypes.c_uint64),
        ("memory_cached_bytes", ctypes.c_uint64),
        ("memory_committed_bytes", ctypes.c_uint64),
        ("memory_commit_limit_bytes", ctypes.c_uint64),
        ("swap_total_bytes", ctypes.c_uint64),
        ("swap_used_bytes", ctypes.c_uint64),
        ("process_count", ctypes.c_uint32),
        ("thread_count", ctypes.c_uint32),
        ("disk_count", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("disks", CTypesDiskInfo * JC_MAX_SNAPSHOT_DISKS),
    ]


class CTypesCleanupItem(ctypes.Structure):
    """Internal ctypes structure for jc_cleanup_item_t."""

    _fields_ = [
        ("target_id", ctypes.c_char * 32),
        ("relative_path", ctypes.c_char * 260),
        ("display_path", ctypes.c_char * 260),
        ("size_bytes", ctypes.c_uint64),
        ("last_modified_ms", ctypes.c_uint64),
        ("risk_level", ctypes.c_uint32),
        ("is_locked", ctypes.c_uint32),
    ]


class CTypesScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("custom_root_override", ctypes.c_char_p),
        ("min_age_seconds", ctypes.c_uint32),
        ("max_depth", ctypes.c_uint32),
    ]


class CTypesScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("total_candidates_count", ctypes.c_uint64),
        ("total_estimated_bytes", ctypes.c_uint64),
        ("item_count", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesCleanupItem)),
    ]


class CTypesCleanupOptions(ctypes.Structure):
    """Internal ctypes structure for jc_cleanup_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("custom_root_override", ctypes.c_char_p),
        ("item_count", ctypes.c_uint32),
        ("is_dry_run", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesCleanupItem)),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesCleanupReport(ctypes.Structure):
    """Internal ctypes structure for jc_cleanup_report_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("duration_ms", ctypes.c_uint64),
        ("selected_count", ctypes.c_uint64),
        ("deleted_count", ctypes.c_uint64),
        ("skipped_count", ctypes.c_uint64),
        ("failed_count", ctypes.c_uint64),
        ("actual_bytes_deleted", ctypes.c_uint64),
        ("was_cancelled", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class CTypesVersionInfo(ctypes.Structure):
    """Internal ctypes structure for jc_version_info_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("major", ctypes.c_uint32),
        ("minor", ctypes.c_uint32),
        ("patch", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class CTypesCapabilities(ctypes.Structure):
    """Internal ctypes structure for jc_capabilities_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("os_family", ctypes.c_uint32),
        ("architecture", ctypes.c_uint32),
        ("supported_capabilities", ctypes.c_uint64),
        ("elevated_capabilities", ctypes.c_uint64),
        ("os_version_string", ctypes.c_char * 64),
    ]


@dataclass(frozen=True)
class JcVersionInfo:
    """Idiomatic Python representation of jc_version_info_t."""

    major: int
    minor: int
    patch: int
    abi_version: int

    @property
    def version_string(self) -> str:
        return f"{self.major}.{self.minor}.{self.patch}"


@dataclass(frozen=True)
class JcCapabilities:
    """Idiomatic Python representation of jc_capabilities_t."""

    os_family: JcOsFamily
    architecture: JcArchitecture
    supported_capabilities: JcCapabilityFlags
    elevated_capabilities: JcCapabilityFlags
    os_version_string: str

    def supports(self, flag: JcCapabilityFlags) -> bool:
        return bool(self.supported_capabilities & flag)

    def requires_elevation(self, flag: JcCapabilityFlags) -> bool:
        return bool(self.elevated_capabilities & flag)


@dataclass(frozen=True)
class JcDiskInfo:
    """Idiomatic representation of jc_disk_info_t."""

    mount_point: str
    total_bytes: int
    free_bytes: int
    available_bytes: int

    @property
    def used_bytes(self) -> int:
        return max(0, self.total_bytes - self.free_bytes)

    @property
    def used_percent(self) -> float:
        if self.total_bytes == 0:
            return 0.0
        return (self.used_bytes * 100.0) / self.total_bytes

    @property
    def total_display(self) -> str:
        return format_bytes(self.total_bytes)

    @property
    def free_display(self) -> str:
        return format_bytes(self.free_bytes)

    @property
    def used_display(self) -> str:
        return format_bytes(self.used_bytes)


@dataclass(frozen=True)
class JcSystemSnapshot:
    """Idiomatic representation of jc_system_snapshot_t."""

    timestamp_ms: int
    validity_flags: JcSnapshotValidityFlags
    cpu_usage_percent: float
    logical_cpu_cores: int
    physical_cpu_cores: int
    memory_total_bytes: int
    memory_used_bytes: int
    memory_available_bytes: int
    memory_cached_bytes: int
    memory_committed_bytes: int
    memory_commit_limit_bytes: int
    swap_total_bytes: int
    swap_used_bytes: int
    process_count: int
    thread_count: int
    disks: list[JcDiskInfo]

    def is_valid(self, flag: JcSnapshotValidityFlags) -> bool:
        return bool(self.validity_flags & flag)

    @property
    def cpu_usage_display(self) -> str:
        if self.is_valid(JcSnapshotValidityFlags.CPU_USAGE):
            return f"{self.cpu_usage_percent:.1f}%"
        return "N/A"

    @property
    def memory_used_percent(self) -> float | None:
        if self.is_valid(JcSnapshotValidityFlags.MEM_TOTAL) and self.memory_total_bytes > 0:
            return (self.memory_used_bytes * 100.0) / self.memory_total_bytes
        return None

    @property
    def memory_used_display(self) -> str:
        if self.is_valid(JcSnapshotValidityFlags.MEM_USED):
            return format_bytes(self.memory_used_bytes)
        return "N/A"

    @property
    def memory_total_display(self) -> str:
        if self.is_valid(JcSnapshotValidityFlags.MEM_TOTAL):
            return format_bytes(self.memory_total_bytes)
        return "N/A"

    @property
    def memory_available_display(self) -> str:
        if self.is_valid(JcSnapshotValidityFlags.MEM_AVAILABLE):
            return format_bytes(self.memory_available_bytes)
        return "N/A"

    @property
    def memory_cached_display(self) -> str:
        if self.is_valid(JcSnapshotValidityFlags.MEM_CACHED):
            return format_bytes(self.memory_cached_bytes)
        return "N/A"


class JcRiskLevel(IntEnum):
    """Cleanup risk classifications matching jc_risk_level_t."""

    LOW = 1
    MEDIUM = 2
    HIGH = 3


@dataclass(frozen=True)
class JcCleanupItem:
    """Discovered disposable cleanup item metadata."""

    target_id: str
    relative_path: str
    display_path: str
    size_bytes: int
    last_modified_ms: int
    risk_level: JcRiskLevel
    is_locked: bool

    @property
    def size_display(self) -> str:
        return format_bytes(self.size_bytes)


@dataclass(frozen=True)
class JcScanResult:
    """Discovered candidate items and aggregated metadata."""

    total_candidates_count: int
    total_estimated_bytes: int
    items: list[JcCleanupItem]

    @property
    def total_estimated_display(self) -> str:
        return format_bytes(self.total_estimated_bytes)


@dataclass(frozen=True)
class JcCleanupReport:
    """Report detailing actual deleted files and bytes freed."""

    duration_ms: int
    selected_count: int
    deleted_count: int
    skipped_count: int
    failed_count: int
    actual_bytes_deleted: int
    was_cancelled: bool

    @property
    def actual_deleted_display(self) -> str:
        return format_bytes(self.actual_bytes_deleted)


class JcMemoryOperationFlags(IntFlag):
    """Memory cleanup operation flags matching jc_memory_operation_flags_t."""

    NONE = 0
    WORKING_SETS = 1 << 0
    SYSTEM_CACHE = 1 << 1
    STANDBY_LIST = 1 << 2
    MODIFIED_LIST = 1 << 3
    COMBINED_LIST = 1 << 4
    REGISTRY_CACHE = 1 << 5
    MODIFIED_FILE_CACHE = 1 << 6
    STANDBY_LOW_PRIORITY = 1 << 7


class CTypesMemoryCleanParams(ctypes.Structure):
    """Internal ctypes structure for jc_memory_clean_params_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("operations_mask", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class CTypesMemoryCleanResult(ctypes.Structure):
    """Internal ctypes structure for jc_memory_clean_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("before_used_bytes", ctypes.c_uint64),
        ("after_used_bytes", ctypes.c_uint64),
        ("bytes_reclaimed", ctypes.c_uint64),
        ("operations_attempted", ctypes.c_uint32),
        ("operations_succeeded", ctypes.c_uint32),
        ("operations_failed", ctypes.c_uint32),
        ("processes_trimmed", ctypes.c_uint32),
        ("processes_failed", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


@dataclass(frozen=True)
class JcMemoryCleanResult:
    """Idiomatic Python report of memory optimization operations."""

    before_used_bytes: int
    after_used_bytes: int
    bytes_reclaimed: int
    operations_attempted: JcMemoryOperationFlags
    operations_succeeded: JcMemoryOperationFlags
    operations_failed: JcMemoryOperationFlags
    processes_trimmed: int
    processes_failed: int

    @property
    def bytes_reclaimed_display(self) -> str:
        return format_bytes(self.bytes_reclaimed)

    @property
    def before_used_display(self) -> str:
        return format_bytes(self.before_used_bytes)

    @property
    def after_used_display(self) -> str:
        return format_bytes(self.after_used_bytes)


JC_MAX_MEMORY_OP_REPORTS: int = 8


def format_signed_bytes(delta_bytes: int) -> str:
    """Format signed byte delta with explicit +/- sign."""
    if delta_bytes == 0:
        return "0 B"
    sign = "+" if delta_bytes > 0 else "-"
    return f"{sign}{format_bytes(abs(delta_bytes))}"


class JcMemoryOpStatus(IntEnum):
    """Per-operation status matching jc_memory_op_status_t."""

    NOT_REQUESTED = 0
    SUCCESS = 1
    FAILED = 2
    UNSUPPORTED = 3
    PERMISSION_DENIED = 4


class JcMemoryDetailsValidityFlags(IntFlag):
    """Validity flags matching jc_memory_details_validity_t."""

    NONE = 0
    PHYS = 1 << 0
    PAGEFILE = 1 << 1
    COMMIT = 1 << 2
    SYSTEM_CACHE = 1 << 3
    MEMORY_LISTS = 1 << 4


class CTypesMemoryDetails(ctypes.Structure):
    """Internal ctypes structure for jc_memory_details_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("timestamp_ms", ctypes.c_uint64),
        ("validity_flags", ctypes.c_uint64),
        ("memory_load_percent", ctypes.c_uint32),
        ("page_size_bytes", ctypes.c_uint32),
        ("physical_total_bytes", ctypes.c_uint64),
        ("physical_available_bytes", ctypes.c_uint64),
        ("pagefile_total_bytes", ctypes.c_uint64),
        ("pagefile_available_bytes", ctypes.c_uint64),
        ("commit_total_bytes", ctypes.c_uint64),
        ("commit_limit_bytes", ctypes.c_uint64),
        ("system_cache_bytes", ctypes.c_uint64),
        ("standby_bytes", ctypes.c_uint64),
        ("modified_bytes", ctypes.c_uint64),
        ("free_bytes", ctypes.c_uint64),
        ("zeroed_bytes", ctypes.c_uint64),
    ]


class CTypesMemoryOpReport(ctypes.Structure):
    """Internal ctypes structure for jc_memory_op_report_t."""

    _fields_ = [
        ("operation_flag", ctypes.c_uint32),
        ("op_status", ctypes.c_uint32),
        ("native_status", ctypes.c_int32),
        ("is_ntstatus", ctypes.c_uint32),
        ("duration_ms", ctypes.c_uint64),
        ("available_before_bytes", ctypes.c_uint64),
        ("available_after_bytes", ctypes.c_uint64),
        ("available_delta_bytes", ctypes.c_int64),
        ("items_processed", ctypes.c_uint32),
        ("items_failed", ctypes.c_uint32),
        ("message", ctypes.c_char * 160),
    ]


class CTypesMemoryCleanExParams(ctypes.Structure):
    """Internal ctypes structure for jc_memory_clean_ex_params_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("operations_mask", ctypes.c_uint32),
        ("exclusion_count", ctypes.c_uint32),
        ("excluded_process_names", ctypes.POINTER(ctypes.c_char_p)),
        ("trim_own_working_set", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class CTypesMemoryCleanExResult(ctypes.Structure):
    """Internal ctypes structure for jc_memory_clean_ex_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("before_details", CTypesMemoryDetails),
        ("after_details", CTypesMemoryDetails),
        ("total_duration_ms", ctypes.c_uint64),
        ("operations_attempted", ctypes.c_uint32),
        ("operations_succeeded", ctypes.c_uint32),
        ("operations_failed", ctypes.c_uint32),
        ("operations_unsupported", ctypes.c_uint32),
        ("op_report_count", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("op_reports", CTypesMemoryOpReport * JC_MAX_MEMORY_OP_REPORTS),
    ]


@dataclass(frozen=True)
class JcMemoryDetails:
    """Detailed memory breakdown from GlobalMemoryStatusEx, GetPerformanceInfo, and memory lists."""

    timestamp_ms: int
    validity_flags: JcMemoryDetailsValidityFlags
    memory_load_percent: int
    page_size_bytes: int
    physical_total_bytes: int
    physical_available_bytes: int
    pagefile_total_bytes: int
    pagefile_available_bytes: int
    commit_total_bytes: int
    commit_limit_bytes: int
    system_cache_bytes: int
    standby_bytes: int
    modified_bytes: int
    free_bytes: int
    zeroed_bytes: int

    def is_valid(self, flag: JcMemoryDetailsValidityFlags) -> bool:
        return bool(self.validity_flags & flag)

    @property
    def physical_in_use_bytes(self) -> int:
        return max(0, self.physical_total_bytes - self.physical_available_bytes)


@dataclass(frozen=True)
class JcMemoryOpReport:
    """Per-operation execution diagnostics."""

    operation_flag: JcMemoryOperationFlags
    op_status: JcMemoryOpStatus
    native_status: int
    is_ntstatus: bool
    duration_ms: int
    available_before_bytes: int
    available_after_bytes: int
    available_delta_bytes: int
    items_processed: int
    items_failed: int
    message: str

    @property
    def native_status_display(self) -> str:
        if self.native_status == 0 and self.op_status == JcMemoryOpStatus.SUCCESS:
            return "0x00000000" if self.is_ntstatus else "0 (OK)"
        if self.is_ntstatus:
            return f"NTSTATUS 0x{self.native_status & 0xFFFFFFFF:08X}"
        return f"Win32 {self.native_status}"

    @property
    def available_delta_display(self) -> str:
        return format_signed_bytes(self.available_delta_bytes)


@dataclass(frozen=True)
class JcMemoryCleanExResult:
    """Extended memory optimization report with before/after snapshots and per-op diagnostics."""

    overall_status: JcStatus
    before_details: JcMemoryDetails
    after_details: JcMemoryDetails
    total_duration_ms: int
    operations_attempted: JcMemoryOperationFlags
    operations_succeeded: JcMemoryOperationFlags
    operations_failed: JcMemoryOperationFlags
    operations_unsupported: JcMemoryOperationFlags
    op_reports: list[JcMemoryOpReport]

    @property
    def available_delta_bytes(self) -> int:
        return (
            self.after_details.physical_available_bytes
            - self.before_details.physical_available_bytes
        )

    @property
    def available_delta_display(self) -> str:
        return format_signed_bytes(self.available_delta_bytes)

    @property
    def before_available_display(self) -> str:
        return format_bytes(self.before_details.physical_available_bytes)

    @property
    def after_available_display(self) -> str:
        return format_bytes(self.after_details.physical_available_bytes)


class JcAppInstallerType(IntEnum):
    """Detected installer framework matching jc_app_installer_type_t."""

    UNKNOWN = 0
    WIN32 = 1
    MSI = 2
    INNO = 3
    NSIS = 4
    APPX = 5


class JcAppHive(IntEnum):
    """Registry hive view matching jc_app_hive_t."""

    UNKNOWN = 0
    HKLM_64 = 1
    HKLM_32 = 2
    HKCU = 3
    APPX = 4
    MSI_USERDATA = 5


class JcRegHive(IntEnum):
    """Registry hive / WOW64 target view matching jc_reg_hive_t."""

    UNKNOWN = 0
    HKLM_64 = 1
    HKLM_32 = 2
    HKCU_64 = 3
    HKCU_32 = 4
    HKCR = 5


class JcLeftoverCategory(IntEnum):
    """File leftover category matching jc_leftover_category_t."""

    INSTALL_DIR = 0
    APPDATA_LOCAL = 1
    APPDATA_ROAMING = 2
    PROGRAM_DATA = 3
    SHORTCUT = 4


JC_APP_ICON_SIZE: int = 32
JC_APP_ICON_BYTES: int = JC_APP_ICON_SIZE * JC_APP_ICON_SIZE * 4


class CTypesInstalledApp(ctypes.Structure):
    """Internal ctypes structure for jc_installed_app_t."""

    _fields_ = [
        ("app_id", ctypes.c_char * 256),
        ("display_name", ctypes.c_char * 256),
        ("publisher", ctypes.c_char * 256),
        ("display_version", ctypes.c_char * 64),
        ("install_date", ctypes.c_char * 32),
        ("install_location", ctypes.c_char * 512),
        ("uninstall_string", ctypes.c_char * 512),
        ("quiet_uninstall_string", ctypes.c_char * 512),
        ("icon_source", ctypes.c_char * 512),
        ("registry_key_path", ctypes.c_char * 512),
        ("product_code", ctypes.c_char * 64),
        ("package_full_name", ctypes.c_char * 256),
        ("estimated_size_bytes", ctypes.c_uint64),
        ("installer_type", ctypes.c_uint32),
        ("hive", ctypes.c_uint32),
        ("is_windows_installer", ctypes.c_uint32),
        ("has_quiet_uninstall", ctypes.c_uint32),
        ("can_uninstall", ctypes.c_uint32),
        ("is_store_app", ctypes.c_uint32),
    ]


class CTypesAppIcon(ctypes.Structure):
    """Internal ctypes structure for jc_app_icon_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("width", ctypes.c_uint32),
        ("height", ctypes.c_uint32),
        ("has_icon", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("rgba_pixels", ctypes.c_uint8 * JC_APP_ICON_BYTES),
    ]


class CTypesAppListOptions(ctypes.Structure):
    """Internal ctypes structure for jc_app_list_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("include_system_components", ctypes.c_uint32),
        ("calculate_missing_sizes", ctypes.c_uint32),
        ("test_root_override", ctypes.c_char_p),
    ]


class CTypesAppListResult(ctypes.Structure):
    """Internal ctypes structure for jc_app_list_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("app_count", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("apps", ctypes.POINTER(CTypesInstalledApp)),
    ]


class CTypesUninstallOptions(ctypes.Structure):
    """Internal ctypes structure for jc_uninstall_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("uninstall_command", ctypes.c_char_p),
        ("package_full_name", ctypes.c_char_p),
        ("wait_for_children", ctypes.c_uint32),
        ("timeout_ms", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesUninstallResult(ctypes.Structure):
    """Internal ctypes structure for jc_uninstall_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("launched", ctypes.c_uint32),
        ("exited", ctypes.c_uint32),
        ("exit_code", ctypes.c_int32),
        ("timed_out", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("child_processes_waited", ctypes.c_uint32),
        ("duration_ms", ctypes.c_uint64),
        ("message", ctypes.c_char * 256),
    ]


class CTypesLeftoverItem(ctypes.Structure):
    """Internal ctypes structure for jc_leftover_item_t."""

    _fields_ = [
        ("full_path", ctypes.c_char * 520),
        ("approved_root", ctypes.c_char * 520),
        ("size_bytes", ctypes.c_uint64),
        ("category", ctypes.c_uint32),
        ("is_locked", ctypes.c_uint32),
    ]


class CTypesLeftoverScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_leftover_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("app_name", ctypes.c_char_p),
        ("publisher", ctypes.c_char_p),
        ("install_location", ctypes.c_char_p),
        ("test_roots_override", ctypes.c_char_p),
        ("max_depth", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesLeftoverScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_leftover_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("total_estimated_bytes", ctypes.c_uint64),
        ("item_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesLeftoverItem)),
    ]


class CTypesLeftoverCleanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_leftover_clean_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("item_count", ctypes.c_uint32),
        ("is_dry_run", ctypes.c_uint32),
        ("remove_empty_dirs", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesLeftoverItem)),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesRegistryLeftoverItem(ctypes.Structure):
    """Internal ctypes structure for jc_registry_leftover_item_t."""

    _fields_ = [
        ("hive", ctypes.c_uint32),
        ("is_value", ctypes.c_uint32),
        ("key_path", ctypes.c_char * 512),
        ("value_name", ctypes.c_char * 256),
        ("reason", ctypes.c_char * 128),
    ]


class CTypesRegistryScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_registry_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("app_name", ctypes.c_char_p),
        ("publisher", ctypes.c_char_p),
        ("install_location", ctypes.c_char_p),
        ("registry_key_path", ctypes.c_char_p),
        ("product_code", ctypes.c_char_p),
        ("source_hive", ctypes.c_uint32),
        ("is_force_removal", ctypes.c_uint32),
        ("test_reg_root_override", ctypes.c_char_p),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesRegistryScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_registry_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("item_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesRegistryLeftoverItem)),
    ]


class CTypesRegistryCleanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_registry_clean_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("item_count", ctypes.c_uint32),
        ("is_dry_run", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesRegistryLeftoverItem)),
        ("test_reg_root_override", ctypes.c_char_p),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


@dataclass(frozen=True)
class JcInstalledApp:
    """Installed desktop application metadata."""

    app_id: str
    display_name: str
    publisher: str
    display_version: str
    install_date: str
    install_location: str
    uninstall_string: str
    quiet_uninstall_string: str
    estimated_size_bytes: int
    installer_type: JcAppInstallerType
    hive: JcAppHive
    is_windows_installer: bool
    has_quiet_uninstall: bool
    icon_source: str = ""
    registry_key_path: str = ""
    product_code: str = ""
    package_full_name: str = ""
    can_uninstall: bool = True
    is_store_app: bool = False

    @property
    def size_display(self) -> str:
        if self.estimated_size_bytes <= 0:
            return "Unknown"
        return format_bytes(self.estimated_size_bytes)


@dataclass(frozen=True)
class JcAppIcon:
    """Extracted 32x32 RGBA8888 bitmap for an application icon."""

    width: int
    height: int
    has_icon: bool
    rgba_pixels: bytes


@dataclass(frozen=True)
class JcAppListResult:
    """Enumerated installed applications result."""

    apps: list[JcInstalledApp]


@dataclass(frozen=True)
class JcUninstallResult:
    """Outcome of running a native uninstaller command."""

    launched: bool
    exited: bool
    exit_code: int
    timed_out: bool
    was_cancelled: bool
    child_processes_waited: int
    duration_ms: int
    message: str


@dataclass(frozen=True)
class JcLeftoverItem:
    """Validated file-system leftover candidate associated with an application."""

    full_path: str
    approved_root: str
    size_bytes: int
    category: JcLeftoverCategory
    is_locked: bool

    @property
    def size_display(self) -> str:
        return format_bytes(self.size_bytes)


@dataclass(frozen=True)
class JcLeftoverScanResult:
    """Discovered leftover file candidates."""

    total_estimated_bytes: int
    was_cancelled: bool
    items: list[JcLeftoverItem]

    @property
    def total_estimated_display(self) -> str:
        return format_bytes(self.total_estimated_bytes)


@dataclass(frozen=True)
class JcRegistryLeftoverItem:
    """Validated registry leftover key or value associated with an application."""

    hive: JcRegHive
    is_value: bool
    key_path: str
    value_name: str
    reason: str

    @property
    def hive_prefix(self) -> str:
        return {
            JcRegHive.HKLM_64: "HKLM",
            JcRegHive.HKLM_32: "HKLM (32-bit)",
            JcRegHive.HKCU_64: "HKCU",
            JcRegHive.HKCU_32: "HKCU (32-bit)",
            JcRegHive.HKCR: "HKCR",
        }.get(self.hive, "UNKNOWN")

    @property
    def display_path(self) -> str:
        base = f"{self.hive_prefix}\\{self.key_path}"
        if self.is_value and self.value_name:
            return f"{base} [{self.value_name}]"
        return base


@dataclass(frozen=True)
class JcRegistryScanResult:
    """Discovered per-application registry leftover candidates."""

    was_cancelled: bool
    items: list[JcRegistryLeftoverItem]



