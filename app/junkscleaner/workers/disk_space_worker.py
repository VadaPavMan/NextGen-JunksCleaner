"""Background QThread workers for non-blocking Disk Space operations."""

from __future__ import annotations

from PySide6.QtCore import QThread, Signal

from junkscleaner.native.types import (
    JcDeepCleanupItem,
    JcDeleteMode,
    JcDuplicateItem,
    JcLargeFileItem,
)
from junkscleaner.services.disk_space import (
    DiskSpaceService,
    DuplicateGroup,
    DuplicateSelectionModel,
)


class _BaseDiskWorker(QThread):
    """Shared worker base exposing cooperative cancellation and progress signals."""

    progress = Signal(object, object, str)  # files, bytes (64-bit safe), path
    started_op = Signal()
    failed = Signal(str)

    def __init__(self, service: DiskSpaceService, parent=None) -> None:
        super().__init__(parent)
        self.service = service

    def cancel(self) -> None:
        self.service.cancel()

    def _emit_progress(self, files: int, total_bytes: int, path: str) -> None:
        self.progress.emit(files, total_bytes, path)


class DiskSpaceAnalysisWorker(_BaseDiskWorker):
    """Runs directory tree & category space breakdown on a worker thread."""

    finished_analysis = Signal(object)  # JcSpaceAnalysisResult

    def __init__(
        self,
        service: DiskSpaceService,
        root_path: str | None = None,
        max_depth: int = 3,
        max_nodes: int = 300,
        skip_os_protected_subtrees: bool = True,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.root_path = root_path
        self.max_depth = max_depth
        self.max_nodes = max_nodes
        self.skip_os_protected_subtrees = skip_os_protected_subtrees

    def run(self) -> None:
        self.started_op.emit()
        try:
            res = self.service.analyze_disk_space(
                root_path=self.root_path,
                max_depth=self.max_depth,
                max_nodes=self.max_nodes,
                skip_os_protected_subtrees=self.skip_os_protected_subtrees,
                progress_callback=self._emit_progress,
            )
            self.finished_analysis.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class DeepScanWorker(_BaseDiskWorker):
    """Runs Deep Cleanup multi-target scan on a worker thread."""

    finished_scan = Signal(object)  # JcDeepScanResult

    def __init__(
        self,
        service: DiskSpaceService,
        target_ids: list[str] | None = None,
        include_browser_caches: bool = True,
        include_recycle_bin: bool = False,
        min_age_seconds: int = 0,
        max_depth: int = 6,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.target_ids = target_ids
        self.include_browser_caches = include_browser_caches
        self.include_recycle_bin = include_recycle_bin
        self.min_age_seconds = min_age_seconds
        self.max_depth = max_depth

    def run(self) -> None:
        self.started_op.emit()
        try:
            res = self.service.scan_deep_cleanup(
                target_ids=self.target_ids,
                min_age_seconds=self.min_age_seconds,
                max_depth=self.max_depth,
                include_browser_caches=self.include_browser_caches,
                include_recycle_bin=self.include_recycle_bin,
                progress_callback=self._emit_progress,
            )
            self.finished_scan.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class DeepCleanWorker(_BaseDiskWorker):
    """Runs confirmed Deep Cleanup execution on a worker thread."""

    finished_clean = Signal(object)  # JcCleanupReport

    def __init__(
        self,
        service: DiskSpaceService,
        items: list[JcDeepCleanupItem],
        confirmed: bool,
        delete_mode: JcDeleteMode = JcDeleteMode.PERMANENT,
        is_dry_run: bool = False,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.items = items
        self.confirmed = confirmed
        self.delete_mode = delete_mode
        self.is_dry_run = is_dry_run

    def run(self) -> None:
        self.started_op.emit()
        try:
            report = self.service.execute_deep_cleanup(
                items=self.items,
                confirmed=self.confirmed,
                delete_mode=self.delete_mode,
                is_dry_run=self.is_dry_run,
            )
            self.finished_clean.emit(report)
        except Exception as exc:
            self.failed.emit(str(exc))


class LargeFileScanWorker(_BaseDiskWorker):
    """Scans fixed drives or selected roots for large files."""

    finished_scan = Signal(object)  # JcLargeFileScanResult

    def __init__(
        self,
        service: DiskSpaceService,
        roots: list[str] | None = None,
        extension_filter: list[str] | None = None,
        min_size_bytes: int = 100 * 1024 * 1024,
        max_results: int = 500,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.roots = roots
        self.extension_filter = extension_filter
        self.min_size_bytes = min_size_bytes
        self.max_results = max_results

    def run(self) -> None:
        self.started_op.emit()
        try:
            res = self.service.scan_large_files(
                roots=self.roots,
                extension_filter=self.extension_filter,
                min_size_bytes=self.min_size_bytes,
                max_results=self.max_results,
                progress_callback=self._emit_progress,
            )
            self.finished_scan.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class LargeFileCleanWorker(_BaseDiskWorker):
    """Deletes or trashes user-selected large files after explicit confirmation."""

    finished_clean = Signal(object)  # JcCleanupReport

    def __init__(
        self,
        service: DiskSpaceService,
        items: list[JcLargeFileItem],
        confirmed: bool,
        delete_mode: JcDeleteMode = JcDeleteMode.TRASH,
        is_dry_run: bool = False,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.items = items
        self.confirmed = confirmed
        self.delete_mode = delete_mode
        self.is_dry_run = is_dry_run

    def run(self) -> None:
        self.started_op.emit()
        try:
            report = self.service.execute_large_file_cleanup(
                items=self.items,
                confirmed=self.confirmed,
                delete_mode=self.delete_mode,
                is_dry_run=self.is_dry_run,
            )
            self.finished_clean.emit(report)
        except Exception as exc:
            self.failed.emit(str(exc))


class DuplicateScanWorker(_BaseDiskWorker):
    """Discovers SHA-256 verified duplicate file groups."""

    finished_scan = Signal(object)  # JcDuplicateScanResult

    def __init__(
        self,
        service: DiskSpaceService,
        roots: list[str] | None = None,
        extension_filter: list[str] | None = None,
        min_size_bytes: int = 4096,
        max_size_bytes: int = 0,
        max_groups: int = 1000,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.roots = roots
        self.extension_filter = extension_filter
        self.min_size_bytes = min_size_bytes
        self.max_size_bytes = max_size_bytes
        self.max_groups = max_groups

    def run(self) -> None:
        self.started_op.emit()
        try:
            res = self.service.scan_duplicate_files(
                roots=self.roots,
                extension_filter=self.extension_filter,
                min_size_bytes=self.min_size_bytes,
                max_size_bytes=self.max_size_bytes,
                max_groups=self.max_groups,
                progress_callback=self._emit_progress,
            )
            self.finished_scan.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class DuplicateCleanWorker(_BaseDiskWorker):
    """Deletes or trashes user-selected duplicate copies with keep-one guard."""

    finished_clean = Signal(object)  # JcCleanupReport

    def __init__(
        self,
        service: DiskSpaceService,
        selection: DuplicateSelectionModel | list[DuplicateGroup],
        confirmed: bool,
        selected_items: list[JcDuplicateItem] | None = None,
        delete_mode: JcDeleteMode = JcDeleteMode.TRASH,
        is_dry_run: bool = False,
        allow_delete_all_copies: bool = False,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.selection = selection
        self.confirmed = confirmed
        self.selected_items = selected_items
        self.delete_mode = delete_mode
        self.is_dry_run = is_dry_run
        self.allow_delete_all_copies = allow_delete_all_copies

    def run(self) -> None:
        self.started_op.emit()
        try:
            report = self.service.execute_duplicate_cleanup(
                selection=self.selection,
                confirmed=self.confirmed,
                selected_items=self.selected_items,
                delete_mode=self.delete_mode,
                is_dry_run=self.is_dry_run,
                allow_delete_all_copies=self.allow_delete_all_copies,
            )
            self.finished_clean.emit(report)
        except Exception as exc:
            self.failed.emit(str(exc))
