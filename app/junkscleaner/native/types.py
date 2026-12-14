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
    DEEP_CLEANUP = 1 << 9
    LARGE_FILE_SCAN = 1 << 10
    DUPLICATE_SCAN = 1 << 11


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
    """Format bytes into human-readable size string (B, KB, MB, GB, TB)."""
    if num_bytes < 1024:
        return f"{num_bytes} B"
    units = ["B", "KB", "MB", "GB", "TB", "PB"]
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


class JcDeviceTelemetryValidityFlags(IntFlag):
    """Validity flags matching jc_device_telemetry_validity_t."""

    NONE = 0
    GPU = 1 << 0
    CPU_TEMP = 1 << 1
    NET_IO = 1 << 2
    DISK_IO = 1 << 3


class CTypesHardwareInfo(ctypes.Structure):
    """Internal ctypes structure for jc_hardware_info_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("cpu_physical_cores", ctypes.c_uint32),
        ("cpu_logical_threads", ctypes.c_uint32),
        ("total_memory_bytes", ctypes.c_uint64),
        ("device_name", ctypes.c_char * 128),
        ("cpu_name", ctypes.c_char * 128),
        ("gpu_name", ctypes.c_char * 128),
        ("os_display", ctypes.c_char * 128),
    ]


class CTypesDeviceTelemetry(ctypes.Structure):
    """Internal ctypes structure for jc_device_telemetry_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("validity_flags", ctypes.c_uint64),
        ("gpu_usage_percent", ctypes.c_double),
        ("cpu_temp_celsius", ctypes.c_double),
        ("net_upload_bps", ctypes.c_uint64),
        ("net_download_bps", ctypes.c_uint64),
        ("disk_read_bps", ctypes.c_uint64),
        ("disk_write_bps", ctypes.c_uint64),
        ("net_adapter_label", ctypes.c_char * 64),
    ]


@dataclass(frozen=True)
class JcHardwareInfo:
    """Static host hardware inventory."""

    cpu_physical_cores: int
    cpu_logical_threads: int
    total_memory_bytes: int
    device_name: str
    cpu_name: str
    gpu_name: str
    os_display: str

    @property
    def cpu_summary(self) -> str:
        parts = [self.cpu_name] if self.cpu_name else []
        if self.cpu_physical_cores > 0 and self.cpu_logical_threads > 0:
            parts.append(
                f"{self.cpu_physical_cores} cores \u00b7 {self.cpu_logical_threads} threads"
            )
        elif self.cpu_logical_threads > 0:
            parts.append(f"{self.cpu_logical_threads} threads")
        return " \u00b7 ".join(parts) if parts else "N/A"


@dataclass(frozen=True)
class JcDeviceTelemetry:
    """Extended real-time telemetry (GPU %, thermal, disk & network speeds)."""

    validity_flags: JcDeviceTelemetryValidityFlags
    gpu_usage_percent: float
    cpu_temp_celsius: float
    net_upload_bps: int
    net_download_bps: int
    disk_read_bps: int
    disk_write_bps: int
    net_adapter_label: str

    def is_valid(self, flag: JcDeviceTelemetryValidityFlags) -> bool:
        return bool(self.validity_flags & flag)


def format_rate(bps: int) -> str:
    """Format byte/s rate using concise B/s, KB/s, MB/s, GB/s units."""
    val = float(max(0, bps))
    for unit in ("B/s", "KB/s", "MB/s", "GB/s"):
        if val < 1024.0 or unit == "GB/s":
            if unit == "B/s":
                return f"{int(val)} B/s"
            return f"{val:.1f} {unit}"
        val /= 1024.0
    return f"{bps} B/s"


# --- Disk Space, Deep Cleanup, Large File & Duplicate Cleanup Types ---


class JcDeleteMode(IntEnum):
    """Deletion mode matching jc_delete_mode_t."""

    TRASH = 0
    PERMANENT = 1


JC_DISK_PROGRESS_CALLBACK = ctypes.CFUNCTYPE(
    None,
    ctypes.c_uint64,
    ctypes.c_uint64,
    ctypes.c_char_p,
    ctypes.c_void_p,
)


