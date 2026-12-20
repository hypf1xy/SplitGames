PLAYER_COLORS = ["#4f8cff", "#22c55e", "#f59e0b", "#ec4899"]

THEMES = {
    "midnight": {"bg": "#13151b", "bar": "#191c24", "side": "#171a21", "card": "#1b1f29", "hover": "#202532", "border": "#2a3040", "accent": "#4f8cff", "btn": "#2563eb", "btn_h": "#3b82f6", "txt": "#e6e9f2", "sub": "#8f98ad"},
    "graphite": {"bg": "#161618", "bar": "#1d1d20", "side": "#1a1a1d", "card": "#212126", "hover": "#292930", "border": "#35353d", "accent": "#f59e0b", "btn": "#b45309", "btn_h": "#d97706", "txt": "#ececef", "sub": "#9c9ca6"},
    "emerald": {"bg": "#101715", "bar": "#151f1c", "side": "#131b19", "card": "#192521", "hover": "#1f2f29", "border": "#2a3f37", "accent": "#10b981", "btn": "#047857", "btn_h": "#059669", "txt": "#e6f2ee", "sub": "#89a59b"},
}


def get_qss(name: str = "midnight") -> str:
    p = THEMES.get(name, THEMES["midnight"])
    return f"""
QMainWindow, QWidget {{ background-color: {p['bg']}; color: {p['txt']}; font-size: 13px; }}
QFrame#TopBar {{ background-color: {p['bar']}; border-bottom: 1px solid {p['border']}; }}
QFrame#SideBar {{ background-color: {p['side']}; border-right: 1px solid {p['border']}; }}
QFrame#RightPanel {{ background-color: {p['bar']}; border-left: 1px solid {p['border']}; }}
QWidget#RightInner {{ background-color: transparent; }}
QFrame#LogDrawer {{ background-color: #0e1015; border-top: 1px solid {p['border']}; }}
QFrame#BottomBar {{ background-color: {p['side']}; border-top: 1px solid {p['border']}; }}
QFrame#StatCard {{ background-color: {p['card']}; border: 1px solid {p['border']}; border-radius: 10px; }}
QFrame#GameCard {{ background-color: {p['card']}; border: 2px solid {p['border']}; border-radius: 12px; }}
QFrame#GameCard:hover {{ background-color: {p['hover']}; border: 2px solid {p['accent']}; }}
QFrame#GameCard[selected="true"] {{ background-color: {p['hover']}; border: 2px solid {p['accent']}; }}
QLabel#TitleLbl {{ font-size: 17px; font-weight: 700; color: #f2f4fa; background: transparent; }}
QLabel#SubLbl {{ font-size: 11px; color: {p['sub']}; background: transparent; }}
QLabel#SectionLbl {{ font-size: 11px; font-weight: 700; color: {p['sub']}; background: transparent; }}
QLabel#PillOk {{ background: #163325; color: #4ade80; border: 1px solid #21543a; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }}
QLabel#PillWarn {{ background: #382c12; color: #fbbf24; border: 1px solid #594419; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }}
QLabel#PillBad {{ background: #3b191d; color: #f87171; border: 1px solid #63282f; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }}
QLabel#PillInfo {{ background: {p['hover']}; color: #93c5fd; border: 1px solid {p['border']}; border-radius: 11px; padding: 2px 10px; font-size: 11px; font-weight: 600; }}
QLabel#Badge {{ background: {p['hover']}; color: {p['txt']}; border-radius: 6px; padding: 2px 6px; font-size: 10px; font-weight: 600; }}
QLabel#BadgeRun {{ background: #14532d; color: #86efac; border-radius: 6px; padding: 2px 7px; font-size: 10px; font-weight: 700; }}
QLabel#BadgeNet {{ background: #172f4a; color: #7dd3fc; border-radius: 6px; padding: 2px 6px; font-size: 10px; font-weight: 600; }}
QPushButton {{ background-color: {p['card']}; color: {p['txt']}; border: 1px solid {p['border']}; border-radius: 8px; padding: 5px 11px; font-weight: 600; }}
QPushButton:hover {{ background-color: {p['hover']}; border-color: {p['accent']}; }}
QPushButton:disabled {{ background-color: {p['side']}; color: #5f677a; border-color: {p['border']}; }}
QPushButton:checked {{ background-color: {p['btn']}; border-color: {p['accent']}; color: #ffffff; }}
QPushButton#NavBtn {{ text-align: left; padding: 9px 12px; background: transparent; border: 1px solid transparent; border-radius: 9px; color: {p['sub']}; font-weight: 600; }}
QPushButton#NavBtn:hover {{ background-color: {p['hover']}; color: #f1f4fa; }}
QPushButton#NavBtn[active="true"] {{ background-color: {p['hover']}; border-color: {p['accent']}; color: #ffffff; }}
QPushButton#MiniBtn {{ padding: 1px 9px; font-size: 11px; border-radius: 6px; }}
QPushButton#PrimaryBtn {{ background-color: {p['btn']}; border: 1px solid {p['accent']}; color: #ffffff; font-size: 14px; font-weight: 700; padding: 9px 14px; border-radius: 9px; }}
QPushButton#PrimaryBtn:hover {{ background-color: {p['btn_h']}; }}
QPushButton#PrimaryBtn:disabled {{ background-color: {p['card']}; border-color: {p['border']}; color: #6c7a96; }}
QPushButton#DangerBtn {{ background-color: #991b1b; border: 1px solid #dc2626; color: #fee2e2; font-weight: 700; padding: 7px 12px; }}
QPushButton#DangerBtn:hover {{ background-color: #b91c1c; }}
QPushButton#AccentBtn {{ background-color: #1d4e38; border: 1px solid #22c55e; color: #dcfce7; font-weight: 700; padding: 7px 12px; }}
QPushButton#AccentBtn:hover {{ background-color: #226144; }}
QLineEdit, QComboBox, QSpinBox, QDoubleSpinBox {{ background-color: {p['card']}; border: 1px solid {p['border']}; border-radius: 7px; padding: 5px 9px; color: #eef1f8; }}
QLineEdit:focus, QComboBox:focus, QSpinBox:focus, QDoubleSpinBox:focus {{ border-color: {p['accent']}; }}
QComboBox QAbstractItemView {{ background-color: {p['card']}; color: #eef1f8; selection-background-color: {p['btn']}; border: 1px solid {p['border']}; }}
QPlainTextEdit {{ background-color: #0d0f14; color: #d6dce9; border: 1px solid {p['border']}; border-radius: 6px; font-family: monospace; font-size: 11px; }}
QTableWidget {{ background-color: {p['bar']}; alternate-background-color: {p['card']}; border: 1px solid {p['border']}; border-radius: 8px; gridline-color: {p['border']}; selection-background-color: {p['btn']}; }}
QHeaderView::section {{ background-color: {p['hover']}; color: {p['txt']}; padding: 6px 8px; border: none; border-bottom: 1px solid {p['border']}; font-weight: 700; }}
QTabWidget::pane {{ border: 1px solid {p['border']}; border-radius: 8px; background-color: {p['side']}; top: -1px; }}
QTabBar::tab {{ background-color: {p['card']}; color: {p['sub']}; border: 1px solid {p['border']}; border-bottom: none; padding: 7px 12px; margin-right: 3px; border-top-left-radius: 7px; border-top-right-radius: 7px; font-weight: 600; }}
QTabBar::tab:selected {{ background-color: {p['hover']}; color: #ffffff; border-color: {p['accent']}; }}
QCheckBox {{ spacing: 7px; color: {p['txt']}; background: transparent; }}
QScrollArea {{ border: none; background: transparent; }}
QScrollBar:vertical {{ background: {p['side']}; width: 9px; margin: 0; border-radius: 4px; }}
QScrollBar::handle:vertical {{ background: {p['border']}; min-height: 24px; border-radius: 4px; }}
QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical {{ height: 0; }}
"""


DARK_QSS = get_qss("midnight")
