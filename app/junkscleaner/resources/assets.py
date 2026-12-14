"""Asset path and themed vector icon helpers for JunksCleaner."""

from pathlib import Path

from PySide6.QtCore import QByteArray, Qt
from PySide6.QtGui import QIcon, QPainter, QPixmap
from PySide6.QtSvg import QSvgRenderer


def get_asset_path(filename: str) -> str:
    """Resolve an asset file path across project development and package installs."""
    pkg_path = Path(__file__).resolve().parent / "assets" / filename
    if pkg_path.exists():
        return str(pkg_path)

    root_path = Path(__file__).resolve().parents[3] / "assets" / filename
    if root_path.exists():
        return str(root_path)

    cwd_path = Path.cwd() / "assets" / filename
    if cwd_path.exists():
        return str(cwd_path)

    return str(pkg_path)


def load_themed_svg_pixmap(
    icon_filename: str,
    size: int = 18,
    color_hex: str | None = None,
) -> QPixmap:
    """Render an SVG icon from assets/icons cleanly at requested size and tint color."""
    path = Path(get_asset_path(f"icons/{icon_filename}"))
    pixmap = QPixmap(size, size)
    pixmap.fill(Qt.transparent)
    if not path.is_file():
        return pixmap

    svg_text = path.read_text(encoding="utf-8")
    if color_hex:
        svg_text = svg_text.replace("currentColor", color_hex)

    renderer = QSvgRenderer(QByteArray(svg_text.encode("utf-8")))
    if not renderer.isValid():
        return pixmap

    painter = QPainter(pixmap)
    painter.setRenderHint(QPainter.Antialiasing, True)
    renderer.render(painter)
    painter.end()
    return pixmap


def load_themed_svg_icon(
    icon_filename: str,
    size: int = 18,
    color_hex: str | None = None,
) -> QIcon:
    """Return a QIcon tinted for the active application theme."""
    return QIcon(load_themed_svg_pixmap(icon_filename, size=size, color_hex=color_hex))
