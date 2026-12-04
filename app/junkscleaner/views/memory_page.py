"""Clean Memory page: Safe Core native memory management, Resource Monitor bar,
scoped UAC elevation, foreground-safe exclusions, and opt-in auto-clean.
"""

from junkscleaner.native.types import (
    JcMemoryCleanExResult,
    JcMemoryCleanResult,
    JcMemoryDetails,
    JcMemoryDetailsValidityFlags,
    JcMemoryOperationFlags,
    JcMemoryOpStatus,
    JcSnapshotValidityFlags,
    JcSystemSnapshot,
    format_bytes,
    format_signed_bytes,
)
from junkscleaner.services.memory import (
    MEMORY_OPERATION_SPECS,
    ORDERED_MEMORY_OPERATIONS,
    PRIVILEGED_MEMORY_MASK,
    SAFE_CORE_DEFAULT_MASK,
    WINMEM_PARITY_DEFAULT_MASK,
    MemoryBenchmarkEntry,
    MemoryCleanerService,
)
from junkscleaner.workers.memory_worker import MemoryBenchmarkWorker, MemoryCleanWorker
from PySide6.QtCore import Qt, Signal, Slot
from PySide6.QtGui import QColor, QPainter
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QListWidget,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QSizePolicy,
    QSpinBox,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)


class MemoryCompositionBar(QWidget):
    """Resource-Monitor style stacked bar showing In Use, Modified, Standby, Free/Zeroed."""

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setMinimumHeight(20)
        self.setMaximumHeight(20)
        self._in_use = 0
        self._modified = 0
        self._standby = 0
        self._free = 0
        self._total = 0

    def set_breakdown(
        self, total: int, in_use: int, modified: int, standby: int, free: int
    ) -> None:
        self._total = max(0, total)
        self._in_use = max(0, in_use)
        self._modified = max(0, modified)
        self._standby = max(0, standby)
        self._free = max(0, free)
        self.update()

    def paintEvent(self, event) -> None:
        del event
        painter = QPainter(self)
        painter.setRenderHint(QPainter.Antialiasing)
        rect = self.rect()

        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor("#2c2c2c"))
        painter.drawRoundedRect(rect, 5, 5)

        if self._total <= 0:
            return

        # Normalize against sum of components if memory-list metrics overflow total slightly
        active = max(0, self._in_use - self._modified)
        part_sum = active + self._modified + self._standby + self._free
        denom = float(max(self._total, part_sum, 1))

        segments = (
            (active, QColor("#3498db")),        # Active Working Sets
            (self._modified, QColor("#e67e22")), # Modified (Dirty)
            (self._standby, QColor("#16a085")),  # Standby Cache
            (self._free, QColor("#27ae60")),     # Free + Zeroed
        )

        x = float(rect.x())
        w = float(rect.width())
        h = float(rect.height())
        for val, color in segments:
            if val <= 0:
                continue
            seg_w = (val / denom) * w
            if seg_w < 1.0:
                continue
            painter.setBrush(color)
            painter.drawRect(round(x), int(rect.y()), max(1, round(seg_w)), int(h))
            x += seg_w