class CTypesVolumeInfo(ctypes.Structure):
    """Internal ctypes structure for jc_volume_info_t."""

    _fields_ = [
        ("mount_point", ctypes.c_char * 128),
        ("volume_label", ctypes.c_char * 128),
        ("filesystem_type", ctypes.c_char * 32),
        ("total_bytes", ctypes.c_uint64),
        ("free_bytes", ctypes.c_uint64),
        ("available_bytes", ctypes.c_uint64),
        ("used_bytes", ctypes.c_uint64),
        ("is_system_drive", ctypes.c_uint32),
        ("is_removable", ctypes.c_uint32),
    ]


class CTypesVolumeListResult(ctypes.Structure):
    """Internal ctypes structure for jc_volume_list_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("count", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("volumes", ctypes.POINTER(CTypesVolumeInfo)),
    ]


class CTypesDeepTargetInfo(ctypes.Structure):
    """Internal ctypes structure for jc_deep_target_info_t."""

    _fields_ = [
        ("target_id", ctypes.c_char * 32),
        ("category", ctypes.c_char * 32),
        ("display_name", ctypes.c_char * 96),
        ("description", ctypes.c_char * 256),
        ("resolved_roots", ctypes.c_char * 520),
        ("risk_level", ctypes.c_uint32),
        ("is_available", ctypes.c_uint32),
        ("requires_admin", ctypes.c_uint32),
        ("default_enabled", ctypes.c_uint32),
        ("is_browser_target", ctypes.c_uint32),
        ("browser_is_running", ctypes.c_uint32),
    ]


class CTypesDeepTargetListResult(ctypes.Structure):
    """Internal ctypes structure for jc_deep_target_list_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("count", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("targets", ctypes.POINTER(CTypesDeepTargetInfo)),
    ]


class CTypesDeepScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_deep_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("target_ids_csv", ctypes.c_char_p),
        ("test_root_override", ctypes.c_char_p),
        ("min_age_seconds", ctypes.c_uint64),
        ("max_depth", ctypes.c_uint32),
        ("max_items", ctypes.c_uint32),
        ("include_browser_caches", ctypes.c_uint32),
        ("include_recycle_bin", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("progress_cb", ctypes.c_void_p),
        ("user_data", ctypes.c_void_p),
    ]


