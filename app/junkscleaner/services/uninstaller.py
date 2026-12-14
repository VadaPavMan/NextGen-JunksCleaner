"""Application uninstaller, leftover file, and per-app registry leftover service."""

import ctypes
import logging
import threading

from junkscleaner.native.ffi import NativeCore, get_native_core
from junkscleaner.native.types import (
    JcAppIcon,
    JcAppInstallerType,
    JcAppListResult,
    JcCapabilityFlags,
    JcCleanupReport,
    JcInstalledApp,
    JcLeftoverItem,
    JcLeftoverScanResult,
    JcRegistryLeftoverItem,
    JcRegistryScanResult,
    JcUninstallResult,
)
from junkscleaner.services.activity_store import get_default_activity_store
from junkscleaner.services.cleaner import ConfirmationRequiredError

logger = logging.getLogger(__name__)


class UninstallerService:
    """Orchestrates installed application discovery, native/Store uninstallation,
    and preview-first file and registry leftover cleanup.
    """

    def __init__(self, native_core: NativeCore | None = None) -> None:
        self._native_core = native_core or get_native_core()
        self._lock = threading.Lock()
        self._audit_history: list[JcCleanupReport] = []
        self._icon_cache: dict[str, JcAppIcon] = {}
        self._cancel_token: ctypes.c_int32 | None = None

    def extract_app_icon(self, icon_source: str) -> JcAppIcon:
        """Extract and cache a 32x32 RGBA8888 application icon bitmap."""
        if not icon_source:
            return JcAppIcon(width=32, height=32, has_icon=False, rgba_pixels=b"")
        with self._lock:
            cached = self._icon_cache.get(icon_source)
            if cached is not None:
                return cached
        icon = self._native_core.extract_app_icon(icon_source)
        with self._lock:
            self._icon_cache[icon_source] = icon
        return icon

    def estimate_app_size(self, install_location: str) -> int:
        """Safely estimate total bytes in an application's verified install folder."""
        if not install_location:
            return 0
        return self._native_core.estimate_app_size(install_location)

    def is_supported(self) -> bool:
        """Return True if the host OS supports native application uninstallation."""
        caps = self._native_core.get_capabilities()
        return caps.supports(JcCapabilityFlags.APP_UNINSTALLER)

    def list_apps(
        self,
        include_system_components: bool = False,
        calculate_missing_sizes: bool = False,
        test_root_override: str | None = None,
    ) -> JcAppListResult:
        """Enumerate installed desktop applications."""
        logger.info("Enumerating installed applications...")
        return self._native_core.list_installed_apps(
            include_system_components=include_system_components,
            calculate_missing_sizes=calculate_missing_sizes,
            test_root_override=test_root_override,
        )

    def run_uninstaller(
        self,
        app: JcInstalledApp,
        prefer_quiet: bool = False,
        wait_for_children: bool = True,
        timeout_ms: int = 300000,
    ) -> JcUninstallResult:
        """Launch the selected application's native uninstaller or Store AppX removal."""
        if app.is_store_app and app.package_full_name:
            command = ""
            package_full_name: str | None = app.package_full_name
        else:
            package_full_name = None
            command = (
                app.quiet_uninstall_string
                if prefer_quiet and app.has_quiet_uninstall and app.quiet_uninstall_string
                else app.uninstall_string
            )
            if not command:
                command = app.quiet_uninstall_string
            if not command:
                raise ValueError(
                    f"Application '{app.display_name}' has no uninstall command. "
                    "Use Force Remove to scan and clean its leftovers directly."
                )
            if (
                prefer_quiet
                and not app.has_quiet_uninstall
                and app.installer_type == JcAppInstallerType.MSI
            ):
                tokens = command.lower().split()
                has_quiet_flag = any(
                    tok.startswith(("/q", "-q")) for tok in tokens
                )
                if not has_quiet_flag:
                    command = f"{command} /qn /norestart"

        cancel_token = ctypes.c_int32(0)
        with self._lock:
            self._cancel_token = cancel_token
        try:
            logger.info("Running uninstaller for %s", app.display_name)
            return self._native_core.run_app_uninstaller(
                uninstall_command=command,
                wait_for_children=wait_for_children,
                timeout_ms=timeout_ms,
                cancel_token=cancel_token,
                package_full_name=package_full_name,
            )
        finally:
            with self._lock:
                self._cancel_token = None

    def scan_leftovers(
        self,
        app: JcInstalledApp,
        test_roots_override: str | None = None,
        max_depth: int = 6,
    ) -> JcLeftoverScanResult:
        """Scan allow-listed filesystem locations for leftover files."""
        cancel_token = ctypes.c_int32(0)
        with self._lock:
            self._cancel_token = cancel_token
        try:
            logger.info("Scanning leftovers for %s", app.display_name)
            return self._native_core.scan_app_leftovers(
                app_name=app.display_name,
                publisher=app.publisher,
                install_location=app.install_location,
                test_roots_override=test_roots_override,
                max_depth=max_depth,
                cancel_token=cancel_token,
            )
        finally:
            with self._lock:
                self._cancel_token = None

    def clean_leftovers(
        self,
        items: list[JcLeftoverItem],
        confirmed: bool,
        is_dry_run: bool = False,
        remove_empty_dirs: bool = True,
    ) -> JcCleanupReport:
        """Delete user-confirmed leftover files (requires confirmed=True unless dry run)."""
        if not is_dry_run and not confirmed:
            raise ConfirmationRequiredError(
                "Destructive leftover cleanup requires explicit user confirmation."
            )

        cancel_token = ctypes.c_int32(0)
        with self._lock:
            self._cancel_token = cancel_token
        try:
            report = self._native_core.execute_leftover_cleanup(
                items=items,
                is_dry_run=is_dry_run,
                remove_empty_dirs=remove_empty_dirs,
                cancel_token=cancel_token,
            )
            with self._lock:
                self._audit_history.append(report)
            if not is_dry_run and report.deleted_count > 0:
                get_default_activity_store().append(
                    category="uninstaller",
                    bytes_reclaimed=report.actual_bytes_deleted,
                    operation_count=1,
                    status="Partial" if report.failed_count > 0 else "Success",
                )
            return report
        finally:
            with self._lock:
                self._cancel_token = None

    def scan_registry_leftovers(
        self,
        app: JcInstalledApp,
        is_force_removal: bool = False,
        test_reg_root_override: str | None = None,
    ) -> JcRegistryScanResult:
        """Scan allow-listed registry locations for leftovers of the target application."""
        cancel_token = ctypes.c_int32(0)
        with self._lock:
            self._cancel_token = cancel_token
        try:
            logger.info(
                "Scanning registry leftovers for %s (force=%s)",
                app.display_name,
                is_force_removal,
            )
            return self._native_core.scan_app_registry_leftovers(
                app_name=app.display_name,
                publisher=app.publisher,
                install_location=app.install_location,
                registry_key_path=app.registry_key_path,
                product_code=app.product_code,
                source_hive=app.hive,
                is_force_removal=is_force_removal,
                test_reg_root_override=test_reg_root_override,
                cancel_token=cancel_token,
            )
        finally:
            with self._lock:
                self._cancel_token = None

    def clean_registry_leftovers(
        self,
        items: list[JcRegistryLeftoverItem],
        confirmed: bool,
        is_dry_run: bool = False,
        test_reg_root_override: str | None = None,
    ) -> JcCleanupReport:
        """Delete user-confirmed per-app registry leftovers (dry run skips confirmation)."""
        if not is_dry_run and not confirmed:
            raise ConfirmationRequiredError(
                "Destructive registry leftover cleanup requires explicit user confirmation."
            )

        cancel_token = ctypes.c_int32(0)
        with self._lock:
            self._cancel_token = cancel_token
        try:
            report = self._native_core.execute_registry_cleanup(
                items=items,
                is_dry_run=is_dry_run,
                test_reg_root_override=test_reg_root_override,
                cancel_token=cancel_token,
            )
            with self._lock:
                self._audit_history.append(report)
            if not is_dry_run and report.deleted_count > 0:
                get_default_activity_store().append(
                    category="uninstaller",
                    bytes_reclaimed=0,
                    operation_count=1,
                    status="Partial" if report.failed_count > 0 else "Success",
                )
            return report
        finally:
            with self._lock:
                self._cancel_token = None

    def cancel(self) -> None:
        """Request cooperative cancellation of an active uninstaller/leftover operation."""
        with self._lock:
            if self._cancel_token is not None:
                self._cancel_token.value = 1

    def get_audit_history(self) -> list[JcCleanupReport]:
        """Return executed leftover cleanup audit reports."""
        with self._lock:
            return list(self._audit_history)

    def clear_audit_history(self) -> None:
        """Clear stored leftover cleanup audit records."""
        with self._lock:
            self._audit_history.clear()
