"""Shared widgets, sorters, and themed helpers for Disk Space sub-tabs."""

from __future__ import annotations

from datetime import datetime
from pathlib import Path

from junkscleaner.native.types import JcCleanupReport, JcSpaceCategory, format_bytes
from PySide6.QtCore import QRectF, Qt, QUrl
from PySide6.QtGui import QColor, QDesktopServices, QPainter, QPaintEvent
from PySide6.QtWidgets import (
    QComboBox,
    QFrame,
    QLabel,
    QMessageBox,
    QTableWidgetItem,
    QToolTip,
    QTreeWidgetItem,
    QVBoxLayout,
    QWidget,
)

SORT_ROLE = Qt.UserRole + 10
DATA_ROLE = Qt.UserRole + 11

CATEGORY_COLORS = {
    "Videos": "#c0392b",
    "Archives & Images": "#e67e22",
    "Apps & Installers": "#2980b9",
    "Photos & Graphics": "#16a085",
    "Documents": "#8e44ad",
    "Audio": "#27ae60",
    "Temp & Logs": "#d35400",
    "Other": "#7f8c8d",
}


def _sort_rank(value: object) -> tuple[int, str]:
    """Return a total-order type rank so heterogeneous columns stay strict weak ordered."""
    if value is None:
        return (0, "")
    if isinstance(value, (int, float)):
        return (1, "")
    if isinstance(value, str):
        return (2, value.lower())
    return (3, str(value).casefold())


def compare_sort_keys(a: object, b: object, text_a: str, text_b: str) -> bool:
    """Compare item sort keys in Python without calling Qt base virtual ``__lt__``.

    PySide6/Shiboken6 wraps ``QTableWidgetItem.__lt__`` / ``QTreeWidgetItem.__lt__``
    through C++ virtual dispatch, so calling ``super().__lt__(other)`` from a Python
    subclass re-enters the override infinitely and triggers a native stack/frame crash
    in Python 3.13 + PySide6. Comparing normalized keys directly avoids re-entry.
    """
    if isinstance(a, bool):
        a = int(a)
    if isinstance(b, bool):
        b = int(b)
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return a < b
    if isinstance(a, str) and isinstance(b, str):
        return a.lower() < b.lower()
    if a is None and b is None:
        return text_a.casefold() < text_b.casefold()
    ra = _sort_rank(a)
    rb = _sort_rank(b)
    if ra != rb:
        return ra < rb
    return text_a.casefold() < text_b.casefold()


class SortableTableItem(QTableWidgetItem):
    """Table item supporting numeric and case-insensitive sorting via SORT_ROLE."""

    def __lt__(self, other: object) -> bool:
        if not isinstance(other, QTableWidgetItem):
            return False
        return compare_sort_keys(
            self.data(SORT_ROLE),
            other.data(SORT_ROLE),
            self.text(),
            other.text(),
        )


class SortableTreeItem(QTreeWidgetItem):
    """Tree item supporting numeric sorting across columns via SORT_ROLE."""

    def __lt__(self, other: object) -> bool:
        if not isinstance(other, QTreeWidgetItem):
            return False
        tw = self.treeWidget()
        col = tw.sortColumn() if tw is not None else 0
        return compare_sort_keys(
            self.data(col, SORT_ROLE),
            other.data(col, SORT_ROLE),
            self.text(col),
            other.text(col),
        )


def format_mtime_ms(mtime_ms: int) -> str:
    """Format epoch milliseconds cleanly for table display."""
    if mtime_ms <= 0:
        return "--"
    try:
        dt = datetime.fromtimestamp(mtime_ms / 1000.0)
        return dt.strftime("%Y-%m-%d %H:%M")
    except (OSError, OverflowError, ValueError):
        return "--"


def open_containing_folder(file_or_dir_path: str) -> bool:
    """Open containing directory cleanly using platform desktop service."""
    if not file_or_dir_path:
        return False
    p = Path(file_or_dir_path)
    target = p if p.is_dir() else p.parent
    if not target.exists():
        return False
    return QDesktopServices.openUrl(QUrl.fromLocalFile(str(target)))


def confirm_cleanup_action(
    parent: QWidget,
    title: str,
    summary_text: str,
    is_dry_run: bool,
) -> bool:
    """Show themed confirmation dialog unless executing a simulation Dry Run."""
    if is_dry_run:
        return True
    res = QMessageBox.warning(
        parent,
        title,
        summary_text,
        QMessageBox.Yes | QMessageBox.Cancel,
        QMessageBox.Cancel,
    )
    return res == QMessageBox.Yes


