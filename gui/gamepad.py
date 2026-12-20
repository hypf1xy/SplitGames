import errno, select, time
from PySide6.QtCore import QObject, QTimer, Signal
try:
    import evdev
    from evdev import ecodes
    HAS_EVDEV = True
except Exception:
    evdev = None; ecodes = None; HAS_EVDEV = False

def _btn_label(code):
    if not ecodes: return str(code)
    if code == ecodes.BTN_SOUTH: return "A (BTN_SOUTH)"
    if code == ecodes.BTN_EAST: return "B (BTN_EAST)"
    if code == ecodes.BTN_NORTH: return "X (BTN_X/NORTH)"
    if code == ecodes.BTN_WEST: return "Y (BTN_Y/WEST)"
    val = ecodes.bytype.get(ecodes.EV_KEY, {}).get(code)
    if isinstance(val, (tuple, list)):
        for nm in ("BTN_TL", "BTN_TR", "BTN_SELECT", "BTN_START", "BTN_MODE", "BTN_THUMBL", "BTN_THUMBR"):
            if nm in val: return nm
        return str(val[0]) if val else str(code)  # ty: ignore[redundant-condition]
    return str(val) if val else str(code)

def _abs_label(code):
    if not ecodes: return str(code)
    val = ecodes.bytype.get(ecodes.EV_ABS, {}).get(code)
    if isinstance(val, (tuple, list)): return str(val[0]) if val else str(code)  # ty: ignore[redundant-condition]
    return str(val) if val else str(code)

