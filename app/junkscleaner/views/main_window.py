"""Main application window for JunksCleaner."""

from junkscleaner.core.config import ConfigManager
from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import JcSystemSnapshot
from junkscleaner.resources.assets import get_asset_path, load_themed_svg_pixmap
from junkscleaner.resources.theme import get_stylesheet
from junkscleaner.services.cleaner import JunkCleanerService
from junkscleaner.services.disk_space import DiskSpaceService
from junkscleaner.services.memory import MemoryAutoOptimizer, MemoryCleanerService
from junkscleaner.services.monitor import SystemMonitorService
from junkscleaner.services.network import NetworkService
from junkscleaner.services.uninstaller import UninstallerService
from junkscleaner.views.activity_page import ActivityPage
from junkscleaner.views.cleaner_page import CleanerPage
from junkscleaner.views.dashboard_page import DashboardPage
from junkscleaner.views.disk_space_page import DiskSpacePage
from junkscleaner.views.memory_page import MemoryPage
from junkscleaner.views.network_page import NetworkPage
from junkscleaner.views.settings_page import SettingsPage
from junkscleaner.views.uninstaller_page import UninstallerPage
from junkscleaner.workers.memory_worker import GlobalHotkeyController
from PySide6.QtCore import QEasingCurve, QObject, QSize, Qt, QVariantAnimation, Signal, Slot
from PySide6.QtGui import QCloseEvent, QIcon, QPixmap, QResizeEvent, QShowEvent, QTransform
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QPushButton,
    QScrollArea,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)


class MonitorBridge(QObject):
    """Bridge relaying worker callbacks safely into Qt main thread via signals."""

    snapshot_ready = Signal(object)
    telemetry_ready = Signal(object)


