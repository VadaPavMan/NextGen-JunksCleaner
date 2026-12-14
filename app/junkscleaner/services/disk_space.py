"""Disk Space orchestration service for Deep Cleanup, Large Files, Duplicates, and Analysis."""

from __future__ import annotations

import ctypes
import logging
import threading
from collections.abc import Callable
from dataclasses import dataclass

from junkscleaner.native.ffi import NativeCore, get_native_core
from junkscleaner.native.types import (
    JcCleanupReport,
    JcDeepCleanupItem,
    JcDeepScanResult,
    JcDeepTargetInfo,
    JcDeleteMode,
    JcDuplicateItem,
    JcDuplicateScanResult,
    JcLargeFileItem,
    JcLargeFileScanResult,
    JcPathCleanItem,
    JcSpaceAnalysisResult,
    JcVolumeInfo,
)
from junkscleaner.services.activity_store import get_default_activity_store
from junkscleaner.services.cleaner import ConfirmationRequiredError

logger = logging.getLogger(__name__)


class AllDuplicateCopiesSelectedError(ValueError):
    """Raised when a duplicate selection would delete every copy in one or more groups."""

    def __init__(self, group_ids: list[int]) -> None:
        self.group_ids = list(group_ids)
        ids_str = ", ".join(str(g) for g in self.group_ids)
        super().__init__(
            f"All copies are marked for deletion in duplicate group(s): {ids_str}. "
            "Keep at least one copy per group or confirm full removal explicitly."
        )


@dataclass(frozen=True)
class DuplicateGroup:
    """Structured group of identical files sharing byte size and SHA-256 hash."""

    group_id: int
    sha256_hex: str
    size_bytes: int
    category: str
    items: list[JcDuplicateItem]

    @property
    def copy_count(self) -> int:
        return len(self.items)

    @property
    def max_reclaimable_bytes(self) -> int:
        if len(self.items) <= 1:
            return 0
        return self.size_bytes * (len(self.items) - 1)


class LargeFileSelectionModel:
    """Manual keep/delete state manager for Large File Cleanup (defaults all files to KEEP)."""

    def __init__(self, items: list[JcLargeFileItem]) -> None:
        self._items = list(items)
        self._by_path = {it.full_path: it for it in self._items}
        self._delete_paths: set[str] = set()
        self._selected_bytes: int = 0

    @property
    def items(self) -> list[JcLargeFileItem]:
        return list(self._items)

    @property
    def total_count(self) -> int:
        return len(self._items)

    def is_marked_delete(self, full_path: str) -> bool:
        return full_path in self._delete_paths

    def mark_delete(self, full_path: str) -> None:
        if full_path not in self._delete_paths:
            item = self._by_path.get(full_path)
            if item is not None:
                self._delete_paths.add(full_path)
                self._selected_bytes += item.size_bytes

    def mark_keep(self, full_path: str) -> None:
        if full_path in self._delete_paths:
            self._delete_paths.discard(full_path)
            item = self._by_path.get(full_path)
            if item is not None:
                self._selected_bytes -= item.size_bytes

    def set_delete(self, full_path: str, delete: bool) -> None:
        if delete:
            self.mark_delete(full_path)
        else:
            self.mark_keep(full_path)

    def toggle(self, full_path: str) -> bool:
        if full_path in self._delete_paths:
            self.mark_keep(full_path)
            return False
        self.mark_delete(full_path)
        return True

    def clear_all(self) -> None:
        """Reset all large files to KEEP."""
        self._delete_paths.clear()
        self._selected_bytes = 0

    def selected_items(self) -> list[JcLargeFileItem]:
        return [it for it in self._items if it.full_path in self._delete_paths]

    def kept_items(self) -> list[JcLargeFileItem]:
        return [it for it in self._items if it.full_path not in self._delete_paths]

    def selected_count(self) -> int:
        return len(self._delete_paths)

    def selected_bytes(self) -> int:
        return self._selected_bytes


