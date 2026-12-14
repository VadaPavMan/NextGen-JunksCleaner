"""Speed Test tab: multi-stream Download, Upload, Idle Latency, and Bufferbloat check."""

from __future__ import annotations

from junkscleaner.native.types import format_bytes
from junkscleaner.services.network import NetworkService, NetworkSpeedTestResult
from junkscleaner.views.network_tabs import make_kpi_tile
from junkscleaner.workers.network_worker import SpeedTestWorker
from PySide6.QtCore import Slot
from PySide6.QtWidgets import (
    QComboBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QProgressBar,
    QPushButton,
    QVBoxLayout,
    QWidget,
)


class SpeedTestTab(QWidget):
    """Multi-stream Download / Upload / Loaded Latency speed tester."""

    def __init__(self, service: NetworkService, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.service = service
        self._worker: SpeedTestWorker | None = None
        self._setup_ui()

    def _setup_ui(self) -> None:
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 6, 0, 0)
        layout.setSpacing(12)

        # ── Control Card ────────────────────────────────────────────────
        ctrl_card = QFrame()
        ctrl_card.setObjectName("HeroCard")
        cl = QVBoxLayout(ctrl_card)
        cl.setContentsMargins(16, 14, 16, 14)
        cl.setSpacing(10)

        top = QHBoxLayout()
        top.setSpacing(10)
        title = QLabel("INTERNET SPEED & BUFFERBLOAT TEST")
        title.setObjectName("CardTitle")
        top.addWidget(title)
        top.addStretch()

        top.addWidget(QLabel("Test Duration:"))
        self.duration_combo = QComboBox()
        self.duration_combo.addItem("Quick (4s / phase)", 4.0)
        self.duration_combo.addItem("Standard (6s / phase)", 6.0)
        self.duration_combo.addItem("Extended (10s / phase)", 10.0)
        self.duration_combo.setCurrentIndex(1)
        top.addWidget(self.duration_combo)

        self.btn_start = QPushButton("Start Speed Test")
        self.btn_start.setObjectName("PrimaryButton")
        self.btn_start.setFixedHeight(34)
        self.btn_start.clicked.connect(self._start_test)
        top.addWidget(self.btn_start)

        self.btn_cancel = QPushButton("Stop")
        self.btn_cancel.setObjectName("DangerButton")
        self.btn_cancel.setEnabled(False)
        self.btn_cancel.clicked.connect(self._cancel_test)
        top.addWidget(self.btn_cancel)
        cl.addLayout(top)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 100)
        self.progress_bar.setValue(0)
        self.progress_bar.setMaximumHeight(18)
        cl.addWidget(self.progress_bar)

        self.lbl_status = QLabel(
            "Ready. Runs 4 parallel HTTPS streams via Cloudflare Edge "
            "(idle ping, download, upload)."
        )
        self.lbl_status.setObjectName("MetricSubtext")
        self.lbl_status.setWordWrap(True)
        cl.addWidget(self.lbl_status)
        layout.addWidget(ctrl_card)

        # ── KPI Grid ────────────────────────────────────────────────────
        kpi_grid = QGridLayout()
        kpi_grid.setSpacing(12)
        c1, self.val_download = make_kpi_tile("Download Speed", "-- Mbps", "#27ae60")
        c2, self.val_upload = make_kpi_tile("Upload Speed", "-- Mbps", "#3498db")
        c3, self.val_idle_ping = make_kpi_tile("Idle Ping / Jitter", "-- ms")
        c4, self.val_bloat = make_kpi_tile("Loaded Latency / Bloat", "--", "#e67e22")
        kpi_grid.addWidget(c1, 0, 0)
        kpi_grid.addWidget(c2, 0, 1)
        kpi_grid.addWidget(c3, 1, 0)
        kpi_grid.addWidget(c4, 1, 1)
        layout.addLayout(kpi_grid)

        # ── Details & Suitability Card ──────────────────────────────────
        meta_card = QFrame()
        meta_card.setObjectName("Card")
        ml = QVBoxLayout(meta_card)
        ml.setContentsMargins(16, 12, 16, 12)
        ml.setSpacing(8)

        mt = QLabel("CONNECTION RATING & SUMMARY")
        mt.setObjectName("CardTitle")
        ml.addWidget(mt)

        badges_row = QHBoxLayout()
        badges_row.setSpacing(8)
        self.badge_4k = QLabel("4K Video: --")
        self.badge_4k.setObjectName("BadgeBlue")
        self.badge_gaming = QLabel("Online Gaming: --")
        self.badge_gaming.setObjectName("BadgeBlue")
        self.badge_calls = QLabel("Video Calls: --")
        self.badge_calls.setObjectName("BadgeBlue")
        badges_row.addWidget(self.badge_4k)
        badges_row.addWidget(self.badge_gaming)
        badges_row.addWidget(self.badge_calls)
        badges_row.addStretch()
        ml.addLayout(badges_row)

        self.lbl_meta = QLabel("Transferred: --  |  Packet Loss: --  |  Server: --")
        self.lbl_meta.setObjectName("MetricSubtext")
        ml.addWidget(self.lbl_meta)
        layout.addWidget(meta_card)
        layout.addStretch()

    @Slot()
    def _start_test(self) -> None:
        if self._worker is not None and self._worker.isRunning():
            return
        dur = float(self.duration_combo.currentData() or 6.0)
        self.btn_start.setEnabled(False)
        self.btn_cancel.setEnabled(True)
        self.progress_bar.setValue(2)
        self.lbl_status.setText("Starting speed test…")
        self._worker = SpeedTestWorker(self.service, duration_per_phase_s=dur, parent=self)
        self._worker.progress.connect(self._on_progress)
        self._worker.finished_speed.connect(self._on_finished)
        self._worker.failed.connect(self._on_failed)
        self._worker.start()

    @Slot(str, int, float, str)
    def _on_progress(self, stage: str, percent: int, mbps: float, msg: str) -> None:
        self.progress_bar.setValue(max(0, min(100, percent)))
        self.lbl_status.setText(msg)
        if stage == "download" and mbps > 0:
            self.val_download.setText(f"{mbps:.1f} Mbps")
        elif stage == "upload" and mbps > 0:
            self.val_upload.setText(f"{mbps:.1f} Mbps")

    @Slot(object)
    def _on_finished(self, res: NetworkSpeedTestResult) -> None:
        self.btn_start.setEnabled(True)
        self.btn_cancel.setEnabled(False)
        self.progress_bar.setValue(100 if not res.was_cancelled else 0)

        dl_str = f"{res.download_mbps:.2f} Mbps (Peak {res.download_peak_mbps:.1f})"
        self.val_download.setText(dl_str)
        self.val_upload.setText(f"{res.upload_mbps:.2f} Mbps (Peak {res.upload_peak_mbps:.1f})")
        self.val_idle_ping.setText(
            f"{res.idle_ping_ms:.1f} ms  (Jitter {res.idle_jitter_ms:.1f} ms)"
            if res.idle_ping_ms > 0
            else "--"
        )
        loaded_max = max(res.download_loaded_ping_ms, res.upload_loaded_ping_ms)
        self.val_bloat.setText(
            f"{loaded_max:.0f} ms  •  {res.bufferbloat_rating}" if loaded_max > 0 else "--"
        )

        self._update_badge(
            self.badge_4k,
            "4K Streaming: Smooth" if res.download_mbps >= 25.0 else "4K Streaming: Limited",
            res.download_mbps >= 25.0,
        )
        gaming_ok = res.idle_ping_ms > 0 and res.idle_ping_ms < 60.0 and res.idle_jitter_ms < 15.0
        self._update_badge(
            self.badge_gaming,
            "Gaming Latency: Great" if gaming_ok else "Gaming Latency: Moderate",
            gaming_ok,
        )
        calls_ok = res.upload_mbps >= 5.0 and res.packet_loss_percent < 2.0
        self._update_badge(
            self.badge_calls,
            "Video Calls: HD Ready" if calls_ok else "Video Calls: Constrained",
            calls_ok,
        )

        self.lbl_meta.setText(
            f"Downloaded: {format_bytes(res.bytes_downloaded)}  |  "
            f"Uploaded: {format_bytes(res.bytes_uploaded)}  |  "
            f"Loss: {res.packet_loss_percent:.1f}%  |  "
            f"Duration: {res.duration_ms / 1000.0:.1f}s  |  Server: {res.server_label}"
        )
        if res.was_cancelled:
            self.lbl_status.setText("Speed test cancelled by user.")
        elif res.error_message:
            self.lbl_status.setText(f"Completed with notice: {res.error_message}")
        else:
            self.lbl_status.setText("Speed test completed cleanly.")

    @staticmethod
    def _update_badge(badge: QLabel, text: str, good: bool) -> None:
        badge.setText(text)
        badge.setObjectName("BadgeGreen" if good else "BadgeAmber")
        badge.style().polish(badge)

    @Slot(str)
    def _on_failed(self, err: str) -> None:
        self.btn_start.setEnabled(True)
        self.btn_cancel.setEnabled(False)
        self.lbl_status.setText(f"Speed test failed: {err}")

    @Slot()
    def _cancel_test(self) -> None:
        if self._worker is not None and self._worker.isRunning():
            self.lbl_status.setText("Stopping speed test…")
            self._worker.cancel()

    def set_theme(self, _theme_name: str) -> None:
        pass

    def shutdown(self) -> None:
        self.service.cancel()
        if self._worker is not None and self._worker.isRunning():
            self._worker.wait(3000)
