"""Disk Space Analysis tab: mounted volume cards, directory tree, and category breakdown."""

from __future__ import annotations

from junkscleaner.native.types import (
    JcSpaceAnalysisResult,
    JcSpaceNode,
    JcVolumeInfo,
    format_bytes,
)
from junkscleaner.resources.assets import load_themed_svg_icon
from junkscleaner.services.disk_space import DiskSpaceService
from junkscleaner.views.disk_space_tabs.disk_space_widgets import (
    CATEGORY_COLORS,
    DATA_ROLE,
    SORT_ROLE,
    KpiStatTile,
    SortableTreeItem,
    StorageCategoryBar,
    open_containing_folder,
)
from junkscleaner.workers.disk_space_worker import DiskSpaceAnalysisWorker
from PySide6.QtCore import Qt, Slot
from PySide6.QtGui import QColor
from PySide6.QtWidgets import (
    QAbstractItemView,
    QButtonGroup,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QTreeWidget,
    QVBoxLayout,
    QWidget,
)


class SpaceAnalysisTab(QWidget):
    """Interactive Disk Space Analysis dashboard & hierarchical tree explorer."""

    def __init__(self, service: DiskSpaceService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._theme_name = "dark"
        self._volumes: list[JcVolumeInfo] = []
        self._drive_buttons: dict[str, QPushButton] = {}
        self._selected_root: str = ""
        self._analysis_result: JcSpaceAnalysisResult | None = None
        self._worker: DiskSpaceAnalysisWorker | None = None
        self._shutting_down = False

        self._setup_ui()
        self.refresh_volumes()
        self.set_theme("dark")

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(12)

        # ── Volumes & Target Selector Card ─────────────────────────────
        ctrl_card = QFrame()
        ctrl_card.setObjectName("Card")
        ctrl_layout = QVBoxLayout(ctrl_card)
        ctrl_layout.setContentsMargins(16, 14, 16, 14)
        ctrl_layout.setSpacing(10)

        top_hdr = QHBoxLayout()
        top_hdr.setSpacing(8)
        title = QLabel("Volumes & Analysis Target")
        title.setObjectName("SectionTitle")
        top_hdr.addWidget(title)
        top_hdr.addStretch()

        self.btn_refresh_vols = QPushButton("Refresh Drives")
        self.btn_refresh_vols.setObjectName("SecondaryButton")
        self.btn_refresh_vols.clicked.connect(self.refresh_volumes)
        top_hdr.addWidget(self.btn_refresh_vols)

        self.btn_browse = QPushButton("Analyze Folder...")
        self.btn_browse.setObjectName("SecondaryButton")
        self.btn_browse.clicked.connect(self._browse_folder)
        top_hdr.addWidget(self.btn_browse)

        lbl_depth = QLabel("Depth:")
        lbl_depth.setObjectName("MetricSubtext")
        top_hdr.addWidget(lbl_depth)

        self.depth_combo = QComboBox()
        for d in (2, 3, 4, 5):
            self.depth_combo.addItem(f"{d} levels", d)
        self.depth_combo.setCurrentIndex(1)  # 3 levels default
        top_hdr.addWidget(self.depth_combo)

        self.cb_skip_os = QCheckBox("Skip Protected OS Subtrees")
        self.cb_skip_os.setChecked(True)
        top_hdr.addWidget(self.cb_skip_os)

        self.btn_analyze = QPushButton("Analyze Space")
        self.btn_analyze.setObjectName("PrimaryButton")
        self.btn_analyze.clicked.connect(self._start_analysis)
        top_hdr.addWidget(self.btn_analyze)

        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.setObjectName("SecondaryButton")
        self.btn_cancel.clicked.connect(self._cancel_active)
        self.btn_cancel.hide()
        top_hdr.addWidget(self.btn_cancel)
        ctrl_layout.addLayout(top_hdr)

        self.drive_group = QButtonGroup(self)
        self.drive_group.setExclusive(True)
        self.volumes_row = QHBoxLayout()
        self.volumes_row.setSpacing(8)
        ctrl_layout.addLayout(self.volumes_row)

        self.lbl_target_path = QLabel("Target: Primary System Drive")
        self.lbl_target_path.setObjectName("MetricSubtext")
        ctrl_layout.addWidget(self.lbl_target_path)

        layout.addWidget(ctrl_card)

        # ── KPI Strip ──────────────────────────────────────────────────
        kpi_row = QHBoxLayout()
        kpi_row.setSpacing(10)
        self.kpi_scanned = KpiStatTile("SCANNED DATA", "--")
        self.kpi_files = KpiStatTile("FILES SCANNED", "0")
        self.kpi_dirs = KpiStatTile("FOLDERS", "0")
        self.kpi_skipped = KpiStatTile("SKIPPED LINKS / LOCKED", "0")
        for tile in (self.kpi_scanned, self.kpi_files, self.kpi_dirs, self.kpi_skipped):
            kpi_row.addWidget(tile)
        layout.addLayout(kpi_row)

        # ── Category Breakdown Card ────────────────────────────────────
        cat_card = QFrame()
        cat_card.setObjectName("Card")
        cat_layout = QVBoxLayout(cat_card)
        cat_layout.setContentsMargins(16, 12, 16, 12)
        cat_layout.setSpacing(8)

        cat_hdr = QLabel("Storage by File Type")
        cat_hdr.setObjectName("CardTitle")
        cat_layout.addWidget(cat_hdr)

        self.category_bar = StorageCategoryBar()
        cat_layout.addWidget(self.category_bar)

        self.legend_row = QHBoxLayout()
        self.legend_row.setSpacing(12)
        self.legend_empty = QLabel(
            "Run Analyze Space to inspect folder & category storage distribution."
        )
        self.legend_empty.setObjectName("MetricSubtext")
        self.legend_row.addWidget(self.legend_empty)
        self.legend_row.addStretch()
        cat_layout.addLayout(self.legend_row)
        layout.addWidget(cat_card)

        # ── Status & Progress ──────────────────────────────────────────
        self.status_label = QLabel("Select a drive or folder and click Analyze Space.")
        self.status_label.setObjectName("StatusLabel")
        layout.addWidget(self.status_label)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 0)
        self.progress_bar.setFixedHeight(4)
        self.progress_bar.hide()
        layout.addWidget(self.progress_bar)

        # ── Directory Tree Explorer ────────────────────────────────────
        self.tree = QTreeWidget()
        self.tree.setColumnCount(6)
        self.tree.setHeaderLabels(
            ["Folder / Item", "Size", "% of Root", "Files", "Subfolders", "Access"]
        )
        hdr_view = self.tree.header()
        hdr_view.setSectionResizeMode(0, QHeaderView.Stretch)
        hdr_view.setSectionResizeMode(1, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(2, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(3, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(4, QHeaderView.Interactive)
        hdr_view.setSectionResizeMode(5, QHeaderView.Interactive)
        self.tree.setColumnWidth(1, 105)
        self.tree.setColumnWidth(2, 85)
        self.tree.setColumnWidth(3, 85)
        self.tree.setColumnWidth(4, 95)
        self.tree.setColumnWidth(5, 95)
        self.tree.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tree.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.tree.setAlternatingRowColors(True)
        self.tree.setSortingEnabled(True)
        self.tree.sortByColumn(1, Qt.DescendingOrder)
        self.tree.setMinimumHeight(230)
        self.tree.itemDoubleClicked.connect(self._on_tree_double_clicked)
        layout.addWidget(self.tree, 1)

        # ── Bottom Utility Row ─────────────────────────────────────────
        footer = QHBoxLayout()
        footer.addStretch()
        self.btn_open_folder = QPushButton("Open Selected Folder")
        self.btn_open_folder.setObjectName("SecondaryButton")
        self.btn_open_folder.clicked.connect(self._open_selected_item)
        footer.addWidget(self.btn_open_folder)
        layout.addLayout(footer)

    @Slot()
    def refresh_volumes(self) -> None:
        """Reload fixed local drives into interactive selector cards."""
        while self.volumes_row.count():
            it = self.volumes_row.takeAt(0)
            if it.widget():
                btn = it.widget()
                if isinstance(btn, QPushButton):
                    self.drive_group.removeButton(btn)
                btn.deleteLater()
        self._drive_buttons.clear()

        try:
            self._volumes = self.service.list_volumes()
        except Exception:
            self._volumes = []

        default_mp = ""
        for vol in self._volumes:
            used_pct = (
                round((vol.used_bytes / float(vol.total_bytes)) * 100.0)
                if vol.total_bytes > 0
                else 0
            )
            title_lbl = vol.volume_label or vol.mount_point
            fs_lbl = vol.filesystem_type or "Disk"
            text = (
                f"{vol.mount_point}  ({title_lbl})\n"
                f"{format_bytes(vol.available_bytes)} free / {format_bytes(vol.total_bytes)} "
                f"\u2022 {used_pct}% used \u2022 {fs_lbl}"
            )
            btn = QPushButton(text)
            btn.setObjectName("DriveCardBtn")
            btn.setCheckable(True)
            btn.clicked.connect(lambda _=False, mp=vol.mount_point: self._select_drive_root(mp))
            self.drive_group.addButton(btn)
            self.volumes_row.addWidget(btn, 1)
            self._drive_buttons[vol.mount_point] = btn

            if not default_mp or vol.is_system_drive:
                default_mp = vol.mount_point

        if not self._selected_root and default_mp:
            self._select_drive_root(default_mp)
        elif self._selected_root in self._drive_buttons:
            self._drive_buttons[self._selected_root].setChecked(True)

        self._apply_drive_icons()

    def _select_drive_root(self, root_path: str) -> None:
        self._selected_root = root_path
        self.lbl_target_path.setText(f"Target: {root_path}")
        if root_path in self._drive_buttons:
            self._drive_buttons[root_path].setChecked(True)

    @Slot()
    def _browse_folder(self) -> None:
        folder = QFileDialog.getExistingDirectory(self, "Choose Folder for Disk Space Analysis")
        if not folder:
            return
        self._selected_root = folder
        self.lbl_target_path.setText(f"Target Folder: {folder}")
        # Clear checked drive buttons since a custom folder is chosen
        self.drive_group.setExclusive(False)
        for btn in self._drive_buttons.values():
            btn.setChecked(False)
        self.drive_group.setExclusive(True)
        self._start_analysis()

    def _is_busy(self) -> bool:
        return self._worker is not None and self._worker.isRunning()

    @Slot()
    def _start_analysis(self) -> None:
        if self._shutting_down or self._is_busy():
            return
        max_depth = int(self.depth_combo.currentData() or 3)
        skip_os = self.cb_skip_os.isChecked()
        root = self._selected_root or None

        self._set_busy(True, f"Analyzing disk space under {root or 'system drive'}\u2026")
        self._worker = DiskSpaceAnalysisWorker(
            service=self.service,
            root_path=root,
            max_depth=max_depth,
            max_nodes=400,
            skip_os_protected_subtrees=skip_os,
            parent=self,
        )
        self._worker.progress.connect(self._on_progress)
        self._worker.finished_analysis.connect(self._on_analysis_finished)
        self._worker.failed.connect(self._on_failed)
        self._worker.start()

    @Slot(object, object, str)
    def _on_progress(self, files: int, total_bytes: int, current_path: str) -> None:
        short = current_path[-52:] if len(current_path) > 52 else current_path
        self.status_label.setText(
            f"Scanning {files:,} files ({format_bytes(total_bytes)}): {short}"
        )

    @Slot(object)
    def _on_analysis_finished(self, result: JcSpaceAnalysisResult) -> None:
        self._set_busy(False)
        self._analysis_result = result
        self._selected_root = result.root_path
        self.lbl_target_path.setText(f"Target: {result.root_path}")

        self.kpi_scanned.set_value(
            format_bytes(result.total_scanned_bytes),
            (
                f"Vol free: {format_bytes(result.volume_available_bytes)}"
                if result.volume_total_bytes > 0
                else ""
            ),
        )
        self.kpi_files.set_value(f"{result.total_files_scanned:,}")
        self.kpi_dirs.set_value(f"{result.total_dirs_scanned:,}")
        self.kpi_skipped.set_value(f"{result.skipped_count:,}")

        self._update_categories_ui(result)
        self._populate_tree(result)

        status = (
            f"Analyzed {format_bytes(result.total_scanned_bytes)} across "
            f"{result.total_files_scanned:,} files in {result.duration_ms} ms."
        )
        if result.was_cancelled:
            status += " (Cancelled)"
        self.status_label.setText(status)

    def _update_categories_ui(self, result: JcSpaceAnalysisResult) -> None:
        self.category_bar.set_categories(result.categories)
        while self.legend_row.count():
            it = self.legend_row.takeAt(0)
            if it.widget():
                it.widget().deleteLater()

        if not result.categories:
            lbl = QLabel("No files found inside selected root.")
            lbl.setObjectName("MetricSubtext")
            self.legend_row.addWidget(lbl)
            self.legend_row.addStretch()
            return

        for cat in result.categories[:6]:
            color = CATEGORY_COLORS.get(cat.category, "#7f8c8d")
            cat_pct = f"{cat.percent_of_scanned:.0f}%"
            dot = QLabel(f"\u25cf {cat.category}: {format_bytes(cat.size_bytes)} ({cat_pct})")
            dot.setStyleSheet(f"color: {color}; font-size: 12px; font-weight: 700;")
            self.legend_row.addWidget(dot)
        self.legend_row.addStretch()

    def _populate_tree(self, result: JcSpaceAnalysisResult) -> None:
        was_sorting = self.tree.isSortingEnabled()
        self.tree.setUpdatesEnabled(False)
        self.tree.blockSignals(True)
        self.tree.setSortingEnabled(False)
        try:
            self.tree.clear()

            is_light = self._theme_name.lower() == "light"
            muted_col = QColor("#7a766e" if is_light else "#8a8784")
            prot_col = QColor("#d35400" if is_light else "#e67e22")

            # Index items by normalized full_path so nested folders link cleanly to parents
            item_map: dict[str, SortableTreeItem] = {}
            # Ensure depth ordering parent -> child before attaching
            ordered_nodes = sorted(result.nodes, key=lambda n: (n.depth, -n.size_bytes))

            for node in ordered_nodes:
                if node.is_protected:
                    access_str = "Protected OS"
                elif node.is_directory:
                    access_str = "Folder"
                else:
                    access_str = "File"
                tree_item = SortableTreeItem([
                    node.name or node.full_path,
                    format_bytes(node.size_bytes),
                    f"{node.percent_of_root:.1f}%",
                    f"{node.file_count:,}",
                    f"{node.dir_count:,}" if node.is_directory else "--",
                    access_str,
                ])
                tree_item.setData(0, DATA_ROLE, node)
                tree_item.setData(1, SORT_ROLE, node.size_bytes)
                tree_item.setData(2, SORT_ROLE, node.percent_of_root)
                tree_item.setData(3, SORT_ROLE, node.file_count)
                tree_item.setData(4, SORT_ROLE, node.dir_count)
                tree_item.setTextAlignment(1, Qt.AlignRight | Qt.AlignVCenter)
                tree_item.setTextAlignment(2, Qt.AlignRight | Qt.AlignVCenter)
                tree_item.setTextAlignment(3, Qt.AlignRight | Qt.AlignVCenter)
                tree_item.setTextAlignment(4, Qt.AlignRight | Qt.AlignVCenter)

                if node.is_protected:
                    tree_item.setForeground(5, prot_col)
                elif not node.is_directory:
                    tree_item.setForeground(5, muted_col)

                parent_widget = item_map.get(node.parent_path.rstrip("/\\").lower())
                if parent_widget is not None:
                    parent_widget.addChild(tree_item)
                else:
                    self.tree.addTopLevelItem(tree_item)

                if node.is_directory:
                    item_map[node.full_path.rstrip("/\\").lower()] = tree_item

            self.tree.header().setSortIndicator(1, Qt.DescendingOrder)
            self.tree.setSortingEnabled(was_sorting)
            if not was_sorting:
                self.tree.sortItems(1, Qt.DescendingOrder)
        finally:
            self.tree.blockSignals(False)
            self.tree.setUpdatesEnabled(True)

    @Slot(str)
    def _on_failed(self, error_msg: str) -> None:
        self._set_busy(False)
        self.status_label.setText(f"Analysis failed: {error_msg}")
        QMessageBox.critical(self, "Disk Space Analysis Error", error_msg)

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()
        self.status_label.setText("Cancelling analysis\u2026")

    def _on_tree_double_clicked(self, item: object, _col: int) -> None:
        if hasattr(item, "data"):
            payload = item.data(0, DATA_ROLE)
            if isinstance(payload, JcSpaceNode):
                open_containing_folder(payload.full_path)

    @Slot()
    def _open_selected_item(self) -> None:
        cur = self.tree.currentItem()
        if cur is None:
            return
        payload = cur.data(0, DATA_ROLE)
        if isinstance(payload, JcSpaceNode):
            open_containing_folder(payload.full_path)

    def _set_busy(self, busy: bool, status_text: str | None = None) -> None:
        self.btn_analyze.setEnabled(not busy)
        self.btn_browse.setEnabled(not busy)
        self.btn_refresh_vols.setEnabled(not busy)
        self.depth_combo.setEnabled(not busy)
        self.cb_skip_os.setEnabled(not busy)
        for btn in self._drive_buttons.values():
            btn.setEnabled(not busy)
        self.btn_cancel.setVisible(busy)
        self.progress_bar.setVisible(busy)
        if status_text:
            self.status_label.setText(status_text)

    def _apply_drive_icons(self) -> None:
        is_light = self._theme_name.lower() == "light"
        fg = "#2c2a26" if is_light else "#e8e6e3"
        for btn in self._drive_buttons.values():
            btn.setIcon(load_themed_svg_icon("disk.svg", 18, fg))

    def set_theme(self, theme_name: str) -> None:
        """Apply theme matching icons and storage bar colors across Dark & Light mode."""
        self._theme_name = theme_name
        is_light = theme_name.lower() == "light"
        fg = "#2c2a26" if is_light else "#e8e6e3"

        self.category_bar.set_theme(not is_light)
        self.btn_analyze.setIcon(load_themed_svg_icon("pie-chart.svg", 16, "#ffffff"))
        self.btn_browse.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))
        self.btn_refresh_vols.setIcon(load_themed_svg_icon("refresh.svg", 15, fg))
        self.btn_cancel.setIcon(load_themed_svg_icon("stop-circle.svg", 15, fg))
        self.btn_open_folder.setIcon(load_themed_svg_icon("folder-open.svg", 15, fg))
        self._apply_drive_icons()
        if self._analysis_result is not None and self.tree.topLevelItemCount() > 0:
            self._populate_tree(self._analysis_result)

    def shutdown(self) -> None:
        """Cancel and wait for active analysis thread before shutdown."""
        self._shutting_down = True
        self.service.cancel()
        if self._worker is not None and self._worker.isRunning():
            self._worker.wait(3000)
