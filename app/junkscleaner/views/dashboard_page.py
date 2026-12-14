"""Overview dashboard page: Device status, Hardware, Memory Cleanup, Disk space & Activity."""

from datetime import UTC, datetime

from junkscleaner.core.config import WIN_MEMORY_CLEANER_DEFAULT_MASK, ConfigManager
from junkscleaner.native.types import (
    JcCapabilities,
    JcDeviceTelemetry,
    JcDeviceTelemetryValidityFlags,
    JcHardwareInfo,
    JcMemoryCleanExResult,
    JcSnapshotValidityFlags,
    JcSystemSnapshot,
    format_bytes,
    format_rate,
)
from junkscleaner.resources.assets import load_themed_svg_icon, load_themed_svg_pixmap
from junkscleaner.services.activity_store import ActivityHistoryStore, get_default_activity_store
from junkscleaner.services.memory import MemoryCleanerService
from junkscleaner.services.monitor import SystemMonitorService
from junkscleaner.workers.memory_worker import MemoryCleanWorker
from PySide6.QtCore import QRectF, Qt, Signal, Slot
from PySide6.QtGui import QColor, QPainter, QPaintEvent, QPen
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QSizePolicy,
    QToolTip,
    QVBoxLayout,
    QWidget,
)


def _format_gb_headline(num_bytes: int) -> str:
    """Format disk/RAM size cleanly (e.g. '66.4 GB' or '512 GB')."""
    if num_bytes <= 0:
        return "0 B"
    gb = num_bytes / (1024**3)
    if gb >= 100:
        return f"{gb:.0f} GB"
    if gb >= 1:
        return f"{gb:.1f} GB"
    return format_bytes(num_bytes)


class _ThinIndicatorBar(QWidget):
    """Subtle horizontal level indicator bar under Device Status KPIs."""

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setFixedHeight(4)
        self._percent = 0.0
        self._fill_color = QColor("#27ae60")
        self._track_color = QColor("#333130")

    def set_level(self, percent: float, fill_hex: str, track_hex: str) -> None:
        self._percent = max(0.0, min(100.0, float(percent)))
        self._fill_color = QColor(fill_hex)
        self._track_color = QColor(track_hex)
        self.update()

    def paintEvent(self, event: QPaintEvent) -> None:
        del event
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        r = QRectF(self.rect())
        p.setPen(Qt.NoPen)
        p.setBrush(self._track_color)
        p.drawRoundedRect(r, 2, 2)
        if self._percent > 0:
            fill_w = max(4.0, (self._percent / 100.0) * r.width())
            p.setBrush(self._fill_color)
            p.drawRoundedRect(QRectF(r.x(), r.y(), min(r.width(), fill_w), r.height()), 2, 2)


class DeviceKpiTile(QWidget):
    """Single KPI block inside the Device Status card (CPU, Memory, GPU, Temp)."""

    def __init__(self, label_text: str, icon_name: str, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self._icon_name = icon_name

        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 2, 8, 2)
        layout.setSpacing(5)

        top = QHBoxLayout()
        top.setSpacing(6)
        self.icon_label = QLabel()
        self.icon_label.setFixedSize(16, 16)
        self.name_label = QLabel(label_text)
        self.name_label.setObjectName("MetricSubtext")
        self.name_label.setStyleSheet("font-size: 12px; font-weight: 600;")
        top.addWidget(self.icon_label)
        top.addWidget(self.name_label)
        top.addStretch()
        layout.addLayout(top)

        self.value_label = QLabel("--")
        self.value_label.setStyleSheet("font-size: 24px; font-weight: 800;")
        layout.addWidget(self.value_label)

        self.bar = _ThinIndicatorBar()
        layout.addWidget(self.bar)

        self.subtext_label = QLabel("")
        self.subtext_label.setObjectName("MetricSubtext")
        self.subtext_label.setStyleSheet("font-size: 11px;")
        self.subtext_label.setWordWrap(True)
        layout.addWidget(self.subtext_label)

    def apply_theme(self, muted_hex: str) -> None:
        self.icon_label.setPixmap(load_themed_svg_pixmap(self._icon_name, 16, muted_hex))

    def set_metric(
        self,
        text: str,
        percent: float | None,
        color_hex: str,
        track_hex: str,
        subtext: str = "",
    ) -> None:
        self.value_label.setText(text)
        self.value_label.setStyleSheet(f"font-size: 24px; font-weight: 800; color: {color_hex};")
        self.bar.set_level(percent if percent is not None else 0.0, color_hex, track_hex)
        self.subtext_label.setText(subtext)


