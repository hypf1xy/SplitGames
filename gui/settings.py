from typing import Any
import copy, os, re
from PySide6.QtCore import QUrl, Signal
from PySide6.QtGui import QDesktopServices
from PySide6.QtWidgets import (
    QCheckBox, QComboBox, QDoubleSpinBox, QFileDialog, QFormLayout, QFrame,
    QHBoxLayout, QHeaderView, QLabel, QLineEdit, QMessageBox, QPushButton,
    QScrollArea, QSpinBox, QTableWidget, QTableWidgetItem, QTabWidget,
    QVBoxLayout, QWidget,
)
import core

_SC_RE = re.compile(r"^[A-Za-z0-9+_-]+$")
_HEX_RE = re.compile(r"^#[0-9A-Fa-f]{6}$")


class GlobalSettingsPage(QWidget):
    settingsSaved = Signal(dict)

    def __init__(self, ui_cfg, parent=None):
        super().__init__(parent)
        self._cfg = copy.deepcopy(ui_cfg or core.DEFAULT_UI_CFG)
        self._baseline: dict[str, Any] = {}
        self._build_ui()
        self.load_cfg(self._cfg)

    def _build_ui(self):
        v = QVBoxLayout(self); v.setContentsMargins(16, 14, 16, 12); v.setSpacing(10)
        top = QHBoxLayout(); top.setSpacing(8)
        lbl = QLabel("Global Settings"); lbl.setObjectName("TitleLbl")
        b_op = QPushButton("Open ui.json"); b_op.clicked.connect(self._open_ui_json)
        b_df = QPushButton("Factory Defaults"); b_df.clicked.connect(self._load_factory_defaults)
        b_sv = QPushButton("Save"); b_sv.setObjectName("PrimaryBtn"); b_sv.setFixedHeight(34); b_sv.clicked.connect(self.save_current)
        top.addWidget(lbl); top.addStretch(1); top.addWidget(b_op); top.addWidget(b_df); top.addWidget(b_sv); v.addLayout(top)
        note = QLabel("Saved in ~/.config/split-gui/ui.json. Defaults apply only to newly added games and never alter existing saves.")
        note.setObjectName("SubLbl"); note.setWordWrap(True); v.addWidget(note)
        self.tabs = QTabWidget()
        self.tabs.addTab(self._build_defaults_tab(), "New Game Defaults")
        self.tabs.addTab(self._build_app_tab(), "App, Theme && Hotkeys")
        self.tabs.addTab(self._build_env_tab(), "Global Env")
        v.addWidget(self.tabs, 1)

    def _wrap_form(self):
        sc = QScrollArea(); sc.setWidgetResizable(True); sc.setFrameShape(QFrame.Shape.NoFrame)
        w = QWidget(); fm = QFormLayout(w); fm.setContentsMargins(16, 14, 16, 14); fm.setSpacing(9)
        sc.setWidget(w); return sc, fm

    def _build_defaults_tab(self):
        sc, fm = self._wrap_form()
        self.ed_profs = QLineEdit(); self.ed_profs.setPlaceholderText("Player1, Player2, Player3, Player4")
        self.cb_proton = QComboBox(); self.cb_proton.setEditable(True)
        if (le := self.cb_proton.lineEdit()) is not None: le.setPlaceholderText("Empty = Lutris runners/wine.yml")
        prow = QHBoxLayout(); prow.setSpacing(6); prow.addWidget(self.cb_proton, 1)
        b_pb = QPushButton("Browse..."); b_pb.clicked.connect(self._pick_custom_proton)
        b_pr = QPushButton("Reset"); b_pr.clicked.connect(lambda: self.cb_proton.setEditText("Proton-GE Latest"))
        prow.addWidget(b_pb); prow.addWidget(b_pr)
        self.sp_players = QSpinBox(); self.sp_players.setRange(1, 4)
        self.cb_vert = QCheckBox("Split 2P side-by-side (vertical_2p)")
        self.cb_single = QCheckBox("Force single-monitor split (single_monitor_split)")
        self.cb_169 = QCheckBox("Force 16:9 aspect (force_16_9)")
        rw = QHBoxLayout(); rw.setSpacing(6)
        self.sp_rw = QSpinBox(); self.sp_rw.setRange(320, 7680)
        self.sp_rh = QSpinBox(); self.sp_rh.setRange(240, 4320)
        rw.addWidget(self.sp_rw); rw.addWidget(QLabel("x")); rw.addWidget(self.sp_rh); rw.addStretch(1)
        self.cb_scaler = QComboBox(); self.cb_scaler.addItems(["", "fit", "stretch", "fill", "integer"])
        self.cb_stretch_wide = QCheckBox("Stretch ultrawide panels (stretch_wide)")
        self.cb_600p = QCheckBox("Render sub-600p windows at 600p (lowres_600p)")
        self.sp_fps = QSpinBox(); self.sp_fps.setRange(0, 360)
        self.sp_af = QSpinBox(); self.sp_af.setRange(0, 16)
        self.cb_vkbasalt = QComboBox(); self.cb_vkbasalt.addItems(["auto", "true", "false"])
        self.cb_grab = QCheckBox("Grab mouse cursor (grab_cursor)")
        self.sp_pause = QDoubleSpinBox(); self.sp_pause.setRange(0.0, 15.0); self.sp_pause.setSingleStep(0.25)
        self.cb_auto_reg = QCheckBox("Auto-register shortcuts on split-add")
        self.cb_layout_mode = QComboBox(); self.cb_layout_mode.addItems(["auto", "3x1", "1x3"])
        self.sp_divider = QSpinBox(); self.sp_divider.setRange(0, 16)
        self.ed_bcolor = QLineEdit(); self.ed_bcolor.setPlaceholderText("#000000")
        self.cb_hide_panels = QCheckBox("Auto-hide KDE panels (hide_panels)")
        self.cb_cpu_aff = QCheckBox("Split CPU cores per player (cpu_affinity=auto)")
        self.cb_exit_chord = QCheckBox("Enable Start+Select exit chord")
        self.cb_backdrop = QCheckBox("Black backdrop / border curtain (black_backdrop)")
        self.cb_wm = QComboBox(); self.cb_wm.addItems(["auto", "kwin", "hyprland", "niri"])
        self.cb_wow64 = QComboBox(); self.cb_wow64.addItems(["auto", "true", "false"])
        self.cb_sony = QCheckBox("PROTON_SONY_HIDRAW_XINPUT=1 (sony_xinput)")
        self.cb_hidraw = QComboBox(); self.cb_hidraw.addItems(["auto", "true", "false"])
        self.cb_gb_mode = QComboBox(); self.cb_gb_mode.addItems(["auto", "dll", "steamclient", "none"])
        self.cb_gb_win = QComboBox(); self.cb_gb_win.addItems(["experimental", "regular"])
        self.cb_gb_lin = QComboBox(); self.cb_gb_lin.addItems(["regular", "experimental"])
        self.cb_eos = QComboBox(); self.cb_eos.addItems(["auto", "dll", "none"])
        self.cb_galaxy = QComboBox(); self.cb_galaxy.addItems(["auto", "dll", "none"])
        self.cb_netns = QComboBox(); self.cb_netns.addItems(["auto", "true", "false"])
        self.cb_net_backend = QComboBox(); self.cb_net_backend.addItems(["auto", "netns", "pasta", "none"])
        self.cb_ovl_mode = QComboBox(); self.cb_ovl_mode.addItems(["auto", "true", "false"])
        self.cb_srt = QComboBox(); self.cb_srt.addItems(["auto", "none", "scout", "soldier", "sniper", "4"])
        self.cb_iso_tmp = QCheckBox("Isolate /tmp (isolate_tmp)")
        self.cb_iso_dbus = QCheckBox("Isolate D-Bus (isolate_dbus)")
        self.cb_exp_wl = QCheckBox("Expose Wayland (expose_wayland)")
        self.cb_iso_dev = QCheckBox("Minimal /dev (isolate_dev)")
        for lbl_f, wf in (
            ("Default Profiles:", self.ed_profs), ("Default Proton:", prow), ("Default Players:", self.sp_players),
            ("", self.cb_vert), ("", self.cb_single), ("", self.cb_169), ("Render Res:", rw), ("Scaler:", self.cb_scaler),
            ("", self.cb_stretch_wide), ("", self.cb_600p), ("FPS Limit:", self.sp_fps), ("MangoHud AF:", self.sp_af),
            ("vkBasalt:", self.cb_vkbasalt), ("", self.cb_grab), ("Launch Delay (s):", self.sp_pause),
            ("", self.cb_auto_reg), ("3P Layout Mode:", self.cb_layout_mode), ("Divider Gap (px):", self.sp_divider),
            ("Border Color:", self.ed_bcolor), ("", self.cb_hide_panels), ("", self.cb_cpu_aff), ("", self.cb_exit_chord),
            ("", self.cb_backdrop), ("WM Backend:", self.cb_wm), ("WOW64:", self.cb_wow64), ("", self.cb_sony),
            ("Hidraw:", self.cb_hidraw), ("Goldberg Mode:", self.cb_gb_mode), ("Goldberg Win Var:", self.cb_gb_win),
            ("Goldberg Linux Var:", self.cb_gb_lin), ("EOS Mode:", self.cb_eos), ("Galaxy Mode:", self.cb_galaxy),
            ("Virtual LAN (netns):", self.cb_netns), ("Net Backend:", self.cb_net_backend), ("Disable Overlay:", self.cb_ovl_mode),
            ("Steam Runtime:", self.cb_srt), ("", self.cb_iso_tmp), ("", self.cb_iso_dbus), ("", self.cb_exp_wl), ("", self.cb_iso_dev),
        ):
            fm.addRow(lbl_f, wf)
        return sc

    def _build_app_tab(self):
        sc, fm = self._wrap_form()
        ws = QHBoxLayout(); ws.setSpacing(6)
        self.sp_win_w = QSpinBox(); self.sp_win_w.setRange(1020, 7680)
        self.sp_win_h = QSpinBox(); self.sp_win_h.setRange(660, 4320)
        ws.addWidget(self.sp_win_w); ws.addWidget(QLabel("x")); ws.addWidget(self.sp_win_h); ws.addStretch(1)
        self.cb_theme = QComboBox(); self.cb_theme.addItems(["midnight", "graphite", "emerald"])
        self.ed_recipe_url = QLineEdit(); self.ed_recipe_url.setPlaceholderText("Optional https://.../index.json")
        self.ed_emerg = QLineEdit(); self.ed_emerg.setPlaceholderText("Meta+Shift+Escape")
        b_em = QPushButton("Update split-stop.desktop"); b_em.clicked.connect(self._apply_emergency_shortcut)
        emr = QHBoxLayout(); emr.setSpacing(6); emr.addWidget(self.ed_emerg, 1); emr.addWidget(b_em)
        self.cb_hide_launch = QCheckBox("Hide to tray on launch")
        self.cb_tray_close = QCheckBox("Minimize to tray on close")
        self.cb_log_open = QCheckBox("Open log drawer on startup")
        self.cb_pad_nav = QCheckBox("Enable gamepad UI navigation")
        self.cb_def_gs = QCheckBox("Check 'Use gamescope' by default")
        self.cb_warn_unsaved = QCheckBox("Warn on unsaved edits when switching pages")
        self.sp_prune = QSpinBox(); self.sp_prune.setRange(0, 50)
        hk = QLabel("In-app hotkeys: Ctrl+L Launch | Ctrl+K Stop | Ctrl+T Swap Screens | Ctrl+R Refresh"); hk.setObjectName("SubLbl")
        for lbl_f, wf in (
            ("Window Size:", ws), ("UI Theme:", self.cb_theme), ("Recipe Index URL:", self.ed_recipe_url),
            ("Emergency Stop Key:", emr), ("", self.cb_hide_launch), ("", self.cb_tray_close), ("", self.cb_log_open),
            ("", self.cb_pad_nav), ("", self.cb_def_gs), ("", self.cb_warn_unsaved), ("Backups to Keep:", self.sp_prune), ("", hk),
        ):
            fm.addRow(lbl_f, wf)
        return sc

    def _build_env_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        note = QLabel("Default env injected by split-add into newly created games."); note.setObjectName("SubLbl"); v.addWidget(note)
        br = QHBoxLayout()
        ba = QPushButton("Add Row"); ba.clicked.connect(self._add_env_row)
        bd = QPushButton("Remove Selected"); bd.clicked.connect(self._del_env_row)
        br.addWidget(ba); br.addWidget(bd); br.addStretch(1); v.addLayout(br)
        self.env_table = QTableWidget(0, 2); self.env_table.setHorizontalHeaderLabels(["Key", "Value"])
        self.env_table.verticalHeader().setVisible(False)
        self.env_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.ResizeToContents)
        self.env_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        v.addWidget(self.env_table, 1); return w

    def _apply_emergency_shortcut(self):
        sc = self.ed_emerg.text().strip()
        if not sc or not _SC_RE.match(sc):
            QMessageBox.warning(self, "Invalid Shortcut", "Use e.g. Meta+Shift+Escape."); return
        dp = os.path.join(core.HOME, ".local/share/applications/split-stop.desktop")
        if not os.path.isfile(dp):
            QMessageBox.information(self, "Missing File", f"{dp} not found."); return
        lines = open(dp, encoding="utf-8").read().splitlines()
        out, done = [], False
        for ln in lines:
            if ln.startswith("X-KDE-Shortcuts="):
                out.append(f"X-KDE-Shortcuts={sc}"); done = True
            else:
                out.append(ln)
        if not done: out.append(f"X-KDE-Shortcuts={sc}")
        open(dp, "w", encoding="utf-8").write("\n".join(out) + "\n")
        QMessageBox.information(self, "Updated", f"Updated {dp}. Reload KDE shortcuts to apply.")

    def refresh_runners(self):
        cur = self.cb_proton.currentText(); self.cb_proton.clear(); self.cb_proton.addItems(core.list_proton_runners()); self.cb_proton.setEditText(cur)

    def _env_rows(self):
        rows = []
        for r in range(self.env_table.rowCount()):
            ki = self.env_table.item(r, 0); vi = self.env_table.item(r, 1)
            k, val = (ki.text().strip() if ki else ""), (vi.text() if vi else "")
            if k or val: rows.append((k, val))
        return rows

    def _form_state(self):
        return {
            "width": self.sp_win_w.value(), "height": self.sp_win_h.value(), "ui_theme": self.cb_theme.currentText(),
            "recipe_index_url": self.ed_recipe_url.text().strip(), "emergency_shortcut": self.ed_emerg.text().strip(),
            "hide_on_launch": self.cb_hide_launch.isChecked(), "minimize_on_close": self.cb_tray_close.isChecked(),
            "log_open": self.cb_log_open.isChecked(), "pad_nav": self.cb_pad_nav.isChecked(),
            "default_use_gamescope": self.cb_def_gs.isChecked(), "prune_backups_keep": self.sp_prune.value(),
            "warn_unsaved_nav": self.cb_warn_unsaved.isChecked(), "default_profiles": self.ed_profs.text().strip(),
            "default_proton": self.cb_proton.currentText().strip(), "default_players": self.sp_players.value(),
            "default_vertical_2p": self.cb_vert.isChecked(), "default_single_monitor_split": self.cb_single.isChecked(),
            "default_force_16_9": self.cb_169.isChecked(), "default_render_w": self.sp_rw.value(), "default_render_h": self.sp_rh.value(),
            "default_scaler": self.cb_scaler.currentText().strip(), "default_stretch_wide": self.cb_stretch_wide.isChecked(),
            "default_lowres_600p": self.cb_600p.isChecked(), "default_fps_limit": self.sp_fps.value(),
            "default_mangohud_af": self.sp_af.value(), "default_vkbasalt": self.cb_vkbasalt.currentText(),
            "default_grab_cursor": self.cb_grab.isChecked(), "default_pause_between_starts": self.sp_pause.value(),
            "default_auto_register": self.cb_auto_reg.isChecked(), "default_layout_mode": self.cb_layout_mode.currentText(),
            "default_divider_px": self.sp_divider.value(), "default_border_color": self.ed_bcolor.text().strip(),
            "default_hide_panels": self.cb_hide_panels.isChecked(), "default_cpu_affinity": "auto" if self.cb_cpu_aff.isChecked() else "",
            "default_exit_chord": self.cb_exit_chord.isChecked(), "default_black_backdrop": self.cb_backdrop.isChecked(),
            "default_wm_backend": self.cb_wm.currentText(), "default_wow64": self.cb_wow64.currentText(),
            "default_sony_xinput": self.cb_sony.isChecked(), "default_hidraw": self.cb_hidraw.currentText(),
            "default_goldberg_mode": self.cb_gb_mode.currentText(), "default_goldberg_variant_win": self.cb_gb_win.currentText(),
            "default_goldberg_variant_linux": self.cb_gb_lin.currentText(), "default_eos_mode": self.cb_eos.currentText(),
            "default_galaxy_mode": self.cb_galaxy.currentText(), "default_netns_mode": self.cb_netns.currentText(),
            "default_net_backend": self.cb_net_backend.currentText(), "default_no_overlay_mode": self.cb_ovl_mode.currentText(),
            "default_steam_runtime": self.cb_srt.currentText(), "default_isolate_tmp": self.cb_iso_tmp.isChecked(),
            "default_isolate_dbus": self.cb_iso_dbus.isChecked(), "default_expose_wayland": self.cb_exp_wl.isChecked(),
            "default_isolate_dev": self.cb_iso_dev.isChecked(), "default_env": self._env_rows(),
        }

    def has_unsaved_changes(self):
        return bool(self._baseline) and self._form_state() != self._baseline

    def sync_runtime_fields(self, ui_cfg):
        if not isinstance(ui_cfg, dict) or self.has_unsaved_changes(): return
        w = core.safe_int(ui_cfg.get("width"), self.sp_win_w.value(), 1020, 7680)
        h = core.safe_int(ui_cfg.get("height"), self.sp_win_h.value(), 660, 4320)
        self.sp_win_w.setValue(w); self.sp_win_h.setValue(h)
        self._cfg["width"] = w; self._cfg["height"] = h
        if self._baseline: self._baseline["width"] = w; self._baseline["height"] = h
        self.sync_live_toggles(ui_cfg.get("hide_on_launch", self.cb_hide_launch.isChecked()), ui_cfg.get("minimize_on_close", self.cb_tray_close.isChecked()), ui_cfg.get("pad_nav", self.cb_pad_nav.isChecked()), log_open=bool(ui_cfg.get("log_open", self.cb_log_open.isChecked())))

    def sync_live_toggles(self, hide_launch, tray_close, pad_nav, log_open=None):
        up = {"hide_on_launch": bool(hide_launch), "minimize_on_close": bool(tray_close), "pad_nav": bool(pad_nav)}
        self.cb_hide_launch.setChecked(up["hide_on_launch"]); self.cb_tray_close.setChecked(up["minimize_on_close"]); self.cb_pad_nav.setChecked(up["pad_nav"])
        if log_open is not None: up["log_open"] = bool(log_open); self.cb_log_open.setChecked(up["log_open"])
        self._cfg.update(up)
        if self._baseline: self._baseline.update(up)

    def _set_combo(self, cb, val, fb):
        idx = cb.findText(val); cb.setCurrentIndex(idx if idx >= 0 else max(0, cb.findText(fb)))

    def load_cfg(self, cfg):
        d = copy.deepcopy(core.DEFAULT_UI_CFG)
        if isinstance(cfg, dict): d.update(cfg)
        self._cfg = d
        profs = d.get("default_profiles", core.DEFAULT_UI_CFG["default_profiles"])
        if not isinstance(profs, list): profs = core.DEFAULT_UI_CFG["default_profiles"]
        self.ed_profs.setText(", ".join(str(x) for x in profs))
        self.cb_proton.clear(); self.cb_proton.addItems(core.list_proton_runners())
        self.cb_proton.setEditText("" if d.get("default_proton") is None else str(d.get("default_proton")).strip())
        self.sp_players.setValue(core.safe_int(d.get("default_players"), 2, 1, 4))
        self.cb_vert.setChecked(bool(d.get("default_vertical_2p", True)))
        self.cb_single.setChecked(bool(d.get("default_single_monitor_split", False)))
        self.cb_169.setChecked(bool(d.get("default_force_16_9", False)))
        self.sp_rw.setValue(core.safe_int(d.get("default_render_w"), 1280, 320, 7680))
        self.sp_rh.setValue(core.safe_int(d.get("default_render_h"), 720, 240, 4320))
        sc_v = "" if d.get("default_scaler") is None else str(d.get("default_scaler"))
        if self.cb_scaler.findText(sc_v) < 0: self.cb_scaler.addItem(sc_v)
        self.cb_scaler.setCurrentText(sc_v)
        self.cb_stretch_wide.setChecked(bool(d.get("default_stretch_wide", False)))
        self.cb_600p.setChecked(bool(d.get("default_lowres_600p", False)))
        self.sp_fps.setValue(core.safe_int(d.get("default_fps_limit"), 60, 0, 360))
        self.sp_af.setValue(core.safe_int(d.get("default_mangohud_af"), 16, 0, 16))
        self._set_combo(self.cb_vkbasalt, str(d.get("default_vkbasalt", "auto")).lower(), "auto")
        self.cb_grab.setChecked(bool(d.get("default_grab_cursor", False)))
        self.sp_pause.setValue(core.safe_float(d.get("default_pause_between_starts"), 1.0, 0.0, 15.0))
        self.cb_auto_reg.setChecked(bool(d.get("default_auto_register", True)))
        self._set_combo(self.cb_layout_mode, str(d.get("default_layout_mode", "auto")).lower(), "auto")
        self.sp_divider.setValue(core.safe_int(d.get("default_divider_px", 0), 0, 0, 16))
        self.ed_bcolor.setText(str(d.get("default_border_color", "") or ""))
        self.cb_hide_panels.setChecked(bool(d.get("default_hide_panels", False)))
        self.cb_cpu_aff.setChecked(str(d.get("default_cpu_affinity", "")) == "auto")
        self.cb_exit_chord.setChecked(bool(d.get("default_exit_chord", True)))
        self.cb_backdrop.setChecked(bool(d.get("default_black_backdrop", False)))
        self._set_combo(self.cb_wm, str(d.get("default_wm_backend", "auto")).lower(), "auto")
        self._set_combo(self.cb_wow64, str(d.get("default_wow64", "auto")).lower(), "auto")
        self.cb_sony.setChecked(bool(d.get("default_sony_xinput", True)))
        self._set_combo(self.cb_hidraw, str(d.get("default_hidraw", "auto")).lower(), "auto")
        self._set_combo(self.cb_gb_mode, str(d.get("default_goldberg_mode", "auto")).lower(), "auto")
        self._set_combo(self.cb_gb_win, str(d.get("default_goldberg_variant_win", "experimental")).lower(), "experimental")
        self._set_combo(self.cb_gb_lin, str(d.get("default_goldberg_variant_linux", "regular")).lower(), "regular")
        self._set_combo(self.cb_eos, str(d.get("default_eos_mode", "auto")).lower(), "auto")
        self._set_combo(self.cb_galaxy, str(d.get("default_galaxy_mode", "auto")).lower(), "auto")
        self._set_combo(self.cb_netns, str(d.get("default_netns_mode", "auto")).lower(), "auto")
        self._set_combo(self.cb_net_backend, str(d.get("default_net_backend", "auto")).lower(), "auto")
        self._set_combo(self.cb_ovl_mode, str(d.get("default_no_overlay_mode", "auto")).lower(), "auto")
        self._set_combo(self.cb_srt, str(d.get("default_steam_runtime", "auto")).lower(), "auto")
        self.cb_iso_tmp.setChecked(bool(d.get("default_isolate_tmp", False)))
        self.cb_iso_dbus.setChecked(bool(d.get("default_isolate_dbus", False)))
        self.cb_exp_wl.setChecked(bool(d.get("default_expose_wayland", False)))
        self.cb_iso_dev.setChecked(bool(d.get("default_isolate_dev", False)))
        self.sp_win_w.setValue(core.safe_int(d.get("width"), 1280, 1020, 7680))
        self.sp_win_h.setValue(core.safe_int(d.get("height"), 820, 660, 4320))
        self._set_combo(self.cb_theme, str(d.get("ui_theme", "midnight")).lower(), "midnight")
        self.ed_recipe_url.setText(str(d.get("recipe_index_url", "") or ""))
        self.ed_emerg.setText(str(d.get("emergency_shortcut", "Meta+Shift+Escape") or "Meta+Shift+Escape"))
        self.cb_hide_launch.setChecked(bool(d.get("hide_on_launch", False)))
        self.cb_tray_close.setChecked(bool(d.get("minimize_on_close", True)))
        self.cb_log_open.setChecked(bool(d.get("log_open", False)))
        self.cb_pad_nav.setChecked(bool(d.get("pad_nav", False)))
        self.cb_def_gs.setChecked(bool(d.get("default_use_gamescope", True)))
        self.cb_warn_unsaved.setChecked(bool(d.get("warn_unsaved_nav", True)))
        self.sp_prune.setValue(core.safe_int(d.get("prune_backups_keep"), 2, 0, 50))
        env_d = d.get("default_env", {}) if isinstance(d.get("default_env"), dict) else {}
        self.env_table.setRowCount(0)
        for k, val in env_d.items():
            r = self.env_table.rowCount(); self.env_table.insertRow(r)
            self.env_table.setItem(r, 0, QTableWidgetItem(str(k)))
            self.env_table.setItem(r, 1, QTableWidgetItem("" if val is None else str(val)))
        self._baseline = self._form_state()

    def _add_env_row(self):
        r = self.env_table.rowCount(); self.env_table.insertRow(r)
        ki = QTableWidgetItem(""); self.env_table.setItem(r, 0, ki); self.env_table.setItem(r, 1, QTableWidgetItem("")); self.env_table.editItem(ki)

    def _del_env_row(self):
        r = self.env_table.currentRow()
        if r >= 0: self.env_table.removeRow(r)

    def _pick_custom_proton(self):
        start = os.path.expanduser(self.cb_proton.currentText().strip())
        if not os.path.isdir(start): start = core.RUNNERS_WINE_DIR if os.path.isdir(core.RUNNERS_WINE_DIR) else core.HOME
        dp = QFileDialog.getExistingDirectory(self, "Select Custom Proton Folder", start, QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontUseNativeDialog)
        if dp: self.cb_proton.setEditText(dp)

    def _load_factory_defaults(self):
        if QMessageBox.question(self, "Factory Defaults", "Load default values into form?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) == QMessageBox.StandardButton.Yes:
            self.load_cfg(core.DEFAULT_UI_CFG)

    def _open_ui_json(self):
        os.makedirs(os.path.dirname(core.GUI_CFG_PATH), exist_ok=True)
        QDesktopServices.openUrl(QUrl.fromLocalFile(core.GUI_CFG_PATH if os.path.exists(core.GUI_CFG_PATH) else os.path.dirname(core.GUI_CFG_PATH)))

    def save_current(self):
        self.env_table.clearFocus()
        cleaned, err = core.validate_profiles(self.ed_profs.text().split(","))
        if cleaned is None: QMessageBox.warning(self, "Invalid Profiles", err); return
        bc = self.ed_bcolor.text().strip()
        if bc and not _HEX_RE.match(bc): QMessageBox.warning(self, "Invalid Color", "Border color must be #RRGGBB."); return
        rurl = self.ed_recipe_url.text().strip()
        if rurl and not rurl.lower().startswith("https://"): QMessageBox.warning(self, "Invalid URL", "Recipe index URL must start with https://"); return
        env_out = {}
        for r in range(self.env_table.rowCount()):
            ki = self.env_table.item(r, 0); vi = self.env_table.item(r, 1)
            k = ki.text().strip() if ki else ""
            if k: env_out[k] = vi.text() if vi else ""
        st = self._form_state()
        new_cfg = dict(self._cfg)
        new_cfg.update(st)
        new_cfg["default_profiles"] = cleaned
        new_cfg["default_env"] = env_out
        try: core.save_ui_cfg(new_cfg)
        except Exception as e: QMessageBox.critical(self, "Save Error", str(e)); return
        self._cfg = copy.deepcopy(new_cfg); self.ed_profs.setText(", ".join(cleaned))
        self._baseline = self._form_state(); self.settingsSaved.emit(copy.deepcopy(new_cfg))
