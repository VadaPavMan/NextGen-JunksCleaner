"""Themes and styling for JunksCleaner.

Design language adapted from Pav Play: warm-toned neutrals, crimson accent
used sparingly, left-edge active indicators, grouped content sections with
clean typographic hierarchy. Bold, readable typography scaled for both
windowed and full-screen desktop viewing.
"""

from pathlib import Path

# -- Shared design tokens (referenced in both themes) -------------------------
# Accent:   #c0392b (dark crimson — assertive without screaming)
# Success:  #27ae60
# Warning:  #e67e22
# Info:     #2980b9
# Muted:    per-theme neutral

DARK_THEME_QSS = """
/* ========================================================================
   DARK THEME — JunksCleaner
   Base:    #1a1a1a  (deep charcoal, warm undertone)
   Surface: #242220  (cards / raised areas)
   Border:  #333130  (subtle separation)
   Text:    #e8e6e3  (high contrast warm white)
   Muted:   #8a8784  (secondary text)
   Accent:  #c0392b  (crimson — titles, active states only)
   ======================================================================== */

QMainWindow, QDialog, QMessageBox, QWidget#CentralWidget, QStackedWidget {
    background-color: #1a1a1a;
    color: #e8e6e3;
}

QDialog, QMessageBox {
    background-color: #242220;
    color: #e8e6e3;
}

QMessageBox QLabel {
    background-color: transparent;
    color: #e8e6e3;
    font-size: 13px;
}

QWidget {
    font-family: "Segoe UI", "SF Pro Display", -apple-system, sans-serif;
    font-size: 14px;
    color: #e8e6e3;
}

/* --- Scrollbars --- */
QScrollArea, QScrollArea > QWidget, QScrollArea > QWidget > QWidget {
    background: transparent;
    background-color: #1a1a1a;
    border: none;
}

QScrollBar:vertical {
    width: 6px;
    background: transparent;
    margin: 0;
}

QScrollBar::handle:vertical {
    background: #3d3b39;
    min-height: 30px;
    border-radius: 3px;
}

QScrollBar::handle:vertical:hover {
    background: #5a5856;
}

QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical,
QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {
    height: 0px;
    background: transparent;
}

/* --- Sidebar --- */
QFrame#Sidebar {
    background-color: #161514;
    border-right: 1px solid #2a2827;
}

QFrame#SidebarSeparator {
    background-color: #2a2827;
    border: none;
}

QLabel#AppTitle {
    font-size: 17px;
    font-weight: 800;
    color: #e8e6e3;
}

QLabel#SidebarSubtitle {
    font-size: 11px;
    color: #6b6966;
    font-weight: 500;
}

QScrollArea#SidebarScroll, QWidget#SidebarNavContainer {
    background-color: transparent;
    border: none;
}

QLabel#SidebarSection {
    font-size: 10px;
    font-weight: 700;
    color: #6b6966;
    letter-spacing: 0.9px;
    padding: 12px 16px 4px 16px;
}

QFrame#SidebarDivider {
    background-color: #262423;
    border: none;
    margin: 6px 12px;
}

QPushButton#SidebarToggleBtn {
    background-color: transparent;
    color: #9e9b98;
    border: 1px solid transparent;
    border-radius: 9px;
    font-size: 14px;
    font-weight: 700;
    padding: 4px;
}

QPushButton#SidebarToggleBtn:hover {
    background-color: #242220;
    color: #e8e6e3;
    border-color: #333130;
}

QPushButton#NavButton {
    text-align: left;
    margin: 2px 10px;
    padding: 10px 14px;
    border: 1px solid transparent;
    border-radius: 10px;
    background-color: transparent;
    color: #9e9b98;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#NavButton[collapsed="true"] {
    text-align: center;
    margin: 2px 10px;
    padding: 10px 0px;
    border-radius: 10px;
}

QPushButton#NavButton:hover {
    background-color: #22201e;
    color: #e8e6e3;
}

QPushButton#NavButton:checked {
    background-color: #2c1b19;
    color: #e86b5e;
    font-weight: 700;
    border: 1px solid #4a2621;
}

/* --- Content sections --- */
QFrame#Card {
    background-color: #242220;
    border: 1px solid #333130;
    border-radius: 14px;
}

QFrame#HeroCard {
    background-color: #1e3a2f;
    border: 1px solid #2a5a42;
    border-radius: 14px;
}

QFrame#OptionCard {
    background-color: #1f1e1c;
    border: 1px solid #2e2d2b;
    border-radius: 12px;
}

QFrame#OptionCard:hover {
    border-color: #454340;
    background-color: #262523;
}

QFrame#SectionGroup {
    background-color: transparent;
    border: 1px solid #2e2d2b;
    border-radius: 14px;
}

QLabel#PageTitle {
    font-size: 24px;
    font-weight: 800;
    color: #e8e6e3;
}

QLabel#PageSubtitle {
    font-size: 13px;
    color: #8a8784;
    font-weight: 500;
}

QLabel#SectionTitle {
    font-size: 15px;
    font-weight: 700;
    color: #c0392b;
}

QLabel#CardTitle {
    font-size: 12px;
    font-weight: 700;
    color: #8a8784;
    text-transform: uppercase;
    letter-spacing: 0.8px;
}

QLabel#MetricValue {
    font-size: 32px;
    font-weight: 800;
    color: #e8e6e3;
}

QLabel#MetricSubtext {
    font-size: 13px;
    color: #8a8784;
    font-weight: 500;
}

/* --- Buttons --- */
QPushButton {
    background-color: #2a2827;
    color: #e8e6e3;
    border: 1px solid #3d3b39;
    border-radius: 10px;
    padding: 7px 16px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton:hover {
    background-color: #363432;
    border-color: #5a5856;
}

QPushButton:pressed {
    background-color: #1f1e1c;
}

QPushButton:focus {
    border: 2px solid #c0392b;
}

QMessageBox QPushButton, QDialogButtonBox QPushButton {
    min-width: 76px;
}

QPushButton#PrimaryButton {
    background-color: #c0392b;
    color: #ffffff;
    font-weight: 700;
    font-size: 14px;
    border-radius: 10px;
    padding: 9px 22px;
    border: none;
}

QPushButton#PrimaryButton:hover {
    background-color: #d44637;
}

QPushButton#PrimaryButton:pressed {
    background-color: #a5301f;
}

QPushButton#PrimaryButton:disabled {
    background-color: #2a2827;
    color: #5a5856;
    border: none;
}

QPushButton#SecondaryButton {
    background-color: transparent;
    color: #c8c5c2;
    border: 1px solid #3d3b39;
    border-radius: 10px;
    padding: 8px 16px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#SecondaryButton:hover {
    background-color: #262523;
    color: #e8e6e3;
    border-color: #5a5856;
}

QPushButton#CompactButton {
    background-color: transparent;
    color: #c8c5c2;
    border: 1px solid #3d3b39;
    border-radius: 9px;
    padding: 5px 12px;
    font-weight: 600;
    font-size: 12px;
}

QPushButton#CompactButton:hover {
    background-color: #262523;
    color: #e8e6e3;
    border-color: #5a5856;
}

QPushButton#DangerButton {
    background-color: #c0392b;
    color: #ffffff;
    font-weight: 700;
    font-size: 14px;
    border-radius: 10px;
    padding: 9px 22px;
    border: none;
}

QPushButton#DangerButton:hover {
    background-color: #a5301f;
}

/* --- Tables --- */
QTableWidget, QTreeWidget, QListWidget {
    background-color: #1f1e1c;
    border: 1px solid #2e2d2b;
    border-radius: 12px;
    gridline-color: #2a2827;
    selection-background-color: #2a2827;
    selection-color: #e8e6e3;
    alternate-background-color: #232120;
    font-size: 13px;
}

QTableWidget::item:hover, QTreeWidget::item:hover, QListWidget::item:hover {
    background-color: #2b2927;
}

QTableView::indicator, QTreeView::indicator {
    width: 16px;
    height: 16px;
    border: 2px solid #5a5856;
    border-radius: 3px;
    background-color: #1a1a1a;
}

QTableView::indicator:hover, QTreeView::indicator:hover {
    border-color: #c0392b;
}

QTableView::indicator:checked, QTreeView::indicator:checked {
    background-color: #c0392b;
    border-color: #c0392b;
}

QSplitter::handle {
    background-color: #2e2d2b;
    border-radius: 2px;
}

QHeaderView::section {
    background-color: #242220;
    color: #8a8784;
    font-weight: 700;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.5px;
    border: none;
    border-bottom: 1px solid #333130;
    padding: 10px 14px;
}

/* --- Progress bars --- */
QProgressBar {
    border: none;
    border-radius: 8px;
    text-align: center;
    background-color: #2a2827;
    color: #e8e6e3;
    font-size: 12px;
    font-weight: 700;
}

QProgressBar::chunk {
    background-color: #2980b9;
    border-radius: 8px;
}

/* --- Checkboxes (circular indicators across all controls and lists) --- */
QCheckBox {
    spacing: 10px;
    color: #e8e6e3;
    font-size: 14px;
    font-weight: 600;
}

QCheckBox::indicator, QTreeView::indicator, QTableView::indicator {
    width: 18px;
    height: 18px;
    border: 2px solid #5a5856;
    border-radius: 9px;
    background-color: transparent;
}

QCheckBox::indicator:hover, QTreeView::indicator:hover, QTableView::indicator:hover {
    border-color: #c0392b;
}

QCheckBox::indicator:checked, QTreeView::indicator:checked, QTableView::indicator:checked {
    background-color: #c0392b;
    border: 2px solid #c0392b;
    border-radius: 9px;
    image: url("__CHECKMARK_URL__");
}

/* --- Inputs --- */
QLineEdit, QComboBox, QSpinBox, QDoubleSpinBox {
    background-color: #1f1e1c;
    border: 1px solid #3d3b39;
    border-radius: 10px;
    padding: 7px 12px;
    color: #e8e6e3;
    font-weight: 600;
    font-size: 13px;
}

QLineEdit:hover, QComboBox:hover, QSpinBox:hover, QDoubleSpinBox:hover {
    border-color: #5a5856;
}

QLineEdit:focus, QComboBox:focus, QSpinBox:focus, QDoubleSpinBox:focus {
    border-color: #c0392b;
}

QComboBox::drop-down {
    border: none;
    width: 20px;
}

QComboBox QAbstractItemView {
    background-color: #242220;
    border: 1px solid #3d3b39;
    border-radius: 8px;
    selection-background-color: #c0392b;
    selection-color: #ffffff;
    padding: 4px;
}

/* --- Group Boxes (Pav Play section style) --- */
QGroupBox {
    border: 1px solid #2e2d2b;
    border-radius: 12px;
    margin-top: 12px;
    padding: 16px 14px 14px 14px;
    font-weight: 700;
    font-size: 14px;
    color: #e8e6e3;
}

QGroupBox::title {
    subcontrol-origin: margin;
    subcontrol-position: top left;
    padding: 2px 10px;
    color: #e8e6e3;
    font-weight: 700;
}

/* --- Tooltips --- */
QToolTip {
    background-color: #2a2827;
    color: #e8e6e3;
    border: 1px solid #3d3b39;
    border-radius: 8px;
    padding: 5px 9px;
    font-size: 12px;
}

/* --- Status bar label --- */
QLabel#StatusLabel {
    color: #8a8784;
    font-size: 13px;
    font-weight: 500;
}

/* --- Badge pills (understated warm theme-matched chips) --- */
QLabel#BadgeGreen {
    color: #7cc99a;
    font-weight: 600;
    font-size: 11px;
    background-color: #202a23;
    border: 1px solid #314637;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeAmber {
    color: #dfa263;
    font-weight: 600;
    font-size: 11px;
    background-color: #2b241d;
    border: 1px solid #483829;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeBlue {
    color: #7cb3dc;
    font-weight: 600;
    font-size: 11px;
    background-color: #1f272e;
    border: 1px solid #32414f;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeMuted {
    color: #9e9b98;
    font-weight: 600;
    font-size: 11px;
    background-color: #242220;
    border: 1px solid #383532;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeRed {
    color: #e37b71;
    font-weight: 600;
    font-size: 11px;
    background-color: #2f201f;
    border: 1px solid #57322f;
    padding: 3px 10px;
    border-radius: 10px;
}

QPushButton#DiskSubTab {
    background-color: transparent;
    color: #8a8784;
    border: 1px solid transparent;
    border-radius: 10px;
    padding: 8px 16px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#DiskSubTab:hover {
    background-color: #262523;
    color: #e8e6e3;
}

QPushButton#DiskSubTab:checked {
    background-color: #242220;
    color: #e8e6e3;
    font-weight: 700;
    border: 1px solid #c0392b;
}

QPushButton#DriveCardBtn {
    text-align: left;
    background-color: #1f1e1c;
    border: 1px solid #2e2d2b;
    border-radius: 14px;
    padding: 10px 14px;
    color: #e8e6e3;
}

QPushButton#DriveCardBtn:hover {
    background-color: #262523;
    border-color: #5a5856;
}

QPushButton#DriveCardBtn:checked {
    background-color: #282321;
    border: 1px solid #c0392b;
}

/* --- Dashboard Overview Tabs, Range Pills & Subtle Actions --- */
QPushButton#OverviewTab {
    background-color: transparent;
    color: #8a8784;
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 0px;
    padding: 6px 12px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#OverviewTab:hover {
    color: #e8e6e3;
}

QPushButton#OverviewTab:checked {
    color: #e8e6e3;
    font-weight: 700;
    border-bottom: 2px solid #c0392b;
}

QPushButton#RangePill {
    background-color: transparent;
    color: #8a8784;
    border: 1px solid transparent;
    border-radius: 9px;
    padding: 4px 10px;
    font-weight: 600;
    font-size: 12px;
}

QPushButton#RangePill:hover {
    background-color: #2a2827;
    color: #e8e6e3;
}

QPushButton#RangePill:checked {
    background-color: #2e2c2a;
    color: #e8e6e3;
    border: 1px solid #454340;
}

QPushButton#GhostLinkButton {
    background-color: transparent;
    color: #c8c5c2;
    border: none;
    padding: 4px 8px;
    font-weight: 600;
    font-size: 12px;
}

QPushButton#GhostLinkButton:hover {
    color: #c0392b;
}

QPushButton#IconActionBtn {
    background-color: transparent;
    border: none;
    border-radius: 4px;
    padding: 4px;
}

QPushButton#IconActionBtn:hover {
    background-color: #2f2d2b;
}
"""

