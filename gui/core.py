import sys
import math
from typing import Any
import copy, glob, json, os, re, shutil, sqlite3, subprocess, tempfile, time

NL = chr(10)
HOME = os.path.expanduser("~")
BASE = os.path.join(HOME, ".local/share/split-screen")
GAMES_DIR = os.path.join(BASE, "games")
PROFILES_DIR = os.path.join(BASE, "profiles")
PREFIXES_DIR = os.path.join(BASE, "prefixes")
TMP_DIR = os.path.join(BASE, "tmp")
BACKUPS_DIR = os.path.join(BASE, "backups")
HANDLERS_DIR = os.path.join(BASE, "handlers")
TOOLS_DIR = os.path.join(BASE, "tools")
PAD_ORDER_FILE = os.path.join(BASE, "pad_order.json")
BIN_DIR = os.path.join(HOME, ".local/bin")
LUTRIS_DIR = os.path.join(HOME, ".local/share/lutris")
LUTRIS_DB = os.path.join(LUTRIS_DIR, "pga.db")
LUTRIS_COVER = os.path.join(LUTRIS_DIR, "coverart")
LUTRIS_BANNER = os.path.join(LUTRIS_DIR, "banners")
LUTRIS_ICONS = os.path.join(LUTRIS_DIR, "icons")
RUNNERS_WINE_DIR = os.path.join(LUTRIS_DIR, "runners/wine")
XDG_RT = os.environ.get("XDG_RUNTIME_DIR", "/tmp")
SPLIT_RUN_DIR = os.path.join(XDG_RT, "split-run")
GUI_CFG_PATH = os.path.join(HOME, ".config/split-gui/ui.json")
BAGLAM_MD = os.path.join(HOME, "SplitScreen-Context.md")

SKIP_COMM = {"lutris", "fish", "zsh", "konsole", "kwin_wayland", "systemd", "fuse-overlayfs", "fusermount3", "game-performance", "game-performanc", "systemd-inhibit", "powerprofilesctl", "powerprofilesct", "tlpctl"}
SKIP_SCRIPTS = {"lutris", "split-run", "split-stop", "split-tile", "split-add", "split-register", "split-remove", "split-update", "split-upgrade", "split-gui", "split-audio", "split-chord", "split-handler.py", "split-steam-shortcut", "split-stream", "split-backdrop", "split-tui", "split-deps", "split-modpack", "split-recipe", "split-emu-cfg", "split-remote"}

def resolve_goldberg_root():
    eg = os.environ.get("SPLIT_GOLDBERG_DIR", "").strip()
    if eg and os.path.isdir(eg): return eg
    lg = os.path.join(BASE, "goldberg")
    if os.path.isdir(lg): return lg
    return os.path.join(BASE, "goldberg")

def clean_env():
    e = dict(os.environ)
    if "LD_LIBRARY_PATH" in e:
        lp = [x for x in e["LD_LIBRARY_PATH"].split(":") if x and "/lutris/runtime/" not in x]
        if lp: e["LD_LIBRARY_PATH"] = ":".join(lp)
        else: e.pop("LD_LIBRARY_PATH", None)
    for k in ("SPLIT_SESSION", "SPLIT_GAME", "MANGOHUD", "MANGOHUD_CONFIG", "MANGOHUD_DLSYM", "ENABLE_VKBASALT", "ENABLE_GAMESCOPE_WSI", "LD_PRELOAD", "QT_QPA_PLATFORM", "QT_STYLE_OVERRIDE"):
        e.pop(k, None)
    return e

def atomic_write_json(path, data):
    d = os.path.dirname(os.path.abspath(path))
    os.makedirs(d, exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix=".tmp_", dir=d)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=2, ensure_ascii=False)
            f.write(NL)
        os.replace(tmp, path)
    except Exception:
        try: os.unlink(tmp)
        except OSError: pass
        raise

def save_game_json(slug, data):
    path = os.path.join(GAMES_DIR, slug + ".json")
    if os.path.isfile(path):
        os.makedirs(BACKUPS_DIR, exist_ok=True)
        shutil.copy2(path, os.path.join(BACKUPS_DIR, slug + ".json.bak." + str(int(time.time()))))
    clean = {k: v for k, v in data.items() if not str(k).startswith("_")}
    atomic_write_json(path, clean)
    return path