class DiskSpaceCard(QFrame):
    """Disk Space overview card matching the reference screenshot layout."""

    analyze_requested = Signal()

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setObjectName("Card")
        layout = QVBoxLayout(self)
        layout.setContentsMargins(18, 16, 18, 16)
        layout.setSpacing(10)

        header = QHBoxLayout()
        title = QLabel("Disk space")
        title.setObjectName("SectionTitle")
        header.addWidget(title)
        header.addStretch()

        self.value_label = QLabel("--")
        self.value_label.setObjectName("BadgeMuted")
        header.addWidget(self.value_label)
        layout.addLayout(header)

        drive_row = QHBoxLayout()
        drive_row.setSpacing(6)
        self.drive_icon = QLabel()
        self.drive_icon.setFixedSize(16, 16)
        self.drive_label = QLabel("Primary Disk")
        self.drive_label.setObjectName("MetricSubtext")
        self.drive_label.setStyleSheet("font-size: 13px; font-weight: 600;")
        drive_row.addWidget(self.drive_icon)
        drive_row.addWidget(self.drive_label)
        drive_row.addStretch()
        layout.addLayout(drive_row)

        avail_row = QHBoxLayout()
        avail_row.setSpacing(8)
        self.avail_value = QLabel("--")
        self.avail_value.setObjectName("MetricValue")
        self.avail_suffix = QLabel("available")
        self.avail_suffix.setObjectName("MetricSubtext")
        avail_row.addWidget(self.avail_value)
        avail_row.addWidget(self.avail_suffix, alignment=Qt.AlignBottom)
        avail_row.addStretch()
        layout.addLayout(avail_row)

        cap_row = QHBoxLayout()
        self.subtext_label = QLabel("-- total")
        self.subtext_label.setObjectName("MetricSubtext")
        self.used_label = QLabel("Used --")
        self.used_label.setObjectName("MetricSubtext")
        cap_row.addWidget(self.subtext_label)
        cap_row.addStretch()
        cap_row.addWidget(self.used_label)
        layout.addLayout(cap_row)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 100)
        self.progress_bar.setValue(0)
        self.progress_bar.setTextVisible(False)
        self.progress_bar.setFixedHeight(8)
        layout.addWidget(self.progress_bar)

        footer = QHBoxLayout()
        footer.addStretch()
        self.btn_analyze = QPushButton("Analyze space usage")
        self.btn_analyze.setObjectName("GhostLinkButton")
        self.btn_analyze.setToolTip("Open Disk Space Analysis")
        self.btn_analyze.clicked.connect(self.analyze_requested.emit)
        footer.addWidget(self.btn_analyze)
        layout.addLayout(footer)

    def apply_theme(self, muted_hex: str, accent_hex: str) -> None:
        self.drive_icon.setPixmap(load_themed_svg_pixmap("disk.svg", 16, muted_hex))
        self.btn_analyze.setIcon(load_themed_svg_icon("chevron-right.svg", 14, accent_hex))
        self.btn_analyze.setLayoutDirection(Qt.RightToLeft)


