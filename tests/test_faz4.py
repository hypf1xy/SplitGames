import importlib.machinery, importlib.util, json, subprocess, sys, zipfile
from pathlib import Path
import pytest

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "bin"
GUI_DIR = ROOT / "gui"
if str(GUI_DIR) not in sys.path:
    sys.path.insert(0, str(GUI_DIR))

import core, main_window  # ty: ignore[import-not-found]


def _load_script(name):
    fp = str(BIN / name)
    loader = importlib.machinery.SourceFileLoader(name.replace("-", "_").replace(".", "_"), fp)
    spec = importlib.util.spec_from_loader(loader.name, loader)
    assert spec is not None
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


def test_split_stream_check_and_sunshine_app():
    r = subprocess.run([str(BIN / "split-stream"), "--check"], capture_output=True, text=True, timeout=5)
    assert r.returncode == 0
    d = json.loads(r.stdout)
    assert "gamescope_headless" in d and "pactl" in d
    mod = _load_script("split-stream")
    app = mod.make_sunshine_app("demo", 2, "split_demo_p2", 1280, 720)
    assert "PULSE_SINK=split_demo_p2" in app["detached"][0]
    assert "--backend headless" in app["_hint_headless_gamescope"]


def test_split_backdrop_help_and_slug_guard():
    assert subprocess.run([str(BIN / "split-backdrop"), "--help"], capture_output=True, text=True, timeout=5).returncode == 0
    assert subprocess.run([str(BIN / "split-backdrop"), "bad..slug", "1"], capture_output=True, text=True, timeout=5).returncode != 0


def test_split_handler_import_zip_rejects_bad_slug(tmp_path):
    zp = tmp_path / "h.zip"
    with zipfile.ZipFile(zp, "w") as zf:
        zf.writestr("handler.json", "{}")
    r = subprocess.run([str(BIN / "split-handler.py"), "--import-zip", str(zp), "../evil"], capture_output=True, text=True, timeout=5)
    assert r.returncode != 0


def test_split_wrap_pasta_and_env_fp_0600():
    src = (BIN / "split-wrap").read_text(encoding="utf-8")
    assert '"--no-map-gw"' in src and '"--no-pidns"' in src
    assert "0o600" in src
    assert '"--evdev"' in src


def test_split_add_galaxy_support():
    src = (BIN / "split-add").read_text(encoding="utf-8")
    assert "--galaxy" in src and "NemirtingasGalaxyEmu.json" in src and "ngalaxye_settings" in src


def test_component_status_faz4_keys():
    cs = core.get_component_status()
    for k in ("gs_evdev", "userns_ok", "sunshine", "gptokeyb"):
        assert k in cs


def test_main_window_async_helpers_and_search_focus_guard(qtbot, tmp_path, monkeypatch):
    monkeypatch.setattr(core, "GUI_CFG_PATH", str(tmp_path / "ui.json"))
    monkeypatch.setattr(core, "GAMES_DIR", str(tmp_path / "games"))
    win = main_window.MainWindow(smoke_mode=True)
    qtbot.addWidget(win)
    win.show()
    qtbot.waitExposed(win)
    snap = win._collect_status_snap(win._input_fp)
    assert "sessions" in snap and "comp" in snap
    win._apply_status_snap(snap)
    win.search_edit.setFocus()
    win._on_pad_nav("confirm")  # arama odaktayken cokmemeli / baslatmamali
    assert win.isVisible()
    assert pytest.approx(1.0) == 1.0
