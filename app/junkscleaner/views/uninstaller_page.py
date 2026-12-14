"""Application Uninstaller and safe file/registry leftover cleanup view."""

from pathlib import Path

from junkscleaner.native.types import (
    JcAppIcon,
    JcAppListResult,
    JcCleanupReport,
    JcInstalledApp,
    JcLeftoverCategory,
    JcLeftoverItem,
    JcLeftoverScanResult,
    JcRegHive,
    JcRegistryLeftoverItem,
    JcRegistryScanResult,
    JcUninstallResult,
    format_bytes,
)
from junkscleaner.resources.assets import get_asset_path
from junkscleaner.services.uninstaller import UninstallerService
from junkscleaner.views.disk_space_tabs.disk_space_widgets import compare_sort_keys
from junkscleaner.workers.uninstaller_worker import (
    AppEnrichmentWorker,
    AppListWorker,
    LeftoverCleanWorker,
    LeftoverScanWorker,
    RunUninstallWorker,
)
from PySide6.QtCore import QSize, Qt, QUrl, Signal, Slot
from PySide6.QtGui import QDesktopServices, QIcon, QImage, QPixmap, QShowEvent
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QStackedWidget,
    QStyle,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)

_CATEGORY_LABELS = {
    JcLeftoverCategory.INSTALL_DIR: "Install Folder",
    JcLeftoverCategory.APPDATA_LOCAL: "Local AppData",
    JcLeftoverCategory.APPDATA_ROAMING: "Roaming AppData",
    JcLeftoverCategory.PROGRAM_DATA: "ProgramData",
    JcLeftoverCategory.SHORTCUT: "Shortcut (.lnk)",
}

_SORT_KEY_ROLE = Qt.UserRole + 1
_KIND_ROLE = Qt.UserRole + 2
_INDEX_ROLE = Qt.UserRole + 3


class _SortableTableItem(QTableWidgetItem):
    """Table item supporting numeric or case-insensitive custom sort keys."""

    def __lt__(self, other: object) -> bool:
        if not isinstance(other, QTableWidgetItem):
            return False
        return compare_sort_keys(
            self.data(_SORT_KEY_ROLE),
            other.data(_SORT_KEY_ROLE),
            self.text(),
            other.text(),
        )


def _qicon_from_rgba(icon: JcAppIcon) -> QIcon | None:
    if not icon.has_icon or len(icon.rgba_pixels) < icon.width * icon.height * 4:
        return None
    img = QImage(
        icon.rgba_pixels,
        icon.width,
        icon.height,
        icon.width * 4,
        QImage.Format_RGBA8888,
    ).copy()
    return QIcon(QPixmap.fromImage(img))