class MemoryPage(QWidget):
    """Interactive Clean Memory page with Windows NT memory-list & cache management."""

    memory_cleaned = Signal(object)  # Emits JcMemoryCleanExResult or JcMemoryCleanResult
    auto_settings_changed = Signal()

    def __init__(
        self,
        service: MemoryCleanerService,
        confirm_advanced: bool = True,
        config_mgr=None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self._config_mgr = config_mgr
        self._confirm_advanced = confirm_advanced
        self._worker: MemoryCleanWorker | None = None
        self._benchmark_worker: MemoryBenchmarkWorker | None = None
        self._is_elevated = self.service.is_elevated()
        self._has_helper = self.service.has_mem_helper()

        self._setup_ui()
        self._load_config_preferences()
        self.refresh_details()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(28, 24, 28, 24)
        layout.setSpacing(14)

        # ── Header ───────────────────────────────────────────────────
        header_row = QHBoxLayout()
        header_text = QVBoxLayout()
        header_text.setSpacing(4)

        title = QLabel("Clean Memory")
        title.setObjectName("PageTitle")
        header_text.addWidget(title)

        subtitle = QLabel(
            "Native Windows memory-list & working-set management matching WinMemoryCleaner"
        )
        subtitle.setObjectName("PageSubtitle")
        subtitle.setWordWrap(True)
        header_text.addWidget(subtitle)
        header_row.addLayout(header_text, 1)

        if self._is_elevated:
            elev_label = QLabel("Administrator Mode")
            elev_label.setObjectName("BadgeGreen")
        elif self._has_helper:
            elev_label = QLabel("Standard Mode (UAC Helper Ready)")
            elev_label.setObjectName("BadgeAmber")
        else:
            elev_label = QLabel("Standard User Mode")
            elev_label.setObjectName("BadgeAmber")
        header_row.addWidget(elev_label)
        layout.addLayout(header_row)

        # ── Live RAM Composition (Resource Monitor style) ────────────
        self.telemetry_card = QFrame()
        self.telemetry_card.setObjectName("Card")
        self.telemetry_card.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        tl = QVBoxLayout(self.telemetry_card)
        tl.setContentsMargins(16, 14, 16, 14)
        tl.setSpacing(10)

        tl_header = QHBoxLayout()
        tl_title = QLabel("PHYSICAL RAM & MEMORY LIST BREAKDOWN")
        tl_title.setObjectName("CardTitle")
        tl_header.addWidget(tl_title)
        tl_header.addStretch()

        self.btn_refresh = QPushButton("Refresh")
        self.btn_refresh.setObjectName("SecondaryButton")
        self.btn_refresh.setFixedHeight(28)
        self.btn_refresh.clicked.connect(self.refresh_details)
        tl_header.addWidget(self.btn_refresh)
        tl.addLayout(tl_header)

        stats = QHBoxLayout()
        stats.setSpacing(18)
        self.lbl_used_ram = QLabel("In Use: --")
        self.lbl_used_ram.setStyleSheet("font-size: 14px; font-weight: 700; color: #3498db;")
        self.lbl_avail_ram = QLabel("Available: --")
        self.lbl_avail_ram.setStyleSheet("font-size: 14px; font-weight: 600; color: #27ae60;")
        self.lbl_cached_ram = QLabel("System Cache: --")
        self.lbl_cached_ram.setStyleSheet("font-size: 14px; font-weight: 600; color: #16a085;")
        self.lbl_total_ram = QLabel("Total: --")
        self.lbl_total_ram.setStyleSheet("font-size: 14px; font-weight: 500;")

        stats.addWidget(self.lbl_used_ram)
        stats.addWidget(self.lbl_avail_ram)
        stats.addWidget(self.lbl_cached_ram)
        stats.addWidget(self.lbl_total_ram)
        stats.addStretch()
        tl.addLayout(stats)

        self.composition_bar = MemoryCompositionBar()
        tl.addWidget(self.composition_bar)

        self.memory_progress = QProgressBar()
        self.memory_progress.setRange(0, 100)
        self.memory_progress.setValue(0)
        self.memory_progress.setTextVisible(True)
        self.memory_progress.setFixedHeight(16)
        tl.addWidget(self.memory_progress)

        detail_row = QHBoxLayout()
        detail_row.setSpacing(16)
        self.lbl_standby = QLabel("Standby: --")
        self.lbl_standby.setStyleSheet("font-size: 12px; color: #16a085; font-weight: 600;")
        self.lbl_modified = QLabel("Modified: --")
        self.lbl_modified.setStyleSheet("font-size: 12px; color: #e67e22; font-weight: 600;")
        self.lbl_free_zeroed = QLabel("Free / Zeroed: --")
        self.lbl_free_zeroed.setObjectName("MetricSubtext")
        self.lbl_commit = QLabel("Commit: --")
        self.lbl_commit.setObjectName("MetricSubtext")

        detail_row.addWidget(self.lbl_standby)
        detail_row.addWidget(self.lbl_modified)
        detail_row.addWidget(self.lbl_free_zeroed)
        detail_row.addWidget(self.lbl_commit)
        detail_row.addStretch()
        tl.addLayout(detail_row)

        layout.addWidget(self.telemetry_card)

        # ── Memory Cleaning Operations (WinMemoryCleaner Parity) ─────
        targets_card = QFrame()
        targets_card.setObjectName("Card")
        targets_card.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        tc = QVBoxLayout(targets_card)
        tc.setContentsMargins(16, 14, 16, 14)
        tc.setSpacing(8)

        th_row = QHBoxLayout()
        tc_title = QLabel("MEMORY CLEANING AREAS (WINMEMORYCLEANER SEQUENCE)")
        tc_title.setObjectName("CardTitle")
        th_row.addWidget(tc_title)
        th_row.addStretch()

        self.btn_preset_winmem = QPushButton("WinMemoryCleaner Defaults")
        self.btn_preset_winmem.setObjectName("SecondaryButton")
        self.btn_preset_winmem.setFixedHeight(26)
        self.btn_preset_winmem.clicked.connect(self._select_winmem_defaults)
        th_row.addWidget(self.btn_preset_winmem)

        self.btn_preset_safe = QPushButton("Standby & Cache Only")
        self.btn_preset_safe.setObjectName("SecondaryButton")
        self.btn_preset_safe.setFixedHeight(26)
        self.btn_preset_safe.clicked.connect(self._select_safe_defaults)
        th_row.addWidget(self.btn_preset_safe)

        btn_select_all = QPushButton("Select All")
        btn_select_all.setObjectName("SecondaryButton")
        btn_select_all.setFixedHeight(26)
        btn_select_all.clicked.connect(self._select_all_targets)
        th_row.addWidget(btn_select_all)

        btn_clear_all = QPushButton("Clear")
        btn_clear_all.setObjectName("SecondaryButton")
        btn_clear_all.setFixedHeight(26)
        btn_clear_all.clicked.connect(self._clear_all_targets)
        th_row.addWidget(btn_clear_all)
        tc.addLayout(th_row)

        self._op_checkbox_map: dict[JcMemoryOperationFlags, QCheckBox] = {}
        for flag in ORDERED_MEMORY_OPERATIONS:
            spec = MEMORY_OPERATION_SPECS[flag]
            cb = QCheckBox(spec.label)
            cb.setChecked(bool(WINMEM_PARITY_DEFAULT_MASK & int(flag)))
            self._op_checkbox_map[flag] = cb
            tc.addWidget(self._make_target_row(cb, spec))

        self.cb_working_sets = self._op_checkbox_map[JcMemoryOperationFlags.WORKING_SETS]
        self.cb_system_cache = self._op_checkbox_map[JcMemoryOperationFlags.SYSTEM_CACHE]
        self.cb_modified_list = self._op_checkbox_map[JcMemoryOperationFlags.MODIFIED_LIST]
        self.cb_standby_list = self._op_checkbox_map[JcMemoryOperationFlags.STANDBY_LIST]
        self.cb_standby_low_priority = self._op_checkbox_map[
            JcMemoryOperationFlags.STANDBY_LOW_PRIORITY
        ]
        self.cb_combined_list = self._op_checkbox_map[JcMemoryOperationFlags.COMBINED_LIST]
        self.cb_registry_cache = self._op_checkbox_map[JcMemoryOperationFlags.REGISTRY_CACHE]
        self.cb_modified_file_cache = self._op_checkbox_map[
            JcMemoryOperationFlags.MODIFIED_FILE_CACHE
        ]

        layout.addWidget(targets_card)

        # ── Action row ───────────────────────────────────────────────
        action_row = QHBoxLayout()
        action_row.setSpacing(12)

        self.btn_clean = QPushButton("Deep Clean Memory")
        self.btn_clean.setObjectName("PrimaryButton")
        self.btn_clean.setFixedHeight(40)
        self.btn_clean.clicked.connect(self._on_clean_clicked)
        action_row.addWidget(self.btn_clean)

        self.btn_benchmark = QPushButton("Benchmark Each Step")
        self.btn_benchmark.setObjectName("SecondaryButton")
        self.btn_benchmark.setFixedHeight(40)
        self.btn_benchmark.clicked.connect(self._on_benchmark_clicked)
        action_row.addWidget(self.btn_benchmark)

        self.status_label = QLabel(
            "Ready for WinMemoryCleaner-parity deep clean."
            if self._is_elevated
            else "Running unprivileged (UAC helper fallback ready)."
        )
        self.status_label.setObjectName("StatusLabel")
        self.status_label.setWordWrap(True)
        action_row.addWidget(self.status_label, 1)

        layout.addLayout(action_row)

        # ── Results card (hidden until run completes) ────────────────
        self.result_card = QFrame()
        self.result_card.setObjectName("HeroCard")
        self.result_card.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        self.result_card.setVisible(False)
        rl = QVBoxLayout(self.result_card)
        rl.setContentsMargins(16, 12, 16, 12)
        rl.setSpacing(8)

        res_title = QLabel("BEFORE / AFTER MEASUREMENT")
        res_title.setObjectName("CardTitle")
        res_title.setStyleSheet(
            "font-size: 12px; font-weight: 700; color: #27ae60; "
            "text-transform: uppercase; letter-spacing: 0.8px;"
        )
        rl.addWidget(res_title)

        metrics_row = QHBoxLayout()
        metrics_row.setSpacing(16)
        self.res_reclaimed_label = QLabel("Available Delta: --")
        self.res_reclaimed_label.setStyleSheet(
            "font-size: 17px; font-weight: 800; color: #2ecc71;"
        )
        self.res_standby_delta = QLabel("Standby Delta: --")
        self.res_standby_delta.setStyleSheet(
            "font-size: 14px; font-weight: 700; color: #16a085;"
        )
        self.res_before_after = QLabel("Before: -- | After: --")
        self.res_before_after.setStyleSheet("font-size: 13px; font-weight: 500;")
        self.res_processes = QLabel("Background Apps Trimmed: --")
        self.res_processes.setStyleSheet("font-size: 13px; font-weight: 500;")

        metrics_row.addWidget(self.res_reclaimed_label)
        metrics_row.addWidget(self.res_standby_delta)
        metrics_row.addWidget(self.res_before_after)
        metrics_row.addWidget(self.res_processes)
        metrics_row.addStretch()
        rl.addLayout(metrics_row)

        self.report_table = QTableWidget()
        self.report_table.setColumnCount(7)
        self.report_table.setHorizontalHeaderLabels(
            [
                "Operation",
                "Status",
                "Native Status",
                "Duration",
                "Avail Before",
                "Avail After",
                "Delta & Details",
            ]
        )
        for col in range(6):
            self.report_table.horizontalHeader().setSectionResizeMode(
                col, QHeaderView.ResizeToContents
            )
        self.report_table.horizontalHeader().setSectionResizeMode(6, QHeaderView.Stretch)
        self.report_table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.report_table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.report_table.verticalHeader().setVisible(False)
        self.report_table.setMinimumHeight(130)
        rl.addWidget(self.report_table)
        layout.addWidget(self.result_card)

        # ── Benchmark results card (hidden until benchmark completes) ─
        self.benchmark_card = QFrame()
        self.benchmark_card.setObjectName("Card")
        self.benchmark_card.setVisible(False)
        bl = QVBoxLayout(self.benchmark_card)
        bl.setContentsMargins(16, 12, 16, 12)
        bl.setSpacing(8)

        bench_title = QLabel("PER-OPERATION BENCHMARK")
        bench_title.setObjectName("CardTitle")
        bl.addWidget(bench_title)

        self.benchmark_table = QTableWidget()
        self.benchmark_table.setColumnCount(7)
        self.benchmark_table.setHorizontalHeaderLabels(
            [
                "Operation",
                "Status",
                "Native Status",
                "Duration",
                "Avail Delta",
                "Standby Delta",
                "Cache Delta",
            ]
        )
        for col in range(6):
            self.benchmark_table.horizontalHeader().setSectionResizeMode(
                col, QHeaderView.ResizeToContents
            )
        self.benchmark_table.horizontalHeader().setSectionResizeMode(6, QHeaderView.Stretch)
        self.benchmark_table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.benchmark_table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.benchmark_table.verticalHeader().setVisible(False)
        self.benchmark_table.setMinimumHeight(120)
        bl.addWidget(self.benchmark_table)
        layout.addWidget(self.benchmark_card)

        # ── Protected Process Exclusions & Opt-in Automation ─────────
        excl_card = QFrame()
        excl_card.setObjectName("Card")
        ec = QVBoxLayout(excl_card)
        ec.setContentsMargins(16, 12, 16, 12)
        ec.setSpacing(8)

        ec_title = QLabel("PROTECTED PROCESSES & OPT-IN AUTOMATION")
        ec_title.setObjectName("CardTitle")
        ec.addWidget(ec_title)

        ec_sub = QLabel(
            "Empty list (default, matching WinMemoryCleaner) empties all system & user working "
            "sets for maximum RAM % reduction. Adding processes switches to per-process trimming "
            "that protects the foreground window, critical OS processes, and listed apps."
        )
        ec_sub.setObjectName("MetricSubtext")
        ec_sub.setWordWrap(True)
        ec.addWidget(ec_sub)

        excl_controls = QHBoxLayout()
        self.exclusion_input = QLineEdit()
        self.exclusion_input.setPlaceholderText("Add process to protect (e.g. obs64.exe)")
        excl_controls.addWidget(self.exclusion_input, 1)

        self.btn_add_exclusion = QPushButton("Add")
        self.btn_add_exclusion.setObjectName("SecondaryButton")
        self.btn_add_exclusion.clicked.connect(self._on_add_exclusion)
        excl_controls.addWidget(self.btn_add_exclusion)

        self.btn_remove_exclusion = QPushButton("Remove")
        self.btn_remove_exclusion.setObjectName("SecondaryButton")
        self.btn_remove_exclusion.clicked.connect(self._on_remove_exclusion)
        excl_controls.addWidget(self.btn_remove_exclusion)

        self.btn_reset_exclusions = QPushButton("Protect Critical OS")
        self.btn_reset_exclusions.setObjectName("SecondaryButton")
        self.btn_reset_exclusions.clicked.connect(self._on_reset_exclusions)
        excl_controls.addWidget(self.btn_reset_exclusions)

        self.btn_clear_exclusions = QPushButton("Clear All (Max Clean)")
        self.btn_clear_exclusions.setObjectName("SecondaryButton")
        self.btn_clear_exclusions.clicked.connect(self._on_clear_exclusions)
        excl_controls.addWidget(self.btn_clear_exclusions)
        ec.addLayout(excl_controls)

        self.exclusion_list = QListWidget()
        self.exclusion_list.setMaximumHeight(92)
        ec.addWidget(self.exclusion_list)
        self._reload_exclusion_list()

        auto_row = QHBoxLayout()
        auto_row.setSpacing(10)
        auto_row.addWidget(QLabel("Interval (hours, 0=Off):"))
        self.spin_auto_interval = QSpinBox()
        self.spin_auto_interval.setRange(0, 168)
        self.spin_auto_interval.setValue(0)
        self.spin_auto_interval.valueChanged.connect(self._save_auto_preferences)
        auto_row.addWidget(self.spin_auto_interval)

        auto_row.addWidget(QLabel("Low free RAM % (0=Off):"))
        self.spin_auto_low_mem = QSpinBox()
        self.spin_auto_low_mem.setRange(0, 99)
        self.spin_auto_low_mem.setValue(0)
        self.spin_auto_low_mem.valueChanged.connect(self._save_auto_preferences)
        auto_row.addWidget(self.spin_auto_low_mem)

        self.cb_hotkey_enabled = QCheckBox("Hotkey:")
        self.cb_hotkey_enabled.setChecked(False)
        self.cb_hotkey_enabled.toggled.connect(self._save_auto_preferences)
        auto_row.addWidget(self.cb_hotkey_enabled)

        self.hotkey_input = QLineEdit("Ctrl+Shift+M")
        self.hotkey_input.setMaximumWidth(115)
        self.hotkey_input.editingFinished.connect(self._save_auto_preferences)
        auto_row.addWidget(self.hotkey_input)
        auto_row.addStretch()
        ec.addLayout(auto_row)

        layout.addWidget(excl_card)
        layout.addStretch()

    @staticmethod
    def _make_target_row(checkbox: QCheckBox, spec) -> QFrame:
        card = QFrame()
        card.setObjectName("OptionCard")
        card.setMinimumHeight(60)
        card.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)

        outer = QVBoxLayout(card)
        outer.setContentsMargins(12, 6, 12, 6)
        outer.setSpacing(2)

        top_row = QHBoxLayout()
        checkbox.setStyleSheet("font-weight: 600; font-size: 14px;")
        top_row.addWidget(checkbox)
        top_row.addStretch()

        if spec.is_advanced:
            badge = QLabel("Admin (Aggressive)")
            badge.setObjectName("BadgeAmber")
        else:
            badge = QLabel("Admin (Cache/List)")
            badge.setObjectName("BadgeBlue")
        top_row.addWidget(badge)
        outer.addLayout(top_row)

        desc_label = QLabel(f"{spec.description}  Note: {spec.tradeoff_warning}")
        desc_label.setObjectName("MetricSubtext")
        desc_label.setStyleSheet("margin-left: 24px; font-size: 12px;")
        desc_label.setWordWrap(True)
        outer.addWidget(desc_label)
        return card

    def _operation_checkboxes(self) -> list[tuple[JcMemoryOperationFlags, QCheckBox]]:
        return [(flag, self._op_checkbox_map[flag]) for flag in ORDERED_MEMORY_OPERATIONS]

    def _select_winmem_defaults(self) -> None:
        for flag, cb in self._operation_checkboxes():
            cb.setChecked(bool(WINMEM_PARITY_DEFAULT_MASK & int(flag)))

    def _select_safe_defaults(self) -> None:
        for flag, cb in self._operation_checkboxes():
            cb.setChecked(bool(SAFE_CORE_DEFAULT_MASK & int(flag)))

    def _select_all_targets(self) -> None:
        for _, cb in self._operation_checkboxes():
            cb.setChecked(True)

    def _clear_all_targets(self) -> None:
        for _, cb in self._operation_checkboxes():
            cb.setChecked(False)

    def _reload_exclusion_list(self) -> None:
        self.exclusion_list.clear()
        for name in self.service.get_excluded_processes():
            self.exclusion_list.addItem(name)

    def _on_add_exclusion(self) -> None:
        text = self.exclusion_input.text().strip()
        if not text:
            return
        if self.service.add_excluded_process(text):
            self.exclusion_input.clear()
            self._reload_exclusion_list()

    def _on_remove_exclusion(self) -> None:
        item = self.exclusion_list.currentItem()
        if item is None:
            return
        if self.service.remove_excluded_process(item.text()):
            self._reload_exclusion_list()

    def _on_reset_exclusions(self) -> None:
        self.service.reset_excluded_processes()
        self._reload_exclusion_list()

    def _on_clear_exclusions(self) -> None:
        self.service.clear_excluded_processes()
        self._reload_exclusion_list()

    def _load_config_preferences(self) -> None:
        if self._config_mgr is None:
            return
        cfg = self._config_mgr.config
        widgets = (
            self.spin_auto_interval,
            self.spin_auto_low_mem,
            self.cb_hotkey_enabled,
            self.hotkey_input,
        )
        for w in widgets:
            w.blockSignals(True)
        self.spin_auto_interval.setValue(cfg.memory_auto_interval_hours)
        self.spin_auto_low_mem.setValue(cfg.memory_auto_low_free_percent)
        self.cb_hotkey_enabled.setChecked(cfg.memory_hotkey_enabled)
        self.hotkey_input.setText(cfg.memory_hotkey)
        if cfg.memory_areas_mask > 0:
            for flag, cb in self._operation_checkboxes():
                cb.setChecked(bool(cfg.memory_areas_mask & int(flag)))
        for w in widgets:
            w.blockSignals(False)

    def _save_auto_preferences(self) -> None:
        if self._config_mgr is not None:
            cfg = self._config_mgr.config
            cfg.memory_auto_interval_hours = self.spin_auto_interval.value()
            cfg.memory_auto_low_free_percent = self.spin_auto_low_mem.value()
            cfg.memory_hotkey_enabled = self.cb_hotkey_enabled.isChecked()
            cfg.memory_hotkey = self.hotkey_input.text().strip() or "Ctrl+Shift+M"
            cfg.memory_areas_mask = self._get_selected_mask()
            self._config_mgr.save()
        self.auto_settings_changed.emit()

    @Slot()
    def refresh_details(self) -> None:
        """Query detailed memory metrics directly from native backend."""
        try:
            details = self.service.get_memory_details()
        except Exception:
            return
        self.apply_memory_details(details)

    def apply_memory_details(self, details: JcMemoryDetails) -> None:
        """Render detailed physical, commit/pagefile, cache, and memory-list metrics."""
        if details.is_valid(JcMemoryDetailsValidityFlags.PHYS) and details.physical_total_bytes > 0:
            total = details.physical_total_bytes
            in_use = details.physical_in_use_bytes
            avail = details.physical_available_bytes
            pct = details.memory_load_percent
            self.memory_progress.setValue(min(100, max(0, pct)))
            self.memory_progress.setFormat(
                f"{pct}% In Use ({format_bytes(in_use)} / {format_bytes(total)})"
            )
            self.lbl_used_ram.setText(f"In Use: {format_bytes(in_use)}")
            self.lbl_avail_ram.setText(f"Available: {format_bytes(avail)}")
            self.lbl_total_ram.setText(f"Total: {format_bytes(total)}")
            self.composition_bar.set_breakdown(
                total=total,
                in_use=in_use,
                modified=details.modified_bytes,
                standby=details.standby_bytes,
                free=details.free_bytes + details.zeroed_bytes,
            )

        if details.is_valid(JcMemoryDetailsValidityFlags.SYSTEM_CACHE):
            self.lbl_cached_ram.setText(f"System Cache: {format_bytes(details.system_cache_bytes)}")

        if details.is_valid(JcMemoryDetailsValidityFlags.COMMIT):
            self.lbl_commit.setText(
                f"Commit: {format_bytes(details.commit_total_bytes)} / "
                f"{format_bytes(details.commit_limit_bytes)}"
            )
        elif details.is_valid(JcMemoryDetailsValidityFlags.PAGEFILE):
            self.lbl_commit.setText(
                f"Commit Limit: {format_bytes(details.pagefile_total_bytes)}"
            )

        if details.is_valid(JcMemoryDetailsValidityFlags.MEMORY_LISTS):
            self.lbl_standby.setText(f"Standby: {format_bytes(details.standby_bytes)}")
            self.lbl_modified.setText(f"Modified: {format_bytes(details.modified_bytes)}")
            self.lbl_free_zeroed.setText(
                f"Free: {format_bytes(details.free_bytes)} | "
                f"Zeroed: {format_bytes(details.zeroed_bytes)}"
            )
        else:
            self.lbl_standby.setText("Standby: N/A")
            self.lbl_modified.setText("Modified: N/A")
            self.lbl_free_zeroed.setText("Free / Zeroed: N/A")

    @Slot(object)
    def update_snapshot(self, snap: JcSystemSnapshot) -> None:
        """Update live telemetry header from background monitor snapshot."""
        if not snap:
            return

        total = snap.memory_total_bytes
        used = snap.memory_used_bytes
        avail = snap.memory_available_bytes
        cached = snap.memory_cached_bytes

        if snap.is_valid(JcSnapshotValidityFlags.MEM_USED) and total > 0:
            pct = int((used / total) * 100)
            self.memory_progress.setValue(pct)
            self.memory_progress.setFormat(
                f"{pct}% Used ({format_bytes(used)} / {format_bytes(total)})"
            )
            self.lbl_used_ram.setText(f"In Use: {format_bytes(used)}")
            self.lbl_total_ram.setText(f"Total: {format_bytes(total)}")
            self.composition_bar.set_breakdown(
                total=total,
                in_use=used,
                modified=0,
                standby=cached,
                free=max(0, avail - cached),
            )

        if snap.is_valid(JcSnapshotValidityFlags.MEM_AVAILABLE):
            self.lbl_avail_ram.setText(f"Available: {format_bytes(avail)}")

        if snap.is_valid(JcSnapshotValidityFlags.MEM_CACHED):
            self.lbl_cached_ram.setText(f"System Cache: {format_bytes(cached)}")

    def _get_selected_mask(self) -> int:
        mask = JcMemoryOperationFlags.NONE
        for flag, cb in self._operation_checkboxes():
            if cb.isChecked():
                mask |= flag
        return int(mask)

    def _needs_uac_prompt(self, mask: int) -> bool:
        return (
            not self._is_elevated
            and self._has_helper
            and bool(mask & PRIVILEGED_MEMORY_MASK)
        )

    def _confirm_selected_operations(self, mask: int, action_label: str) -> bool:
        if not self._confirm_advanced:
            return True

        flags = JcMemoryOperationFlags(mask)
        selected_specs = [
            MEMORY_OPERATION_SPECS[flag]
            for flag, _ in self._operation_checkboxes()
            if (flags & flag) and flag in MEMORY_OPERATION_SPECS
        ]
        lines = [f"- {spec.label}: {spec.tradeoff_warning}" for spec in selected_specs]
        uac_note = ""
        if self._needs_uac_prompt(mask):
            uac_note = (
                "\n\nWindows will ask once for UAC Administrator permission for the scoped "
                "native memory helper (the JunksCleaner GUI stays unprivileged)."
            )

        answer = QMessageBox.question(
            self,
            "Confirm Memory Clean",
            f"About to {action_label}:\n\n" + "\n".join(lines) + uac_note + "\n\nProceed?",
            QMessageBox.Yes | QMessageBox.No,
            QMessageBox.Yes,
        )
        return answer == QMessageBox.Yes

    def _set_busy(self, busy: bool, status_text: str) -> None:
        self.btn_clean.setEnabled(not busy)
        self.btn_benchmark.setEnabled(not busy)
        self.btn_refresh.setEnabled(not busy)
        self.status_label.setText(status_text)

    @Slot()
    def _on_clean_clicked(self) -> None:
        mask = self._get_selected_mask()
        if mask == 0:
            QMessageBox.warning(
                self,
                "No Operations Selected",
                "Please select at least one memory operation.",
            )
            return

        if not self._confirm_selected_operations(mask, "clean selected memory areas"):
            return

        if self._config_mgr is not None:
            self._config_mgr.config.memory_areas_mask = mask
            self._config_mgr.save()

        use_uac = self._needs_uac_prompt(mask)
        self._set_busy(
            True,
            "Waiting for UAC helper & running memory clean\u2026"
            if use_uac
            else "Running Safe Core memory clean\u2026",
        )
        self._worker = MemoryCleanWorker(
            service=self.service,
            operations=mask,
            allow_uac_elevation=use_uac,
            reason="Manual",
            parent=self,
        )
        self._worker.clean_finished.connect(self._on_clean_finished)
        self._worker.clean_failed.connect(self._on_clean_failed)
        self._worker.start()

    def run_background_optimization(self, reason: str) -> bool:
        """Run opt-in scheduled, low-memory, or hotkey cleanup without timer working-set trim."""
        if self._worker is not None and self._worker.isRunning():
            return False
        mask = self._get_selected_mask()
        if reason in ("Schedule", "LowMemory"):
            mask &= ~int(JcMemoryOperationFlags.WORKING_SETS)
        if mask == 0:
            return False
        self._set_busy(True, f"Running scheduled Safe Core clean ({reason})\u2026")
        self._worker = MemoryCleanWorker(
            service=self.service,
            operations=mask,
            allow_uac_elevation=False,
            reason=reason,
            parent=self,
        )
        self._worker.clean_finished.connect(self._on_clean_finished)
        self._worker.clean_failed.connect(self._on_clean_failed)
        self._worker.start()
        return True

    @Slot()
    def _on_benchmark_clicked(self) -> None:
        mask = self._get_selected_mask()
        if mask == 0:
            QMessageBox.warning(
                self,
                "No Operations Selected",
                "Please select at least one memory operation to benchmark.",
            )
            return

        if not self._confirm_selected_operations(mask, "benchmark each selected operation"):
            return

        use_uac = self._needs_uac_prompt(mask)
        self._set_busy(True, "Benchmarking each selected operation\u2026")
        self._benchmark_worker = MemoryBenchmarkWorker(
            service=self.service,
            operations=mask,
            allow_uac_elevation=use_uac,
            parent=self,
        )
        self._benchmark_worker.benchmark_finished.connect(self._on_benchmark_finished)
        self._benchmark_worker.benchmark_failed.connect(self._on_benchmark_failed)
        self._benchmark_worker.start()

    @Slot(object)
    def _on_clean_finished(self, result: JcMemoryCleanExResult | JcMemoryCleanResult) -> None:
        self._set_busy(False, "Memory optimization pass complete.")
        self.result_card.setVisible(True)

        if isinstance(result, JcMemoryCleanExResult):
            self.apply_memory_details(result.after_details)
            standby_diff = result.after_details.standby_bytes - result.before_details.standby_bytes
            standby_str = format_signed_bytes(standby_diff)
            before_pct = result.before_details.memory_load_percent
            after_pct = result.after_details.memory_load_percent
            self.status_label.setText(
                f"Done in {result.total_duration_ms} ms - "
                f"In Use: {before_pct}% -> {after_pct}% | "
                f"Available: {result.available_delta_display} | Standby: {standby_str}"
            )
            self.res_reclaimed_label.setText(f"Available Delta: {result.available_delta_display}")
            self.res_standby_delta.setText(f"Standby Delta: {standby_str}")
            self.res_before_after.setText(
                f"In Use: {before_pct}% -> {after_pct}% | "
                f"Avail: {result.before_available_display} -> {result.after_available_display}"
            )

            trimmed = 0
            failed = 0
            ws_msg = ""
            for rep in result.op_reports:
                if rep.operation_flag == JcMemoryOperationFlags.WORKING_SETS:
                    trimmed = rep.items_processed
                    failed = rep.items_failed
                    ws_msg = rep.message
            if "MemoryEmptyWorkingSets" in ws_msg:
                self.res_processes.setText(
                    f"System & App Working Sets Emptied ({trimmed} active processes)"
                )
            else:
                self.res_processes.setText(
                    f"Background Apps Trimmed: {trimmed} (Protected/Inaccessible: {failed})"
                )

            self.report_table.setRowCount(len(result.op_reports))
            for idx, rep in enumerate(result.op_reports):
                spec = MEMORY_OPERATION_SPECS.get(rep.operation_flag)
                op_name = (
                    spec.label
                    if spec
                    else (rep.operation_flag.name or str(int(rep.operation_flag)))
                )
                status_map = {
                    JcMemoryOpStatus.SUCCESS: "Success",
                    JcMemoryOpStatus.FAILED: "Failed",
                    JcMemoryOpStatus.UNSUPPORTED: "Unsupported",
                    JcMemoryOpStatus.PERMISSION_DENIED: "Permission Denied",
                }
                row_vals = [
                    op_name,
                    status_map.get(rep.op_status, "Unknown"),
                    rep.native_status_display,
                    f"{rep.duration_ms} ms",
                    format_bytes(rep.available_before_bytes),
                    format_bytes(rep.available_after_bytes),
                    f"{rep.available_delta_display} - {rep.message}",
                ]
                for col_idx, text in enumerate(row_vals):
                    self.report_table.setItem(idx, col_idx, QTableWidgetItem(text))
        else:
            self.status_label.setText(
                f"Completed - reclaimed {result.bytes_reclaimed_display}."
            )
            self.res_reclaimed_label.setText(f"Reclaimed: {result.bytes_reclaimed_display}")
            self.res_standby_delta.setText("Standby Delta: --")
            self.res_before_after.setText(
                f"Before: {result.before_used_display} | After: {result.after_used_display}"
            )
            self.res_processes.setText(
                f"Background Apps Trimmed: {result.processes_trimmed} "
                f"(Skipped: {result.processes_failed})"
            )
            self.report_table.setRowCount(0)

        self.memory_cleaned.emit(result)

    @Slot(object)
    def _on_benchmark_finished(self, entries: list[MemoryBenchmarkEntry]) -> None:
        self._set_busy(False, f"Benchmark finished ({len(entries)} operation(s) measured).")
        self.benchmark_card.setVisible(True)
        self.benchmark_table.setRowCount(len(entries))

        for idx, entry in enumerate(entries):
            rep = entry.report
            row_vals = [
                entry.label,
                rep.op_status.name.replace("_", " ").title(),
                rep.native_status_display,
                f"{rep.duration_ms} ms",
                rep.available_delta_display,
                entry.standby_delta_display,
                entry.cache_delta_display,
            ]
            for col_idx, text in enumerate(row_vals):
                self.benchmark_table.setItem(idx, col_idx, QTableWidgetItem(text))

        self.refresh_details()

    @Slot(str)
    def _on_clean_failed(self, error_msg: str) -> None:
        self._set_busy(False, "Memory clean did not complete")
        QMessageBox.warning(
            self,
            "Memory Operation Notice",
            f"Memory operation stopped:\n\n{error_msg}",
        )

    @Slot(str)
    def _on_benchmark_failed(self, error_msg: str) -> None:
        self._set_busy(False, "Benchmark did not complete")
        QMessageBox.warning(
            self,
            "Benchmark Notice",
            f"Memory benchmark stopped:\n\n{error_msg}",
        )

    def shutdown(self) -> None:
        """Wait deterministically for active background worker threads on close."""
        for worker in (self._worker, self._benchmark_worker):
            if worker is not None and worker.isRunning():
                worker.wait(3000)
