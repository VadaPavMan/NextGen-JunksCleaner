"""Background QThread workers for app enumeration, icon/size enrichment, and leftovers."""

import threading

from PySide6.QtCore import QThread, Signal

from junkscleaner.native.types import (
    JcAppIcon,
    JcCleanupReport,
    JcInstalledApp,
    JcLeftoverItem,
    JcRegistryLeftoverItem,
)
from junkscleaner.services.uninstaller import UninstallerService


class AppEnrichmentWorker(QThread):
    """Background worker extracting unique app icons and estimating missing folder sizes."""

    icons_batch = Signal(dict)  # dict[str, JcAppIcon] keyed by icon_source
    sizes_batch = Signal(dict)  # dict[str, int] keyed by app_id

    def __init__(
        self,
        service: UninstallerService,
        apps: list[JcInstalledApp],
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.apps = list(apps)
        self._stop_event = threading.Event()

    def stop(self) -> None:
        self._stop_event.set()

    def run(self) -> None:
        seen_sources: set[str] = set()
        icon_batch: dict[str, JcAppIcon] = {}
        for app in self.apps:
            if self._stop_event.is_set():
                return
            src = app.icon_source
            if not src or src in seen_sources:
                continue
            seen_sources.add(src)
            if src.lower().endswith((".png", ".jpg", ".jpeg", ".bmp")):
                continue
            try:
                icon = self.service.extract_app_icon(src)
                if icon.has_icon:
                    icon_batch[src] = icon
            except Exception:
                continue
            if len(icon_batch) >= 12:
                self.icons_batch.emit(icon_batch)
                icon_batch = {}
        if icon_batch and not self._stop_event.is_set():
            self.icons_batch.emit(icon_batch)

        size_batch: dict[str, int] = {}
        for app in self.apps:
            if self._stop_event.is_set():
                return
            if app.estimated_size_bytes > 0 or not app.install_location:
                continue
            try:
                est = self.service.estimate_app_size(app.install_location)
                if est > 0:
                    size_batch[app.app_id] = est
            except Exception:
                continue
            if len(size_batch) >= 8:
                self.sizes_batch.emit(size_batch)
                size_batch = {}
        if size_batch and not self._stop_event.is_set():
            self.sizes_batch.emit(size_batch)


class AppListWorker(QThread):
    """Worker thread enumerating installed applications without blocking the UI."""

    finished_list = Signal(object)  # JcAppListResult
    failed = Signal(str)

    def __init__(
        self,
        service: UninstallerService,
        include_system_components: bool = False,
        calculate_missing_sizes: bool = False,
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.include_system_components = include_system_components
        self.calculate_missing_sizes = calculate_missing_sizes

    def run(self) -> None:
        try:
            result = self.service.list_apps(
                include_system_components=self.include_system_components,
                calculate_missing_sizes=self.calculate_missing_sizes,
            )
            self.finished_list.emit(result)
        except Exception as exc:
            self.failed.emit(str(exc))


class RunUninstallWorker(QThread):
    """Worker thread running a native uninstaller and tracking child processes."""

    finished_uninstall = Signal(object)  # JcUninstallResult
    failed = Signal(str)

    def __init__(
        self,
        service: UninstallerService,
        app: JcInstalledApp,
        prefer_quiet: bool = False,
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.app = app
        self.prefer_quiet = prefer_quiet

    def cancel(self) -> None:
        self.service.cancel()

    def run(self) -> None:
        try:
            res = self.service.run_uninstaller(
                self.app,
                prefer_quiet=self.prefer_quiet,
                wait_for_children=True,
            )
            self.finished_uninstall.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class LeftoverScanWorker(QThread):
    """Worker thread scanning allow-listed files and registry keys for app leftovers."""

    finished_scan = Signal(object)  # JcLeftoverScanResult
    finished_all = Signal(object, object)  # (JcLeftoverScanResult, JcRegistryScanResult)
    failed = Signal(str)

    def __init__(
        self,
        service: UninstallerService,
        app: JcInstalledApp,
        is_force_removal: bool = False,
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.app = app
        self.is_force_removal = is_force_removal

    def cancel(self) -> None:
        self.service.cancel()

    def run(self) -> None:
        try:
            file_res = self.service.scan_leftovers(self.app)
            reg_res = self.service.scan_registry_leftovers(
                self.app,
                is_force_removal=self.is_force_removal,
            )
            self.finished_scan.emit(file_res)
            self.finished_all.emit(file_res, reg_res)
        except Exception as exc:
            self.failed.emit(str(exc))


class LeftoverCleanWorker(QThread):
    """Worker thread safely removing user-confirmed leftover files and registry entries."""

    finished_clean = Signal(object)  # JcCleanupReport (files)
    finished_combined = Signal(object, object)  # (file_report, reg_report)
    failed = Signal(str)

    def __init__(
        self,
        service: UninstallerService,
        items: list[JcLeftoverItem],
        confirmed: bool,
        is_dry_run: bool = False,
        reg_items: list[JcRegistryLeftoverItem] | None = None,
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.items = items
        self.reg_items = list(reg_items) if reg_items else []
        self.confirmed = confirmed
        self.is_dry_run = is_dry_run

    def cancel(self) -> None:
        self.service.cancel()

    def run(self) -> None:
        try:
            file_report: JcCleanupReport | None = None
            reg_report: JcCleanupReport | None = None

            if self.items or not self.reg_items:
                file_report = self.service.clean_leftovers(
                    items=self.items,
                    confirmed=self.confirmed,
                    is_dry_run=self.is_dry_run,
                    remove_empty_dirs=True,
                )

            if self.reg_items:
                reg_report = self.service.clean_registry_leftovers(
                    items=self.reg_items,
                    confirmed=self.confirmed,
                    is_dry_run=self.is_dry_run,
                )

            primary_report = file_report or reg_report or JcCleanupReport(
                duration_ms=0,
                selected_count=0,
                deleted_count=0,
                skipped_count=0,
                failed_count=0,
                actual_bytes_deleted=0,
                was_cancelled=False,
            )
            self.finished_clean.emit(primary_report)
            self.finished_combined.emit(file_report, reg_report)
        except Exception as exc:
            self.failed.emit(str(exc))
