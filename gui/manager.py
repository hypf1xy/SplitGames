import json, os, re, shutil
from PySide6.QtCore import QUrl, Signal
from PySide6.QtGui import QDesktopServices
from PySide6.QtWidgets import (
    QAbstractItemView, QApplication, QCheckBox, QComboBox, QFileDialog,
    QFormLayout, QGridLayout, QHBoxLayout, QHeaderView, QInputDialog, QLabel,
    QLineEdit, QMessageBox, QPushButton, QSpinBox, QTableWidget,
    QTableWidgetItem, QTabWidget, QVBoxLayout, QWidget,
)
import core

_SLUG_RE = re.compile(r"^[A-Za-z0-9._-]+$")


class GameManagerPage(QWidget):
    runActionRequested = Signal(str, list, bool)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._lutris_rows = []; self._existing_slugs = set(); self._existing_lslugs = set()
        self._sel_runner = ""; self._games = []
        self._prune_keep = core.safe_int(core.load_ui_cfg().get("prune_backups_keep", 2), 2, 0, 50)
        self._build_ui()

    def _build_ui(self):
        v = QVBoxLayout(self); v.setContentsMargins(16, 14, 16, 12); v.setSpacing(10)
        ttl = QLabel("Add, Upgrade, Recipes & Tools"); ttl.setObjectName("TitleLbl"); v.addWidget(ttl)
        self.tabs = QTabWidget()
        self.tabs.addTab(self._build_add_tab(), "Add Game")
        self.tabs.addTab(self._build_manage_tab(), "Remove && Upgrade")
        self.tabs.addTab(self._build_recipes_tab(), "Recipes && Modpacks")
        self.tabs.addTab(self._build_tools_tab(), "Shortcuts, Stream && Deps")
        v.addWidget(self.tabs, 1)

    def _build_add_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        sr = QHBoxLayout(); self.ed_lsearch = QLineEdit(); self.ed_lsearch.setPlaceholderText("Search Lutris games..."); self.ed_lsearch.textChanged.connect(self._populate_lutris_table)
        bf = QPushButton("Select File (.exe/.AppImage/.yml)"); bf.clicked.connect(self._pick_direct_file)
        br = QPushButton("Refresh"); br.clicked.connect(self.refresh_lutris)
        sr.addWidget(self.ed_lsearch, 1); sr.addWidget(bf); sr.addWidget(br); v.addLayout(sr)
        self.lutris_table = QTableWidget(0, 4); self.lutris_table.setHorizontalHeaderLabels(["Game Name", "Slug", "Runner", "Status"])
        self.lutris_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers); self.lutris_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.lutris_table.verticalHeader().setVisible(False); self.lutris_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch)
        self.lutris_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        self.lutris_table.itemSelectionChanged.connect(self._on_lutris_selected); v.addWidget(self.lutris_table, 1)
        fg = QGridLayout(); fg.setSpacing(6)
        self.ed_target = QLineEdit(); self.ed_target.textEdited.connect(lambda _t: setattr(self, "_sel_runner", ""))
        self.ed_slug = QLineEdit(); self.sp_add_p = QSpinBox(); self.sp_add_p.setRange(0, 4); self.sp_add_p.setSpecialValueText("Default")
        self.cb_add_runner = QComboBox(); self.cb_add_runner.addItems(["auto", "wine", "linux"])
        self.cb_add_proton = QComboBox(); self.cb_add_proton.setEditable(True)
        bp = QPushButton("..."); bp.setFixedWidth(34); bp.clicked.connect(self._pick_add_proton)
        ph = QHBoxLayout(); ph.setSpacing(4); ph.addWidget(self.cb_add_proton, 1); ph.addWidget(bp)
        self.cb_add_srt = QComboBox(); self.cb_add_srt.addItems(["auto", "none", "scout", "soldier", "sniper", "4"])
        self.ed_add_appid = QLineEdit()
        self.cb_add_gb = QComboBox(); self.cb_add_gb.addItems(["auto", "dll", "steamclient", "none"])
        self.cb_add_gbv = QComboBox(); self.cb_add_gbv.addItems(["experimental", "regular"]); self.cb_add_gbv.setEnabled(False)
        self.cb_add_gb.currentTextChanged.connect(lambda t: self.cb_add_gbv.setEnabled(t in ("dll", "steamclient")))
        self.cb_add_eos = QComboBox(); self.cb_add_eos.addItems(["auto", "dll", "none"]); self.ed_add_eosid = QLineEdit()
        self.cb_add_galaxy = QComboBox(); self.cb_add_galaxy.addItems(["auto", "dll", "none"]); self.ed_add_galid = QLineEdit()
        self.cb_add_net = QComboBox(); self.cb_add_net.addItems(["auto", "netns", "no-netns"])
        self.cb_add_ovl = QComboBox(); self.cb_add_ovl.addItems(["auto", "overlay", "no-overlay"])
        self.cb_add_layout = QComboBox(); self.cb_add_layout.addItems(["auto", "vertical", "horizontal"])
        self.cb_add_dbus = QComboBox(); self.cb_add_dbus.addItems(["auto", "isolate-dbus", "no-isolate-dbus"])
        self.cb_add_wl = QComboBox(); self.cb_add_wl.addItems(["auto", "expose-wayland", "no-expose-wayland"])
        self.cb_add_reg = QComboBox(); self.cb_add_reg.addItems(["auto", "register", "no-register"])
        self.cb_add_600p = QCheckBox("--600p"); self.cb_add_rst = QCheckBox("--reset-ids")
        def _p(a, b):
            hh = QHBoxLayout(); hh.setSpacing(5); hh.addWidget(a); hh.addWidget(b); return hh
        fg.addWidget(QLabel("Target:"), 0, 0); fg.addWidget(self.ed_target, 0, 1, 1, 3)
        fg.addWidget(QLabel("Slug:"), 1, 0); fg.addWidget(self.ed_slug, 1, 1)
        fg.addWidget(QLabel("Players/Runner:"), 1, 2); fg.addLayout(_p(self.sp_add_p, self.cb_add_runner), 1, 3)
        fg.addWidget(QLabel("Proton:"), 2, 0); fg.addLayout(ph, 2, 1)
        fg.addWidget(QLabel("SteamRT:"), 2, 2); fg.addWidget(self.cb_add_srt, 2, 3)
        fg.addWidget(QLabel("Steam AppID:"), 3, 0); fg.addWidget(self.ed_add_appid, 3, 1)
        fg.addWidget(QLabel("Goldberg/Var:"), 3, 2); fg.addLayout(_p(self.cb_add_gb, self.cb_add_gbv), 3, 3)
        fg.addWidget(QLabel("EOS/AppID:"), 4, 0); fg.addLayout(_p(self.cb_add_eos, self.ed_add_eosid), 4, 1)
        fg.addWidget(QLabel("Galaxy/AppID:"), 4, 2); fg.addLayout(_p(self.cb_add_galaxy, self.ed_add_galid), 4, 3)
        fg.addWidget(QLabel("Net/Overlay:"), 5, 0); fg.addLayout(_p(self.cb_add_net, self.cb_add_ovl), 5, 1)
        fg.addWidget(QLabel("Layout/Reg:"), 5, 2); fg.addLayout(_p(self.cb_add_layout, self.cb_add_reg), 5, 3)
        fg.addWidget(QLabel("D-Bus/Wayland:"), 6, 0); fg.addLayout(_p(self.cb_add_dbus, self.cb_add_wl), 6, 1)
        fg.addLayout(_p(self.cb_add_600p, self.cb_add_rst), 6, 2)
        ba = QPushButton("Add Split-Screen (split-add)"); ba.setObjectName("PrimaryBtn"); ba.clicked.connect(self._run_add)
        fg.addWidget(ba, 6, 3); v.addLayout(fg); return w

    def _build_manage_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(10)
        self.mgr_table = QTableWidget(0, 5); self.mgr_table.setHorizontalHeaderLabels(["Game", "Slug", "Type", "System / Prefix", "Overlay Saves"])
        self.mgr_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers); self.mgr_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.mgr_table.setSelectionMode(QAbstractItemView.SelectionMode.ExtendedSelection); self.mgr_table.verticalHeader().setVisible(False)
        self.mgr_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch); self.mgr_table.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        v.addWidget(self.mgr_table, 1)
        opt = QHBoxLayout(); self.cb_upg_force = QCheckBox("--force"); self.cb_upg_noctx = QCheckBox("--no-context"); self.cb_upg_noctx.setChecked(True)
        self.sp_prune_keep = QSpinBox(); self.sp_prune_keep.setRange(0, 50); self.sp_prune_keep.setValue(self._prune_keep)
        opt.addWidget(self.cb_upg_force); opt.addWidget(self.cb_upg_noctx); opt.addStretch(1); opt.addWidget(QLabel("Prune Keep:")); opt.addWidget(self.sp_prune_keep); v.addLayout(opt)
        r1 = QHBoxLayout(); r1.setSpacing(6)
        for lbl, fn in (("Upgrade Selected", lambda: self._run_upgrade(False)), ("Upgrade All", lambda: self._run_upgrade(True)), ("Update AppImage...", self._run_upgrade_appimage), ("Goldberg Archive...", lambda: self._run_upgrade_goldberg(False)), ("Goldberg Folder...", lambda: self._run_upgrade_goldberg(True))):
            bt = QPushButton(lbl); bt.clicked.connect(fn); r1.addWidget(bt)
        v.addLayout(r1); r2 = QHBoxLayout(); r2.setSpacing(6)
        for lbl, fn in (("Prune Backups", self._run_prune_backups), ("Copy --net Cmd", self._copy_net_cmd), ("Refresh Sizes", self._populate_manage_table)):
            bt = QPushButton(lbl); bt.clicked.connect(fn); r2.addWidget(bt)
        r2.addStretch(1); bk = QPushButton("Remove (Keep Saves)"); bk.clicked.connect(lambda: self._run_remove(False))
        bd = QPushButton("Remove + Delete Saves"); bd.setObjectName("DangerBtn"); bd.clicked.connect(lambda: self._run_remove(True))
        r2.addWidget(bk); r2.addWidget(bd); v.addLayout(r2); return w

    def _build_recipes_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(8)
        v.addWidget(QLabel("Portable Recipes & Handlers (split-recipe / split-handler.py)"))
        self.handlers_table = QTableWidget(0, 4); self.handlers_table.setHorizontalHeaderLabels(["Name", "Type", "Size", "Path"])
        self.handlers_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers); self.handlers_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.handlers_table.verticalHeader().setVisible(False); self.handlers_table.horizontalHeader().setSectionResizeMode(3, QHeaderView.ResizeMode.Stretch)
        self.handlers_table.setFixedHeight(140); v.addWidget(self.handlers_table)
        hr = QHBoxLayout(); hr.setSpacing(5)
        for lbl, fn in (
            ("Import", self._import_recipe), ("Export", self._export_recipe), ("New Template", self._new_template),
            ("Fetch Index", self._fetch_index), ("Open", self._open_handler),
            ("Folder", lambda: (os.makedirs(core.HANDLERS_DIR, exist_ok=True), QDesktopServices.openUrl(QUrl.fromLocalFile(core.HANDLERS_DIR)))),
            ("Refresh", self._populate_handlers_table), ("Delete", self._delete_handler),
        ):
            bt = QPushButton(lbl); bt.clicked.connect(fn); hr.addWidget(bt)
        v.addLayout(hr)
        v.addWidget(QLabel("Overlay Modpacks & BepInEx Plugins (split-modpack)"))
        mh = QHBoxLayout(); mh.setSpacing(6); self.cb_mp_slug = QComboBox(); self.cb_mp_slug.currentIndexChanged.connect(self._populate_plugins)
        mh.addWidget(QLabel("Game:")); mh.addWidget(self.cb_mp_slug, 1)
        for lbl, fn in (("Enable BepInEx", self._enable_bepinex), ("Install Plugin", self._install_plugin), ("EOSLAN ON", lambda: self._eoslan("on")), ("EOSLAN OFF", lambda: self._eoslan("off"))):
            bt = QPushButton(lbl); bt.clicked.connect(fn); mh.addWidget(bt)
        v.addLayout(mh)
        self.plugins_table = QTableWidget(0, 2); self.plugins_table.setHorizontalHeaderLabels(["Plugin DLL", "Enabled"])
        self.plugins_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers); self.plugins_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.plugins_table.verticalHeader().setVisible(False); self.plugins_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch); v.addWidget(self.plugins_table, 1)
        pr = QHBoxLayout()
        for lbl, fn in (("Toggle On/Off", self._toggle_plugin), ("Remove Plugin", self._remove_plugin), ("Refresh Plugins", self._populate_plugins)):
            bt = QPushButton(lbl); bt.clicked.connect(fn); pr.addWidget(bt)
        pr.addStretch(1); v.addLayout(pr); return w

    def _build_tools_tab(self):
        w = QWidget(); v = QVBoxLayout(w); v.setContentsMargins(12, 12, 12, 12); v.setSpacing(10)
        fm = QFormLayout(); fm.setSpacing(8)
        self.cb_tool_slug = QComboBox(); fm.addRow("Target Game:", self.cb_tool_slug)
        sc_r = QHBoxLayout(); self.ed_sc_vdf = QLineEdit(); self.ed_sc_vdf.setPlaceholderText("Optional shortcuts.vdf (--vdf)")
        bv = QPushButton("Browse..."); bv.clicked.connect(self._pick_vdf); self.cb_sc_force = QCheckBox("--force")
        bs = QPushButton("Add/Update Steam Shortcut"); bs.clicked.connect(self._run_steam_shortcut)
        sc_r.addWidget(self.ed_sc_vdf, 1); sc_r.addWidget(bv); sc_r.addWidget(self.cb_sc_force); sc_r.addWidget(bs); fm.addRow("Steam Shortcut:", sc_r)
        st_r = QHBoxLayout(); self.sp_stream_slot = QSpinBox(); self.sp_stream_slot.setRange(1, 4); st_r.addWidget(QLabel("Player:")); st_r.addWidget(self.sp_stream_slot)
        for lbl, fn in (
            ("Check Env", lambda: self.runActionRequested.emit("split-remote --check", [os.path.join(core.BIN_DIR, "split-remote"), "--check"], True)),
            ("Export App JSON", lambda: self._run_remote("--export-sunshine")),
            ("Install to Sunshine", lambda: self._run_remote("--install-sunshine")),
            ("Cleanup Sinks", self._run_stream_cleanup),
        ):
            bt = QPushButton(lbl); bt.clicked.connect(fn); st_r.addWidget(bt)
        st_r.addStretch(1); fm.addRow("Remote Play:", st_r)
        self.cb_dep_dest = QComboBox(); self.cb_dep_dest.addItems(["goldberg", "bepinex_x64", "bepinex_x86", "tools"])
        self.ed_dep_url = QLineEdit(); self.ed_dep_url.setPlaceholderText("https://... archive URL")
        self.ed_dep_sha = QLineEdit(); self.ed_dep_sha.setPlaceholderText("Optional SHA256 hex")
        dr = QHBoxLayout(); dr.addWidget(self.cb_dep_dest); dr.addWidget(self.ed_dep_url, 2); dr.addWidget(self.ed_dep_sha, 1)
        b_dl = QPushButton("Install URL"); b_dl.clicked.connect(self._dep_install_url)
        b_lf = QPushButton("Install File..."); b_lf.clicked.connect(self._dep_install_file)
        b_dc = QPushButton("Check Deps"); b_dc.clicked.connect(lambda: self.runActionRequested.emit("split-deps --check", [os.path.join(core.BIN_DIR, "split-deps"), "--check"], True))
        dr2 = QHBoxLayout(); dr2.addWidget(b_dc); dr2.addWidget(b_dl); dr2.addWidget(b_lf); dr2.addStretch(1)
        fm.addRow("Dependency Installer:", dr); fm.addRow("", dr2)
        v.addLayout(fm); v.addStretch(1); return w

    def _valid_slug(self, sg: str) -> bool: return bool(sg and not sg.startswith((".", "-")) and ".." not in sg and _SLUG_RE.match(sg))

    def refresh_all(self, games):
        self._games = list(games or [])
        self._existing_slugs = {g["_slug"] for g in self._games}
        self._existing_lslugs = {str(g.get("lutris_slug", "")) for g in self._games if g.get("lutris_slug")}
        cp = self.cb_add_proton.currentText(); self.cb_add_proton.clear(); self.cb_add_proton.addItems([""] + core.list_proton_runners()); self.cb_add_proton.setEditText(cp)
        for cb in (self.cb_tool_slug, self.cb_mp_slug):
            cur = cb.currentData(); cb.blockSignals(True); cb.clear()
            for g in self._games: cb.addItem(f"{g.get('name', g['_slug'])} ({g['_slug']})", g["_slug"])
            ti = cb.findData(cur)
            if ti >= 0: cb.setCurrentIndex(ti)
            cb.blockSignals(False)
        self.refresh_lutris(); self._populate_manage_table(); self._populate_handlers_table(); self._populate_plugins()

    def refresh_lutris(self): self._lutris_rows = core.list_lutris_games(); self._populate_lutris_table()

    def _populate_lutris_table(self):
        q = self.ed_lsearch.text().strip().lower()
        rows = [r for r in self._lutris_rows if (not q) or (q in r["name"].lower()) or (q in r["slug"].lower())]
        self.lutris_table.setRowCount(len(rows))
        for i, r in enumerate(rows):
            st = "Added" if (r["slug"] in self._existing_slugs or r["slug"] in self._existing_lslugs) else ("Ready" if r["installed"] else "Not installed")
            for c, val in enumerate((r["name"], r["slug"], r["runner"], st)): self.lutris_table.setItem(i, c, QTableWidgetItem(val))

    def _populate_manage_table(self):
        self.mgr_table.setRowCount(len(self._games))
        for i, g in enumerate(self._games):
            sg = g["_slug"]; ab, sb = core.get_game_disk_usage(sg)
            for c, val in enumerate((str(g.get("name", sg)), sg, "Native" if g.get("native", False) else "Proton", core.fmt_size(ab), core.fmt_size(sb))):
                self.mgr_table.setItem(i, c, QTableWidgetItem(val))

    def _populate_handlers_table(self):
        rows = core.list_handlers(); self.handlers_table.setRowCount(len(rows))
        for i, h in enumerate(rows):
            for c, val in enumerate((h["name"], h["kind"], core.fmt_size(h["size"]), h["path"])): self.handlers_table.setItem(i, c, QTableWidgetItem(val))

    def _populate_plugins(self):
        sg = str(self.cb_mp_slug.currentData() or ""); items = core.list_overlay_plugins(sg) if sg else []
        self.plugins_table.setRowCount(len(items))
        for i, it in enumerate(items):
            self.plugins_table.setItem(i, 0, QTableWidgetItem(it["name"])); self.plugins_table.setItem(i, 1, QTableWidgetItem("Yes" if it["enabled"] else "No"))

    def _on_lutris_selected(self):
        r = self.lutris_table.currentRow()
        if r < 0: return
        its, itr = self.lutris_table.item(r, 1), self.lutris_table.item(r, 2)
        if its: self.ed_target.setText(its.text())
        self._sel_runner = itr.text().strip().lower() if itr else ""

    def _pick_direct_file(self):
        fp, _ = QFileDialog.getOpenFileName(self, "Select Game File", core.HOME, "Games (*.exe *.AppImage *.appimage *.yml *.yaml *.sh);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if fp: self.ed_target.setText(fp); self._sel_runner = ""

    def _pick_add_proton(self):
        dp = QFileDialog.getExistingDirectory(self, "Select Proton Folder", core.RUNNERS_WINE_DIR if os.path.isdir(core.RUNNERS_WINE_DIR) else core.HOME, QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontUseNativeDialog)
        if dp: self.cb_add_proton.setEditText(dp)

    def _run_add(self):
        tgt = self.ed_target.text().strip()
        if not tgt: QMessageBox.information(self, "Missing Input", "Select a game or file first."); return
        cmd = [os.path.join(core.BIN_DIR, "split-add"), tgt]
        if self.sp_add_p.value() > 0: cmd += ["--players", str(self.sp_add_p.value())]
        if self.ed_slug.text().strip(): cmd += ["--slug", self.ed_slug.text().strip()]
        ro = self.cb_add_runner.currentText()
        if ro in ("wine", "linux"): cmd += ["--runner", ro]
        elif not os.path.isfile(tgt) and self._sel_runner in ("wine", "linux"): cmd += ["--runner", self._sel_runner]
        if self.cb_add_proton.currentText().strip(): cmd += ["--proton", self.cb_add_proton.currentText().strip()]
        if self.cb_add_srt.currentText() != "auto": cmd += ["--steam-runtime", self.cb_add_srt.currentText()]
        ap = self.ed_add_appid.text().strip()
        if ap:
            if not ap.isdigit(): QMessageBox.warning(self, "Error", "Steam AppID must be numeric."); return
            cmd += ["--appid", ap]
        gb = self.cb_add_gb.currentText()
        if gb != "auto":
            cmd += ["--goldberg", gb]
            if gb != "none": cmd += ["--gb-variant", self.cb_add_gbv.currentText()]
        cmd += ["--eos", self.cb_add_eos.currentText()]
        if self.ed_add_eosid.text().strip(): cmd += ["--eos-appid", self.ed_add_eosid.text().strip()]
        if self.cb_add_galaxy.currentText() != "auto": cmd += ["--galaxy", self.cb_add_galaxy.currentText()]
        if self.ed_add_galid.text().strip(): cmd += ["--galaxy-appid", self.ed_add_galid.text().strip()]
        for cb in (self.cb_add_net, self.cb_add_ovl, self.cb_add_layout, self.cb_add_dbus, self.cb_add_wl, self.cb_add_reg):
            if cb.currentText() != "auto": cmd.append("--" + cb.currentText())
        if self.cb_add_600p.isChecked(): cmd.append("--600p")
        if self.cb_add_rst.isChecked(): cmd.append("--reset-ids")
        self.runActionRequested.emit("split-add: " + os.path.basename(tgt), cmd, True)

    def _selected_mgr_slugs(self) -> list[str]:
        sm = self.mgr_table.selectionModel()
        if sm is None: return []
        out: list[str] = []
        for idx in sorted(sm.selectedRows(), key=lambda x: x.row()):
            it = self.mgr_table.item(idx.row(), 1)
            if it and it.text().strip() and it.text().strip() not in out: out.append(it.text().strip())
        return out

    def _run_upgrade(self, all_g: bool):
        cmd = [os.path.join(core.BIN_DIR, "split-upgrade")]
        if all_g: cmd.append("--all")
        else:
            sgs = self._selected_mgr_slugs()
            if not sgs: QMessageBox.information(self, "No Selection", "Select game(s) first."); return
            cmd += sgs
        if self.cb_upg_force.isChecked(): cmd.append("--force")
        if self.cb_upg_noctx.isChecked(): cmd.append("--no-context")
        self.runActionRequested.emit("split-upgrade", cmd, True)

    def _run_upgrade_appimage(self):
        sgs = self._selected_mgr_slugs()
        if len(sgs) != 1: QMessageBox.information(self, "Select One", "Select one AppImage game."); return
        fp, _ = QFileDialog.getOpenFileName(self, "Select AppImage", core.HOME, "AppImage (*.AppImage *.appimage);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if fp:
            cmd = [os.path.join(core.BIN_DIR, "split-upgrade"), sgs[0], "--appimage", fp]
            if self.cb_upg_noctx.isChecked(): cmd.append("--no-context")
            self.runActionRequested.emit("Upgrade AppImage: " + sgs[0], cmd, True)

    def _run_upgrade_goldberg(self, pick_dir: bool):
        src = QFileDialog.getExistingDirectory(self, "Select Goldberg Folder", core.HOME, QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontUseNativeDialog) if pick_dir else QFileDialog.getOpenFileName(self, "Select Goldberg Archive", core.HOME, "Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)[0]
        if not src: return
        cmd = [os.path.join(core.BIN_DIR, "split-upgrade"), "--goldberg", src, "--all"]
        if self.cb_upg_force.isChecked(): cmd.append("--force")
        if self.cb_upg_noctx.isChecked(): cmd.append("--no-context")
        self.runActionRequested.emit("Upgrade Goldberg", cmd, True)

    def set_prune_keep(self, n): self._prune_keep = core.safe_int(n, self._prune_keep, 0, 50); self.sp_prune_keep.setValue(self._prune_keep)
    def _run_prune_backups(self):
        cmd = [os.path.join(core.BIN_DIR, "split-upgrade"), "--prune-backups", str(self.sp_prune_keep.value())]
        if self.cb_upg_noctx.isChecked(): cmd.append("--no-context")
        self.runActionRequested.emit("Prune backups", cmd, True)

    def _copy_net_cmd(self):
        cb = QApplication.clipboard()
        if cb is not None: cb.setText("split-upgrade --net")
        QMessageBox.information(self, "Copied", "Copied 'split-upgrade --net' (requires sudo in terminal).")

    def _run_remove(self, delete_saves: bool):
        sgs = self._selected_mgr_slugs()
        if len(sgs) != 1: QMessageBox.information(self, "Select One", "Select one game to remove."); return
        sg = sgs[0]; ab, sb = core.get_game_disk_usage(sg)
        if not delete_saves:
            if QMessageBox.question(self, "Remove Game", f"Remove {sg}?\nFreed: {core.fmt_size(ab)}\nSaves ({core.fmt_size(sb)}) KEPT.") != QMessageBox.StandardButton.Yes: return
            cmd = [os.path.join(core.BIN_DIR, "split-remove"), sg, "--keep-saves"]
        else:
            if QMessageBox.warning(self, "Delete Saves?", f"Permanently delete {sg} overlay saves ({core.fmt_size(sb)})?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) != QMessageBox.StandardButton.Yes: return
            if QMessageBox.critical(self, "Final Confirm", f"Cannot be undone! Delete saves for {sg}?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) != QMessageBox.StandardButton.Yes: return
            cmd = [os.path.join(core.BIN_DIR, "split-remove"), sg, "--delete-saves", "--yes"]
        self.runActionRequested.emit("split-remove: " + sg, cmd, True)

    def _import_recipe(self):
        fp, _ = QFileDialog.getOpenFileName(self, "Select Recipe JSON/ZIP", core.HOME, "Recipes (*.json *.zip);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if not fp: return
        sg, ok = QInputDialog.getText(self, "Recipe Slug", "Target slug:", text=str(self.cb_tool_slug.currentData() or ""))
        if ok and self._valid_slug(sg.strip()): self.runActionRequested.emit("Import recipe", [os.path.join(core.BIN_DIR, "split-recipe"), "--import", fp, sg.strip()], True)

    def _export_recipe(self):
        sg = str(self.cb_tool_slug.currentData() or "")
        if not sg: return
        op, _ = QFileDialog.getSaveFileName(self, "Export Recipe ZIP", os.path.join(core.HOME, f"{sg}-recipe.zip"), "ZIP (*.zip)", "", QFileDialog.Option.DontUseNativeDialog)
        if op: self.runActionRequested.emit("Export recipe", [os.path.join(core.BIN_DIR, "split-recipe"), "--export", sg, op], True)

    def _new_template(self):
        sg, ok = QInputDialog.getText(self, "New Template", "Game slug:", text=str(self.cb_tool_slug.currentData() or ""))
        if not ok or not self._valid_slug(sg.strip()): return
        os.makedirs(core.HANDLERS_DIR, exist_ok=True); op = os.path.join(core.HANDLERS_DIR, f"{sg.strip()}.json")
        if not os.path.exists(op):
            open(op, "w", encoding="utf-8").write(json.dumps({"copy_files": [], "patches": [{"type": "ini", "file": "config.ini", "section": "Display", "key": "Width", "value": "{iw}"}], "delete_on_close": []}, indent=2) + "\n")
        self._populate_handlers_table(); QDesktopServices.openUrl(QUrl.fromLocalFile(op))

    def _fetch_index(self):
        def_u = str(core.load_ui_cfg().get("recipe_index_url", "") or "")
        url, ok = QInputDialog.getText(self, "Fetch Recipe Index", "HTTPS index URL:", text=def_u)
        if ok and url.strip().lower().startswith("https://"): self.runActionRequested.emit("split-recipe --fetch-index", [os.path.join(core.BIN_DIR, "split-recipe"), "--fetch-index", url.strip()], True)

    def _sel_handler(self) -> str:
        r = self.handlers_table.currentRow(); it = self.handlers_table.item(r, 3) if r >= 0 else None
        return it.text().strip() if it else ""

    def _open_handler(self):
        p = self._sel_handler()
        if p and os.path.exists(p): QDesktopServices.openUrl(QUrl.fromLocalFile(p))

    def _delete_handler(self):
        p = self._sel_handler()
        if not p or not os.path.exists(p) or os.path.islink(p): return
        br, rp = os.path.realpath(core.HANDLERS_DIR), os.path.realpath(p)
        if os.path.commonpath([rp, br]) != br or rp == br: return
        if QMessageBox.question(self, "Delete", f"Delete {os.path.basename(rp)}?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) == QMessageBox.StandardButton.Yes:
            shutil.rmtree(rp) if os.path.isdir(rp) else os.remove(rp); self._populate_handlers_table()

    def _enable_bepinex(self):
        sg = str(self.cb_mp_slug.currentData() or "")
        if not sg: return
        fp, _ = QFileDialog.getOpenFileName(self, "Optional BepInEx ZIP (Cancel=use cached tools/)", core.HOME, "ZIP (*.zip);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        cmd = [os.path.join(core.BIN_DIR, "split-modpack"), "--enable-bepinex", sg] + (["--archive", fp] if fp else [])
        self.runActionRequested.emit("Enable BepInEx", cmd, True)

    def _install_plugin(self):
        sg = str(self.cb_mp_slug.currentData() or "")
        if not sg: return
        fp, _ = QFileDialog.getOpenFileName(self, "Select Plugin ZIP/DLL", core.HOME, "Plugins (*.zip *.dll);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if fp: self.runActionRequested.emit("Install plugin", [os.path.join(core.BIN_DIR, "split-modpack"), "--install-plugin", sg, fp], True)

    def _eoslan(self, state: str):
        sg = str(self.cb_mp_slug.currentData() or "")
        if sg: self.runActionRequested.emit(f"EOSLAN {state}", [os.path.join(core.BIN_DIR, "split-modpack"), "--set-eoslan-env", sg, state], True)

    def _sel_plugin(self) -> tuple[str, bool]:
        r = self.plugins_table.currentRow()
        if r < 0: return "", False
        it0, it1 = self.plugins_table.item(r, 0), self.plugins_table.item(r, 1)
        return (it0.text().strip() if it0 else ""), (it1.text() == "Yes" if it1 else False)

    def _toggle_plugin(self):
        sg = str(self.cb_mp_slug.currentData() or ""); nm, en = self._sel_plugin()
        if sg and nm: self.runActionRequested.emit("Toggle plugin", [os.path.join(core.BIN_DIR, "split-modpack"), "--toggle-plugin", sg, nm, "off" if en else "on"], True)

    def _remove_plugin(self):
        sg = str(self.cb_mp_slug.currentData() or ""); nm, _ = self._sel_plugin()
        if sg and nm and QMessageBox.question(self, "Remove Plugin", f"Remove {nm}?", QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, QMessageBox.StandardButton.No) == QMessageBox.StandardButton.Yes:
            self.runActionRequested.emit("Remove plugin", [os.path.join(core.BIN_DIR, "split-modpack"), "--remove-plugin", sg, nm], True)

    def _pick_vdf(self):
        fp, _ = QFileDialog.getOpenFileName(self, "Select shortcuts.vdf", os.path.join(core.HOME, ".local/share/Steam"), "VDF (*.vdf);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if fp: self.ed_sc_vdf.setText(fp)

    def _run_steam_shortcut(self):
        sg = str(self.cb_tool_slug.currentData() or "")
        if not sg: return
        cmd = [os.path.join(core.BIN_DIR, "split-steam-shortcut"), sg]
        if self.cb_sc_force.isChecked(): cmd.append("--force")
        if self.ed_sc_vdf.text().strip(): cmd += ["--vdf", self.ed_sc_vdf.text().strip()]
        self.runActionRequested.emit("Steam shortcut", cmd, True)

    def _run_remote(self, flag: str):
        sg = str(self.cb_tool_slug.currentData() or "")
        if sg: self.runActionRequested.emit(f"split-remote {flag}", [os.path.join(core.BIN_DIR, "split-remote"), flag, sg, str(self.sp_stream_slot.value())], True)

    def _run_stream_cleanup(self):
        sg = str(self.cb_tool_slug.currentData() or "")
        if sg: self.runActionRequested.emit("split-remote --cleanup", [os.path.join(core.BIN_DIR, "split-remote"), "--cleanup", sg], True)

    def _dep_install_url(self):
        url = self.ed_dep_url.text().strip()
        if not url.lower().startswith("https://"): QMessageBox.warning(self, "Invalid URL", "Use an https:// URL."); return
        cmd = [os.path.join(core.BIN_DIR, "split-deps"), "--install-archive", "--url", url, "--dest", self.cb_dep_dest.currentText()]
        if self.ed_dep_sha.text().strip(): cmd += ["--sha256", self.ed_dep_sha.text().strip()]
        self.runActionRequested.emit("Install dep (URL)", cmd, True)

    def _dep_install_file(self):
        fp, _ = QFileDialog.getOpenFileName(self, "Select Archive", core.HOME, "Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar);;All (*)", "", QFileDialog.Option.DontUseNativeDialog)
        if not fp: return
        cmd = [os.path.join(core.BIN_DIR, "split-deps"), "--install-file", fp, "--dest", self.cb_dep_dest.currentText()]
        if self.ed_dep_sha.text().strip(): cmd += ["--sha256", self.ed_dep_sha.text().strip()]
        self.runActionRequested.emit("Install dep (file)", cmd, True)
