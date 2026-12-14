"""Deep Cleanup tab: multi-target system, cache, browser, and Recycle Bin cleanup."""

from __future__ import annotations

from junkscleaner.native.types import (
    JcCleanupReport,
    JcDeepCleanupItem,
    JcDeepScanResult,
    JcDeepTargetInfo,
    JcDeleteMode,
    JcRiskLevel,
    format_bytes,
)
from junkscleaner.resources.assets import load_themed_svg_icon
from junkscleaner.services.disk_space import DiskSpaceService
from junkscleaner.views.disk_space_tabs.disk_space_widgets import (
    DATA_ROLE,
    SORT_ROLE,
    SortableTableItem,
    confirm_cleanup_action,
    open_containing_folder,
    show_cleanup_report,
)
from junkscleaner.workers.disk_space_worker import DeepCleanWorker, DeepScanWorker
from PySide6.QtCore import Qt, QTimer, Signal, Slot
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)


class _TargetToggleCard(QFrame):
    """Selectable Deep Cleanup target card displaying risk, admin, and status hints."""

    toggled = Signal()

    def __init__(self, target: JcDeepTargetInfo, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.target = target
        self.setObjectName("OptionCard")

        layout = QVBoxLayout(self)
        layout.setContentsMargins(12, 10, 12, 10)
        layout.setSpacing(4)

        top = QHBoxLayout()
        top.setSpacing(8)
        self.checkbox = QCheckBox(target.display_name)
        self.checkbox.setChecked(target.default_enabled and target.is_available)
        self.checkbox.stateChanged.connect(lambda _s: self.toggled.emit())
        top.addWidget(self.checkbox)
        top.addStretch()

        if target.requires_admin:
            badge_adm = QLabel("Admin")
            badge_adm.setObjectName("BadgeAmber")
            top.addWidget(badge_adm)

        if target.is_browser_target and target.browser_is_running:
            badge_run = QLabel("Browser Open")
            badge_run.setObjectName("BadgeBlue")
            badge_run.setToolTip("Running browsers are skipped safely; closed profiles still scan.")
            top.addWidget(badge_run)
        elif not target.is_available:
            badge_na = QLabel("Empty / N/A")
            badge_na.setObjectName("BadgeMuted")
            top.addWidget(badge_na)
        elif target.risk_level == JcRiskLevel.MEDIUM:
            badge_med = QLabel("Opt-In")
            badge_med.setObjectName("BadgeAmber")
            top.addWidget(badge_med)
        else:
            badge_low = QLabel("Safe")
            badge_low.setObjectName("BadgeGreen")
            top.addWidget(badge_low)

        layout.addLayout(top)

        desc = QLabel(target.description)
        desc.setObjectName("MetricSubtext")
        desc.setWordWrap(True)
        layout.addWidget(desc)


class DeepCleanupTab(QWidget):
    """Interactive multi-target Deep Cleanup view."""

    cleanup_completed = Signal(object)  # Emits JcCleanupReport

    def __init__(self, service: DiskSpaceService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._theme_name = "dark"
        self._targets: list[JcDeepTargetInfo] = []
        self._target_cards: list[_TargetToggleCard] = []
        self._scan_result: JcDeepScanResult | None = None
        self._scan_worker: DeepScanWorker | None = None
        self._clean_worker: DeepCleanWorker | None = None
        self._shutting_down = False

        self._setup_ui()
        self.refresh_targets()
        self.set_theme("dark")

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(12)

        # ── Category cards container ───────────────────────────────────
        cat_card = QFrame()
        cat_card.setObjectName("Card")
        cat_layout = QVBoxLayout(cat_card)
        cat_layout.setContentsMargins(16, 14, 16, 14)
        cat_layout.setSpacing(10)

        hdr = QHBoxLayout()
        hdr.setSpacing(8)
        title = QLabel("Cleanup Categories")
        title.setObjectName("SectionTitle")
        hdr.addWidget(title)
        hdr.addStretch()

        self.btn_safe_defaults = QPushButton("Safe Defaults")
        self.btn_safe_defaults.setObjectName("SecondaryButton")
        self.btn_safe_defaults.clicked.connect(self._select_safe_defaults)
        hdr.addWidget(self.btn_safe_defaults)

        self.btn_refresh_targets = QPushButton("Refresh")
        self.btn_refresh_targets.setObjectName("SecondaryButton")
        self.btn_refresh_targets.clicked.connect(self.refresh_targets)
        hdr.addWidget(self.btn_refresh_targets)

        self.btn_scan = QPushButton("Scan Deep Junk")
        self.btn_scan.setObjectName("PrimaryButton")
        self.btn_scan.clicked.connect(self._start_scan)
        hdr.addWidget(self.btn_scan)

        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.setObjectName("SecondaryButton")
        self.btn_cancel.clicked.connect(self._cancel_active)
        self.btn_cancel.hide()
        hdr.addWidget(self.btn_cancel)
        cat_layout.addLayout(hdr)

        self._targets_grid = QGridLayout()
        self._targets_grid.setSpacing(8)
        self._targets_grid.setColumnStretch(0, 1)
        self._targets_grid.setColumnStretch(1, 1)
        cat_layout.addLayout(self._targets_grid)
        layout.addWidget(cat_card)

        # ── Status & progress ──────────────────────────────────────────
        status_row = QHBoxLayout()
        status_row.setSpacing(10)
        self.status_label = QLabel(
            "Select categories and click Scan Deep Junk to preview candidates."
        )
        self.status_label.setObjectName("StatusLabel")
        status_row.addWidget(self.status_label, 1)
        layout.addLayout(status_row)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 0)
        self.progress_bar.setFixedHeight(4)
        self.progress_bar.hide()
        layout.addWidget(self.progress_bar)

        # ── Preview table ──────────────────────────────────────────────
        self.table = QTableWidget()
        self.table.setColumnCount(6)
        self.table.setHorizontalHeaderLabels(
            ["Item", "Category", "Path", "Size", "Risk", "Status"]
        )
        hdr_view = self.table.horizontalHeader()
        hdr_view.setSectionResizeMode(0, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(1, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(2, QHeaderView.Stretch)
        hdr_view.setSectionResizeMode(3, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(4, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(5, QHeaderView.Interactive)
        self.table.setColumnWidth(0, 190)
        self.table.setColumnWidth(1, 140)
        self.table.setColumnWidth(3, 95)
        self.table.setColumnWidth(4, 80)
        self.table.setColumnWidth(5, 80)
        self.table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.table.setAlternatingRowColors(True)
        self.table.setSortingEnabled(True)
        self.table.verticalHeader().setVisible(False)
        self.table.setMinimumHeight(220)
        self.table.itemChanged.connect(self._on_table_item_changed)
        layout.addWidget(self.table, 1)

        # ── Action bar ─────────────────────────────────────────────────
        self.action_frame = QFrame()
        self.action_frame.setObjectName("Card")
        act = QHBoxLayout(self.action_frame)
        act.setContentsMargins(14, 10, 14, 10)
        act.setSpacing(8)

        self.btn_select_all = QPushButton("Select All")
        self.btn_select_all.setObjectName("SecondaryButton")
        self.btn_select_all.clicked.connect(self._select_all_rows)
        act.addWidget(self.btn_select_all)

        self.btn_deselect_all = QPushButton("Deselect All")
        self.btn_deselect_all.setObjectName("SecondaryButton")
        self.btn_deselect_all.clicked.connect(self._deselect_all_rows)
        act.addWidget(self.btn_deselect_all)

        self.btn_open_folder = QPushButton("Open Folder")
        self.btn_open_folder.setObjectName("SecondaryButton")
        self.btn_open_folder.clicked.connect(self._open_selected_folder)
        act.addWidget(self.btn_open_folder)

        act.addStretch()

        self.delete_mode_combo = QComboBox()
        self.delete_mode_combo.addItem("Permanent Delete", JcDeleteMode.PERMANENT)
        self.delete_mode_combo.addItem("Move to Recycle Bin / Trash", JcDeleteMode.TRASH)
        act.addWidget(self.delete_mode_combo)

        self.summary_label = QLabel("0 items selected (0 B)")
        self.summary_label.setStyleSheet("font-weight: 700; font-size: 13px;")
        act.addWidget(self.summary_label)

        self.btn_dry_run = QPushButton("Dry Run")
        self.btn_dry_run.setObjectName("SecondaryButton")
        self.btn_dry_run.clicked.connect(lambda: self._confirm_and_clean(is_dry_run=True))
        act.addWidget(self.btn_dry_run)

        self.btn_clean = QPushButton("Clean Selected")
        self.btn_clean.setObjectName("DangerButton")
        self.btn_clean.clicked.connect(lambda: self._confirm_and_clean(is_dry_run=False))
        act.addWidget(self.btn_clean)

        self.action_frame.setEnabled(False)
        layout.addWidget(self.action_frame)

    @Slot()
    def refresh_targets(self) -> None:
        """Reload available Deep Cleanup categories and browser lock status."""
        while self._targets_grid.count():
            item = self._targets_grid.takeAt(0)
            if item.widget():
                item.widget().deleteLater()
        self._target_cards.clear()

        try:
            self._targets = self.service.get_deep_targets()
        except Exception as exc:
            self.status_label.setText(f"Unable to load Deep Cleanup targets: {exc}")
            return

        for idx, tgt in enumerate(self._targets):
            card = _TargetToggleCard(tgt)
            self._target_cards.append(card)
            self._targets_grid.addWidget(card, idx // 2, idx % 2)

    @Slot()
    def _select_safe_defaults(self) -> None:
        for card in self._target_cards:
            card.checkbox.setChecked(card.target.default_enabled and card.target.is_available)

    def _selected_target_ids(self) -> list[str]:
        return [
            card.target.target_id
            for card in self._target_cards
            if card.checkbox.isChecked()
        ]

    def _is_busy(self) -> bool:
        return any(
            w is not None and w.isRunning() for w in (self._scan_worker, self._clean_worker)
        )

    @Slot()
    def _start_scan(self) -> None:
        if self._shutting_down or self._is_busy():
            return
        target_ids = self._selected_target_ids()
        if not target_ids:
            QMessageBox.information(
                self, "No Categories Selected", "Select at least one Deep Cleanup category first."
            )
            return

        self._set_busy(True, "Scanning selected junk & cache targets\u2026")
        self._scan_worker = DeepScanWorker(
            service=self.service,
            target_ids=target_ids,
            include_browser_caches="browser_cache" in target_ids,
            include_recycle_bin="recycle_bin" in target_ids,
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
            f"Scanning ({files} items, {format_bytes(total_bytes)}): {short}"
        )

    @Slot(object)
    def _on_scan_finished(self, result: JcDeepScanResult) -> None:
        self._set_busy(False)
        self._scan_result = result

        was_sorting = self.table.isSortingEnabled()
        self.table.setUpdatesEnabled(False)
        self.table.blockSignals(True)
        self.table.setSortingEnabled(False)
        try:
            self.table.setRowCount(len(result.items))

            for row, item in enumerate(result.items):
                name_it = QTableWidgetItem(item.display_name)
                name_it.setFlags(Qt.ItemIsUserCheckable | Qt.ItemIsEnabled | Qt.ItemIsSelectable)
                name_it.setCheckState(Qt.Checked if not item.is_locked else Qt.Unchecked)
                name_it.setData(DATA_ROLE, item)
                self.table.setItem(row, 0, name_it)

                self.table.setItem(row, 1, QTableWidgetItem(item.category))
                self.table.setItem(row, 2, QTableWidgetItem(item.full_path))

                size_it = SortableTableItem(format_bytes(item.size_bytes))
                size_it.setData(SORT_ROLE, item.size_bytes)
                size_it.setTextAlignment(Qt.AlignRight | Qt.AlignVCenter)
                self.table.setItem(row, 3, size_it)

                self.table.setItem(row, 4, QTableWidgetItem(item.risk_level.name))
                status_txt = "Locked" if item.is_locked else "Ready"
                self.table.setItem(row, 5, QTableWidgetItem(status_txt))
        finally:
            self.table.setSortingEnabled(was_sorting)
            self.table.blockSignals(False)
            self.table.setUpdatesEnabled(True)

        cnt = len(result.items)
        msg = (
            f"Found {cnt} candidates ({format_bytes(result.total_estimated_bytes)}) "
            f"in {result.duration_ms} ms"
        )
        if result.was_cancelled:
            msg += " — Scan cancelled"
        if result.skipped_locked_count > 0:
            msg += f" ({result.skipped_locked_count} locked in use)"
        self.status_label.setText(msg)
        self.action_frame.setEnabled(cnt > 0)
        self._update_summary()

    @Slot(str)
    def _on_op_failed(self, error_msg: str) -> None:
        self._set_busy(False)
        self.status_label.setText(f"Operation failed: {error_msg}")
        QMessageBox.critical(self, "Deep Cleanup Error", error_msg)

    def _get_checked_items(self) -> list[JcDeepCleanupItem]:
        selected: list[JcDeepCleanupItem] = []
        for row in range(self.table.rowCount()):
            it = self.table.item(row, 0)
            if it and it.checkState() == Qt.Checked:
                payload = it.data(DATA_ROLE)
                if isinstance(payload, JcDeepCleanupItem):
                    selected.append(payload)
        return selected

    def _update_summary(self) -> None:
        count = 0
        total = 0
        for row in range(self.table.rowCount()):
            it = self.table.item(row, 0)
            if it and it.checkState() == Qt.Checked:
                payload = it.data(DATA_ROLE)
                if isinstance(payload, JcDeepCleanupItem):
                    count += 1
                    total += payload.size_bytes
        self.summary_label.setText(f"{count} items selected ({format_bytes(total)})")
        has_sel = count > 0
        self.btn_clean.setEnabled(has_sel)
        self.btn_dry_run.setEnabled(has_sel)

    @Slot(QTableWidgetItem)
    def _on_table_item_changed(self, item: QTableWidgetItem) -> None:
        if item.column() == 0:
            self._update_summary()

    def _set_all_row_checks(self, state: Qt.CheckState) -> None:
        self.table.setUpdatesEnabled(False)
        self.table.blockSignals(True)
        try:
            for row in range(self.table.rowCount()):
                it = self.table.item(row, 0)
                if it:
                    it.setCheckState(state)
        finally:
            self.table.blockSignals(False)
            self.table.setUpdatesEnabled(True)
        self._update_summary()

    @Slot()
    def _select_all_rows(self) -> None:
        self._set_all_row_checks(Qt.Checked)

    @Slot()
    def _deselect_all_rows(self) -> None:
        self._set_all_row_checks(Qt.Unchecked)

    @Slot()
    def _open_selected_folder(self) -> None:
        row = self.table.currentRow()
        if row < 0:
            return
        it = self.table.item(row, 0)
        payload = it.data(DATA_ROLE) if it else None
        if isinstance(payload, JcDeepCleanupItem) and not payload.is_virtual_recycle_bin:
            open_containing_folder(payload.full_path)

    def _confirm_and_clean(self, is_dry_run: bool) -> None:
        if self._shutting_down or self._is_busy():
            return
        selected = self._get_checked_items()
        if not selected:
            return
        mode = self.delete_mode_combo.currentData()
        if not isinstance(mode, JcDeleteMode):
            mode = JcDeleteMode.PERMANENT

        total = sum(x.size_bytes for x in selected)
        verb = "move to Recycle Bin / Trash" if mode == JcDeleteMode.TRASH else "permanently delete"
        if not confirm_cleanup_action(
            self,
            "Confirm Deep Cleanup",
            (
                f"Are you sure you want to {verb} {len(selected)} junk item(s) "
                f"({format_bytes(total)})?"
            ),
            is_dry_run=is_dry_run,
        ):
            return

        busy_msg = (
            "Simulating cleanup\u2026" if is_dry_run else "Cleaning selected items\u2026"
        )
        self._set_busy(True, busy_msg)
        self._clean_worker = DeepCleanWorker(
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
        self.status_label.setText(f"Done \u2014 {report.actual_deleted_display} freed")
        self.cleanup_completed.emit(report)
        if not is_dry and not self._shutting_down:
            QTimer.singleShot(50, self._rescan_after_clean)

    def _rescan_after_clean(self) -> None:
        if self._shutting_down or self._is_busy():
            return
        if self._selected_target_ids():
            self._start_scan()

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()
        self.status_label.setText("Cancelling\u2026")

    def _set_busy(self, busy: bool, status_text: str | None = None) -> None:
        self.btn_scan.setEnabled(not busy)
        self.btn_refresh_targets.setEnabled(not busy)
        self.btn_safe_defaults.setEnabled(not busy)
        self.action_frame.setEnabled(not busy and self.table.rowCount() > 0)
        self.btn_cancel.setVisible(busy)
        self.progress_bar.setVisible(busy)
        if status_text:
            self.status_label.setText(status_text)

    def set_theme(self, theme_name: str) -> None:
        """Apply active theme tint colors to all vector icons."""
        self._theme_name = theme_name
        is_light = theme_name.lower() == "light"
        fg = "#2c2a26" if is_light else "#e8e6e3"
        self.btn_scan.setIcon(load_themed_svg_icon("broom.svg", 16, "#ffffff"))
        self.btn_clean.setIcon(load_themed_svg_icon("trash.svg", 16, "#ffffff"))
        self.btn_refresh_targets.setIcon(load_themed_svg_icon("refresh.svg", 15, fg))
        self.btn_cancel.setIcon(load_themed_svg_icon("stop-circle.svg", 15, fg))
        self.btn_open_folder.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))

    def shutdown(self) -> None:
        """Cancel and wait for active background workers before closing."""
        self._shutting_down = True
        self.service.cancel()
        for worker in (self._scan_worker, self._clean_worker):
            if worker is not None and worker.isRunning():
                worker.wait(3000)
