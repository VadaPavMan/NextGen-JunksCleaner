"""Ping, Latency, Jitter & Traceroute hop diagnostics tab."""

from __future__ import annotations

from junkscleaner.native.types import JcPingResult, JcTracerouteResult
from junkscleaner.services.network import NetworkService
from junkscleaner.views.disk_space_tabs.disk_space_widgets import SORT_ROLE, SortableTableItem
from junkscleaner.views.network_tabs import apply_standard_table_props, make_kpi_tile
from junkscleaner.workers.network_worker import PingWorker, TracerouteWorker
from PySide6.QtCore import Slot
from PySide6.QtWidgets import (
    QComboBox,
    QFrame,
    QGridLayout,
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


class NetworkDiagnosticsTab(QWidget):
    """ICMP Ping, Latency/Jitter analyzer, and Traceroute hop inspector."""

    def __init__(self, service: NetworkService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._ping_worker: PingWorker | None = None
        self._trace_worker: TracerouteWorker | None = None
        self._setup_ui()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 6, 0, 0)
        layout.setSpacing(12)

        # ── Target Controls ─────────────────────────────────────────────
        ctrl = QFrame()
        ctrl.setObjectName("Card")
        cl = QVBoxLayout(ctrl)
        cl.setContentsMargins(16, 12, 16, 12)
        cl.setSpacing(10)

        row1 = QHBoxLayout()
        row1.setSpacing(8)
        row1.addWidget(QLabel("Target Host / IP:"))
        self.target_input = QLineEdit("1.1.1.1")
        self.target_input.setPlaceholderText("e.g. 1.1.1.1, 8.8.8.8, google.com, or gateway IP")
        row1.addWidget(self.target_input, 1)

        self.preset_combo = QComboBox()
        self.preset_combo.addItem("Cloudflare (1.1.1.1)", "1.1.1.1")
        self.preset_combo.addItem("Google (8.8.8.8)", "8.8.8.8")
        self.preset_combo.addItem("Quad9 (9.9.9.9)", "9.9.9.9")
        self.preset_combo.addItem("Loopback (127.0.0.1)", "127.0.0.1")
        self.preset_combo.currentIndexChanged.connect(self._on_preset_changed)
        row1.addWidget(self.preset_combo)

        self.count_combo = QComboBox()
        for cnt in (5, 10, 20):
            self.count_combo.addItem(f"{cnt} pings", cnt)
        row1.addWidget(self.count_combo)

        self.btn_ping = QPushButton("Run Ping")
        self.btn_ping.setObjectName("PrimaryButton")
        self.btn_ping.clicked.connect(self._start_ping)
        row1.addWidget(self.btn_ping)

        self.btn_trace = QPushButton("Traceroute")
        self.btn_trace.setObjectName("SecondaryButton")
        self.btn_trace.clicked.connect(self._start_trace)
        row1.addWidget(self.btn_trace)

        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.setObjectName("DangerButton")
        self.btn_cancel.setEnabled(False)
        self.btn_cancel.clicked.connect(self._cancel_active)
        row1.addWidget(self.btn_cancel)
        cl.addLayout(row1)

        self.lbl_status = QLabel(
            "Enter any hostname or IP to measure latency, jitter, loss, and route hops."
        )
        self.lbl_status.setObjectName("MetricSubtext")
        cl.addWidget(self.lbl_status)
        layout.addWidget(ctrl)

        # ── Ping Metrics KPI Grid ───────────────────────────────────────
        kpi_grid = QGridLayout()
        kpi_grid.setSpacing(10)
        c1, self.val_avg = make_kpi_tile("Avg / Min / Max RTT", "-- ms", "#2ecc71")
        c2, self.val_jitter = make_kpi_tile("Jitter", "-- ms")
        c3, self.val_loss = make_kpi_tile("Packet Loss", "-- %")
        c4, self.val_dns_ttl = make_kpi_tile("DNS / Resolved / TTL", "--")
        kpi_grid.addWidget(c1, 0, 0)
        kpi_grid.addWidget(c2, 0, 1)
        kpi_grid.addWidget(c3, 0, 2)
        kpi_grid.addWidget(c4, 0, 3)
        layout.addLayout(kpi_grid)

        # ── Traceroute Hop Table ────────────────────────────────────────
        trace_card = QFrame()
        trace_card.setObjectName("Card")
        tl = QVBoxLayout(trace_card)
        tl.setContentsMargins(16, 12, 16, 12)
        tl.setSpacing(8)

        tt = QLabel("TRACEROUTE HOP PATH (UNPRIVILEGED ICMP)")
        tt.setObjectName("CardTitle")
        tl.addWidget(tt)

        self.hop_table = QTableWidget(0, 5)
        self.hop_table.setHorizontalHeaderLabels(
            ["Hop", "IP Address", "Hostname", "RTT (ms)", "Status"]
        )
        apply_standard_table_props(self.hop_table)
        self.hop_table.setSortingEnabled(True)
        self.hop_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.Interactive)
        self.hop_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.Interactive)
        self.hop_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.Stretch)
        self.hop_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.Interactive)
        self.hop_table.horizontalHeader().setSectionResizeMode(4, QHeaderView.Interactive)
        self.hop_table.setColumnWidth(0, 65)
        self.hop_table.setColumnWidth(1, 145)
        self.hop_table.setColumnWidth(3, 95)
        self.hop_table.setColumnWidth(4, 110)
        self.hop_table.setMinimumHeight(210)
        tl.addWidget(self.hop_table)
        layout.addWidget(trace_card, 1)

    @Slot(int)
    def _on_preset_changed(self, _idx: int) -> None:
        val = str(self.preset_combo.currentData() or "").strip()
        if val:
            self.target_input.setText(val)

    def _set_busy(self, busy: bool, status_text: str) -> None:
        self.btn_ping.setEnabled(not busy)
        self.btn_trace.setEnabled(not busy)
        self.btn_cancel.setEnabled(busy)
        self.lbl_status.setText(status_text)

    @Slot()
    def _start_ping(self) -> None:
        if (self._ping_worker and self._ping_worker.isRunning()) or (
            self._trace_worker and self._trace_worker.isRunning()
        ):
            return
        host = self.target_input.text().strip()
        if not host:
            self.lbl_status.setText("Please enter a target host or IP.")
            return
        cnt = int(self.count_combo.currentData() or 5)
        self._set_busy(True, f"Pinging {host} ({cnt} probes)…")
        self._ping_worker = PingWorker(self.service, host=host, count=cnt, parent=self)
        self._ping_worker.finished_ping.connect(self._on_ping_finished)
        self._ping_worker.failed.connect(self._on_failed)
        self._ping_worker.start()

    @Slot(object)
    def _on_ping_finished(self, res: JcPingResult) -> None:
        self._set_busy(
            False,
            res.error_message
            if res.error_message
            else (
                f"Pinged {res.host} ({res.resolved_ip}): "
                f"{res.probes_received}/{res.probes_sent} received"
            ),
        )
        if res.probes_received > 0:
            self.val_avg.setText(
                f"{res.avg_rtt_ms:.1f} / {res.min_rtt_ms:.1f} / {res.max_rtt_ms:.1f} ms"
            )
            self.val_jitter.setText(f"{res.jitter_ms:.2f} ms")
        else:
            self.val_avg.setText("Timed out")
            self.val_jitter.setText("--")
        self.val_loss.setText(
            f"{res.packet_loss_percent:.1f}% ({res.probes_received}/{res.probes_sent})"
        )
        ttl_txt = res.last_ttl or "--"
        self.val_dns_ttl.setText(
            f"{res.dns_resolve_ms:.1f} ms  •  {res.resolved_ip or '--'}  •  TTL {ttl_txt}"
        )

    @Slot()
    def _start_trace(self) -> None:
        if (self._ping_worker and self._ping_worker.isRunning()) or (
            self._trace_worker and self._trace_worker.isRunning()
        ):
            return
        host = self.target_input.text().strip()
        if not host:
            self.lbl_status.setText("Please enter a target host or IP.")
            return
        self.hop_table.setRowCount(0)
        self._set_busy(True, f"Tracing route to {host}…")
        self._trace_worker = TracerouteWorker(self.service, host=host, max_hops=20, parent=self)
        self._trace_worker.progress.connect(self._on_trace_hop)
        self._trace_worker.finished_trace.connect(self._on_trace_finished)
        self._trace_worker.failed.connect(self._on_failed)
        self._trace_worker.start()

    @Slot(object, object, str)
    def _on_trace_hop(self, hop: int, rtt: int, ip: str) -> None:
        self.lbl_status.setText(f"Tracing hop {hop}: {ip} ({rtt} ms)")

    @Slot(object)
    def _on_trace_finished(self, res: JcTracerouteResult) -> None:
        msg = (
            res.error_message
            if res.error_message
            else (
                f"Traceroute to {res.resolved_ip}: {len(res.hops)} hops "
                f"({'Reached target' if res.reached_target else 'Incomplete'})"
            )
        )
        self._set_busy(False, msg)

        was_sorting = self.hop_table.isSortingEnabled()
        self.hop_table.setUpdatesEnabled(False)
        self.hop_table.blockSignals(True)
        self.hop_table.setSortingEnabled(False)
        try:
            self.hop_table.setRowCount(len(res.hops))
            for idx, h in enumerate(res.hops):
                hop_it = SortableTableItem(str(h.hop_number))
                hop_it.setData(SORT_ROLE, h.hop_number)
                self.hop_table.setItem(idx, 0, hop_it)
                self.hop_table.setItem(idx, 1, SortableTableItem(h.ip_address))
                self.hop_table.setItem(idx, 2, SortableTableItem(h.hostname or "--"))
                rtt_it = SortableTableItem("*" if h.timed_out else f"{h.rtt_ms:.1f} ms")
                rtt_it.setData(SORT_ROLE, 99999.0 if h.timed_out else h.rtt_ms)
                self.hop_table.setItem(idx, 3, rtt_it)
                self.hop_table.setItem(
                    idx, 4, QTableWidgetItem("Timed out" if h.timed_out else "Replied")
                )
            self.hop_table.setSortingEnabled(was_sorting)
        finally:
            self.hop_table.blockSignals(False)
            self.hop_table.setUpdatesEnabled(True)

    @Slot(str)
    def _on_failed(self, err: str) -> None:
        self._set_busy(False, f"Diagnostics error: {err}")

    @Slot()
    def _cancel_active(self) -> None:
        self.service.cancel()
        self.lbl_status.setText("Cancelling diagnostic operation…")

    def set_theme(self, _theme_name: str) -> None:
        pass

    def shutdown(self) -> None:
        self.service.cancel()
        for w in (self._ping_worker, self._trace_worker):
            if w is not None and w.isRunning():
                w.wait(2500)
