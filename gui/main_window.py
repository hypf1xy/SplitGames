import os, sys, time
from PySide6.QtCore import QEvent, QObject, QProcess, QProcessEnvironment, QRunnable, QThreadPool, Qt, QTimer, QUrl, Signal
from PySide6.QtNetwork import QLocalServer, QLocalSocket
from PySide6.QtGui import QAction, QDesktopServices, QKeySequence, QShortcut
from PySide6.QtWidgets import (
    QAbstractItemView, QApplication, QButtonGroup, QCheckBox, QComboBox, QFrame,
    QGridLayout, QHBoxLayout, QHeaderView, QInputDialog, QLabel, QLineEdit, QMainWindow,
    QMenu, QMessageBox, QPlainTextEdit, QPushButton, QScrollArea, QSizePolicy,
    QStackedWidget, QSystemTrayIcon, QTableWidget, QTableWidgetItem, QVBoxLayout, QWidget
)
import core, theme, widgets, editor, manager, gamepad, settings

class _WorkerSignals(QObject):
    done = Signal(object)


class _FuncWorker(QRunnable):
    def __init__(self, fn):
        super().__init__()
        self._fn = fn
        self.signals = _WorkerSignals()

    def run(self):
        try:
            res = self._fn()
        except Exception as exc:
            res = {"_error": str(exc)}
        self.signals.done.emit(res)