DEFAULT_UI_CFG: dict[str, Any] = {
    "width": 1280,
    "height": 820,
    "hide_on_launch": False,
    "minimize_on_close": True,
    "log_open": False,
    "pad_nav": False,
    "default_use_gamescope": True,
    "prune_backups_keep": 2,
    "warn_unsaved_nav": True,
    "default_profiles": ["Player1", "Player2", "Player3", "Player4"],
    "default_proton": "Proton-GE Latest",
    "default_players": 2,
    "default_vertical_2p": True,
    "default_single_monitor_split": False,
    "default_force_16_9": False,
    "default_render_w": 1280,
    "default_render_h": 720,
    "default_scaler": "",
    "default_stretch_wide": False,
    "default_lowres_600p": False,
    "default_fps_limit": 60,
    "default_mangohud_af": 16,
    "default_vkbasalt": "auto",
    "default_grab_cursor": False,
    "default_pause_between_starts": 1.0,
    "default_auto_register": True,
    "default_wow64": "auto",
    "default_sony_xinput": True,
    "default_hidraw": "auto",
    "default_goldberg_mode": "auto",
    "default_goldberg_variant_win": "experimental",
    "default_goldberg_variant_linux": "regular",
    "default_eos_mode": "auto",
    "default_netns_mode": "auto",
    "default_isolate_tmp": False,
    "default_isolate_dbus": False,
    "default_expose_wayland": False,
    "default_isolate_dev": False,
    "default_no_overlay_mode": "auto",
    "default_steam_runtime": "auto",
    "ui_theme": "midnight",
    "recipe_index_url": "",
    "emergency_shortcut": "Meta+Shift+Escape",
    "default_wm_backend": "auto",
    "default_border_color": "",
    "default_galaxy_mode": "auto",
    "default_net_backend": "auto",
    "default_layout_mode": "auto",
    "default_divider_px": 0,
    "default_hide_panels": False,
    "default_cpu_affinity": "",
    "default_exit_chord": True,
    "default_black_backdrop": False,
    "default_env": {},
}

def validate_profiles(profs):
    cleaned = []
    seen = set()
    for p in profs:
        s = str(p).strip()
        if not s:
            continue
        if s in (".", "..") or "/" in s or chr(92) in s:
            return None, f"Invalid profile name: {s}"
        if s in seen:
            return None, f"Duplicate profile name: {s}"
        seen.add(s)
        cleaned.append(s)
    if not cleaned:
        return None, "At least one profile name is required."
    return cleaned, ""

LAST_UI_CFG_ERR: str = ""

def safe_int(val: Any, fallback: int, lo: int | None = None, hi: int | None = None) -> int:
    if isinstance(val, bool):
        v = int(fallback)
    else:
        try:
            v = int(val)
        except (TypeError, ValueError):
            v = int(fallback)
    if lo is not None:
        v = max(lo, v)
    if hi is not None:
        v = min(hi, v)
    return v

def safe_float(val: Any, fallback: float, lo: float | None = None, hi: float | None = None) -> float:
    if isinstance(val, bool):
        v = float(fallback)
    else:
        try:
            v = float(val)
            if not math.isfinite(v):
                v = float(fallback)
        except (TypeError, ValueError):
            v = float(fallback)
    if lo is not None:
        v = max(lo, v)
    if hi is not None:
        v = min(hi, v)
    return v