class DuplicateSelectionModel:
    """Grouped manual keep/delete state manager for Duplicate Cleanup."""

    def __init__(
        self,
        items_or_result: JcDuplicateScanResult | list[JcDuplicateItem],
        auto_select_suggested: bool = False,
    ) -> None:
        items = (
            items_or_result.items
            if isinstance(items_or_result, JcDuplicateScanResult)
            else items_or_result
        )
        self._groups = group_duplicate_items(items)
        self._group_by_id: dict[int, DuplicateGroup] = {
            grp.group_id: grp for grp in self._groups
        }
        self._by_path: dict[str, JcDuplicateItem] = {}
        self._delete_paths: set[str] = set()
        self._selected_bytes: int = 0
        self._group_selected_counts: dict[int, int] = {}
        self._full_delete_groups: set[int] = set()

        for grp in self._groups:
            sel_cnt = 0
            for it in grp.items:
                self._by_path[it.full_path] = it
                if (
                    auto_select_suggested
                    and not it.suggested_keep
                    and it.full_path not in self._delete_paths
                ):
                    self._delete_paths.add(it.full_path)
                    self._selected_bytes += it.size_bytes
                    sel_cnt += 1
            self._group_selected_counts[grp.group_id] = sel_cnt
            if grp.items and sel_cnt >= len(grp.items):
                self._full_delete_groups.add(grp.group_id)

    @property
    def groups(self) -> list[DuplicateGroup]:
        return list(self._groups)

    @property
    def total_group_count(self) -> int:
        return len(self._groups)

    def is_marked_delete(self, full_path: str) -> bool:
        return full_path in self._delete_paths

    def mark_delete(self, full_path: str) -> None:
        if full_path not in self._delete_paths:
            item = self._by_path.get(full_path)
            if item is not None:
                self._delete_paths.add(full_path)
                self._selected_bytes += item.size_bytes
                new_cnt = self._group_selected_counts.get(item.group_id, 0) + 1
                self._group_selected_counts[item.group_id] = new_cnt
                grp = self._group_by_id.get(item.group_id)
                if grp is not None and grp.items and new_cnt >= len(grp.items):
                    self._full_delete_groups.add(item.group_id)

    def mark_keep(self, full_path: str) -> None:
        if full_path in self._delete_paths:
            self._delete_paths.discard(full_path)
            item = self._by_path.get(full_path)
            if item is not None:
                self._selected_bytes -= item.size_bytes
                prev = self._group_selected_counts.get(item.group_id, 0)
                new_cnt = max(0, prev - 1)
                self._group_selected_counts[item.group_id] = new_cnt
                self._full_delete_groups.discard(item.group_id)

    def set_file_action(self, full_path: str, *, delete: bool) -> None:
        if delete:
            self.mark_delete(full_path)
        else:
            self.mark_keep(full_path)

    def set_group_keep_only(self, group_id: int, keep_path: str) -> None:
        """Keep `keep_path` in the group and mark every other copy in that group for deletion."""
        grp = self._group_by_id.get(group_id)
        if grp is None:
            raise KeyError(f"Duplicate group not found: {group_id}")
        valid = any(it.full_path == keep_path for it in grp.items)
        if not valid:
            raise KeyError(f"Path not found in group {group_id}: {keep_path}")
        for it in grp.items:
            if it.full_path == keep_path:
                self.mark_keep(it.full_path)
            else:
                self.mark_delete(it.full_path)

    def apply_keep_oldest(self) -> None:
        """Preset: Keep oldest copy per group, mark newer duplicates for deletion."""
        self.clear_all()
        for grp in self._groups:
            ordered = sorted(
                grp.items,
                key=lambda x: (x.last_modified_ms, len(x.full_path), x.full_path),
            )
            for it in ordered[1:]:
                self.mark_delete(it.full_path)

    def apply_keep_newest(self) -> None:
        """Preset: Keep newest copy per group, mark older duplicates for deletion."""
        self.clear_all()
        for grp in self._groups:
            ordered = sorted(
                grp.items,
                key=lambda x: (-x.last_modified_ms, len(x.full_path), x.full_path),
            )
            for it in ordered[1:]:
                self.mark_delete(it.full_path)

    def apply_keep_shortest_path(self) -> None:
        """Preset: Keep copy with shortest path length per group."""
        self.clear_all()
        for grp in self._groups:
            ordered = sorted(
                grp.items,
                key=lambda x: (len(x.full_path), x.last_modified_ms, x.full_path),
            )
            for it in ordered[1:]:
                self.mark_delete(it.full_path)

    def clear_all(self) -> None:
        """Reset every copy in all groups to KEEP."""
        self._delete_paths.clear()
        self._selected_bytes = 0
        self._full_delete_groups.clear()
        for gid in self._group_selected_counts:
            self._group_selected_counts[gid] = 0

    def groups_deleting_all_copies(self) -> list[int]:
        """Return group IDs where every copy is currently marked for deletion."""
        if not self._full_delete_groups:
            return []
        return [
            gid for gid in self._group_by_id if gid in self._full_delete_groups
        ]

    def selected_items(self) -> list[JcDuplicateItem]:
        return [
            it
            for grp in self._groups
            for it in grp.items
            if it.full_path in self._delete_paths
        ]

    def selected_count(self) -> int:
        return len(self._delete_paths)

    def selected_bytes(self) -> int:
        return self._selected_bytes