class ActivityBarChart(QWidget):
    """Custom QPainter daily rounded-bar chart for cleanup and memory activity."""

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setMinimumHeight(145)
        self.setMouseTracking(True)
        self._series: list[tuple[str, int]] = []
        self._bar_rects: list[tuple[QRectF, str, int]] = []
        self._hovered_idx: int = -1
        self._dark = True

    def set_series(self, series: list[tuple[str, int]]) -> None:
        self._series = list(series)
        self._hovered_idx = -1
        self.update()

    def set_theme(self, is_dark: bool) -> None:
        self._dark = is_dark
        self.update()

    def mouseMoveEvent(self, event) -> None:
        pos = event.position()
        hit = -1
        for idx, (rect, label, val) in enumerate(self._bar_rects):
            if rect.contains(pos):
                hit = idx
                QToolTip.showText(
                    event.globalPosition().toPoint(),
                    f"{label}: {format_bytes(val)}",
                    self,
                )
                break
        if hit != self._hovered_idx:
            self._hovered_idx = hit
            self.update()

    def leaveEvent(self, event) -> None:
        del event
        if self._hovered_idx != -1:
            self._hovered_idx = -1
            self.update()

    def paintEvent(self, event: QPaintEvent) -> None:
        del event
        painter = QPainter(self)
        painter.setRenderHint(QPainter.Antialiasing)
        self._bar_rects.clear()

        rect = self.rect()
        left_pad = 64.0
        right_pad = 12.0
        top_pad = 10.0
        bottom_pad = 24.0
        plot_w = max(20.0, rect.width() - left_pad - right_pad)
        plot_h = max(20.0, rect.height() - top_pad - bottom_pad)

        text_color = QColor("#8a8784" if self._dark else "#7a766e")
        grid_color = QColor("#2e2d2b" if self._dark else "#dcd8cc")
        bar_color = QColor("#c0392b")
        bar_hover = QColor("#d44637")

        max_val = max((v for _, v in self._series), default=0)
        scale_max = max(max_val, 1024 * 1024)  # Minimum 1 MiB axis when empty

        # Y-axis horizontal grid lines & ticks (0, mid, max)
        painter.setFont(self.font())
        ticks = ((1.0, scale_max), (0.5, scale_max // 2), (0.0, 0))
        for frac, tick_bytes in ticks:
            y = top_pad + (1.0 - frac) * plot_h
            painter.setPen(QPen(grid_color, 1))
            painter.drawLine(round(left_pad), round(y), round(left_pad + plot_w), round(y))
            painter.setPen(text_color)
            tick_lbl = "0" if tick_bytes == 0 else _format_gb_headline(tick_bytes)
            painter.drawText(
                QRectF(0, y - 9, left_pad - 8, 18),
                Qt.AlignRight | Qt.AlignVCenter,
                tick_lbl,
            )

        if not self._series or max_val == 0:
            painter.setPen(text_color)
            painter.drawText(
                QRectF(left_pad, top_pad, plot_w, plot_h),
                Qt.AlignCenter,
                "No confirmed cleanup or memory release operations recorded in this period.",
            )

        count = len(self._series)
        if count == 0:
            return

        slot_w = plot_w / float(count)
        bar_w = max(4.0, min(26.0, slot_w * 0.64))

        for idx, (label, val) in enumerate(self._series):
            x = left_pad + idx * slot_w + (slot_w - bar_w) * 0.5
            if val > 0:
                h = max(4.0, (float(val) / float(scale_max)) * plot_h)
                y = top_pad + plot_h - h
                bar_rect = QRectF(x, y, bar_w, h)
                painter.setPen(Qt.NoPen)
                painter.setBrush(bar_hover if idx == self._hovered_idx else bar_color)
                painter.drawRoundedRect(bar_rect, 3, 3)
                self._bar_rects.append((bar_rect, label, val))

        # X-axis labels: start, mid, end dates
        painter.setPen(text_color)
        indices = {0, count - 1}
        if count >= 5:
            indices.add(count // 2)
        for idx in sorted(indices):
            lbl = self._series[idx][0]
            x_center = left_pad + (idx + 0.5) * slot_w
            if idx == 0:
                align = Qt.AlignLeft
                lx = left_pad
                w_lbl = 80.0
            elif idx == count - 1:
                align = Qt.AlignRight
                lx = left_pad + plot_w - 80.0
                w_lbl = 80.0
            else:
                align = Qt.AlignHCenter
                lx = x_center - 45.0
                w_lbl = 90.0
            painter.drawText(
                QRectF(lx, top_pad + plot_h + 4, w_lbl, 18),
                align | Qt.AlignVCenter,
                lbl,
            )


class DashboardPage(QWidget):
    """Redesigned Overview dashboard matching JunksCleaner themes & screenshot layout."""

    open_advanced_memory_requested = Signal()
    open_activity_log_requested = Signal()
    open_space_analyzer_requested = Signal()
    memory_cleaned = Signal(object)

    def __init__(
        self,
        capabilities: JcCapabilities | None = None,
        memory_service: MemoryCleanerService | None = None,
        monitor_service: SystemMonitorService | None = None,
        config_mgr: ConfigManager | None = None,
        activity_store: ActivityHistoryStore | None = None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.capabilities = capabilities
        self._memory_service = memory_service
        self._monitor_service = monitor_service
        self._config_mgr = config_mgr
        self._activity_store = activity_store or get_default_activity_store()
        self._clean_worker: MemoryCleanWorker | None = None

        self._theme = (config_mgr.config.theme if config_mgr else "dark").lower()
        self._last_snapshot: JcSystemSnapshot | None = None
        self._hardware_info: JcHardwareInfo | None = None
        self._chart_category: str = "all"
        self._chart_days: int = 30

        self._setup_ui()
        self.set_theme(self._theme)
        self._populate_initial_hardware()
        self.refresh_activity_chart()

    def _setup_ui(self) -> None:
        main_layout = QVBoxLayout(self)
        main_layout.setContentsMargins(24, 20, 24, 20)
        main_layout.setSpacing(14)

        # ── Page Header ──────────────────────────────────────────────
        header_row = QHBoxLayout()
        header_text = QVBoxLayout()
        header_text.setSpacing(3)

        title = QLabel("Overview")
        title.setObjectName("PageTitle")
        header_text.addWidget(title)

        os_info = self.capabilities.os_version_string if self.capabilities else "Local System"
        self.subtitle_label = QLabel(
            f"Live device status, hardware inventory & maintenance  \u2022  {os_info}"
        )
        self.subtitle_label.setObjectName("PageSubtitle")
        header_text.addWidget(self.subtitle_label)
        header_row.addLayout(header_text, 1)

        live_dot = QLabel("Live Telemetry")
        live_dot.setObjectName("BadgeGreen")
        header_row.addWidget(live_dot)
        main_layout.addLayout(header_row)

        # ── 2 x 2 Overview Grid ──────────────────────────────────────
        grid = QGridLayout()
        grid.setSpacing(14)
        grid.setColumnStretch(0, 1)
        grid.setColumnStretch(1, 1)

        # 1. Device status card (Top-Left)
        self.device_card = self._build_device_status_card()
        grid.addWidget(self.device_card, 0, 0)

        # 2. Hardware card (Top-Right)
        self.hardware_card = self._build_hardware_card()
        grid.addWidget(self.hardware_card, 0, 1)

        # 3. Memory Cleanup card (Middle-Left)
        self.mem_cleanup_card = self._build_memory_cleanup_card()
        grid.addWidget(self.mem_cleanup_card, 1, 0)

        # 4. Disk space card (Middle-Right)
        self.disk_card = DiskSpaceCard()
        self.disk_card.analyze_requested.connect(self.open_space_analyzer_requested.emit)
        grid.addWidget(self.disk_card, 1, 1)

        main_layout.addLayout(grid)

        # 5. Bottom Activity Log & Trend Bar Chart
        self.activity_card = self._build_activity_chart_card()
        main_layout.addWidget(self.activity_card, 1)

    def _build_device_status_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("Card")
        layout = QVBoxLayout(card)
        layout.setContentsMargins(18, 16, 18, 16)
        layout.setSpacing(12)

        hdr = QHBoxLayout()
        title = QLabel("Device status")
        title.setObjectName("SectionTitle")
        hdr.addWidget(title)
        hdr.addStretch()
        layout.addLayout(hdr)

        kpi_row = QHBoxLayout()
        kpi_row.setSpacing(12)
        self.cpu_card = DeviceKpiTile("CPU", "cpu.svg")
        self.memory_card = DeviceKpiTile("Memory", "memory.svg")
        self.gpu_card = DeviceKpiTile("GPU", "gpu.svg")
        self.temp_card = DeviceKpiTile("CPU temp.", "thermometer.svg")
        for tile in (self.cpu_card, self.memory_card, self.gpu_card, self.temp_card):
            tile.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
            kpi_row.addWidget(tile)
        layout.addLayout(kpi_row)

        # Network & All Disks throughput rows
        io_layout = QVBoxLayout()
        io_layout.setSpacing(6)

        net_row = QHBoxLayout()
        net_row.setSpacing(8)
        self.net_icon = QLabel()
        self.net_icon.setFixedSize(16, 16)
        self.lbl_net_name = QLabel("Network")
        self.lbl_net_name.setObjectName("MetricSubtext")
        self.lbl_net_upload = QLabel("Upload --")
        self.lbl_net_upload.setObjectName("MetricSubtext")
        self.lbl_net_download = QLabel("Download --")
        self.lbl_net_download.setObjectName("MetricSubtext")
        net_row.addWidget(self.net_icon)
        net_row.addWidget(self.lbl_net_name)
        net_row.addStretch()
        net_row.addWidget(self.lbl_net_upload)
        net_row.addSpacing(14)
        net_row.addWidget(self.lbl_net_download)
        io_layout.addLayout(net_row)

        disk_io_row = QHBoxLayout()
        disk_io_row.setSpacing(8)
        self.disk_io_icon = QLabel()
        self.disk_io_icon.setFixedSize(16, 16)
        disk_io_lbl = QLabel("All disks")
        disk_io_lbl.setObjectName("MetricSubtext")
        self.lbl_disk_read = QLabel("Read --")
        self.lbl_disk_read.setObjectName("MetricSubtext")
        self.lbl_disk_write = QLabel("Write --")
        self.lbl_disk_write.setObjectName("MetricSubtext")
        disk_io_row.addWidget(self.disk_io_icon)
        disk_io_row.addWidget(disk_io_lbl)
        disk_io_row.addStretch()
        disk_io_row.addWidget(self.lbl_disk_read)
        disk_io_row.addSpacing(14)
        disk_io_row.addWidget(self.lbl_disk_write)
        io_layout.addLayout(disk_io_row)

        layout.addLayout(io_layout)
        return card

    def _build_hardware_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("Card")
        layout = QVBoxLayout(card)
        layout.setContentsMargins(18, 16, 18, 16)
        layout.setSpacing(10)

        hdr = QHBoxLayout()
        title = QLabel("Hardware")
        title.setObjectName("SectionTitle")
        hdr.addWidget(title)
        hdr.addStretch()

        self.btn_copy_hw = QPushButton()
        self.btn_copy_hw.setObjectName("IconActionBtn")
        self.btn_copy_hw.setToolTip("Copy hardware specifications")
        self.btn_copy_hw.clicked.connect(self._copy_hardware_info)
        hdr.addWidget(self.btn_copy_hw)
        layout.addLayout(hdr)

        spec_grid = QGridLayout()
        spec_grid.setHorizontalSpacing(18)
        spec_grid.setVerticalSpacing(7)
        spec_grid.setColumnStretch(1, 1)

        self._hw_value_labels: dict[str, QLabel] = {}
        rows = (
            ("device", "Device"),
            ("cpu", "CPU"),
            ("memory", "Memory"),
            ("gpu", "GPU"),
            ("system", "System"),
        )
        for row_idx, (key, caption) in enumerate(rows):
            k_lbl = QLabel(caption)
            k_lbl.setObjectName("MetricSubtext")
            k_lbl.setStyleSheet("font-size: 13px; font-weight: 500;")
            v_lbl = QLabel("--")
            v_lbl.setStyleSheet("font-size: 13px; font-weight: 600;")
            v_lbl.setWordWrap(True)
            v_lbl.setTextInteractionFlags(Qt.TextSelectableByMouse)
            spec_grid.addWidget(k_lbl, row_idx, 0, Qt.AlignLeft | Qt.AlignVCenter)
            spec_grid.addWidget(v_lbl, row_idx, 1, Qt.AlignLeft | Qt.AlignVCenter)
            self._hw_value_labels[key] = v_lbl

        layout.addLayout(spec_grid)
        layout.addStretch()
        return card

    def _build_memory_cleanup_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("Card")
        layout = QVBoxLayout(card)
        layout.setContentsMargins(18, 16, 18, 16)
        layout.setSpacing(10)

        hdr = QHBoxLayout()
        hdr.setSpacing(8)
        self.mem_clean_hdr_icon = QLabel()
        self.mem_clean_hdr_icon.setFixedSize(18, 18)
        title = QLabel("Memory cleanup")
        title.setObjectName("SectionTitle")
        hdr.addWidget(self.mem_clean_hdr_icon)
        hdr.addWidget(title)
        hdr.addStretch()

        self.btn_mem_info = QPushButton()
        self.btn_mem_info.setObjectName("IconActionBtn")
        self.btn_mem_info.setToolTip("About Quick Clean & Advanced Clean")
        self.btn_mem_info.clicked.connect(self._show_memory_info_dialog)
        hdr.addWidget(self.btn_mem_info)
        layout.addLayout(hdr)

        body = QHBoxLayout()
        body.setSpacing(14)

        left = QVBoxLayout()
        left.setSpacing(4)
        self.lbl_mem_clean_caption = QLabel("Cached & standby memory")
        self.lbl_mem_clean_caption.setObjectName("MetricSubtext")
        self.lbl_mem_clean_value = QLabel("--")
        self.lbl_mem_clean_value.setObjectName("MetricValue")
        self.lbl_mem_clean_detail = QLabel("Ready to trim working sets and purge standby cache")
        self.lbl_mem_clean_detail.setObjectName("MetricSubtext")
        self.lbl_mem_clean_detail.setWordWrap(True)
        left.addWidget(self.lbl_mem_clean_caption)
        left.addWidget(self.lbl_mem_clean_value)
        left.addWidget(self.lbl_mem_clean_detail)
        body.addLayout(left, 1)

        self.ram_hero_label = QLabel()
        self.ram_hero_label.setFixedSize(64, 64)
        body.addWidget(self.ram_hero_label, alignment=Qt.AlignVCenter)
        layout.addLayout(body)

        btn_row = QHBoxLayout()
        btn_row.setSpacing(10)
        self.btn_quick_clean = QPushButton("Quick Clean")
        self.btn_quick_clean.setObjectName("PrimaryButton")
        self.btn_quick_clean.clicked.connect(self._on_quick_clean_clicked)
        btn_row.addWidget(self.btn_quick_clean)

        self.btn_advanced_clean = QPushButton("Advanced Clean")
        self.btn_advanced_clean.setObjectName("SecondaryButton")
        self.btn_advanced_clean.clicked.connect(self.open_advanced_memory_requested.emit)
        btn_row.addWidget(self.btn_advanced_clean)
        btn_row.addStretch()
        layout.addLayout(btn_row)

        return card

    def _build_activity_chart_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("Card")
        layout = QVBoxLayout(card)
        layout.setContentsMargins(18, 16, 18, 14)
        layout.setSpacing(10)

        top_row = QHBoxLayout()
        top_row.setSpacing(16)

        self._tab_group = QButtonGroup(self)
        self._tab_group.setExclusive(True)
        tabs = (
            ("all", "Cleanup && Memory records"),
            ("cleanup", "Junk cleanup"),
            ("memory", "Memory cleanup"),
        )
        self._tab_buttons: dict[str, QPushButton] = {}
        for key, label in tabs:
            btn = QPushButton(label)
            btn.setObjectName("OverviewTab")
            btn.setCheckable(True)
            btn.setChecked(key == "all")
            btn.clicked.connect(lambda _=False, k=key: self._set_chart_category(k))
            self._tab_group.addButton(btn)
            self._tab_buttons[key] = btn
            top_row.addWidget(btn)

        top_row.addStretch()

        self._range_group = QButtonGroup(self)
        self._range_group.setExclusive(True)
        self._range_buttons: dict[int, QPushButton] = {}
        for days, lbl in ((7, "7 days"), (30, "30 days"), (90, "90 days")):
            pill = QPushButton(lbl)
            pill.setObjectName("RangePill")
            pill.setCheckable(True)
            pill.setChecked(days == 30)
            pill.clicked.connect(lambda _=False, d=days: self._set_chart_days(d))
            self._range_group.addButton(pill)
            self._range_buttons[days] = pill
            top_row.addWidget(pill)

        self.btn_view_full_activity = QPushButton("View Full")
        self.btn_view_full_activity.setObjectName("GhostLinkButton")
        self.btn_view_full_activity.clicked.connect(self.open_activity_log_requested.emit)
        top_row.addWidget(self.btn_view_full_activity)
        layout.addLayout(top_row)

        summary_row = QHBoxLayout()
        summary_row.setSpacing(10)
        lbl_prefix = QLabel("Confirmed release")
        lbl_prefix.setObjectName("MetricSubtext")
        self.lbl_chart_total = QLabel("0 B")
        self.lbl_chart_total.setStyleSheet("font-size: 18px; font-weight: 800; color: #c0392b;")
        self.lbl_chart_ops = QLabel("0 operations")
        self.lbl_chart_ops.setObjectName("MetricSubtext")
        summary_row.addWidget(lbl_prefix)
        summary_row.addWidget(self.lbl_chart_total)
        summary_row.addWidget(self.lbl_chart_ops)
        summary_row.addStretch()
        layout.addLayout(summary_row)

        self.activity_chart = ActivityBarChart()
        layout.addWidget(self.activity_chart, 1)

        return card

    def set_theme(self, theme_name: str) -> None:
        """Apply theme-matched SVG tinting and custom chart colors."""
        is_light = theme_name.lower() == "light"
        self._theme = "light" if is_light else "dark"

        muted = "#7a766e" if is_light else "#8a8784"
        text = "#2c2a26" if is_light else "#e8e6e3"
        accent = "#c0392b"

        for tile in (self.cpu_card, self.memory_card, self.gpu_card, self.temp_card):
            tile.apply_theme(muted)

        self.disk_card.apply_theme(muted, text)
        self.net_icon.setPixmap(load_themed_svg_pixmap("wifi.svg", 16, muted))
        self.disk_io_icon.setPixmap(load_themed_svg_pixmap("disk.svg", 16, muted))
        self.btn_copy_hw.setIcon(load_themed_svg_icon("copy.svg", 15, muted))
        self.mem_clean_hdr_icon.setPixmap(load_themed_svg_pixmap("memory.svg", 18, accent))
        self.btn_mem_info.setIcon(load_themed_svg_icon("info.svg", 16, muted))
        self.ram_hero_label.setPixmap(load_themed_svg_pixmap("ram-hero.svg", 64))
        self.btn_quick_clean.setIcon(load_themed_svg_icon("sparkles.svg", 16, "#ffffff"))
        self.btn_advanced_clean.setIcon(load_themed_svg_icon("sliders.svg", 15, text))
        self.btn_view_full_activity.setIcon(load_themed_svg_icon("chevron-right.svg", 14, accent))
        self.btn_view_full_activity.setLayoutDirection(Qt.RightToLeft)

        self.activity_chart.set_theme(not is_light)
        if self._last_snapshot is not None:
            self.update_snapshot(self._last_snapshot)

    def _track_hex(self) -> str:
        return "#dcd8cc" if self._theme == "light" else "#333130"

    @staticmethod
    def _percent_color(pct: float) -> str:
        if pct >= 85.0:
            return "#c0392b"
        if pct >= 65.0:
            return "#e67e22"
        return "#27ae60"

    def _populate_initial_hardware(self) -> None:
        if self._monitor_service is not None:
            info = self._monitor_service.get_hardware_info()
            if info is not None:
                self.update_hardware_info(info)
                return

        if self.capabilities:
            os_txt = self.capabilities.os_version_string
            arch_txt = self.capabilities.architecture.name
            self._hw_value_labels["system"].setText(f"{os_txt} \u00b7 {arch_txt}")

    def update_hardware_info(self, info: JcHardwareInfo) -> None:
        """Render static hardware inventory in the Hardware card."""
        self._hardware_info = info
        self._hw_value_labels["device"].setText(info.device_name or "Local Host")
        self._hw_value_labels["cpu"].setText(info.cpu_summary)
        if info.total_memory_bytes > 0:
            self._hw_value_labels["memory"].setText(_format_gb_headline(info.total_memory_bytes))
        self._hw_value_labels["gpu"].setText(info.gpu_name or "N/A")
        if info.os_display:
            self._hw_value_labels["system"].setText(info.os_display)

    @Slot(object)
    def update_device_telemetry(self, telemetry: JcDeviceTelemetry) -> None:
        """Update GPU, CPU thermal, network throughput, and disk I/O speeds."""
        if not telemetry:
            return
        track = self._track_hex()
        muted = "#7a766e" if self._theme == "light" else "#8a8784"

        if telemetry.is_valid(JcDeviceTelemetryValidityFlags.GPU):
            g_pct = telemetry.gpu_usage_percent
            self.gpu_card.set_metric(
                f"{g_pct:.0f}%",
                g_pct,
                self._percent_color(g_pct),
                track,
                "3D engine",
            )
        else:
            self.gpu_card.set_metric("N/A", None, muted, track, "Unavailable")

        if telemetry.is_valid(JcDeviceTelemetryValidityFlags.CPU_TEMP):
            temp = telemetry.cpu_temp_celsius
            temp_pct = min(100.0, max(0.0, temp))
            t_color = "#c0392b" if temp >= 85.0 else ("#e67e22" if temp >= 70.0 else "#27ae60")
            self.temp_card.set_metric(f"{temp:.0f} \u00b0C", temp_pct, t_color, track, "Thermal")
        else:
            self.temp_card.set_metric("N/A", None, muted, track, "Sensor restricted")

        self.lbl_net_name.setText(telemetry.net_adapter_label or "Network")
        if telemetry.is_valid(JcDeviceTelemetryValidityFlags.NET_IO):
            self.lbl_net_upload.setText(f"Upload {format_rate(telemetry.net_upload_bps)}")
            self.lbl_net_download.setText(f"Download {format_rate(telemetry.net_download_bps)}")
        else:
            self.lbl_net_upload.setText("Upload --")
            self.lbl_net_download.setText("Download --")

        if telemetry.is_valid(JcDeviceTelemetryValidityFlags.DISK_IO):
            self.lbl_disk_read.setText(f"Read {format_rate(telemetry.disk_read_bps)}")
            self.lbl_disk_write.setText(f"Write {format_rate(telemetry.disk_write_bps)}")
        else:
            self.lbl_disk_read.setText("Read --")
            self.lbl_disk_write.setText("Write --")

    @Slot(object)
    def update_snapshot(self, snap: JcSystemSnapshot) -> None:
        """Update CPU, Memory, Memory Cleanup summary, and Disk Space cards."""
        if not snap:
            return
        self._last_snapshot = snap
        track = self._track_hex()
        muted = "#7a766e" if self._theme == "light" else "#8a8784"

        # CPU KPI
        if snap.is_valid(JcSnapshotValidityFlags.CPU_USAGE):
            cores_txt = f"{snap.logical_cpu_cores} logical cores"
            if snap.physical_cpu_cores:
                cores_txt = f"{snap.physical_cpu_cores}C / {snap.logical_cpu_cores}T"
            self.cpu_card.set_metric(
                snap.cpu_usage_display,
                snap.cpu_usage_percent,
                self._percent_color(snap.cpu_usage_percent),
                track,
                cores_txt,
            )
        else:
            self.cpu_card.set_metric("N/A", None, muted, track, "Unavailable")

        # Memory KPI + Memory Cleanup Card + Hardware Memory fallback
        if (
            snap.is_valid(JcSnapshotValidityFlags.MEM_TOTAL)
            and snap.memory_used_percent is not None
        ):
            m_pct = snap.memory_used_percent
            self.memory_card.set_metric(
                f"{m_pct:.1f}%",
                m_pct,
                self._percent_color(m_pct),
                track,
                f"{snap.memory_used_display} / {snap.memory_total_display}",
            )
            if self._hw_value_labels["memory"].text() == "--":
                self._hw_value_labels["memory"].setText(
                    _format_gb_headline(snap.memory_total_bytes)
                )

            cached = (
                snap.memory_cached_bytes
                if snap.is_valid(JcSnapshotValidityFlags.MEM_CACHED)
                else 0
            )
            if not self._clean_worker or not self._clean_worker.isRunning():
                if cached > 0:
                    self.lbl_mem_clean_caption.setText("Cached & standby memory")
                    self.lbl_mem_clean_value.setText(_format_gb_headline(cached))
                else:
                    self.lbl_mem_clean_caption.setText("Physical memory in use")
                    self.lbl_mem_clean_value.setText(snap.memory_used_display)
                ts = datetime.now().strftime("%I:%M %p").lstrip("0")
                self.lbl_mem_clean_detail.setText(
                    f"In Use: {m_pct:.1f}%  \u2022  Available: {snap.memory_available_display} "
                    f" \u2022  Checked {ts}"
                )
        else:
            self.memory_card.set_metric("N/A", None, muted, track, "Unavailable")

        # Primary Disk Card
        if snap.is_valid(JcSnapshotValidityFlags.PRIMARY_DISK) and snap.disks:
            d = snap.disks[0]
            pct = d.used_percent
            mount = d.mount_point.rstrip("\\")
            drive_title = f"Local Disk ({mount})" if ":" in mount else f"System Volume ({mount})"
            self.disk_card.drive_label.setText(drive_title)
            self.disk_card.value_label.setText(f"{pct:.1f}%")
            self.disk_card.avail_value.setText(_format_gb_headline(d.free_bytes))
            self.disk_card.subtext_label.setText(f"{_format_gb_headline(d.total_bytes)} total")
            self.disk_card.used_label.setText(f"Used {d.used_display}")
            self.disk_card.progress_bar.setValue(int(pct))
        else:
            self.disk_card.value_label.setText("N/A")
            self.disk_card.avail_value.setText("N/A")
            self.disk_card.subtext_label.setText("Unavailable on this platform")
            self.disk_card.progress_bar.setValue(0)

    def _set_chart_category(self, cat: str) -> None:
        self._chart_category = cat
        self.refresh_activity_chart()

    def _set_chart_days(self, days: int) -> None:
        self._chart_days = days
        self.refresh_activity_chart()

    @Slot()
    def refresh_activity_chart(self) -> None:
        """Reload aggregated daily bar series for the selected category and timeframe."""
        series, total_bytes, op_count = self._activity_store.aggregate_daily(
            days=self._chart_days,
            category=self._chart_category,
            now=datetime.now(UTC),
        )
        self.lbl_chart_total.setText(format_bytes(total_bytes))
        noun = "operation" if op_count == 1 else "operations"
        self.lbl_chart_ops.setText(f"{op_count} {noun}")
        self.activity_chart.set_series(series)

    @Slot()
    def _copy_hardware_info(self) -> None:
        lines = [
            f"Device: {self._hw_value_labels['device'].text()}",
            f"CPU: {self._hw_value_labels['cpu'].text()}",
            f"Memory: {self._hw_value_labels['memory'].text()}",
            f"GPU: {self._hw_value_labels['gpu'].text()}",
            f"System: {self._hw_value_labels['system'].text()}",
        ]
        cb = QApplication.clipboard()
        if cb is not None:
            cb.setText("\n".join(lines))
            self.btn_copy_hw.setToolTip("Copied to clipboard!")

    @Slot()
    def _show_memory_info_dialog(self) -> None:
        QMessageBox.information(
            self,
            "About Memory Cleanup",
            "Quick Clean executes native Windows memory optimization "
            "(emptying working sets, flushing system file cache, modified list, standby list, "
            "combined list, registry cache, and volume buffers) using your saved configuration.\n\n"
            "Click Advanced Clean to customize individual memory areas, exclusions, and "
            "scheduled/low-RAM triggers.",
        )

    @Slot()
    def _on_quick_clean_clicked(self) -> None:
        if self._memory_service is None:
            self.open_advanced_memory_requested.emit()
            return
        if self._clean_worker is not None and self._clean_worker.isRunning():
            return

        mask = (
            self._config_mgr.config.memory_areas_mask
            if self._config_mgr and self._config_mgr.config.memory_areas_mask > 0
            else WIN_MEMORY_CLEANER_DEFAULT_MASK
        )
        allow_uac = (
            not self._memory_service.is_elevated() and self._memory_service.has_mem_helper()
        )
        self.btn_quick_clean.setEnabled(False)
        self.btn_quick_clean.setText("Cleaning\u2026")
        self.lbl_mem_clean_detail.setText("Running native memory cleanup pass\u2026")

        self._clean_worker = MemoryCleanWorker(
            service=self._memory_service,
            operations=mask,
            allow_uac_elevation=allow_uac,
            reason="Manual",
            parent=self,
        )
        self._clean_worker.clean_finished.connect(self._on_quick_clean_finished)
        self._clean_worker.clean_failed.connect(self._on_quick_clean_failed)
        self._clean_worker.start()

    @Slot(object)
    def _on_quick_clean_finished(self, result: object) -> None:
        self.btn_quick_clean.setEnabled(True)
        self.btn_quick_clean.setText("Quick Clean")
        if isinstance(result, JcMemoryCleanExResult):
            b_pct = result.before_details.memory_load_percent
            a_pct = result.after_details.memory_load_percent
            self.lbl_mem_clean_caption.setText("Last Quick Clean available delta")
            self.lbl_mem_clean_value.setText(result.available_delta_display)
            standby_b = result.before_details.standby_bytes
            standby_a = result.after_details.standby_bytes
            detail = (
                f"In Use: {b_pct}% \u2192 {a_pct}%  \u2022  Duration: {result.total_duration_ms} ms"
            )
            if standby_b > 0 or standby_a > 0:
                from junkscleaner.native.types import format_signed_bytes

                detail = (
                    f"In Use: {b_pct}% \u2192 {a_pct}%  \u2022  "
                    f"Standby: {format_signed_bytes(standby_a - standby_b)}  \u2022  "
                    f"{result.total_duration_ms} ms"
                )
            self.lbl_mem_clean_detail.setText(detail)
        self.refresh_activity_chart()
        self.memory_cleaned.emit(result)

    @Slot(str)
    def _on_quick_clean_failed(self, error_msg: str) -> None:
        self.btn_quick_clean.setEnabled(True)
        self.btn_quick_clean.setText("Quick Clean")
        self.lbl_mem_clean_detail.setText("Quick Clean stopped.")
        QMessageBox.warning(self, "Quick Clean Notice", error_msg)

    def shutdown(self) -> None:
        """Wait deterministically for active Quick Clean worker before exit."""
        if self._clean_worker is not None and self._clean_worker.isRunning():
            self._clean_worker.wait(3000)
