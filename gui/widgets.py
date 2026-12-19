import os
from PySide6.QtCore import QRect, QSize, Qt, Signal
from PySide6.QtGui import QColor, QFont, QFontMetrics, QIcon, QLinearGradient, QPainter, QPen, QPixmap
from PySide6.QtWidgets import QFrame, QHBoxLayout, QLabel, QSizePolicy, QVBoxLayout, QWidget
import theme

def make_app_icon():
    pm = QPixmap(64, 64)
    pm.fill(QColor("#00000000"))
    p = QPainter(pm)
    p.setRenderHint(QPainter.RenderHint.Antialiasing, True)
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(QColor("#141821"))
    p.drawRoundedRect(QRect(2, 2, 60, 60), 14, 14)
    p.setBrush(QColor("#4f8cff"))
    p.drawRoundedRect(QRect(10, 12, 20, 40), 5, 5)
    p.setBrush(QColor("#22c55e"))
    p.drawRoundedRect(QRect(34, 12, 20, 40), 5, 5)
    p.end()
    return QIcon(pm)

def make_cover_pixmap(path, title, w, h, kind="cover"):
    pm = QPixmap(w, h)
    pm.fill(QColor("#151923"))
    if path and os.path.isfile(path):
        src = QPixmap(path)
        if not src.isNull():
            if kind == "cover":
                scaled = src.scaled(w, h, Qt.AspectRatioMode.KeepAspectRatioByExpanding, Qt.TransformationMode.SmoothTransformation)
                sx = max(0, (scaled.width() - w) // 2)
                sy = 0 if scaled.height() > h and scaled.height() - h <= 40 else max(0, (scaled.height() - h) // 3)
                return scaled.copy(sx, sy, w, h)
            scaled = src.scaled(w - 8, h - 8, Qt.AspectRatioMode.KeepAspectRatio, Qt.TransformationMode.SmoothTransformation)
            p = QPainter(pm)
            p.drawPixmap((w - scaled.width()) // 2, (h - scaled.height()) // 2, scaled)
            p.end()
            return pm
    p = QPainter(pm)
    p.setRenderHint(QPainter.RenderHint.Antialiasing, True)
    seed = sum(ord(c) for c in (title or "G"))
    c1 = theme.PLAYER_COLORS[seed % len(theme.PLAYER_COLORS)]
    g = QLinearGradient(0, 0, w, h)
    g.setColorAt(0.0, QColor(c1).darker(175))
    g.setColorAt(1.0, QColor("#141822"))
    p.fillRect(QRect(0, 0, w, h), g)
    words = [x for x in (title or "G").split() if x]
    abbr = (words[0][0] + (words[1][0] if len(words) > 1 else (words[0][1] if len(words[0]) > 1 else ""))).upper() if words else "SP"
    f = QFont(); f.setPointSize(30); f.setBold(True)
    p.setFont(f)
    p.setPen(QColor(255, 255, 255, 215))
    p.drawText(QRect(0, 0, w, h), int(Qt.AlignmentFlag.AlignCenter), abbr)
    p.end()
    return pm

class LayoutPreviewWidget(QWidget):
    pairSwapRequested = Signal(int, int)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._slots = []
        self._picked = -1
        self._rects = []
        self._mon_label = "1920x1080"
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Fixed)
        self.setCursor(Qt.CursorShape.PointingHandCursor)

    def sizeHint(self):
        return QSize(336, 158)

    def minimumSizeHint(self):
        return QSize(240, 128)

    def set_layout_data(self, slots, mon_label):
        self._slots = list(slots or [])
        self._mon_label = mon_label or ""
        if self._picked >= len(self._slots): self._picked = -1
        self.update()

    def clear_pick(self):
        self._picked = -1; self.update()

    def mousePressEvent(self, event):
        if event.button() != Qt.MouseButton.LeftButton or len(self._slots) < 2: return
        pt = event.position().toPoint()
        hit = -1
        for rc, idx in self._rects:
            if rc.contains(pt): hit = idx; break
        if hit < 0: return
        if len(self._slots) == 2:
            self.pairSwapRequested.emit(0, 1); self._picked = -1
        elif self._picked < 0:
            self._picked = hit
        elif self._picked == hit:
            self._picked = -1
        else:
            a, b = self._picked, hit; self._picked = -1
            self.pairSwapRequested.emit(a, b)
        self.update()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing, True)
        w, h = self.width(), self.height()
        p.setPen(QPen(QColor("#2e3548"), 1))
        p.setBrush(QColor("#10131a"))
        p.drawRoundedRect(QRect(1, 1, w - 2, h - 2), 10, 10)
        self._rects = []
        if not self._slots: p.end(); return
        min_x = min(s["x"] for s in self._slots)
        min_y = min(s["y"] for s in self._slots)
        max_x = max(s["x"] + s["w"] for s in self._slots)
        max_y = max(s["y"] + s["h"] for s in self._slots)
        tw = max(1, max_x - min_x); th = max(1, max_y - min_y)
        pad_x, pad_top, pad_bot = 12, 22, 10
        aw = max(40, w - pad_x * 2); ah = max(40, h - pad_top - pad_bot)
        sc = min(aw / float(tw), ah / float(th))
        ox = pad_x + int((aw - tw * sc) / 2.0); oy = pad_top + int((ah - th * sc) / 2.0)
        hdr_f = QFont(); hdr_f.setPointSize(8); hdr_f.setBold(True)
        p.setFont(hdr_f); p.setPen(QColor("#7f8aa3"))
        p.drawText(QRect(8, 3, w - 16, 16), int(Qt.AlignmentFlag.AlignCenter), self._mon_label)
        for idx, s in enumerate(self._slots):
            rx = ox + int(round((s["x"] - min_x) * sc)) + 2
            ry = oy + int(round((s["y"] - min_y) * sc)) + 2
            rw = max(24, int(round(s["w"] * sc)) - 4)
            rh = max(24, int(round(s["h"] * sc)) - 4)
            rc = QRect(rx, ry, rw, rh); self._rects.append((rc, idx))
            col = QColor(theme.PLAYER_COLORS[idx % len(theme.PLAYER_COLORS)])
            fill = QColor(col.red(), col.green(), col.blue(), 68 if idx != self._picked else 120)
            pen_c = QColor("#ffffff") if idx == self._picked else col
            p.setPen(QPen(pen_c, 2 if idx == self._picked else 1)); p.setBrush(fill)
            p.drawRoundedRect(rc, 6, 6)
            tf = QFont(); tf.setPointSize(9); tf.setBold(True)
            sf = QFont(); sf.setPointSize(8)
            top_txt = QFontMetrics(tf).elidedText("P" + str(s["slot"]) + " · " + s.get("profile", ""), Qt.TextElideMode.ElideRight, rw - 8)
            res_txt = str(s["w"]) + "x" + str(s["h"])
            if s.get("stretch"): res_txt = str(s["iw"]) + "x" + str(s["ih"]) + " -> " + res_txt
            pad_txt = QFontMetrics(sf).elidedText(s.get("pad_short", "no pad"), Qt.TextElideMode.ElideRight, rw - 8)
            cy = ry + (rh // 2)
            p.setFont(tf); p.setPen(QColor("#f5f7fc"))
            p.drawText(QRect(rx + 4, cy - 20, rw - 8, 16), int(Qt.AlignmentFlag.AlignCenter), top_txt)
            p.setFont(sf); p.setPen(QColor("#d2dcf0"))
            p.drawText(QRect(rx + 4, cy - 4, rw - 8, 15), int(Qt.AlignmentFlag.AlignCenter), res_txt)
            if rh >= 52:
                p.setPen(QColor("#9eb0d1"))
                p.drawText(QRect(rx + 4, cy + 11, rw - 8, 14), int(Qt.AlignmentFlag.AlignCenter), pad_txt)
        p.end()

class GameCardWidget(QFrame):
    clicked = Signal(str)

    def __init__(self, cfg, art_path, art_kind="cover", parent=None):
        super().__init__(parent)
        self.slug = cfg["_slug"]
        self.setObjectName("GameCard")
        self.setProperty("selected", "false")
        self.setFixedSize(196, 314)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        lay = QVBoxLayout(self); lay.setContentsMargins(10, 10, 10, 10); lay.setSpacing(6)
        self.img_lbl = QLabel()
        self.img_lbl.setFixedSize(172, 212)
        self.img_lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.img_lbl.setStyleSheet("background:#11141c; border:1px solid #2a3040; border-radius:6px;")
        gname = str(cfg.get("name", self.slug))
        self.img_lbl.setPixmap(make_cover_pixmap(art_path, gname, 170, 210, art_kind))
        lay.addWidget(self.img_lbl, 0, Qt.AlignmentFlag.AlignHCenter)
        self.title_lbl = QLabel(gname)
        self.title_lbl.setWordWrap(True)
        self.title_lbl.setStyleSheet("font-size:13px; font-weight:700; color:#f2f5fb; background:transparent;")
        self.title_lbl.setFixedHeight(34)
        self.title_lbl.setAlignment(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter)
        lay.addWidget(self.title_lbl)
        brow = QHBoxLayout(); brow.setSpacing(4)
        runner_lbl = QLabel("Native" if cfg.get("native", False) else "Proton"); runner_lbl.setObjectName("Badge")
        brow.addWidget(runner_lbl)
        if cfg.get("netns", False):
            nl = QLabel("netns"); nl.setObjectName("BadgeNet"); brow.addWidget(nl)
        if cfg.get("goldberg_mode", "none") != "none":
            gl = QLabel("GB"); gl.setObjectName("Badge"); brow.addWidget(gl)
        if cfg.get("eos_mode", "none") != "none":
            el = QLabel("EOS"); el.setObjectName("Badge"); brow.addWidget(el)
        brow.addStretch(1); lay.addLayout(brow)
        self.state_lbl = QLabel("READY"); self.state_lbl.setObjectName("Badge")
        self.state_lbl.setAlignment(Qt.AlignmentFlag.AlignCenter); self.state_lbl.setFixedHeight(20)
        lay.addWidget(self.state_lbl)

    def mousePressEvent(self, event):
        if event.button() == Qt.MouseButton.LeftButton: self.clicked.emit(self.slug)

    def set_selected(self, val):
        self.setProperty("selected", "true" if val else "false")
        self.style().unpolish(self); self.style().polish(self)

    def set_running(self, running, info=""):
        if running:
            self.state_lbl.setText("RUNNING" + (" · " + info if info else ""))
            self.state_lbl.setObjectName("BadgeRun")
        else:
            self.state_lbl.setText("READY"); self.state_lbl.setObjectName("Badge")
        self.state_lbl.style().unpolish(self.state_lbl); self.state_lbl.style().polish(self.state_lbl)