def populate_volume_scope_combo(
    combo: QComboBox,
    service: object,
    custom_folder: str = "",
) -> None:
    """Populate a scan scope QComboBox with fixed volumes and an optional custom folder."""
    combo.clear()
    combo.addItem("All Fixed Drives", None)
    try:
        for vol in service.list_volumes():
            tag = (
                "System"
                if vol.is_system_drive
                else ("Removable" if vol.is_removable else "Fixed")
            )
            lbl = f"{vol.mount_point} ({tag} \u2014 {format_bytes(vol.available_bytes)} free)"
            combo.addItem(lbl, [vol.mount_point])
    except Exception:
        pass
    if custom_folder:
        combo.addItem(f"Folder: {custom_folder}", [custom_folder])
        combo.setCurrentIndex(combo.count() - 1)


def show_cleanup_report(
    parent: QWidget,
    report: JcCleanupReport,
    is_dry_run: bool,
    moved_to_trash: bool = False,
) -> None:
    """Display concise cleanup summary report."""
    if is_dry_run:
        title = "Dry Run Complete"
        verb = "Would clean"
    elif moved_to_trash:
        title = "Moved to Recycle Bin / Trash"
        verb = "Moved to Trash"
    else:
        title = "Cleanup Complete"
        verb = "Removed"

    msg = (
        f"{verb}: {report.deleted_count} item(s) ({report.actual_deleted_display})\n"
        f"Skipped (locked/protected): {report.skipped_count}\n"
        f"Failed: {report.failed_count}\n"
        f"Duration: {report.duration_ms} ms"
    )
    if report.was_cancelled:
        msg += "\n\nOperation was cancelled before finishing all items."
    QMessageBox.information(parent, title, msg)


class KpiStatTile(QFrame):
    """Compact summary KPI tile matching JunksCleaner Card visual language."""

    def __init__(
        self,
        caption: str,
        initial_value: str = "--",
        initial_subtext: str = "",
        parent: QWidget | None = None,
    ):
        super().__init__(parent)
        self.setObjectName("Card")
        layout = QVBoxLayout(self)
        layout.setContentsMargins(14, 10, 14, 10)
        layout.setSpacing(2)

        self.caption_label = QLabel(caption)
        self.caption_label.setObjectName("CardTitle")
        layout.addWidget(self.caption_label)

        self.value_label = QLabel(initial_value)
        self.value_label.setStyleSheet("font-size: 20px; font-weight: 800;")
        layout.addWidget(self.value_label)

        self.sub_label = QLabel(initial_subtext)
        self.sub_label.setObjectName("MetricSubtext")
        if not initial_subtext:
            self.sub_label.hide()
        layout.addWidget(self.sub_label)

    def set_value(self, value_text: str, subtext: str = "") -> None:
        self.value_label.setText(value_text)
        if subtext:
            self.sub_label.setText(subtext)
            self.sub_label.show()
        else:
            self.sub_label.hide()


class StorageCategoryBar(QWidget):
    """Theme-aware horizontal stacked bar visualizing space allocation by category."""

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setMinimumHeight(20)
        self.setMaximumHeight(20)
        self.setMouseTracking(True)
        self._categories: list[JcSpaceCategory] = []
        self._segments: list[tuple[QRectF, JcSpaceCategory]] = []
        self._is_dark = True

    def set_categories(self, categories: list[JcSpaceCategory]) -> None:
        self._categories = list(categories)
        self.update()

    def set_theme(self, is_dark: bool) -> None:
        self._is_dark = is_dark
        self.update()

    def mouseMoveEvent(self, event) -> None:
        pos = event.position()
        for rect, cat in self._segments:
            if rect.contains(pos):
                QToolTip.showText(
                    event.globalPosition().toPoint(),
                    (
                        f"{cat.category}: {format_bytes(cat.size_bytes)} "
                        f"({cat.percent_of_scanned:.1f}%, {cat.file_count} files)"
                    ),
                    self,
                )
                return

    def paintEvent(self, event: QPaintEvent) -> None:
        del event
        painter = QPainter(self)
        painter.setRenderHint(QPainter.Antialiasing)
        self._segments.clear()

        rect = self.rect()
        bg = QColor("#2a2827" if self._is_dark else "#dcd8cc")
        painter.setPen(Qt.NoPen)
        painter.setBrush(bg)
        painter.drawRoundedRect(rect, 5, 5)

        total = sum(max(0, c.size_bytes) for c in self._categories)
        if total <= 0:
            return

        x = float(rect.x())
        w = float(rect.width())
        h = float(rect.height())
        for cat in self._categories:
            if cat.size_bytes <= 0:
                continue
            seg_w = max(2.0, (cat.size_bytes / float(total)) * w)
            seg_rect = QRectF(x, float(rect.y()), seg_w, h)
            color_hex = CATEGORY_COLORS.get(cat.category, "#7f8c8d")
            painter.setBrush(QColor(color_hex))
            painter.drawRect(round(x), int(rect.y()), max(2, round(seg_w)), int(h))
            self._segments.append((seg_rect, cat))
            x += seg_w
