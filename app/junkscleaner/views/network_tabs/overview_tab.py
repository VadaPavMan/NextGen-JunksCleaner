"""Overview & Wi-Fi tab: active connection details, Wi-Fi RF/security, Public IP, and DNS."""

from __future__ import annotations

from junkscleaner.native.types import JcNetAdapterKind, JcNetworkAdapter, JcNetworkOverview
from junkscleaner.resources.assets import load_themed_svg_icon
from junkscleaner.services.network import DnsBenchmarkEntry, NetworkService, PublicIpInfo
from junkscleaner.views.disk_space_tabs.disk_space_widgets import SORT_ROLE, SortableTableItem
from junkscleaner.views.network_tabs import apply_standard_table_props, make_kpi_tile
from junkscleaner.workers.network_worker import (
    DnsBenchmarkWorker,
    NetworkOverviewWorker,
    PublicIpWorker,
)
from PySide6.QtCore import Qt, Slot
from PySide6.QtWidgets import (
    QComboBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QProgressBar,
    QPushButton,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)


class NetworkOverviewTab(QWidget):
    """Displays active Wi-Fi/Ethernet link metrics, IPs, Public IP & DNS latency benchmark."""

    def __init__(self, service: NetworkService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._theme_name = "dark"
        self._overview: JcNetworkOverview | None = None
        self._ov_worker: NetworkOverviewWorker | None = None
        self._ip_worker: PublicIpWorker | None = None
        self._dns_worker: DnsBenchmarkWorker | None = None
        self._detail_labels: dict[str, QLabel] = {}
        self._setup_ui()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 6, 0, 0)
        layout.setSpacing(12)

        # ── 1. Hero Connection & Wi-Fi Card ─────────────────────────────
        hero = QFrame()
        hero.setObjectName("HeroCard")
        hl = QVBoxLayout(hero)
        hl.setContentsMargins(16, 14, 16, 14)
        hl.setSpacing(10)

        top_row = QHBoxLayout()
        top_row.setSpacing(10)
        self.lbl_conn_title = QLabel("Scanning Network Adapter…")
        self.lbl_conn_title.setStyleSheet("font-size: 17px; font-weight: 700;")
        top_row.addWidget(self.lbl_conn_title, 1)

        self.badge_link_state = QLabel("Checking")
        self.badge_link_state.setObjectName("BadgeBlue")
        top_row.addWidget(self.badge_link_state)

        self.badge_security = QLabel("Security: --")
        self.badge_security.setObjectName("BadgeGreen")
        top_row.addWidget(self.badge_security)

        self.btn_refresh = QPushButton(" Refresh")
        self.btn_refresh.setObjectName("SecondaryButton")
        self.btn_refresh.clicked.connect(self.refresh_overview)
        top_row.addWidget(self.btn_refresh)
        hl.addLayout(top_row)

        kpi_grid = QGridLayout()
        kpi_grid.setSpacing(10)
        c1, self.val_signal = make_kpi_tile("Signal / Link", "--")
        c2, self.val_band = make_kpi_tile("Band & Channel", "--")
        c3, self.val_speed = make_kpi_tile("Link Speed (Rx / Tx)", "--", "#3498db")
        c4, self.val_gateway = make_kpi_tile("Default Gateway", "--")
        kpi_grid.addWidget(c1, 0, 0)
        kpi_grid.addWidget(c2, 0, 1)
        kpi_grid.addWidget(c3, 0, 2)
        kpi_grid.addWidget(c4, 0, 3)
        hl.addLayout(kpi_grid)

        sig_row = QHBoxLayout()
        sig_row.setSpacing(10)
        lbl_sig = QLabel("Wi-Fi Quality:")
        lbl_sig.setObjectName("MetricSubtext")
        sig_row.addWidget(lbl_sig)
        self.signal_bar = QProgressBar()
        self.signal_bar.setRange(0, 100)
        self.signal_bar.setValue(0)
        self.signal_bar.setMaximumHeight(16)
        sig_row.addWidget(self.signal_bar, 1)
        self.lbl_wifi_note = QLabel("")
        self.lbl_wifi_note.setObjectName("MetricSubtext")
        sig_row.addWidget(self.lbl_wifi_note)
        hl.addLayout(sig_row)

        layout.addWidget(hero)

        # ── 2. Adapter Config & IP Details Card ─────────────────────────
        cfg_card = QFrame()
        cfg_card.setObjectName("Card")
        cl = QVBoxLayout(cfg_card)
        cl.setContentsMargins(16, 14, 16, 14)
        cl.setSpacing(10)

        hdr = QHBoxLayout()
        ct = QLabel("INTERFACE & ADDRESSING DETAILS")
        ct.setObjectName("CardTitle")
        hdr.addWidget(ct)
        hdr.addStretch()
        hdr.addWidget(QLabel("Adapter:"))
        self.adapter_combo = QComboBox()
        self.adapter_combo.setMinimumWidth(260)
        self.adapter_combo.currentIndexChanged.connect(self._on_adapter_selected)
        hdr.addWidget(self.adapter_combo)
        cl.addLayout(hdr)

        details_grid = QGridLayout()
        details_grid.setSpacing(8)
        fields = [
            ("ipv4", "Local IPv4 / Mask"),
            ("ipv6", "IPv6 Address"),
            ("dns", "DNS Servers"),
            ("dhcp", "DHCP / Lease Server"),
            ("mac", "MAC Address & Vendor"),
            ("bssid", "Router BSSID / PHY"),
            ("mtu", "MTU & Hostname"),
            ("desc", "Hardware Description"),
        ]
        for idx, (key, title_txt) in enumerate(fields):
            r, col = divmod(idx, 2)
            box = QFrame()
            box.setObjectName("OptionCard")
            bl = QVBoxLayout(box)
            bl.setContentsMargins(10, 6, 10, 6)
            bl.setSpacing(2)
            t = QLabel(title_txt)
            t.setObjectName("MetricSubtext")
            t.setStyleSheet("font-size: 11px; font-weight: 600;")
            v = QLabel("--")
            v.setStyleSheet("font-size: 13px; font-weight: 600;")
            v.setTextInteractionFlags(Qt.TextSelectableByMouse)
            v.setWordWrap(True)
            bl.addWidget(t)
            bl.addWidget(v)
            details_grid.addWidget(box, r, col)
            self._detail_labels[key] = v
        cl.addLayout(details_grid)
        layout.addWidget(cfg_card)

        # ── 3. Opt-in Public IP & DNS Resolver Benchmark Row ────────────
        bottom_split = QHBoxLayout()
        bottom_split.setSpacing(12)

        # Left: Opt-in Public IP Card
        pub_card = QFrame()
        pub_card.setObjectName("Card")
        pl = QVBoxLayout(pub_card)
        pl.setContentsMargins(16, 14, 16, 14)
        pl.setSpacing(8)

        ph = QHBoxLayout()
        pt = QLabel("EXTERNAL INTERNET IDENTITY (OPT-IN)")
        pt.setObjectName("CardTitle")
        ph.addWidget(pt)
        ph.addStretch()
        self.btn_public_ip = QPushButton("Check Public IP")
        self.btn_public_ip.setObjectName("PrimaryButton")
        self.btn_public_ip.clicked.connect(self._fetch_public_ip)
        ph.addWidget(self.btn_public_ip)
        pl.addLayout(ph)

        self.lbl_public_ip = QLabel("Public IP: Click 'Check Public IP' to query external IP/ISP")
        self.lbl_public_ip.setTextInteractionFlags(Qt.TextSelectableByMouse)
        self.lbl_public_ip.setWordWrap(True)
        pl.addWidget(self.lbl_public_ip)

        self.lbl_public_meta = QLabel("ISP: --  |  Location: --  |  PoP: --  |  TLS: --")
        self.lbl_public_meta.setObjectName("MetricSubtext")
        self.lbl_public_meta.setWordWrap(True)
        pl.addWidget(self.lbl_public_meta)
        pl.addStretch()
        bottom_split.addWidget(pub_card, 1)

        # Right: DNS Benchmark Card
        dns_card = QFrame()
        dns_card.setObjectName("Card")
        dl = QVBoxLayout(dns_card)
        dl.setContentsMargins(16, 14, 16, 14)
        dl.setSpacing(8)

        dh = QHBoxLayout()
        dt = QLabel("DNS RESOLVER LATENCY")
        dt.setObjectName("CardTitle")
        dh.addWidget(dt)
        dh.addStretch()
        self.btn_dns_bench = QPushButton("Benchmark DNS")
        self.btn_dns_bench.setObjectName("SecondaryButton")
        self.btn_dns_bench.clicked.connect(self._run_dns_benchmark)
        dh.addWidget(self.btn_dns_bench)
        dl.addLayout(dh)

        self.dns_table = QTableWidget(0, 4)
        self.dns_table.setHorizontalHeaderLabels(["Resolver", "IP", "Avg Latency", "Note"])
        apply_standard_table_props(self.dns_table)
        self.dns_table.setSortingEnabled(True)
        self.dns_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Interactive)
        self.dns_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.Interactive)
        self.dns_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.Interactive)
        self.dns_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.Stretch)
        self.dns_table.setColumnWidth(0, 120)
        self.dns_table.setColumnWidth(1, 110)
        self.dns_table.setColumnWidth(2, 95)
        self.dns_table.setMinimumHeight(140)
        dl.addWidget(self.dns_table)
        bottom_split.addWidget(dns_card, 1)

        layout.addLayout(bottom_split)
        self._apply_icons()

    @Slot()
    def refresh_overview(self) -> None:
        if self._ov_worker is not None and self._ov_worker.isRunning():
            return
        self.btn_refresh.setEnabled(False)
        self._ov_worker = NetworkOverviewWorker(self.service, parent=self)
        self._ov_worker.finished_overview.connect(self._on_overview_loaded)
        self._ov_worker.failed.connect(self._on_overview_failed)
        self._ov_worker.start()

    @Slot(object)
    def _on_overview_loaded(self, overview: JcNetworkOverview) -> None:
        self.btn_refresh.setEnabled(True)
        self._overview = overview
        self.adapter_combo.blockSignals(True)
        self.adapter_combo.clear()
        for idx, a in enumerate(overview.adapters):
            tag = " [Default]" if idx == overview.primary_index else ""
            up_str = "UP" if a.is_up else "DOWN"
            label = f"{a.name} ({a.adapter_kind.name}, {up_str}){tag}"
            self.adapter_combo.addItem(label, idx)
        if 0 <= overview.primary_index < len(overview.adapters):
            self.adapter_combo.setCurrentIndex(overview.primary_index)
        self.adapter_combo.blockSignals(False)
        self._render_selected_adapter()

    @Slot(str)
    def _on_overview_failed(self, msg: str) -> None:
        self.btn_refresh.setEnabled(True)
        self.lbl_conn_title.setText(f"Adapter read failed: {msg}")

    @Slot(int)
    def _on_adapter_selected(self, _index: int) -> None:
        self._render_selected_adapter()

    def _render_selected_adapter(self) -> None:
        if self._overview is None or not self._overview.adapters:
            self.lbl_conn_title.setText("No Network Adapters Detected")
            return
        idx = self.adapter_combo.currentData()
        if not isinstance(idx, int) or idx < 0 or idx >= len(self._overview.adapters):
            idx = max(0, self._overview.primary_index)
        a: JcNetworkAdapter = self._overview.adapters[idx]

        if a.has_wifi and a.wifi_ssid:
            self.lbl_conn_title.setText(f"Wi-Fi: {a.wifi_ssid} ({a.name})")
        elif a.adapter_kind == JcNetAdapterKind.ETHERNET:
            self.lbl_conn_title.setText(f"Ethernet: {a.name}")
        else:
            self.lbl_conn_title.setText(f"{a.adapter_kind.name.title()}: {a.name}")

        self.badge_link_state.setText("Connected" if a.is_up else "Disconnected")
        self.badge_link_state.setObjectName("BadgeGreen" if a.is_up else "BadgeAmber")
        self.badge_link_state.style().polish(self.badge_link_state)

        if a.has_wifi:
            sec_txt = f"{a.wifi_auth} / {a.wifi_cipher}"
            self.badge_security.setText(sec_txt)
            note_low = a.security_note.lower()
            if "open" in note_low or "weak" in note_low:
                self.badge_security.setObjectName("BadgeRed")
            else:
                self.badge_security.setObjectName("BadgeGreen")
            self.val_signal.setText(f"{a.wifi_signal_percent}% ({a.wifi_rssi_dbm} dBm)")
            self.val_band.setText(f"{a.wifi_band}  •  Ch {a.wifi_channel or '--'}")
            self.signal_bar.setValue(min(100, max(0, a.wifi_signal_percent)))
            self.signal_bar.setFormat(f"{a.wifi_signal_percent}% ({a.wifi_phy_type})")
            self.lbl_wifi_note.setText(a.security_note)
        else:
            self.badge_security.setText(
                "Wired / System Interface"
                if a.adapter_kind == JcNetAdapterKind.ETHERNET
                else a.adapter_kind.name
            )
            self.badge_security.setObjectName("BadgeBlue")
            self.val_signal.setText("Wired / Direct" if a.is_up else "Link Down")
            self.val_band.setText("N/A (Non-Wi-Fi)")
            self.signal_bar.setValue(100 if a.is_up else 0)
            self.signal_bar.setFormat("100% Wired Link" if a.is_up else "Offline")
            self.lbl_wifi_note.setText("Not a wireless interface")
        self.badge_security.style().polish(self.badge_security)

        rx = f"{a.rx_link_mbps}" if a.rx_link_mbps else "--"
        tx = f"{a.tx_link_mbps}" if a.tx_link_mbps else "--"
        self.val_speed.setText(f"{rx} / {tx} Mbps")
        self.val_gateway.setText(a.gateway_ipv4 or "--")

        ip_mask = (
            f"{a.ipv4_address} / {a.subnet_mask} (/{a.ipv4_prefix_len})"
            if a.ipv4_address
            else "--"
        )
        self._detail_labels["ipv4"].setText(ip_mask)
        self._detail_labels["ipv6"].setText(a.ipv6_address or "--")
        self._detail_labels["dns"].setText(a.dns_servers or "--")
        dhcp_txt = (
            f"Enabled ({a.dhcp_server or 'Auto'})" if a.dhcp_enabled else "Static / Disabled"
        )
        self._detail_labels["dhcp"].setText(dhcp_txt)
        mac_txt = f"{a.mac_address} ({a.mac_vendor})" if a.mac_address else "--"
        self._detail_labels["mac"].setText(mac_txt)
        self._detail_labels["bssid"].setText(
            f"{a.wifi_bssid}  •  {a.wifi_phy_type}" if a.has_wifi else "--"
        )
        host_txt = self._overview.hostname or "--"
        self._detail_labels["mtu"].setText(f"MTU {a.mtu}  •  Host: {host_txt}")
        self._detail_labels["desc"].setText(a.description or "--")

    @Slot()
    def _fetch_public_ip(self) -> None:
        if self._ip_worker is not None and self._ip_worker.isRunning():
            return
        self.btn_public_ip.setEnabled(False)
        self.btn_public_ip.setText("Querying…")
        self._ip_worker = PublicIpWorker(self.service, parent=self)
        self._ip_worker.finished_public_ip.connect(self._on_public_ip_loaded)
        self._ip_worker.failed.connect(self._on_public_ip_failed)
        self._ip_worker.start()

    @Slot(object)
    def _on_public_ip_loaded(self, info: PublicIpInfo) -> None:
        self.btn_public_ip.setEnabled(True)
        self.btn_public_ip.setText("Check Public IP")
        if info.error_message:
            self.lbl_public_ip.setText(f"Lookup error: {info.error_message}")
            return
        self.lbl_public_ip.setText(f"Public IP: {info.public_ip}")
        self.lbl_public_ip.setStyleSheet("font-size: 16px; font-weight: 700; color: #3498db;")
        self.lbl_public_meta.setText(
            f"ISP: {info.isp_org}  |  Location: {info.city}, {info.country_code}  "
            f"|  Edge PoP: {info.colo}  |  TLS: {info.tls_version}  |  WARP: {info.warp_status}"
        )

    @Slot(str)
    def _on_public_ip_failed(self, err: str) -> None:
        self.btn_public_ip.setEnabled(True)
        self.btn_public_ip.setText("Check Public IP")
        self.lbl_public_ip.setText(f"Public IP check failed: {err}")

    @Slot()
    def _run_dns_benchmark(self) -> None:
        if self._dns_worker is not None and self._dns_worker.isRunning():
            return
        self.btn_dns_bench.setEnabled(False)
        self.btn_dns_bench.setText("Testing…")
        self._dns_worker = DnsBenchmarkWorker(self.service, parent=self)
        self._dns_worker.finished_dns.connect(self._on_dns_loaded)
        self._dns_worker.failed.connect(self._on_dns_failed)
        self._dns_worker.start()

    @Slot(object)
    def _on_dns_loaded(self, rows: list[DnsBenchmarkEntry]) -> None:
        self.btn_dns_bench.setEnabled(True)
        self.btn_dns_bench.setText("Benchmark DNS")
        was_sorting = self.dns_table.isSortingEnabled()
        self.dns_table.setUpdatesEnabled(False)
        self.dns_table.blockSignals(True)
        self.dns_table.setSortingEnabled(False)
        try:
            self.dns_table.setRowCount(len(rows))
            for idx, r in enumerate(rows):
                self.dns_table.setItem(idx, 0, SortableTableItem(r.name))
                self.dns_table.setItem(idx, 1, SortableTableItem(r.server_ip))
                lat_txt = f"{r.avg_ms:.1f} ms" if r.reachable else "Timeout"
                lat_it = SortableTableItem(lat_txt)
                lat_it.setData(SORT_ROLE, r.avg_ms if r.reachable else 999999.0)
                self.dns_table.setItem(idx, 2, lat_it)
                self.dns_table.setItem(idx, 3, QTableWidgetItem(r.note))
            self.dns_table.setSortingEnabled(was_sorting)
        finally:
            self.dns_table.blockSignals(False)
            self.dns_table.setUpdatesEnabled(True)

    @Slot(str)
    def _on_dns_failed(self, err: str) -> None:
        self.btn_dns_bench.setEnabled(True)
        self.btn_dns_bench.setText("Benchmark DNS")
        self.dns_table.setRowCount(0)
        self.lbl_wifi_note.setText(f"DNS benchmark error: {err}")

    def _apply_icons(self) -> None:
        tint = "#2a2826" if self._theme_name.lower() == "light" else "#e5e5e3"
        self.btn_refresh.setIcon(load_themed_svg_icon("refresh.svg", 15, tint))

    def set_theme(self, theme_name: str) -> None:
        self._theme_name = theme_name
        self._apply_icons()

    def shutdown(self) -> None:
        self.service.cancel()
        for w in (self._ov_worker, self._ip_worker, self._dns_worker):
            if w is not None and w.isRunning():
                w.wait(2500)
