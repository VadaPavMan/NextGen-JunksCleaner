"""LAN Connected Devices, Local Port Security Audit & Active Host Sockets tab."""

from __future__ import annotations

from junkscleaner.native.types import (
    JcLanScanResult,
    JcNetConnectionsResult,
    JcNetRiskLevel,
    JcPortProbeResult,
)
from junkscleaner.services.network import NetworkService
from junkscleaner.views.disk_space_tabs.disk_space_widgets import SORT_ROLE, SortableTableItem
from junkscleaner.views.flow_layout import FlowLayout
from junkscleaner.views.network_tabs import apply_standard_table_props
from junkscleaner.workers.network_worker import (
    ConnectionsWorker,
    LanScanWorker,
    PortProbeWorker,
)
from PySide6.QtCore import Slot
from PySide6.QtGui import QColor
from PySide6.QtWidgets import (
    QComboBox,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QPushButton,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)


class LanSecurityTab(QWidget):
    """Local Wi-Fi/LAN device scanner, private-IP port audit, and local process socket viewer."""

    def __init__(self, service: NetworkService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._lan_worker: LanScanWorker | None = None
        self._port_worker: PortProbeWorker | None = None
        self._conn_worker: ConnectionsWorker | None = None
        self._last_conns: JcNetConnectionsResult | None = None
        self._setup_ui()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 6, 0, 0)
        layout.setSpacing(12)

        # ── 1. Connected Wi-Fi / LAN Devices Scanner ────────────────────
        lan_card = QFrame()
        lan_card.setObjectName("Card")
        ll = QVBoxLayout(lan_card)
        ll.setContentsMargins(16, 12, 16, 12)
        ll.setSpacing(8)

        lt = QLabel("CONNECTED DEVICES ON WI-FI / LOCAL LAN (/24 ARP + PING)")
        lt.setObjectName("CardTitle")
        lt.setWordWrap(True)
        ll.addWidget(lt)

        lh = FlowLayout(h_spacing=8, v_spacing=8)

        self.btn_scan_lan = QPushButton("Scan LAN Devices")
        self.btn_scan_lan.setObjectName("PrimaryButton")
        self.btn_scan_lan.clicked.connect(self._start_lan_scan)
        lh.addWidget(self.btn_scan_lan)

        self.btn_inspect_selected = QPushButton("Audit Selected Device Ports")
        self.btn_inspect_selected.setObjectName("SecondaryButton")
        self.btn_inspect_selected.clicked.connect(self._audit_selected_device)
        lh.addWidget(self.btn_inspect_selected)

        self.btn_cancel_lan = QPushButton("Cancel")
        self.btn_cancel_lan.setObjectName("DangerButton")
        self.btn_cancel_lan.setEnabled(False)
        self.btn_cancel_lan.clicked.connect(self._cancel_active)
        lh.addWidget(self.btn_cancel_lan)
        ll.addLayout(lh)

        self.lbl_lan_status = QLabel(
            "Discovers active devices on your Wi-Fi / LAN subnet (IP, MAC, Vendor, Hostname)."
        )
        self.lbl_lan_status.setObjectName("MetricSubtext")
        ll.addWidget(self.lbl_lan_status)

        self.lan_table = QTableWidget(0, 6)
        self.lan_table.setHorizontalHeaderLabels(
            ["IP Address", "MAC Address", "Vendor / Manufacturer", "Hostname", "RTT", "Role"]
        )
        apply_standard_table_props(self.lan_table)
        self.lan_table.setSortingEnabled(True)
        self.lan_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Interactive)
        self.lan_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.Interactive)
        self.lan_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.Interactive)
        self.lan_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.Stretch)
        self.lan_table.horizontalHeader().setSectionResizeMode(4, QHeaderView.Interactive)
        self.lan_table.horizontalHeader().setSectionResizeMode(5, QHeaderView.Interactive)
        self.lan_table.setColumnWidth(0, 120)
        self.lan_table.setColumnWidth(1, 135)
        self.lan_table.setColumnWidth(2, 165)
        self.lan_table.setColumnWidth(4, 75)
        self.lan_table.setColumnWidth(5, 130)
        self.lan_table.setMinimumHeight(180)
        ll.addWidget(self.lan_table)
        layout.addWidget(lan_card)

        # ── 2. Safe Local Port Inspector & Active PC Sockets (full width) ─
        split = QVBoxLayout()
        split.setSpacing(12)

        # Left: Safe Local-Only Port Inspector
        port_card = QFrame()
        port_card.setObjectName("Card")
        pl = QVBoxLayout(port_card)
        pl.setContentsMargins(16, 12, 16, 12)
        pl.setSpacing(8)

        pt = QLabel("LOCAL PORT & SERVICE INSPECTOR (RFC1918 / LOOPBACK ONLY)")
        pt.setObjectName("CardTitle")
        pl.addWidget(pt)

        pr = QHBoxLayout()
        pr.setSpacing(6)
        self.port_target_input = QLineEdit("127.0.0.1")
        self.port_target_input.setPlaceholderText("Local IP (e.g. 192.168.0.1 or 127.0.0.1)")
        pr.addWidget(self.port_target_input, 1)

        self.btn_probe_ports = QPushButton("Probe Common Ports")
        self.btn_probe_ports.setObjectName("PrimaryButton")
        self.btn_probe_ports.clicked.connect(self._start_port_probe)
        pr.addWidget(self.btn_probe_ports)
        pl.addLayout(pr)

        self.lbl_port_status = QLabel(
            "Probes 19 common service ports on authorized local/LAN hosts only."
        )
        self.lbl_port_status.setObjectName("MetricSubtext")
        pl.addWidget(self.lbl_port_status)

        self.port_table = QTableWidget(0, 4)
        self.port_table.setHorizontalHeaderLabels(["Port", "Service", "Risk", "Banner / Note"])
        apply_standard_table_props(self.port_table)
        self.port_table.setSortingEnabled(True)
        self.port_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Interactive)
        self.port_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.Interactive)
        self.port_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.Interactive)
        self.port_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.Stretch)
        self.port_table.setColumnWidth(0, 65)
        self.port_table.setColumnWidth(1, 95)
        self.port_table.setColumnWidth(2, 75)
        self.port_table.setMinimumHeight(180)
        pl.addWidget(self.port_table)
        split.addWidget(port_card)

        # Right: Active PC Connections / Open Listeners
        conn_card = QFrame()
        conn_card.setObjectName("Card")
        cnl = QVBoxLayout(conn_card)
        cnl.setContentsMargins(16, 12, 16, 12)
        cnl.setSpacing(8)

        ch = QHBoxLayout()
        ch.setSpacing(6)
        ct = QLabel("ACTIVE PC SOCKETS (NETSTAT)")
        ct.setObjectName("CardTitle")
        ch.addWidget(ct)
        ch.addStretch()

        self.conn_filter_combo = QComboBox()
        self.conn_filter_combo.addItem("All Sockets", "all")
        self.conn_filter_combo.addItem("Established Only", "established")
        self.conn_filter_combo.addItem("Listening Ports", "listen")
        self.conn_filter_combo.currentIndexChanged.connect(self._apply_connections_filter)
        ch.addWidget(self.conn_filter_combo)

        self.btn_refresh_conns = QPushButton("Refresh")
        self.btn_refresh_conns.setObjectName("SecondaryButton")
        self.btn_refresh_conns.clicked.connect(self.refresh_connections)
        ch.addWidget(self.btn_refresh_conns)
        cnl.addLayout(ch)

        self.lbl_conn_status = QLabel("Established: --  |  Listening: --  |  UDP: --")
        self.lbl_conn_status.setObjectName("MetricSubtext")
        cnl.addWidget(self.lbl_conn_status)

        self.conn_table = QTableWidget(0, 5)
        self.conn_table.setHorizontalHeaderLabels(
            ["Proto", "Local", "Remote", "State", "Process (PID)"]
        )
        apply_standard_table_props(self.conn_table)
        self.conn_table.setSortingEnabled(True)
        self.conn_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Interactive)
        self.conn_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.Interactive)
        self.conn_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.Interactive)
        self.conn_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.Interactive)
        self.conn_table.horizontalHeader().setSectionResizeMode(4, QHeaderView.Stretch)
        self.conn_table.setColumnWidth(0, 52)
        self.conn_table.setColumnWidth(1, 130)
        self.conn_table.setColumnWidth(2, 130)
        self.conn_table.setColumnWidth(3, 95)
        self.conn_table.setMinimumHeight(180)
        cnl.addWidget(self.conn_table)
        split.addWidget(conn_card)

        layout.addLayout(split)

    @Slot()
    def _start_lan_scan(self) -> None:
        if self._lan_worker is not None and self._lan_worker.isRunning():
            return
        self.btn_scan_lan.setEnabled(False)
        self.btn_cancel_lan.setEnabled(True)
        self.lbl_lan_status.setText("Scanning local Wi-Fi / LAN subnet (/24 ARP + ICMP)…")
        self._lan_worker = LanScanWorker(self.service, parent=self)
        self._lan_worker.progress.connect(self._on_lan_progress)
        self._lan_worker.finished_lan.connect(self._on_lan_finished)
        self._lan_worker.failed.connect(self._on_lan_failed)
        self._lan_worker.start()

    @Slot(object, object, str)
    def _on_lan_progress(self, probed: int, total: int, cidr: str) -> None:
        self.lbl_lan_status.setText(
            f"Scanning {cidr or 'local subnet'}… ({probed} / {total} hosts probed)"
        )

    @Slot(object)
    def _on_lan_finished(self, res: JcLanScanResult) -> None:
        self.btn_scan_lan.setEnabled(True)
        self.btn_cancel_lan.setEnabled(False)
        self.lbl_lan_status.setText(
            f"Subnet {res.subnet_cidr or '--'}  •  {len(res.devices)} device(s) found "
            f"(probed {res.hosts_probed} hosts in {res.duration_ms} ms)"
        )
        if res.gateway_ip and self.port_target_input.text().strip() in ("", "127.0.0.1"):
            self.port_target_input.setText(res.gateway_ip)

        was_sorting = self.lan_table.isSortingEnabled()
        self.lan_table.setUpdatesEnabled(False)
        self.lan_table.blockSignals(True)
        self.lan_table.setSortingEnabled(False)
        try:
            self.lan_table.setRowCount(len(res.devices))
            for idx, d in enumerate(res.devices):
                # Numeric IP sort key
                parts = d.ip_address.split(".")
                ip_key = (
                    (int(parts[0]) << 24)
                    | (int(parts[1]) << 16)
                    | (int(parts[2]) << 8)
                    | int(parts[3])
                    if len(parts) == 4 and all(p.isdigit() for p in parts)
                    else idx
                )
                ip_it = SortableTableItem(d.ip_address)
                ip_it.setData(SORT_ROLE, ip_key)
                self.lan_table.setItem(idx, 0, ip_it)
                self.lan_table.setItem(idx, 1, SortableTableItem(d.mac_address or "--"))
                self.lan_table.setItem(idx, 2, SortableTableItem(d.vendor or "Unknown"))
                self.lan_table.setItem(idx, 3, SortableTableItem(d.hostname or "--"))
                rtt_it = SortableTableItem(f"{d.rtt_ms:.1f} ms" if d.rtt_ms > 0 else "<1 ms")
                rtt_it.setData(SORT_ROLE, d.rtt_ms)
                self.lan_table.setItem(idx, 4, rtt_it)
                role_it = SortableTableItem(d.device_role)
                if d.is_gateway:
                    role_it.setForeground(QColor("#e67e22"))
                elif d.is_local_host:
                    role_it.setForeground(QColor("#2ecc71"))
                self.lan_table.setItem(idx, 5, role_it)
            self.lan_table.setSortingEnabled(was_sorting)
        finally:
            self.lan_table.blockSignals(False)
            self.lan_table.setUpdatesEnabled(True)

    @Slot(str)
    def _on_lan_failed(self, err: str) -> None:
        self.btn_scan_lan.setEnabled(True)
        self.btn_cancel_lan.setEnabled(False)
        self.lbl_lan_status.setText(f"LAN scan error: {err}")

    @Slot()
    def _audit_selected_device(self) -> None:
        row = self.lan_table.currentRow()
        if row < 0:
            self.lbl_port_status.setText("Select a device row above first (or enter a local IP).")
            return
        ip_item = self.lan_table.item(row, 0)
        if ip_item is not None and ip_item.text():
            self.port_target_input.setText(ip_item.text())
            self._start_port_probe()

    @Slot()
    def _start_port_probe(self) -> None:
        if self._port_worker is not None and self._port_worker.isRunning():
            return
        target = self.port_target_input.text().strip()
        if not target:
            return
        self.btn_probe_ports.setEnabled(False)
        self.lbl_port_status.setText(f"Probing service ports on {target}…")
        self._port_worker = PortProbeWorker(self.service, target_ip=target, parent=self)
        self._port_worker.finished_ports.connect(self._on_ports_finished)
        self._port_worker.failed.connect(self._on_ports_failed)
        self._port_worker.start()

    @Slot(object)
    def _on_ports_finished(self, res: JcPortProbeResult) -> None:
        self.btn_probe_ports.setEnabled(True)
        self.lbl_port_status.setText(
            f"Target {res.target_ip}: {res.open_count} open service port(s) in {res.duration_ms} ms"
        )
        was_sorting = self.port_table.isSortingEnabled()
        self.port_table.setUpdatesEnabled(False)
        self.port_table.blockSignals(True)
        self.port_table.setSortingEnabled(False)
        try:
            self.port_table.setRowCount(len(res.entries))
            for idx, e in enumerate(res.entries):
                p_it = SortableTableItem(str(e.port))
                p_it.setData(SORT_ROLE, e.port)
                self.port_table.setItem(idx, 0, p_it)
                self.port_table.setItem(idx, 1, SortableTableItem(e.service_name))
                risk_txt = e.risk_level.name.title()
                r_it = SortableTableItem(risk_txt)
                if e.risk_level == JcNetRiskLevel.HIGH:
                    r_it.setForeground(QColor("#e74c3c"))
                elif e.risk_level == JcNetRiskLevel.MEDIUM:
                    r_it.setForeground(QColor("#e67e22"))
                self.port_table.setItem(idx, 2, r_it)
                banner_or_note = f"{e.banner} — {e.risk_note}" if e.banner else e.risk_note
                self.port_table.setItem(idx, 3, QTableWidgetItem(banner_or_note))
            self.port_table.setSortingEnabled(was_sorting)
        finally:
            self.port_table.blockSignals(False)
            self.port_table.setUpdatesEnabled(True)

    @Slot(str)
    def _on_ports_failed(self, err: str) -> None:
        self.btn_probe_ports.setEnabled(True)
        self.lbl_port_status.setText(f"Port audit blocked/failed: {err}")

    @Slot()
    def refresh_connections(self) -> None:
        if self._conn_worker is not None and self._conn_worker.isRunning():
            return
        self.btn_refresh_conns.setEnabled(False)
        self._conn_worker = ConnectionsWorker(self.service, parent=self)
        self._conn_worker.finished_connections.connect(self._on_connections_loaded)
        self._conn_worker.failed.connect(self._on_connections_failed)
        self._conn_worker.start()

    @Slot(object)
    def _on_connections_loaded(self, res: JcNetConnectionsResult) -> None:
        self.btn_refresh_conns.setEnabled(True)
        self._last_conns = res
        self.lbl_conn_status.setText(
            f"Established: {res.tcp_established_count}  |  "
            f"Listening: {res.tcp_listening_count}  |  UDP Endpoints: {res.udp_endpoint_count}"
        )
        self._apply_connections_filter()

    @Slot()
    def _apply_connections_filter(self) -> None:
        if self._last_conns is None:
            return
        mode = str(self.conn_filter_combo.currentData() or "all")
        rows = self._last_conns.connections
        if mode == "established":
            rows = [c for c in rows if c.state == "ESTABLISHED"]
        elif mode == "listen":
            rows = [c for c in rows if c.is_listening]

        was_sorting = self.conn_table.isSortingEnabled()
        self.conn_table.setUpdatesEnabled(False)
        self.conn_table.blockSignals(True)
        self.conn_table.setSortingEnabled(False)
        try:
            self.conn_table.setRowCount(len(rows))
            for idx, c in enumerate(rows):
                self.conn_table.setItem(idx, 0, SortableTableItem(c.protocol))
                l_it = SortableTableItem(f"{c.local_addr}:{c.local_port}")
                l_it.setData(SORT_ROLE, c.local_port)
                self.conn_table.setItem(idx, 1, l_it)
                rem_txt = (
                    "*"
                    if c.remote_addr == "*"
                    else f"{c.remote_addr}:{c.remote_port}"
                )
                self.conn_table.setItem(idx, 2, SortableTableItem(rem_txt))
                st_it = SortableTableItem(c.state)
                if c.state == "ESTABLISHED":
                    st_it.setForeground(QColor("#2ecc71"))
                elif c.is_listening:
                    st_it.setForeground(QColor("#3498db"))
                self.conn_table.setItem(idx, 3, st_it)
                proc_it = SortableTableItem(f"{c.process_name} ({c.pid})")
                proc_it.setData(SORT_ROLE, c.process_name.lower())
                self.conn_table.setItem(idx, 4, proc_it)
            self.conn_table.setSortingEnabled(was_sorting)
        finally:
            self.conn_table.blockSignals(False)
            self.conn_table.setUpdatesEnabled(True)

    @Slot(str)
    def _on_connections_failed(self, err: str) -> None:
        self.btn_refresh_conns.setEnabled(True)
        self.lbl_conn_status.setText(f"Socket read error: {err}")

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()

    def set_theme(self, _theme_name: str) -> None:
        pass

    def shutdown(self) -> None:
        self.service.cancel()
        for w in (self._lan_worker, self._port_worker, self._conn_worker):
            if w is not None and w.isRunning():
                w.wait(2500)
