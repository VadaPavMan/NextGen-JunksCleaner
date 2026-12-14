"""Duplicate Cleanup tab: 3-stage SHA-256 duplicate finder and manual keep/delete selection."""

from __future__ import annotations

from junkscleaner.native.types import (
    JcCleanupReport,
    JcDeleteMode,
    JcDuplicateItem,
    JcDuplicateScanResult,
    format_bytes,
)
from junkscleaner.resources.assets import load_themed_svg_icon
from junkscleaner.services.disk_space import (
    DiskSpaceService,
    DuplicateSelectionModel,
)
from junkscleaner.views.disk_space_tabs.disk_space_widgets import (
    DATA_ROLE,
    SORT_ROLE,
    KpiStatTile,
    SortableTreeItem,
    confirm_cleanup_action,
    format_mtime_ms,
    open_containing_folder,
    populate_volume_scope_combo,
    show_cleanup_report,
)
from junkscleaner.workers.disk_space_worker import DuplicateCleanWorker, DuplicateScanWorker
from PySide6.QtCore import Qt, QTimer, Signal, Slot
from PySide6.QtGui import QColor, QFont
from PySide6.QtWidgets import (
    QAbstractItemView,
    QComboBox,
    QFileDialog,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QTreeWidget,
    QTreeWidgetItem,
    QVBoxLayout,
    QWidget,
)

_COLOR_DELETE = QColor("#c0392b")
_COLOR_KEEP_LIGHT = QColor("#1e8449")
_COLOR_KEEP_DARK = QColor("#2ecc71")


