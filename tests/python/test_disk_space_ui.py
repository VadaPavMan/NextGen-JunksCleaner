"""UI/UX, theming, manual keep/delete workflow, and navigation tests for DiskSpacePage."""

import os
from pathlib import Path
from unittest.mock import patch

from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import (
    JcCleanupReport,
    JcDeepCleanupItem,
    JcDeepScanResult,
    JcDuplicateItem,
    JcDuplicateScanResult,
    JcLargeFileItem,
    JcLargeFileScanResult,
    JcRiskLevel,
    JcSpaceAnalysisResult,
    JcSpaceCategory,
    JcSpaceNode,
)
from junkscleaner.resources.assets import get_asset_path
from junkscleaner.resources.theme import get_stylesheet
from junkscleaner.services.disk_space import DiskSpaceService
from junkscleaner.views.disk_space_page import DiskSpacePage
from junkscleaner.views.disk_space_tabs.disk_space_widgets import (
    SORT_ROLE,
    SortableTableItem,
    SortableTreeItem,
    compare_sort_keys,
)
from junkscleaner.views.uninstaller_page import _SORT_KEY_ROLE, _SortableTableItem
from junkscleaner.workers.disk_space_worker import DeepScanWorker
from PySide6.QtCore import Qt
from PySide6.QtGui import QIcon, QPixmap
from PySide6.QtWidgets import QApplication, QHeaderView, QTableWidget, QTreeWidget

os.environ["QT_QPA_PLATFORM"] = "offscreen"


def test_disk_space_page_tabs_and_themes(
    qapp: QApplication, native_core: NativeCore
) -> None:
    """Verify all 4 tabs, Dark & Light theme switching, and QSS tokens."""
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        assert page.sub_stack.count() == 4
        assert page.sub_stack.currentIndex() == 0

        for idx, key in enumerate(("deep", "large", "duplicates", "analysis")):
            page.switch_to_tab(key)
            assert page.sub_stack.currentIndex() == idx

        # Check QSS rules exist in both themes
        for theme in ("light", "dark"):
            qss = get_stylesheet(theme)
            assert "#DiskSubTab" in qss
            assert "#DriveCardBtn" in qss
            assert "QTreeView::indicator" in qss
            assert "#BadgeRed" in qss
            page.set_theme(theme)
            assert not hasattr(page, "hdr_icon")
            assert not page.deep_tab.btn_scan.icon().isNull()
            assert not page.large_tab.btn_scan.icon().isNull()
            assert not page.duplicates_tab.btn_scan.icon().isNull()
            assert not page.analysis_tab.btn_analyze.icon().isNull()
    finally:
        page.shutdown()
        page.close()


