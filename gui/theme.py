PLAYER_COLORS = ["#4f8cff", "#22c55e", "#f59e0b", "#ec4899"]

DARK_QSS = """
QMainWindow, QWidget {
    background-color: #13151b;
    color: #e6e9f2;
    font-size: 13px;
}
QFrame#TopBar { background-color: #191c24; border-bottom: 1px solid #282d3b; }
QFrame#SideBar { background-color: #171a21; border-right: 1px solid #282d3b; }
QFrame#RightPanel { background-color: #191c24; border-left: 1px solid #282d3b; }
QWidget#RightInner { background-color: transparent; }
QFrame#LogDrawer { background-color: #101218; border-top: 1px solid #2b3140; }
QFrame#BottomBar { background-color: #171a21; border-top: 1px solid #282d3b; }
QFrame#StatCard { background-color: #1b1f29; border: 1px solid #2a3040; border-radius: 10px; }
QFrame#GameCard { background-color: #1b1f29; border: 2px solid #282e3d; border-radius: 12px; }
QFrame#GameCard:hover { background-color: #202532; border: 2px solid #415173; }
QFrame#GameCard[selected="true"] { background-color: #212838; border: 2px solid #4f8cff; }
QLabel#TitleLbl { font-size: 17px; font-weight: 700; color: #f2f4fa; background: transparent; }
QLabel#SubLbl { font-size: 11px; color: #8f98ad; background: transparent; }
QLabel#SectionLbl { font-size: 11px; font-weight: 700; color: #9ea8be; background: transparent; }
QLabel#PillOk { background: #163325; color: #4ade80; border: 1px solid #21543a; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }
QLabel#PillWarn { background: #382c12; color: #fbbf24; border: 1px solid #594419; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }
QLabel#PillBad { background: #3b191d; color: #f87171; border: 1px solid #63282f; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }
QLabel#PillInfo { background: #1c2436; color: #93c5fd; border: 1px solid #2c3a57; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }
QLabel#Badge { background: #262c3b; color: #c7d0e2; border-radius: 6px; padding: 2px 6px; font-size: 10px; font-weight: 600; }
QLabel#BadgeRun { background: #14532d; color: #86efac; border-radius: 6px; padding: 2px 7px; font-size: 10px; font-weight: 700; }
QLabel#BadgeNet { background: #172f4a; color: #7dd3fc; border-radius: 6px; padding: 2px 6px; font-size: 10px; font-weight: 600; }
QPushButton { background-color: #242936; color: #e6e9f2; border: 1px solid #32394c; border-radius: 8px; padding: 5px 11px; font-weight: 600; }
QPushButton:hover { background-color: #2d3445; border-color: #485470; }
QPushButton:pressed { background-color: #1e222d; }
QPushButton:disabled { background-color: #1b1e27; color: #5f677a; border-color: #252a36; }
QPushButton:checked { background-color: #263f6b; border-color: #4f8cff; color: #ffffff; }
QPushButton#NavBtn { text-align: left; padding: 9px 12px; background: transparent; border: 1px solid transparent; border-radius: 9px; color: #aeb6ca; font-weight: 600; }
QPushButton#NavBtn:hover { background-color: #202532; color: #f1f4fa; }
QPushButton#NavBtn[active="true"] { background-color: #233352; border-color: #3d63ad; color: #ffffff; }
QPushButton#MiniBtn { padding: 1px 9px; font-size: 11px; border-radius: 6px; }
QPushButton#PrimaryBtn { background-color: #2563eb; border: 1px solid #3b82f6; color: #ffffff; font-size: 14px; font-weight: 700; padding: 9px 14px; border-radius: 9px; }
QPushButton#PrimaryBtn:hover { background-color: #3b82f6; }
QPushButton#PrimaryBtn:disabled { background-color: #1f2b44; border-color: #273756; color: #6c7a96; }
QPushButton#DangerBtn { background-color: #991b1b; border: 1px solid #dc2626; color: #fee2e2; font-weight: 700; padding: 7px 12px; }
QPushButton#DangerBtn:hover { background-color: #b91c1c; }
QPushButton#DangerBtn:disabled { background-color: #2b1a1d; border-color: #3b2226; color: #75565b; }
QPushButton#AccentBtn { background-color: #1d4e38; border: 1px solid #22c55e; color: #dcfce7; font-weight: 700; padding: 7px 12px; }
QPushButton#AccentBtn:hover { background-color: #226144; }
QLineEdit, QComboBox, QSpinBox, QDoubleSpinBox { background-color: #1c202b; border: 1px solid #31384a; border-radius: 7px; padding: 5px 9px; color: #eef1f8; }
QLineEdit:focus, QComboBox:focus, QSpinBox:focus, QDoubleSpinBox:focus { border-color: #4f8cff; }
QComboBox::drop-down { border: none; width: 20px; }
QComboBox QAbstractItemView { background-color: #1b1f29; color: #eef1f8; selection-background-color: #2b4a80; border: 1px solid #333b4f; }
QPlainTextEdit { background-color: #0d0f14; color: #d6dce9; border: 1px solid #252b38; border-radius: 6px; font-family: monospace; font-size: 11px; }
QTableWidget { background-color: #181c24; alternate-background-color: #1c202a; border: 1px solid #2a3040; border-radius: 8px; gridline-color: #262c3a; selection-background-color: #263f6b; }
QHeaderView::section { background-color: #202532; color: #aeb8cc; padding: 6px 8px; border: none; border-bottom: 1px solid #30374a; font-weight: 700; }
QTabWidget::pane { border: 1px solid #2a3040; border-radius: 8px; background-color: #171a22; top: -1px; }
QTabBar::tab { background-color: #1d212c; color: #9ea8be; border: 1px solid #2a3040; border-bottom: none; padding: 7px 14px; margin-right: 3px; border-top-left-radius: 7px; border-top-right-radius: 7px; font-weight: 600; }
QTabBar::tab:selected { background-color: #233352; color: #ffffff; border-color: #3d63ad; }
QTabBar::tab:hover { background-color: #252b3a; color: #e6e9f2; }
QCheckBox { spacing: 7px; color: #d6dce9; background: transparent; }
QScrollArea { border: none; background: transparent; }
QScrollBar:vertical { background: #14171e; width: 9px; margin: 0; border-radius: 4px; }
QScrollBar::handle:vertical { background: #31384b; min-height: 24px; border-radius: 4px; }
QScrollBar::handle:vertical:hover { background: #48526e; }
QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0; }
"""
