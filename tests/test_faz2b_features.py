import os, sys
from pathlib import Path
import pytest

ROOT = Path(__file__).resolve().parent.parent
GUI_DIR = ROOT / "gui"
if str(GUI_DIR) not in sys.path:
    sys.path.insert(0, str(GUI_DIR))

import core  # ty: ignore[import-not-found]


def test_compute_layout_3x1_1x3_and_divider():
    m1 = [(0, 0, 1920, 1080)]
    r31 = core.compute_layout(m1, 3, True, False, {"layout_mode": "3x1"})
    assert [(s["x"], s["w"], s["h"]) for s in r31] == [(0, 640, 1080), (640, 640, 1080), (1280, 640, 1080)]
    r13 = core.compute_layout(m1, 3, True, False, {"layout_mode": "1x3"})
    assert [(s["y"], s["w"], s["h"]) for s in r13] == [(0, 1920, 360), (360, 1920, 360), (720, 1920, 360)]
    rd = core.compute_layout(m1, 2, True, False, {"divider_px": 4})
    assert rd[0]["w"] == 956 and rd[1]["w"] == 956


def test_compute_layout_player_monitors():
    mons = [(0, 0, 1920, 1080), (1920, 0, 2560, 1440)]
    res = core.compute_layout(mons, 2, True, True, {"player_monitors": [1, 0]})
    assert res[0]["x"] == 1920 and res[0]["w"] == 2560
    assert res[1]["x"] == 0 and res[1]["w"] == 1920


def test_set_profile_steamid_validates_and_writes(tmp_path, monkeypatch):
    monkeypatch.setattr(core, "PROFILES_DIR", str(tmp_path))
    p = core.set_profile_steamid("Player1", "76561197960287999")
    assert os.path.isfile(p)
    assert "account_steamid=76561197960287999" in Path(p).read_text(encoding="utf-8")
    with pytest.raises(ValueError):
        core.set_profile_steamid("Player1", "12345")
    with pytest.raises(ValueError):
        core.set_profile_steamid("../bad", "76561197960287999")


def test_component_status_new_keys():
    cs = core.get_component_status()
    for k in ("pactl", "uinput", "pasta"):
        assert k in cs
