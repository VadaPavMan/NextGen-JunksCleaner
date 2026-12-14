"""Network Test page hosting Overview & Wi-Fi, Speed Test, Ping & Traceroute, and LAN Audit."""

from __future__ import annotations

from junkscleaner.resources.assets import load_themed_svg_icon
from junkscleaner.services.network import NetworkService
from junkscleaner.views.flow_layout import FlowLayout
from junkscleaner.views.network_tabs.diagnostics_tab import NetworkDiagnosticsTab
from junkscleaner.views.network_tabs.lan_security_tab import LanSecurityTab
from junkscleaner.views.network_tabs.overview_tab import NetworkOverviewTab
from junkscleaner.views.network_tabs.speed_test_tab import SpeedTestTab
from PySide6.QtCore import Slot
from PySide6.QtWidgets import (
    QButtonGroup,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)


class NetworkPage(QWidget):
    """Comprehensive Network Test, Wi-Fi Details, Speed Test & LAN Security view."""

    TAB_KEYS = ("overview", "speed", "diagnostics", "lan")

    def __init__(
        self,
        service: NetworkService,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self._theme_name = "dark"
        self._tab_buttons: dict[str, QPushButton] = {}
        self._initial_loaded = False
        self._setup_ui()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(28, 24, 28, 24)
        layout.setSpacing(14)

        # ── Header ──────────────────────────────────────────────────────
        header_row = QHBoxLayout()
        header_row.setSpacing(12)

        header_text = QVBoxLayout()
        header_text.setSpacing(3)
        title = QLabel("Network Test")
        title.setObjectName("PageTitle")
        header_text.addWidget(title)

        subtitle = QLabel(
            "Wi-Fi & adapter telemetry, speed testing, ping/traceroute, and local LAN security"
        )
        subtitle.setObjectName("PageSubtitle")
        header_text.addWidget(subtitle)
        header_row.addLayout(header_text, 1)
        layout.addLayout(header_row)

        # ── Sub-navigation tabs ─────────────────────────────────────────
        sub_nav_row = FlowLayout(h_spacing=8, v_spacing=8)
        self._sub_tab_group = QButtonGroup(self)
        self._sub_tab_group.setExclusive(True)

        tab_defs = (
            ("overview", "Overview && Wi-Fi"),
            ("speed", "Speed Test"),
            ("diagnostics", "Ping && Traceroute"),
            ("lan", "LAN Devices && Security"),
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

        # ── Sub-view stack ──────────────────────────────────────────────
        self.sub_stack = QStackedWidget()
        self.overview_tab = NetworkOverviewTab(service=self.service, parent=self)
        self.speed_tab = SpeedTestTab(service=self.service, parent=self)
        self.diagnostics_tab = NetworkDiagnosticsTab(service=self.service, parent=self)
        self.lan_tab = LanSecurityTab(service=self.service, parent=self)

        self.sub_stack.addWidget(self.overview_tab)
        self.sub_stack.addWidget(self.speed_tab)
        self.sub_stack.addWidget(self.diagnostics_tab)
        self.sub_stack.addWidget(self.lan_tab)
        layout.addWidget(self.sub_stack, 1)

        self._apply_theme_icons()

    def showEvent(self, event) -> None:
        super().showEvent(event)
        if not self._initial_loaded:
            self._initial_loaded = True
            self.overview_tab.refresh_overview()
            self.lan_tab.refresh_connections()

    @Slot(str)
    def switch_to_tab(self, tab_key: str) -> None:
        """Activate a Network Test sub-tab ('overview', 'speed', 'diagnostics', 'lan')."""
        if tab_key not in self.TAB_KEYS:
            return
        idx = self.TAB_KEYS.index(tab_key)
        self.sub_stack.setCurrentIndex(idx)
        btn = self._tab_buttons.get(tab_key)
        if btn is not None and not btn.isChecked():
            btn.setChecked(True)
        self._apply_theme_icons()

    def _apply_theme_icons(self) -> None:
        is_light = self._theme_name.lower() == "light"
        muted = "#7a766e" if is_light else "#8a8784"
        active_color = "#c0392b" if is_light else "#e8e6e3"
        icon_map = {
            "overview": "wifi.svg",
            "speed": "pie-chart.svg",
            "diagnostics": "sliders.svg",
            "lan": "shield-check.svg",
        }
        for key, icon_file in icon_map.items():
            btn = self._tab_buttons.get(key)
            if btn is not None:
                tint = active_color if btn.isChecked() else muted
                btn.setIcon(load_themed_svg_icon(icon_file, 15, tint))

    def set_theme(self, theme_name: str) -> None:
        self._theme_name = theme_name
        self._apply_theme_icons()
        self.overview_tab.set_theme(theme_name)
        self.speed_tab.set_theme(theme_name)
        self.diagnostics_tab.set_theme(theme_name)
        self.lan_tab.set_theme(theme_name)

    def shutdown(self) -> None:
        self.overview_tab.shutdown()
        self.speed_tab.shutdown()
        self.diagnostics_tab.shutdown()
        self.lan_tab.shutdown()
