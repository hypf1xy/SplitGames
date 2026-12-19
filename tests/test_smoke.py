import json, os, subprocess, sys
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "bin")
GUI_DIR = os.path.join(ROOT, "gui")
if GUI_DIR not in sys.path: sys.path.insert(0, GUI_DIR)
import core  # ty: ignore[import-not-found]

def test_compute_layout_modes():
    m1 = [(0, 0, 1920, 1080)]
    assert len(core.compute_layout(m1, 1)) == 1
    rv = core.compute_layout(m1, 2, True)
    assert [(s["x"], s["y"], s["w"], s["h"]) for s in rv] == [(0, 0, 960, 1080), (960, 0, 960, 1080)]
    rh = core.compute_layout(m1, 2, False)
    assert [(s["x"], s["y"], s["w"], s["h"]) for s in rh] == [(0, 0, 1920, 540), (0, 540, 1920, 540)]
    r3 = core.compute_layout(m1, 3)
    assert [(s["x"], s["y"], s["w"], s["h"]) for s in r3] == [(0, 540, 960, 540), (960, 540, 960, 540), (0, 0, 1920, 540)]
    assert len(core.compute_layout(m1, 4)) == 4
    rf = core.compute_layout(m1, 2, True, False, {"force_16_9": True, "render_w": 1280, "render_h": 720})
    assert (rf[0]["iw"], rf[0]["ih"], rf[0]["stretch"]) == (1280, 720, True)

def test_launch_cmd_and_fmt_size():
    cmd = core.build_launch_cmd("demo", 2, False, True, False, True, [1, 0])
    assert cmd[1:6] == ["demo", "--players", "2", "--horizontal", "--split"]
    assert core.fmt_size(0) == "0 B" and core.fmt_size(1024) == "1.0 KiB"

def test_split_wrap_list_json():
    r = subprocess.run([os.path.join(BIN, "split-wrap"), "--list"], capture_output=True, text=True, timeout=5)
    assert r.returncode == 0, r.stderr
    assert isinstance(json.loads(r.stdout), list)

def test_cli_help_and_slug_guards():
    for nm in ("split-tile", "split-stop", "split-remove", "split-update", "split-upgrade"):
        r = subprocess.run([os.path.join(BIN, nm), "--help"], capture_output=True, text=True, timeout=5)
        assert r.returncode == 0, f"{nm}: {r.stderr}"
    for nm in ("split-run", "split-stop"):
        r = subprocess.run([os.path.join(BIN, nm), "../bad"], capture_output=True, text=True, timeout=5)
        assert r.returncode != 0
