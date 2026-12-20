import json, os, re, subprocess
from PySide6.QtCore import Signal
from PySide6.QtGui import QAction
from PySide6.QtWidgets import (
    QAbstractItemView, QCheckBox, QComboBox, QDoubleSpinBox, QFileDialog,
    QFormLayout, QFrame, QHBoxLayout, QHeaderView, QLabel, QLineEdit, QMenu,
    QMessageBox, QPlainTextEdit, QPushButton, QScrollArea, QSpinBox,
    QTableWidget, QTableWidgetItem, QTabWidget, QVBoxLayout, QWidget,
)
import core

_EVDEV_RE = re.compile(r"^/dev/input/event[0-9]+$")


class GameEditorPage(QWidget):
    gameSaved = Signal(str)
    runActionRequested = Signal(str, list, bool)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._slug = ""
        self._raw = {}
        self._sessions = {}
        self._json_dirty = False
        self._loading_json = False
        self._loaded_form = ""
        self._build_ui()

    def _build_ui(self):
        v = QVBoxLayout(self); v.setContentsMargins(16, 14, 16, 12); v.setSpacing(10)
        top = QHBoxLayout(); top.setSpacing(8)
        lbl = QLabel("Game Settings:"); lbl.setObjectName("TitleLbl")
        self.game_combo = QComboBox(); self.game_combo.setMinimumWidth(220)
        self.game_combo.currentIndexChanged.connect(self._on_combo_changed)
        btn_rl = QPushButton("Reload"); btn_rl.clicked.connect(lambda: self.load_game(self._slug))
        btn_act = QPushButton("Actions"); am = QMenu(btn_act)
        for text, ca in (
            ("Refresh Shortcut (split-register)", ["split-register"]),
            ("Refresh Shortcut (--no-desktop)", ["split-register", "--no-desktop"]),
            ("Add Steam Shortcut", ["split-steam-shortcut"]),
            ("Add Steam Shortcut (--force)", ["split-steam-shortcut", "--force"]),
            ("Upgrade Game", ["split-upgrade", "--no-context"]),
            ("Upgrade Game (--force)", ["split-upgrade", "--force", "--no-context"]),
            ("Sync & Check (split-update)", ["split-update"]),
            ("Prepare Stream P1", ["split-stream", "--prepare", "1"]),
        ):
            ac = QAction(text, am)
            ac.triggered.connect(lambda _c=False, t=text, a=ca: self._run_slug_action(t, a))
            am.addAction(ac)
        ac_exp = QAction("Export Portable Recipe ZIP...", am)
        ac_exp.triggered.connect(self._export_recipe); am.addAction(ac_exp)
        btn_act.setMenu(am)
        btn_sv = QPushButton("Save"); btn_sv.setObjectName("PrimaryBtn"); btn_sv.setFixedHeight(34); btn_sv.clicked.connect(self.save_current)
        top.addWidget(lbl); top.addWidget(self.game_combo); top.addStretch(1); top.addWidget(btn_rl); top.addWidget(btn_act); top.addWidget(btn_sv)
        v.addLayout(top)
        self.warn_lbl = QLabel(""); self.warn_lbl.setObjectName("PillWarn"); self.warn_lbl.setVisible(False); v.addWidget(self.warn_lbl)
        self.tabs = QTabWidget()
        self.tabs.addTab(self._build_display_tab(), "Display && Perf")
        self.tabs.addTab(self._build_runner_tab(), "Runner && Emu")
        self.tabs.addTab(self._build_iso_tab(), "Isolation && Paths")
        self.tabs.addTab(self._build_kbm_tab(), "Input (KBM)")
        self.tabs.addTab(self._build_identity_tab(), "Identity && DLC")
        self.tabs.addTab(self._build_env_tab(), "Env")
        self.json_tab = self._build_json_tab()
        self.tabs.addTab(self.json_tab, "Raw JSON")
        v.addWidget(self.tabs, 1)

    def _wrap_form(self):
        sc = QScrollArea(); sc.setWidgetResizable(True); sc.setFrameShape(QFrame.Shape.NoFrame)
        w = QWidget(); fm = QFormLayout(w); fm.setContentsMargins(16, 14, 16, 14); fm.setSpacing(9)
        sc.setWidget(w); return sc, fm

    def _path_row(self, le: QLineEdit, pick_dir: bool = True, start_fn=None):
        h = QHBoxLayout(); h.setSpacing(6); h.addWidget(le, 1)
        b = QPushButton("Browse...")
        b.clicked.connect(lambda: self._pick_dir(le, start_fn() if start_fn else "") if pick_dir else self._pick_file(le, start_fn() if start_fn else ""))
        h.addWidget(b); return h

    def _build_display_tab(self):
        sc, fm = self._wrap_form()
        self.ed_name = QLineEdit(); self.sp_players = QSpinBox(); self.sp_players.setRange(1, 4)
        self.cb_vert = QCheckBox("Split 2P side-by-side (vertical_2p)")
        self.cb_single = QCheckBox("Force single-monitor split (single_monitor_split)")
        self.cb_169 = QCheckBox("Force 16:9 aspect (force_16_9)")
        rw = QHBoxLayout(); rw.setSpacing(6)
        self.sp_rw = QSpinBox(); self.sp_rw.setRange(320, 7680); self.sp_rw.setValue(1280)
        self.sp_rh = QSpinBox(); self.sp_rh.setRange(240, 4320); self.sp_rh.setValue(720)
        rw.addWidget(self.sp_rw); rw.addWidget(QLabel("x")); rw.addWidget(self.sp_rh); rw.addStretch(1)
        self.cb_scaler = QComboBox(); self.cb_scaler.addItems(["", "fit", "stretch", "fill", "integer"])
        self.cb_stretch_wide = QCheckBox("Stretch ultrawide panels (stretch_wide)")
        self.cb_600p = QCheckBox("Render sub-540p windows at 600p (lowres_600p)")
        self.sp_fps = QSpinBox(); self.sp_fps.setRange(0, 360)
        self.sp_af = QSpinBox(); self.sp_af.setRange(0, 16)
        self.cb_vkbasalt = QCheckBox("Enable vkBasalt (vkbasalt)")
        self.cb_grab = QCheckBox("Grab mouse cursor (grab_cursor)")
        self.sp_pause = QDoubleSpinBox(); self.sp_pause.setRange(0.0, 15.0); self.sp_pause.setSingleStep(0.25)
        self.cb_layout_mode = QComboBox(); self.cb_layout_mode.addItems(["auto", "3x1", "1x3"])
        self.sp_divider = QSpinBox(); self.sp_divider.setRange(0, 16)
        self.ed_bcolor = QLineEdit(); self.ed_bcolor.setPlaceholderText("#000000")
        self.ed_pmons = QLineEdit(); self.ed_pmons.setPlaceholderText("e.g. 0, 1 (player_monitors)")
        self.cb_hide_panels = QCheckBox("Auto-hide KDE panels (hide_panels)")
        self.cb_cpu_aff = QCheckBox("Split CPU cores evenly (cpu_affinity=auto)")
        self.sp_nice = QSpinBox(); self.sp_nice.setRange(0, 19); self.sp_nice.setSpecialValueText("0 (default)")
        self.cb_exit_chord = QCheckBox("Hold Start+Select to stop game (exit_chord)"); self.cb_exit_chord.setChecked(True)
        self.sp_chord_sec = QDoubleSpinBox(); self.sp_chord_sec.setRange(0.8, 10.0); self.sp_chord_sec.setSingleStep(0.2); self.sp_chord_sec.setValue(2.0)
        ar = QHBoxLayout(); ar.setSpacing(5)
        self.ed_audio = QLineEdit(); self.ed_audio.setPlaceholderText("left, right  or  null, null")
        ar.addWidget(self.ed_audio, 1)
        for lbl_b, pr in (("L/R", "left, right"), ("null x2", "null, null")):
            bt = QPushButton(lbl_b); bt.clicked.connect(lambda _c=False, p=pr: self.ed_audio.setText(p)); ar.addWidget(bt)
        b_aap = QPushButton("Append"); b_aap.clicked.connect(self._append_audio_sink); ar.addWidget(b_aap)
        amr = QHBoxLayout(); amr.setSpacing(5)
        self.cb_audio_master = QComboBox(); self.cb_audio_master.setEditable(True)
        b_ar = QPushButton("Refresh"); b_ar.clicked.connect(self._refresh_audio_sinks)
        amr.addWidget(self.cb_audio_master, 1); amr.addWidget(b_ar)
        for lf, wf in (
            ("Game Name:", self.ed_name), ("Default Players:", self.sp_players), ("", self.cb_vert), ("", self.cb_single),
            ("", self.cb_169), ("Render Resolution:", rw), ("Gamescope Scaler:", self.cb_scaler), ("", self.cb_stretch_wide),
            ("", self.cb_600p), ("FPS Limit (0=off):", self.sp_fps), ("MangoHud AF:", self.sp_af), ("", self.cb_vkbasalt),
            ("", self.cb_grab), ("Launch Delay (s):", self.sp_pause), ("3P Layout Mode:", self.cb_layout_mode),
            ("Divider Gap (px):", self.sp_divider), ("Border Color:", self.ed_bcolor), ("Player Monitors:", self.ed_pmons),
            ("Per-Player Audio:", ar), ("Audio Master Sink:", amr), ("", self.cb_hide_panels), ("", self.cb_cpu_aff),
            ("Process Nice:", self.sp_nice), ("", self.cb_exit_chord), ("Exit Chord Hold (s):", self.sp_chord_sec),
        ):
            fm.addRow(lf, wf)
        return sc

    def _build_runner_tab(self):
        sc, fm = self._wrap_form()
        self.cb_native = QCheckBox("Native Linux game (native)")
        self.cb_arch = QComboBox(); self.cb_arch.addItems(["x64", "x86", "ARM64"])
        self.cb_proton = QComboBox(); self.cb_proton.setEditable(True)
        pr = QHBoxLayout(); pr.setSpacing(6); pr.addWidget(self.cb_proton, 1)
        bp = QPushButton("Browse..."); bp.clicked.connect(self._pick_custom_proton); pr.addWidget(bp)
        self.ed_seed = QLineEdit(); self.cb_wow64 = QCheckBox("PROTON_USE_WOW64=1 (wow64)")
        self.cb_sony = QCheckBox("PROTON_SONY_HIDRAW_XINPUT=1 (sony_xinput)")
        self.cb_hidraw = QComboBox(); self.cb_hidraw.addItems(["auto", "true", "false"])
        self.cb_allow_steam_in = QCheckBox("Allow Steam virtual controllers (allow_steam_input)")
        self.ed_appid = QLineEdit(); self.ed_appid.setPlaceholderText("e.g. 934700")
        self.cb_gb_mode = QComboBox(); self.cb_gb_mode.addItems(["none", "dll", "steamclient"])
        self.cb_gb_var = QComboBox(); self.cb_gb_var.addItems(["experimental", "regular"])
        self.ed_gb_win = QLineEdit(); self.ed_gb_lin = QLineEdit(); self.ed_gse_app = QLineEdit()
        self.cb_cc_stub = QCheckBox("ForceInjectGameOverlayRenderer=1 (coldclient_overlay_stub)")
        self.cb_eos = QComboBox(); self.cb_eos.addItems(["none", "dll"])
        self.cb_galaxy = QComboBox(); self.cb_galaxy.addItems(["none", "dll"])
        self.cb_srt = QComboBox(); self.cb_srt.addItems(["auto", "none", "scout", "soldier", "sniper", "4"])
        self.ed_umu = QLineEdit(); self.ed_verb = QLineEdit(); self.ed_args = QLineEdit()
        for lf, wf in (
            ("", self.cb_native), ("Architecture:", self.cb_arch), ("Proton Version:", pr),
            ("Seed Prefix:", self._path_row(self.ed_seed, True)), ("", self.cb_wow64), ("", self.cb_sony),
            ("Hidraw Mode:", self.cb_hidraw), ("", self.cb_allow_steam_in), ("Steam AppID:", self.ed_appid),
            ("Goldberg Mode:", self.cb_gb_mode), ("Goldberg Variant:", self.cb_gb_var),
            ("Goldberg Win Dir:", self._path_row(self.ed_gb_win, True, core.resolve_goldberg_root)),
            ("Goldberg Linux Dir:", self._path_row(self.ed_gb_lin, True, core.resolve_goldberg_root)),
            ("GSE App Path:", self._path_row(self.ed_gse_app, True)), ("", self.cb_cc_stub),
            ("EOS Mode:", self.cb_eos), ("GOG Galaxy Mode:", self.cb_galaxy), ("Steam Runtime:", self.cb_srt),
            ("UMU GameID:", self.ed_umu), ("Proton Verb:", self.ed_verb), ("Game Args:", self.ed_args),
        ):
            fm.addRow(lf, wf)
        return sc

    def _build_iso_tab(self):
        sc, fm = self._wrap_form()
        self.cb_netns = QCheckBox("Virtual LAN isolation (netns)")
        self.cb_net_backend = QComboBox(); self.cb_net_backend.addItems(["auto", "netns", "pasta", "none"])
        self.cb_wm = QComboBox(); self.cb_wm.addItems(["auto", "kwin", "hyprland", "niri"])
        self.cb_backdrop = QCheckBox("Black backdrop / divider curtain (black_backdrop)")
        self.sp_wait_win = QSpinBox(); self.sp_wait_win.setRange(0, 60)
        self.ed_gptokeyb = QLineEdit()
        self.cb_iso_tmp = QCheckBox("Isolate /tmp (isolate_tmp)")
        self.cb_iso_dbus = QCheckBox("Isolate D-Bus (isolate_dbus)")
        self.cb_exp_wl = QCheckBox("Expose Wayland (expose_wayland)")
        self.cb_iso_dev = QCheckBox("Minimal /dev (isolate_dev)")
        self.cb_no_ovl = QCheckBox("Disable fuse-overlayfs (no_overlay)")
        self.cb_rw_root = QCheckBox("Read-write gameroot when no_overlay=true (rw_gameroot)")
        self.cb_hooks = QCheckBox("Allow handler hooks (allow_handler_hooks)")
        self.cb_no_reg = QCheckBox("Skip shortcut registration (no_register)")
        self.ed_profs = QLineEdit(); self.ed_pads = QLineEdit(); self.ed_exe = QLineEdit()
        er = QHBoxLayout(); er.setSpacing(6); er.addWidget(self.ed_exe, 1)
        be = QPushButton("Browse..."); be.clicked.connect(self._pick_exe_rel); er.addWidget(be)
        self.ed_root = QLineEdit()
        self.ed_ro = QPlainTextEdit(); self.ed_ro.setFixedHeight(64)
        self.ed_rw = QPlainTextEdit(); self.ed_rw.setFixedHeight(64)
        for lf, wf in (
            ("", self.cb_netns), ("Network Backend:", self.cb_net_backend), ("Window Manager:", self.cb_wm),
            ("", self.cb_backdrop), ("Sequential Wait (s):", self.sp_wait_win),
            ("gptokeyb Profile:", self._path_row(self.ed_gptokeyb, False)), ("", self.cb_iso_tmp),
            ("", self.cb_iso_dbus), ("", self.cb_exp_wl), ("", self.cb_iso_dev), ("", self.cb_no_ovl),
            ("", self.cb_rw_root), ("", self.cb_hooks), ("", self.cb_no_reg), ("Profiles:", self.ed_profs),
            ("Default Pads:", self.ed_pads), ("EXE (relative):", er),
            ("Game Root Dir:", self._path_row(self.ed_root, True)), ("Read-Only Binds:", self.ed_ro), ("Read-Write Binds:", self.ed_rw),
        ):
            fm.addRow(lf, wf)
        return sc

    def _build_kbm_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        self.kbm_warn = QLabel(""); self.kbm_warn.setObjectName("PillWarn"); self.kbm_warn.setWordWrap(True); v.addWidget(self.kbm_warn)
        top = QHBoxLayout(); top.addWidget(QLabel("Detected Keyboards & Mice:")); top.addStretch(1)
        br = QPushButton("Refresh Devices"); br.clicked.connect(self._refresh_kbm_devices); top.addWidget(br); v.addLayout(top)
        self.kbm_table = QTableWidget(0, 3); self.kbm_table.setHorizontalHeaderLabels(["Kind", "Event", "Name"])
        self.kbm_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.kbm_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.kbm_table.verticalHeader().setVisible(False)
        self.kbm_table.horizontalHeader().setSectionResizeMode(2, QHeaderView.ResizeMode.Stretch)
        self.kbm_table.setFixedHeight(145); v.addWidget(self.kbm_table)
        ar = QHBoxLayout(); ar.setSpacing(6)
        self.cb_kbm_slot = QComboBox(); self.cb_kbm_slot.addItems(["P1", "P2", "P3", "P4"])
        ak = QPushButton("Assign Kbd"); ak.clicked.connect(lambda: self._assign_kbm("kbd"))
        am = QPushButton("Assign Mouse"); am.clicked.connect(lambda: self._assign_kbm("mouse"))
        cl = QPushButton("Clear"); cl.clicked.connect(self._clear_kbm_slot)
        ar.addWidget(QLabel("Target:")); ar.addWidget(self.cb_kbm_slot); ar.addWidget(ak); ar.addWidget(am); ar.addWidget(cl); ar.addStretch(1); v.addLayout(ar)
        sc, fm = self._wrap_form(); self.ed_pkbd: list[QLineEdit] = []; self.ed_pmouse: list[QLineEdit] = []
        for idx in range(4):
            ek = QLineEdit(); ek.setPlaceholderText("/dev/input/eventX"); em = QLineEdit(); em.setPlaceholderText("/dev/input/eventY")
            self.ed_pkbd.append(ek); self.ed_pmouse.append(em)
            rh = QHBoxLayout(); rh.addWidget(QLabel("Kbd:")); rh.addWidget(ek, 1); rh.addWidget(QLabel("Mouse:")); rh.addWidget(em, 1)
            fm.addRow(f"P{idx + 1}:", rh)
        self.ed_kbd_legacy = QLineEdit(); self.ed_mouse_legacy = QLineEdit()
        fm.addRow("Legacy kbd_events:", self.ed_kbd_legacy); fm.addRow("Legacy mouse_events:", self.ed_mouse_legacy)
        v.addWidget(sc, 1); return w

    def _build_identity_tab(self):
        sc, fm = self._wrap_form()
        self.cb_eos_dlcs = QCheckBox("EOS UnlockDlcs"); self.cb_eos_voice = QCheckBox("EOS EnableVoiceChat")
        self.ed_eos_lang = QLineEdit(); self.ed_eos_appid = QLineEdit()
        self.cb_gb_unlock = QCheckBox("Goldberg unlock_all DLCs"); self.cb_gb_offline = QCheckBox("Goldberg offline=1")
        self.sp_gb_port = QSpinBox(); self.sp_gb_port.setRange(1024, 65535); self.sp_gb_port.setValue(47584)
        self.ed_gb_lang = QLineEdit(); self.ed_gal_lang = QLineEdit(); self.ed_gal_pid = QLineEdit()
        self.cb_gal_ovl = QCheckBox("Galaxy enable_overlay")
        for lf, wf in (
            ("", self.cb_eos_dlcs), ("", self.cb_eos_voice), ("EOS Language:", self.ed_eos_lang), ("EOS AppId:", self.ed_eos_appid),
            ("", self.cb_gb_unlock), ("", self.cb_gb_offline), ("Goldberg Port:", self.sp_gb_port), ("Goldberg Lang:", self.ed_gb_lang),
            ("Galaxy Lang:", self.ed_gal_lang), ("Galaxy ProductId:", self.ed_gal_pid), ("", self.cb_gal_ovl),
        ):
            fm.addRow(lf, wf)
        self.ed_slot_epic: list[QLineEdit] = []; self.ed_slot_puid: list[QLineEdit] = []; self.ed_slot_gid: list[QLineEdit] = []
        for sl in range(4):
            ee, ep, eg = QLineEdit(), QLineEdit(), QLineEdit()
            ee.setPlaceholderText("EpicId (32 hex)"); ep.setPlaceholderText("PUID (32 hex)"); eg.setPlaceholderText("GalaxyId")
            self.ed_slot_epic.append(ee); self.ed_slot_puid.append(ep); self.ed_slot_gid.append(eg)
            rh = QHBoxLayout(); rh.addWidget(ee, 1); rh.addWidget(ep, 1); rh.addWidget(eg, 1); fm.addRow(f"P{sl + 1}:", rh)
        bh = QHBoxLayout()
        br = QPushButton("Reload Overlay"); br.clicked.connect(self._load_emu_cfg)
        ba = QPushButton("Apply Identity & DLC"); ba.setObjectName("AccentBtn"); ba.clicked.connect(self._apply_emu_cfg)
        bh.addWidget(br); bh.addWidget(ba); bh.addStretch(1); fm.addRow("", bh)
        return sc

    def _build_env_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        br = QHBoxLayout(); ba = QPushButton("Add Row"); ba.clicked.connect(self._add_env_row)
        bd = QPushButton("Remove Selected"); bd.clicked.connect(self._del_env_row)
        br.addWidget(ba); br.addWidget(bd); br.addStretch(1); v.addLayout(br)
        self.env_table = QTableWidget(0, 2); self.env_table.setHorizontalHeaderLabels(["Key", "Value"])
        self.env_table.verticalHeader().setVisible(False)
        self.env_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.ResizeToContents)
        self.env_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        v.addWidget(self.env_table, 1); return w

    def _build_json_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        jr = QHBoxLayout(); bf = QPushButton("Generate JSON from Form"); bf.clicked.connect(self._sync_form_to_json); jr.addWidget(bf); jr.addStretch(1); v.addLayout(jr)
        self.json_edit = QPlainTextEdit(); self.json_edit.textChanged.connect(self._on_json_edited); v.addWidget(self.json_edit, 1); return w

    def _load_emu_cfg(self):
        ec = os.path.join(core.BIN_DIR, "split-emu-cfg")
        if not self._slug or not os.path.isfile(ec): return
        r = subprocess.run([ec, "--show", self._slug], capture_output=True, text=True, check=False)
        if r.returncode != 0: return
        try: d = json.loads(r.stdout)
        except json.JSONDecodeError: return
        eos = d.get("eos", {})
        if "1" in eos:
            e1 = eos["1"].get("EOSEmu", {})
            self.cb_eos_dlcs.setChecked(bool(e1.get("Ecom", {}).get("UnlockDlcs", False)))
            self.cb_eos_voice.setChecked(bool(e1.get("User", {}).get("EnableVoiceChat", False)))
            self.ed_eos_lang.setText(str(e1.get("User", {}).get("Language", "")))
            self.ed_eos_appid.setText(str(e1.get("Application", {}).get("AppId", "")))
        for sl in range(4):
            eu = eos.get(str(sl + 1), {}).get("EOSEmu", {}).get("User", {})
            self.ed_slot_epic[sl].setText(str(eu.get("EpicId", ""))); self.ed_slot_puid[sl].setText(str(eu.get("ProductUserId", "")))
            gu = d.get("galaxy", {}).get(str(sl + 1), {})
            self.ed_slot_gid[sl].setText(str(gu.get("galaxyid", "")) if gu else "")
        gal1 = d.get("galaxy", {}).get("1", {})
        self.ed_gal_lang.setText(str(gal1.get("language", ""))); self.ed_gal_pid.setText(str(gal1.get("productid", "")))
        self.cb_gal_ovl.setChecked(bool(gal1.get("enable_overlay", False)))
        gb = d.get("goldberg", {}); mc = gb.get("main", {}).get("main::connectivity", {})
        self.cb_gb_offline.setChecked(str(mc.get("offline", "0")) == "1")
        self.sp_gb_port.setValue(core.safe_int(mc.get("listen_port", 47584), 47584, 1024, 65535))
        self.cb_gb_unlock.setChecked(str(gb.get("app", {}).get("app::dlcs", {}).get("unlock_all", "0")) == "1")
        self.ed_gb_lang.setText(str(gb.get("user", {}).get("user::general", {}).get("language", "")))

    def _apply_emu_cfg(self):
        ec = os.path.join(core.BIN_DIR, "split-emu-cfg")
        if not self._slug: return
        cmds = []
        if self._raw.get("eos_mode") == "dll":
            cmds.append([ec, "--set-eos", self._slug, "--unlock-dlcs", "true" if self.cb_eos_dlcs.isChecked() else "false", "--voice", "true" if self.cb_eos_voice.isChecked() else "false", "--language", self.ed_eos_lang.text().strip() or "en", "--appid", self.ed_eos_appid.text().strip() or self._slug])
            for sl in range(4):
                sc = [ec, "--set-eos-slot", self._slug, str(sl + 1)]
                if self.ed_slot_epic[sl].text().strip(): sc += ["--epic-id", self.ed_slot_epic[sl].text().strip()]
                if self.ed_slot_puid[sl].text().strip(): sc += ["--puid", self.ed_slot_puid[sl].text().strip()]
                if len(sc) > 4: cmds.append(sc)
        if self._raw.get("galaxy_mode") == "dll":
            cmds.append([ec, "--set-galaxy", self._slug, "--language", self.ed_gal_lang.text().strip() or "english", "--product-id", self.ed_gal_pid.text().strip() or "0", "--overlay", "true" if self.cb_gal_ovl.isChecked() else "false"])
            for sl in range(4):
                if self.ed_slot_gid[sl].text().strip(): cmds.append([ec, "--set-galaxy-slot", self._slug, str(sl + 1), "--galaxy-id", self.ed_slot_gid[sl].text().strip()])
        if self._raw.get("goldberg_mode", "none") != "none":
            cmds.append([ec, "--set-goldberg", self._slug, "--unlock-all", "1" if self.cb_gb_unlock.isChecked() else "0", "--offline", "1" if self.cb_gb_offline.isChecked() else "0", "--listen-port", str(self.sp_gb_port.value()), "--language", self.ed_gb_lang.text().strip() or "english"])
        for c in cmds:
            r = subprocess.run(c, capture_output=True, text=True, check=False)
            if r.returncode != 0: QMessageBox.warning(self, "Error", r.stderr.strip() or r.stdout.strip()); return
        QMessageBox.information(self, "Applied", "Overlay settings updated.")

    def _refresh_audio_sinks(self):
        cur = self.cb_audio_master.currentText(); self.cb_audio_master.blockSignals(True); self.cb_audio_master.clear(); self.cb_audio_master.addItem("")
        for sk in core.list_audio_sinks(): self.cb_audio_master.addItem(sk["name"], sk["desc"])
        self.cb_audio_master.setEditText(cur); self.cb_audio_master.blockSignals(False)

    def _append_audio_sink(self):
        sel = self.cb_audio_master.currentText().strip()
        if sel:
            cur = [x.strip() for x in self.ed_audio.text().split(",") if x.strip()]
            cur.append(sel); self.ed_audio.setText(", ".join(cur))

    def _refresh_kbm_devices(self):
        has_ev = bool(core.get_component_status().get("gs_evdev", False))
        self.kbm_warn.setVisible(not has_ev)
        if not has_ev: self.kbm_warn.setText("No --evdev gamescope binary found. Place gamescope-kbm in ~/.local/bin/gamescope-kbm for multi-KBM.")
        devs = core.list_kbm_devices(); self.kbm_table.setRowCount(len(devs))
        for r, d in enumerate(devs):
            for c, val in enumerate((d["kind"], d["event"], d["name"])): self.kbm_table.setItem(r, c, QTableWidgetItem(val))

    def _assign_kbm(self, kind: str):
        r = self.kbm_table.currentRow()
        if r < 0: return
        it = self.kbm_table.item(r, 1); ev = it.text().strip() if it else ""
        if not ev: return
        le = self.ed_pkbd[self.cb_kbm_slot.currentIndex()] if kind == "kbd" else self.ed_pmouse[self.cb_kbm_slot.currentIndex()]
        cur = [x.strip() for x in le.text().split(",") if x.strip()]
        if ev not in cur: cur.append(ev)
        le.setText(", ".join(cur))

    def _clear_kbm_slot(self):
        idx = self.cb_kbm_slot.currentIndex(); self.ed_pkbd[idx].clear(); self.ed_pmouse[idx].clear()

    def _pick_dir(self, le: QLineEdit, start: str = ""):
        base = os.path.expanduser(le.text().strip() or start or core.HOME)
        dp = QFileDialog.getExistingDirectory(self, "Select Folder", base if os.path.isdir(base) else core.HOME, QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontUseNativeDialog)
        if dp: le.setText(dp)

    def _pick_file(self, le: QLineEdit, start: str = ""):
        base = os.path.expanduser(os.path.dirname(le.text().strip()) or start or core.HOME)
        fp, _ = QFileDialog.getOpenFileName(self, "Select File", base if os.path.isdir(base) else core.HOME, "All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if fp: le.setText(fp)

    def _pick_exe_rel(self):
        gr = self.ed_root.text().strip()
        fp, _ = QFileDialog.getOpenFileName(self, "Select Executable", gr if (gr and os.path.isdir(gr)) else core.HOME, "All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if not fp: return
        if gr and os.path.isdir(gr):
            gr_r, fp_r = os.path.abspath(gr), os.path.abspath(fp)
            if os.path.commonpath([fp_r, gr_r]) == gr_r: self.ed_exe.setText(os.path.relpath(fp_r, gr_r)); return
            QMessageBox.warning(self, "Outside Game Root", "Executable must be inside Game Root."); return
        self.ed_root.setText(os.path.dirname(fp)); self.ed_exe.setText(os.path.basename(fp))

    def _run_slug_action(self, label: str, args: list[str]):
        if not self._slug: return
        bp = os.path.join(core.BIN_DIR, args[0])
        cmd = [bp, args[1], self._slug, args[2]] if args[0] == "split-stream" else [bp, self._slug] + args[1:]
        self.runActionRequested.emit(f"{label}: {self._slug}", cmd, True)

    def _export_recipe(self):
        if not self._slug: return
        op, _ = QFileDialog.getSaveFileName(self, "Export Recipe ZIP", os.path.join(core.HOME, f"{self._slug}-recipe.zip"), "ZIP (*.zip)", "", QFileDialog.Option.DontUseNativeDialog)
        if op: self.runActionRequested.emit(f"Export recipe: {self._slug}", [os.path.join(core.BIN_DIR, "split-recipe"), "--export", self._slug, op], True)

    def refresh_games(self, games, prefer_slug="", sessions=None):
        self._sessions = sessions or {}; cur = prefer_slug or self._slug
        keep_dirty = bool(self._slug and cur == self._slug and (self._json_dirty or self._form_dirty_check()))
        self.game_combo.blockSignals(True); self.game_combo.clear()
        for g in games: self.game_combo.addItem(f"{g.get('name', g['_slug'])} ({g['_slug']})", g["_slug"])
        idx = self.game_combo.findData(cur)
        if idx < 0 and self.game_combo.count() > 0: idx = 0
        if idx >= 0: self.game_combo.setCurrentIndex(idx)
        self.game_combo.blockSignals(False)
        cp = self.cb_proton.currentText(); self.cb_proton.clear(); self.cb_proton.addItems(core.list_proton_runners())
        self._refresh_audio_sinks(); self._refresh_kbm_devices()
        if keep_dirty: self.cb_proton.setEditText(cp)
        elif idx >= 0: self.load_game(self.game_combo.currentData())

    def set_sessions(self, sessions):
        self._sessions = sessions or {}; self._update_warn()

    def _update_warn(self):
        info = self._sessions.get(self._slug); live = bool(info and (info["pids"] > 0 or info["mounts"] > 0))
        self.warn_lbl.setVisible(live)
        if live: self.warn_lbl.setText("Warning: Game is running. Changes apply next launch.")

    def _on_combo_changed(self):
        sg = self.game_combo.currentData()
        if not sg or sg == self._slug: return
        if self._slug and (self._json_dirty or self._form_dirty_check()) and QMessageBox.question(self, "Unsaved Changes", f"Discard changes for {self._slug}?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) != QMessageBox.StandardButton.Yes:
            oi = self.game_combo.findData(self._slug)
            if oi >= 0: self.game_combo.blockSignals(True); self.game_combo.setCurrentIndex(oi); self.game_combo.blockSignals(False)
            return
        self.load_game(sg)

    def load_game(self, slug):
        if not slug: return
        p = os.path.join(core.GAMES_DIR, slug + ".json")
        if not os.path.isfile(p): return
        try:
            d = json.load(open(p, encoding="utf-8"))
            if not isinstance(d, dict): raise ValueError("Root JSON must be an object.")
        except Exception as e:
            QMessageBox.warning(self, "JSON Error", str(e)); return
        self._slug = slug; self._raw = dict(d)
        idx = self.game_combo.findData(slug)
        if idx >= 0 and self.game_combo.currentIndex() != idx:
            self.game_combo.blockSignals(True); self.game_combo.setCurrentIndex(idx); self.game_combo.blockSignals(False)
        self.ed_name.setText(str(d.get("name", slug))); self.sp_players.setValue(core.safe_int(d.get("players"), 2, 1, 4))
        self.cb_vert.setChecked(bool(d.get("vertical_2p", True))); self.cb_single.setChecked(bool(d.get("single_monitor_split", False)))
        self.cb_169.setChecked(bool(d.get("force_16_9", False))); self.sp_rw.setValue(core.safe_int(d.get("render_w"), 1280, 320, 7680))
        self.sp_rh.setValue(core.safe_int(d.get("render_h"), 720, 240, 4320))
        sc_v = str(d.get("scaler", ""))
        if self.cb_scaler.findText(sc_v) < 0: self.cb_scaler.addItem(sc_v)
        self.cb_scaler.setCurrentText(sc_v); self.cb_stretch_wide.setChecked(bool(d.get("stretch_wide", False)))
        self.cb_600p.setChecked(bool(d.get("lowres_600p", False))); self.sp_fps.setValue(core.safe_int(d.get("fps_limit"), 60, 0, 360))
        self.sp_af.setValue(core.safe_int(d.get("mangohud_af"), 16, 0, 16)); self.cb_vkbasalt.setChecked(bool(d.get("vkbasalt", True)))
        self.cb_grab.setChecked(bool(d.get("grab_cursor", False))); self.sp_pause.setValue(core.safe_float(d.get("pause_between_starts"), 1.0, 0.0, 15.0))
        lm = str(d.get("layout_mode", "auto") or "auto").lower()
        self.cb_layout_mode.setCurrentText(lm if lm in ("auto", "3x1", "1x3") else "auto")
        self.sp_divider.setValue(core.safe_int(d.get("divider_px", 0), 0, 0, 16)); self.ed_bcolor.setText(str(d.get("border_color", "") or ""))
        self.ed_pmons.setText(", ".join(str(x) for x in d.get("player_monitors", [])) if isinstance(d.get("player_monitors"), list) else "")
        self.cb_hide_panels.setChecked(bool(d.get("hide_panels", False))); self.cb_cpu_aff.setChecked(str(d.get("cpu_affinity", "")) == "auto")
        self.sp_nice.setValue(core.safe_int(d.get("nice", 0), 0, 0, 19)); self.cb_exit_chord.setChecked(bool(d.get("exit_chord", True)))
        self.sp_chord_sec.setValue(core.safe_float(d.get("exit_chord_sec", 2.0), 2.0, 0.8, 10.0))
        self.ed_audio.setText(", ".join(str(x) for x in d.get("audio_sinks", [])) if isinstance(d.get("audio_sinks"), list) else "")
        self.cb_audio_master.setEditText(str(d.get("audio_master", "") or ""))
        self.cb_native.setChecked(bool(d.get("native", False))); self.cb_arch.setCurrentText(str(d.get("arch", "x64") or "x64"))
        self.cb_proton.setEditText(str(d.get("proton", ""))); self.ed_seed.setText(str(d.get("seed_prefix", "")))
        self.cb_wow64.setChecked(bool(d.get("wow64", True))); self.cb_sony.setChecked(bool(d.get("sony_xinput", True)))
        hr = d.get("hidraw", "auto"); self.cb_hidraw.setCurrentText("true" if hr is True else ("false" if hr is False else "auto"))
        self.cb_allow_steam_in.setChecked(bool(d.get("allow_steam_input", False)))
        self.ed_appid.setText("" if d.get("steam_appid") is None else str(d.get("steam_appid")))
        self.cb_gb_mode.setCurrentText(str(d.get("goldberg_mode", "none"))); self.cb_gb_var.setCurrentText(str(d.get("goldberg_variant", "experimental")))
        self.ed_gb_win.setText(str(d.get("goldberg_win_dir", "") or "")); self.ed_gb_lin.setText(str(d.get("goldberg_linux_dir", "") or ""))
        self.ed_gse_app.setText(str(d.get("gse_app_path", "") or "")); self.cb_cc_stub.setChecked(bool(d.get("coldclient_overlay_stub", False)))
        self.cb_eos.setCurrentText(str(d.get("eos_mode", "none"))); self.cb_galaxy.setCurrentText(str(d.get("galaxy_mode", "none")))
        sv = str(d.get("steam_runtime", "auto")).lower(); self.cb_srt.setCurrentText(sv if self.cb_srt.findText(sv) >= 0 else "auto")
        self.ed_umu.setText(str(d.get("umu_gameid", ""))); self.ed_verb.setText(str(d.get("proton_verb", ""))); self.ed_args.setText(str(d.get("args", "")))
        self.cb_netns.setChecked(bool(d.get("netns", False)))
        nb = str(d.get("net_backend", "auto") or "auto").lower(); self.cb_net_backend.setCurrentText(nb if nb in ("auto", "netns", "pasta", "none") else "auto")
        wm = str(d.get("wm_backend", "auto") or "auto").lower(); self.cb_wm.setCurrentText(wm if wm in ("auto", "kwin", "hyprland", "niri") else "auto")
        self.cb_backdrop.setChecked(bool(d.get("black_backdrop", False))); self.sp_wait_win.setValue(core.safe_int(d.get("wait_for_window_sec", 0), 0, 0, 60))
        self.ed_gptokeyb.setText(str(d.get("gptokeyb_profile", "") or "")); self.cb_iso_tmp.setChecked(bool(d.get("isolate_tmp", False)))
        self.cb_iso_dbus.setChecked(bool(d.get("isolate_dbus", False))); self.cb_exp_wl.setChecked(bool(d.get("expose_wayland", False)))
        self.cb_iso_dev.setChecked(bool(d.get("isolate_dev", False))); self.cb_no_ovl.setChecked(bool(d.get("no_overlay", False)))
        self.cb_rw_root.setChecked(bool(d.get("rw_gameroot", False))); self.cb_hooks.setChecked(bool(d.get("allow_handler_hooks", False)))
        self.cb_no_reg.setChecked(bool(d.get("no_register", False)))
        self.ed_profs.setText(", ".join(str(x) for x in d.get("profiles", ["Player1", "Player2", "Player3", "Player4"])))
        pdr = d.get("pads"); self.ed_pads.setText(", ".join(str(x) for x in pdr) if isinstance(pdr, list) else (str(pdr) if isinstance(pdr, str) else ""))
        self.ed_exe.setText(str(d.get("exe", ""))); self.ed_root.setText(str(d.get("gameroot", "")))
        self.ed_ro.setPlainText("\n".join(str(x) for x in d.get("host_ro_binds", []))); self.ed_rw.setPlainText("\n".join(str(x) for x in d.get("host_binds", [])))
        pk = d.get("player_kbd_events") if isinstance(d.get("player_kbd_events"), list) else []
        pmo = d.get("player_mouse_events") if isinstance(d.get("player_mouse_events"), list) else []
        for s_i in range(4):
            self.ed_pkbd[s_i].setText(", ".join(str(x) for x in pk[s_i]) if s_i < len(pk) and isinstance(pk[s_i], list) else "")
            self.ed_pmouse[s_i].setText(", ".join(str(x) for x in pmo[s_i]) if s_i < len(pmo) and isinstance(pmo[s_i], list) else "")
        self.ed_kbd_legacy.setText(", ".join(str(x) for x in d.get("kbd_events", [])) if isinstance(d.get("kbd_events"), list) else "")
        self.ed_mouse_legacy.setText(", ".join(str(x) for x in d.get("mouse_events", [])) if isinstance(d.get("mouse_events"), list) else "")
        self.env_table.setRowCount(0)
        for k, val in (d.get("env", {}) if isinstance(d.get("env"), dict) else {}).items():
            r = self.env_table.rowCount(); self.env_table.insertRow(r)
            self.env_table.setItem(r, 0, QTableWidgetItem(str(k))); self.env_table.setItem(r, 1, QTableWidgetItem(str(val)))
        self._loading_json = True; self.json_edit.setPlainText(json.dumps(d, indent=2, ensure_ascii=False)); self._loading_json = False; self._json_dirty = False
        self._loaded_form = self._form_snapshot(); self._load_emu_cfg(); self._update_warn()

    def _add_env_row(self):
        r = self.env_table.rowCount(); self.env_table.insertRow(r)
        ki = QTableWidgetItem(""); self.env_table.setItem(r, 0, ki); self.env_table.setItem(r, 1, QTableWidgetItem("")); self.env_table.editItem(ki)

    def _del_env_row(self):
        if self.env_table.currentRow() >= 0: self.env_table.removeRow(self.env_table.currentRow())

    def _parse_int_list(self, raw: str, min_val: int, label: str, validate: bool):
        out = []
        for t in [x.strip() for x in raw.split(",") if x.strip()]:
            try: v = int(t)
            except ValueError:
                if validate: QMessageBox.warning(self, "Invalid Value", f"{label}: invalid int {t!r}.")
                return None, False
            if v < min_val:
                if validate: QMessageBox.warning(self, "Invalid Value", f"{label}: must be >= {min_val}.")
                return None, False
            out.append(v)
        return out, True

    def _parse_evdev_list(self, raw: str, label: str, validate: bool):
        toks = [x.strip() for x in raw.split(",") if x.strip()]
        if validate:
            for t in toks:
                if not _EVDEV_RE.match(t):
                    QMessageBox.warning(self, "Invalid Device", f"{label}: expected /dev/input/eventN."); return None, False
        return toks, True

    def _collect_form_dict(self, validate=True, clear_focus=True):
        if clear_focus: self.env_table.clearFocus()
        d = dict(self._raw)
        def _opt(k, val, empty):
            if val != empty and val != "" and val is not None and val != []: d[k] = val
            else: d.pop(k, None)
        d.update({
            "name": self.ed_name.text().strip() or self._slug, "players": self.sp_players.value(),
            "vertical_2p": self.cb_vert.isChecked(), "single_monitor_split": self.cb_single.isChecked(),
            "force_16_9": self.cb_169.isChecked(), "render_w": self.sp_rw.value(), "render_h": self.sp_rh.value(),
            "stretch_wide": self.cb_stretch_wide.isChecked(), "lowres_600p": self.cb_600p.isChecked(),
            "fps_limit": self.sp_fps.value(), "mangohud_af": self.sp_af.value(), "vkbasalt": self.cb_vkbasalt.isChecked(),
            "grab_cursor": self.cb_grab.isChecked(), "pause_between_starts": self.sp_pause.value(),
            "native": self.cb_native.isChecked(), "arch": self.cb_arch.currentText().strip() or "x64",
            "proton": self.cb_proton.currentText().strip(), "seed_prefix": self.ed_seed.text().strip(),
            "wow64": self.cb_wow64.isChecked(), "sony_xinput": self.cb_sony.isChecked(),
            "goldberg_mode": self.cb_gb_mode.currentText(), "goldberg_variant": self.cb_gb_var.currentText(),
            "eos_mode": self.cb_eos.currentText(), "steam_runtime": self.cb_srt.currentText(),
            "args": self.ed_args.text().strip(), "netns": self.cb_netns.isChecked(),
            "isolate_tmp": self.cb_iso_tmp.isChecked(), "isolate_dbus": self.cb_iso_dbus.isChecked(),
            "expose_wayland": self.cb_exp_wl.isChecked(), "isolate_dev": self.cb_iso_dev.isChecked(),
            "no_overlay": self.cb_no_ovl.isChecked(), "exe": self.ed_exe.text().strip(), "gameroot": self.ed_root.text().strip(),
        })
        bc = self.ed_bcolor.text().strip()
        if bc and validate and not re.match(r"^#[0-9A-Fa-f]{6}$", bc): QMessageBox.warning(self, "Invalid Color", "border_color must be #RRGGBB."); return None
        pml, ok = self._parse_int_list(self.ed_pmons.text(), 0, "player_monitors", validate)
        if not ok and validate: return None
        pdl, ok2 = self._parse_int_list(self.ed_pads.text(), -1, "pads", validate)
        if not ok2 and validate: return None
        for k, val, em in (
            ("scaler", self.cb_scaler.currentText().strip(), ""), ("layout_mode", self.cb_layout_mode.currentText(), "auto"),
            ("divider_px", self.sp_divider.value(), 0), ("border_color", bc, ""), ("player_monitors", pml or [], []),
            ("hide_panels", self.cb_hide_panels.isChecked(), False), ("cpu_affinity", "auto" if self.cb_cpu_aff.isChecked() else "", ""),
            ("nice", self.sp_nice.value(), 0), ("exit_chord_sec", round(self.sp_chord_sec.value(), 2) if abs(self.sp_chord_sec.value() - 2.0) >= 1e-6 else None, None),
            ("audio_sinks", [x.strip() for x in self.ed_audio.text().split(",") if x.strip()], []),
            ("audio_master", self.cb_audio_master.currentText().strip(), ""), ("allow_steam_input", self.cb_allow_steam_in.isChecked(), False),
            ("goldberg_win_dir", self.ed_gb_win.text().strip(), ""), ("goldberg_linux_dir", self.ed_gb_lin.text().strip(), ""),
            ("gse_app_path", self.ed_gse_app.text().strip(), ""), ("coldclient_overlay_stub", self.cb_cc_stub.isChecked(), False),
            ("galaxy_mode", self.cb_galaxy.currentText(), "none"), ("umu_gameid", self.ed_umu.text().strip(), ""),
            ("proton_verb", self.ed_verb.text().strip(), ""), ("net_backend", self.cb_net_backend.currentText(), "auto"),
            ("wm_backend", self.cb_wm.currentText(), "auto"), ("black_backdrop", self.cb_backdrop.isChecked(), False),
            ("wait_for_window_sec", self.sp_wait_win.value(), 0), ("gptokeyb_profile", self.ed_gptokeyb.text().strip(), ""),
            ("rw_gameroot", self.cb_rw_root.isChecked(), False), ("allow_handler_hooks", self.cb_hooks.isChecked(), False),
            ("no_register", self.cb_no_reg.isChecked(), False), ("pads", pdl or [], []),
            ("host_ro_binds", [x.strip() for x in self.ed_ro.toPlainText().splitlines() if x.strip()], []),
            ("host_binds", [x.strip() for x in self.ed_rw.toPlainText().splitlines() if x.strip()], []),
        ): _opt(k, val, em)
        if not self.cb_exit_chord.isChecked(): d["exit_chord"] = False
        else: d.pop("exit_chord", None)
        hv = self.cb_hidraw.currentText()
        if hv == "true": d["hidraw"] = True
        elif hv == "false": d["hidraw"] = False
        else: d.pop("hidraw", None)
        ap = self.ed_appid.text().strip()
        if ap and not ap.isdigit():
            if validate: QMessageBox.warning(self, "Error", "Steam AppID must be numeric."); return None
            d["steam_appid"] = ap
        else: d["steam_appid"] = int(ap) if ap else None
        profs = [x.strip() for x in self.ed_profs.text().split(",") if x.strip()]
        if validate:
            cp, perr = core.validate_profiles(profs)
            if cp is None: QMessageBox.warning(self, "Invalid Profiles", perr); return None
            d["profiles"] = cp
        elif profs: d["profiles"] = profs
        for key, edits in (("player_kbd_events", self.ed_pkbd), ("player_mouse_events", self.ed_pmouse)):
            mat, last = [], -1
            for s_i, le in enumerate(edits):
                evs, oke = self._parse_evdev_list(le.text(), f"{key}[P{s_i + 1}]", validate)
                if not oke and validate: return None
                row = evs or []; mat.append(row)
                if row: last = s_i
            if last >= 0: d[key] = mat[: last + 1]
            else: d.pop(key, None)
        for key, le in (("kbd_events", self.ed_kbd_legacy), ("mouse_events", self.ed_mouse_legacy)):
            evs, oke = self._parse_evdev_list(le.text(), key, validate)
            if not oke and validate: return None
            _opt(key, evs or [], [])
        env_out = {}
        for r in range(self.env_table.rowCount()):
            ki = self.env_table.item(r, 0); vi = self.env_table.item(r, 1)
            k = ki.text().strip() if ki else ""
            if k: env_out[k] = vi.text() if vi else ""
        d["env"] = env_out
        return d

    def _form_snapshot(self): return json.dumps(self._collect_form_dict(False, False), sort_keys=True, ensure_ascii=False)
    def _form_dirty_check(self): return bool(self._loaded_form) and self._form_snapshot() != self._loaded_form

    def save_current(self):
        if not self._slug: return
        if self.tabs.currentWidget() is self.json_tab and self._json_dirty:
            try:
                new_d = json.loads(self.json_edit.toPlainText())
                if not isinstance(new_d, dict): raise ValueError("Root JSON must be an object.")
                if "profiles" in new_d:
                    cp, perr = core.validate_profiles(new_d["profiles"]) if isinstance(new_d["profiles"], list) else (None, "'profiles' must be a list.")
                    if cp is None: raise ValueError(perr)
                    new_d["profiles"] = cp
            except Exception as e: QMessageBox.warning(self, "Invalid JSON", str(e)); return
        else:
            if self._json_dirty and QMessageBox.question(self, "Raw JSON Changes", "Overwrite unsaved Raw JSON edits?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) != QMessageBox.StandardButton.Yes: return
            new_d = self._collect_form_dict(True, True)
            if new_d is None: return
        need_add = (
            (str(new_d.get("goldberg_mode", "none")) != "none" and (new_d.get("goldberg_mode") != self._raw.get("goldberg_mode") or new_d.get("goldberg_variant") != self._raw.get("goldberg_variant")))
            or (str(new_d.get("eos_mode", "none")) == "dll" and self._raw.get("eos_mode", "none") != "dll")
            or (str(new_d.get("galaxy_mode", "none")) == "dll" and self._raw.get("galaxy_mode", "none") != "dll")
        )
        try: core.save_game_json(self._slug, new_d)
        except Exception as e: QMessageBox.critical(self, "Save Error", str(e)); return
        sg = self._slug; self.load_game(sg); self.gameSaved.emit(sg)
        if need_add: QMessageBox.information(self, "Extra Step", f"Run split-add {sg} to update overlay DLLs.")

    def _on_json_edited(self):
        if not self._loading_json: self._json_dirty = True

    def _sync_form_to_json(self):
        nd = self._collect_form_dict(True, True)
        if nd is None: return
        self._loading_json = True; self.json_edit.setPlainText(json.dumps(nd, indent=2, ensure_ascii=False)); self._loading_json = False; self._json_dirty = False

    def _pick_custom_proton(self):
        st = os.path.expanduser(self.cb_proton.currentText().strip())
        dp = QFileDialog.getExistingDirectory(self, "Select Proton Folder", st if os.path.isdir(st) else (core.RUNNERS_WINE_DIR if os.path.isdir(core.RUNNERS_WINE_DIR) else core.HOME), QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontUseNativeDialog)
        if dp: self.cb_proton.setEditText(dp)

    def has_unsaved_changes(self): return bool(self._slug and (self._json_dirty or self._form_dirty_check()))