class GamepadMonitor(QObject):
    padEvent = Signal(str, str, str)
    navAction = Signal(str)
    statusChanged = Signal(str)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._devs = {}
        self._test_on = False
        self._nav_on = False
        self._nav_paused = False
        self._last_nav = {}
        self._hat_state = {}
        self._trig_state = {}
        self._last_want = set()
        self._timer = QTimer(self)
        self._timer.setInterval(40)
        self._timer.timeout.connect(self._poll)

    def available(self): return HAS_EVDEV

    def configure(self, test_on, nav_on, pad_paths, nav_paused=False):
        self._test_on = bool(test_on)
        self._nav_on = bool(nav_on)
        self._nav_paused = bool(nav_paused)
        need = (self._test_on or (self._nav_on and not self._nav_paused)) and HAS_EVDEV
        if not need: self.stop(); return
        want = [p for p in (pad_paths or []) if p]
        want_set = set(want)
        if want_set != self._last_want:
            self._last_want = want_set
            self._open_paths(want)
        if self._devs and not self._timer.isActive(): self._timer.start()
        elif not self._devs: self._timer.stop()

    def _open_paths(self, paths):
        self._close_all(); errs = []
        if evdev is None: return
        for p in paths:
            try:
                try: dev = evdev.InputDevice(p, readonly=True)
                except TypeError: dev = evdev.InputDevice(p)
                self._devs[p] = dev
            except Exception as e: errs.append(p + ": " + str(e))
        if self._devs:
            msg = str(len(self._devs)) + " controller(s) listening"
            if errs: msg += " (warning: " + str(len(errs)) + " failed to open)"
            self.statusChanged.emit(msg)
        elif errs: self.statusChanged.emit("Failed to open controller: " + errs[0])
        else: self.statusChanged.emit("No controllers connected.")

    def _close_all(self):
        for dev in list(self._devs.values()):
            try: dev.close()
            except Exception: pass
        self._devs.clear(); self._hat_state.clear(); self._trig_state.clear()

    def reset_retry(self):
        self._last_want.clear()

    def stop(self):
        self._timer.stop()
        self._close_all()
        self._last_want.clear()

    def _emit_nav(self, act, key, cooldown=0.22):
        if not (self._nav_on and not self._nav_paused): return
        now = time.monotonic()
        if now - self._last_nav.get(key, 0.0) < cooldown: return
        self._last_nav[key] = now; self.navAction.emit(act)

    def _poll(self):
        if not self._devs: self._timer.stop(); return
        if ecodes is None: return
        fd_map = {}
        for path, dev in list(self._devs.items()):
            try: fd_map[dev.fd] = (path, dev)
            except Exception: self._devs.pop(path, None)
        if not fd_map: return
        try: rd, _, _ = select.select(list(fd_map.keys()), [], [], 0.0)
        except (OSError, ValueError): return
        dead = []
        for fd in rd:
            path, dev = fd_map[fd]
            try:
                for ev in dev.read():
                    if ev.type == ecodes.EV_KEY and ev.value == 1:
                        lbl = _btn_label(ev.code)
                        if self._test_on: self.padEvent.emit(path, "btn", lbl)
                        # Xbox / xpad (8BitDo 2C X-Input): BTN_X==BTN_NORTH(0x133), BTN_Y==BTN_WEST(0x134)
                        if ev.code == ecodes.BTN_SOUTH: self._emit_nav("confirm", "ok", 0.45)
                        elif ev.code == ecodes.BTN_EAST: self._emit_nav("back", "back", 0.3)
                        elif ev.code == ecodes.BTN_NORTH: self._emit_nav("layout", "lay", 0.3)
                        elif ev.code == ecodes.BTN_WEST: self._emit_nav("swap", "swap", 0.3)
                        elif hasattr(ecodes, "BTN_DPAD_LEFT") and ev.code == ecodes.BTN_DPAD_LEFT: self._emit_nav("left", "lr")
                        elif hasattr(ecodes, "BTN_DPAD_RIGHT") and ev.code == ecodes.BTN_DPAD_RIGHT: self._emit_nav("right", "lr")
                        elif hasattr(ecodes, "BTN_DPAD_UP") and ev.code == ecodes.BTN_DPAD_UP: self._emit_nav("up", "ud")
                        elif hasattr(ecodes, "BTN_DPAD_DOWN") and ev.code == ecodes.BTN_DPAD_DOWN: self._emit_nav("down", "ud")
                    elif ev.type == ecodes.EV_ABS:
                        if ev.code == ecodes.ABS_HAT0X:
                            prev = self._hat_state.get((path, "x"), 0)
                            self._hat_state[(path, "x")] = ev.value
                            if ev.value != 0 and prev != ev.value:
                                if self._test_on: self.padEvent.emit(path, "axis", "DPAD_RIGHT" if ev.value > 0 else "DPAD_LEFT")
                                self._emit_nav("right" if ev.value > 0 else "left", "lr")
                        elif ev.code == ecodes.ABS_HAT0Y:
                            prev = self._hat_state.get((path, "y"), 0)
                            self._hat_state[(path, "y")] = ev.value
                            if ev.value != 0 and prev != ev.value:
                                if self._test_on: self.padEvent.emit(path, "axis", "DPAD_DOWN" if ev.value > 0 else "DPAD_UP")
                                self._emit_nav("down" if ev.value > 0 else "up", "ud")
                        elif ev.code in (ecodes.ABS_Z, ecodes.ABS_RZ) and self._test_on:
                            try: _mx = int(dev.absinfo(ev.code).max) or 255
                            except Exception: _mx = 255
                            _on = (ev.value >= max(1, int(_mx * 0.7)))
                            _tk = (path, ev.code)
                            if _on and not self._trig_state.get(_tk, False):
                                self.padEvent.emit(path, "axis", _abs_label(ev.code) + (" (LT)" if ev.code == ecodes.ABS_Z else " (RT)"))
                            self._trig_state[_tk] = _on
            except BlockingIOError: continue
            except OSError as e:
                if e.errno in (errno.ENODEV, errno.EIO, errno.EBADF): dead.append(path)
        for p in dead:
            dv = self._devs.pop(p, None)
            if dv:
                try: dv.close()
                except Exception: pass
            self.statusChanged.emit("Controller disconnected: " + p)