class DuplicateCleanupTab(QWidget):
    """Interactive SHA-256 Duplicate File Cleanup with per-copy manual selection."""

    cleanup_completed = Signal(object)  # Emits JcCleanupReport

    def __init__(self, service: DiskSpaceService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._theme_name = "dark"
        self._custom_folder: str = ""
        self._scan_result: JcDuplicateScanResult | None = None
        self._selection = DuplicateSelectionModel([])
        self._scan_worker: DuplicateScanWorker | None = None
        self._clean_worker: DuplicateCleanWorker | None = None
        self._shutting_down = False

        self._setup_ui()
        self.refresh_scopes()
        self.set_theme("dark")

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(12)

        # ── Top Scan Controls ──────────────────────────────────────────
        ctrl_card = QFrame()
        ctrl_card.setObjectName("Card")
        ctrl_layout = QVBoxLayout(ctrl_card)
        ctrl_layout.setContentsMargins(16, 14, 16, 14)
        ctrl_layout.setSpacing(10)

        row1 = QHBoxLayout()
        row1.setSpacing(8)

        lbl_scope = QLabel("Scan Scope:")
        lbl_scope.setObjectName("MetricSubtext")
        row1.addWidget(lbl_scope)

        self.scope_combo = QComboBox()
        self.scope_combo.setMinimumWidth(200)
        row1.addWidget(self.scope_combo)

        self.btn_browse = QPushButton("Browse Folder...")
        self.btn_browse.setObjectName("SecondaryButton")
        self.btn_browse.clicked.connect(self._browse_custom_folder)
        row1.addWidget(self.btn_browse)

        lbl_min = QLabel("Min Size:")
        lbl_min.setObjectName("MetricSubtext")
        row1.addWidget(lbl_min)

        self.min_size_combo = QComboBox()
        for label, bval in (
            ("4 KiB", 4096),
            ("64 KiB", 65536),
            ("1 MiB", 1024 * 1024),
            ("10 MiB", 10 * 1024 * 1024),
            ("100 MiB", 100 * 1024 * 1024),
        ):
            self.min_size_combo.addItem(label, bval)
        self.min_size_combo.setCurrentIndex(1)  # 64 KiB balances speed & thoroughness
        row1.addWidget(self.min_size_combo)

        row1.addStretch()

        self.btn_scan = QPushButton("Find Duplicates")
        self.btn_scan.setObjectName("PrimaryButton")
        self.btn_scan.clicked.connect(self._start_scan)
        row1.addWidget(self.btn_scan)

        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.setObjectName("SecondaryButton")
        self.btn_cancel.clicked.connect(self._cancel_active)
        self.btn_cancel.hide()
        row1.addWidget(self.btn_cancel)
        ctrl_layout.addLayout(row1)

        # Selection presets & filter row
        row2 = QHBoxLayout()
        row2.setSpacing(8)
        self.search_edit = QLineEdit()
        self.search_edit.setPlaceholderText("Filter duplicate groups by name, path, or SHA-256...")
        self.search_edit.textChanged.connect(self._populate_tree)
        row2.addWidget(self.search_edit, 1)

        self.btn_keep_oldest = QPushButton("Keep Oldest")
        self.btn_keep_oldest.setObjectName("SecondaryButton")
        self.btn_keep_oldest.setToolTip(
            "Keep oldest modified copy per group and mark newer duplicates"
        )
        self.btn_keep_oldest.clicked.connect(self._preset_keep_oldest)
        row2.addWidget(self.btn_keep_oldest)

        self.btn_keep_newest = QPushButton("Keep Newest")
        self.btn_keep_newest.setObjectName("SecondaryButton")
        self.btn_keep_newest.setToolTip(
            "Keep newest modified copy per group and mark older duplicates"
        )
        self.btn_keep_newest.clicked.connect(self._preset_keep_newest)
        row2.addWidget(self.btn_keep_newest)

        self.btn_keep_shortest = QPushButton("Keep Shortest Path")
        self.btn_keep_shortest.setObjectName("SecondaryButton")
        self.btn_keep_shortest.clicked.connect(self._preset_keep_shortest)
        row2.addWidget(self.btn_keep_shortest)

        self.btn_keep_all = QPushButton("Keep All")
        self.btn_keep_all.setObjectName("SecondaryButton")
        self.btn_keep_all.clicked.connect(self._preset_keep_all)
        row2.addWidget(self.btn_keep_all)

        ctrl_layout.addLayout(row2)
        layout.addWidget(ctrl_card)

        # ── KPI Strip ──────────────────────────────────────────────────
        kpi_row = QHBoxLayout()
        kpi_row.setSpacing(10)
        self.kpi_groups = KpiStatTile("DUPLICATE GROUPS", "0")
        self.kpi_copies = KpiStatTile("TOTAL COPIES", "0")
        self.kpi_reclaimable = KpiStatTile("RECLAIMABLE", "0 B")
        self.kpi_marked = KpiStatTile("MARKED TO REMOVE", "0 B")
        for tile in (self.kpi_groups, self.kpi_copies, self.kpi_reclaimable, self.kpi_marked):
            kpi_row.addWidget(tile)
        layout.addLayout(kpi_row)

        # ── Guardrail & Status Row ─────────────────────────────────────
        st_row = QHBoxLayout()
        st_row.setSpacing(10)
        self.status_label = QLabel(
            "Scan uses Size -> Partial Hash -> Full SHA-256 while ignoring hardlinks."
        )
        self.status_label.setObjectName("StatusLabel")
        st_row.addWidget(self.status_label, 1)

        self.guard_badge = QLabel("Safe: >= 1 copy kept per group")
        self.guard_badge.setObjectName("BadgeGreen")
        st_row.addWidget(self.guard_badge)
        layout.addLayout(st_row)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 0)
        self.progress_bar.setFixedHeight(4)
        self.progress_bar.hide()
        layout.addWidget(self.progress_bar)

        # ── Grouped Tree Widget ────────────────────────────────────────
        self.tree = QTreeWidget()
        self.tree.setColumnCount(5)
        self.tree.setHeaderLabels(
            ["Group / Copy Action", "Location & Copies", "Size", "Modified", "SHA-256 / Role"]
        )
        hdr_view = self.tree.header()
        hdr_view.setSectionResizeMode(0, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(1, QHeaderView.Stretch)
        hdr_view.setSectionResizeMode(2, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(3, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(4, QHeaderView.Interactive)
        self.tree.setColumnWidth(0, 220)
        self.tree.setColumnWidth(2, 95)
        self.tree.setColumnWidth(3, 130)
        self.tree.setColumnWidth(4, 170)
        self.tree.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tree.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.tree.setAlternatingRowColors(True)
        self.tree.setMinimumHeight(240)
        self.tree.itemChanged.connect(self._on_tree_item_changed)
        layout.addWidget(self.tree, 1)

        # ── Footer Action Bar ──────────────────────────────────────────
        self.action_frame = QFrame()
        self.action_frame.setObjectName("Card")
        act = QHBoxLayout(self.action_frame)
        act.setContentsMargins(14, 10, 14, 10)
        act.setSpacing(8)

        self.btn_keep_only_selected = QPushButton("Keep Selected Copy Only")
        self.btn_keep_only_selected.setObjectName("SecondaryButton")
        self.btn_keep_only_selected.setToolTip(
            "Keep the highlighted copy and mark its duplicates for removal"
        )
        self.btn_keep_only_selected.clicked.connect(self._keep_selected_copy_only)
        act.addWidget(self.btn_keep_only_selected)

        self.btn_open_folder = QPushButton("Open Folder")
        self.btn_open_folder.setObjectName("SecondaryButton")
        self.btn_open_folder.clicked.connect(self._open_selected_folder)
        act.addWidget(self.btn_open_folder)

        act.addStretch()

        self.delete_mode_combo = QComboBox()
        self.delete_mode_combo.addItem("Move to Recycle Bin / Trash", JcDeleteMode.TRASH)
        self.delete_mode_combo.addItem("Permanent Delete", JcDeleteMode.PERMANENT)
        act.addWidget(self.delete_mode_combo)

        self.summary_label = QLabel("0 copies marked (0 B)")
        self.summary_label.setStyleSheet("font-weight: 700; font-size: 13px;")
        act.addWidget(self.summary_label)

        self.btn_dry_run = QPushButton("Dry Run")
        self.btn_dry_run.setObjectName("SecondaryButton")
        self.btn_dry_run.clicked.connect(lambda: self._confirm_and_clean(is_dry_run=True))
        act.addWidget(self.btn_dry_run)

        self.btn_clean = QPushButton("Clean Selected Duplicates")
        self.btn_clean.setObjectName("DangerButton")
        self.btn_clean.clicked.connect(lambda: self._confirm_and_clean(is_dry_run=False))
        act.addWidget(self.btn_clean)

        self.action_frame.setEnabled(False)
        layout.addWidget(self.action_frame)

    @Slot()
    def refresh_scopes(self) -> None:
        """Populate drive / folder scopes from mounted volumes."""
        populate_volume_scope_combo(self.scope_combo, self.service, self._custom_folder)

    @Slot()
    def _browse_custom_folder(self) -> None:
        folder = QFileDialog.getExistingDirectory(self, "Choose Folder to Scan for Duplicates")
        if not folder:
            return
        self._custom_folder = folder
        self.refresh_scopes()

    def _is_busy(self) -> bool:
        return any(
            w is not None and w.isRunning() for w in (self._scan_worker, self._clean_worker)
        )

    @Slot()
    def _start_scan(self) -> None:
        if self._shutting_down or self._is_busy():
            return
        roots = self.scope_combo.currentData()
        min_bytes = int(self.min_size_combo.currentData() or 65536)
        self._set_busy(True, "Grouping sizes and computing SHA-256 fingerprints\u2026")
        self._scan_worker = DuplicateScanWorker(
            service=self.service,
            roots=roots,
            min_size_bytes=min_bytes,
            parent=self,
        )
        self._scan_worker.progress.connect(self._on_progress)
        self._scan_worker.finished_scan.connect(self._on_scan_finished)
        self._scan_worker.failed.connect(self._on_op_failed)
        self._scan_worker.start()

    @Slot(object, object, str)
    def _on_progress(self, files: int, total_bytes: int, current_path: str) -> None:
        short = current_path[-52:] if len(current_path) > 52 else current_path
        self.status_label.setText(
            f"Analyzing ({files:,} files, {format_bytes(total_bytes)}): {short}"
        )

    @Slot(object)
    def _on_scan_finished(self, result: JcDuplicateScanResult) -> None:
        self._set_busy(False)
        self._scan_result = result
        self._selection = DuplicateSelectionModel(result, auto_select_suggested=False)

        self.kpi_groups.set_value(f"{result.total_duplicate_groups:,}")
        self.kpi_copies.set_value(f"{result.total_duplicate_files:,}")
        self.kpi_reclaimable.set_value(format_bytes(result.total_reclaimable_bytes))

        self._populate_tree()
        has_groups = self._selection.total_group_count > 0
        self.action_frame.setEnabled(has_groups)
        msg = (
            f"Found {result.total_duplicate_groups:,} duplicate group(s) "
            f"({format_bytes(result.total_reclaimable_bytes)} reclaimable) "
            f"in {result.duration_ms} ms."
        )
        if result.was_cancelled:
            msg += " (Cancelled)"
        self.status_label.setText(msg)

    def _theme_keep_del_colors(self) -> tuple[QColor, QColor]:
        keep_color = (
            _COLOR_KEEP_LIGHT if self._theme_name.lower() == "light" else _COLOR_KEEP_DARK
        )
        return _COLOR_DELETE, keep_color

    def _populate_tree(self) -> None:
        query = self.search_edit.text().strip().lower()
        groups = self._selection.groups
        del_color, keep_color = self._theme_keep_del_colors()

        bold_font = QFont()
        bold_font.setBold(True)

        self.tree.setUpdatesEnabled(False)
        self.tree.blockSignals(True)
        try:
            self.tree.clear()
            for grp in groups:
                if query:
                    matched_grp = query in grp.sha256_hex.lower() or any(
                        query in it.file_name.lower() or query in it.full_path.lower()
                        for it in grp.items
                    )
                    if not matched_grp:
                        continue

                rep_name = grp.items[0].file_name if grp.items else f"Group #{grp.group_id}"
                reclaim_str = format_bytes(grp.max_reclaimable_bytes)
                parent_item = SortableTreeItem([
                    f"Group #{grp.group_id}: {rep_name}",
                    f"{grp.copy_count} copies \u2022 {reclaim_str} reclaimable",
                    format_bytes(grp.size_bytes),
                    grp.category,
                    f"sha256:{grp.sha256_hex[:12]}\u2026",
                ])
                parent_item.setFlags(Qt.ItemIsEnabled | Qt.ItemIsSelectable)
                for col in range(5):
                    parent_item.setFont(col, bold_font)
                parent_item.setData(2, SORT_ROLE, grp.size_bytes)

                for it in grp.items:
                    child = SortableTreeItem([
                        "",
                        it.parent_dir,
                        format_bytes(it.size_bytes),
                        format_mtime_ms(it.last_modified_ms),
                        "",
                    ])
                    child.setFlags(Qt.ItemIsUserCheckable | Qt.ItemIsEnabled | Qt.ItemIsSelectable)
                    child.setData(0, DATA_ROLE, it)
                    marked = self._selection.is_marked_delete(it.full_path)
                    self._apply_copy_row_state(child, it, marked, del_color, keep_color)
                    parent_item.addChild(child)

                self.tree.addTopLevelItem(parent_item)
                parent_item.setExpanded(True)
        finally:
            self.tree.blockSignals(False)
            self.tree.setUpdatesEnabled(True)
        self._update_summary()

    def _apply_copy_row_state(
        self,
        item: QTreeWidgetItem,
        payload: JcDuplicateItem,
        marked: bool,
        del_color: QColor | None = None,
        keep_color: QColor | None = None,
    ) -> None:
        if del_color is None or keep_color is None:
            del_color, keep_color = self._theme_keep_del_colors()
        role_txt = (
            "Delete Copy"
            if marked
            else ("Keep (Oldest)" if payload.suggested_keep else "Keep Copy")
        )
        if payload.is_locked:
            role_txt += " [Locked]"

        item.setCheckState(0, Qt.Checked if marked else Qt.Unchecked)
        item.setText(0, f"{'Delete' if marked else 'Keep'}: {payload.file_name}")
        item.setText(4, role_txt)
        color = del_color if marked else keep_color
        item.setForeground(0, color)
        item.setForeground(4, color)

    def _sync_tree_checks_from_model(self) -> None:
        """Update existing tree copy states in-place without resetting scroll or expansion."""
        del_color, keep_color = self._theme_keep_del_colors()
        self.tree.setUpdatesEnabled(False)
        self.tree.blockSignals(True)
        try:
            for i in range(self.tree.topLevelItemCount()):
                parent = self.tree.topLevelItem(i)
                for j in range(parent.childCount()):
                    child = parent.child(j)
                    payload = child.data(0, DATA_ROLE)
                    if isinstance(payload, JcDuplicateItem):
                        self._apply_copy_row_state(
                            child,
                            payload,
                            self._selection.is_marked_delete(payload.full_path),
                            del_color,
                            keep_color,
                        )
        finally:
            self.tree.blockSignals(False)
            self.tree.setUpdatesEnabled(True)
        self._update_summary()

    @Slot(QTreeWidgetItem, int)
    def _on_tree_item_changed(self, item: QTreeWidgetItem, column: int) -> None:
        if column != 0:
            return
        payload = item.data(0, DATA_ROLE)
        if not isinstance(payload, JcDuplicateItem):
            return
        marked = item.checkState(0) == Qt.Checked
        self._selection.set_file_action(payload.full_path, delete=marked)

        self.tree.blockSignals(True)
        try:
            self._apply_copy_row_state(item, payload, marked)
        finally:
            self.tree.blockSignals(False)
        self._update_summary()

    def _update_summary(self) -> None:
        cnt = self._selection.selected_count()
        total = self._selection.selected_bytes()
        bad_groups = self._selection.groups_deleting_all_copies()

        self.summary_label.setText(f"{cnt} copies marked ({format_bytes(total)})")
        self.kpi_marked.set_value(format_bytes(total), f"{cnt} copies")

        prev_badge = self.guard_badge.objectName()
        new_badge = "BadgeRed" if bad_groups else "BadgeGreen"
        if bad_groups:
            self.guard_badge.setText(
                f"Warning: All copies marked in {len(bad_groups)} group(s)"
            )
        else:
            self.guard_badge.setText("Safe: >= 1 copy kept per group")
        if prev_badge != new_badge:
            self.guard_badge.setObjectName(new_badge)
            self.guard_badge.style().unpolish(self.guard_badge)
            self.guard_badge.style().polish(self.guard_badge)

        has_sel = cnt > 0
        self.btn_clean.setEnabled(has_sel)
        self.btn_dry_run.setEnabled(has_sel)

    @Slot()
    def _preset_keep_oldest(self) -> None:
        self._selection.apply_keep_oldest()
        self._sync_tree_checks_from_model()

    @Slot()
    def _preset_keep_newest(self) -> None:
        self._selection.apply_keep_newest()
        self._sync_tree_checks_from_model()

    @Slot()
    def _preset_keep_shortest(self) -> None:
        self._selection.apply_keep_shortest_path()
        self._sync_tree_checks_from_model()

    @Slot()
    def _preset_keep_all(self) -> None:
        self._selection.clear_all()
        self._sync_tree_checks_from_model()

    @Slot()
    def _keep_selected_copy_only(self) -> None:
        cur = self.tree.currentItem()
        payload = cur.data(0, DATA_ROLE) if cur else None
        if not isinstance(payload, JcDuplicateItem):
            QMessageBox.information(
                self, "Select a Copy", "Select an individual duplicate file copy first."
            )
            return
        self._selection.set_group_keep_only(payload.group_id, payload.full_path)
        self._sync_tree_checks_from_model()

    @Slot()
    def _open_selected_folder(self) -> None:
        cur = self.tree.currentItem()
        payload = cur.data(0, DATA_ROLE) if cur else None
        if isinstance(payload, JcDuplicateItem):
            open_containing_folder(payload.full_path)

    def _confirm_and_clean(self, is_dry_run: bool) -> None:
        if self._shutting_down or self._is_busy():
            return
        selected = self._selection.selected_items()
        if not selected:
            return

        bad_groups = self._selection.groups_deleting_all_copies()
        allow_all = False
        if bad_groups:
            if not is_dry_run:
                res = QMessageBox.warning(
                    self,
                    "All Copies Marked in Group",
                    (
                        f"Every copy in duplicate group(s) {', '.join(map(str, bad_groups))} "
                        "is marked for deletion.\n\n"
                        "Cancel now to review your selection, or Yes to permanently/trash-remove "
                        "ALL copies in those group(s)."
                    ),
                    QMessageBox.Yes | QMessageBox.Cancel,
                    QMessageBox.Cancel,
                )
                if res != QMessageBox.Yes:
                    return
                allow_all = True
            else:
                allow_all = True

        mode = self.delete_mode_combo.currentData()
        if not isinstance(mode, JcDeleteMode):
            mode = JcDeleteMode.TRASH

        total = sum(it.size_bytes for it in selected)
        verb = (
            "move to Recycle Bin / Trash"
            if mode == JcDeleteMode.TRASH
            else "PERMANENTLY delete (cannot be undone)"
        )
        if not confirm_cleanup_action(
            self,
            "Confirm Duplicate Cleanup",
            (
                f"Are you sure you want to {verb} {len(selected)} duplicate copy(ies) "
                f"({format_bytes(total)})?"
            ),
            is_dry_run=is_dry_run,
        ):
            return

        busy_msg = (
            "Simulating duplicate cleanup\u2026"
            if is_dry_run
            else "Cleaning duplicate copies\u2026"
        )
        self._set_busy(True, busy_msg)
        self._clean_worker = DuplicateCleanWorker(
            service=self.service,
            selection=self._selection,
            confirmed=True,
            selected_items=selected,
            delete_mode=mode,
            is_dry_run=is_dry_run,
            allow_delete_all_copies=allow_all,
            parent=self,
        )
        self._clean_worker.finished_clean.connect(self._on_clean_finished)
        self._clean_worker.failed.connect(self._on_op_failed)
        self._clean_worker.start()

    @Slot(object)
    def _on_clean_finished(self, report: JcCleanupReport) -> None:
        self._set_busy(False)
        is_dry = bool(self._clean_worker and self._clean_worker.is_dry_run)
        moved_trash = bool(
            self._clean_worker and self._clean_worker.delete_mode == JcDeleteMode.TRASH
        )
        show_cleanup_report(self, report, is_dry_run=is_dry, moved_to_trash=moved_trash)
        self.status_label.setText(f"Done \u2014 {report.actual_deleted_display} freed")
        self.cleanup_completed.emit(report)
        if not is_dry and not self._shutting_down:
            QTimer.singleShot(50, self._rescan_after_clean)

    def _rescan_after_clean(self) -> None:
        if self._shutting_down or self._is_busy():
            return
        self._start_scan()

    @Slot(str)
    def _on_op_failed(self, error_msg: str) -> None:
        self._set_busy(False)
        if "duplicate group(s)" in error_msg.lower():
            QMessageBox.warning(self, "Duplicate Selection Guard", error_msg)
        else:
            QMessageBox.critical(self, "Duplicate Cleanup Error", error_msg)
        self.status_label.setText(f"Stopped: {error_msg}")

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()
        self.status_label.setText("Cancelling\u2026")

    def _set_busy(self, busy: bool, status_text: str | None = None) -> None:
        self.btn_scan.setEnabled(not busy)
        self.btn_browse.setEnabled(not busy)
        self.scope_combo.setEnabled(not busy)
        self.min_size_combo.setEnabled(not busy)
        self.action_frame.setEnabled(not busy and self._selection.total_group_count > 0)
        self.btn_cancel.setVisible(busy)
        self.progress_bar.setVisible(busy)
        if status_text:
            self.status_label.setText(status_text)

    def set_theme(self, theme_name: str) -> None:
        """Apply active theme tint colors to all icons and copy status indicators."""
        self._theme_name = theme_name
        is_light = theme_name.lower() == "light"
        fg = "#2c2a26" if is_light else "#e8e6e3"
        self.btn_scan.setIcon(load_themed_svg_icon("duplicates.svg", 16, "#ffffff"))
        self.btn_clean.setIcon(load_themed_svg_icon("trash.svg", 16, "#ffffff"))
        self.btn_browse.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))
        self.btn_cancel.setIcon(load_themed_svg_icon("stop-circle.svg", 15, fg))
        self.btn_open_folder.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))
        self.btn_keep_only_selected.setIcon(load_themed_svg_icon("shield-check.svg", 15, fg))
        if self.tree.topLevelItemCount() > 0:
            self._sync_tree_checks_from_model()

    def shutdown(self) -> None:
        """Cancel and wait for active workers cleanly."""
        self._shutting_down = True
        self.service.cancel()
        for worker in (self._scan_worker, self._clean_worker):
            if worker is not None and worker.isRunning():
                worker.wait(3000)