def load_ui_cfg():
    global LAST_UI_CFG_ERR
    LAST_UI_CFG_ERR = ""
    def_cfg = copy.deepcopy(DEFAULT_UI_CFG)
    if os.path.isfile(GUI_CFG_PATH):
        try:
            with open(GUI_CFG_PATH, encoding="utf-8") as f:
                d = json.load(f)
            if isinstance(d, dict):
                def_cfg.update(d)
            else:
                LAST_UI_CFG_ERR = f"Invalid ui.json root type ({type(d).__name__}); using defaults."
                print(f"[split-gui] WARN: {LAST_UI_CFG_ERR}", file=sys.stderr)
        except (OSError, json.JSONDecodeError) as exc:
            LAST_UI_CFG_ERR = f"Failed to load {GUI_CFG_PATH}: {exc}"
            print(f"[split-gui] WARN: {LAST_UI_CFG_ERR}", file=sys.stderr)
    if not isinstance(def_cfg.get("default_profiles"), list):
        def_cfg["default_profiles"] = list(DEFAULT_UI_CFG["default_profiles"])
    if not isinstance(def_cfg.get("default_env"), dict):
        def_cfg["default_env"] = {}
    def_cfg["default_proton"] = "" if def_cfg.get("default_proton") is None else str(def_cfg.get("default_proton")).strip()
    def_cfg["default_scaler"] = "" if def_cfg.get("default_scaler") is None else str(def_cfg.get("default_scaler"))
    def_cfg["width"] = safe_int(def_cfg.get("width"), 1280, 1020, 7680)
    def_cfg["height"] = safe_int(def_cfg.get("height"), 820, 660, 4320)
    def_cfg["prune_backups_keep"] = safe_int(def_cfg.get("prune_backups_keep"), 2, 0, 50)
    def_cfg["default_players"] = safe_int(def_cfg.get("default_players"), 2, 1, 4)
    def_cfg["default_render_w"] = safe_int(def_cfg.get("default_render_w"), 1280, 320, 7680)
    def_cfg["default_render_h"] = safe_int(def_cfg.get("default_render_h"), 720, 240, 4320)
    def_cfg["default_fps_limit"] = safe_int(def_cfg.get("default_fps_limit"), 60, 0, 360)
    def_cfg["default_mangohud_af"] = safe_int(def_cfg.get("default_mangohud_af"), 16, 0, 16)
    def_cfg["default_pause_between_starts"] = safe_float(def_cfg.get("default_pause_between_starts"), 1.0, 0.0, 15.0)
    return def_cfg

def _save_ui_cfg_raw(d):
    atomic_write_json(GUI_CFG_PATH, d)


def save_ui_cfg(d):
    global LAST_UI_CFG_ERR
    if LAST_UI_CFG_ERR and os.path.isfile(GUI_CFG_PATH):
        bak = f"{GUI_CFG_PATH}.corrupt.{int(time.time())}"
        shutil.copy2(GUI_CFG_PATH, bak)
        print(f"[split-gui] Backed up corrupt ui.json to {bak}", file=sys.stderr)
    _save_ui_cfg_raw(d)
    LAST_UI_CFG_ERR = ""

def list_games():
    out = []
    if not os.path.isdir(GAMES_DIR): return out
    for fp in sorted(glob.glob(os.path.join(GAMES_DIR, "*.json"))):
        slug = os.path.basename(fp)[:-5]
        try:
            d = json.load(open(fp, encoding="utf-8"))
            if isinstance(d, dict):
                d["_slug"] = slug
                d["_path"] = fp
                out.append(d)
        except (OSError, json.JSONDecodeError) as exc:
            print(f"[split-gui] WARN: Skipping corrupt game config {fp}: {exc}", file=sys.stderr)
    out.sort(key=lambda x: str(x.get("name", x.get("_slug", ""))).lower())
    return out

def list_lutris_games():
    if not os.path.isfile(LUTRIS_DB): return []
    out = []
    try:
        con = sqlite3.connect("file:" + LUTRIS_DB + "?mode=ro", uri=True, timeout=5.0)
    except Exception:
        try: con = sqlite3.connect(LUTRIS_DB, timeout=5.0)
        except Exception: return []
    try:
        rows = con.execute("SELECT id, name, slug, runner, configpath, installed FROM games ORDER BY name COLLATE NOCASE").fetchall()
        for gid, name, slug, runner, cfgp, inst in rows:
            sg = str(slug or "")
            if "-split-screen" in sg: continue
            out.append({"id": gid, "name": str(name or sg), "slug": sg, "runner": str(runner or ""), "configpath": str(cfgp or ""), "installed": bool(inst)})
    except sqlite3.Error as exc:
        print(f"[split-gui] WARN: Lutris DB query failed: {exc}", file=sys.stderr)
    finally:
        try: con.close()
        except Exception: pass
    return out

def list_proton_runners():
    if not os.path.isdir(RUNNERS_WINE_DIR): return []
    dirs = [d for d in os.listdir(RUNNERS_WINE_DIR) if os.path.isdir(os.path.join(RUNNERS_WINE_DIR, d))]
    dirs.sort(key=lambda x: (0 if "proton-ge" in x.lower() else (1 if "proton-cachyos" in x.lower() else (2 if "proton" in x.lower() else 3)), x.lower()))
    return dirs

