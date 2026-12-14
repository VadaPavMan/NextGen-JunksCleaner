"""Large File Cleanup tab: whole-PC/folder scan and manual keep/delete workflow."""

from __future__ import annotations

from junkscleaner.native.types import (
    JcCleanupReport,
    JcDeleteMode,
    JcLargeFileItem,
    JcLargeFileScanResult,
    format_bytes,
)
from junkscleaner.resources.assets import load_themed_svg_icon
from junkscleaner.services.disk_space import DiskSpaceService, LargeFileSelectionModel
from junkscleaner.views.disk_space_tabs.disk_space_widgets import (
    DATA_ROLE,
    SORT_ROLE,
    KpiStatTile,
    SortableTableItem,
    confirm_cleanup_action,
    format_mtime_ms,
    open_containing_folder,
    populate_volume_scope_combo,
    show_cleanup_report,
)
from junkscleaner.workers.disk_space_worker import LargeFileCleanWorker, LargeFileScanWorker
from PySide6.QtCore import Qt, QTimer, Signal, Slot
from PySide6.QtGui import QColor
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
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)

_COLOR_DELETE = QColor("#c0392b")
_COLOR_KEEP_LIGHT = QColor("#1e8449")
_COLOR_KEEP_DARK = QColor("#2ecc71")


