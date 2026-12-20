import json, os
from PySide6.QtCore import Signal
from PySide6.QtWidgets import (
    QCheckBox, QComboBox, QDoubleSpinBox, QFileDialog, QFormLayout, QFrame,
    QHBoxLayout, QHeaderView, QLabel, QLineEdit, QMessageBox, QPlainTextEdit,
    QPushButton, QScrollArea, QSpinBox, QTableWidget, QTableWidgetItem, QTabWidget,
    QVBoxLayout, QWidget
)
import core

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
        btn_reg = QPushButton("Refresh Shortcut"); btn_reg.clicked.connect(self._register_game)
        btn_upg = QPushButton("Upgrade"); btn_upg.clicked.connect(self._upgrade_game)
        btn_save = QPushButton("Save"); btn_save.setObjectName("PrimaryBtn"); btn_save.setFixedHeight(34)
        btn_save.clicked.connect(self.save_current)
        top.addWidget(lbl); top.addWidget(self.game_combo); top.addStretch(1)
        top.addWidget(btn_rl); top.addWidget(btn_reg); top.addWidget(btn_upg); top.addWidget(btn_save)
        v.addLayout(top)
        self.warn_lbl = QLabel(""); self.warn_lbl.setObjectName("PillWarn"); self.warn_lbl.setVisible(False)
        v.addWidget(self.warn_lbl)

        self.tabs = QTabWidget()
        self.tabs.addTab(self._build_display_tab(), "Display && Performance")
        self.tabs.addTab(self._build_runner_tab(), "Runner && Emulator")
        self.tabs.addTab(self._build_iso_tab(), "Isolation && Paths")
        self.tabs.addTab(self._build_env_tab(), "Environment (env)")
        self.tabs.addTab(self._build_json_tab(), "Raw JSON")
        v.addWidget(self.tabs, 1)

    def _wrap_form(self):
        sc = QScrollArea(); sc.setWidgetResizable(True); sc.setFrameShape(QFrame.Shape.NoFrame)
        w = QWidget(); fm = QFormLayout(w); fm.setContentsMargins(16, 14, 16, 14); fm.setSpacing(10)
        sc.setWidget(w)
        return sc, fm

    def _build_display_tab(self):
        sc, fm = self._wrap_form()
        self.ed_name = QLineEdit()
        self.sp_players = QSpinBox(); self.sp_players.setRange(1, 4)
        self.cb_vert = QCheckBox("Split 2P side-by-side by default (vertical_2p)")
        self.cb_single = QCheckBox("Force single-monitor split with dual monitors (single_monitor_split)")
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
        self.cb_hide_panels = QCheckBox("Auto-hide KDE panels while playing (hide_panels)")
        self.cb_cpu_aff = QCheckBox("Split CPU cores evenly per player (cpu_affinity=auto)")
        self.cb_exit_chord = QCheckBox("Hold Start+Select (2s) to stop game (exit_chord)")
        self.cb_exit_chord.setChecked(True)
        self.ed_audio = QLineEdit(); self.ed_audio.setPlaceholderText("e.g. left, right  or  null, null  (empty = default)")
        fm.addRow("Game Name:", self.ed_name)
        fm.addRow("Default Players:", self.sp_players)
        fm.addRow("", self.cb_vert)
        fm.addRow("", self.cb_single)
        fm.addRow("", self.cb_169)
        fm.addRow("Render Resolution:", rw)
        fm.addRow("Gamescope Scaler:", self.cb_scaler)
        fm.addRow("", self.cb_stretch_wide)
        fm.addRow("", self.cb_600p)
        fm.addRow("FPS Limit (0=off):", self.sp_fps)
        fm.addRow("MangoHud AF:", self.sp_af)
        fm.addRow("", self.cb_vkbasalt)
        fm.addRow("", self.cb_grab)
        fm.addRow("Launch Delay (s):", self.sp_pause)
        fm.addRow("3P Layout Mode:", self.cb_layout_mode)
        fm.addRow("Divider Gap (px):", self.sp_divider)
        fm.addRow("Per-Player Audio Sinks:", self.ed_audio)
        fm.addRow("", self.cb_hide_panels)
        fm.addRow("", self.cb_cpu_aff)
        fm.addRow("", self.cb_exit_chord)
        return sc

    def _build_runner_tab(self):
        sc, fm = self._wrap_form()
        self.cb_native = QCheckBox("Native Linux game (native)")
        self.cb_proton = QComboBox(); self.cb_proton.setEditable(True)
        self.ed_seed = QLineEdit()
        self.cb_wow64 = QCheckBox("PROTON_USE_WOW64=1 (wow64)")
        self.cb_sony = QCheckBox("PROTON_SONY_HIDRAW_XINPUT=1 (sony_xinput)")
        self.cb_hidraw = QComboBox(); self.cb_hidraw.addItems(["auto", "true", "false"])
        self.ed_appid = QLineEdit(); self.ed_appid.setPlaceholderText("e.g. 123456 (empty = none)")
        self.cb_gb_mode = QComboBox(); self.cb_gb_mode.addItems(["none", "dll", "steamclient"])
        self.cb_gb_var = QComboBox(); self.cb_gb_var.addItems(["experimental", "regular"])
        self.cb_eos = QComboBox(); self.cb_eos.addItems(["none", "dll"])
        self.cb_galaxy = QComboBox(); self.cb_galaxy.addItems(["none", "dll"])
        self.cb_srt = QComboBox(); self.cb_srt.addItems(["auto", "none", "scout", "soldier", "sniper", "4"])
        self.ed_umu = QLineEdit(); self.ed_umu.setPlaceholderText("Empty = auto")
        self.ed_verb = QLineEdit(); self.ed_verb.setPlaceholderText("waitforexitandrun")
        self.ed_args = QLineEdit(); self.ed_args.setPlaceholderText("e.g. -windowed -ResX={iw} -ResY={ih}")
        fm.addRow("", self.cb_native)
        prow = QHBoxLayout(); prow.setSpacing(6)
        prow.addWidget(self.cb_proton, 1)
        btn_pb = QPushButton("Browse..."); btn_pb.clicked.connect(self._pick_custom_proton)
        prow.addWidget(btn_pb)
        fm.addRow("Proton Version:", prow)
        fm.addRow("Seed Prefix:", self.ed_seed)
        fm.addRow("", self.cb_wow64)
        fm.addRow("", self.cb_sony)
        fm.addRow("Hidraw Mode:", self.cb_hidraw)
        fm.addRow("Steam AppID:", self.ed_appid)
        fm.addRow("Goldberg Mode:", self.cb_gb_mode)
        fm.addRow("Goldberg Variant:", self.cb_gb_var)
        fm.addRow("EOS Mode:", self.cb_eos)
        fm.addRow("GOG Galaxy Mode:", self.cb_galaxy)
        fm.addRow("Steam Linux Runtime:", self.cb_srt)
        fm.addRow("UMU GameID:", self.ed_umu)
        fm.addRow("Proton Verb:", self.ed_verb)
        fm.addRow("Game Arguments:", self.ed_args)
        return sc

    def _build_iso_tab(self):
        sc, fm = self._wrap_form()
        self.cb_netns = QCheckBox("Virtual LAN isolation (netns)")
        self.cb_net_backend = QComboBox(); self.cb_net_backend.addItems(["auto", "netns", "pasta", "none"])
        self.cb_backdrop = QCheckBox("Black backdrop curtain behind split windows (black_backdrop)")
        self.sp_wait_win = QSpinBox(); self.sp_wait_win.setRange(0, 60)
        self.ed_gptokeyb = QLineEdit(); self.ed_gptokeyb.setPlaceholderText("Optional gptokeyb .gptk config path")
        self.cb_iso_tmp = QCheckBox("Isolate /tmp (isolate_tmp)")
        self.cb_iso_dbus = QCheckBox("Isolate D-Bus session (isolate_dbus)")
        self.cb_exp_wl = QCheckBox("Expose Wayland socket (expose_wayland)")
        self.cb_iso_dev = QCheckBox("Minimal /dev isolation (isolate_dev)")
        self.cb_no_ovl = QCheckBox("Disable fuse-overlayfs (no_overlay)")
        self.ed_profs = QLineEdit(); self.ed_profs.setPlaceholderText("Player1, Player2, Player3, Player4")
        self.ed_exe = QLineEdit()
        self.ed_root = QLineEdit()
        self.ed_ro = QPlainTextEdit(); self.ed_ro.setFixedHeight(74); self.ed_ro.setPlaceholderText("One path per line (host_ro_binds)")
        self.ed_rw = QPlainTextEdit(); self.ed_rw.setFixedHeight(74); self.ed_rw.setPlaceholderText("One path per line (host_binds)")
        fm.addRow("", self.cb_netns)
        fm.addRow("Network Backend:", self.cb_net_backend)
        fm.addRow("", self.cb_backdrop)
        fm.addRow("Sequential Ready Wait (s):", self.sp_wait_win)
        fm.addRow("gptokeyb Profile:", self.ed_gptokeyb)
        fm.addRow("", self.cb_iso_tmp)
        fm.addRow("", self.cb_iso_dbus)
        fm.addRow("", self.cb_exp_wl)
        fm.addRow("", self.cb_iso_dev)
        fm.addRow("", self.cb_no_ovl)
        fm.addRow("Profiles (comma-separated):", self.ed_profs)
        fm.addRow("EXE (relative):", self.ed_exe)
        fm.addRow("Game Root Directory:", self.ed_root)
        fm.addRow("Read-Only Binds:", self.ed_ro)
        fm.addRow("Read-Write Binds:", self.ed_rw)
        return sc

    def _build_env_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        br = QHBoxLayout()
        ba = QPushButton("Add Row"); ba.clicked.connect(self._add_env_row)
        bd = QPushButton("Remove Selected"); bd.clicked.connect(self._del_env_row)
        br.addWidget(ba); br.addWidget(bd); br.addStretch(1); v.addLayout(br)
        self.env_table = QTableWidget(0, 2)
        self.env_table.setHorizontalHeaderLabels(["Key", "Value"])
        self.env_table.verticalHeader().setVisible(False)
        self.env_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.ResizeToContents)
        self.env_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        v.addWidget(self.env_table, 1)
        return w

    def _build_json_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        note = QLabel("Saving from this tab validates and writes Raw JSON directly (a backup is created first).")
        note.setObjectName("SubLbl"); note.setWordWrap(True); v.addWidget(note)
        jr = QHBoxLayout(); b_jf = QPushButton("Generate JSON from Form"); b_jf.clicked.connect(self._sync_form_to_json); jr.addWidget(b_jf); jr.addStretch(1); v.addLayout(jr)
        self.json_edit = QPlainTextEdit(); self.json_edit.textChanged.connect(self._on_json_edited); v.addWidget(self.json_edit, 1)
        return w

    def refresh_games(self, games, prefer_slug="", sessions=None):
        self._sessions = sessions or {}
        cur = prefer_slug or self._slug
        keep_dirty = bool(self._slug and cur == self._slug and (self._json_dirty or self._form_dirty_check()))
        self.game_combo.blockSignals(True)
        self.game_combo.clear()
        for g in games:
            sg = g["_slug"]
            self.game_combo.addItem(str(g.get("name", sg)) + " (" + sg + ")", sg)
        idx = self.game_combo.findData(cur)
        if idx < 0 and self.game_combo.count() > 0: idx = 0
        if idx >= 0: self.game_combo.setCurrentIndex(idx)
        self.game_combo.blockSignals(False)
        cur_proton = self.cb_proton.currentText()
        self.cb_proton.clear()
        self.cb_proton.addItems(core.list_proton_runners())
        if keep_dirty: self.cb_proton.setEditText(cur_proton)
        elif idx >= 0: self.load_game(self.game_combo.currentData())

    def set_sessions(self, sessions):
        self._sessions = sessions or {}
        self._update_warn()

    def _update_warn(self):
        info = self._sessions.get(self._slug)
        live = bool(info and (info["pids"] > 0 or info["mounts"] > 0))
        self.warn_lbl.setVisible(live)
        if live: self.warn_lbl.setText("Warning: This game is currently running. Changes take effect on next launch.")

    def _on_combo_changed(self):
        sg = self.game_combo.currentData()
        if not sg or sg == self._slug: return
        if self._slug and (self._json_dirty or self._form_dirty_check()):
            ans = QMessageBox.question(self, "Unsaved Changes", "Discard unsaved changes for " + self._slug + "?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No)
            if ans != QMessageBox.StandardButton.Yes:
                old_i = self.game_combo.findData(self._slug)
                if old_i >= 0: self.game_combo.blockSignals(True); self.game_combo.setCurrentIndex(old_i); self.game_combo.blockSignals(False)
                return
        self.load_game(sg)

    def load_game(self, slug):
        if not slug: return
        p = os.path.join(core.GAMES_DIR, slug + ".json")
        if not os.path.isfile(p): return
        try:
            with open(p, encoding="utf-8") as _f:
                d = json.load(_f)
            if not isinstance(d, dict):
                raise ValueError("Root JSON must be an object (dict).")
        except Exception as e:
            QMessageBox.warning(self, "JSON Error", str(e)); return
        self._slug = slug; self._raw = dict(d)
        idx = self.game_combo.findData(slug)
        if idx >= 0 and self.game_combo.currentIndex() != idx:
            self.game_combo.blockSignals(True); self.game_combo.setCurrentIndex(idx); self.game_combo.blockSignals(False)
        self.ed_name.setText(str(d.get("name", slug)))
        self.sp_players.setValue(core.safe_int(d.get("players"), 2, 1, 4))
        self.cb_vert.setChecked(bool(d.get("vertical_2p", True)))
        self.cb_single.setChecked(bool(d.get("single_monitor_split", False)))
        self.cb_169.setChecked(bool(d.get("force_16_9", False)))
        self.sp_rw.setValue(core.safe_int(d.get("render_w"), 1280, 320, 7680))
        self.sp_rh.setValue(core.safe_int(d.get("render_h"), 720, 240, 4320))
        sc_v = str(d.get("scaler", ""))
        if self.cb_scaler.findText(sc_v) < 0: self.cb_scaler.addItem(sc_v)
        self.cb_scaler.setCurrentText(sc_v)
        self.cb_stretch_wide.setChecked(bool(d.get("stretch_wide", False)))
        self.cb_600p.setChecked(bool(d.get("lowres_600p", False)))
        self.sp_fps.setValue(core.safe_int(d.get("fps_limit"), 60, 0, 360))
        self.sp_af.setValue(core.safe_int(d.get("mangohud_af"), 16, 0, 16))
        self.cb_vkbasalt.setChecked(bool(d.get("vkbasalt", True)))
        self.cb_grab.setChecked(bool(d.get("grab_cursor", False)))
        self.sp_pause.setValue(core.safe_float(d.get("pause_between_starts"), 1.0, 0.0, 15.0))
        _lm = str(d.get("layout_mode", "auto") or "auto").lower()
        self.cb_layout_mode.setCurrentText(_lm if _lm in ("auto", "3x1", "1x3") else "auto")
        self.sp_divider.setValue(core.safe_int(d.get("divider_px", 0), 0, 0, 16))
        self.cb_hide_panels.setChecked(bool(d.get("hide_panels", False)))
        self.cb_cpu_aff.setChecked(str(d.get("cpu_affinity", "")) == "auto")
        self.cb_exit_chord.setChecked(bool(d.get("exit_chord", True)))
        _as = d.get("audio_sinks") if isinstance(d.get("audio_sinks"), list) else []
        self.ed_audio.setText(", ".join(str(x) for x in _as))
        self.cb_native.setChecked(bool(d.get("native", False)))
        self.cb_proton.setEditText(str(d.get("proton", "")))
        self.ed_seed.setText(str(d.get("seed_prefix", "")))
        self.cb_wow64.setChecked(bool(d.get("wow64", True)))
        self.cb_sony.setChecked(bool(d.get("sony_xinput", True)))
        hr = d.get("hidraw", "auto")
        self.cb_hidraw.setCurrentText("true" if hr is True else ("false" if hr is False else "auto"))
        ap = d.get("steam_appid")
        self.ed_appid.setText("" if ap is None else str(ap))
        self.cb_gb_mode.setCurrentText(str(d.get("goldberg_mode", "none")))
        self.cb_gb_var.setCurrentText(str(d.get("goldberg_variant", "experimental")))
        self.cb_eos.setCurrentText(str(d.get("eos_mode", "none")))
        self.cb_galaxy.setCurrentText(str(d.get("galaxy_mode", "none")))
        srt_v = str(d.get("steam_runtime", "auto")).lower()
        self.cb_srt.setCurrentText(srt_v if self.cb_srt.findText(srt_v) >= 0 else "auto")
        self.ed_umu.setText(str(d.get("umu_gameid", "")))
        self.ed_verb.setText(str(d.get("proton_verb", "")))
        self.ed_args.setText(str(d.get("args", "")))
        self.cb_netns.setChecked(bool(d.get("netns", False)))
        _nb = str(d.get("net_backend", "auto") or "auto").lower()
        self.cb_net_backend.setCurrentText(_nb if _nb in ("auto", "netns", "pasta", "none") else "auto")
        self.cb_backdrop.setChecked(bool(d.get("black_backdrop", False)))
        self.sp_wait_win.setValue(core.safe_int(d.get("wait_for_window_sec", 0), 0, 0, 60))
        self.ed_gptokeyb.setText(str(d.get("gptokeyb_profile", "") or ""))
        self.cb_iso_tmp.setChecked(bool(d.get("isolate_tmp", False)))
        self.cb_iso_dbus.setChecked(bool(d.get("isolate_dbus", False)))
        self.cb_exp_wl.setChecked(bool(d.get("expose_wayland", False)))
        self.cb_iso_dev.setChecked(bool(d.get("isolate_dev", False)))
        self.cb_no_ovl.setChecked(bool(d.get("no_overlay", False)))
        _pr = d.get("profiles") if isinstance(d.get("profiles"), list) else ["Player1", "Player2", "Player3", "Player4"]
        self.ed_profs.setText(", ".join(str(x) for x in _pr))
        self.ed_exe.setText(str(d.get("exe", "")))
        self.ed_root.setText(str(d.get("gameroot", "")))
        self.ed_ro.setPlainText(chr(10).join(str(x) for x in d.get("host_ro_binds", [])))
        self.ed_rw.setPlainText(chr(10).join(str(x) for x in d.get("host_binds", [])))
        env_d = d.get("env", {}) if isinstance(d.get("env"), dict) else {}
        self.env_table.setRowCount(0)
        for k, val in env_d.items():
            r = self.env_table.rowCount(); self.env_table.insertRow(r)
            self.env_table.setItem(r, 0, QTableWidgetItem(str(k)))
            self.env_table.setItem(r, 1, QTableWidgetItem(str(val)))
        self._loading_json = True
        self.json_edit.setPlainText(json.dumps(d, indent=2, ensure_ascii=False))
        self._loading_json = False
        self._json_dirty = False
        self._loaded_form = self._form_snapshot()
        self._update_warn()

    def _add_env_row(self):
        r = self.env_table.rowCount(); self.env_table.insertRow(r)
        k_it = QTableWidgetItem("")
        self.env_table.setItem(r, 0, k_it)
        self.env_table.setItem(r, 1, QTableWidgetItem(""))
        self.env_table.editItem(k_it)

    def _del_env_row(self):
        r = self.env_table.currentRow()
        if r >= 0: self.env_table.removeRow(r)

    def _collect_form_dict(self, validate=True, clear_focus=True):
        if clear_focus: self.env_table.clearFocus()
        new_d = dict(self._raw)
        new_d["name"] = self.ed_name.text().strip() or self._slug
        new_d["players"] = self.sp_players.value()
        new_d["vertical_2p"] = self.cb_vert.isChecked()
        new_d["single_monitor_split"] = self.cb_single.isChecked()
        new_d["force_16_9"] = self.cb_169.isChecked()
        new_d["render_w"] = self.sp_rw.value()
        new_d["render_h"] = self.sp_rh.value()
        sc_v = self.cb_scaler.currentText().strip()
        if sc_v: new_d["scaler"] = sc_v
        else: new_d.pop("scaler", None)
        new_d["stretch_wide"] = self.cb_stretch_wide.isChecked()
        new_d["lowres_600p"] = self.cb_600p.isChecked()
        new_d["fps_limit"] = self.sp_fps.value()
        new_d["mangohud_af"] = self.sp_af.value()
        new_d["vkbasalt"] = self.cb_vkbasalt.isChecked()
        new_d["grab_cursor"] = self.cb_grab.isChecked()
        new_d["pause_between_starts"] = self.sp_pause.value()
        _lm_s = self.cb_layout_mode.currentText()
        if _lm_s != "auto": new_d["layout_mode"] = _lm_s
        else: new_d.pop("layout_mode", None)
        if self.sp_divider.value() > 0: new_d["divider_px"] = self.sp_divider.value()
        else: new_d.pop("divider_px", None)
        if self.cb_hide_panels.isChecked(): new_d["hide_panels"] = True
        else: new_d.pop("hide_panels", None)
        if self.cb_cpu_aff.isChecked(): new_d["cpu_affinity"] = "auto"
        else: new_d.pop("cpu_affinity", None)
        if not self.cb_exit_chord.isChecked(): new_d["exit_chord"] = False
        else: new_d.pop("exit_chord", None)
        _aud = [x.strip() for x in self.ed_audio.text().split(",") if x.strip()]
        if _aud: new_d["audio_sinks"] = _aud
        else: new_d.pop("audio_sinks", None)
        new_d["native"] = self.cb_native.isChecked()
        new_d["proton"] = self.cb_proton.currentText().strip()
        new_d["seed_prefix"] = self.ed_seed.text().strip()
        new_d["wow64"] = self.cb_wow64.isChecked()
        new_d["sony_xinput"] = self.cb_sony.isChecked()
        hv = self.cb_hidraw.currentText()
        if hv == "true": new_d["hidraw"] = True
        elif hv == "false": new_d["hidraw"] = False
        else: new_d.pop("hidraw", None)
        ap_s = self.ed_appid.text().strip()
        if ap_s and not ap_s.isdigit():
            if validate: QMessageBox.warning(self, "Error", "Steam AppID must be numeric."); return None
            new_d["steam_appid"] = ap_s
        else: new_d["steam_appid"] = int(ap_s) if ap_s else None
        new_d["goldberg_mode"] = self.cb_gb_mode.currentText()
        new_d["goldberg_variant"] = self.cb_gb_var.currentText()
        new_d["eos_mode"] = self.cb_eos.currentText()
        _gx = self.cb_galaxy.currentText()
        if _gx != "none": new_d["galaxy_mode"] = _gx
        else: new_d.pop("galaxy_mode", None)
        new_d["steam_runtime"] = self.cb_srt.currentText()
        umu_s = self.ed_umu.text().strip()
        if umu_s: new_d["umu_gameid"] = umu_s
        else: new_d.pop("umu_gameid", None)
        vb_s = self.ed_verb.text().strip()
        if vb_s: new_d["proton_verb"] = vb_s
        else: new_d.pop("proton_verb", None)
        new_d["args"] = self.ed_args.text().strip()
        new_d["netns"] = self.cb_netns.isChecked()
        _nb_s = self.cb_net_backend.currentText()
        if _nb_s != "auto": new_d["net_backend"] = _nb_s
        else: new_d.pop("net_backend", None)
        if self.cb_backdrop.isChecked(): new_d["black_backdrop"] = True
        else: new_d.pop("black_backdrop", None)
        if self.sp_wait_win.value() > 0: new_d["wait_for_window_sec"] = self.sp_wait_win.value()
        else: new_d.pop("wait_for_window_sec", None)
        _gk = self.ed_gptokeyb.text().strip()
        if _gk: new_d["gptokeyb_profile"] = _gk
        else: new_d.pop("gptokeyb_profile", None)
        new_d["isolate_tmp"] = self.cb_iso_tmp.isChecked()
        new_d["isolate_dbus"] = self.cb_iso_dbus.isChecked()
        new_d["expose_wayland"] = self.cb_exp_wl.isChecked()
        new_d["isolate_dev"] = self.cb_iso_dev.isChecked()
        new_d["no_overlay"] = self.cb_no_ovl.isChecked()
        profs = [x.strip() for x in self.ed_profs.text().split(",") if x.strip()]
        if validate:
            _cp, _perr = core.validate_profiles(profs)
            if _cp is None:
                QMessageBox.warning(self, "Invalid Profiles", _perr); return None
            new_d["profiles"] = _cp
        elif profs:
            new_d["profiles"] = profs
        new_d["exe"] = self.ed_exe.text().strip()
        new_d["gameroot"] = self.ed_root.text().strip()
        ro = [x.strip() for x in self.ed_ro.toPlainText().splitlines() if x.strip()]
        rw = [x.strip() for x in self.ed_rw.toPlainText().splitlines() if x.strip()]
        if ro: new_d["host_ro_binds"] = ro
        else: new_d.pop("host_ro_binds", None)
        if rw: new_d["host_binds"] = rw
        else: new_d.pop("host_binds", None)
        env_out = {}
        for r in range(self.env_table.rowCount()):
            ki = self.env_table.item(r, 0); vi = self.env_table.item(r, 1)
            k = ki.text().strip() if ki else ""
            if k: env_out[k] = vi.text() if vi else ""
        new_d["env"] = env_out
        return new_d

    def _form_snapshot(self):
        return json.dumps(self._collect_form_dict(validate=False, clear_focus=False), sort_keys=True, ensure_ascii=False)

    def _form_dirty_check(self):
        return bool(self._loaded_form) and self._form_snapshot() != self._loaded_form

    def save_current(self):
        if not self._slug: return
        if self.tabs.currentIndex() == 4 and self._json_dirty:
            try:
                new_d = json.loads(self.json_edit.toPlainText())
                if not isinstance(new_d, dict): raise ValueError("Root JSON must be an object (dict).")
                if "profiles" in new_d:
                    if not isinstance(new_d["profiles"], list):
                        raise ValueError("'profiles' must be a list of profile names.")
                    _cp, _perr = core.validate_profiles(new_d["profiles"])
                    if _cp is None:
                        raise ValueError(_perr)
                    new_d["profiles"] = _cp
            except Exception as e:
                QMessageBox.warning(self, "Invalid JSON", str(e)); return
        else:
            if self._json_dirty:
                ans = QMessageBox.question(self, "Raw JSON Changes", "You have unsaved changes in the Raw JSON tab. Overwrite them with form values?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No)
                if ans != QMessageBox.StandardButton.Yes: return
            new_d = self._collect_form_dict(validate=True, clear_focus=True)
            if new_d is None: return
        prev_gb = str(self._raw.get("goldberg_mode", "none")); prev_eos = str(self._raw.get("eos_mode", "none"))
        prev_gv = str(self._raw.get("goldberg_variant", "experimental")); cur_gb = str(new_d.get("goldberg_mode", "none")); cur_gv = str(new_d.get("goldberg_variant", "experimental"))
        need_add = (cur_gb != "none" and (cur_gb != prev_gb or cur_gv != prev_gv)) or (str(new_d.get("eos_mode", "none")) == "dll" and prev_eos != "dll")
        try:
            core.save_game_json(self._slug, new_d)
        except Exception as e:
            QMessageBox.critical(self, "Save Error", str(e)); return
        sg = self._slug
        self.load_game(sg)
        self.gameSaved.emit(sg)
        if need_add:
            QMessageBox.information(self, "Extra Step Required", "Goldberg/EOS mode changed. Run split-add " + sg + " from the Add Game tab or terminal to generate DLL and overlay files.")
    def _register_game(self):
        if self._slug: self.runActionRequested.emit("split-register: " + self._slug, [os.path.join(core.BIN_DIR, "split-register"), self._slug], True)

    def _upgrade_game(self):
        if self._slug: self.runActionRequested.emit("split-upgrade: " + self._slug, [os.path.join(core.BIN_DIR, "split-upgrade"), self._slug, "--no-context"], True)

    def _on_json_edited(self):
        if not self._loading_json: self._json_dirty = True

    def _sync_form_to_json(self):
        new_d = self._collect_form_dict(validate=True, clear_focus=True)
        if new_d is None: return
        self._loading_json = True
        self.json_edit.setPlainText(json.dumps(new_d, indent=2, ensure_ascii=False))
        self._loading_json = False; self._json_dirty = False

    def _pick_custom_proton(self):
        start = os.path.expanduser(self.cb_proton.currentText().strip())
        if not os.path.isdir(start):
            start = core.RUNNERS_WINE_DIR if os.path.isdir(core.RUNNERS_WINE_DIR) else core.HOME
        dp = QFileDialog.getExistingDirectory(self, "Select Custom Proton Folder", start, QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontUseNativeDialog)
        if dp:
            self.cb_proton.setEditText(dp)
            if not os.path.isfile(os.path.join(dp, "proton")) and not os.path.isfile(os.path.join(dp, "bin", "wine")):
                QMessageBox.warning(self, "Check Proton Folder", "No 'proton' or 'bin/wine' found in the selected folder. Make sure this is a valid Proton/Wine directory.")

    def has_unsaved_changes(self):
        return bool(self._slug and (self._json_dirty or self._form_dirty_check()))