def group_duplicate_items(items: list[JcDuplicateItem]) -> list[DuplicateGroup]:
    """Group flat native duplicate results into ordered DuplicateGroup records."""
    by_gid: dict[int, list[JcDuplicateItem]] = {}
    order: list[int] = []
    for it in items:
        if it.group_id not in by_gid:
            by_gid[it.group_id] = []
            order.append(it.group_id)
        by_gid[it.group_id].append(it)

    groups: list[DuplicateGroup] = []
    for gid in order:
        g_items = by_gid[gid]
        first = g_items[0]
        groups.append(
            DuplicateGroup(
                group_id=gid,
                sha256_hex=first.sha256_hex,
                size_bytes=first.size_bytes,
                category=first.category,
                items=g_items,
            )
        )
    return groups


class DiskSpaceService:
    """Unified backend service for Disk Space Analysis, Deep Cleanup, Large Files, & Duplicates."""

    def __init__(self, native_core: NativeCore | None = None) -> None:
        self._native_core = native_core or get_native_core()
        self._lock = threading.Lock()
        self._active_cancel_token: ctypes.c_int32 | None = None
        self._audit_history: list[JcCleanupReport] = []

    def _begin_cancel_token(self) -> ctypes.c_int32:
        token = ctypes.c_int32(0)
        with self._lock:
            self._active_cancel_token = token
        return token

    def _end_cancel_token(self, token: ctypes.c_int32 | None = None) -> None:
        with self._lock:
            if token is None or self._active_cancel_token is token:
                self._active_cancel_token = None

    def cancel(self) -> None:
        """Signal cooperative cancellation to the currently running scan or cleanup."""
        with self._lock:
            if self._active_cancel_token is not None:
                self._active_cancel_token.value = 1
                logger.info("Cancellation requested for active disk space operation.")

    def _record_audit(self, report: JcCleanupReport, is_dry_run: bool) -> None:
        with self._lock:
            self._audit_history.append(report)
        if not is_dry_run and not report.was_cancelled:
            get_default_activity_store().append(
                category="cleanup",
                bytes_reclaimed=report.actual_bytes_deleted,
                operation_count=1,
                status="Partial" if report.failed_count > 0 else "Success",
            )

    def get_audit_history(self) -> list[JcCleanupReport]:
        """Return executed cleanup reports recorded by this service."""
        with self._lock:
            return list(self._audit_history)

    def clear_audit_history(self) -> None:
        """Clear recorded audit history entries."""
        with self._lock:
            self._audit_history.clear()

    # --- 1. Volumes & Disk Space Analysis ---

    def list_volumes(self) -> list[JcVolumeInfo]:
        """Enumerate fixed and removable local storage volumes."""
        return self._native_core.list_volumes()

    def analyze_disk_space(
        self,
        root_path: str | None = None,
        max_depth: int = 3,
        max_nodes: int = 300,
        skip_os_protected_subtrees: bool = True,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcSpaceAnalysisResult:
        """Run directory tree and file category disk usage analysis."""
        token = self._begin_cancel_token()
        try:
            return self._native_core.analyze_disk_space(
                root_path=root_path,
                max_depth=max_depth,
                max_nodes=max_nodes,
                skip_os_protected_subtrees=skip_os_protected_subtrees,
                cancel_token=token,
                progress_callback=progress_callback,
            )
        finally:
            self._end_cancel_token(token)

    # --- 2. Deep Cleanup (Multi-Target Junk Remover) ---

    def get_deep_targets(self) -> list[JcDeepTargetInfo]:
        """Return available Deep Cleanup categories and browser status."""
        return self._native_core.list_deep_cleanup_targets()

    def scan_deep_cleanup(
        self,
        target_ids: list[str] | None = None,
        test_root_override: str | None = None,
        min_age_seconds: int = 0,
        max_depth: int = 6,
        max_items: int = 5000,
        include_browser_caches: bool = True,
        include_recycle_bin: bool = False,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcDeepScanResult:
        """Discover Deep Cleanup candidates across enabled junk categories."""
        token = self._begin_cancel_token()
        try:
            return self._native_core.scan_deep_cleanup(
                target_ids=target_ids,
                test_root_override=test_root_override,
                min_age_seconds=min_age_seconds,
                max_depth=max_depth,
                max_items=max_items,
                include_browser_caches=include_browser_caches,
                include_recycle_bin=include_recycle_bin,
                cancel_token=token,
                progress_callback=progress_callback,
            )
        finally:
            self._end_cancel_token(token)

    @staticmethod
    def create_deep_preview(
        scan_result: JcDeepScanResult,
        deselected_paths: set[str] | None = None,
        deselected_target_ids: set[str] | None = None,
    ) -> list[JcDeepCleanupItem]:
        """Filter Deep Cleanup items by user-unchecked paths or whole target IDs."""
        drop_paths = deselected_paths or set()
        drop_targets = deselected_target_ids or set()
        return [
            item
            for item in scan_result.items
            if item.full_path not in drop_paths and item.target_id not in drop_targets
        ]

    def execute_deep_cleanup(
        self,
        items: list[JcDeepCleanupItem],
        confirmed: bool,
        delete_mode: JcDeleteMode = JcDeleteMode.PERMANENT,
        is_dry_run: bool = False,
        test_root_override: str | None = None,
        test_trash_dir_override: str | None = None,
    ) -> JcCleanupReport:
        """Execute user-confirmed Deep Cleanup with allow-list and lock validation."""
        if not is_dry_run and not confirmed:
            raise ConfirmationRequiredError(
                "Destructive Deep Cleanup requires explicit user confirmation."
            )
        token = self._begin_cancel_token()
        try:
            report = self._native_core.execute_deep_cleanup(
                items=items,
                delete_mode=delete_mode,
                is_dry_run=is_dry_run,
                test_root_override=test_root_override,
                test_trash_dir_override=test_trash_dir_override,
                cancel_token=token,
            )
            self._record_audit(report, is_dry_run=is_dry_run)
            return report
        finally:
            self._end_cancel_token(token)

    # --- 3. Large File Cleanup ---

    def scan_large_files(
        self,
        roots: list[str] | None = None,
        extension_filter: list[str] | None = None,
        min_size_bytes: int = 100 * 1024 * 1024,
        max_results: int = 500,
        exclude_os_protected: bool = True,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcLargeFileScanResult:
        """Scan drives or folders for large files without modifying anything."""
        token = self._begin_cancel_token()
        try:
            return self._native_core.scan_large_files(
                roots=roots,
                extension_filter=extension_filter,
                min_size_bytes=min_size_bytes,
                max_results=max_results,
                exclude_os_protected=exclude_os_protected,
                cancel_token=token,
                progress_callback=progress_callback,
            )
        finally:
            self._end_cancel_token(token)

    def execute_large_file_cleanup(
        self,
        items: list[JcLargeFileItem],
        confirmed: bool,
        delete_mode: JcDeleteMode = JcDeleteMode.TRASH,
        is_dry_run: bool = False,
        allowed_roots: list[str] | None = None,
        test_trash_dir_override: str | None = None,
    ) -> JcCleanupReport:
        """Trash or permanently delete manually selected large files after confirmation."""
        if not is_dry_run and not confirmed:
            raise ConfirmationRequiredError(
                "Deleting selected large files requires explicit user confirmation."
            )
        clean_items = [
            JcPathCleanItem(
                full_path=it.full_path,
                expected_size_bytes=it.size_bytes,
                expected_mtime_ms=it.last_modified_ms,
            )
            for it in items
        ]
        token = self._begin_cancel_token()
        try:
            report = self._native_core.execute_path_cleanup(
                items=clean_items,
                delete_mode=delete_mode,
                is_dry_run=is_dry_run,
                allowed_roots=allowed_roots,
                test_trash_dir_override=test_trash_dir_override,
                cancel_token=token,
            )
            self._record_audit(report, is_dry_run=is_dry_run)
            return report
        finally:
            self._end_cancel_token(token)

    # --- 4. Duplicate File Cleanup ---

    def scan_duplicate_files(
        self,
        roots: list[str] | None = None,
        extension_filter: list[str] | None = None,
        min_size_bytes: int = 4096,
        max_size_bytes: int = 0,
        max_groups: int = 1000,
        exclude_os_protected: bool = True,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcDuplicateScanResult:
        """Discover SHA-256 confirmed duplicate file groups across drives or folders."""
        token = self._begin_cancel_token()
        try:
            return self._native_core.scan_duplicate_files(
                roots=roots,
                extension_filter=extension_filter,
                min_size_bytes=min_size_bytes,
                max_size_bytes=max_size_bytes,
                max_groups=max_groups,
                exclude_os_protected=exclude_os_protected,
                cancel_token=token,
                progress_callback=progress_callback,
            )
        finally:
            self._end_cancel_token(token)

    def execute_duplicate_cleanup(
        self,
        selection: DuplicateSelectionModel | list[DuplicateGroup],
        confirmed: bool,
        selected_items: list[JcDuplicateItem] | None = None,
        delete_mode: JcDeleteMode = JcDeleteMode.TRASH,
        is_dry_run: bool = False,
        allow_delete_all_copies: bool = False,
        allowed_roots: list[str] | None = None,
        test_trash_dir_override: str | None = None,
    ) -> JcCleanupReport:
        """Trash or delete user-selected duplicate copies while protecting at least one copy."""
        if not is_dry_run and not confirmed:
            raise ConfirmationRequiredError(
                "Deleting selected duplicate copies requires explicit user confirmation."
            )

        if isinstance(selection, DuplicateSelectionModel):
            groups = selection.groups
            to_delete = selected_items if selected_items is not None else selection.selected_items()
        else:
            groups = selection
            if selected_items is None:
                raise ValueError("selected_items is required when passing list[DuplicateGroup]")
            to_delete = selected_items

        delete_set = {it.full_path for it in to_delete}
        if not allow_delete_all_copies:
            bad_groups = [
                grp.group_id
                for grp in groups
                if grp.items and all(it.full_path in delete_set for it in grp.items)
            ]
            if bad_groups:
                raise AllDuplicateCopiesSelectedError(bad_groups)

        clean_items = [
            JcPathCleanItem(
                full_path=it.full_path,
                expected_size_bytes=it.size_bytes,
                expected_mtime_ms=it.last_modified_ms,
            )
            for it in to_delete
        ]
        token = self._begin_cancel_token()
        try:
            report = self._native_core.execute_path_cleanup(
                items=clean_items,
                delete_mode=delete_mode,
                is_dry_run=is_dry_run,
                allowed_roots=allowed_roots,
                test_trash_dir_override=test_trash_dir_override,
                cancel_token=token,
            )
            self._record_audit(report, is_dry_run=is_dry_run)
            return report
        finally:
            self._end_cancel_token(token)
