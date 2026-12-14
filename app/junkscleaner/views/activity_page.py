"""Activity and audit report page displaying historical cleanup and memory operation records."""

import time

from junkscleaner.native.types import JcMemoryCleanExResult
from junkscleaner.services.cleaner import JunkCleanerService
from junkscleaner.services.disk_space import DiskSpaceService
from junkscleaner.services.memory import MemoryCleanerService
from junkscleaner.services.uninstaller import UninstallerService
from PySide6.QtWidgets import (
    QAbstractItemView,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QPushButton,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)


class ActivityPage(QWidget):
    """View displaying historical audit logs of cleanup and memory optimization runs."""

    def __init__(
        self,
        service: JunkCleanerService,
        memory_service: MemoryCleanerService | None = None,
        uninstaller_service: UninstallerService | None = None,
        disk_space_service: DiskSpaceService | None = None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.memory_service = memory_service
        self.uninstaller_service = uninstaller_service
        self.disk_space_service = disk_space_service

        layout = QVBoxLayout(self)
        layout.setContentsMargins(28, 24, 28, 24)
        layout.setSpacing(14)

        # Header
        header_row = QHBoxLayout()
        header_text = QVBoxLayout()
        header_text.setSpacing(4)

        title = QLabel("Activity Log")
        title.setObjectName("PageTitle")
        header_text.addWidget(title)

        subtitle = QLabel("Audit trail of cleanup and memory-management runs")
        subtitle.setObjectName("PageSubtitle")
        header_text.addWidget(subtitle)

        header_row.addLayout(header_text)
        header_row.addStretch()

        self.clear_btn = QPushButton("Clear History")
        self.clear_btn.setObjectName("SecondaryButton")
        self.clear_btn.clicked.connect(self._clear_history)
        header_row.addWidget(self.clear_btn)

        layout.addLayout(header_row)

        # Table
        self.table = QTableWidget()
        self.table.setColumnCount(7)
        self.table.setHorizontalHeaderLabels(
            ["Category", "Timestamp", "Duration", "Scope", "Changed / Freed", "Details", "Status"]
        )
        for col in range(6):
            self.table.horizontalHeader().setSectionResizeMode(col, QHeaderView.ResizeToContents)
        self.table.horizontalHeader().setSectionResizeMode(6, QHeaderView.Stretch)
        self.table.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.table.setAlternatingRowColors(True)
        self.table.verticalHeader().setVisible(False)
        layout.addWidget(self.table)

        self.refresh()

    def refresh(self) -> None:
        """Refresh table from cleanup and memory service audit histories."""
        cleanup_history = self.service.get_audit_history()
        memory_history = self.memory_service.get_audit_history() if self.memory_service else []
        uninstaller_history = (
            self.uninstaller_service.get_audit_history() if self.uninstaller_service else []
        )
        disk_space_history = (
            self.disk_space_service.get_audit_history() if self.disk_space_service else []
        )

        rows: list[tuple[str, str, str, str, str, str, str]] = []

        for rep in reversed(cleanup_history):
            ts_str = time.strftime("%Y-%m-%d %H:%M:%S")
            status_txt = (
                "Cancelled"
                if rep.was_cancelled
                else ("Partial" if rep.failed_count > 0 or rep.skipped_count > 0 else "Success")
            )
            rows.append((
                "Disk Cleanup",
                ts_str,
                f"{rep.duration_ms} ms",
                f"{rep.selected_count} selected",
                rep.actual_deleted_display,
                f"{rep.deleted_count} deleted, {rep.skipped_count} skipped",
                status_txt,
            ))

        for entry in reversed(memory_history):
            ts_str = entry.timestamp_iso[:19].replace("T", " ")
            res = entry.result
            if isinstance(res, JcMemoryCleanExResult):
                op_count = len(res.op_reports)
                rows.append((
                    "Memory Op",
                    ts_str,
                    f"{res.total_duration_ms} ms",
                    f"{op_count} operation(s)",
                    res.available_delta_display,
                    f"Avail: {res.before_available_display} -> {res.after_available_display}",
                    entry.status,
                ))
            else:
                rows.append((
                    "Memory Op",
                    ts_str,
                    "--",
                    res.operations_attempted.name or "Selected",
                    res.bytes_reclaimed_display,
                    f"Used: {res.before_used_display} -> {res.after_used_display}",
                    entry.status,
                ))

        for rep in reversed(uninstaller_history):
            ts_str = time.strftime("%Y-%m-%d %H:%M:%S")
            status_txt = (
                "Cancelled"
                if rep.was_cancelled
                else ("Partial" if rep.failed_count > 0 or rep.skipped_count > 0 else "Success")
            )
            rows.append((
                "App Leftovers",
                ts_str,
                f"{rep.duration_ms} ms",
                f"{rep.selected_count} selected",
                rep.actual_deleted_display,
                f"{rep.deleted_count} deleted, {rep.skipped_count} skipped",
                status_txt,
            ))

        for rep in reversed(disk_space_history):
            ts_str = time.strftime("%Y-%m-%d %H:%M:%S")
            status_txt = (
                "Cancelled"
                if rep.was_cancelled
                else ("Partial" if rep.failed_count > 0 or rep.skipped_count > 0 else "Success")
            )
            rows.append((
                "Disk Space",
                ts_str,
                f"{rep.duration_ms} ms",
                f"{rep.selected_count} selected",
                rep.actual_deleted_display,
                f"{rep.deleted_count} cleaned, {rep.skipped_count} skipped",
                status_txt,
            ))

        self.table.setRowCount(len(rows))
        for row_idx, values in enumerate(rows):
            for col_idx, val in enumerate(values):
                self.table.setItem(row_idx, col_idx, QTableWidgetItem(val))

    def _clear_history(self) -> None:
        self.service.clear_audit_history()
        if self.memory_service is not None:
            self.memory_service.clear_audit_history()
        if self.uninstaller_service is not None:
            self.uninstaller_service.clear_audit_history()
        if self.disk_space_service is not None:
            self.disk_space_service.clear_audit_history()
        self.refresh()
