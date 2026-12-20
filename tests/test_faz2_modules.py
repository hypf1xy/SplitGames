import importlib.machinery, importlib.util, json, subprocess, zipfile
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


def test_split_audio_list_and_slug_validation():
    mod = _load_script("split-audio")
    assert mod.valid_slug("demo-game_1")
    assert not mod.valid_slug("../bad")
    assert not mod.valid_slug("foo..bar")
    r = subprocess.run([str(BIN / "split-audio"), "--list"], capture_output=True, text=True, timeout=5)
    assert r.returncode == 0
    assert isinstance(json.loads(r.stdout), list)


def test_split_chord_help_and_slug_guard():
    r = subprocess.run([str(BIN / "split-chord"), "--help"], capture_output=True, text=True, timeout=5)
    assert r.returncode == 0
    r2 = subprocess.run([str(BIN / "split-chord"), "bad..slug", "1", "2", "/dev/input/event0"], capture_output=True, text=True, timeout=5)
    assert r2.returncode != 0


def test_split_handler_safe_join_and_zip_slip(tmp_path):
    mod = _load_script("split-handler.py")
    assert mod.safe_join(str(tmp_path), "sub/cfg.ini").startswith(str(tmp_path.resolve()))
    for bad in ("../escape", "/etc/passwd", "a/../../b", ""):
        with pytest.raises(ValueError):
            mod.safe_join(str(tmp_path), bad)

    bad_zip = tmp_path / "bad.zip"
    with zipfile.ZipFile(bad_zip, "w") as zf:
        zf.writestr("../evil.txt", "nope")
    with pytest.raises(ValueError):
        mod.extract_handler_zip(str(bad_zip), str(tmp_path / "out"))

    sym_zip = tmp_path / "sym.zip"
    with zipfile.ZipFile(sym_zip, "w") as zf:
        zi = zipfile.ZipInfo("link")
        zi.external_attr = (0o120777 << 16)
        zf.writestr(zi, "/etc/passwd")
    with pytest.raises(ValueError):
        mod.extract_handler_zip(str(sym_zip), str(tmp_path / "out2"))


def test_split_handler_ini_xml_text_and_delete(tmp_path):
    mod = _load_script("split-handler.py")
    groot = tmp_path / "game"
    up = tmp_path / "upper"
    groot.mkdir()
    up.mkdir()
    (groot / "opts.ini").write_text("[Video]\nWidth=1920\nPath=C:\\100%\n", encoding="utf-8")
    (groot / "cfg.xml").write_text("<root><res>1920x1080</res></root>", encoding="utf-8")
    (groot / "note.txt").write_text("USER=default\n", encoding="utf-8")
    (up / "lock.tmp").write_text("x", encoding="utf-8")
    hp = tmp_path / "h.json"
    hp.write_text(json.dumps({
        "patches": [
            {"type": "ini", "file": "opts.ini", "section": "Video", "key": "Width", "value": "{iw}"},
            {"type": "xml", "file": "cfg.xml", "xpath": "res", "value": "{iw}x{ih}"},
            {"type": "text", "file": "note.txt", "find": "default", "replace": "{player}"},
        ],
        "delete_on_close": ["lock.tmp"],
    }), encoding="utf-8")
    ctx = {"upperdir": str(up), "iw": 960, "ih": 1080, "player": "Player2"}
    mod.apply_handler(str(hp), str(groot), ctx, phase="pre")
    assert "Width=960" in (up / "opts.ini").read_text(encoding="utf-8")
    assert "100%" in (up / "opts.ini").read_text(encoding="utf-8")
    assert "Width=1920" in (groot / "opts.ini").read_text(encoding="utf-8")  # orijinal oyun degismez
    assert "960x1080" in (up / "cfg.xml").read_text(encoding="utf-8")
    assert "USER=Player2" in (up / "note.txt").read_text(encoding="utf-8")
    mod.apply_handler(str(hp), str(groot), ctx, phase="post")
    assert not (up / "lock.tmp").exists()