LIGHT_THEME_QSS = """
/* ========================================================================
   LIGHT THEME — JunksCleaner
   Base:    #eae8df  (warm parchment)
   Surface: #f5f4ee  (card bg)
   Border:  #d5d1c4  (warm grey)
   Text:    #2c2a26  (near-black warm)
   Muted:   #7a766e  (secondary text)
   Accent:  #c0392b  (crimson — titles, active states only)
   ======================================================================== */

QMainWindow, QDialog, QMessageBox, QWidget#CentralWidget, QStackedWidget {
    background-color: #eae8df;
    color: #2c2a26;
}

QDialog, QMessageBox {
    background-color: #f5f4ee;
    color: #2c2a26;
}

QMessageBox QLabel {
    background-color: transparent;
    color: #2c2a26;
    font-size: 13px;
}

QWidget {
    font-family: "Segoe UI", "SF Pro Display", -apple-system, sans-serif;
    font-size: 14px;
    color: #2c2a26;
}

/* --- Scrollbars --- */
QScrollArea, QScrollArea > QWidget, QScrollArea > QWidget > QWidget {
    background: transparent;
    background-color: #eae8df;
    border: none;
}

QScrollBar:vertical {
    width: 6px;
    background: transparent;
    margin: 0;
}

QScrollBar::handle:vertical {
    background: #c5c1b8;
    min-height: 30px;
    border-radius: 3px;
}

QScrollBar::handle:vertical:hover {
    background: #9e9a92;
}

QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical,
QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {
    height: 0px;
    background: transparent;
}

/* --- Sidebar --- */
QFrame#Sidebar {
    background-color: #e0ded4;
    border-right: 1px solid #d0cdc4;
}

QFrame#SidebarSeparator {
    background-color: #d0cdc4;
    border: none;
}

QLabel#AppTitle {
    font-size: 17px;
    font-weight: 800;
    color: #2c2a26;
}

QLabel#SidebarSubtitle {
    font-size: 11px;
    color: #8a8680;
    font-weight: 500;
}

QScrollArea#SidebarScroll, QWidget#SidebarNavContainer {
    background-color: transparent;
    border: none;
}

QLabel#SidebarSection {
    font-size: 10px;
    font-weight: 700;
    color: #8a8680;
    letter-spacing: 0.9px;
    padding: 12px 16px 4px 16px;
}

QFrame#SidebarDivider {
    background-color: #d0cdc4;
    border: none;
    margin: 6px 12px;
}

QPushButton#SidebarToggleBtn {
    background-color: transparent;
    color: #6b675f;
    border: 1px solid transparent;
    border-radius: 9px;
    font-size: 14px;
    font-weight: 700;
    padding: 4px;
}

QPushButton#SidebarToggleBtn:hover {
    background-color: #d5d2c9;
    color: #2c2a26;
    border-color: #c5c1b8;
}

QPushButton#NavButton {
    text-align: left;
    margin: 2px 10px;
    padding: 10px 14px;
    border: 1px solid transparent;
    border-radius: 10px;
    background-color: transparent;
    color: #6b675f;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#NavButton[collapsed="true"] {
    text-align: center;
    margin: 2px 10px;
    padding: 10px 0px;
    border-radius: 10px;
}

QPushButton#NavButton:hover {
    background-color: #d5d2c8;
    color: #2c2a26;
}

QPushButton#NavButton:checked {
    background-color: #f3e2df;
    color: #a93226;
    font-weight: 700;
    border: 1px solid #e0beb9;
}

/* --- Content sections --- */
QFrame#Card {
    background-color: #f5f4ee;
    border: 1px solid #d5d1c4;
    border-radius: 14px;
}

QFrame#HeroCard {
    background-color: #eaf5ee;
    border: 1px solid #b8d8c4;
    border-radius: 14px;
}

QFrame#OptionCard {
    background-color: #f0eee6;
    border: 1px solid #dcd8cc;
    border-radius: 12px;
}

QFrame#OptionCard:hover {
    border-color: #b5b0a2;
    background-color: #f8f7f2;
}

QFrame#SectionGroup {
    background-color: transparent;
    border: 1px solid #d5d1c4;
    border-radius: 14px;
}

QLabel#PageTitle {
    font-size: 24px;
    font-weight: 800;
    color: #2c2a26;
}

QLabel#PageSubtitle {
    font-size: 13px;
    color: #7a766e;
    font-weight: 500;
}

QLabel#SectionTitle {
    font-size: 15px;
    font-weight: 700;
    color: #c0392b;
}

QLabel#CardTitle {
    font-size: 12px;
    font-weight: 700;
    color: #7a766e;
    text-transform: uppercase;
    letter-spacing: 0.8px;
}

QLabel#MetricValue {
    font-size: 32px;
    font-weight: 800;
    color: #2c2a26;
}

QLabel#MetricSubtext {
    font-size: 13px;
    color: #7a766e;
    font-weight: 500;
}

/* --- Buttons --- */
QPushButton {
    background-color: #eae8df;
    color: #2c2a26;
    border: 1px solid #c5c1b8;
    border-radius: 10px;
    padding: 7px 16px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton:hover {
    background-color: #dcd8cc;
    border-color: #9e9a92;
}

QPushButton:pressed {
    background-color: #d0cdc4;
}

QPushButton:focus {
    border: 2px solid #c0392b;
}

QMessageBox QPushButton, QDialogButtonBox QPushButton {
    min-width: 76px;
}

QPushButton#PrimaryButton {
    background-color: #c0392b;
    color: #ffffff;
    font-weight: 700;
    font-size: 14px;
    border-radius: 10px;
    padding: 9px 22px;
    border: none;
}

QPushButton#PrimaryButton:hover {
    background-color: #d44637;
}

QPushButton#PrimaryButton:pressed {
    background-color: #a5301f;
}

QPushButton#PrimaryButton:disabled {
    background-color: #dcd8cc;
    color: #a8a29e;
    border: none;
}

QPushButton#SecondaryButton {
    background-color: transparent;
    color: #4a4740;
    border: 1px solid #c5c1b8;
    border-radius: 10px;
    padding: 8px 16px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#SecondaryButton:hover {
    background-color: #f0eee6;
    color: #2c2a26;
    border-color: #9e9a92;
}

QPushButton#CompactButton {
    background-color: transparent;
    color: #4a4740;
    border: 1px solid #c5c1b8;
    border-radius: 9px;
    padding: 5px 12px;
    font-weight: 600;
    font-size: 12px;
}

QPushButton#CompactButton:hover {
    background-color: #f0eee6;
    color: #2c2a26;
    border-color: #9e9a92;
}

QPushButton#DangerButton {
    background-color: #c0392b;
    color: #ffffff;
    font-weight: 700;
    font-size: 14px;
    border-radius: 10px;
    padding: 9px 22px;
    border: none;
}

QPushButton#DangerButton:hover {
    background-color: #a5301f;
}

/* --- Tables --- */
QTableWidget, QTreeWidget, QListWidget {
    background-color: #f5f4ee;
    border: 1px solid #d5d1c4;
    border-radius: 12px;
    gridline-color: #e8e6de;
    selection-background-color: #e0ded4;
    selection-color: #2c2a26;
    alternate-background-color: #f0eee6;
    font-size: 13px;
}

QTableWidget::item:hover, QTreeWidget::item:hover, QListWidget::item:hover {
    background-color: #e6e3d8;
}

QTableView::indicator, QTreeView::indicator {
    width: 16px;
    height: 16px;
    border: 2px solid #b5b0a2;
    border-radius: 3px;
    background-color: #ffffff;
}

QTableView::indicator:hover, QTreeView::indicator:hover {
    border-color: #c0392b;
}

QTableView::indicator:checked, QTreeView::indicator:checked {
    background-color: #c0392b;
    border-color: #c0392b;
}

QSplitter::handle {
    background-color: #d5d1c4;
    border-radius: 2px;
}

QHeaderView::section {
    background-color: #eae8df;
    color: #7a766e;
    font-weight: 700;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.5px;
    border: none;
    border-bottom: 1px solid #d5d1c4;
    padding: 10px 14px;
}

/* --- Progress bars --- */
QProgressBar {
    border: none;
    border-radius: 8px;
    text-align: center;
    background-color: #dcd8cc;
    color: #2c2a26;
    font-size: 12px;
    font-weight: 700;
}

QProgressBar::chunk {
    background-color: #2980b9;
    border-radius: 8px;
}

/* --- Checkboxes (circular indicators across all controls and lists) --- */
QCheckBox {
    spacing: 10px;
    color: #2c2a26;
    font-size: 14px;
    font-weight: 600;
}

QCheckBox::indicator, QTreeView::indicator, QTableView::indicator {
    width: 18px;
    height: 18px;
    border: 2px solid #b5b0a2;
    border-radius: 9px;
    background-color: #ffffff;
}

QCheckBox::indicator:hover, QTreeView::indicator:hover, QTableView::indicator:hover {
    border-color: #c0392b;
}

QCheckBox::indicator:checked, QTreeView::indicator:checked, QTableView::indicator:checked {
    background-color: #c0392b;
    border: 2px solid #c0392b;
    border-radius: 9px;
    image: url("__CHECKMARK_URL__");
}

/* --- Inputs --- */
QLineEdit, QComboBox, QSpinBox, QDoubleSpinBox {
    background-color: #ffffff;
    border: 1px solid #c5c1b8;
    border-radius: 10px;
    padding: 7px 12px;
    color: #2c2a26;
    font-weight: 600;
    font-size: 13px;
}

QLineEdit:hover, QComboBox:hover, QSpinBox:hover, QDoubleSpinBox:hover {
    border-color: #9e9a92;
}

QLineEdit:focus, QComboBox:focus, QSpinBox:focus, QDoubleSpinBox:focus {
    border-color: #c0392b;
}

QComboBox::drop-down {
    border: none;
    width: 20px;
}

QComboBox QAbstractItemView {
    background-color: #ffffff;
    border: 1px solid #d5d1c4;
    border-radius: 8px;
    selection-background-color: #c0392b;
    selection-color: #ffffff;
    padding: 4px;
}

/* --- Group Boxes --- */
QGroupBox {
    border: 1px solid #d5d1c4;
    border-radius: 12px;
    margin-top: 12px;
    padding: 16px 14px 14px 14px;
    font-weight: 700;
    font-size: 14px;
    color: #2c2a26;
}

QGroupBox::title {
    subcontrol-origin: margin;
    subcontrol-position: top left;
    padding: 2px 10px;
    color: #2c2a26;
    font-weight: 700;
}

/* --- Tooltips --- */
QToolTip {
    background-color: #f5f4ee;
    color: #2c2a26;
    border: 1px solid #d5d1c4;
    border-radius: 8px;
    padding: 5px 9px;
    font-size: 12px;
}

/* --- Status bar label --- */
QLabel#StatusLabel {
    color: #7a766e;
    font-size: 13px;
    font-weight: 500;
}

/* --- Badge pills (understated warm theme-matched chips) --- */
QLabel#BadgeGreen {
    color: #2c6648;
    font-weight: 600;
    font-size: 11px;
    background-color: #e4ebe3;
    border: 1px solid #c1cfc0;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeAmber {
    color: #965418;
    font-weight: 600;
    font-size: 11px;
    background-color: #efe7db;
    border: 1px solid #d6c5ad;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeBlue {
    color: #2b5c82;
    font-weight: 600;
    font-size: 11px;
    background-color: #e3e8ec;
    border: 1px solid #c0cbd3;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeMuted {
    color: #6b675f;
    font-weight: 600;
    font-size: 11px;
    background-color: #eae7dd;
    border: 1px solid #ccc7ba;
    padding: 3px 10px;
    border-radius: 10px;
}

QLabel#BadgeRed {
    color: #a93226;
    font-weight: 600;
    font-size: 11px;
    background-color: #f1e1df;
    border: 1px solid #dabab6;
    padding: 3px 10px;
    border-radius: 10px;
}

QPushButton#DiskSubTab {
    background-color: transparent;
    color: #7a766e;
    border: 1px solid transparent;
    border-radius: 10px;
    padding: 8px 16px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#DiskSubTab:hover {
    background-color: #e0ded4;
    color: #2c2a26;
}

QPushButton#DiskSubTab:checked {
    background-color: #ffffff;
    color: #c0392b;
    font-weight: 700;
    border: 1px solid #c0392b;
}

QPushButton#DriveCardBtn {
    text-align: left;
    background-color: #f5f4ee;
    border: 1px solid #d5d1c4;
    border-radius: 14px;
    padding: 10px 14px;
    color: #2c2a26;
}

QPushButton#DriveCardBtn:hover {
    background-color: #ffffff;
    border-color: #9e9a92;
}

QPushButton#DriveCardBtn:checked {
    background-color: #ffffff;
    border: 1px solid #c0392b;
}

/* --- Dashboard Overview Tabs, Range Pills & Subtle Actions --- */
QPushButton#OverviewTab {
    background-color: transparent;
    color: #7a766e;
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 0px;
    padding: 6px 12px;
    font-weight: 600;
    font-size: 13px;
}

QPushButton#OverviewTab:hover {
    color: #2c2a26;
}

QPushButton#OverviewTab:checked {
    color: #2c2a26;
    font-weight: 700;
    border-bottom: 2px solid #c0392b;
}

QPushButton#RangePill {
    background-color: transparent;
    color: #7a766e;
    border: 1px solid transparent;
    border-radius: 9px;
    padding: 4px 10px;
    font-weight: 600;
    font-size: 12px;
}

QPushButton#RangePill:hover {
    background-color: #e0ded4;
    color: #2c2a26;
}

QPushButton#RangePill:checked {
    background-color: #ffffff;
    color: #2c2a26;
    border: 1px solid #c5c1b8;
}

QPushButton#GhostLinkButton {
    background-color: transparent;
    color: #4a4740;
    border: none;
    padding: 4px 8px;
    font-weight: 600;
    font-size: 12px;
}

QPushButton#GhostLinkButton:hover {
    color: #c0392b;
}

QPushButton#IconActionBtn {
    background-color: transparent;
    border: none;
    border-radius: 4px;
    padding: 4px;
}

QPushButton#IconActionBtn:hover {
    background-color: #e4e1d6;
}
"""


def get_stylesheet(theme_name: str) -> str:
    """Return the Qt stylesheet matching the requested theme name."""
    check_svg = (
        Path(__file__).resolve().parent / "assets" / "icons" / "checkmark-white.svg"
    ).as_posix()
    qss = LIGHT_THEME_QSS if theme_name.lower() == "light" else DARK_THEME_QSS
    return qss.replace("__CHECKMARK_URL__", check_svg)