def test_deep_cleanup_tab_preview_and_selection(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Deep Cleanup category cards, preview table population, and selection toggles."""
    del qapp
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        tab = page.deep_tab
        assert len(tab._target_cards) >= 2

        sample = JcDeepScanResult(
            total_estimated_bytes=3072,
            duration_ms=12,
            skipped_locked_count=1,
            was_cancelled=False,
            items=[
                JcDeepCleanupItem(
                    target_id="user_temp",
                    category="System Temp",
                    display_name="dump.tmp",
                    full_path=str(safe_temp_workspace / "dump.tmp"),
                    approved_root=str(safe_temp_workspace),
                    risk_level=JcRiskLevel.LOW,
                    size_bytes=1024,
                    last_modified_ms=1_700_000_000_000,
                    is_locked=False,
                    requires_admin=False,
                ),
                JcDeepCleanupItem(
                    target_id="shader_cache",
                    category="Graphics & Caches",
                    display_name="shader.bin",
                    full_path=str(safe_temp_workspace / "shader.bin"),
                    approved_root=str(safe_temp_workspace),
                    risk_level=JcRiskLevel.LOW,
                    size_bytes=2048,
                    last_modified_ms=1_700_000_000_000,
                    is_locked=True,
                    requires_admin=False,
                ),
            ],
        )
        tab._on_scan_finished(sample)
        assert tab.table.rowCount() == 2
        # Locked item stays unchecked initially while ready item is checked
        assert "1 items selected" in tab.summary_label.text()

        tab._select_all_rows()
        assert "2 items selected" in tab.summary_label.text()

        tab._deselect_all_rows()
        assert "0 items selected" in tab.summary_label.text()
        assert tab.btn_clean.isEnabled() is False
    finally:
        page.shutdown()
        page.close()


def test_large_files_tab_manual_keep_delete_and_filter(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Large Files keep-by-default UX, manual toggling, search filter & Light/Dark."""
    del qapp
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        tab = page.large_tab
        res = JcLargeFileScanResult(
            total_files_scanned=10,
            total_matched_count=2,
            total_matched_bytes=600_000_000,
            duration_ms=25,
            was_cancelled=False,
            items=[
                JcLargeFileItem(
                    full_path=str(safe_temp_workspace / "movie.mkv"),
                    file_name="movie.mkv",
                    parent_dir=str(safe_temp_workspace),
                    extension=".mkv",
                    category="Videos",
                    is_locked=False,
                    size_bytes=400_000_000,
                    last_modified_ms=1_700_000_000_000,
                    last_accessed_ms=1_700_000_000_000,
                    is_read_only=False,
                ),
                JcLargeFileItem(
                    full_path=str(safe_temp_workspace / "backup.iso"),
                    file_name="backup.iso",
                    parent_dir=str(safe_temp_workspace),
                    extension=".iso",
                    category="Archives & Images",
                    is_locked=False,
                    size_bytes=200_000_000,
                    last_modified_ms=1_700_000_000_000,
                    last_accessed_ms=1_700_000_000_000,
                    is_read_only=False,
                ),
            ],
        )
        tab._on_scan_finished(res)
        assert tab.table.rowCount() == 2
        assert tab._selection.selected_count() == 0
        assert tab.table.item(0, 0).text() == "Keep"

        # User marks row 0 (movie.mkv) for deletion manually
        tab.table.item(0, 0).setCheckState(Qt.Checked)
        assert tab._selection.selected_count() == 1
        assert tab.table.item(0, 0).text() == "Delete"
        assert tab.btn_clean.isEnabled() is True

        # Search filter hides row 0 while preserving selection model state
        tab.search_edit.setText("backup")
        assert tab.table.rowCount() == 1
        assert tab._selection.selected_count() == 1

        tab.search_edit.clear()
        assert tab.table.rowCount() == 2
        tab.set_theme("light")
        assert tab.table.item(0, 0).text() == "Delete"

        tab._keep_all()
        assert tab._selection.selected_count() == 0
        assert tab.btn_clean.isEnabled() is False
    finally:
        page.shutdown()
        page.close()


def test_duplicate_tab_manual_keep_delete_and_all_copies_guard(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Duplicate tree grouping, presets, manual selection & all-copies warning badge."""
    del qapp
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        tab = page.duplicates_tab
        items = [
            JcDuplicateItem(
                full_path=str(safe_temp_workspace / "a.bin"),
                file_name="a.bin",
                parent_dir=str(safe_temp_workspace),
                sha256_hex="abc123" * 10 + "abcd",
                category="Other",
                size_bytes=10_000,
                last_modified_ms=1_700_000_100_000,
                group_id=1,
                group_copy_count=2,
                suggested_keep=True,
                is_locked=False,
            ),
            JcDuplicateItem(
                full_path=str(safe_temp_workspace / "sub" / "a_copy.bin"),
                file_name="a_copy.bin",
                parent_dir=str(safe_temp_workspace / "sub"),
                sha256_hex="abc123" * 10 + "abcd",
                category="Other",
                size_bytes=10_000,
                last_modified_ms=1_700_000_200_000,
                group_id=1,
                group_copy_count=2,
                suggested_keep=False,
                is_locked=False,
            ),
        ]
        tab._on_scan_finished(
            JcDuplicateScanResult(
                total_files_scanned=20,
                total_duplicate_groups=1,
                total_duplicate_files=2,
                total_reclaimable_bytes=10_000,
                duration_ms=15,
                was_cancelled=False,
                items=items,
            )
        )
        assert tab.tree.topLevelItemCount() == 1
        grp_item = tab.tree.topLevelItem(0)
        assert grp_item.childCount() == 2
        assert tab.guard_badge.objectName() == "BadgeGreen"

        # Apply Keep Oldest -> keeps a.bin, marks a_copy.bin
        tab._preset_keep_oldest()
        assert tab._selection.selected_bytes() == 10_000
        grp_item = tab.tree.topLevelItem(0)
        assert grp_item.child(0).checkState(0) == Qt.Unchecked
        assert grp_item.child(1).checkState(0) == Qt.Checked
        assert tab.guard_badge.objectName() == "BadgeGreen"

        # Apply Keep Newest -> keeps a_copy.bin, marks a.bin
        tab._preset_keep_newest()
        assert grp_item.child(0).checkState(0) == Qt.Checked
        assert grp_item.child(1).checkState(0) == Qt.Unchecked

        # Checking the remaining copy too triggers the Red warning badge
        tab.tree.topLevelItem(0).child(1).setCheckState(0, Qt.Checked)
        assert tab.guard_badge.objectName() == "BadgeRed"

        # Keep Selected Copy Only on child 0 restores Keep-1 safety
        tab.tree.setCurrentItem(grp_item.child(0))
        tab._keep_selected_copy_only()
        assert grp_item.child(0).checkState(0) == Qt.Unchecked
        assert grp_item.child(1).checkState(0) == Qt.Checked
        assert tab.guard_badge.objectName() == "BadgeGreen"

        # Reset back to Keep All
        tab._preset_keep_all()
        assert tab._selection.selected_bytes() == 0
        assert tab.guard_badge.objectName() == "BadgeGreen"
    finally:
        page.shutdown()
        page.close()


def test_space_analysis_tab_tree_and_categories(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Space Analysis volume cards, category bar, and hierarchical tree."""
    del qapp
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        tab = page.analysis_tab
        assert len(tab._drive_buttons) >= 1

        root_str = str(safe_temp_workspace)
        child_dir = str(safe_temp_workspace / "Videos")
        grandchild_file = str(safe_temp_workspace / "Videos" / "clip.mp4")

        res = JcSpaceAnalysisResult(
            root_path=root_str,
            volume_total_bytes=100_000,
            volume_used_bytes=60_000,
            volume_available_bytes=40_000,
            total_scanned_bytes=8000,
            total_files_scanned=3,
            total_dirs_scanned=1,
            skipped_count=0,
            duration_ms=8,
            was_cancelled=False,
            nodes=[
                JcSpaceNode(
                    name="Videos",
                    full_path=child_dir,
                    parent_path=root_str,
                    depth=1,
                    is_directory=True,
                    is_protected=False,
                    size_bytes=8000,
                    file_count=3,
                    dir_count=0,
                    percent_of_root=100.0,
                ),
                JcSpaceNode(
                    name="clip.mp4",
                    full_path=grandchild_file,
                    parent_path=child_dir,
                    depth=2,
                    is_directory=False,
                    is_protected=False,
                    size_bytes=8000,
                    file_count=1,
                    dir_count=0,
                    percent_of_root=100.0,
                ),
            ],
            categories=[
                JcSpaceCategory(
                    category="Videos",
                    size_bytes=8000,
                    file_count=3,
                    percent_of_scanned=100.0,
                )
            ],
        )
        tab._on_analysis_finished(res)
        assert tab.tree.topLevelItemCount() == 1
        top_dir = tab.tree.topLevelItem(0)
        assert top_dir.text(0) == "Videos"
        assert top_dir.childCount() == 1
        assert top_dir.child(0).text(0) == "clip.mp4"

        tab.set_theme("light")
        tab.set_theme("dark")
    finally:
        page.shutdown()
        page.close()


def test_disk_space_64bit_progress_header_modes_and_new_icons(
    qapp: QApplication, native_core: NativeCore
) -> None:
    """Verify 64-bit progress signals (>2.14 GiB), header modes, shutdown & icons."""
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        # 1. All 8 refreshed PNG assets must exist and load non-null
        for asset_name in (
            "appicon.png",
            "dashboard.png",
            "clean.png",
            "diskspace.png",
            "ram.png",
            "uninstaller.png",
            "activitylog.png",
            "settings.png",
        ):
            pix = QPixmap(get_asset_path(asset_name))
            assert not pix.isNull(), f"Missing or invalid PNG asset: {asset_name}"
            assert not QIcon(get_asset_path(asset_name)).isNull()

        # 2. Signal(object, object, str) must handle >2^31-1 bytes without OverflowError
        worker = DeepScanWorker(service=service, parent=page)
        big_bytes = 5_432_109_876
        for tab in (page.deep_tab, page.large_tab, page.duplicates_tab, page.analysis_tab):
            worker.progress.connect(tab._on_progress)
        worker.progress.emit(1234, big_bytes, r"C:\Sandbox\BigCache\blob.bin")
        qapp.processEvents()
        assert "1234" in page.deep_tab.status_label.text()
        for tab in (page.deep_tab, page.large_tab, page.duplicates_tab, page.analysis_tab):
            assert "GB" in tab.status_label.text()

        # 3. Verify no slow ResizeToContents columns in heavy result tables/trees
        for idx in range(page.deep_tab.table.columnCount()):
            assert (
                page.deep_tab.table.horizontalHeader().sectionResizeMode(idx)
                != QHeaderView.ResizeToContents
            )
        for idx in range(page.large_tab.table.columnCount()):
            assert (
                page.large_tab.table.horizontalHeader().sectionResizeMode(idx)
                != QHeaderView.ResizeToContents
            )
        for idx in range(page.duplicates_tab.tree.columnCount()):
            assert (
                page.duplicates_tab.tree.header().sectionResizeMode(idx)
                != QHeaderView.ResizeToContents
            )
        for idx in range(page.analysis_tab.tree.columnCount()):
            assert (
                page.analysis_tab.tree.header().sectionResizeMode(idx)
                != QHeaderView.ResizeToContents
            )

        # 4. Clean finished schedules async rescan safely and cancels cleanly on shutdown
        report = JcCleanupReport(
            duration_ms=15,
            selected_count=2,
            deleted_count=2,
            skipped_count=0,
            failed_count=0,
            actual_bytes_deleted=4096,
            was_cancelled=False,
        )
        with patch("junkscleaner.views.disk_space_tabs.deep_cleanup_tab.show_cleanup_report"):
            page.deep_tab._on_clean_finished(report)
        page.shutdown()
        qapp.processEvents()
        assert page.deep_tab._shutting_down is True
        assert page.deep_tab._scan_worker is None
    finally:
        page.shutdown()
        page.close()


def test_sortable_items_and_disk_space_all_columns_sort_safely(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Regression test: fallback column sorting must never call Qt virtual super().__lt__.

    Calling super().__lt__(other) on QTreeWidgetItem/QTableWidgetItem subclasses re-enters
    Shiboken's virtual dispatch and crashes with 0xc0000005 / RecursionError on Python 3.13
    + PySide6 when sorting columns without SORT_ROLE (e.g., Name column 0 in Space Analysis).
    """
    del qapp
    assert compare_sort_keys(None, None, "alpha", "Beta") is True
    assert compare_sort_keys(None, 100, "x", "y") is True
    assert compare_sort_keys(200, 100, "200 B", "100 B") is False
    assert compare_sort_keys("Zulu", "alpha", "Zulu", "alpha") is False

    # 1. Direct QTreeWidget / QTableWidget fallback sort across columns without SORT_ROLE
    tree = QTreeWidget()
    tree.setColumnCount(3)
    tree.setSortingEnabled(True)
    tree.setSortingEnabled(False)
    for i in range(25):
        parent = SortableTreeItem([f"dir_{25 - i:02d}", f"{i} B", "Folder"])
        if i % 2 == 0:
            parent.setData(1, SORT_ROLE, i * 100)
        for j in range(4):
            child = SortableTreeItem([f"file_{4 - j}", f"{j} B", "File"])
            child.setData(1, SORT_ROLE, j * 10)
            parent.addChild(child)
        tree.addTopLevelItem(parent)
    tree.setSortingEnabled(True)
    for col in range(3):
        tree.sortItems(col, Qt.AscendingOrder)
        tree.sortItems(col, Qt.DescendingOrder)
    tree.sortItems(0, Qt.DescendingOrder)
    assert tree.topLevelItem(0).text(0) == "dir_25"

    table = QTableWidget(25, 2)
    table.setSortingEnabled(True)
    table.setSortingEnabled(False)
    for r in range(25):
        it0 = SortableTableItem(f"item_{25 - r:02d}")
        it1 = _SortableTableItem(f"row_{25 - r:02d}")
        if r % 3 == 0:
            it1.setData(_SORT_KEY_ROLE, r)
        table.setItem(r, 0, it0)
        table.setItem(r, 1, it1)
    table.setSortingEnabled(True)
    for col in range(2):
        table.sortItems(col, Qt.AscendingOrder)
        table.sortItems(col, Qt.DescendingOrder)

    # 2. SpaceAnalysisTab with multiple top-level folders + nested files sorts without crash
    service = DiskSpaceService(native_core=native_core)
    page = DiskSpacePage(service=service)
    try:
        tab = page.analysis_tab
        root_str = str(safe_temp_workspace)
        nodes: list[JcSpaceNode] = []
        for idx, (name, sz) in enumerate(
            [("Alpha", 1024), ("Zeta", 4096), ("Beta", 2048), ("Gamma", 512), ("Delta", 8192)],
            start=1,
        ):
            dir_path = str(safe_temp_workspace / name)
            nodes.append(
                JcSpaceNode(
                    name=name,
                    full_path=dir_path,
                    parent_path=root_str,
                    depth=1,
                    is_directory=True,
                    is_protected=False,
                    size_bytes=sz,
                    file_count=2,
                    dir_count=0,
                    percent_of_root=20.0,
                )
            )
            nodes.append(
                JcSpaceNode(
                    name=f"inner_{idx}.dat",
                    full_path=str(safe_temp_workspace / name / f"inner_{idx}.dat"),
                    parent_path=dir_path,
                    depth=2,
                    is_directory=False,
                    is_protected=False,
                    size_bytes=sz // 2,
                    file_count=1,
                    dir_count=0,
                    percent_of_root=10.0,
                )
            )
        tab._on_analysis_finished(
            JcSpaceAnalysisResult(
                root_path=root_str,
                volume_total_bytes=100_000,
                volume_used_bytes=16_384,
                volume_available_bytes=83_616,
                total_scanned_bytes=15_872,
                total_files_scanned=10,
                total_dirs_scanned=5,
                skipped_count=0,
                duration_ms=5,
                was_cancelled=False,
                nodes=nodes,
                categories=[
                    JcSpaceCategory(
                        category="Other",
                        size_bytes=15_872,
                        file_count=10,
                        percent_of_scanned=100.0,
                    )
                ],
            )
        )
        assert tab.tree.topLevelItemCount() == 5
        # Default initial view sorts by Size descending (Delta=8192 first)
        assert tab.tree.topLevelItem(0).text(0) == "Delta"
        for col in range(tab.tree.columnCount()):
            tab.tree.sortItems(col, Qt.AscendingOrder)
            tab.tree.sortItems(col, Qt.DescendingOrder)
        tab.tree.sortItems(0, Qt.AscendingOrder)
        assert tab.tree.topLevelItem(0).text(0) == "Alpha"
    finally:
        page.shutdown()
        page.close()