class MainWindow(QMainWindow):
    def __init__(self, smoke_mode=False):
        super().__init__()
        self.smoke_mode = smoke_mode
        self._quitting = False
        self._loading_game = False
        self._procs = []
        self._gui_log = []
        self._log_sig = None
        self.ui_cfg = core.load_ui_cfg()
        self.monitors = core.get_monitors()
        self.games = core.list_games()
        self.games_map = {g["_slug"]: g for g in self.games}
        self.pads = core.get_pads()
        self.sessions = core.get_active_sessions()
        self.selected_slug = self.games[0]["_slug"] if self.games else ""
        self._pad_order = []
        self._launch_guard_until = 0.0
        self._input_fp = core.get_input_fingerprint()
        self._cards = {}
        self._grid_cols = 0
        self._tray_notified = False
        self._syncing_toggles = False
        self._assign_mode = False
        self._assign_picked = []
        self._status_busy = False
        self._relay_busy = False
        self._active_workers = set()
        self._pool = QThreadPool.globalInstance()
        self.tray = None
        self.setWindowTitle("SplitGames")
        self.setWindowIcon(widgets.make_app_icon())
        self.resize(int(self.ui_cfg.get("width", 1280)), int(self.ui_cfg.get("height", 820)))
        self.setMinimumSize(1020, 660)
        self._build_ui()
        self._build_tray()
        self._rebuild_cards()
        self.editor_page.refresh_games(self.games, self.selected_slug, self.sessions)
        self.manager_page.refresh_all(self.games)
        if self.selected_slug: self.select_game(self.selected_slug)
        self._refresh_status()
        self._refresh_pads_table()
        self._refresh_profiles_table()
        self._refresh_log_sources()
        if self.ui_cfg.get("log_open", False): self._set_log_open(True)
        self._status_timer = QTimer(self); self._status_timer.setInterval(2500); self._status_timer.timeout.connect(self._refresh_status)
        self._log_timer = QTimer(self); self._log_timer.setInterval(800); self._log_timer.timeout.connect(self._tail_selected_log)
        self.gp_mon = gamepad.GamepadMonitor(self)
        self.gp_mon.padEvent.connect(self._on_pad_event)
        self.gp_mon.navAction.connect(self._on_pad_nav)
        self.gp_mon.statusChanged.connect(self._on_gp_status)
        self._refresh_relay_stats()
        if not smoke_mode:
            self._status_timer.start(); self._log_timer.start(); self._sync_gamepad_mon()
            for _seq, _fn in (("Ctrl+L", self.launch_selected), ("Ctrl+K", self.stop_selected), ("Ctrl+T", self.swap_live_screens), ("Ctrl+R", self.refresh_all)):
                QShortcut(QKeySequence(_seq), self).activated.connect(_fn)

        if core.LAST_UI_CFG_ERR:
            self._set_status("WARN: " + core.LAST_UI_CFG_ERR)
            if not smoke_mode:
                QMessageBox.warning(
                    self,
                    "Global Settings Load Warning",
                    f"{core.LAST_UI_CFG_ERR}\n\nFactory defaults are active. The original file will be backed up before overwriting on Save.",
                )

    def _build_ui(self):
        root = QWidget(); self.setCentralWidget(root)
        v = QVBoxLayout(root); v.setContentsMargins(0, 0, 0, 0); v.setSpacing(0)

        top = QFrame(); top.setObjectName("TopBar"); top.setFixedHeight(54)
        tl = QHBoxLayout(top); tl.setContentsMargins(16, 0, 16, 0); tl.setSpacing(8)
        logo = QLabel(); logo.setPixmap(widgets.make_app_icon().pixmap(28, 28)); logo.setStyleSheet("background:transparent;")
        tl.addWidget(logo, 0, Qt.AlignmentFlag.AlignVCenter)
        tbox = QVBoxLayout(); tbox.setSpacing(0)
        ttl = QLabel("SplitGames"); ttl.setObjectName("TitleLbl")
        self.sub_lbl = QLabel("Lutris / umu-run · " + str(len(self.games)) + " games"); self.sub_lbl.setObjectName("SubLbl")
        tbox.addWidget(ttl); tbox.addWidget(self.sub_lbl); tl.addLayout(tbox)
        tl.addStretch(1)
        self.pill_net = QLabel("split-net"); self.pill_relay = QLabel("relay")
        self.pill_pads = QLabel("Pads: 0"); self.pill_ram = QLabel("RAM")
        for pl in (self.pill_net, self.pill_relay, self.pill_pads, self.pill_ram):
            pl.setObjectName("PillInfo")
            pl.setFixedHeight(26)
            pl.setAlignment(Qt.AlignmentFlag.AlignCenter)
            pl.setSizePolicy(QSizePolicy.Policy.Preferred, QSizePolicy.Policy.Fixed)
            tl.addWidget(pl, 0, Qt.AlignmentFlag.AlignVCenter)
        btn_ref = QPushButton("Refresh"); btn_ref.setFixedHeight(30); btn_ref.clicked.connect(self.refresh_all)
        tl.addWidget(btn_ref, 0, Qt.AlignmentFlag.AlignVCenter)
        v.addWidget(top)

        body = QHBoxLayout(); body.setContentsMargins(0, 0, 0, 0); body.setSpacing(0)
        side = QFrame(); side.setObjectName("SideBar"); side.setFixedWidth(196)
        sl = QVBoxLayout(side); sl.setContentsMargins(10, 14, 10, 12); sl.setSpacing(5)
        self.nav_btns = []
        nav_items = (
            "Library",
            "Game Settings",
            "Add && Remove",
            "Controllers && Profiles",
            "System && Maintenance",
            "Global Settings",
        )
        for idx, text in enumerate(nav_items):
            b = QPushButton(text); b.setObjectName("NavBtn")
            b.setProperty("active", "true" if idx == 0 else "false")
            b.clicked.connect(lambda _chk=False, ix=idx: self.switch_page(ix))
            sl.addWidget(b); self.nav_btns.append(b)
        sl.addStretch(1)
        self.cb_hide_launch = QCheckBox("Hide to tray on launch")
        self.cb_hide_launch.setChecked(bool(self.ui_cfg.get("hide_on_launch", False)))
        self.cb_hide_launch.toggled.connect(lambda _v: self._on_sidebar_toggle())
        self.cb_tray_close = QCheckBox("Minimize to tray on close")
        self.cb_tray_close.setChecked(bool(self.ui_cfg.get("minimize_on_close", True)))
        self.cb_tray_close.toggled.connect(lambda _v: self._on_sidebar_toggle())
        self.cb_pad_nav = QCheckBox("Gamepad UI navigation")
        self.cb_pad_nav.setChecked(bool(self.ui_cfg.get("pad_nav", False)))
        self.cb_pad_nav.toggled.connect(lambda _v: self._on_sidebar_toggle())
        sl.addWidget(self.cb_hide_launch); sl.addWidget(self.cb_tray_close); sl.addWidget(self.cb_pad_nav)
        ver_lbl = QLabel("v1.0 · PySide6"); ver_lbl.setObjectName("SubLbl"); ver_lbl.setContentsMargins(4, 6, 0, 0)
        sl.addWidget(ver_lbl)
        body.addWidget(side)

        self.stack = QStackedWidget()
        self.stack.addWidget(self._build_library_page())
        self.editor_page = editor.GameEditorPage()
        self.editor_page.gameSaved.connect(self._on_game_saved)
        self.editor_page.runActionRequested.connect(self._on_page_action)
        self.stack.addWidget(self.editor_page)
        self.manager_page = manager.GameManagerPage()
        self.manager_page.runActionRequested.connect(self._on_page_action)
        self.stack.addWidget(self.manager_page)
        self.stack.addWidget(self._build_pads_page())
        self.stack.addWidget(self._build_system_page())
        self.settings_page = settings.GlobalSettingsPage(self.ui_cfg)
        self.settings_page.settingsSaved.connect(self._on_settings_saved)
        self.stack.addWidget(self.settings_page)
        body.addWidget(self.stack, 1)
        v.addLayout(body, 1)

        bbar = QFrame(); bbar.setObjectName("BottomBar"); bbar.setFixedHeight(38)
        bl = QHBoxLayout(bbar); bl.setContentsMargins(12, 0, 12, 0); bl.setSpacing(10)
        self.btn_log_toggle = QPushButton("Log Drawer ▲"); self.btn_log_toggle.setObjectName("MiniBtn"); self.btn_log_toggle.setFixedHeight(26); self.btn_log_toggle.setMinimumWidth(132)
        self.btn_log_toggle.clicked.connect(lambda: self._set_log_open(not self.log_drawer.isVisible()))
        bl.addWidget(self.btn_log_toggle, 0, Qt.AlignmentFlag.AlignVCenter)
        self.status_lbl = QLabel("Ready."); self.status_lbl.setObjectName("SubLbl")
        bl.addWidget(self.status_lbl, 1)
        v.addWidget(bbar)

        self.log_drawer = QFrame(); self.log_drawer.setObjectName("LogDrawer"); self.log_drawer.setFixedHeight(168)
        ldl = QVBoxLayout(self.log_drawer); ldl.setContentsMargins(10, 6, 10, 8); ldl.setSpacing(5)
        ltop = QHBoxLayout(); ltop.setSpacing(8)
        ltop.addWidget(QLabel("Source:"))
        self.log_combo = QComboBox(); self.log_combo.setMinimumWidth(220); self.log_combo.currentIndexChanged.connect(self._on_log_source_changed)
        ltop.addWidget(self.log_combo); ltop.addStretch(1)
        btn_copy_log = QPushButton("Copy Log"); btn_copy_log.clicked.connect(self._copy_log)
        btn_clr_log = QPushButton("Clear"); btn_clr_log.clicked.connect(self._clear_log)
        ltop.addWidget(btn_copy_log); ltop.addWidget(btn_clr_log)
        ldl.addLayout(ltop)
        self.log_view = QPlainTextEdit(); self.log_view.setReadOnly(True); self.log_view.setMaximumBlockCount(1600)
        ldl.addWidget(self.log_view, 1)
        self.log_drawer.setVisible(False); v.addWidget(self.log_drawer)

    def _build_library_page(self):
        page = QWidget(); hl = QHBoxLayout(page); hl.setContentsMargins(0, 0, 0, 0); hl.setSpacing(0)
        left = QWidget(); ll = QVBoxLayout(left); ll.setContentsMargins(16, 12, 14, 12); ll.setSpacing(10)
        self.search_edit = QLineEdit(); self.search_edit.setPlaceholderText("Search games..."); self.search_edit.textChanged.connect(self._place_cards)
        ll.addWidget(self.search_edit)
        self.cards_scroll = QScrollArea(); self.cards_scroll.setWidgetResizable(True)
        self.games_host = QWidget()
        hv = QVBoxLayout(self.games_host); hv.setContentsMargins(0, 0, 0, 0); hv.setSpacing(10)
        self.games_grid = QGridLayout(); self.games_grid.setSpacing(12); self.games_grid.setAlignment(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignTop)
        hv.addLayout(self.games_grid); hv.addStretch(1)
        self.cards_scroll.setWidget(self.games_host); ll.addWidget(self.cards_scroll, 1)
        self.pad_nav_hint = QLabel("Gamepad Nav Active: ◄► Game · ▲▼ 1-4P · X Layout · Y Swap Pads · A Launch (auto-pauses while playing)")
        self.pad_nav_hint.setObjectName("PillInfo"); self.pad_nav_hint.setWordWrap(True); self.pad_nav_hint.setVisible(False)
        ll.addWidget(self.pad_nav_hint)
        hl.addWidget(left, 1)

        rp = QFrame(); rp.setObjectName("RightPanel"); rp.setFixedWidth(382)
        rscroll = QScrollArea(); rscroll.setWidgetResizable(True); rscroll.setFrameShape(QFrame.Shape.NoFrame)
        rinner = QWidget(); rinner.setObjectName("RightInner")
        rl = QVBoxLayout(rinner); rl.setContentsMargins(14, 10, 14, 12); rl.setSpacing(7)
        self.sel_title = QLabel("Select a game"); self.sel_title.setStyleSheet("font-size:17px; font-weight:700; color:#f4f7fc; background:transparent;"); self.sel_title.setWordWrap(True)
        self.sel_meta = QLabel("-"); self.sel_meta.setObjectName("SubLbl"); self.sel_meta.setWordWrap(True)
        self.sel_state = QLabel("READY"); self.sel_state.setObjectName("PillInfo"); self.sel_state.setFixedHeight(24); self.sel_state.setAlignment(Qt.AlignmentFlag.AlignCenter)
        rl.addWidget(self.sel_title); rl.addWidget(self.sel_meta); rl.addWidget(self.sel_state)
        rl.addWidget(self._sec_lbl("SCREEN PREVIEW"))
        self.preview = widgets.LayoutPreviewWidget(); self.preview.pairSwapRequested.connect(self._on_preview_swap)
        rl.addWidget(self.preview)
        self.preview_hint = QLabel("Click slots to swap launch controller mapping."); self.preview_hint.setObjectName("SubLbl"); self.preview_hint.setWordWrap(True)
        rl.addWidget(self.preview_hint)
        rl.addWidget(self._sec_lbl("PLAYERS"))
        prow = QHBoxLayout(); prow.setSpacing(6)
        self.players_grp = QButtonGroup(self); self.players_grp.setExclusive(True); self.p_btns = {}
        for n in (1, 2, 3, 4):
            bt = QPushButton(str(n) + "P"); bt.setCheckable(True); bt.setMinimumHeight(30)
            self.players_grp.addButton(bt, n)
            bt.clicked.connect(lambda _chk=False, nn=n: self._on_players_changed(nn))
            prow.addWidget(bt); self.p_btns[n] = bt
        rl.addLayout(prow)
        rl.addWidget(self._sec_lbl("SPLIT LAYOUT (2P)"))
        lrow = QHBoxLayout(); lrow.setSpacing(6)
        self.btn_vert = QPushButton("Side by Side"); self.btn_vert.setCheckable(True)
        self.btn_horiz = QPushButton("Top / Bottom"); self.btn_horiz.setCheckable(True)
        self.layout_grp = QButtonGroup(self); self.layout_grp.setExclusive(True)
        self.layout_grp.addButton(self.btn_vert, 1); self.layout_grp.addButton(self.btn_horiz, 0)
        self.btn_vert.clicked.connect(self._on_layout_changed); self.btn_horiz.clicked.connect(self._on_layout_changed)
        lrow.addWidget(self.btn_vert); lrow.addWidget(self.btn_horiz); rl.addLayout(lrow)
        self.cb_force_split = QCheckBox("Force single monitor (--split)"); self.cb_force_split.toggled.connect(lambda _v: self._update_preview())
        self.cb_gamescope = QCheckBox("Use gamescope"); self.cb_gamescope.setChecked(True)
        self.cb_netns = QCheckBox("Virtual LAN isolation (netns)")
        rl.addWidget(self.cb_force_split); rl.addWidget(self.cb_gamescope); rl.addWidget(self.cb_netns)
        self.cb_iso_dbus_ovr = QComboBox(); self.cb_iso_dbus_ovr.addItems(["Default", "On", "Off"])
        self.cb_exp_wl_ovr = QComboBox(); self.cb_exp_wl_ovr.addItems(["Default", "On", "Off"])
        self.cb_iso_dev_ovr = QComboBox(); self.cb_iso_dev_ovr.addItems(["Default", "On", "Off"])
        self.cb_wm_ovr = QComboBox(); self.cb_wm_ovr.addItems(["auto", "kwin", "hyprland", "niri"])
        self.cb_mon_ovr = QComboBox(); self.cb_mon_ovr.addItem("Auto", None)
        for _mi in range(len(self.monitors)): self.cb_mon_ovr.addItem(f"Mon {_mi}", _mi)
        _og = QGridLayout(); _og.setSpacing(4)
        for _ci, (_lt, _cw) in enumerate((("D-Bus", self.cb_iso_dbus_ovr), ("Wayland", self.cb_exp_wl_ovr), ("/dev", self.cb_iso_dev_ovr))):
            _og.addWidget(QLabel(_lt), 0, _ci); _og.addWidget(_cw, 1, _ci)
        _og.addWidget(QLabel("WM"), 2, 0); _og.addWidget(self.cb_wm_ovr, 2, 1)
        _og.addWidget(self.cb_mon_ovr, 2, 2); rl.addLayout(_og)
        self.cb_split_debug = QCheckBox("Debug env (SPLIT_DEBUG=1)"); rl.addWidget(self.cb_split_debug)
        pad_hdr = QHBoxLayout(); pad_hdr.addWidget(self._sec_lbl("CONTROLLER MAPPING")); pad_hdr.addStretch(1)
        btn_pad_swp = QPushButton("Swap P1↔P2"); btn_pad_swp.setObjectName("MiniBtn"); btn_pad_swp.setFixedHeight(22); btn_pad_swp.clicked.connect(lambda: self._on_preview_swap(0, 1))
        btn_pad_rst = QPushButton("Reset"); btn_pad_rst.setObjectName("MiniBtn"); btn_pad_rst.setFixedHeight(22); btn_pad_rst.clicked.connect(self._reset_launch_pads)
        pad_hdr.addWidget(btn_pad_swp); pad_hdr.addWidget(btn_pad_rst); rl.addLayout(pad_hdr)
        self.pad_map_lbl = QLabel("-"); self.pad_map_lbl.setObjectName("SubLbl"); self.pad_map_lbl.setWordWrap(True); rl.addWidget(self.pad_map_lbl)
        self.btn_launch = QPushButton("LAUNCH"); self.btn_launch.setObjectName("PrimaryBtn"); self.btn_launch.clicked.connect(self.launch_selected)
        rl.addWidget(self.btn_launch)
        arow = QHBoxLayout(); arow.setSpacing(6)
        self.btn_swap_live = QPushButton("Swap Screens"); self.btn_swap_live.setObjectName("AccentBtn"); self.btn_swap_live.clicked.connect(self.swap_live_screens)
        self.btn_stop = QPushButton("Stop"); self.btn_stop.setObjectName("DangerBtn"); self.btn_stop.clicked.connect(self.stop_selected)
        arow.addWidget(self.btn_swap_live); arow.addWidget(self.btn_stop); rl.addLayout(arow)
        frow = QHBoxLayout(); frow.setSpacing(5)
        for lbl, fn in (("Edit", self._edit_selected), ("Saves", self._open_game_saves), ("Overlay", self._open_game_overlay), ("Logs", self._open_game_logs)):
            bt = QPushButton(lbl); bt.setObjectName("MiniBtn"); bt.setFixedHeight(26); bt.clicked.connect(fn); frow.addWidget(bt)
        rl.addLayout(frow); rl.addStretch(1)
        rscroll.setWidget(rinner)
        rpl = QVBoxLayout(rp); rpl.setContentsMargins(0, 0, 0, 0); rpl.addWidget(rscroll)
        hl.addWidget(rp); return page

    def _build_pads_page(self):
        page = QWidget(); v = QVBoxLayout(page); v.setContentsMargins(18, 16, 18, 16); v.setSpacing(12)
        h1 = QHBoxLayout(); t1 = QLabel("Connected Controllers (Persistent Order)"); t1.setObjectName("TitleLbl")
        h1.addWidget(t1); h1.addStretch(1)
        for lbl, fn in (("Refresh", self.refresh_all), ("Up", lambda: self._move_pad(-1)), ("Down", lambda: self._move_pad(1)), ("Swap P1 ↔ P2", self._swap_pad_order), ("Reset", self._reset_pad_order)):
            b = QPushButton(lbl); b.clicked.connect(fn); h1.addWidget(b)
        v.addLayout(h1)
        self.pads_table = QTableWidget(0, 6)
        self.pads_table.setHorizontalHeaderLabels(["Order", "Controller Name", "Event", "JS", "Physical Path", "Uniq"])
        self.pads_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.pads_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.pads_table.setAlternatingRowColors(True); self.pads_table.verticalHeader().setVisible(False)
        self.pads_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        self.pads_table.horizontalHeader().setSectionResizeMode(4, QHeaderView.ResizeMode.Stretch)
        self.pads_table.setFixedHeight(210); v.addWidget(self.pads_table)
        tb = QFrame(); tb.setObjectName("StatCard"); tb.setFixedHeight(54)
        tbl = QHBoxLayout(tb); tbl.setContentsMargins(12, 0, 12, 0); tbl.setSpacing(10)
        self.cb_pad_test = QCheckBox("Press to Identify (Live Test)"); self.cb_pad_test.toggled.connect(lambda _v: self._sync_gamepad_mon())
        self.btn_assign_pads = QPushButton("Press to Assign P1->P4"); self.btn_assign_pads.clicked.connect(self._toggle_assign_pads)
        self.pad_test_lbl = QLabel("Test off. Enable and press a button to identify controllers."); self.pad_test_lbl.setObjectName("PillInfo"); self.pad_test_lbl.setFixedHeight(28)
        tbl.addWidget(self.cb_pad_test); tbl.addWidget(self.btn_assign_pads); tbl.addWidget(self.pad_test_lbl, 1); v.addWidget(tb)
        h2 = QHBoxLayout(); t2 = QLabel("Player Profiles"); t2.setObjectName("TitleLbl")
        h2.addWidget(t2); h2.addStretch(1)
        btn_sid = QPushButton("Set SteamID64"); btn_sid.clicked.connect(self._set_selected_profile_steamid); h2.addWidget(btn_sid)
        btn_prof = QPushButton("Open Profile Folder"); btn_prof.clicked.connect(self._open_selected_profile); h2.addWidget(btn_prof); v.addLayout(h2)
        self.prof_table = QTableWidget(0, 4)
        self.prof_table.setHorizontalHeaderLabels(["Profile", "SteamID64", "Game Saves", "Folder"])
        self.prof_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.prof_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.prof_table.setAlternatingRowColors(True); self.prof_table.verticalHeader().setVisible(False)
        self.prof_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.ResizeMode.Stretch)
        self.prof_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.ResizeMode.Stretch)
        v.addWidget(self.prof_table, 1); return page

    def _build_system_page(self):
        page = QWidget(); v = QVBoxLayout(page); v.setContentsMargins(18, 16, 18, 16); v.setSpacing(14)
        t = QLabel("System, Network & Maintenance"); t.setObjectName("TitleLbl"); v.addWidget(t)
        self.sys_grid = QGridLayout(); self.sys_grid.setSpacing(10); self.sys_cards = {}
        keys = [( "net", "split-net.service"), ("relay", "split-lan-relay.service"), ("snooping", "br-split multicast_snooping"), ("ram", "Available RAM"), ("gb", "Goldberg / nucleus"), ("lin", "Goldberg releaselinux"), ("umu", "umu-run"), ("gs", "gamescope (/usr/bin)"), ("fuse", "fuse-overlayfs"), ("bwrap", "bubblewrap (bwrap)"), ("pactl", "Audio Routing (pactl)"), ("uinput", "Virtual Pad (/dev/uinput)"), ("pasta", "Rootless Net (pasta)"), ("gs_evdev", "Multi-KBM (gs-evdev)"), ("userns_ok", "UserNS / AppArmor"), ("sunshine", "Sunshine / Apollo"), ("mounts", "Active Split Mounts"), ("mons", "Monitor Resolution")]
        for i, (k, lbl) in enumerate(keys):
            fr = QFrame(); fr.setObjectName("StatCard"); fr.setFixedHeight(70)
            fl = QVBoxLayout(fr); fl.setContentsMargins(12, 9, 12, 9); fl.setSpacing(3)
            nl = QLabel(lbl); nl.setObjectName("SubLbl")
            vl = QLabel("..."); vl.setStyleSheet("font-size:15px; font-weight:700; color:#f2f5fb; background:transparent;")
            fl.addWidget(nl); fl.addWidget(vl); self.sys_grid.addWidget(fr, i // 3, i % 3); self.sys_cards[k] = vl
        v.addLayout(self.sys_grid); v.addWidget(self._sec_lbl("MAINTENANCE"))
        ar1 = QHBoxLayout(); ar1.setSpacing(8)
        b_upd = QPushButton("Health Check && Update Context"); b_upd.clicked.connect(lambda: self._start_cli("split-update", [os.path.join(core.BIN_DIR, "split-update")], open_log=True))
        b_syn = QPushButton("Refresh Shortcuts (--sync)"); b_syn.clicked.connect(lambda: self._start_cli("split-update --sync", [os.path.join(core.BIN_DIR, "split-update"), "--sync"], open_log=True))
        b_stop_all = QPushButton("Stop && Clean All Sessions"); b_stop_all.setObjectName("DangerBtn"); b_stop_all.clicked.connect(self.stop_all)
        ar1.addWidget(b_upd); ar1.addWidget(b_syn); ar1.addWidget(b_stop_all); v.addLayout(ar1)
        ar2 = QHBoxLayout(); ar2.setSpacing(8)
        b_dir = QPushButton("Split-Screen Folder"); b_dir.clicked.connect(lambda: self._open_path(core.BASE))
        b_rt = QPushButton("Log Folder"); b_rt.clicked.connect(lambda: self._open_path(core.SPLIT_RUN_DIR))
        b_md = QPushButton("Context File"); b_md.clicked.connect(lambda: self._open_path(core.BAGLAM_MD))
        b_sudo = QPushButton("Copy Sudo Check Command"); b_sudo.clicked.connect(self._copy_sudo_cmd)
        ar2.addWidget(b_dir); ar2.addWidget(b_rt); ar2.addWidget(b_md); ar2.addWidget(b_sudo); ar2.addStretch(1); v.addLayout(ar2)
        ar3 = QHBoxLayout(); ar3.setSpacing(8)
        for _lbl, _cmd in (("Check Only", ["split-update", "--no-context"]), ("Full Context", ["split-update", "--full"]), ("Check Deps", ["split-deps", "--check"]), ("Check Remote", ["split-remote", "--check"])):
            _bt = QPushButton(_lbl); _bt.clicked.connect(lambda _c=False, lb=_lbl, cm=_cmd: self._start_cli(lb, [os.path.join(core.BIN_DIR, cm[0])] + cm[1:], open_log=True)); ar3.addWidget(_bt)
        _bs1 = QPushButton("Sync Selected"); _bs1.clicked.connect(lambda: self._start_cli("Sync " + self.selected_slug, [os.path.join(core.BIN_DIR, "split-update"), self.selected_slug], open_log=True) if self.selected_slug else None); ar3.addWidget(_bs1); v.addLayout(ar3)
        ar4 = QHBoxLayout(); ar4.setSpacing(8)
        for _lbl, _cmd in (("Restore Panels", ["split-tile", "--restore-panels"]), ("Unload Script", ["split-tile", "--unload"]), ("Cleanup Audio", ["split-audio", "--cleanup"])):
            _bt = QPushButton(_lbl); _bt.clicked.connect(lambda _c=False, lb=_lbl, cm=_cmd: self._start_cli(lb, [os.path.join(core.BIN_DIR, cm[0])] + cm[1:], open_log=True)); ar4.addWidget(_bt)
        _btui = QPushButton("Copy TUI Cmd"); _btui.clicked.connect(lambda: (QApplication.clipboard().setText("split-tui") if QApplication.clipboard() is not None else None, self._set_status("Copied: split-tui"))); ar4.addWidget(_btui)
        _bnet = QPushButton("Copy --net Cmd"); _bnet.clicked.connect(lambda: (QApplication.clipboard().setText("split-upgrade --net") if QApplication.clipboard() is not None else None, self._set_status("Copied: split-upgrade --net"))); ar4.addWidget(_bnet); v.addLayout(ar4)
        note = QLabel("Note: For safety, the GUI never runs sudo silently. Run split-net restart or split-update --sudo in a terminal.")
        note.setObjectName("SubLbl"); note.setWordWrap(True); v.addWidget(note)
        v.addWidget(self._sec_lbl("SPLIT-LAN-RELAY COUNTERS"))
        rr = QHBoxLayout(); rr.setSpacing(8)
        self.relay_stats_lbl = QLabel("..."); self.relay_stats_lbl.setObjectName("PillInfo"); self.relay_stats_lbl.setWordWrap(True)
        b_rs = QPushButton("Refresh Stats"); b_rs.clicked.connect(self._refresh_relay_stats)
        b_rc = QPushButton("Copy SIGUSR1 Command"); b_rc.clicked.connect(self._copy_relay_cmd)
        rr.addWidget(self.relay_stats_lbl, 1); rr.addWidget(b_rs); rr.addWidget(b_rc); v.addLayout(rr)
        v.addStretch(1); return page

    def _sec_lbl(self, txt):
        l = QLabel(txt); l.setObjectName("SectionLbl"); l.setContentsMargins(0, 2, 0, 0); return l

    def _build_tray(self):
        if self.smoke_mode or not QSystemTrayIcon.isSystemTrayAvailable(): return
        self.tray = QSystemTrayIcon(widgets.make_app_icon(), self); self.tray.setToolTip("SplitGames")
        m = QMenu(self)
        a_show = QAction("Show Window", self); a_show.triggered.connect(self._restore_from_tray)
        a_swap = QAction("Swap Screens (swap)", self); a_swap.triggered.connect(self.swap_live_screens)
        a_stop = QAction("Stop All (split-stop)", self); a_stop.triggered.connect(self.stop_all)
        a_quit = QAction("Quit", self); a_quit.triggered.connect(self._force_quit)
        m.addAction(a_show); m.addSeparator(); m.addAction(a_swap); m.addAction(a_stop); m.addSeparator(); m.addAction(a_quit)
        self.tray.setContextMenu(m); self.tray.activated.connect(self._on_tray_activated); self.tray.show()

    def _on_tray_activated(self, reason):
        if reason in (QSystemTrayIcon.ActivationReason.Trigger, QSystemTrayIcon.ActivationReason.DoubleClick):
            if self.isVisible(): self.hide(); self.gp_mon.stop()
            else: self._restore_from_tray()

    def _restore_from_tray(self): self.showNormal(); self.raise_(); self.activateWindow(); self._sync_gamepad_mon()
    def _force_quit(self): self._quitting = True; self.close()

    def switch_page(self, idx):
        cur_idx = self.stack.currentIndex()
        if cur_idx == 1 and idx != 1 and self.ui_cfg.get("warn_unsaved_nav", True) and self.editor_page.has_unsaved_changes():
            ans = QMessageBox.question(
                self,
                "Unsaved Changes",
                "Discard unsaved changes for " + self.editor_page._slug + "?",
                QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
                QMessageBox.StandardButton.No,
            )
            if ans != QMessageBox.StandardButton.Yes:
                return
            self.editor_page.load_game(self.editor_page._slug)
        if cur_idx == 5 and idx != 5 and self.ui_cfg.get("warn_unsaved_nav", True) and self.settings_page.has_unsaved_changes():
            ans = QMessageBox.question(
                self,
                "Unsaved Changes",
                "Discard unsaved Global Settings changes?",
                QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
                QMessageBox.StandardButton.No,
            )
            if ans != QMessageBox.StandardButton.Yes:
                return
            self.settings_page.load_cfg(self.ui_cfg)
        self.stack.setCurrentIndex(idx)
        for i, b in enumerate(self.nav_btns):
            b.setProperty("active", "true" if i == idx else "false")
            b.style().unpolish(b); b.style().polish(b)
        if idx == 1 and self.selected_slug and self.editor_page._slug != self.selected_slug:
            self.editor_page.load_game(self.selected_slug)
        if idx == 4:
            self._refresh_relay_stats()
        if idx == 5:
            self.settings_page.sync_runtime_fields(self.ui_cfg)
            self.settings_page.refresh_runners()
        self._sync_gamepad_mon()

    def _edit_selected(self):
        if self.selected_slug: self.switch_page(1)

    def _on_game_saved(self, slug):
        self.selected_slug = slug
        self._pad_order = []
        self.refresh_all(keep_pad_order=False)
        self._set_status(slug + " settings saved (backup created).")

    def _on_page_action(self, label, cmd, open_log):
        self._start_cli(label, cmd, open_log=open_log, on_done=lambda rc: self.refresh_all() if rc == 0 else None)

    def _rebuild_cards(self):
        for w in self._cards.values(): w.deleteLater()
        self._cards.clear()
        for g in self.games:
            sg = g["_slug"]
            art, kind = core.find_artwork(sg, g.get("lutris_slug", ""), g.get("steam_appid"))
            c = widgets.GameCardWidget(g, art, kind or "cover", self.games_host)
            c.clicked.connect(self.select_game); self._cards[sg] = c
        self._grid_cols = 0; self._place_cards()
        self.sub_lbl.setText("Lutris / umu-run · " + str(len(self.games)) + " games")

    def _place_cards(self):
        q = self.search_edit.text().strip().lower() if hasattr(self, "search_edit") else ""
        vw = self.cards_scroll.viewport().width() if hasattr(self, "cards_scroll") else 640
        cols = max(1, min(5, max(2, vw) // 210)); self._grid_cols = cols
        while self.games_grid.count():
            it = self.games_grid.takeAt(0)
            w_c = it.widget() if it is not None else None
            if w_c is not None: w_c.setParent(self.games_host)
        pos = 0
        for g in self.games:
            sg = g["_slug"]; c = self._cards.get(sg)
            if c is None: continue
            nm = str(g.get("name", sg)).lower()
            vis = (not q) or (q in nm) or (q in sg.lower())
            c.setVisible(vis)
            if vis: self.games_grid.addWidget(c, pos // cols, pos % cols); pos += 1

    def resizeEvent(self, event):
        super().resizeEvent(event)
        if hasattr(self, "cards_scroll"):
            cols = max(1, min(5, max(2, self.cards_scroll.viewport().width()) // 210))
            if cols != self._grid_cols: self._place_cards()

    def select_game(self, slug):
        if slug not in self.games_map: return
        self.selected_slug = slug
        for sg, c in self._cards.items(): c.set_selected(sg == slug)
        g = self.games_map[slug]; self._loading_game = True
        try:
            self.sel_title.setText(str(g.get("name", slug)))
            mode = ("Native (" + str(g.get("arch", "x64")) + ")") if g.get("native", False) else str(g.get("proton", "Proton"))
            self.sel_meta.setText(mode + " · AppID: " + str(g.get("steam_appid") or "-") + chr(10) + str(g.get("exe", "")))
            p = core.safe_int(g.get("players"), 2, 1, 4); self.p_btns[p].setChecked(True)
            vert = bool(g.get("vertical_2p", True)); self.btn_vert.setChecked(vert); self.btn_horiz.setChecked(not vert)
            self.cb_force_split.setChecked(bool(g.get("single_monitor_split", False)))
            self.cb_force_split.setEnabled(len(self.monitors) >= 2)
            self.cb_gamescope.setChecked(bool(self.ui_cfg.get("default_use_gamescope", True))); self.cb_netns.setChecked(bool(g.get("netns", False)))
            cfg_pads = g.get("pads")
            if isinstance(cfg_pads, list) and cfg_pads:
                try:
                    self._pad_order = [int(x) for x in cfg_pads]
                except (TypeError, ValueError):
                    self._pad_order = list(range(max(4, len(self.pads))))
            else:
                self._pad_order = list(range(max(4, len(self.pads))))
        finally: self._loading_game = False
        self.preview.clear_pick(); self._update_layout_btns(); self._update_preview(); self._update_selected_state(); self._refresh_log_sources()

    def _cur_players(self): bid = self.players_grp.checkedId(); return bid if 1 <= bid <= 4 else 2
    def _on_players_changed(self, _n):
        if not self._loading_game: self._update_layout_btns(); self._update_preview()
    def _on_layout_changed(self):
        if not self._loading_game: self._update_preview()
    def _update_layout_btns(self): en = (self._cur_players() == 2); self.btn_vert.setEnabled(en); self.btn_horiz.setEnabled(en)

    def _on_preview_swap(self, a, b):
        n = max(self._cur_players(), a + 1, b + 1)
        while len(self._pad_order) < n: self._pad_order.append(-1)
        self._pad_order[a], self._pad_order[b] = self._pad_order[b], self._pad_order[a]
        self._update_preview(); self._set_status("Launch controller order swapped: P" + str(a + 1) + " <-> P" + str(b + 1))

    def _reset_launch_pads(self):
        self._pad_order = list(range(max(4, len(self.pads)))); self.preview.clear_pick(); self._update_preview()

    def _pad_short_name(self, idx):
        if 0 <= idx < len(self.pads):
            nm = str(self.pads[idx].get("name", "kol"))
            return nm.replace("wireless controller", "").replace("controller", "").strip() or ("Kol " + str(idx))
        return "no pad"

    def _update_preview(self):
        g = self.games_map.get(self.selected_slug, {})
        slots = core.compute_layout(self.monitors, self._cur_players(), self.btn_vert.isChecked(), self.cb_force_split.isChecked(), g)
        profs = g.get("profiles", ["Player1", "Player2", "Player3", "Player4"])
        lines = []
        for i, s in enumerate(slots):
            pn = profs[i] if i < len(profs) else ("Player" + str(i + 1))
            pi = self._pad_order[i] if i < len(self._pad_order) else i; ps = self._pad_short_name(pi)
            s["profile"] = pn; s["pad_short"] = ps
            lines.append("P" + str(i + 1) + " (" + pn + "): " + (self.pads[pi]["event"] + " · " + ps if 0 <= pi < len(self.pads) else "unassigned"))
        ml = " + ".join(str(m[2]) + "x" + str(m[3]) for m in self.monitors)
        self.preview.set_layout_data(slots, ml); self.pad_map_lbl.setText(chr(10).join(lines))

    def _update_selected_state(self):
        info = self.sessions.get(self.selected_slug)
        running = bool(info and (info["pids"] > 0 or info["mounts"] > 0))
        if running: self._set_pill(self.sel_state, "RUNNING · " + str(info["pids"]) + " proc(s), " + str(info["mounts"]) + " mount(s)", "PillOk")
        else: self._set_pill(self.sel_state, "READY", "PillInfo")
        self.btn_stop.setEnabled(running); self.btn_swap_live.setEnabled(bool(self.sessions))

    def refresh_all(self, keep_pad_order=True):
        if hasattr(self, "gp_mon"):
            self.gp_mon.reset_retry()
        self.monitors = core.get_monitors(); self.games = core.list_games()
        self.games_map = {g["_slug"]: g for g in self.games}
        self.pads = core.get_pads(); self._rebuild_cards()
        if self.selected_slug in self.games_map:
            old_po = list(self._pad_order); self.select_game(self.selected_slug)
            if keep_pad_order and old_po: self._pad_order = old_po; self._update_preview()
            self.btn_launch.setEnabled(True)
        elif self.games: self.select_game(self.games[0]["_slug"]); self.btn_launch.setEnabled(True)
        else:
            self.selected_slug = ""; self.sel_title.setText("No games"); self.sel_meta.setText("-")
            self.pad_map_lbl.setText("-"); self.btn_launch.setEnabled(False); self.btn_stop.setEnabled(False)
            self.preview.set_layout_data([], "")
        self._refresh_status(); self._refresh_pads_table(); self._refresh_profiles_table()
        if hasattr(self, "settings_page"):
            self.settings_page.refresh_runners()
        self.editor_page.refresh_games(self.games, self.selected_slug, self.sessions)
        self.manager_page.refresh_all(self.games)
        self._set_status("Status refreshed.")

    def _set_pill(self, lbl, txt, obj_name):
        lbl.setText(txt); lbl.setObjectName(obj_name); lbl.style().unpolish(lbl); lbl.style().polish(lbl)

    def _collect_status_snap(self, prev_fp):
        fp = core.get_input_fingerprint()
        pads = core.get_pads() if fp != prev_fp else None
        return {
            "fp": fp,
            "pads": pads,
            "sessions": core.get_active_sessions(),
            "svcs": core.get_service_states(),
            "mem": core.get_mem_info(),
            "comp": core.get_component_status(),
        }

    def _apply_status_snap(self, snap):
        if self._quitting or not isinstance(snap, dict) or "_error" in snap:
            return
        if snap.get("pads") is not None:
            self._input_fp = snap["fp"]
            self.pads = snap["pads"]
            self._refresh_pads_table()
            self._update_preview()
        self.sessions = snap["sessions"]
        svcs = snap["svcs"]
        s_net = svcs.get("split-net.service", "?")
        s_rel = svcs.get("split-lan-relay.service", "?")
        self._set_pill(self.pill_net, "split-net: " + s_net, "PillOk" if s_net == "active" else "PillBad")
        self._set_pill(self.pill_relay, "relay: " + s_rel, "PillOk" if s_rel == "active" else "PillBad")
        self._set_pill(self.pill_pads, "Pads: " + str(len(self.pads)), "PillOk" if self.pads else "PillWarn")
        avail, tot = snap["mem"]
        ram_obj = "PillOk" if avail >= 6.0 else ("PillWarn" if avail >= 3.5 else "PillBad")
        self._set_pill(self.pill_ram, f"RAM: {avail:.1f}/{tot:.0f} GB", ram_obj)
        for sg, c in self._cards.items():
            info = self.sessions.get(sg); rn = bool(info and (info["pids"] > 0 or info["mounts"] > 0))
            c.set_running(rn, (str(info["pids"]) + " proc") if rn else "")
        self._update_selected_state(); self.editor_page.set_sessions(self.sessions)
        comp = snap["comp"]; tot_m = sum(x["mounts"] for x in self.sessions.values())
        self._set_stat(self.sys_cards["net"], s_net, s_net == "active")
        self._set_stat(self.sys_cards["relay"], s_rel, s_rel == "active")
        self._set_stat(self.sys_cards["snooping"], str(comp["br_snooping"]), str(comp["br_snooping"]) == "0", warn=True)
        self._set_stat(self.sys_cards["ram"], f"{avail:.1f} / {tot:.1f} GiB", avail >= 6.0, warn=(avail >= 3.5))
        for ck, mk in (("gb", "Goldberg/nucleus"), ("lin", "releaselinux"), ("umu", "umu-run"), ("gs", "gamescope"), ("fuse", "fuse-overlayfs"), ("bwrap", "bwrap"), ("pactl", "pactl"), ("uinput", "uinput"), ("pasta", "pasta"), ("gs_evdev", "gs_evdev"), ("userns_ok", "userns_ok"), ("sunshine", "sunshine")):
            is_opt = ck in ("pasta", "gs_evdev", "sunshine")
            self._set_stat(self.sys_cards[ck], "OK" if comp.get(mk) else ("Optional" if is_opt else "Missing"), bool(comp.get(mk)), warn=is_opt)
        self.sys_cards["mounts"].setText(str(tot_m))
        self.sys_cards["mons"].setText(" + ".join(str(m[2]) + "x" + str(m[3]) for m in self.monitors))
        if hasattr(self, "gp_mon"): self._sync_gamepad_mon()

    def _refresh_status(self):
        if self._quitting:
            return
        if self.smoke_mode:
            self._apply_status_snap(self._collect_status_snap(self._input_fp))
            return
        if self._status_busy:
            return
        self._status_busy = True
        prev_fp = self._input_fp
        w = _FuncWorker(lambda: self._collect_status_snap(prev_fp))
        self._active_workers.add(w)
        def _done(snap):
            self._active_workers.discard(w)
            self._status_busy = False
            self._apply_status_snap(snap)
        w.signals.done.connect(_done)
        self._pool.start(w)

    def _refresh_pads_table(self):
        self.pads_table.setRowCount(len(self.pads))
        for r, pd in enumerate(self.pads):
            vals = [str(r + 1), str(pd.get("name", "")), str(pd.get("event", "")), ", ".join(pd.get("js", [])), str(pd.get("phys", "")), str(pd.get("uniq", ""))]
            for c, val in enumerate(vals): self.pads_table.setItem(r, c, QTableWidgetItem(val))

    def _refresh_profiles_table(self):
        profs = core.get_profiles_info(); self.prof_table.setRowCount(len(profs))
        for r, pr in enumerate(profs):
            sv = ", ".join(pr["saves"]) if pr["saves"] else "-"
            for c, val in enumerate((pr["name"], pr["steamid"], sv, pr["path"])): self.prof_table.setItem(r, c, QTableWidgetItem(val))

    def _move_pad(self, delta):
        if len(self.pads) < 2: return
        row = self.pads_table.currentRow(); dst = row + delta
        if row < 0 or not (0 <= dst < len(self.pads)): return
        order = list(range(len(self.pads))); order[row], order[dst] = order[dst], order[row]
        self._start_cli("Controller order", [os.path.join(core.BIN_DIR, "split-wrap"), "--set-order", ",".join(str(x) for x in order)], on_done=lambda rc: self._after_pad_change(rc, dst))

    def _swap_pad_order(self):
        if len(self.pads) < 2: QMessageBox.information(self, "Controllers", "At least 2 connected controllers are required to reorder."); return
        self._start_cli("Swap controllers", [os.path.join(core.BIN_DIR, "split-wrap"), "--swap-order"], on_done=lambda rc: self._after_pad_change(rc, 0))

    def _reset_pad_order(self):
        self._start_cli("Reset controller order", [os.path.join(core.BIN_DIR, "split-wrap"), "--reset-order"], on_done=lambda rc: self._after_pad_change(rc, 0))

    def _after_pad_change(self, _rc, sel_row):
        self.pads = core.get_pads(); self._refresh_pads_table()
        if 0 <= sel_row < len(self.pads): self.pads_table.selectRow(sel_row)
        self._pad_order = list(range(max(4, len(self.pads)))); self._update_preview(); self._sync_gamepad_mon()

    def launch_selected(self):
        sg = self.selected_slug
        if not sg or sg not in self.games_map: return
        g = self.games_map[sg]; pl = self._cur_players()
        netns_cur = self.cb_netns.isChecked()
        netns_ovr = netns_cur if netns_cur != bool(g.get("netns", False)) else None
        def_pads = list(range(pl)); cur_pads = [self._pad_order[i] if i < len(self._pad_order) else i for i in range(pl)]
        cfg_p = g.get("pads")
        pads_ovr = cur_pads if (cur_pads != def_pads or (isinstance(cfg_p, list) and cfg_p)) else None
        _tri = lambda cb: True if cb.currentText() == "On" else (False if cb.currentText() == "Off" else None)
        _no_sp = (not self.cb_force_split.isChecked()) and bool(g.get("single_monitor_split", False)) and len(self.monitors) >= 2
        cmd = core.build_launch_cmd(sg, pl, self.btn_vert.isChecked(), self.cb_force_split.isChecked(), self.cb_gamescope.isChecked(), netns_ovr, pads_ovr, iso_dbus_ovr=_tri(self.cb_iso_dbus_ovr), exp_wl_ovr=_tri(self.cb_exp_wl_ovr), iso_dev_ovr=_tri(self.cb_iso_dev_ovr), no_split=_no_sp, wm_ovr=self.cb_wm_ovr.currentText(), mon_ovr=self.cb_mon_ovr.currentData())
        self._launch_guard_until = time.monotonic() + 5.0
        self.btn_launch.setEnabled(False); self._append_gui_log("> " + " ".join(cmd))
        def done(rc):
            self.btn_launch.setEnabled(True); self._refresh_status(); self._refresh_log_sources()
            if rc == 0:
                if self.cb_hide_launch.isChecked() and self.tray is not None:
                    self.hide(); self.tray.showMessage("SplitGames", str(g.get("name", sg)) + " launched.", QSystemTrayIcon.MessageIcon.Information, 2500)
            else: self._launch_guard_until = 0.0; self._set_log_open(True); self.log_combo.setCurrentIndex(0)
        self._start_cli("Launch: " + sg, cmd, on_done=done)

    def swap_live_screens(self): self._start_cli("Swap screens", [os.path.join(core.BIN_DIR, "split-tile"), "swap"])
    def stop_selected(self):
        if self.selected_slug: self._start_cli("Stop: " + self.selected_slug, [os.path.join(core.BIN_DIR, "split-stop"), self.selected_slug], on_done=lambda _rc: self._refresh_status(), extra_env={"SPLIT_DEBUG": "1"} if self.cb_split_debug.isChecked() else None)
    def stop_all(self): self._start_cli("Stop all", [os.path.join(core.BIN_DIR, "split-stop")], open_log=True, on_done=lambda _rc: self._refresh_status(), extra_env={"SPLIT_DEBUG": "1"} if self.cb_split_debug.isChecked() else None)

    def _start_cli(self, label, cmd, open_log=False, on_done=None, extra_env=None):
        if open_log: self._set_log_open(True); self.log_combo.setCurrentIndex(0)
        self._set_status(label + " running...")
        proc = QProcess(self); proc.setProcessChannelMode(QProcess.ProcessChannelMode.MergedChannels)
        qenv = QProcessEnvironment()
        for k, val in core.clean_env().items(): qenv.insert(str(k), str(val))
        if extra_env:
            for k, val in extra_env.items(): qenv.insert(str(k), str(val))
        proc.setProcessEnvironment(qenv); self._procs.append(proc)
        import codecs
        dec = codecs.getincrementaldecoder("utf-8")(errors="replace")
        buf = [""]
        def on_out(final_flush=False):
            chunk = proc.readAllStandardOutput().data()
            if chunk: buf[0] += dec.decode(chunk, final=False)
            if final_flush: buf[0] += dec.decode(b"", final=True)
            lines = buf[0].split(chr(10))
            buf[0] = lines.pop() if not final_flush else ""
            for ln in lines:
                ln = ln.rstrip(chr(13))
                if ln: self._append_gui_log("[" + label + "] " + ln)
        done_flag = [False]
        def on_fin(code, _st):
            if done_flag[0]: return
            done_flag[0] = True
            on_out(True)
            self._append_gui_log("[" + label + "] finished (code=" + str(code) + ")")
            self._set_status(label + (" done." if code == 0 else " failed (code=" + str(code) + ")."))
            if proc in self._procs: self._procs.remove(proc)
            proc.deleteLater()
            if on_done is not None: on_done(code)
        def on_err(err):
            if err == QProcess.ProcessError.FailedToStart and not done_flag[0]:
                done_flag[0] = True
                self._append_gui_log("[" + label + "] failed to start: " + str(cmd[0]))
                self._set_status(label + " failed to start.")
                if proc in self._procs: self._procs.remove(proc)
                proc.deleteLater()
                if on_done is not None: on_done(-1)
        proc.readyReadStandardOutput.connect(on_out); proc.finished.connect(on_fin); proc.errorOccurred.connect(on_err); proc.start(cmd[0], cmd[1:])

    def _open_path(self, path):
        if not path or not os.path.exists(path): QMessageBox.information(self, "Folder Not Found", str(path)); return
        QDesktopServices.openUrl(QUrl.fromLocalFile(path))
    def _open_game_saves(self):
        g = self.games_map.get(self.selected_slug)
        if not g: return
        profs = g.get("profiles") if isinstance(g.get("profiles"), list) and g.get("profiles") else ["Player1"]
        p = os.path.join(core.PROFILES_DIR, profs[0], "gamesaves", self.selected_slug)
        self._open_path(p if os.path.isdir(p) else os.path.join(core.PROFILES_DIR, profs[0]))
    def _open_game_overlay(self):
        if self.selected_slug: p = os.path.join(core.GAMES_DIR, self.selected_slug); self._open_path(p if os.path.isdir(p) else core.GAMES_DIR)
    def _open_game_logs(self):
        self._refresh_log_sources(); self._set_log_open(True)
        if self.log_combo.count() > 1: self.log_combo.setCurrentIndex(1)
    def _open_selected_profile(self):
        row = self.prof_table.currentRow(); profs = core.get_profiles_info()
        if 0 <= row < len(profs): self._open_path(profs[row]["path"])
        elif profs: self._open_path(profs[0]["path"])
    def _on_sidebar_toggle(self):
        if self._syncing_toggles:
            return
        self.ui_cfg["hide_on_launch"] = self.cb_hide_launch.isChecked()
        self.ui_cfg["minimize_on_close"] = self.cb_tray_close.isChecked()
        self.ui_cfg["pad_nav"] = self.cb_pad_nav.isChecked()
        if hasattr(self, "settings_page"):
            self._syncing_toggles = True
            self.settings_page.sync_live_toggles(
                self.cb_hide_launch.isChecked(),
                self.cb_tray_close.isChecked(),
                self.cb_pad_nav.isChecked(),
                log_open=bool(self.ui_cfg.get("log_open", False)),
            )
            self._syncing_toggles = False
        self._sync_gamepad_mon()

    def _on_settings_saved(self, new_cfg):
        old_w = core.safe_int(self.ui_cfg.get("width"), 1280, 1020, 7680)
        old_h = core.safe_int(self.ui_cfg.get("height"), 820, 660, 4320)
        self.ui_cfg = dict(new_cfg)
        self._syncing_toggles = True
        self.cb_hide_launch.setChecked(bool(self.ui_cfg.get("hide_on_launch", False)))
        self.cb_tray_close.setChecked(bool(self.ui_cfg.get("minimize_on_close", True)))
        self.cb_pad_nav.setChecked(bool(self.ui_cfg.get("pad_nav", False)))
        self._syncing_toggles = False
        self.manager_page.set_prune_keep(core.safe_int(self.ui_cfg.get("prune_backups_keep"), 2, 0, 50))
        new_w = core.safe_int(self.ui_cfg.get("width"), old_w, 1020, 7680)
        new_h = core.safe_int(self.ui_cfg.get("height"), old_h, 660, 4320)
        if (new_w, new_h) != (old_w, old_h) and not self.isMaximized():
            self.resize(new_w, new_h)
        _app = QApplication.instance()
        if isinstance(_app, QApplication): _app.setStyleSheet(theme.get_qss(str(self.ui_cfg.get("ui_theme", "midnight"))))
        self._set_log_open(bool(self.ui_cfg.get("log_open", False)))
        self._sync_gamepad_mon()
        self._set_status("Global settings saved (~/.config/split-gui/ui.json).")

    def _copy_sudo_cmd(self): txt = "split-update --sudo"; QApplication.clipboard().setText(txt); self._set_status("Copied: " + txt)
    def _set_status(self, txt): self.status_lbl.setText(txt)

    def _append_gui_log(self, line):
        ts = time.strftime("%H:%M:%S"); self._gui_log.append(ts + "  " + line)
        if len(self._gui_log) > 1500: self._gui_log = self._gui_log[-1000:]
        if self.log_drawer.isVisible() and self.log_combo.currentData() == "__gui__": self.log_view.appendPlainText(ts + "  " + line)

    def _set_log_open(self, flag):
        self.log_drawer.setVisible(bool(flag))
        self.btn_log_toggle.setText("Log Drawer ▼" if flag else "Log Drawer ▲")
        if flag: self._on_log_source_changed()

    def _refresh_log_sources(self):
        cur = self.log_combo.currentData(); self.log_combo.blockSignals(True); self.log_combo.clear()
        self.log_combo.addItem("GUI Process Output", "__gui__")
        for lbl, fp in core.get_log_files(self.selected_slug): self.log_combo.addItem(lbl, fp)
        idx = self.log_combo.findData(cur); self.log_combo.setCurrentIndex(idx if idx >= 0 else 0); self.log_combo.blockSignals(False)

    def _on_log_source_changed(self):
        self._log_sig = None; src = self.log_combo.currentData()
        if src == "__gui__":
            self.log_view.setPlainText(chr(10).join(self._gui_log)); sb = self.log_view.verticalScrollBar(); sb.setValue(sb.maximum())
        elif src: self._tail_selected_log()

    def _tail_selected_log(self):
        if not self.log_drawer.isVisible(): return
        src = self.log_combo.currentData()
        if not src or src == "__gui__" or not os.path.isfile(src): return
        try: st = os.stat(src); sig = (src, st.st_mtime_ns, st.st_size)
        except OSError: return
        if sig == self._log_sig: return
        self._log_sig = sig; self.log_view.setPlainText(core.read_log_tail(src))
        sb = self.log_view.verticalScrollBar(); sb.setValue(sb.maximum())

    def _copy_log(self): QApplication.clipboard().setText(self.log_view.toPlainText()); self._set_status("Log copied to clipboard.")
    def _clear_log(self):
        if self.log_combo.currentData() == "__gui__": self._gui_log.clear()
        self.log_view.clear()

    def _save_state(self):
        self.ui_cfg["width"] = self.width(); self.ui_cfg["height"] = self.height()
        self.ui_cfg["hide_on_launch"] = self.cb_hide_launch.isChecked()
        self.ui_cfg["minimize_on_close"] = self.cb_tray_close.isChecked()
        if self.isVisible(): self.ui_cfg["log_open"] = self.log_drawer.isVisible(); self.ui_cfg["pad_nav"] = self.cb_pad_nav.isChecked()
        try:
            core.save_ui_cfg(self.ui_cfg)
        except OSError as exc:
            print(f"[split-gui] WARN: Failed to save UI state: {exc}", file=sys.stderr)

    def closeEvent(self, event):
        self._save_state()
        if not self._quitting and not self.smoke_mode and self.tray is not None and self.cb_tray_close.isChecked():
            event.ignore(); self.hide(); self.gp_mon.stop()
            if not self._tray_notified:
                self._tray_notified = True
                self.tray.showMessage("SplitGames", "Minimized to system tray. Right-click the tray icon and choose Quit to exit.", QSystemTrayIcon.MessageIcon.Information, 3000)
            return
        if self._procs and not self.smoke_mode:
            ans = QMessageBox.question(self, "Tasks Running", str(len(self._procs)) + " background task(s) are still running. Quit anyway?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No)
            if ans != QMessageBox.StandardButton.Yes: event.ignore(); return
        self._quitting = True
        self._status_timer.stop(); self._log_timer.stop(); self.gp_mon.stop()
        self._pool.waitForDone(2000)
        event.accept()
        if not self.smoke_mode: QApplication.quit()


    def _sync_gamepad_mon(self):
        if self.smoke_mode or not hasattr(self, "gp_mon"): return
        test_on = (self.cb_pad_test.isChecked() or self._assign_mode) and self.isVisible() and self.stack.currentIndex() == 3
        nav_on = self.cb_pad_nav.isChecked() and self.isVisible() and self.isActiveWindow()
        paused = bool(self.sessions) or (time.monotonic() < self._launch_guard_until) or (self.stack.currentIndex() != 0)
        self.pad_nav_hint.setVisible(self.cb_pad_nav.isChecked())
        if self.cb_pad_nav.isChecked() and (self.sessions or not self.isActiveWindow()):
            self.pad_nav_hint.setText("Gamepad navigation paused while a game is running or unfocused.")
        elif self.cb_pad_nav.isChecked():
            self.pad_nav_hint.setText("Gamepad Nav Active: ◄► Game · ▲▼ 1-4P · X Layout · Y Swap Pads · A Launch")
        paths = [pd.get("event", "") for pd in self.pads if pd.get("event")]
        self.gp_mon.configure(test_on, nav_on, paths, paused)
        if not test_on and not self.cb_pad_test.isChecked():
            self.pad_test_lbl.setText("Test off. Enable and press a button to identify controllers.")
            self._set_pill(self.pad_test_lbl, self.pad_test_lbl.text(), "PillInfo")

    def _on_gp_status(self, msg):
        if self.cb_pad_test.isChecked(): self._set_pill(self.pad_test_lbl, msg, "PillInfo")
        self._set_status("[Pad] " + msg)

    def _toggle_assign_pads(self):
        if len(self.pads) < 2:
            QMessageBox.information(self, "Controllers", "Connect at least 2 controllers to assign order.")
            return
        self._assign_mode = not self._assign_mode
        self._assign_picked = []
        if self._assign_mode:
            self.btn_assign_pads.setText("Cancel Assign")
            self._set_pill(self.pad_test_lbl, "Press a button on Player 1 controller...", "PillWarn")
        else:
            self.btn_assign_pads.setText("Press to Assign P1->P4")
            self._set_pill(self.pad_test_lbl, "Assignment cancelled.", "PillInfo")
        self._sync_gamepad_mon()

    def _set_selected_profile_steamid(self):
        profs = core.get_profiles_info()
        row = self.prof_table.currentRow()
        if not (0 <= row < len(profs)):
            QMessageBox.information(self, "Profiles", "Select a profile row first.")
            return
        pr = profs[row]
        val, ok = QInputDialog.getText(
            self, "Set SteamID64",
            f"SteamID64 for {pr['name']} (17 digits, starts with 7656119):",
            text=pr["steamid"] if pr["steamid"] != "-" else "",
        )
        if not ok or not val.strip():
            return
        try:
            core.set_profile_steamid(pr["name"], val.strip())
            self._refresh_profiles_table()
            self._set_status(f"SteamID64 updated for {pr['name']}.")
        except Exception as exc:
            QMessageBox.warning(self, "Invalid SteamID64", str(exc))

    def _on_pad_event(self, ev_path, _kind, label):
        found = -1
        for i, pd in enumerate(self.pads):
            if pd.get("event") == ev_path: found = i; break
        if self._assign_mode and found >= 0:
            if found not in self._assign_picked:
                self._assign_picked.append(found)
                if len(self._assign_picked) >= len(self.pads):
                    self._assign_mode = False
                    self.btn_assign_pads.setText("Press to Assign P1->P4")
                    order_str = ",".join(str(x) for x in self._assign_picked)
                    self._assign_picked = []
                    self._start_cli("Controller order", [os.path.join(core.BIN_DIR, "split-wrap"), "--set-order", order_str], on_done=lambda rc: self._after_pad_change(rc, 0))
                    return
                self._set_pill(self.pad_test_lbl, f"P{len(self._assign_picked)} assigned. Press a button on Player {len(self._assign_picked) + 1}...", "PillWarn")
            return
        if found >= 0:
            self.pads_table.selectRow(found)
            nm = str(self.pads[found].get("name", ""))
            self._set_pill(self.pad_test_lbl, "P" + str(found + 1) + " · " + ev_path + " · " + label + " (" + nm + ")", "PillOk")
        else:
            self._set_pill(self.pad_test_lbl, ev_path + " · " + label, "PillOk")

    def _on_pad_nav(self, act):
        if self.sessions or time.monotonic() < self._launch_guard_until or self.stack.currentIndex() != 0 or not self.games or not self.isActiveWindow() or self.search_edit.hasFocus(): return
        q_nav = self.search_edit.text().strip().lower() if hasattr(self, "search_edit") else ""
        slugs = [g["_slug"] for g in self.games if (not q_nav) or (q_nav in str(g.get("name", g["_slug"])).lower()) or (q_nav in g["_slug"].lower())]
        if not slugs: return
        cur_i = slugs.index(self.selected_slug) if self.selected_slug in slugs else 0
        if act == "right": self.select_game(slugs[(cur_i + 1) % len(slugs)])
        elif act == "left": self.select_game(slugs[(cur_i - 1) % len(slugs)])
        elif act == "up":
            n = min(4, self._cur_players() + 1); self.p_btns[n].setChecked(True); self._on_players_changed(n)
        elif act == "down":
            n = max(1, self._cur_players() - 1); self.p_btns[n].setChecked(True); self._on_players_changed(n)
        elif act == "layout" and self._cur_players() == 2:
            if self.btn_vert.isChecked(): self.btn_horiz.setChecked(True)
            else: self.btn_vert.setChecked(True)
            self._on_layout_changed()
        elif act == "swap" and self._cur_players() >= 2:
            self._on_preview_swap(0, 1)
        elif act == "back":
            self.search_edit.clear()
        elif act == "confirm" and self.btn_launch.isEnabled():
            self.launch_selected()

    def _refresh_relay_stats(self):
        if not hasattr(self, "relay_stats_lbl") or self._quitting:
            return
        if self.smoke_mode:
            self.relay_stats_lbl.setText(core.get_relay_stats())
            return
        if self._relay_busy:
            return
        self._relay_busy = True
        w = _FuncWorker(core.get_relay_stats)
        self._active_workers.add(w)
        def _done(res):
            self._active_workers.discard(w)
            self._relay_busy = False
            if not self._quitting and isinstance(res, str):
                self.relay_stats_lbl.setText(res)
        w.signals.done.connect(_done)
        self._pool.start(w)

    def _copy_relay_cmd(self):
        txt = "sudo systemctl kill -s SIGUSR1 split-lan-relay.service && sleep 0.3 && journalctl -u split-lan-relay.service -n 5 --no-pager"
        QApplication.clipboard().setText(txt); self._set_status("Copied: SIGUSR1 stats command")

    def _set_stat(self, lbl, txt, ok, warn=False):
        lbl.setText(txt)
        col = "#4ade80" if ok else ("#fbbf24" if warn else "#f87171")
        lbl.setStyleSheet("font-size:15px; font-weight:700; color:" + col + "; background:transparent;")

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == QEvent.Type.ActivationChange and hasattr(self, "gp_mon"): self._sync_gamepad_mon()

def run_app():
    app = QApplication(sys.argv)
    app.setApplicationName("SplitGames")
    app.setDesktopFileName("split-gui")
    app.setWindowIcon(widgets.make_app_icon())
    _rt_env = os.environ.get("XDG_RUNTIME_DIR", "")
    srv_name = os.path.join(_rt_env, "split-gui.sock") if (_rt_env and os.path.isdir(_rt_env)) else f"/tmp/split-gui-{os.getuid()}.sock"
    probe = QLocalSocket(); probe.connectToServer(srv_name)
    if probe.waitForConnected(200):
        probe.write(b"show"); probe.waitForBytesWritten(200); probe.disconnectFromServer(); return
    QLocalServer.removeServer(srv_name)
    srv = QLocalServer()
    srv.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
    srv.listen(srv_name)
    app.setStyleSheet(theme.get_qss(str(core.load_ui_cfg().get("ui_theme", "midnight"))))
    if QSystemTrayIcon.isSystemTrayAvailable(): app.setQuitOnLastWindowClosed(False)
    win = MainWindow(smoke_mode=False)
    def _on_ipc():
        conn = srv.nextPendingConnection()
        if conn is not None: conn.readAll(); conn.disconnectFromServer()
        win._restore_from_tray()
    srv.newConnection.connect(_on_ipc)
    app.aboutToQuit.connect(srv.close)
    win.show(); sys.exit(app.exec())