def dir_size(path):
    if not path or os.path.islink(path): return 0
    if os.path.isfile(path):
        try: return os.path.getsize(path)
        except OSError: return 0
    if not os.path.isdir(path): return 0
    tot = 0
    for r, _ds, fs in os.walk(path, followlinks=False):
        for fn in fs:
            fp = os.path.join(r, fn)
            if not os.path.islink(fp):
                try: tot += os.path.getsize(fp)
                except OSError: pass
    return tot

def fmt_size(b):
    if b >= 1024**3: return f"{b / 1024**3:.2f} GiB"
    if b >= 1024**2: return f"{b / 1024**2:.1f} MiB"
    if b >= 1024: return f"{b / 1024:.1f} KiB"
    return str(b) + " B"

def get_game_disk_usage(slug):
    app_b = dir_size(os.path.join(GAMES_DIR, slug + ".json")) + dir_size(os.path.join(GAMES_DIR, slug)) + dir_size(os.path.join(PREFIXES_DIR, slug))
    save_b = sum(dir_size(p) for p in glob.glob(os.path.join(PROFILES_DIR, "*", "gamesaves", slug)))
    return app_b, save_b

def find_artwork(slug, lutris_slug="", steam_appid=None):
    cands = [slug]
    if lutris_slug and lutris_slug not in cands: cands.append(lutris_slug)
    exts = (".jpg", ".jpeg", ".png", ".webp")
    for sg in cands:
        for ext in exts:
            p = os.path.join(LUTRIS_COVER, sg + ext)
            if os.path.isfile(p): return p, "cover"
    if steam_appid is not None and str(steam_appid).isdigit():
        aid = str(steam_appid)
        for sr in (os.path.join(HOME, ".local/share/Steam"), os.path.join(HOME, ".steam/steam"), os.path.join(HOME, ".steam/root")):
            for rel, kind in ((f"appcache/librarycache/{aid}_library_600x900.jpg", "cover"), (f"appcache/librarycache/{aid}/library_600x900.jpg", "cover"), (f"appcache/librarycache/{aid}_header.jpg", "banner"), (f"appcache/librarycache/{aid}/header.jpg", "banner"), (f"appcache/librarycache/{aid}_icon.jpg", "icon")):
                p = os.path.join(sr, rel)
                if os.path.isfile(p): return p, kind
    for sg in cands:
        for ext in exts:
            p = os.path.join(LUTRIS_BANNER, sg + ext)
            if os.path.isfile(p): return p, "banner"
    for sg in cands:
        for pat in (os.path.join(HOME, ".local/share/icons/hicolor/*/apps/lutris_" + sg + ".*"), os.path.join(LUTRIS_ICONS, sg + ".*")):
            hits = sorted(glob.glob(pat))
            if hits: return hits[-1], "icon"
    return "", ""

def get_monitors():
    mons = []
    try:
        out = subprocess.check_output(["kscreen-doctor", "-o"], text=True, stderr=subprocess.DEVNULL, timeout=4)
        out = re.sub(re.escape(chr(27) + chr(91)) + "[0-9;]*m", "", out)
        en = False
        for line in out.splitlines():
            if line.startswith("Output:"): en = False
            elif line.strip() == "enabled": en = True
            elif en and "Geometry:" in line:
                m = re.search("Geometry:[ ]*(-?[0-9]+),(-?[0-9]+)[ ]+([0-9]+)x([0-9]+)", line)
                if m: mons.append(tuple(int(x) for x in m.groups()))
    except Exception:
        pass
    if not mons: mons = [(0, 0, 1920, 1080)]
    mons.sort(key=lambda g: (g[0], g[1]))
    return mons

