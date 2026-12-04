"""Main application window for JunksCleaner."""

from junkscleaner.core.config import ConfigManager
from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import JcSystemSnapshot
from junkscleaner.resources.assets import get_asset_path
from junkscleaner.resources.theme import get_stylesheet
from junkscleaner.services.cleaner import JunkCleanerService
from junkscleaner.services.memory import MemoryAutoOptimizer, MemoryCleanerService
from junkscleaner.services.monitor import SystemMonitorService
from junkscleaner.services.uninstaller import UninstallerService
from junkscleaner.views.activity_page import ActivityPage
from junkscleaner.views.cleaner_page import CleanerPage
from junkscleaner.views.dashboard_page import DashboardPage
from junkscleaner.views.memory_page import MemoryPage
from junkscleaner.views.settings_page import SettingsPage
from junkscleaner.views.uninstaller_page import UninstallerPage
from junkscleaner.workers.memory_worker import GlobalHotkeyController
from PySide6.QtCore import QObject, QSize, Qt, Signal, Slot
from PySide6.QtGui import QCloseEvent, QIcon, QPixmap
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


class MainWindow(QMainWindow):
    """Main application window with sidebar navigation."""

    def __init__(
        self,
        native_core: NativeCore,
        config_mgr: ConfigManager,
        monitor_service: SystemMonitorService,
        cleaner_service: JunkCleanerService,
        memory_service: MemoryCleanerService | None = None,
        uninstaller_service: UninstallerService | None = None,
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

        self.setWindowTitle("JunksCleaner - NextGen System Utility")
        self.setWindowIcon(QIcon(get_asset_path("appicon.png")))
        self.resize(1060, 680)
        self.setMinimumSize(880, 560)

        # Bridge for thread-safe telemetry updates & WinMemoryCleaner automation
        self.bridge = MonitorBridge()
        self._auto_optimizer = MemoryAutoOptimizer()
        self._hotkey_ctrl = GlobalHotkeyController(QApplication.instance(), parent=self)
        self._hotkey_ctrl.triggered.connect(
            lambda: self.memory_page.run_background_optimization("Hotkey")
        )

        self._setup_ui()
        self._apply_theme(self.config_mgr.config.theme)
        self._sync_memory_hotkey()

        # Connect telemetry bridge
        self.bridge.snapshot_ready.connect(self.dashboard_page.update_snapshot)
        self.bridge.snapshot_ready.connect(self.memory_page.update_snapshot)
        self.bridge.snapshot_ready.connect(self._evaluate_memory_auto_optimization)
        self.monitor_service.subscribe(self._on_monitor_snapshot)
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

        # ── Sidebar ──────────────────────────────────────────────────
        sidebar = QFrame()
        sidebar.setObjectName("Sidebar")
        sidebar.setFixedWidth(232)
        sidebar_layout = QVBoxLayout(sidebar)
        sidebar_layout.setContentsMargins(0, 0, 0, 0)
        sidebar_layout.setSpacing(0)

        # Brand header
        brand_frame = QWidget()
        brand_layout = QHBoxLayout(brand_frame)
        brand_layout.setContentsMargins(16, 20, 16, 16)
        brand_layout.setSpacing(10)

        logo_label = QLabel()
        app_icon_pixmap = QPixmap(get_asset_path("appicon.png"))
        if not app_icon_pixmap.isNull():
            logo_label.setPixmap(
                app_icon_pixmap.scaled(36, 36, Qt.KeepAspectRatio, Qt.SmoothTransformation)
            )
        logo_label.setFixedSize(36, 36)

        brand_text = QVBoxLayout()
        brand_text.setSpacing(1)
        brand_text.setContentsMargins(0, 0, 0, 0)
        title_label = QLabel("JunksCleaner")
        title_label.setObjectName("AppTitle")
        subtitle_label = QLabel("System Utility")
        subtitle_label.setObjectName("SidebarSubtitle")
        brand_text.addWidget(title_label)
        brand_text.addWidget(subtitle_label)

        brand_layout.addWidget(logo_label)
        brand_layout.addLayout(brand_text)
        brand_layout.addStretch()
        sidebar_layout.addWidget(brand_frame)

        # Separator
        sep = QFrame()
        sep.setObjectName("SidebarSeparator")
        sep.setFixedHeight(1)
        sidebar_layout.addWidget(sep)

        # Navigation
        nav_container = QWidget()
        nav_layout = QVBoxLayout(nav_container)
        nav_layout.setContentsMargins(0, 8, 0, 8)
        nav_layout.setSpacing(2)

        self.nav_group = QButtonGroup(self)
        self.nav_group.setExclusive(True)

        self.btn_dashboard = self._create_nav_button("Dashboard", "dashboard.png", 0)
        self.btn_cleaner = self._create_nav_button("Junk Cleaner", "clean.png", 1)
        self.btn_memory = self._create_nav_button("Clean Memory", "ram.png", 2)
        self.btn_uninstaller = self._create_nav_button("Uninstaller", "uninstaller.png", 3)
        self.btn_activity = self._create_nav_button("Activity Log", "activitylog.png", 4)
        self.btn_settings = self._create_nav_button("Settings", "settings.png", 5)

        nav_layout.addWidget(self.btn_dashboard)
        nav_layout.addWidget(self.btn_cleaner)
        nav_layout.addWidget(self.btn_memory)
        nav_layout.addWidget(self.btn_uninstaller)
        nav_layout.addWidget(self.btn_activity)
        nav_layout.addWidget(self.btn_settings)

        sidebar_layout.addWidget(nav_container)
        sidebar_layout.addStretch()

        # Sidebar footer — engine status (compact)
        footer = QWidget()
        footer_layout = QVBoxLayout(footer)
        footer_layout.setContentsMargins(16, 8, 16, 14)
        footer_layout.setSpacing(2)

        status_line = QLabel("Native Core Active")
        status_line.setObjectName("BadgeGreen")
        status_line.setStyleSheet(
            "color: #27ae60; font-size: 11px; font-weight: 700; "
            "background: transparent; border: none; padding: 0;"
        )
        engine_line = QLabel("C ABI Engine v1.0.0")
        engine_line.setStyleSheet("color: #6b6966; font-size: 11px; font-weight: 500;")

        footer_layout.addWidget(status_line)
        footer_layout.addWidget(engine_line)
        sidebar_layout.addWidget(footer)

        main_layout.addWidget(sidebar)

        # ── Main content area ────────────────────────────────────────
        self.stack = QStackedWidget()

        capabilities = None
        try:
            capabilities = self.native_core.get_capabilities()
        except Exception:
            pass

        self.dashboard_page = DashboardPage(capabilities=capabilities)
        self.cleaner_page = CleanerPage(service=self.cleaner_service)
        self.memory_page = MemoryPage(
            service=self.memory_service,
            confirm_advanced=self.config_mgr.config.confirm_before_memory_clean,
            config_mgr=self.config_mgr,
        )
        self.activity_page = ActivityPage(
            service=self.cleaner_service,
            memory_service=self.memory_service,
            uninstaller_service=self.uninstaller_service,
        )
        self.settings_page = SettingsPage(
            config_mgr=self.config_mgr,
            monitor_service=self.monitor_service,
        )
        self.uninstaller_page = UninstallerPage(service=self.uninstaller_service)

        self.cleaner_page.cleanup_completed.connect(lambda _: self.activity_page.refresh())
        self.memory_page.memory_cleaned.connect(lambda _: self.activity_page.refresh())
        self.memory_page.auto_settings_changed.connect(self._sync_memory_hotkey)
        self.uninstaller_page.cleanup_completed.connect(lambda _: self.activity_page.refresh())
        self.settings_page.theme_changed.connect(self._apply_theme)

        self.stack.addWidget(self._wrap_scroll(self.dashboard_page))
        self.stack.addWidget(self._wrap_scroll(self.cleaner_page))
        self.stack.addWidget(self._wrap_scroll(self.memory_page))
        self.stack.addWidget(self._wrap_scroll(self.uninstaller_page))
        self.stack.addWidget(self._wrap_scroll(self.activity_page))
        self.stack.addWidget(self._wrap_scroll(self.settings_page))

        main_layout.addWidget(self.stack)

        self.btn_dashboard.setChecked(True)

    def _create_nav_button(self, label: str, icon_filename: str, index: int) -> QPushButton:
        btn = QPushButton(f"  {label}")
        btn.setObjectName("NavButton")
        btn.setCheckable(True)
        btn.setToolTip(label)
        icon_path = get_asset_path(icon_filename)
        btn.setIcon(QIcon(icon_path))
        btn.setIconSize(QSize(28, 28))
        btn.clicked.connect(lambda: self.stack.setCurrentIndex(index))
        self.nav_group.addButton(btn, index)
        return btn

    def _on_monitor_snapshot(self, snap: JcSystemSnapshot) -> None:
        """Invoked on worker thread, emits signal to main thread."""
        self.bridge.snapshot_ready.emit(snap)

    @Slot(object)
    def _evaluate_memory_auto_optimization(self, snap: JcSystemSnapshot) -> None:
        """Evaluate WinMemoryCleaner interval and low-memory triggers when enabled."""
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

    def closeEvent(self, event: QCloseEvent) -> None:
        """Ensure clean shutdown of background services and threads."""
        self._hotkey_ctrl.unregister()
        self.monitor_service.unsubscribe(self._on_monitor_snapshot)
        self.monitor_service.stop()
        self.memory_page.shutdown()
        self.uninstaller_page.shutdown()
        super().closeEvent(event)
