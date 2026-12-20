import os
from PySide6.QtCore import Signal
from PySide6.QtWidgets import (
    QAbstractItemView, QCheckBox, QComboBox, QFileDialog, QGridLayout,
    QHBoxLayout, QHeaderView, QLabel, QLineEdit, QMessageBox, QPushButton,
    QSpinBox, QTableWidget, QTableWidgetItem, QTabWidget, QVBoxLayout, QWidget
)
import core

class GameManagerPage(QWidget):
    runActionRequested = Signal(str, list, bool)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._lutris_rows = []
        self._existing_slugs = set()
        self._existing_lslugs = set()
        self._sel_runner = ""
        self._games = []
        self._prune_keep = core.safe_int(core.load_ui_cfg().get("prune_backups_keep", 2), 2, 0, 50)
        self._build_ui()

    def _build_ui(self):
        v = QVBoxLayout(self); v.setContentsMargins(16, 14, 16, 12); v.setSpacing(10)
        ttl = QLabel("Add, Remove & Upgrade Games"); ttl.setObjectName("TitleLbl")
        v.addWidget(ttl)
        self.tabs = QTabWidget()
        self.tabs.addTab(self._build_add_tab(), "Add Game (split-add)")
        self.tabs.addTab(self._build_manage_tab(), "Remove && Upgrade")
        v.addWidget(self.tabs, 1)

    def _build_add_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(9)
        sr = QHBoxLayout(); sr.setSpacing(8)
        self.ed_lsearch = QLineEdit(); self.ed_lsearch.setPlaceholderText("Search Lutris games...")
        self.ed_lsearch.textChanged.connect(self._populate_lutris_table)
        b_file = QPushButton("Select File (.exe / .AppImage / .yml)"); b_file.clicked.connect(self._pick_direct_file)
        b_ref = QPushButton("Refresh List"); b_ref.clicked.connect(self.refresh_lutris)
        sr.addWidget(self.ed_lsearch, 1); sr.addWidget(b_file); sr.addWidget(b_ref)
        v.addLayout(sr)
        self.lutris_table = QTableWidget(0, 4)
        self.lutris_table.setHorizontalHeaderLabels(["Game Name", "Slug", "Runner", "Status"])
        self.lutris_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.lutris_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.lutris_table.setAlternatingRowColors(True)
        self.lutris_table.verticalHeader().setVisible(False)
        self.lutris_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch)
        self.lutris_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        self.lutris_table.itemSelectionChanged.connect(self._on_lutris_selected)
        v.addWidget(self.lutris_table, 1)

        fg = QGridLayout(); fg.setSpacing(8)
        self.ed_target = QLineEdit(); self.ed_target.setPlaceholderText("Lutris slug or file path"); self.ed_target.textEdited.connect(lambda _t: setattr(self, "_sel_runner", ""))
        self.ed_slug = QLineEdit(); self.ed_slug.setPlaceholderText("Empty = auto")
        self.sp_add_p = QSpinBox(); self.sp_add_p.setRange(0, 4); self.sp_add_p.setSpecialValueText("Default"); self.sp_add_p.setValue(0)
        self.ed_add_appid = QLineEdit(); self.ed_add_appid.setPlaceholderText("Auto")
        self.cb_add_gb = QComboBox(); self.cb_add_gb.addItems(["auto", "dll", "steamclient", "none"])
        self.cb_add_gbv = QComboBox(); self.cb_add_gbv.addItems(["experimental", "regular"]); self.cb_add_gbv.setEnabled(False)
        self.cb_add_gb.currentTextChanged.connect(lambda t: self.cb_add_gbv.setEnabled(t in ("dll", "steamclient")))
        self.cb_add_eos = QComboBox(); self.cb_add_eos.addItems(["auto", "dll", "none"])
        self.ed_add_eosid = QLineEdit(); self.ed_add_eosid.setPlaceholderText("Auto")
        self.cb_add_net = QComboBox(); self.cb_add_net.addItems(["auto", "netns", "no-netns"])
        self.cb_add_ovl = QComboBox(); self.cb_add_ovl.addItems(["auto", "overlay", "no-overlay"])
        fg.addWidget(QLabel("Target:"), 0, 0); fg.addWidget(self.ed_target, 0, 1, 1, 3)
        fg.addWidget(QLabel("Custom Slug:"), 1, 0); fg.addWidget(self.ed_slug, 1, 1)
        fg.addWidget(QLabel("Players:"), 1, 2); fg.addWidget(self.sp_add_p, 1, 3)
        fg.addWidget(QLabel("Steam AppID:"), 2, 0); fg.addWidget(self.ed_add_appid, 2, 1)
        fg.addWidget(QLabel("EOS AppID:"), 2, 2); fg.addWidget(self.ed_add_eosid, 2, 3)
        fg.addWidget(QLabel("Goldberg:"), 3, 0); fg.addWidget(self.cb_add_gb, 3, 1)
        fg.addWidget(QLabel("GB Variant:"), 3, 2); fg.addWidget(self.cb_add_gbv, 3, 3)
        fg.addWidget(QLabel("EOS Mode:"), 4, 0); fg.addWidget(self.cb_add_eos, 4, 1)
        fg.addWidget(QLabel("Net / Overlay:"), 4, 2)
        nh = QHBoxLayout(); nh.setSpacing(6); nh.addWidget(self.cb_add_net); nh.addWidget(self.cb_add_ovl); fg.addLayout(nh, 4, 3)
        v.addLayout(fg)

        cr = QHBoxLayout(); cr.setSpacing(12)
        self.cb_add_600p = QCheckBox("--600p")
        self.cb_add_horiz = QCheckBox("--horizontal")
        self.cb_add_dbus = QCheckBox("--isolate-dbus")
        self.cb_add_wl = QCheckBox("--expose-wayland")
        self.cb_add_rst = QCheckBox("--reset-ids")
        self.cb_add_noreg = QCheckBox("--no-register")
        for cb in (self.cb_add_600p, self.cb_add_horiz, self.cb_add_dbus, self.cb_add_wl, self.cb_add_rst, self.cb_add_noreg): cr.addWidget(cb)
        cr.addStretch(1); v.addLayout(cr)
        br = QHBoxLayout()
        br.addStretch(1)
        b_add = QPushButton("Add Split-Screen (split-add)"); b_add.setObjectName("PrimaryBtn")
        b_add.clicked.connect(self._run_add)
        br.addWidget(b_add); v.addLayout(br)
        return w

    def _build_manage_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(10)
        self.mgr_table = QTableWidget(0, 5)
        self.mgr_table.setHorizontalHeaderLabels(["Game", "Slug", "Type", "System / Prefix", "Overlay Saves"])
        self.mgr_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.mgr_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.mgr_table.setAlternatingRowColors(True)
        self.mgr_table.verticalHeader().setVisible(False)
        self.mgr_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch)
        self.mgr_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        v.addWidget(self.mgr_table, 1)
        self.cb_upg_force = QCheckBox("Force update (--force)")
        v.addWidget(self.cb_upg_force)
        r1 = QHBoxLayout(); r1.setSpacing(8)
        b_up1 = QPushButton("Upgrade Selected"); b_up1.clicked.connect(lambda: self._run_upgrade(False))
        b_upa = QPushButton("Upgrade All (--all)"); b_upa.clicked.connect(lambda: self._run_upgrade(True))
        b_ai = QPushButton("Update AppImage..."); b_ai.clicked.connect(self._run_upgrade_appimage)
        b_gb = QPushButton("Select Goldberg Archive..."); b_gb.clicked.connect(self._run_upgrade_goldberg)
        self.btn_prune = QPushButton(f"Prune Backups (keep {self._prune_keep})"); self.btn_prune.clicked.connect(self._run_prune_backups)
        for b in (b_up1, b_upa, b_ai, b_gb, self.btn_prune): r1.addWidget(b)
        v.addLayout(r1)
        r2 = QHBoxLayout(); r2.setSpacing(8)
        b_ref = QPushButton("Refresh Sizes"); b_ref.clicked.connect(self._populate_manage_table)
        b_rmk = QPushButton("Remove (Keep Saves)"); b_rmk.clicked.connect(lambda: self._run_remove(False))
        b_rmd = QPushButton("Remove + Delete Saves"); b_rmd.setObjectName("DangerBtn"); b_rmd.clicked.connect(lambda: self._run_remove(True))
        r2.addWidget(b_ref); r2.addStretch(1); r2.addWidget(b_rmk); r2.addWidget(b_rmd)
        v.addLayout(r2)
        return w

    def refresh_all(self, games):
        self._games = list(games or [])
        self._existing_slugs = {g["_slug"] for g in self._games}
        self._existing_lslugs = {str(g.get("lutris_slug", "")) for g in self._games if g.get("lutris_slug")}
        self.refresh_lutris()
        self._populate_manage_table()

    def refresh_lutris(self):
        self._lutris_rows = core.list_lutris_games()
        self._populate_lutris_table()

    def _populate_lutris_table(self):
        q = self.ed_lsearch.text().strip().lower()
        rows = [r for r in self._lutris_rows if (not q) or (q in r["name"].lower()) or (q in r["slug"].lower())]
        self.lutris_table.setRowCount(len(rows))
        for i, r in enumerate(rows):
            st = "Added" if (r["slug"] in self._existing_slugs or r["slug"] in self._existing_lslugs) else ("Ready" if r["installed"] else "Not installed")
            for c, val in enumerate((r["name"], r["slug"], r["runner"], st)):
                self.lutris_table.setItem(i, c, QTableWidgetItem(val))

    def _populate_manage_table(self):
        self.mgr_table.setRowCount(len(self._games))
        for i, g in enumerate(self._games):
            sg = g["_slug"]
            ab, sb = core.get_game_disk_usage(sg)
            kind = "Native" if g.get("native", False) else "Proton"
            for c, val in enumerate((str(g.get("name", sg)), sg, kind, core.fmt_size(ab), core.fmt_size(sb))):
                self.mgr_table.setItem(i, c, QTableWidgetItem(val))

    def _on_lutris_selected(self):
        r = self.lutris_table.currentRow()
        if r < 0: return
        it_s = self.lutris_table.item(r, 1); it_r = self.lutris_table.item(r, 2)
        if it_s: self.ed_target.setText(it_s.text())
        self._sel_runner = it_r.text().strip().lower() if it_r else ""

    def _pick_direct_file(self):
        fp, _ = QFileDialog.getOpenFileName(self, "Select Game File", core.HOME, "Games (*.exe *.AppImage *.appimage *.yml *.yaml *.sh);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if fp:
            self.ed_target.setText(fp)
            self._sel_runner = ""

    def _run_add(self):
        tgt = self.ed_target.text().strip()
        if not tgt: QMessageBox.information(self, "Missing Input", "Select a Lutris game or file first."); return
        cmd = [os.path.join(core.BIN_DIR, "split-add"), tgt]
        if self.sp_add_p.value() > 0: cmd += ["--players", str(self.sp_add_p.value())]
        sl = self.ed_slug.text().strip()
        if sl: cmd += ["--slug", sl]
        if not os.path.isfile(tgt) and self._sel_runner in ("wine", "linux"):
            cmd += ["--runner", self._sel_runner]
        ap = self.ed_add_appid.text().strip()
        if ap:
            if not ap.isdigit(): QMessageBox.warning(self, "Error", "Steam AppID must be numeric."); return
            cmd += ["--appid", ap]
        gb = self.cb_add_gb.currentText()
        if gb != "auto":
            cmd += ["--goldberg", gb]
            if gb != "none": cmd += ["--gb-variant", self.cb_add_gbv.currentText()]
        cmd += ["--eos", self.cb_add_eos.currentText()]
        ep = self.ed_add_eosid.text().strip()
        if ep: cmd += ["--eos-appid", ep]
        nv = self.cb_add_net.currentText()
        if nv == "netns": cmd.append("--netns")
        elif nv == "no-netns": cmd.append("--no-netns")
        ov = self.cb_add_ovl.currentText()
        if ov == "overlay": cmd.append("--overlay")
        elif ov == "no-overlay": cmd.append("--no-overlay")
        if self.cb_add_600p.isChecked(): cmd.append("--600p")
        if self.cb_add_horiz.isChecked(): cmd.append("--horizontal")
        if self.cb_add_dbus.isChecked(): cmd.append("--isolate-dbus")
        if self.cb_add_wl.isChecked(): cmd.append("--expose-wayland")
        if self.cb_add_rst.isChecked(): cmd.append("--reset-ids")
        if self.cb_add_noreg.isChecked(): cmd.append("--no-register")
        self.runActionRequested.emit("split-add: " + os.path.basename(tgt), cmd, True)

    def _selected_mgr_slug(self):
        r = self.mgr_table.currentRow()
        if r < 0: return ""
        it = self.mgr_table.item(r, 1)
        return it.text().strip() if it else ""

    def _run_upgrade(self, all_games):
        cmd = [os.path.join(core.BIN_DIR, "split-upgrade")]
        if all_games: cmd.append("--all")
        else:
            sg = self._selected_mgr_slug()
            if not sg: QMessageBox.information(self, "No Selection", "Select a game first."); return
            cmd.append(sg)
        if self.cb_upg_force.isChecked(): cmd.append("--force")
        cmd.append("--no-context")
        self.runActionRequested.emit("split-upgrade", cmd, True)

    def _run_upgrade_appimage(self):
        sg = self._selected_mgr_slug()
        if not sg: QMessageBox.information(self, "No Selection", "Select a native/AppImage game first."); return
        fp, _ = QFileDialog.getOpenFileName(self, "Select New AppImage", core.HOME, "AppImage (*.AppImage *.appimage);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if not fp: return
        cmd = [os.path.join(core.BIN_DIR, "split-upgrade"), sg, "--appimage", fp, "--no-context"]
        self.runActionRequested.emit("Upgrade AppImage: " + sg, cmd, True)

    def _run_upgrade_goldberg(self):
        fp, _ = QFileDialog.getOpenFileName(self, "Select Goldberg Archive", core.HOME, "Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if not fp: return
        cmd = [os.path.join(core.BIN_DIR, "split-upgrade"), "--goldberg", fp, "--all", "--no-context"]
        self.runActionRequested.emit("Upgrade Goldberg", cmd, True)

    def set_prune_keep(self, n):
        self._prune_keep = core.safe_int(n, self._prune_keep, 0, 50)
        self.btn_prune.setText(f"Prune Backups (keep {self._prune_keep})")

    def _run_prune_backups(self):
        self.runActionRequested.emit("Prune backups", [os.path.join(core.BIN_DIR, "split-upgrade"), "--prune-backups", str(self._prune_keep), "--no-context"], True)

    def _run_remove(self, delete_saves):
        sg = self._selected_mgr_slug()
        if not sg: QMessageBox.information(self, "No Selection", "Select a game to remove first."); return
        ab, sb = core.get_game_disk_usage(sg)
        if not delete_saves:
            ans = QMessageBox.question(self, "Remove Game", "Remove split-screen entry for " + sg + "?" + chr(10) + "Space freed: " + core.fmt_size(ab) + chr(10) + "Saves (" + core.fmt_size(sb) + ") will be KEPT.")
            if ans != QMessageBox.StandardButton.Yes: return
            cmd = [os.path.join(core.BIN_DIR, "split-remove"), sg, "--keep-saves"]
        else:
            ans1 = QMessageBox.warning(self, "Warning: Saves Will Be Deleted!", "Permanently delete " + sg + " overlay saves (gamesaves, " + core.fmt_size(sb) + ")? (windata/ AppData saves are preserved.)", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No)
            if ans1 != QMessageBox.StandardButton.Yes: return
            ans2 = QMessageBox.critical(self, "Final Confirmation", "This cannot be undone! Permanently delete saves for " + sg + "?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No)
            if ans2 != QMessageBox.StandardButton.Yes: return
            cmd = [os.path.join(core.BIN_DIR, "split-remove"), sg, "--delete-saves", "--yes"]
        self.runActionRequested.emit("split-remove: " + sg, cmd, True)