class CTypesDeepCleanupItem(ctypes.Structure):
    """Internal ctypes structure for jc_deep_cleanup_item_t."""

    _fields_ = [
        ("target_id", ctypes.c_char * 32),
        ("category", ctypes.c_char * 32),
        ("display_name", ctypes.c_char * 260),
        ("full_path", ctypes.c_char * 520),
        ("approved_root", ctypes.c_char * 520),
        ("risk_level", ctypes.c_uint32),
        ("size_bytes", ctypes.c_uint64),
        ("last_modified_ms", ctypes.c_uint64),
        ("is_locked", ctypes.c_uint32),
        ("requires_admin", ctypes.c_uint32),
        ("is_virtual_recycle_bin", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class CTypesDeepScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_deep_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("total_estimated_bytes", ctypes.c_uint64),
        ("duration_ms", ctypes.c_uint64),
        ("item_count", ctypes.c_uint32),
        ("skipped_locked_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesDeepCleanupItem)),
    ]


class CTypesDeepCleanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_deep_clean_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("test_root_override", ctypes.c_char_p),
        ("test_trash_dir_override", ctypes.c_char_p),
        ("item_count", ctypes.c_uint32),
        ("is_dry_run", ctypes.c_uint32),
        ("delete_mode", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesDeepCleanupItem)),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesLargeFileScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_large_file_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("roots_csv", ctypes.c_char_p),
        ("extension_filter_csv", ctypes.c_char_p),
        ("min_size_bytes", ctypes.c_uint64),
        ("max_results", ctypes.c_uint32),
        ("exclude_os_protected", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("progress_cb", ctypes.c_void_p),
        ("user_data", ctypes.c_void_p),
    ]


class CTypesLargeFileItem(ctypes.Structure):
    """Internal ctypes structure for jc_large_file_item_t."""

    _fields_ = [
        ("full_path", ctypes.c_char * 520),
        ("file_name", ctypes.c_char * 260),
        ("parent_dir", ctypes.c_char * 520),
        ("extension", ctypes.c_char * 32),
        ("category", ctypes.c_char * 32),
        ("is_locked", ctypes.c_uint32),
        ("size_bytes", ctypes.c_uint64),
        ("last_modified_ms", ctypes.c_uint64),
        ("last_accessed_ms", ctypes.c_uint64),
        ("is_read_only", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
    ]


class CTypesLargeFileScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_large_file_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("total_files_scanned", ctypes.c_uint64),
        ("total_matched_count", ctypes.c_uint64),
        ("total_matched_bytes", ctypes.c_uint64),
        ("duration_ms", ctypes.c_uint64),
        ("item_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesLargeFileItem)),
    ]


class CTypesDuplicateScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_duplicate_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("roots_csv", ctypes.c_char_p),
        ("extension_filter_csv", ctypes.c_char_p),
        ("min_size_bytes", ctypes.c_uint64),
        ("max_size_bytes", ctypes.c_uint64),
        ("max_groups", ctypes.c_uint32),
        ("exclude_os_protected", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("progress_cb", ctypes.c_void_p),
        ("user_data", ctypes.c_void_p),
    ]


class CTypesDuplicateItem(ctypes.Structure):
    """Internal ctypes structure for jc_duplicate_item_t."""

    _fields_ = [
        ("full_path", ctypes.c_char * 520),
        ("file_name", ctypes.c_char * 260),
        ("parent_dir", ctypes.c_char * 520),
        ("sha256_hex", ctypes.c_char * 65),
        ("category", ctypes.c_char * 32),
        ("pad", ctypes.c_uint8 * 3),
        ("size_bytes", ctypes.c_uint64),
        ("last_modified_ms", ctypes.c_uint64),
        ("group_id", ctypes.c_uint32),
        ("group_copy_count", ctypes.c_uint32),
        ("suggested_keep", ctypes.c_uint32),
        ("is_locked", ctypes.c_uint32),
    ]


class CTypesDuplicateScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_duplicate_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("total_files_scanned", ctypes.c_uint64),
        ("total_duplicate_groups", ctypes.c_uint64),
        ("total_duplicate_files", ctypes.c_uint64),
        ("total_reclaimable_bytes", ctypes.c_uint64),
        ("duration_ms", ctypes.c_uint64),
        ("item_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesDuplicateItem)),
    ]


class CTypesPathCleanItem(ctypes.Structure):
    """Internal ctypes structure for jc_path_clean_item_t."""

    _fields_ = [
        ("full_path", ctypes.c_char * 520),
        ("expected_size_bytes", ctypes.c_uint64),
        ("expected_mtime_ms", ctypes.c_uint64),
    ]


class CTypesPathCleanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_path_clean_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("allowed_roots_csv", ctypes.c_char_p),
        ("test_trash_dir_override", ctypes.c_char_p),
        ("item_count", ctypes.c_uint32),
        ("delete_mode", ctypes.c_uint32),
        ("is_dry_run", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("items", ctypes.POINTER(CTypesPathCleanItem)),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
    ]


class CTypesSpaceAnalysisOptions(ctypes.Structure):
    """Internal ctypes structure for jc_space_analysis_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("root_path", ctypes.c_char_p),
        ("max_depth", ctypes.c_uint32),
        ("max_nodes", ctypes.c_uint32),
        ("skip_os_protected_subtrees", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("progress_cb", ctypes.c_void_p),
        ("user_data", ctypes.c_void_p),
    ]


class CTypesSpaceNode(ctypes.Structure):
    """Internal ctypes structure for jc_space_node_t."""

    _fields_ = [
        ("name", ctypes.c_char * 260),
        ("full_path", ctypes.c_char * 520),
        ("parent_path", ctypes.c_char * 520),
        ("depth", ctypes.c_uint32),
        ("is_directory", ctypes.c_uint32),
        ("is_protected", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("pad", ctypes.c_uint32),
        ("size_bytes", ctypes.c_uint64),
        ("file_count", ctypes.c_uint64),
        ("dir_count", ctypes.c_uint64),
        ("percent_of_root", ctypes.c_double),
    ]


class CTypesSpaceCategory(ctypes.Structure):
    """Internal ctypes structure for jc_space_category_t."""

    _fields_ = [
        ("category", ctypes.c_char * 32),
        ("size_bytes", ctypes.c_uint64),
        ("file_count", ctypes.c_uint64),
        ("percent_of_scanned", ctypes.c_double),
    ]


class CTypesSpaceAnalysisResult(ctypes.Structure):
    """Internal ctypes structure for jc_space_analysis_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("root_path", ctypes.c_char * 520),
        ("volume_total_bytes", ctypes.c_uint64),
        ("volume_used_bytes", ctypes.c_uint64),
        ("volume_available_bytes", ctypes.c_uint64),
        ("total_scanned_bytes", ctypes.c_uint64),
        ("total_files_scanned", ctypes.c_uint64),
        ("total_dirs_scanned", ctypes.c_uint64),
        ("skipped_count", ctypes.c_uint64),
        ("duration_ms", ctypes.c_uint64),
        ("node_count", ctypes.c_uint32),
        ("category_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("reserved", ctypes.c_uint32),
        ("nodes", ctypes.POINTER(CTypesSpaceNode)),
        ("categories", ctypes.POINTER(CTypesSpaceCategory)),
    ]


@dataclass(frozen=True)
class JcVolumeInfo:
    """Mounted fixed/local volume summary."""

    mount_point: str
    volume_label: str
    filesystem_type: str
    total_bytes: int
    free_bytes: int
    available_bytes: int
    used_bytes: int
    is_system_drive: bool
    is_removable: bool


@dataclass(frozen=True)
class JcDeepTargetInfo:
    """Deep Cleanup target catalog entry."""

    target_id: str
    category: str
    display_name: str
    description: str
    resolved_roots: list[str]
    risk_level: JcRiskLevel
    is_available: bool
    requires_admin: bool
    default_enabled: bool
    is_browser_target: bool
    browser_is_running: bool


@dataclass(frozen=True)
class JcDeepCleanupItem:
    """Candidate file or virtual bin item for Deep Cleanup."""

    target_id: str
    category: str
    display_name: str
    full_path: str
    approved_root: str
    risk_level: JcRiskLevel
    size_bytes: int
    last_modified_ms: int
    is_locked: bool
    requires_admin: bool
    is_virtual_recycle_bin: bool = False


@dataclass(frozen=True)
class JcDeepScanResult:
    """Result from Deep Cleanup scan."""

    total_estimated_bytes: int
    duration_ms: int
    skipped_locked_count: int
    was_cancelled: bool
    items: list[JcDeepCleanupItem]


@dataclass(frozen=True)
class JcLargeFileItem:
    """Single discovered large file candidate."""

    full_path: str
    file_name: str
    parent_dir: str
    extension: str
    category: str
    is_locked: bool
    size_bytes: int
    last_modified_ms: int
    last_accessed_ms: int
    is_read_only: bool


@dataclass(frozen=True)
class JcLargeFileScanResult:
    """Result from Large File Cleanup scan."""

    total_files_scanned: int
    total_matched_count: int
    total_matched_bytes: int
    duration_ms: int
    was_cancelled: bool
    items: list[JcLargeFileItem]


@dataclass(frozen=True)
class JcDuplicateItem:
    """Single file belonging to a SHA-256 verified duplicate group."""

    full_path: str
    file_name: str
    parent_dir: str
    sha256_hex: str
    category: str
    size_bytes: int
    last_modified_ms: int
    group_id: int
    group_copy_count: int
    suggested_keep: bool
    is_locked: bool


@dataclass(frozen=True)
class JcDuplicateScanResult:
    """Result from multi-stage Duplicate File Cleanup scan."""

    total_files_scanned: int
    total_duplicate_groups: int
    total_duplicate_files: int
    total_reclaimable_bytes: int
    duration_ms: int
    was_cancelled: bool
    items: list[JcDuplicateItem]


@dataclass(frozen=True)
class JcPathCleanItem:
    """Explicit file path selection with TOCTOU verification metadata."""

    full_path: str
    expected_size_bytes: int = 0
    expected_mtime_ms: int = 0


@dataclass(frozen=True)
class JcSpaceNode:
    """Directory or direct file entry in Disk Space Analysis."""

    name: str
    full_path: str
    parent_path: str
    depth: int
    is_directory: bool
    is_protected: bool
    size_bytes: int
    file_count: int
    dir_count: int
    percent_of_root: float


@dataclass(frozen=True)
class JcSpaceCategory:
    """File-type storage category breakdown in Disk Space Analysis."""

    category: str
    size_bytes: int
    file_count: int
    percent_of_scanned: float


@dataclass(frozen=True)
class JcSpaceAnalysisResult:
    """Complete Disk Space Analysis result for a drive or directory root."""

    root_path: str
    volume_total_bytes: int
    volume_used_bytes: int
    volume_available_bytes: int
    total_scanned_bytes: int
    total_files_scanned: int
    total_dirs_scanned: int
    skipped_count: int
    duration_ms: int
    was_cancelled: bool
    nodes: list[JcSpaceNode]
    categories: list[JcSpaceCategory]


# --- Network Monitor, Speed Test, Ping/Trace, LAN & Security Types ---


class JcNetAdapterKind(IntEnum):
    """Network adapter classification matching jc_network_adapter_t."""

    OTHER = 0
    WIFI = 1
    ETHERNET = 2
    LOOPBACK = 3
    VIRTUAL = 4


class JcPortState(IntEnum):
    """TCP port probe state."""

    CLOSED = 0
    OPEN = 1
    FILTERED = 2


class JcNetRiskLevel(IntEnum):
    """Diagnostic security risk tag for network ports/links."""

    INFO = 0
    LOW = 1
    MEDIUM = 2
    HIGH = 3


class CTypesNetworkAdapter(ctypes.Structure):
    """Internal ctypes structure for jc_network_adapter_t."""

    _fields_ = [
        ("adapter_kind", ctypes.c_uint32),
        ("is_up", ctypes.c_uint32),
        ("is_default", ctypes.c_uint32),
        ("has_wifi", ctypes.c_uint32),
        ("dhcp_enabled", ctypes.c_uint32),
        ("ipv4_prefix_len", ctypes.c_uint32),
        ("mtu", ctypes.c_uint32),
        ("wifi_signal_percent", ctypes.c_uint32),
        ("wifi_rssi_dbm", ctypes.c_int32),
        ("wifi_channel", ctypes.c_uint32),
        ("wifi_freq_mhz", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("tx_link_mbps", ctypes.c_uint64),
        ("rx_link_mbps", ctypes.c_uint64),
        ("name", ctypes.c_char * 128),
        ("description", ctypes.c_char * 256),
        ("mac_address", ctypes.c_char * 64),
        ("mac_vendor", ctypes.c_char * 128),
        ("ipv4_address", ctypes.c_char * 64),
        ("subnet_mask", ctypes.c_char * 64),
        ("ipv6_address", ctypes.c_char * 64),
        ("gateway_ipv4", ctypes.c_char * 64),
        ("dhcp_server", ctypes.c_char * 64),
        ("dns_servers", ctypes.c_char * 256),
        ("wifi_ssid", ctypes.c_char * 128),
        ("wifi_bssid", ctypes.c_char * 64),
        ("wifi_phy_type", ctypes.c_char * 64),
        ("wifi_band", ctypes.c_char * 64),
        ("wifi_auth", ctypes.c_char * 64),
        ("wifi_cipher", ctypes.c_char * 64),
        ("security_note", ctypes.c_char * 128),
    ]


class CTypesNetworkOverview(ctypes.Structure):
    """Internal ctypes structure for jc_network_overview_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("adapter_count", ctypes.c_uint32),
        ("has_default_route", ctypes.c_uint32),
        ("primary_index", ctypes.c_int32),
        ("reserved0", ctypes.c_uint32),
        ("timestamp_ms", ctypes.c_uint64),
        ("adapters", ctypes.POINTER(CTypesNetworkAdapter)),
        ("primary_gateway", ctypes.c_char * 64),
        ("primary_dns", ctypes.c_char * 256),
        ("hostname", ctypes.c_char * 128),
    ]


class CTypesPingOptions(ctypes.Structure):
    """Internal ctypes structure for jc_ping_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("count", ctypes.c_uint32),
        ("timeout_ms", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("host", ctypes.c_char * 256),
    ]


class CTypesPingResult(ctypes.Structure):
    """Internal ctypes structure for jc_ping_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("probes_sent", ctypes.c_uint32),
        ("probes_received", ctypes.c_uint32),
        ("packet_loss_percent", ctypes.c_double),
        ("dns_resolve_ms", ctypes.c_double),
        ("min_rtt_ms", ctypes.c_double),
        ("avg_rtt_ms", ctypes.c_double),
        ("max_rtt_ms", ctypes.c_double),
        ("jitter_ms", ctypes.c_double),
        ("last_ttl", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("host", ctypes.c_char * 256),
        ("resolved_ip", ctypes.c_char * 64),
        ("error_message", ctypes.c_char * 256),
    ]


class CTypesTracerouteOptions(ctypes.Structure):
    """Internal ctypes structure for jc_traceroute_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("max_hops", ctypes.c_uint32),
        ("timeout_ms", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("progress_cb", ctypes.c_void_p),
        ("user_data", ctypes.c_void_p),
        ("host", ctypes.c_char * 256),
    ]


class CTypesTracerouteHop(ctypes.Structure):
    """Internal ctypes structure for jc_traceroute_hop_t."""

    _fields_ = [
        ("hop_number", ctypes.c_uint32),
        ("timed_out", ctypes.c_uint32),
        ("rtt_ms", ctypes.c_double),
        ("ip_address", ctypes.c_char * 64),
        ("hostname", ctypes.c_char * 128),
    ]


class CTypesTracerouteResult(ctypes.Structure):
    """Internal ctypes structure for jc_traceroute_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("hop_count", ctypes.c_uint32),
        ("reached_target", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("hops", ctypes.POINTER(CTypesTracerouteHop)),
        ("resolved_ip", ctypes.c_char * 64),
        ("error_message", ctypes.c_char * 256),
    ]


class CTypesLanScanOptions(ctypes.Structure):
    """Internal ctypes structure for jc_lan_scan_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("timeout_ms", ctypes.c_uint32),
        ("include_ping_rtt", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("progress_cb", ctypes.c_void_p),
        ("user_data", ctypes.c_void_p),
        ("subnet_cidr", ctypes.c_char * 64),
    ]


class CTypesLanDevice(ctypes.Structure):
    """Internal ctypes structure for jc_lan_device_t."""

    _fields_ = [
        ("is_gateway", ctypes.c_uint32),
        ("is_local_host", ctypes.c_uint32),
        ("is_reachable", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("rtt_ms", ctypes.c_double),
        ("ip_address", ctypes.c_char * 64),
        ("mac_address", ctypes.c_char * 64),
        ("vendor", ctypes.c_char * 128),
        ("hostname", ctypes.c_char * 128),
        ("device_role", ctypes.c_char * 64),
    ]


class CTypesLanScanResult(ctypes.Structure):
    """Internal ctypes structure for jc_lan_scan_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("device_count", ctypes.c_uint32),
        ("hosts_probed", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("duration_ms", ctypes.c_uint64),
        ("devices", ctypes.POINTER(CTypesLanDevice)),
        ("subnet_cidr", ctypes.c_char * 64),
        ("gateway_ip", ctypes.c_char * 64),
        ("local_ip", ctypes.c_char * 64),
    ]


class CTypesPortProbeOptions(ctypes.Structure):
    """Internal ctypes structure for jc_port_probe_options_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("timeout_ms", ctypes.c_uint32),
        ("custom_port_count", ctypes.c_uint32),
        ("cancel_token", ctypes.POINTER(ctypes.c_int32)),
        ("custom_ports", ctypes.POINTER(ctypes.c_uint16)),
        ("target_ip", ctypes.c_char * 64),
    ]


class CTypesPortProbeEntry(ctypes.Structure):
    """Internal ctypes structure for jc_port_probe_entry_t."""

    _fields_ = [
        ("port", ctypes.c_uint32),
        ("state", ctypes.c_uint32),
        ("risk_level", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("service_name", ctypes.c_char * 64),
        ("banner", ctypes.c_char * 256),
        ("risk_note", ctypes.c_char * 128),
    ]


class CTypesPortProbeResult(ctypes.Structure):
    """Internal ctypes structure for jc_port_probe_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("entry_count", ctypes.c_uint32),
        ("open_count", ctypes.c_uint32),
        ("was_cancelled", ctypes.c_uint32),
        ("reserved0", ctypes.c_uint32),
        ("duration_ms", ctypes.c_uint64),
        ("entries", ctypes.POINTER(CTypesPortProbeEntry)),
        ("target_ip", ctypes.c_char * 64),
    ]


class CTypesNetConnection(ctypes.Structure):
    """Internal ctypes structure for jc_net_connection_t."""

    _fields_ = [
        ("pid", ctypes.c_uint32),
        ("local_port", ctypes.c_uint32),
        ("remote_port", ctypes.c_uint32),
        ("is_listening", ctypes.c_uint32),
        ("protocol", ctypes.c_char * 16),
        ("local_addr", ctypes.c_char * 64),
        ("remote_addr", ctypes.c_char * 64),
        ("state", ctypes.c_char * 32),
        ("process_name", ctypes.c_char * 128),
    ]


class CTypesNetConnectionsResult(ctypes.Structure):
    """Internal ctypes structure for jc_net_connections_result_t."""

    _fields_ = [
        ("struct_size", ctypes.c_uint32),
        ("abi_version", ctypes.c_uint32),
        ("connection_count", ctypes.c_uint32),
        ("tcp_established_count", ctypes.c_uint32),
        ("tcp_listening_count", ctypes.c_uint32),
        ("udp_endpoint_count", ctypes.c_uint32),
        ("connections", ctypes.POINTER(CTypesNetConnection)),
    ]


@dataclass(frozen=True)
class JcNetworkAdapter:
    """Network interface and optional Wi-Fi radio telemetry."""

    adapter_kind: JcNetAdapterKind
    is_up: bool
    is_default: bool
    has_wifi: bool
    dhcp_enabled: bool
    ipv4_prefix_len: int
    mtu: int
    wifi_signal_percent: int
    wifi_rssi_dbm: int
    wifi_channel: int
    wifi_freq_mhz: int
    tx_link_mbps: int
    rx_link_mbps: int
    name: str
    description: str
    mac_address: str
    mac_vendor: str
    ipv4_address: str
    subnet_mask: str
    ipv6_address: str
    gateway_ipv4: str
    dhcp_server: str
    dns_servers: str
    wifi_ssid: str
    wifi_bssid: str
    wifi_phy_type: str
    wifi_band: str
    wifi_auth: str
    wifi_cipher: str
    security_note: str


@dataclass(frozen=True)
class JcNetworkOverview:
    """Host network interface inventory and primary connection summary."""

    has_default_route: bool
    primary_index: int
    timestamp_ms: int
    primary_gateway: str
    primary_dns: str
    hostname: str
    adapters: list[JcNetworkAdapter]

    @property
    def primary_adapter(self) -> JcNetworkAdapter | None:
        if 0 <= self.primary_index < len(self.adapters):
            return self.adapters[self.primary_index]
        return None


@dataclass(frozen=True)
class JcPingResult:
    """Result from native ICMP ping diagnostic series."""

    host: str
    resolved_ip: str
    dns_resolve_ms: float
    probes_sent: int
    probes_received: int
    packet_loss_percent: float
    min_rtt_ms: float
    avg_rtt_ms: float
    max_rtt_ms: float
    jitter_ms: float
    last_ttl: int
    was_cancelled: bool
    error_message: str


@dataclass(frozen=True)
class JcTracerouteHop:
    """Single hop discovered during traceroute."""

    hop_number: int
    timed_out: bool
    rtt_ms: float
    ip_address: str
    hostname: str


@dataclass(frozen=True)
class JcTracerouteResult:
    """Result from hop-by-hop traceroute."""

    resolved_ip: str
    reached_target: bool
    was_cancelled: bool
    error_message: str
    hops: list[JcTracerouteHop]


@dataclass(frozen=True)
class JcLanDevice:
    """Discovered local Wi-Fi / LAN device."""

    is_gateway: bool
    is_local_host: bool
    is_reachable: bool
    rtt_ms: float
    ip_address: str
    mac_address: str
    vendor: str
    hostname: str
    device_role: str


@dataclass(frozen=True)
class JcLanScanResult:
    """Result from scanning the local `/24` IPv4 subnet."""

    subnet_cidr: str
    gateway_ip: str
    local_ip: str
    hosts_probed: int
    duration_ms: int
    was_cancelled: bool
    devices: list[JcLanDevice]


@dataclass(frozen=True)
class JcPortProbeEntry:
    """Single open/probed TCP port entry on a local device."""

    port: int
    state: JcPortState
    risk_level: JcNetRiskLevel
    service_name: str
    banner: str
    risk_note: str


@dataclass(frozen=True)
class JcPortProbeResult:
    """Result from local-subnet port & service inspection."""

    target_ip: str
    open_count: int
    duration_ms: int
    was_cancelled: bool
    entries: list[JcPortProbeEntry]


@dataclass(frozen=True)
class JcNetConnection:
    """Active TCP/UDP socket bound or connected on the local PC."""

    pid: int
    local_port: int
    remote_port: int
    is_listening: bool
    protocol: str
    local_addr: str
    remote_addr: str
    state: str
    process_name: str


@dataclass(frozen=True)
class JcNetConnectionsResult:
    """Active socket snapshot summary."""

    tcp_established_count: int
    tcp_listening_count: int
    udp_endpoint_count: int
    connections: list[JcNetConnection]





