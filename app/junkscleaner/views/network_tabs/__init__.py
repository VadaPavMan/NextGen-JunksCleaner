"""Shared widgets and sub-tabs for the Network Test page."""

from __future__ import annotations

from PySide6.QtWidgets import QFrame, QLabel, QVBoxLayout, QWidget


def make_kpi_tile(
    title: str, initial_value: str = "--", accent_hex: str | None = None
) -> tuple[QFrame, QLabel]:
    """Create a compact KPI tile card returning `(frame, value_label)`."""
    card = QFrame()
    card.setObjectName("OptionCard")
    layout = QVBoxLayout(card)
    layout.setContentsMargins(12, 10, 12, 10)
    layout.setSpacing(4)

    lbl_title = QLabel(title)
    lbl_title.setObjectName("MetricSubtext")
    lbl_title.setStyleSheet("font-size: 11px; font-weight: 600; text-transform: uppercase;")
    layout.addWidget(lbl_title)

    lbl_val = QLabel(initial_value)
    if accent_hex:
        lbl_val.setStyleSheet(f"font-size: 16px; font-weight: 700; color: {accent_hex};")
    else:
        lbl_val.setStyleSheet("font-size: 16px; font-weight: 700;")
    lbl_val.setWordWrap(True)
    layout.addWidget(lbl_val)
    return card, lbl_val


def apply_standard_table_props(table: QWidget) -> None:
    """Apply consistent non-editable row-selection style on result tables."""
    from PySide6.QtWidgets import QAbstractItemView, QTableWidget

    if isinstance(table, QTableWidget):
        table.setSelectionBehavior(QAbstractItemView.SelectRows)
        table.setEditTriggers(QAbstractItemView.NoEditTriggers)
        table.setAlternatingRowColors(True)
        table.verticalHeader().setVisible(False)