class MainWindow(QMainWindow):
    """Main application window with sidebar navigation."""

    SIDEBAR_EXPANDED_WIDTH = 232
    SIDEBAR_COLLAPSED_WIDTH = 66
    RESPONSIVE_BREAKPOINT = 980

    def __init__(
        self,
        native_core: NativeCore,
        config_mgr: ConfigManager,
        monitor_service: SystemMonitorService,
        cleaner_service: JunkCleanerService,
        memory_service: MemoryCleanerService | None = None,
        uninstaller_service: UninstallerService | None = None,
        disk_space_service: DiskSpaceService | None = None,
        network_service: NetworkService | None = None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.native_core = native_core
        self.config_mgr = config_mgr
        self.monitor_service = monitor_service
        self.cleaner_service = cleaner_service
        self.memory_service = memory_service or MemoryCleanerService(
            native_core=self.native_core,
            config_mgr=self.config_mgr,
        )
        self.uninstaller_service = uninstaller_service or UninstallerService(
            native_core=self.native_core
        )
        self.disk_space_service = disk_space_service or DiskSpaceService(
            native_core=self.native_core
        )
        self.network_service = network_service or NetworkService(native_core=self.native_core)

        self.setWindowTitle("JunksCleaner - NextGen System Utility")
        self.setWindowIcon(QIcon(get_asset_path("appicon.png")))
        screen = QApplication.primaryScreen()
        if screen is not None:
            avail = screen.availableGeometry()
            init_w = min(1140, max(780, int(avail.width() * 0.85)))
            init_h = min(740, max(540, int(avail.height() * 0.85)))
            min_w = min(760, max(640, avail.width() - 40))
            min_h = min(520, max(440, avail.height() - 40))
        else:
            init_w, init_h = 1060, 680
            min_w, min_h = 760, 520
        self.resize(init_w, init_h)
        self.setMinimumSize(min_w, min_h)

        # Bridge for thread-safe telemetry updates & scheduled memory automation
        self.bridge = MonitorBridge()
        self._sidebar_collapsed = False
        self._manual_sidebar_state: bool | None = None
        self._theme_name = self.config_mgr.config.theme
        self._sidebar_sections: list[QLabel] = []
        self._sidebar_dividers: list[QFrame] = []
        self._nav_buttons: list[QPushButton] = []
        self._sidebar_anim: QVariantAnimation | None = None
        self._auto_optimizer = MemoryAutoOptimizer()
        self._hotkey_ctrl = GlobalHotkeyController(QApplication.instance(), parent=self)
        self._hotkey_ctrl.triggered.connect(
            lambda: self.memory_page.run_background_optimization("Hotkey")
        )

        self._setup_ui()
        self._apply_theme(self.config_mgr.config.theme)
        self.set_sidebar_collapsed(self.width() < self.RESPONSIVE_BREAKPOINT, animate=False)
        self._sync_memory_hotkey()

        # Connect telemetry bridge
        self.bridge.snapshot_ready.connect(self.dashboard_page.update_snapshot)
        self.bridge.snapshot_ready.connect(self.memory_page.update_snapshot)
        self.bridge.snapshot_ready.connect(self._evaluate_memory_auto_optimization)
        self.bridge.telemetry_ready.connect(self.dashboard_page.update_device_telemetry)
        self.monitor_service.subscribe(self._on_monitor_snapshot)
        self.monitor_service.subscribe_telemetry(self._on_monitor_telemetry)
        self.monitor_service.start()

    @staticmethod
    def _wrap_scroll(widget: QWidget) -> QScrollArea:
        """Wrap view page in responsive scroll container to support any window size."""
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.NoFrame)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        scroll.setVerticalScrollBarPolicy(Qt.ScrollBarAsNeeded)
        scroll.setWidget(widget)
        return scroll

    def _setup_ui(self) -> None:
        central_widget = QWidget()
        central_widget.setObjectName("CentralWidget")
        self.setCentralWidget(central_widget)

        main_layout = QHBoxLayout(central_widget)
        main_layout.setContentsMargins(0, 0, 0, 0)
        main_layout.setSpacing(0)

        # ── Sidebar (Categorized + Collapsible Responsive Rail) ─────
        self.sidebar = QFrame()
        self.sidebar.setObjectName("Sidebar")
        self.sidebar.setFixedWidth(self.SIDEBAR_EXPANDED_WIDTH)
        sidebar_layout = QVBoxLayout(self.sidebar)
        sidebar_layout.setContentsMargins(0, 0, 0, 0)
        sidebar_layout.setSpacing(0)

        # Brand header + sidebar collapse/expand button
        brand_frame = QWidget()
        self._brand_layout = QHBoxLayout(brand_frame)
        self._brand_layout.setContentsMargins(14, 16, 12, 14)
        self._brand_layout.setSpacing(10)

        self._logo_label = QLabel()
        app_icon_pixmap = QPixmap(get_asset_path("appicon.png"))
        if not app_icon_pixmap.isNull():
            self._logo_label.setPixmap(
                app_icon_pixmap.scaled(32, 32, Qt.KeepAspectRatio, Qt.SmoothTransformation)
            )
        self._logo_label.setFixedSize(32, 32)
        self._logo_label.setToolTip("JunksCleaner - System Utility")

        self._brand_text_widget = QWidget()
        brand_text = QVBoxLayout(self._brand_text_widget)
        brand_text.setSpacing(1)
        brand_text.setContentsMargins(0, 0, 0, 0)
        title_label = QLabel("JunksCleaner")
        title_label.setObjectName("AppTitle")
        subtitle_label = QLabel("System Utility")
        subtitle_label.setObjectName("SidebarSubtitle")
        brand_text.addWidget(title_label)
        brand_text.addWidget(subtitle_label)

        self.btn_toggle_sidebar = QPushButton()
        self.btn_toggle_sidebar.setObjectName("SidebarToggleBtn")
        self.btn_toggle_sidebar.setFixedSize(28, 28)
        self.btn_toggle_sidebar.setCursor(Qt.PointingHandCursor)
        self.btn_toggle_sidebar.setToolTip("Collapse sidebar")
        self.btn_toggle_sidebar.clicked.connect(self._toggle_sidebar_manual)

        self._brand_layout.addWidget(self._logo_label)
        self._brand_layout.addWidget(self._brand_text_widget, 1)
        self._brand_layout.addWidget(self.btn_toggle_sidebar)
        sidebar_layout.addWidget(brand_frame)

        # Separator
        sep = QFrame()
        sep.setObjectName("SidebarSeparator")
        sep.setFixedHeight(1)
        sidebar_layout.addWidget(sep)

        # Scrollable categorized navigation list
        nav_scroll = QScrollArea()
        nav_scroll.setObjectName("SidebarScroll")
        nav_scroll.setWidgetResizable(True)
        nav_scroll.setFrameShape(QFrame.NoFrame)
        nav_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        nav_scroll.setVerticalScrollBarPolicy(Qt.ScrollBarAsNeeded)

        nav_container = QWidget()
        nav_container.setObjectName("SidebarNavContainer")
        nav_layout = QVBoxLayout(nav_container)
        nav_layout.setContentsMargins(0, 8, 0, 8)
        nav_layout.setSpacing(2)

        self.nav_group = QButtonGroup(self)
        self.nav_group.setExclusive(True)

        # Top overview item
        self.btn_dashboard = self._create_nav_button("Dashboard", "dashboard.png", 0)
        nav_layout.addWidget(self.btn_dashboard)

        # Storage & Cleanup
        self._add_sidebar_section(nav_layout, "STORAGE & CLEANUP")
        self.btn_cleaner = self._create_nav_button("Junk Cleaner", "clean.png", 1)
        self.btn_disk_space = self._create_nav_button("Disk Space", "diskspace.png", 2)
        nav_layout.addWidget(self.btn_cleaner)
        nav_layout.addWidget(self.btn_disk_space)

        # System Tools
        self._add_sidebar_section(nav_layout, "SYSTEM TOOLS")
        self.btn_memory = self._create_nav_button("Clean Memory", "ram.png", 3)
        self.btn_uninstaller = self._create_nav_button("Uninstaller", "uninstaller.png", 4)
        nav_layout.addWidget(self.btn_memory)
        nav_layout.addWidget(self.btn_uninstaller)

        # Network & Logs
        self._add_sidebar_section(nav_layout, "NETWORK & LOGS")
        self.btn_network = self._create_nav_button("Network Test", "network.png", 5)
        self.btn_activity = self._create_nav_button("Activity Log", "activitylog.png", 6)
        nav_layout.addWidget(self.btn_network)
        nav_layout.addWidget(self.btn_activity)

        # Application
        self._add_sidebar_section(nav_layout, "APPLICATION")
        self.btn_settings = self._create_nav_button("Settings", "settings.png", 7)
        nav_layout.addWidget(self.btn_settings)

        nav_layout.addStretch()
        nav_scroll.setWidget(nav_container)
        sidebar_layout.addWidget(nav_scroll, 1)

        # Sidebar footer — engine status (expanded details / collapsed indicator dot)
        footer_sep = QFrame()
        footer_sep.setObjectName("SidebarSeparator")
        footer_sep.setFixedHeight(1)
        sidebar_layout.addWidget(footer_sep)

        footer = QWidget()
        footer_layout = QVBoxLayout(footer)
        footer_layout.setContentsMargins(14, 10, 14, 12)
        footer_layout.setSpacing(2)

        self._footer_expanded_widget = QWidget()
        fe_layout = QVBoxLayout(self._footer_expanded_widget)
        fe_layout.setContentsMargins(0, 0, 0, 0)
        fe_layout.setSpacing(2)
        status_line = QLabel("Native Core Active")
        status_line.setObjectName("BadgeGreen")
        status_line.setStyleSheet(
            "color: #27ae60; font-size: 11px; font-weight: 700; "
            "background: transparent; border: none; padding: 0;"
        )
        engine_line = QLabel("C ABI Engine v1.0.0")
        engine_line.setStyleSheet("color: #6b6966; font-size: 11px; font-weight: 500;")
        fe_layout.addWidget(status_line)
        fe_layout.addWidget(engine_line)

        self._footer_compact_dot = QLabel("●")
        self._footer_compact_dot.setAlignment(Qt.AlignCenter)
        self._footer_compact_dot.setToolTip("Native Core Active • C ABI Engine v1.0.0")
        self._footer_compact_dot.setStyleSheet(
            "color: #27ae60; font-size: 13px; background: transparent; border: none;"
        )
        self._footer_compact_dot.setVisible(False)

        footer_layout.addWidget(self._footer_expanded_widget)
        footer_layout.addWidget(self._footer_compact_dot)
        sidebar_layout.addWidget(footer)

        main_layout.addWidget(self.sidebar)

        # ── Main content area ────────────────────────────────────────
        self.stack = QStackedWidget()

        capabilities = None
        try:
            capabilities = self.native_core.get_capabilities()
        except Exception:
            pass

        self.dashboard_page = DashboardPage(
            capabilities=capabilities,
            memory_service=self.memory_service,
            monitor_service=self.monitor_service,
            config_mgr=self.config_mgr,
        )
        self.cleaner_page = CleanerPage(service=self.cleaner_service)
        self.disk_space_page = DiskSpacePage(service=self.disk_space_service)
        self.memory_page = MemoryPage(
            service=self.memory_service,
            confirm_advanced=self.config_mgr.config.confirm_before_memory_clean,
            config_mgr=self.config_mgr,
        )
        self.activity_page = ActivityPage(
            service=self.cleaner_service,
            memory_service=self.memory_service,
            uninstaller_service=self.uninstaller_service,
            disk_space_service=self.disk_space_service,
        )
        self.settings_page = SettingsPage(
            config_mgr=self.config_mgr,
            monitor_service=self.monitor_service,
        )
        self.uninstaller_page = UninstallerPage(service=self.uninstaller_service)
        self.network_page = NetworkPage(service=self.network_service)

        self.dashboard_page.open_advanced_memory_requested.connect(self.btn_memory.click)
        self.dashboard_page.open_activity_log_requested.connect(self.btn_activity.click)
        self.dashboard_page.open_space_analyzer_requested.connect(self._open_disk_space_analysis)
        self.dashboard_page.memory_cleaned.connect(self._on_any_maintenance_completed)
        self.cleaner_page.cleanup_completed.connect(self._on_any_maintenance_completed)
        self.disk_space_page.cleanup_completed.connect(self._on_any_maintenance_completed)
        self.memory_page.memory_cleaned.connect(self._on_any_maintenance_completed)
        self.memory_page.auto_settings_changed.connect(self._sync_memory_hotkey)
        self.uninstaller_page.cleanup_completed.connect(self._on_any_maintenance_completed)
        self.settings_page.theme_changed.connect(self._apply_theme)

        self.stack.addWidget(self._wrap_scroll(self.dashboard_page))
        self.stack.addWidget(self._wrap_scroll(self.cleaner_page))
        self.stack.addWidget(self._wrap_scroll(self.disk_space_page))
        self.stack.addWidget(self._wrap_scroll(self.memory_page))
        self.stack.addWidget(self._wrap_scroll(self.uninstaller_page))
        self.stack.addWidget(self._wrap_scroll(self.network_page))
        self.stack.addWidget(self._wrap_scroll(self.activity_page))
        self.stack.addWidget(self._wrap_scroll(self.settings_page))

        main_layout.addWidget(self.stack)

        self.btn_dashboard.setChecked(True)

    def _add_sidebar_section(self, nav_layout: QVBoxLayout, title: str) -> None:
        divider = QFrame()
        divider.setObjectName("SidebarDivider")
        divider.setFixedHeight(1)
        nav_layout.addWidget(divider)
        self._sidebar_dividers.append(divider)

        header = QLabel(title)
        header.setObjectName("SidebarSection")
        nav_layout.addWidget(header)
        self._sidebar_sections.append(header)

    def _create_nav_button(self, label: str, icon_filename: str, index: int) -> QPushButton:
        btn = QPushButton(f"  {label}")
        btn.setObjectName("NavButton")
        btn.setProperty("nav_label", label)
        btn.setProperty("collapsed", False)
        btn.setCheckable(True)
        btn.setToolTip(label)
        icon_path = get_asset_path(icon_filename)
        btn.setIcon(QIcon(icon_path))
        btn.setIconSize(QSize(28, 28))
        btn.clicked.connect(lambda: self.stack.setCurrentIndex(index))
        self.nav_group.addButton(btn, index)
        self._nav_buttons.append(btn)
        return btn

    def is_sidebar_collapsed(self) -> bool:
        """Return whether the navigation sidebar is currently in icon-rail mode."""
        return self._sidebar_collapsed

    def _refresh_toggle_icon(self) -> None:
        fg = "#2c2a26" if self._theme_name.lower() == "light" else "#e8e6e3"
        pm = load_themed_svg_pixmap("chevron-right.svg", 16, fg)
        if not self._sidebar_collapsed and not pm.isNull():
            pm = pm.transformed(QTransform().rotate(180), Qt.SmoothTransformation)
        self.btn_toggle_sidebar.setIcon(QIcon(pm))
        self.btn_toggle_sidebar.setIconSize(QSize(15, 15))
        self.btn_toggle_sidebar.setToolTip(
            "Expand sidebar" if self._sidebar_collapsed else "Collapse sidebar"
        )

    @Slot()
    def _toggle_sidebar_manual(self) -> None:
        target = not self._sidebar_collapsed
        self._manual_sidebar_state = target
        self.set_sidebar_collapsed(target, animate=True)

    def set_sidebar_collapsed(self, collapsed: bool, *, animate: bool = True) -> None:
        """Switch sidebar cleanly between expanded categorized view and compact icon rail."""
        target_width = (
            self.SIDEBAR_COLLAPSED_WIDTH if collapsed else self.SIDEBAR_EXPANDED_WIDTH
        )
        if self._sidebar_collapsed == collapsed and self.sidebar.width() == target_width:
            return
        self._sidebar_collapsed = collapsed

        self._logo_label.setVisible(not collapsed)
        self._brand_text_widget.setVisible(not collapsed)
        if collapsed:
            self._brand_layout.setContentsMargins(0, 14, 0, 14)
            self._brand_layout.setAlignment(Qt.AlignCenter)
        else:
            self._brand_layout.setContentsMargins(14, 16, 12, 14)
            self._brand_layout.setAlignment(Qt.AlignVCenter)

        for hdr in self._sidebar_sections:
            hdr.setVisible(not collapsed)

        for btn in self._nav_buttons:
            label = str(btn.property("nav_label") or "")
            btn.setText("" if collapsed else f"  {label}")
            btn.setProperty("collapsed", collapsed)
            btn.style().unpolish(btn)
            btn.style().polish(btn)

        self._footer_expanded_widget.setVisible(not collapsed)
        self._footer_compact_dot.setVisible(collapsed)
        self._refresh_toggle_icon()

        if self._sidebar_anim is not None:
            self._sidebar_anim.stop()

        is_offscreen = QApplication.platformName().lower() == "offscreen"
        if not animate or is_offscreen:
            self.sidebar.setFixedWidth(target_width)
            return

        anim = QVariantAnimation(self)
        anim.setDuration(140)
        anim.setStartValue(self.sidebar.width())
        anim.setEndValue(target_width)
        anim.setEasingCurve(QEasingCurve.OutCubic)
        anim.valueChanged.connect(lambda val: self.sidebar.setFixedWidth(int(val)))
        self._sidebar_anim = anim
        anim.start()

    def _sync_responsive_sidebar(self, width: int) -> None:
        if self._manual_sidebar_state is None:
            self.set_sidebar_collapsed(width < self.RESPONSIVE_BREAKPOINT, animate=False)

    def showEvent(self, event: QShowEvent) -> None:
        super().showEvent(event)
        self._sync_responsive_sidebar(self.width())

    def resizeEvent(self, event: QResizeEvent) -> None:
        """Automatically collapse/expand sidebar at narrow widths unless manually pinned."""
        super().resizeEvent(event)
        self._sync_responsive_sidebar(event.size().width())

    def _on_monitor_snapshot(self, snap: JcSystemSnapshot) -> None:
        """Invoked on worker thread, emits signal to main thread."""
        self.bridge.snapshot_ready.emit(snap)

    def _on_monitor_telemetry(self, telemetry: object) -> None:
        """Invoked on worker thread, emits extended device telemetry to main thread."""
        self.bridge.telemetry_ready.emit(telemetry)

    @Slot()
    def _open_disk_space_analysis(self) -> None:
        self.btn_disk_space.click()
        self.disk_space_page.switch_to_tab("analysis")

    @Slot(object)
    def _on_any_maintenance_completed(self, _result: object = None) -> None:
        self.activity_page.refresh()
        self.dashboard_page.refresh_activity_chart()

    @Slot(object)
    def _evaluate_memory_auto_optimization(self, snap: JcSystemSnapshot) -> None:
        """Evaluate scheduled interval and low-memory triggers when enabled."""
        cfg = self.config_mgr.config
        if cfg.memory_auto_interval_hours <= 0 and cfg.memory_auto_low_free_percent <= 0:
            return
        if not snap or snap.memory_total_bytes <= 0:
            return
        free_pct = (snap.memory_available_bytes / snap.memory_total_bytes) * 100.0
        reason = self._auto_optimizer.evaluate(
            free_percent=free_pct,
            interval_hours=cfg.memory_auto_interval_hours,
            low_free_percent=cfg.memory_auto_low_free_percent,
        )
        if reason:
            self.memory_page.run_background_optimization(reason=reason)

    @Slot()
    def _sync_memory_hotkey(self) -> None:
        cfg = self.config_mgr.config
        if cfg.memory_hotkey_enabled:
            self._hotkey_ctrl.register(cfg.memory_hotkey)
        else:
            self._hotkey_ctrl.unregister()

    @Slot(str)
    def _apply_theme(self, theme_name: str) -> None:
        self._theme_name = theme_name
        qss = get_stylesheet(theme_name)
        app = QApplication.instance()
        if app is not None:
            try:
                scheme = (
                    Qt.ColorScheme.Light
                    if theme_name.lower() == "light"
                    else Qt.ColorScheme.Dark
                )
                app.styleHints().setColorScheme(scheme)
            except Exception:
                pass
            app.setStyleSheet(qss)
        self.setStyleSheet(qss)
        self.dashboard_page.set_theme(theme_name)
        self.disk_space_page.set_theme(theme_name)
        self.uninstaller_page.set_theme(theme_name)
        self.network_page.set_theme(theme_name)
        self._refresh_toggle_icon()

    def closeEvent(self, event: QCloseEvent) -> None:
        """Ensure clean shutdown of background services and threads."""
        if self._sidebar_anim is not None:
            self._sidebar_anim.stop()
        self._hotkey_ctrl.unregister()
        self.monitor_service.unsubscribe(self._on_monitor_snapshot)
        self.monitor_service.unsubscribe_telemetry(self._on_monitor_telemetry)
        self.monitor_service.stop()
        self.dashboard_page.shutdown()
        self.disk_space_page.shutdown()
        self.memory_page.shutdown()
        self.uninstaller_page.shutdown()
        self.network_page.shutdown()
        super().closeEvent(event)