def compute_layout(mons, players, vertical_2p=True, force_split=False, cfg=None):
    cfg = cfg or {}
    if not mons: mons = [(0, 0, 1920, 1080)]
    mx, my, mw, mh = mons[0]
    hw, hh = mw // 2, mh // 2
    _pmons_raw = cfg.get("player_monitors")
    _pmons: list[Any] = _pmons_raw if isinstance(_pmons_raw, list) else []
    _lmode = str(cfg.get("layout_mode", "auto") or "auto").lower()
    if len(_pmons) >= players and all(isinstance(m, int) and not isinstance(m, bool) and 0 <= m < len(mons) for m in _pmons[:players]):
        raw = [(mons[m][0], mons[m][1], mons[m][2], mons[m][3]) for m in _pmons[:players]]
    elif players == 2 and len(mons) >= 2 and not force_split:
        raw = [(mons[0][0], mons[0][1], mons[0][2], mons[0][3]), (mons[1][0], mons[1][1], mons[1][2], mons[1][3])]
    elif players == 1:
        raw = [(mx, my, mw, mh)]
    elif players == 2 and vertical_2p:
        raw = [(mx, my, hw, mh), (mx + hw, my, mw - hw, mh)]
    elif players == 2:
        raw = [(mx, my, mw, hh), (mx, my + hh, mw, mh - hh)]
    elif players == 3 and _lmode == "3x1":
        tw = mw // 3
        raw = [(mx, my, tw, mh), (mx + tw, my, tw, mh), (mx + tw * 2, my, mw - tw * 2, mh)]
    elif players == 3 and _lmode == "1x3":
        th = mh // 3
        raw = [(mx, my, mw, th), (mx, my + th, mw, th), (mx, my + th * 2, mw, mh - th * 2)]
    elif players == 3:
        raw = [(mx, my + hh, hw, mh - hh), (mx + hw, my + hh, mw - hw, mh - hh), (mx, my, mw, hh)]
    else:
        raw = [(mx, my, hw, hh), (mx + hw, my, mw - hw, hh), (mx, my + hh, hw, mh - hh), (mx + hw, my + hh, mw - hw, mh - hh)]
    _div = safe_int(cfg.get("divider_px", 0), 0, 0, 16)
    if _div > 0 and players > 1 and not (players == 2 and len(mons) >= 2 and not force_split):
        raw = [(x, y, max(1, ow - _div), max(1, oh - _div)) for (x, y, ow, oh) in raw]
    out = []
    for idx, (x, y, ow, oh) in enumerate(raw):
        iw, ih, stretch = ow, oh, False
        wide = (ow * 10 >= oh * 25)
        if cfg.get("stretch_wide", False) and wide:
            iw, ih, stretch = max(1, ow // 2), oh, True
        if cfg.get("lowres_600p", False) and oh < 600:
            ih = 600
            if cfg.get("stretch_wide", False) and wide: iw = int(round(600.0 * (ow / 2.0) / oh))
            else: iw = min(ow, int(round(600.0 * ow / oh))) if ow >= 1280 else int(round(600.0 * ow / oh))
            stretch = True
        if players > 1 and cfg.get("force_16_9", False) and not (players == 2 and len(mons) >= 2 and not force_split):
            iw = int(cfg.get("render_w", 1280))
            ih = int(cfg.get("render_h", 720))
            stretch = True
        out.append({"slot": idx + 1, "x": x, "y": y, "w": ow, "h": oh, "iw": iw, "ih": ih, "stretch": stretch})
    return out

def get_pads():
    wb = os.path.join(BIN_DIR, "split-wrap")
    if not os.path.isfile(wb): return []
    try:
        out = subprocess.check_output([wb, "--list"], text=True, stderr=subprocess.DEVNULL, env=clean_env(), timeout=4)
        d = json.loads(out)
        return d if isinstance(d, list) else []
    except Exception:
        return []

def get_active_sessions():
    res = {}
    for d in os.listdir("/proc"):
        if not d.isdigit(): continue
        try:
            stat = open("/proc/" + d + "/stat").read().rsplit(") ", 1)[1].split()[0]
            if stat == "Z": continue
            comm = open("/proc/" + d + "/comm").read().strip().lower()
            if comm in SKIP_COMM: continue
            raw = open("/proc/" + d + "/cmdline", "rb").read()
            parts = [x.decode("utf-8", "ignore") for x in raw.split(bytes([0])) if x]
            if any(os.path.basename(a).lower() in SKIP_SCRIPTS for a in parts[:4]): continue
            env_kv = open("/proc/" + d + "/environ", "rb").read().decode("utf-8", "ignore").split(chr(0))
            if "SPLIT_SESSION=1" not in env_kv: continue
            sg = ""
            for kv in env_kv:
                if kv.startswith("SPLIT_GAME="): sg = kv.split("=", 1)[1]; break
            if sg:
                info = res.setdefault(sg, {"pids": 0, "mounts": 0})
                info["pids"] += 1
        except Exception:
            pass
    tmp_pref = os.path.realpath(TMP_DIR).rstrip(os.sep) + os.sep
    try:
        for ln in open("/proc/mounts"):
            ps = ln.split()
            if len(ps) >= 3 and ps[2] == "fuse.fuse-overlayfs":
                mp = ps[1].replace(chr(92) + "040", " ")
                if mp.startswith(tmp_pref):
                    rel = mp[len(tmp_pref):]
                    sg = rel.split(os.sep, 1)[0]
                    if sg:
                        info = res.setdefault(sg, {"pids": 0, "mounts": 0})
                        info["mounts"] += 1
    except Exception:
        pass
    return res

def get_mem_info():
    tot = 0; avail = 0
    try:
        for ln in open("/proc/meminfo"):
            if ln.startswith("MemTotal:"): tot = int(ln.split()[1])
            elif ln.startswith("MemAvailable:"): avail = int(ln.split()[1])
    except Exception: pass
    return avail / (1024.0 * 1024.0), tot / (1024.0 * 1024.0)

def get_service_states():
    units = ["split-net.service", "split-lan-relay.service"]
    out = {u: "unknown" for u in units}
    try:
        r = subprocess.run(["systemctl", "is-active"] + units, capture_output=True, text=True, timeout=3)
        lines = [x.strip() for x in (r.stdout or "").splitlines()]
        for u, st in zip(units, lines, strict=False): out[u] = st
    except Exception: pass
    return out

_GS_EVDEV_CACHE: bool | None = None

def _check_gs_evdev():
    global _GS_EVDEV_CACHE
    if _GS_EVDEV_CACHE is not None:
        return _GS_EVDEV_CACHE
    gs_b = "/usr/bin/gamescope" if os.path.isfile("/usr/bin/gamescope") else (shutil.which("gamescope") or "")
    if not gs_b:
        _GS_EVDEV_CACHE = False
        return False
    try:
        r = subprocess.run([gs_b, "--help"], capture_output=True, text=True, timeout=2, check=False)
        _GS_EVDEV_CACHE = "--evdev" in (r.stdout + r.stderr)
    except (OSError, subprocess.SubprocessError):
        _GS_EVDEV_CACHE = False
    return _GS_EVDEV_CACHE

def _check_userns_ok():
    p = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns"
    if not os.path.isfile(p):
        return True
    try:
        return open(p, encoding="utf-8").read().strip() != "1"
    except OSError:
        return True

def get_component_status():
    gb = resolve_goldberg_root()
    ms_p = "/sys/class/net/br-split/bridge/multicast_snooping"
    ms = "none"
    if os.path.isfile(ms_p):
        try: ms = open(ms_p).read().strip()
        except OSError: ms = "?"
    return {
        "Goldberg/nucleus": os.path.isdir(os.path.join(gb, "nucleus")),
        "releaselinux": os.path.isfile(os.path.join(gb, "releaselinux/regular/x64/libsteam_api.so")),
        "umu-run": os.path.isfile(os.path.join(LUTRIS_DIR, "runtime/umu/umu-run")) or bool(shutil.which("umu-run")),
        "gamescope": os.path.isfile("/usr/bin/gamescope"),
        "fuse-overlayfs": bool(shutil.which("fuse-overlayfs")),
        "bwrap": bool(shutil.which("bwrap")),
        "pactl": bool(shutil.which("pactl")),
        "uinput": os.access("/dev/uinput", os.W_OK),
        "pasta": bool(shutil.which("pasta")),
        "gs_evdev": _check_gs_evdev(),
        "userns_ok": _check_userns_ok(),
        "sunshine": bool(shutil.which("sunshine") or shutil.which("apollo")),
        "gptokeyb": bool(shutil.which("gptokeyb")),
        "br_snooping": ms,
    }

def get_profiles_info():
    out = []
    if not os.path.isdir(PROFILES_DIR): return out
    for nm in sorted(os.listdir(PROFILES_DIR)):
        pd = os.path.join(PROFILES_DIR, nm)
        if not os.path.isdir(pd): continue
        sid = "-"
        ini = os.path.join(pd, "steam/settings/configs.user.ini")
        if os.path.isfile(ini):
            try:
                for ln in open(ini, encoding="utf-8-sig", errors="ignore"):
                    st = ln.strip()
                    if st.lower().startswith("account_steamid="): sid = st.split("=", 1)[1].strip(); break
            except Exception: pass
        gs_dir = os.path.join(pd, "gamesaves")
        saves = sorted([x for x in os.listdir(gs_dir) if os.path.isdir(os.path.join(gs_dir, x))]) if os.path.isdir(gs_dir) else []
        out.append({"name": nm, "steamid": sid, "saves": saves, "path": pd})
    return out

def get_log_files(slug):
    out = []
    if not slug or not os.path.isdir(SPLIT_RUN_DIR): return out
    for i in (1, 2, 3, 4):
        p = os.path.join(SPLIT_RUN_DIR, slug + ".p" + str(i) + ".log")
        if os.path.isfile(p): out.append(("P" + str(i) + " · " + slug, p))
    rp = os.path.join(SPLIT_RUN_DIR, slug + ".reaper.log")
    if os.path.isfile(rp): out.append(("Reaper · " + slug, rp))
    return out

def read_log_tail(path, max_bytes=131072):
    try:
        sz = os.path.getsize(path)
        with open(path, "rb") as f:
            if sz > max_bytes:
                f.seek(sz - max_bytes)
                return "... (son " + str(max_bytes // 1024) + " KiB) ..." + NL + f.read().decode("utf-8", "replace")
            return f.read().decode("utf-8", "replace")
    except Exception as e:
        return "[Failed to read log: " + str(e) + "]"

def build_launch_cmd(slug, players, vertical_2p, force_split, use_gs, netns_ovr=None, pads_override=None, iso_dbus_ovr=None, exp_wl_ovr=None, iso_dev_ovr=None, no_split=False, wm_ovr="", mon_ovr=None):
    cmd = [os.path.join(BIN_DIR, "split-run"), slug, "--players", str(players)]
    cmd.append("--vertical" if vertical_2p else "--horizontal")
    if force_split: cmd.append("--split")
    elif no_split: cmd.append("--no-split")
    if not use_gs: cmd.append("--no-gamescope")
    if netns_ovr is True: cmd.append("--netns")
    elif netns_ovr is False: cmd.append("--no-netns")
    if iso_dbus_ovr is True: cmd.append("--isolate-dbus")
    elif iso_dbus_ovr is False: cmd.append("--no-isolate-dbus")
    if exp_wl_ovr is True: cmd.append("--expose-wayland")
    elif exp_wl_ovr is False: cmd.append("--no-expose-wayland")
    if iso_dev_ovr is True: cmd.append("--isolate-dev")
    elif iso_dev_ovr is False: cmd.append("--no-isolate-dev")
    if wm_ovr in ("kwin", "hyprland", "niri"): cmd += ["--wm", wm_ovr]
    if mon_ovr is not None: cmd += ["--monitor", str(mon_ovr)]
    if pads_override: cmd += ["--pads", ",".join(str(x) for x in pads_override)]
    return cmd

def get_relay_stats():
    try:
        r = subprocess.run(["journalctl", "-u", "split-lan-relay.service", "-n", "30", "--no-pager", "-o", "cat"], capture_output=True, text=True, timeout=2)
        lines = [x.strip() for x in (r.stdout or "").splitlines() if "Sayaclar:" in x]
        if lines: return lines[-1]
        if r.returncode != 0: return "No journal read permission (Terminal: sudo systemctl kill -s SIGUSR1 split-lan-relay && journalctl -u split-lan-relay -n 5)"
        return "No stats logged yet (written after a session or on SIGUSR1)."
    except Exception as e:
        return "Failed to read: " + str(e)

def set_profile_steamid(prof_name, steamid):
    cleaned, err = validate_profiles([prof_name])
    if cleaned is None:
        raise ValueError(err)
    sid_s = str(steamid).strip()
    if len(sid_s) != 17 or not sid_s.isdigit() or not sid_s.startswith("7656119"):
        raise ValueError("SteamID64 must be 17 digits starting with 7656119.")
    ini = os.path.join(PROFILES_DIR, cleaned[0], "steam/settings/configs.user.ini")
    os.makedirs(os.path.dirname(ini), exist_ok=True)
    lines = open(ini, encoding="utf-8-sig", errors="ignore").read().splitlines() if os.path.isfile(ini) else []
    out, sec, saw_gen, set_id = [], "", False, False
    for ln in lines:
        st = ln.strip()
        if st.startswith("[") and st.endswith("]"):
            if sec == "[user::general]" and not set_id:
                out.append(f"account_steamid={sid_s}")
                set_id = True
            sec = st.lower()
            if sec == "[user::general]":
                saw_gen = True
            out.append(ln)
            continue
        if sec == "[user::general]" and not st.startswith(("#", ";")) and "=" in st:
            if st.split("=", 1)[0].strip().lower() == "account_steamid":
                if not set_id:
                    out.append(f"account_steamid={sid_s}")
                    set_id = True
                continue
        out.append(ln)
    if sec == "[user::general]" and not set_id:
        out.append(f"account_steamid={sid_s}")
    if not saw_gen:
        out = ["[user::general]", f"account_name={cleaned[0]}", f"account_steamid={sid_s}", ""] + out
    fd, tmp = tempfile.mkstemp(prefix=".ini_", dir=os.path.dirname(ini))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as wf:
            wf.write(NL.join(out) + NL)
        os.replace(tmp, ini)
    except Exception:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise
    return ini

def get_input_fingerprint():
    try:
        return tuple(sorted(fn for fn in os.listdir("/sys/class/input") if fn.startswith("event")))
    except OSError:
        return ()

def list_audio_sinks() -> list[dict[str, str]]:
    ab = os.path.join(BIN_DIR, "split-audio")
    if not os.path.isfile(ab): return []
    try:
        data = json.loads(subprocess.check_output([ab, "--list"], text=True, stderr=subprocess.DEVNULL, env=clean_env(), timeout=3))
        return [{"name": str(x["name"]), "desc": str(x.get("desc", x["name"]))} for x in data if isinstance(x, dict) and x.get("name")]
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError):
        return []


def list_kbm_devices() -> list[dict[str, str]]:
    out: list[dict[str, str]] = []
    for ep in sorted(glob.glob("/sys/class/input/event*"), key=lambda e: int(os.path.basename(e)[5:]) if os.path.basename(e)[5:].isdigit() else 0):
        ev = f"/dev/input/{os.path.basename(ep)}"
        if not os.path.exists(ev): continue
        try:
            mm = open(os.path.join(ep, "dev"), encoding="utf-8").read().strip()
            ut = open(f"/run/udev/data/c{mm}", encoding="utf-8", errors="ignore").read().lower()
        except OSError: continue
        if "e:id_input_joystick=1" in ut or "e:id_input_touchpad=1" in ut: continue
        ik, im = "e:id_input_keyboard=1" in ut, "e:id_input_mouse=1" in ut
        if not (ik or im): continue
        try: nm = open(os.path.join(ep, "device", "name"), encoding="utf-8", errors="ignore").read().strip()
        except OSError: nm = os.path.basename(ep)
        out.append({"event": ev, "kind": "kbm" if (ik and im) else ("kbd" if ik else "mouse"), "name": nm})
    return out


def list_handlers() -> list[dict[str, Any]]:
    if not os.path.isdir(HANDLERS_DIR): return []
    out: list[dict[str, Any]] = []
    for fn in sorted(os.listdir(HANDLERS_DIR)):
        fp = os.path.join(HANDLERS_DIR, fn)
        if os.path.islink(fp): continue
        if os.path.isfile(fp) and fn.lower().endswith(".json"): out.append({"name": fn, "path": fp, "kind": "json", "size": dir_size(fp)})
        elif os.path.isdir(fp): out.append({"name": fn, "path": fp, "kind": "dir", "size": dir_size(fp)})
    return out


def list_overlay_plugins(slug: str) -> list[dict[str, Any]]:
    mp = os.path.join(BIN_DIR, "split-modpack")
    if not slug or not os.path.isfile(mp): return []
    try:
        r = subprocess.run([mp, "--list", slug], capture_output=True, text=True, timeout=3, check=False)
        return json.loads(r.stdout).get("plugins", []) if r.returncode == 0 else []
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError):
        return []