class LargeFilesTab(QWidget):
    """Interactive Large File finder & manual Keep/Delete workflow."""

    cleanup_completed = Signal(object)  # Emits JcCleanupReport

    def __init__(self, service: DiskSpaceService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._theme_name = "dark"
        self._custom_folder: str = ""
        self._scan_result: JcLargeFileScanResult | None = None
        self._selection = LargeFileSelectionModel([])
        self._scan_worker: LargeFileScanWorker | None = None
        self._clean_worker: LargeFileCleanWorker | None = None
        self._shutting_down = False

        self._setup_ui()
        self.refresh_scopes()
        self.set_theme("dark")

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(12)

        # ── Filter & Scan Toolbar ──────────────────────────────────────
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
        for label, bytes_val in (
            ("10 MB", 10 * 1024 * 1024),
            ("50 MB", 50 * 1024 * 1024),
            ("100 MB", 100 * 1024 * 1024),
            ("250 MB", 250 * 1024 * 1024),
            ("500 MB", 500 * 1024 * 1024),
            ("1 GB", 1024 * 1024 * 1024),
            ("5 GB", 5 * 1024 * 1024 * 1024),
        ):
            self.min_size_combo.addItem(label, bytes_val)
        self.min_size_combo.setCurrentIndex(2)  # 100 MB default
        row1.addWidget(self.min_size_combo)

        row1.addStretch()

        self.btn_scan = QPushButton("Scan Large Files")
        self.btn_scan.setObjectName("PrimaryButton")
        self.btn_scan.clicked.connect(self._start_scan)
        row1.addWidget(self.btn_scan)

        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.setObjectName("SecondaryButton")
        self.btn_cancel.clicked.connect(self._cancel_active)
        self.btn_cancel.hide()
        row1.addWidget(self.btn_cancel)
        ctrl_layout.addLayout(row1)

        row2 = QHBoxLayout()
        row2.setSpacing(8)
        self.search_edit = QLineEdit()
        self.search_edit.setPlaceholderText("Filter large files by name or folder path...")
        self.search_edit.textChanged.connect(self._populate_table)
        row2.addWidget(self.search_edit, 1)

        lbl_cat = QLabel("Type:")
        lbl_cat.setObjectName("MetricSubtext")
        row2.addWidget(lbl_cat)

        self.category_combo = QComboBox()
        self.category_combo.addItem("All Types", "")
        for cat in (
            "Videos",
            "Archives & Images",
            "Apps & Installers",
            "Photos & Graphics",
            "Documents",
            "Audio",
            "Temp & Logs",
            "Other",
        ):
            self.category_combo.addItem(cat, cat)
        self.category_combo.currentIndexChanged.connect(self._populate_table)
        row2.addWidget(self.category_combo)

        ctrl_layout.addLayout(row2)
        layout.addWidget(ctrl_card)

        # ── KPI Strip ──────────────────────────────────────────────────
        kpi_row = QHBoxLayout()
        kpi_row.setSpacing(10)
        self.kpi_scanned = KpiStatTile("FILES SCANNED", "--")
        self.kpi_found = KpiStatTile("LARGE FILES", "0")
        self.kpi_total_size = KpiStatTile("TOTAL LARGE SIZE", "0 B")
        self.kpi_marked = KpiStatTile("MARKED TO REMOVE", "0 B", "All kept by default")
        for tile in (self.kpi_scanned, self.kpi_found, self.kpi_total_size, self.kpi_marked):
            kpi_row.addWidget(tile)
        layout.addLayout(kpi_row)

        # ── Status & Progress ──────────────────────────────────────────
        self.status_label = QLabel(
            "All discovered large files remain KEPT until you manually mark them for cleanup."
        )
        self.status_label.setObjectName("StatusLabel")
        layout.addWidget(self.status_label)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 0)
        self.progress_bar.setFixedHeight(4)
        self.progress_bar.hide()
        layout.addWidget(self.progress_bar)

        # ── Results Table ──────────────────────────────────────────────
        self.table = QTableWidget()
        self.table.setColumnCount(7)
        self.table.setHorizontalHeaderLabels(
            ["Decision", "File Name", "Folder", "Type", "Size", "Modified", "Status"]
        )
        hdr_view = self.table.horizontalHeader()
        hdr_view.setSectionResizeMode(0, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(1, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(2, QHeaderView.Stretch)
        hdr_view.setSectionResizeMode(3, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(4, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(5, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(6, QHeaderView.Interactive)
        self.table.setColumnWidth(0, 110)
        self.table.setColumnWidth(1, 190)
        self.table.setColumnWidth(3, 95)
        self.table.setColumnWidth(4, 95)
        self.table.setColumnWidth(5, 125)
        self.table.setColumnWidth(6, 80)
        self.table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.table.setAlternatingRowColors(True)
        self.table.setSortingEnabled(True)
        self.table.verticalHeader().setVisible(False)
        self.table.setMinimumHeight(240)
        self.table.itemChanged.connect(self._on_item_changed)
        layout.addWidget(self.table, 1)

        # ── Action Footer ──────────────────────────────────────────────
        self.action_frame = QFrame()
        self.action_frame.setObjectName("Card")
        act = QHBoxLayout(self.action_frame)
        act.setContentsMargins(14, 10, 14, 10)
        act.setSpacing(8)

        self.btn_keep_all = QPushButton("Keep All")
        self.btn_keep_all.setObjectName("SecondaryButton")
        self.btn_keep_all.clicked.connect(self._keep_all)
        act.addWidget(self.btn_keep_all)

        self.btn_open_folder = QPushButton("Open Folder")
        self.btn_open_folder.setObjectName("SecondaryButton")
        self.btn_open_folder.clicked.connect(self._open_selected_folder)
        act.addWidget(self.btn_open_folder)

        act.addStretch()

        self.delete_mode_combo = QComboBox()
        self.delete_mode_combo.addItem("Move to Recycle Bin / Trash", JcDeleteMode.TRASH)
        self.delete_mode_combo.addItem("Permanent Delete", JcDeleteMode.PERMANENT)
        act.addWidget(self.delete_mode_combo)

        self.summary_label = QLabel("0 files marked (0 B)")
        self.summary_label.setStyleSheet("font-weight: 700; font-size: 13px;")
        act.addWidget(self.summary_label)

        self.btn_dry_run = QPushButton("Dry Run")
        self.btn_dry_run.setObjectName("SecondaryButton")
        self.btn_dry_run.clicked.connect(lambda: self._confirm_and_clean(is_dry_run=True))
        act.addWidget(self.btn_dry_run)

        self.btn_clean = QPushButton("Remove Selected")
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
        folder = QFileDialog.getExistingDirectory(self, "Choose Folder to Scan for Large Files")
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
        min_bytes = int(self.min_size_combo.currentData() or (100 * 1024 * 1024))
        self._set_busy(True, "Scanning for large files (protected OS folders skipped)\u2026")
        self._scan_worker = LargeFileScanWorker(
            service=self.service,
            roots=roots,
            min_size_bytes=min_bytes,
            max_results=500,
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
            f"Scanned {files:,} files ({format_bytes(total_bytes)}): {short}"
        )

    @Slot(object)
    def _on_scan_finished(self, result: JcLargeFileScanResult) -> None:
        self._set_busy(False)
        self._scan_result = result
        self._selection = LargeFileSelectionModel(result.items)

        self.kpi_scanned.set_value(f"{result.total_files_scanned:,}")
        shown = len(result.items)
        matched = result.total_matched_count
        sub_found = f"Top {shown} shown" if matched > shown else "All matches shown"
        self.kpi_found.set_value(f"{matched:,}", sub_found if matched else "")
        self.kpi_total_size.set_value(format_bytes(result.total_matched_bytes))

        self._populate_table()
        self.action_frame.setEnabled(shown > 0)
        status = (
            f"Found {matched:,} large files ({format_bytes(result.total_matched_bytes)}) "
            f"in {result.duration_ms} ms \u2014 all kept until marked."
        )
        if result.was_cancelled:
            status += " (Cancelled)"
        self.status_label.setText(status)

    def _populate_table(self) -> None:
        items = self._selection.items
        query = self.search_edit.text().strip().lower()
        cat_filter = str(self.category_combo.currentData() or "")

        filtered = [
            it
            for it in items
            if (not cat_filter or it.category == cat_filter)
            and (
                not query
                or query in it.file_name.lower()
                or query in it.parent_dir.lower()
            )
        ]

        is_light = self._theme_name.lower() == "light"
        del_color = _COLOR_DELETE
        keep_color = _COLOR_KEEP_LIGHT if is_light else _COLOR_KEEP_DARK

        was_sorting = self.table.isSortingEnabled()
        self.table.setUpdatesEnabled(False)
        self.table.blockSignals(True)
        self.table.setSortingEnabled(False)
        try:
            self.table.setRowCount(len(filtered))

            for row, it in enumerate(filtered):
                marked_del = self._selection.is_marked_delete(it.full_path)
                dec_item = QTableWidgetItem("Delete" if marked_del else "Keep")
                dec_item.setFlags(Qt.ItemIsUserCheckable | Qt.ItemIsEnabled | Qt.ItemIsSelectable)
                dec_item.setCheckState(Qt.Checked if marked_del else Qt.Unchecked)
                dec_item.setData(DATA_ROLE, it)
                dec_item.setForeground(del_color if marked_del else keep_color)
                self.table.setItem(row, 0, dec_item)

                self.table.setItem(row, 1, QTableWidgetItem(it.file_name))
                self.table.setItem(row, 2, QTableWidgetItem(it.parent_dir))
                self.table.setItem(row, 3, QTableWidgetItem(it.category))

                size_item = SortableTableItem(format_bytes(it.size_bytes))
                size_item.setData(SORT_ROLE, it.size_bytes)
                size_item.setTextAlignment(Qt.AlignRight | Qt.AlignVCenter)
                self.table.setItem(row, 4, size_item)

                mod_item = SortableTableItem(format_mtime_ms(it.last_modified_ms))
                mod_item.setData(SORT_ROLE, it.last_modified_ms)
                self.table.setItem(row, 5, mod_item)

                if it.is_locked:
                    st_text = "Locked"
                elif it.is_read_only:
                    st_text = "Read-Only"
                else:
                    st_text = "Ready"
                self.table.setItem(row, 6, QTableWidgetItem(st_text))
        finally:
            self.table.setSortingEnabled(was_sorting)
            self.table.blockSignals(False)
            self.table.setUpdatesEnabled(True)
        self._update_summary()

    @Slot(QTableWidgetItem)
    def _on_item_changed(self, item: QTableWidgetItem) -> None:
        if item.column() != 0:
            return
        payload = item.data(DATA_ROLE)
        if not isinstance(payload, JcLargeFileItem):
            return
        marked = item.checkState() == Qt.Checked
        self._selection.set_delete(payload.full_path, marked)
        is_light = self._theme_name.lower() == "light"
        self.table.blockSignals(True)
        try:
            item.setText("Delete" if marked else "Keep")
            item.setForeground(
                _COLOR_DELETE
                if marked
                else (_COLOR_KEEP_LIGHT if is_light else _COLOR_KEEP_DARK)
            )
        finally:
            self.table.blockSignals(False)
        self._update_summary()

    def _update_summary(self) -> None:
        cnt = self._selection.selected_count()
        total = self._selection.selected_bytes()
        kept_cnt = max(0, self._selection.total_count - cnt)
        self.summary_label.setText(f"{cnt} marked to remove ({format_bytes(total)})")
        self.kpi_marked.set_value(format_bytes(total), f"{cnt} remove · {kept_cnt} keep")
        has_sel = cnt > 0
        self.btn_clean.setEnabled(has_sel)
        self.btn_dry_run.setEnabled(has_sel)

    @Slot()
    def _keep_all(self) -> None:
        self._selection.clear_all()
        self._populate_table()

    @Slot()
    def _open_selected_folder(self) -> None:
        row = self.table.currentRow()
        if row < 0:
            return
        it = self.table.item(row, 0)
        payload = it.data(DATA_ROLE) if it else None
        if isinstance(payload, JcLargeFileItem):
            open_containing_folder(payload.full_path)

    def _confirm_and_clean(self, is_dry_run: bool) -> None:
        if self._shutting_down or self._is_busy():
            return
        selected = self._selection.selected_items()
        if not selected:
            return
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
            "Confirm Large File Removal",
            (
                f"Are you sure you want to {verb} {len(selected)} selected file(s) "
                f"({format_bytes(total)})?"
            ),
            is_dry_run=is_dry_run,
        ):
            return

        busy_msg = (
            "Simulating removal\u2026" if is_dry_run else "Removing selected large files\u2026"
        )
        self._set_busy(True, busy_msg)
        self._clean_worker = LargeFileCleanWorker(
            service=self.service,
            items=selected,
            confirmed=True,
            delete_mode=mode,
            is_dry_run=is_dry_run,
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
        self.status_label.setText(f"Completed \u2014 {report.actual_deleted_display} reclaimed")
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
        self.status_label.setText(f"Error: {error_msg}")
        QMessageBox.critical(self, "Large File Error", error_msg)

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()
        self.status_label.setText("Cancelling\u2026")

    def _set_busy(self, busy: bool, status_text: str | None = None) -> None:
        self.btn_scan.setEnabled(not busy)
        self.btn_browse.setEnabled(not busy)
        self.scope_combo.setEnabled(not busy)
        self.min_size_combo.setEnabled(not busy)
        self.action_frame.setEnabled(not busy and self._selection.total_count > 0)
        self.btn_cancel.setVisible(busy)
        self.progress_bar.setVisible(busy)
        if status_text:
            self.status_label.setText(status_text)

    def _sync_row_theme_colors(self) -> None:
        is_light = self._theme_name.lower() == "light"
        del_color = _COLOR_DELETE
        keep_color = _COLOR_KEEP_LIGHT if is_light else _COLOR_KEEP_DARK
        self.table.setUpdatesEnabled(False)
        self.table.blockSignals(True)
        try:
            for row in range(self.table.rowCount()):
                it = self.table.item(row, 0)
                if it:
                    marked = it.checkState() == Qt.Checked
                    it.setForeground(del_color if marked else keep_color)
        finally:
            self.table.blockSignals(False)
            self.table.setUpdatesEnabled(True)

    def set_theme(self, theme_name: str) -> None:
        """Update icons and Keep/Delete text colors cleanly for Dark or Light mode."""
        self._theme_name = theme_name
        is_light = theme_name.lower() == "light"
        fg = "#2c2a26" if is_light else "#e8e6e3"
        self.btn_scan.setIcon(load_themed_svg_icon("file-large.svg", 16, "#ffffff"))
        self.btn_clean.setIcon(load_themed_svg_icon("trash.svg", 16, "#ffffff"))
        self.btn_browse.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))
        self.btn_cancel.setIcon(load_themed_svg_icon("stop-circle.svg", 15, fg))
        self.btn_keep_all.setIcon(load_themed_svg_icon("shield-check.svg", 15, fg))
        self.btn_open_folder.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))
        if self.table.rowCount() > 0:
            self._sync_row_theme_colors()

    def shutdown(self) -> None:
        """Cancel and wait for active workers before window shutdown."""
        self._shutting_down = True
        self.service.cancel()
        for worker in (self._scan_worker, self._clean_worker):
            if worker is not None and worker.isRunning():
                worker.wait(3000)
