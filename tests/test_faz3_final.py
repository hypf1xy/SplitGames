import importlib.machinery, importlib.util, subprocess
from pathlib import Path
import pytest

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "bin"


def _load_script(name):
    fp = str(BIN / name)
    loader = importlib.machinery.SourceFileLoader(name.replace("-", "_").replace(".", "_"), fp)
    spec = importlib.util.spec_from_loader(loader.name, loader)
    assert spec is not None
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


def test_handler_rejects_xml_dtd_and_entity(tmp_path):
    mod = _load_script("split-handler.py")
    for xml_bytes in (
        b'<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY x "lol">]><root>&x;</root>',
        '<?xml version="1.0"?><!DOCTYPE foo><root/>'.encode("utf-16"),
    ):
        xp = tmp_path / "bomb.xml"
        xp.write_bytes(xml_bytes)
        with pytest.raises(ValueError):
            mod.apply_xml_patch(str(xp), "x", "1")


def test_steam_shortcut_binary_vdf_roundtrip_and_idempotent(tmp_path):
    mod = _load_script("split-steam-shortcut")
    vdf_p = tmp_path / "shortcuts.vdf"
    k1, id1 = mod.upsert_shortcut(str(vdf_p), "demo", "Demo (Split-Screen)", "/home/u/.local/bin/split-run")
    k2, id2 = mod.upsert_shortcut(str(vdf_p), "demo", "Demo (Split-Screen)", "/home/u/.local/bin/split-run")
    k3, _id3 = mod.upsert_shortcut(str(vdf_p), "other", "Other (Split-Screen)", "/home/u/.local/bin/split-run")
    assert k1 == k2 == "0" and id1 == id2
    assert k3 == "1"
    loaded = mod.load_binary_vdf(str(vdf_p))
    assert loaded["shortcuts"]["0"]["LaunchOptions"] == "demo --wait"
    assert loaded["shortcuts"]["1"]["LaunchOptions"] == "other --wait"
    assert loaded["shortcuts"]["0"]["tags"]["0"] == "SplitGames"


def test_steam_shortcut_cli_help_and_slug_guard():
    assert subprocess.run([str(BIN / "split-steam-shortcut"), "--help"], capture_output=True, text=True, timeout=5).returncode == 0
    assert subprocess.run([str(BIN / "split-steam-shortcut"), "bad..slug"], capture_output=True, text=True, timeout=5).returncode != 0