class UninstallerPage(QWidget):
    """Interactive Application Uninstaller & Leftover File Scanner page."""

    cleanup_completed = Signal(object)  # Emits JcCleanupReport for Activity Log

    def __init__(self, service: UninstallerService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._apps: list[JcInstalledApp] = []
        self._apps_by_id: dict[str, JcInstalledApp] = {}
        self._app_row_items: dict[str, QTableWidgetItem] = {}
        self._items_by_icon_source: dict[str, list[QTableWidgetItem]] = {}
        self._filtered_apps: list[JcInstalledApp] = []
        self._qicons_by_source: dict[str, QIcon] = {}
        self._enriched_sizes: dict[str, int] = {}
        self._active_app: JcInstalledApp | None = None
        self._leftover_result: JcLeftoverScanResult | None = None
        self._reg_leftover_result: JcRegistryScanResult | None = None
        self._last_scan_force = False
        self._initial_load_started = False

        self._list_worker: AppListWorker | None = None
        self._enrich_worker: AppEnrichmentWorker | None = None
        self._uninstall_worker: RunUninstallWorker | None = None
        self._leftover_scan_worker: LeftoverScanWorker | None = None
        self._leftover_clean_worker: LeftoverCleanWorker | None = None

        self._fallback_icon = self._load_fallback_icon("dark")
        self._setup_ui()
        self._apply_support_state()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(28, 24, 28, 24)
        layout.setSpacing(14)

        # Header
        header = QVBoxLayout()
        header.setSpacing(4)
        title = QLabel("Application Uninstaller")
        title.setObjectName("PageTitle")
        header.addWidget(title)

        subtitle = QLabel(
            "Uninstall Win32, MSI, and Store apps, and preview leftover files and "
            "per-app registry traces before removal"
        )
        subtitle.setObjectName("PageSubtitle")
        header.addWidget(subtitle)
        layout.addLayout(header)

        # Progress bar (indeterminate)
        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 0)
        self.progress_bar.setFixedHeight(4)
        self.progress_bar.hide()
        layout.addWidget(self.progress_bar)

        self.inner_stack = QStackedWidget()
        layout.addWidget(self.inner_stack)

        # ── View 0: Installed Applications ──────────────────────────────
        apps_widget = QWidget()
        apps_layout = QVBoxLayout(apps_widget)
        apps_layout.setContentsMargins(0, 0, 0, 0)
        apps_layout.setSpacing(10)

        toolbar = QHBoxLayout()
        toolbar.setSpacing(10)

        self.search_input = QLineEdit()
        self.search_input.setPlaceholderText("Filter applications by name or publisher\u2026")
        self.search_input.setClearButtonEnabled(True)
        self.search_input.textChanged.connect(self._apply_filter)
        toolbar.addWidget(self.search_input, stretch=1)

        self.show_system_cb = QCheckBox("Show system components")
        self.show_system_cb.toggled.connect(lambda _: self.refresh_apps())
        toolbar.addWidget(self.show_system_cb)

        self.refresh_btn = QPushButton("Refresh")
        self.refresh_btn.setObjectName("SecondaryButton")
        self.refresh_btn.clicked.connect(self.refresh_apps)
        toolbar.addWidget(self.refresh_btn)
        apps_layout.addLayout(toolbar)

        self.status_label = QLabel("Open this tab or click Refresh to load installed applications.")
        self.status_label.setObjectName("StatusLabel")
        apps_layout.addWidget(self.status_label)

        self.app_table = QTableWidget()
        self.app_table.setColumnCount(6)
        self.app_table.setHorizontalHeaderLabels(
            ["Application", "Publisher", "Version", "Size", "Type", "Source"]
        )
        self.app_table.setIconSize(QSize(30, 30))
        self.app_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Stretch)
        self.app_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeToContents)
        self.app_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.ResizeToContents)
        self.app_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.ResizeToContents)
        self.app_table.horizontalHeader().setSectionResizeMode(4, QHeaderView.ResizeToContents)
        self.app_table.horizontalHeader().setSectionResizeMode(5, QHeaderView.ResizeToContents)
        self.app_table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.app_table.setSelectionMode(QAbstractItemView.SingleSelection)
        self.app_table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.app_table.setAlternatingRowColors(True)
        self.app_table.verticalHeader().setDefaultSectionSize(40)
        self.app_table.verticalHeader().setVisible(False)
        self.app_table.setSortingEnabled(True)
        self.app_table.itemSelectionChanged.connect(self._on_app_selection_changed)
        apps_layout.addWidget(self.app_table)

        # Action bar for selected app
        self.app_action_frame = QFrame()
        self.app_action_frame.setObjectName("Card")
        action_layout = QHBoxLayout(self.app_action_frame)
        action_layout.setContentsMargins(14, 10, 14, 10)
        action_layout.setSpacing(10)

        self.selected_app_label = QLabel("No application selected")
        self.selected_app_label.setStyleSheet("font-weight: 600;")
        action_layout.addWidget(self.selected_app_label, stretch=1)

        self.quiet_cb = QCheckBox("Silent")
        self.quiet_cb.setToolTip("Use QuietUninstallString when available")
        self.quiet_cb.setEnabled(False)
        action_layout.addWidget(self.quiet_cb)

        self.open_folder_btn = QPushButton("Open Folder")
        self.open_folder_btn.setObjectName("SecondaryButton")
        self.open_folder_btn.clicked.connect(self._open_selected_folder)
        self.open_folder_btn.setEnabled(False)
        action_layout.addWidget(self.open_folder_btn)

        self.scan_leftovers_btn = QPushButton("Scan Leftovers")
        self.scan_leftovers_btn.setObjectName("SecondaryButton")
        self.scan_leftovers_btn.clicked.connect(self._start_leftover_scan_for_selected)
        self.scan_leftovers_btn.setEnabled(False)
        action_layout.addWidget(self.scan_leftovers_btn)

        self.force_remove_btn = QPushButton("Force Remove")
        self.force_remove_btn.setObjectName("SecondaryButton")
        self.force_remove_btn.setToolTip(
            "Bypass native uninstaller and scan files + registry registration directly"
        )
        self.force_remove_btn.clicked.connect(self._start_force_remove_selected)
        self.force_remove_btn.setEnabled(False)
        action_layout.addWidget(self.force_remove_btn)

        self.uninstall_btn = QPushButton("Uninstall")
        self.uninstall_btn.setObjectName("DangerButton")
        self.uninstall_btn.clicked.connect(self._start_uninstall_selected)
        self.uninstall_btn.setEnabled(False)
        action_layout.addWidget(self.uninstall_btn)

        apps_layout.addWidget(self.app_action_frame)
        self.inner_stack.addWidget(apps_widget)

        # ── View 1: Leftover Files Review ──────────────────────────────
        leftover_widget = QWidget()
        lo_layout = QVBoxLayout(leftover_widget)
        lo_layout.setContentsMargins(0, 0, 0, 0)
        lo_layout.setSpacing(10)

        lo_top = QHBoxLayout()
        self.back_to_apps_btn = QPushButton("Back to Applications")
        self.back_to_apps_btn.setObjectName("SecondaryButton")
        self.back_to_apps_btn.clicked.connect(self._show_apps_view)
        lo_top.addWidget(self.back_to_apps_btn)

        self.leftover_header_label = QLabel("Leftover Files")
        self.leftover_header_label.setStyleSheet("font-weight: 700; font-size: 14px;")
        lo_top.addWidget(self.leftover_header_label, stretch=1)
        lo_layout.addLayout(lo_top)

        self.leftover_table = QTableWidget()
        self.leftover_table.setColumnCount(4)
        self.leftover_table.setHorizontalHeaderLabels(
            ["Target Path / Registry Key", "Category", "Size", "Status"]
        )
        self.leftover_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Stretch)
        self.leftover_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeToContents)
        self.leftover_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.ResizeToContents)
        self.leftover_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.ResizeToContents)
        self.leftover_table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.leftover_table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.leftover_table.setAlternatingRowColors(True)
        self.leftover_table.verticalHeader().setVisible(False)
        self.leftover_table.itemChanged.connect(self._on_leftover_item_changed)
        lo_layout.addWidget(self.leftover_table)

        self.lo_action_frame = QFrame()
        self.lo_action_frame.setObjectName("Card")
        lo_action = QHBoxLayout(self.lo_action_frame)
        lo_action.setContentsMargins(14, 10, 14, 10)
        lo_action.setSpacing(8)

        self.lo_select_all_btn = QPushButton("Select All")
        self.lo_select_all_btn.setObjectName("SecondaryButton")
        self.lo_select_all_btn.clicked.connect(self._select_all_leftovers)
        lo_action.addWidget(self.lo_select_all_btn)

        self.lo_deselect_all_btn = QPushButton("Deselect All")
        self.lo_deselect_all_btn.setObjectName("SecondaryButton")
        self.lo_deselect_all_btn.clicked.connect(self._deselect_all_leftovers)
        lo_action.addWidget(self.lo_deselect_all_btn)

        lo_action.addStretch()

        self.lo_summary_label = QLabel("0 items selected (0 B)")
        self.lo_summary_label.setStyleSheet("font-weight: 700;")
        lo_action.addWidget(self.lo_summary_label)

        self.lo_dry_run_btn = QPushButton("Dry Run")
        self.lo_dry_run_btn.setObjectName("SecondaryButton")
        self.lo_dry_run_btn.clicked.connect(lambda: self._confirm_and_clean_leftovers(True))
        lo_action.addWidget(self.lo_dry_run_btn)

        self.lo_delete_btn = QPushButton("Delete Selected")
        self.lo_delete_btn.setObjectName("DangerButton")
        self.lo_delete_btn.clicked.connect(lambda: self._confirm_and_clean_leftovers(False))
        lo_action.addWidget(self.lo_delete_btn)

        self.lo_cancel_btn = QPushButton("Cancel")
        self.lo_cancel_btn.setObjectName("SecondaryButton")
        self.lo_cancel_btn.clicked.connect(self._cancel_active)
        self.lo_cancel_btn.hide()
        lo_action.addWidget(self.lo_cancel_btn)

        lo_layout.addWidget(self.lo_action_frame)
        self.inner_stack.addWidget(leftover_widget)

    def _apply_support_state(self) -> None:
        if not self.service.is_supported():
            self.refresh_btn.setEnabled(False)
            self.show_system_cb.setEnabled(False)
            self.status_label.setText(
                "Application Uninstaller is supported on Windows hosts only."
            )

    def showEvent(self, event: QShowEvent) -> None:
        super().showEvent(event)
        if not self._initial_load_started and self.service.is_supported():
            self._initial_load_started = True
            self.refresh_apps()

    @Slot()
    def refresh_apps(self) -> None:
        """Load installed applications asynchronously."""
        if not self.service.is_supported():
            return
        if self._list_worker and self._list_worker.isRunning():
            return
        self._stop_enrichment()

        self._initial_load_started = True
        self.refresh_btn.setEnabled(False)
        self.uninstall_btn.setEnabled(False)
        self.force_remove_btn.setEnabled(False)
        self.scan_leftovers_btn.setEnabled(False)
        self.open_folder_btn.setEnabled(False)
        self.progress_bar.show()
        self.status_label.setText("Loading installed applications\u2026")

        self._list_worker = AppListWorker(
            self.service,
            include_system_components=self.show_system_cb.isChecked(),
            calculate_missing_sizes=False,
            parent=self,
        )
        self._list_worker.finished_list.connect(self._on_apps_loaded)
        self._list_worker.failed.connect(self._on_apps_failed)
        self._list_worker.start()

    @Slot(object)
    def _on_apps_loaded(self, result: JcAppListResult) -> None:
        self.progress_bar.hide()
        self.refresh_btn.setEnabled(True)
        self._apps = list(result.apps)
        self._apps_by_id = {app.app_id: app for app in self._apps}
        self._apply_filter()
        self._start_enrichment()

    def _start_enrichment(self) -> None:
        if not self._apps or not self.service.is_supported():
            return
        self._stop_enrichment()
        self._enrich_worker = AppEnrichmentWorker(self.service, self._apps, parent=self)
        self._enrich_worker.icons_batch.connect(self._on_icons_batch)
        self._enrich_worker.sizes_batch.connect(self._on_sizes_batch)
        self._enrich_worker.start()

    def _stop_enrichment(self) -> None:
        if self._enrich_worker is not None:
            self._enrich_worker.stop()
            if self._enrich_worker.isRunning():
                self._enrich_worker.wait(1000)
            self._enrich_worker = None

    @Slot(dict)
    def _on_icons_batch(self, batch: dict[str, JcAppIcon]) -> None:
        converted: dict[str, QIcon] = {}
        for src, icon in batch.items():
            if src not in self._qicons_by_source:
                qicon = _qicon_from_rgba(icon)
                if qicon is not None:
                    self._qicons_by_source[src] = qicon
                    converted[src] = qicon
            else:
                converted[src] = self._qicons_by_source[src]

        if not converted:
            return

        self.app_table.setUpdatesEnabled(False)
        self.app_table.blockSignals(True)
        try:
            for src, qicon in converted.items():
                for cell in self._items_by_icon_source.get(src, ()):
                    if cell.row() >= 0:
                        cell.setIcon(qicon)
        finally:
            self.app_table.blockSignals(False)
            self.app_table.setUpdatesEnabled(True)

    @Slot(dict)
    def _on_sizes_batch(self, batch: dict[str, int]) -> None:
        if not batch:
            return
        self._enriched_sizes.update(batch)

        was_sorting = self.app_table.isSortingEnabled()
        self.app_table.setUpdatesEnabled(False)
        self.app_table.blockSignals(True)
        self.app_table.setSortingEnabled(False)
        try:
            for app_id, sz in batch.items():
                name_cell = self._app_row_items.get(app_id)
                if name_cell is None:
                    continue
                row = name_cell.row()
                if row < 0:
                    continue
                size_item = _SortableTableItem(format_bytes(sz))
                size_item.setData(_SORT_KEY_ROLE, sz)
                self.app_table.setItem(row, 3, size_item)
        finally:
            self.app_table.setSortingEnabled(was_sorting)
            self.app_table.blockSignals(False)
            self.app_table.setUpdatesEnabled(True)
        self._update_status_summary()

    @Slot(str)
    def _on_apps_failed(self, err: str) -> None:
        self.progress_bar.hide()
        self.refresh_btn.setEnabled(True)
        self.status_label.setText(f"Failed to enumerate applications: {err}")
        QMessageBox.critical(self, "Enumeration Error", err)

    def _effective_size_bytes(self, app: JcInstalledApp) -> int:
        if app.estimated_size_bytes > 0:
            return app.estimated_size_bytes
        return self._enriched_sizes.get(app.app_id, 0)

    def _update_status_summary(self) -> None:
        total_bytes = sum(self._effective_size_bytes(a) for a in self._filtered_apps)
        total_str = format_bytes(total_bytes) if total_bytes > 0 else "0 B"
        self.status_label.setText(
            f"Showing {len(self._filtered_apps)} of {len(self._apps)} applications "
            f"({total_str})"
        )

    def _apply_filter(self) -> None:
        query = self.search_input.text().strip().lower()
        if query:
            self._filtered_apps = [
                a
                for a in self._apps
                if query in a.display_name.lower() or query in a.publisher.lower()
            ]
        else:
            self._filtered_apps = list(self._apps)

        self._populate_app_table(self._filtered_apps)
        self._update_status_summary()

    def _load_fallback_icon(self, theme_name: str) -> QIcon:
        asset_name = (
            "software_dark.png" if theme_name.lower() == "light" else "software_light.png"
        )
        software_icon = QIcon(get_asset_path(asset_name))
        if not software_icon.isNull():
            return software_icon
        return self.style().standardIcon(QStyle.SP_FileIcon)

    def set_theme(self, theme_name: str) -> None:
        """Update fallback app icon for dark/light mode."""
        self._fallback_icon = self._load_fallback_icon(theme_name)
        for app_id, name_item in self._app_row_items.items():
            app = self._apps_by_id.get(app_id)
            if app is not None and app.icon_source not in self._qicons_by_source:
                name_item.setIcon(self._fallback_icon)

    def _get_qicon_for_source(self, src: str) -> QIcon:
        if not src:
            return self._fallback_icon
        cached = self._qicons_by_source.get(src)
        if cached is not None:
            return cached
        if src.lower().endswith((".png", ".jpg", ".jpeg", ".bmp")) and Path(src).is_file():
            qicon = QIcon(src)
            if not qicon.isNull():
                self._qicons_by_source[src] = qicon
                return qicon
        return self._fallback_icon

    def _populate_app_table(self, apps: list[JcInstalledApp]) -> None:
        self._app_row_items.clear()
        self._items_by_icon_source.clear()
        was_sorting = self.app_table.isSortingEnabled()
        self.app_table.setUpdatesEnabled(False)
        self.app_table.blockSignals(True)
        self.app_table.setSortingEnabled(False)
        try:
            self.app_table.setRowCount(len(apps))

            for row, app in enumerate(apps):
                name_item = _SortableTableItem(app.display_name)
                name_item.setData(Qt.UserRole, app.app_id)
                name_item.setData(_SORT_KEY_ROLE, app.display_name)
                qicon = self._get_qicon_for_source(app.icon_source)
                name_item.setIcon(qicon)
                self.app_table.setItem(row, 0, name_item)
                self._app_row_items[app.app_id] = name_item
                if app.icon_source:
                    self._items_by_icon_source.setdefault(app.icon_source, []).append(name_item)

                pub_txt = app.publisher or "\u2014"
                pub_item = _SortableTableItem(pub_txt)
                pub_item.setData(_SORT_KEY_ROLE, pub_txt)
                self.app_table.setItem(row, 1, pub_item)

                ver_txt = app.display_version or "\u2014"
                ver_item = _SortableTableItem(ver_txt)
                ver_item.setData(_SORT_KEY_ROLE, ver_txt)
                self.app_table.setItem(row, 2, ver_item)

                eff_sz = self._effective_size_bytes(app)
                sz_txt = format_bytes(eff_sz) if eff_sz > 0 else "Unknown"
                size_item = _SortableTableItem(sz_txt)
                size_item.setData(_SORT_KEY_ROLE, eff_sz)
                self.app_table.setItem(row, 3, size_item)

                type_item = _SortableTableItem(app.installer_type.name)
                type_item.setData(_SORT_KEY_ROLE, app.installer_type.name)
                self.app_table.setItem(row, 4, type_item)

                hive_item = _SortableTableItem(app.hive.name)
                hive_item.setData(_SORT_KEY_ROLE, app.hive.name)
                self.app_table.setItem(row, 5, hive_item)
        finally:
            self.app_table.setSortingEnabled(was_sorting)
            self.app_table.blockSignals(False)
            self.app_table.setUpdatesEnabled(True)

        self._on_app_selection_changed()

    def _get_selected_app(self) -> JcInstalledApp | None:
        rows = self.app_table.selectionModel().selectedRows()
        if not rows:
            return None
        row = rows[0].row()
        name_item = self.app_table.item(row, 0)
        if name_item is None:
            return None
        app_id = name_item.data(Qt.UserRole)
        if app_id in self._apps_by_id:
            return self._apps_by_id[app_id]
        if 0 <= row < len(self._filtered_apps):
            return self._filtered_apps[row]
        return None

    @Slot()
    def _on_app_selection_changed(self) -> None:
        app = self._get_selected_app()
        if app is None:
            self.selected_app_label.setText("No application selected")
            self.uninstall_btn.setEnabled(False)
            self.force_remove_btn.setEnabled(False)
            self.scan_leftovers_btn.setEnabled(False)
            self.open_folder_btn.setEnabled(False)
            self.quiet_cb.setEnabled(False)
            self.quiet_cb.setChecked(False)
            return
        loc = app.install_location or "Unknown location"
        self.selected_app_label.setText(f"{app.display_name} \u2014 {loc}")
        self.uninstall_btn.setEnabled(app.can_uninstall)
        self.uninstall_btn.setToolTip(
            "" if app.can_uninstall else "No native uninstaller registered — use Force Remove"
        )
        self.force_remove_btn.setEnabled(True)
        self.scan_leftovers_btn.setEnabled(True)
        self.open_folder_btn.setEnabled(
            bool(app.install_location) and Path(app.install_location).is_dir()
        )
        self.quiet_cb.setEnabled(app.has_quiet_uninstall)
        if not app.has_quiet_uninstall:
            self.quiet_cb.setChecked(False)

    @Slot()
    def _open_selected_folder(self) -> None:
        app = self._get_selected_app()
        if app and app.install_location and Path(app.install_location).is_dir():
            QDesktopServices.openUrl(QUrl.fromLocalFile(app.install_location))

    @Slot()
    def _start_uninstall_selected(self) -> None:
        app = self._get_selected_app()
        if app is None:
            return
        res = QMessageBox.question(
            self,
            "Confirm Uninstall",
            f"Launch the native uninstaller for '{app.display_name}'?\n\n"
            "JunksCleaner will wait until the uninstaller exits and then scan for leftover files.",
            QMessageBox.Yes | QMessageBox.Cancel,
            QMessageBox.Cancel,
        )
        if res != QMessageBox.Yes:
            return

        self._active_app = app
        self.refresh_btn.setEnabled(False)
        self.uninstall_btn.setEnabled(False)
        self.force_remove_btn.setEnabled(False)
        self.scan_leftovers_btn.setEnabled(False)
        self.open_folder_btn.setEnabled(False)
        self.progress_bar.show()
        self.status_label.setText(f"Running uninstaller for {app.display_name}\u2026")

        self._uninstall_worker = RunUninstallWorker(
            self.service,
            app,
            prefer_quiet=self.quiet_cb.isChecked(),
            parent=self,
        )
        self._uninstall_worker.finished_uninstall.connect(self._on_uninstall_finished)
        self._uninstall_worker.failed.connect(self._on_uninstall_failed)
        self._uninstall_worker.start()

    @Slot(object)
    def _on_uninstall_finished(self, result: JcUninstallResult) -> None:
        self.progress_bar.hide()
        self.refresh_btn.setEnabled(True)
        app = self._active_app
        if result.was_cancelled:
            self.status_label.setText("Uninstaller wait cancelled.")
            return
        if result.timed_out:
            self.status_label.setText("Timed out waiting for uninstaller.")
        else:
            self.status_label.setText(f"Uninstaller exited (code {result.exit_code}).")

        if app is not None:
            self._start_leftover_scan(app)
        self.refresh_apps()

    @Slot(str)
    def _on_uninstall_failed(self, err: str) -> None:
        self.progress_bar.hide()
        self.refresh_btn.setEnabled(True)
        self._on_app_selection_changed()
        self.status_label.setText(f"Uninstaller failed: {err}")
        QMessageBox.critical(self, "Uninstall Error", err)

    @Slot()
    def _start_leftover_scan_for_selected(self) -> None:
        app = self._get_selected_app()
        if app is not None:
            self._start_leftover_scan(app, is_force_removal=False)

    @Slot()
    def _start_force_remove_selected(self) -> None:
        app = self._get_selected_app()
        if app is None:
            return
        res = QMessageBox.warning(
            self,
            "Force Remove Application",
            f"Force Remove bypasses the native uninstaller for '{app.display_name}' and "
            "scans application folders and allow-listed registry registration keys directly.\n\n"
            "You will preview and confirm every file and registry item before deletion. Continue?",
            QMessageBox.Yes | QMessageBox.Cancel,
            QMessageBox.Cancel,
        )
        if res == QMessageBox.Yes:
            self._start_leftover_scan(app, is_force_removal=True)

    def _start_leftover_scan(
        self,
        app: JcInstalledApp,
        is_force_removal: bool = False,
    ) -> None:
        self._active_app = app
        self._last_scan_force = is_force_removal
        mode_lbl = "Force Removal scan" if is_force_removal else "Scanning leftovers"
        self.leftover_header_label.setText(f"{mode_lbl} for {app.display_name}\u2026")
        self.inner_stack.setCurrentIndex(1)
        self.progress_bar.show()
        self.lo_action_frame.setEnabled(False)
        self.leftover_table.setRowCount(0)

        self._leftover_scan_worker = LeftoverScanWorker(
            self.service,
            app,
            is_force_removal=is_force_removal,
            parent=self,
        )
        self._leftover_scan_worker.finished_all.connect(self._on_leftover_all_finished)
        self._leftover_scan_worker.failed.connect(self._on_leftover_scan_failed)
        self._leftover_scan_worker.start()

    @Slot(object)
    def _on_leftover_scan_finished(self, result: JcLeftoverScanResult) -> None:
        self._on_leftover_all_finished(
            result, JcRegistryScanResult(was_cancelled=False, items=[])
        )

    @Slot(object, object)
    def _on_leftover_all_finished(
        self,
        file_result: JcLeftoverScanResult,
        reg_result: JcRegistryScanResult,
    ) -> None:
        self.progress_bar.hide()
        self._leftover_result = file_result
        self._reg_leftover_result = reg_result
        app_name = self._active_app.display_name if self._active_app else "Application"

        file_count = len(file_result.items)
        reg_count = len(reg_result.items)
        if file_count == 0 and reg_count == 0:
            self.leftover_header_label.setText(
                f"No leftover files or registry entries found for {app_name}."
            )
        else:
            parts: list[str] = []
            if file_count:
                parts.append(f"{file_count} files ({file_result.total_estimated_display})")
            if reg_count:
                parts.append(f"{reg_count} registry entries")
            self.leftover_header_label.setText(
                f"Leftovers for {app_name}: {' and '.join(parts)}"
            )

        self.leftover_table.setUpdatesEnabled(False)
        self.leftover_table.blockSignals(True)
        try:
            self.leftover_table.setRowCount(file_count + reg_count)

            row = 0
            for idx, item in enumerate(file_result.items):
                check_item = QTableWidgetItem(item.full_path)
                check_item.setFlags(Qt.ItemIsUserCheckable | Qt.ItemIsEnabled | Qt.ItemIsSelectable)
                check_item.setCheckState(Qt.Checked if not item.is_locked else Qt.Unchecked)
                check_item.setData(_KIND_ROLE, "file")
                check_item.setData(_INDEX_ROLE, idx)
                self.leftover_table.setItem(row, 0, check_item)

                cat_lbl = _CATEGORY_LABELS.get(item.category, item.category.name)
                self.leftover_table.setItem(row, 1, QTableWidgetItem(cat_lbl))
                self.leftover_table.setItem(row, 2, QTableWidgetItem(item.size_display))
                self.leftover_table.setItem(
                    row, 3, QTableWidgetItem("Locked" if item.is_locked else "Ready")
                )
                row += 1

            for idx, r_item in enumerate(reg_result.items):
                check_item = QTableWidgetItem(r_item.display_path)
                check_item.setFlags(Qt.ItemIsUserCheckable | Qt.ItemIsEnabled | Qt.ItemIsSelectable)
                check_item.setCheckState(Qt.Checked)
                check_item.setData(_KIND_ROLE, "registry")
                check_item.setData(_INDEX_ROLE, idx)
                self.leftover_table.setItem(row, 0, check_item)

                self.leftover_table.setItem(row, 1, QTableWidgetItem(f"Registry ({r_item.reason})"))
                self.leftover_table.setItem(
                    row,
                    2,
                    QTableWidgetItem("Registry Value" if r_item.is_value else "Registry Key"),
                )
                needs_admin = r_item.hive in (
                    JcRegHive.HKLM_64,
                    JcRegHive.HKLM_32,
                    JcRegHive.HKCR,
                )
                self.leftover_table.setItem(
                    row,
                    3,
                    QTableWidgetItem("Ready (Admin if HKLM)" if needs_admin else "Ready"),
                )
                row += 1
        finally:
            self.leftover_table.blockSignals(False)
            self.leftover_table.setUpdatesEnabled(True)

        self.lo_action_frame.setEnabled((file_count + reg_count) > 0)
        self._update_leftover_summary()

    @Slot(str)
    def _on_leftover_scan_failed(self, err: str) -> None:
        self.progress_bar.hide()
        self.leftover_header_label.setText(f"Leftover scan error: {err}")
        QMessageBox.critical(self, "Leftover Scan Failed", err)

    def _get_selected_leftovers(self) -> list[JcLeftoverItem]:
        if not self._leftover_result:
            return []
        selected: list[JcLeftoverItem] = []
        for row in range(self.leftover_table.rowCount()):
            cell = self.leftover_table.item(row, 0)
            if not cell or cell.checkState() != Qt.Checked:
                continue
            kind = cell.data(_KIND_ROLE)
            idx = cell.data(_INDEX_ROLE)
            if kind in ("file", None):
                item_idx = idx if isinstance(idx, int) else row
                if 0 <= item_idx < len(self._leftover_result.items):
                    selected.append(self._leftover_result.items[item_idx])
        return selected

    def _get_selected_registry_leftovers(self) -> list[JcRegistryLeftoverItem]:
        if not self._reg_leftover_result:
            return []
        selected: list[JcRegistryLeftoverItem] = []
        for row in range(self.leftover_table.rowCount()):
            cell = self.leftover_table.item(row, 0)
            if not cell or cell.checkState() != Qt.Checked:
                continue
            if cell.data(_KIND_ROLE) == "registry":
                idx = cell.data(_INDEX_ROLE)
                if isinstance(idx, int) and 0 <= idx < len(self._reg_leftover_result.items):
                    selected.append(self._reg_leftover_result.items[idx])
        return selected

    def _update_leftover_summary(self) -> None:
        file_items = self._leftover_result.items if self._leftover_result else ()
        reg_items = self._reg_leftover_result.items if self._reg_leftover_result else ()
        file_cnt = 0
        reg_cnt = 0
        total = 0
        for row in range(self.leftover_table.rowCount()):
            cell = self.leftover_table.item(row, 0)
            if not cell or cell.checkState() != Qt.Checked:
                continue
            kind = cell.data(_KIND_ROLE)
            idx = cell.data(_INDEX_ROLE)
            if kind in ("file", None):
                item_idx = idx if isinstance(idx, int) else row
                if 0 <= item_idx < len(file_items):
                    file_cnt += 1
                    total += file_items[item_idx].size_bytes
            elif kind == "registry" and isinstance(idx, int) and 0 <= idx < len(reg_items):
                reg_cnt += 1

        if reg_cnt:
            self.lo_summary_label.setText(
                f"{file_cnt} files ({format_bytes(total)}) + "
                f"{reg_cnt} registry items selected"
            )
        else:
            self.lo_summary_label.setText(f"{file_cnt} items selected ({format_bytes(total)})")
        has_sel = file_cnt > 0 or reg_cnt > 0
        self.lo_dry_run_btn.setEnabled(has_sel)
        self.lo_delete_btn.setEnabled(has_sel)

    @Slot(QTableWidgetItem)
    def _on_leftover_item_changed(self, item: QTableWidgetItem) -> None:
        if item.column() == 0:
            self._update_leftover_summary()

    def _set_all_leftover_checks(self, state: Qt.CheckState) -> None:
        self.leftover_table.setUpdatesEnabled(False)
        self.leftover_table.blockSignals(True)
        try:
            for row in range(self.leftover_table.rowCount()):
                cell = self.leftover_table.item(row, 0)
                if cell:
                    cell.setCheckState(state)
        finally:
            self.leftover_table.blockSignals(False)
            self.leftover_table.setUpdatesEnabled(True)
        self._update_leftover_summary()

    @Slot()
    def _select_all_leftovers(self) -> None:
        self._set_all_leftover_checks(Qt.Checked)

    @Slot()
    def _deselect_all_leftovers(self) -> None:
        self._set_all_leftover_checks(Qt.Unchecked)

    def _confirm_and_clean_leftovers(self, is_dry_run: bool) -> None:
        selected_files = self._get_selected_leftovers()
        selected_regs = self._get_selected_registry_leftovers()
        if not selected_files and not selected_regs:
            return

        if not is_dry_run:
            total = format_bytes(sum(it.size_bytes for it in selected_files))
            parts: list[str] = []
            if selected_files:
                parts.append(f"{len(selected_files)} leftover files ({total})")
            if selected_regs:
                parts.append(f"{len(selected_regs)} application registry entries")
            needs_admin = any(
                r.hive in (JcRegHive.HKLM_64, JcRegHive.HKLM_32, JcRegHive.HKCR)
                for r in selected_regs
            )
            extra = (
                "\n\nNote: HKLM/HKCR registry entries may require Administrator privileges."
                if needs_admin
                else ""
            )
            res = QMessageBox.warning(
                self,
                "Confirm Leftover Deletion",
                f"Permanently delete {' and '.join(parts)}?\n\n"
                f"This cannot be undone.{extra}",
                QMessageBox.Yes | QMessageBox.Cancel,
                QMessageBox.Cancel,
            )
            if res != QMessageBox.Yes:
                return

        self.lo_delete_btn.setEnabled(False)
        self.lo_dry_run_btn.setEnabled(False)
        self.back_to_apps_btn.setEnabled(False)
        self.lo_cancel_btn.show()
        self.progress_bar.show()

        self._leftover_clean_worker = LeftoverCleanWorker(
            self.service,
            items=selected_files,
            confirmed=True,
            is_dry_run=is_dry_run,
            reg_items=selected_regs,
            parent=self,
        )
        self._leftover_clean_worker.finished_combined.connect(self._on_leftover_combined_finished)
        self._leftover_clean_worker.failed.connect(self._on_leftover_clean_failed)
        self._leftover_clean_worker.start()

    @Slot(object, object)
    def _on_leftover_combined_finished(
        self,
        file_report: JcCleanupReport | None,
        reg_report: JcCleanupReport | None,
    ) -> None:
        self.progress_bar.hide()
        self.lo_cancel_btn.hide()
        self.back_to_apps_btn.setEnabled(True)
        self._update_leftover_summary()

        is_dry = bool(self._leftover_clean_worker and self._leftover_clean_worker.is_dry_run)
        prefix = "Dry Run Complete" if is_dry else "Leftover Cleanup Complete"

        lines: list[str] = []
        if file_report is not None:
            lines.append(
                f"Files removed: {file_report.deleted_count} "
                f"({file_report.actual_deleted_display}) | "
                f"Skipped: {file_report.skipped_count} | Failed: {file_report.failed_count}"
            )
        if reg_report is not None:
            lines.append(
                f"Registry entries removed: {reg_report.deleted_count} | "
                f"Skipped: {reg_report.skipped_count} | Failed: {reg_report.failed_count}"
            )
            if reg_report.failed_count > 0 and not is_dry:
                lines.append(
                    "Tip: System-wide HKLM/HKCR registry entries failed (access denied). "
                    "Run JunksCleaner as Administrator to remove them."
                )
        total_ms = (file_report.duration_ms if file_report else 0) + (
            reg_report.duration_ms if reg_report else 0
        )
        lines.append(f"Duration: {total_ms} ms")

        QMessageBox.information(self, prefix, "\n".join(lines))
        if file_report is not None:
            self.cleanup_completed.emit(file_report)
        if reg_report is not None:
            self.cleanup_completed.emit(reg_report)

        if self._active_app is not None and not is_dry:
            self._start_leftover_scan(self._active_app, is_force_removal=self._last_scan_force)
            self.refresh_apps()

    @Slot(str)
    def _on_leftover_clean_failed(self, err: str) -> None:
        self.progress_bar.hide()
        self.lo_cancel_btn.hide()
        self.back_to_apps_btn.setEnabled(True)
        self._update_leftover_summary()
        QMessageBox.critical(self, "Leftover Cleanup Failed", err)

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()

    @Slot()
    def _show_apps_view(self) -> None:
        self.inner_stack.setCurrentIndex(0)

    def shutdown(self) -> None:
        """Stop any running uninstaller, enrichment, or leftover workers cleanly."""
        self.service.cancel()
        self._stop_enrichment()
        for worker in (
            self._list_worker,
            self._uninstall_worker,
            self._leftover_scan_worker,
            self._leftover_clean_worker,
        ):
            if worker is not None and worker.isRunning():
                worker.wait(2000)
