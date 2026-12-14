"""Disk Space hub page housing Deep Cleanup, Large Files, Duplicates, and Space Analysis."""

from __future__ import annotations

from junkscleaner.native.ffi import NativeCore
from junkscleaner.resources.assets import (
    load_themed_svg_icon,
)
from junkscleaner.services.disk_space import DiskSpaceService
from junkscleaner.views.disk_space_tabs.deep_cleanup_tab import DeepCleanupTab
from junkscleaner.views.disk_space_tabs.duplicate_cleanup_tab import DuplicateCleanupTab
from junkscleaner.views.disk_space_tabs.large_files_tab import LargeFilesTab
from junkscleaner.views.disk_space_tabs.space_analysis_tab import SpaceAnalysisTab
from junkscleaner.views.flow_layout import FlowLayout
from PySide6.QtCore import Signal, Slot
from PySide6.QtWidgets import (
    QButtonGroup,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)


class DiskSpacePage(QWidget):
    """Unified Disk Space page switching smoothly across all 4 storage workflows."""

    cleanup_completed = Signal(object)  # Emits JcCleanupReport for Activity Log & Dashboard

    TAB_KEYS = ("deep", "large", "duplicates", "analysis")

    def __init__(
        self,
        service: DiskSpaceService | None = None,
        native_core: NativeCore | None = None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.service = service or DiskSpaceService(native_core=native_core)
        self._theme_name = "dark"
        self._tab_buttons: dict[str, QPushButton] = {}
        self._tab_icons: dict[str, str] = {
            "deep": "broom.svg",
            "large": "file-large.svg",
            "duplicates": "duplicates.svg",
            "analysis": "pie-chart.svg",
        }

        self._setup_ui()
        self.set_theme("dark")

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(28, 24, 28, 24)
        layout.setSpacing(14)

        # ── Header ─────────────────────────────────────────────────────
        header_row = QHBoxLayout()
        header_row.setSpacing(12)

        header_text = QVBoxLayout()
        header_text.setSpacing(3)
        title = QLabel("Disk Space")
        title.setObjectName("PageTitle")
        header_text.addWidget(title)

        subtitle = QLabel(
            "Deep junk cleanup, large file inspection, SHA-256 duplicates, and disk space analysis"
        )
        subtitle.setObjectName("PageSubtitle")
        header_text.addWidget(subtitle)
        header_row.addLayout(header_text, 1)
        layout.addLayout(header_row)

        # ── Sub-navigation tabs ────────────────────────────────────────
        sub_nav_row = FlowLayout(h_spacing=8, v_spacing=8)
        self._sub_tab_group = QButtonGroup(self)
        self._sub_tab_group.setExclusive(True)

        tab_defs = (
            ("deep", "Deep Cleanup"),
            ("large", "Large File Cleanup"),
            ("duplicates", "Duplicate Cleanup"),
            ("analysis", "Disk Space Analysis"),
        )
        for idx, (key, label) in enumerate(tab_defs):
            btn = QPushButton(f" {label}")
            btn.setObjectName("DiskSubTab")
            btn.setCheckable(True)
            btn.setChecked(idx == 0)
            btn.clicked.connect(lambda _=False, k=key: self.switch_to_tab(k))
            self._sub_tab_group.addButton(btn, idx)
            self._tab_buttons[key] = btn
            sub_nav_row.addWidget(btn)

        layout.addLayout(sub_nav_row)

        # ── Sub-view stack ─────────────────────────────────────────────
        self.sub_stack = QStackedWidget()
        self.deep_tab = DeepCleanupTab(service=self.service, parent=self)
        self.large_tab = LargeFilesTab(service=self.service, parent=self)
        self.duplicates_tab = DuplicateCleanupTab(service=self.service, parent=self)
        self.analysis_tab = SpaceAnalysisTab(service=self.service, parent=self)

        self.deep_tab.cleanup_completed.connect(self.cleanup_completed.emit)
        self.large_tab.cleanup_completed.connect(self.cleanup_completed.emit)
        self.duplicates_tab.cleanup_completed.connect(self.cleanup_completed.emit)

        self.sub_stack.addWidget(self.deep_tab)
        self.sub_stack.addWidget(self.large_tab)
        self.sub_stack.addWidget(self.duplicates_tab)
        self.sub_stack.addWidget(self.analysis_tab)
        layout.addWidget(self.sub_stack, 1)

    @Slot(str)
    def switch_to_tab(self, tab_key: str) -> None:
        """Activate a Disk Space tab ('deep', 'large', 'duplicates', or 'analysis')."""
        if tab_key not in self.TAB_KEYS:
            return
        idx = self.TAB_KEYS.index(tab_key)
        self.sub_stack.setCurrentIndex(idx)
        btn = self._tab_buttons.get(tab_key)
        if btn is not None and not btn.isChecked():
            btn.setChecked(True)
        self._apply_subtab_icons()

    def _apply_subtab_icons(self) -> None:
        is_light = self._theme_name.lower() == "light"
        muted = "#7a766e" if is_light else "#8a8784"
        active_color = "#c0392b" if is_light else "#e8e6e3"
        cur_idx = self.sub_stack.currentIndex()
        for idx, key in enumerate(self.TAB_KEYS):
            btn = self._tab_buttons[key]
            icon_file = self._tab_icons[key]
            btn.setIcon(
                load_themed_svg_icon(
                    icon_file,
                    16,
                    active_color if idx == cur_idx else muted,
                )
            )

    def set_theme(self, theme_name: str) -> None:
        """Propagate Dark/Light theme styling across sub-tabs and all 4 child tabs."""
        self._theme_name = theme_name
        self._apply_subtab_icons()
        self.deep_tab.set_theme(theme_name)
        self.large_tab.set_theme(theme_name)
        self.duplicates_tab.set_theme(theme_name)
        self.analysis_tab.set_theme(theme_name)

    def shutdown(self) -> None:
        """Gracefully stop any active scans or cleanups across all Disk Space tabs."""
        self.deep_tab.shutdown()
        self.large_tab.shutdown()
        self.duplicates_tab.shutdown()
        self.analysis_tab.shutdown()
