import ast, json, os, re, sqlite3, subprocess, sys
from pathlib import Path
import pytest

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "bin"
GUI_DIR = ROOT / "gui"
if str(GUI_DIR) not in sys.path:
    sys.path.insert(0, str(GUI_DIR))

import core, editor, gamepad, main_window  # ty: ignore[import-not-found]


def _load_script_ast_fn(script_name, func_name):
    src = (BIN / script_name).read_text(encoding="utf-8")
    tree = ast.parse(src, filename=script_name)
    ns = {"os": os, "re": re, "sys": sys}
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name in {func_name, "_dll_references_dlllist", "_parse_dlllist_entry"}:
            mod = ast.Module(body=[node], type_ignores=[])
            exec(compile(mod, script_name, "exec"), ns)
        elif isinstance(node, ast.Assign):
            for t in node.targets:
                if isinstance(t, ast.Name) and t.id == "_DLL_STEM_RE":
                    mod = ast.Module(body=[node], type_ignores=[])
                    exec(compile(mod, script_name, "exec"), ns)
    return ns[func_name]


def test_save_ui_cfg_raises_and_keeps_err_flag(tmp_path, monkeypatch):
    ro_dir = tmp_path / "cfg"
    ro_dir.mkdir()
    cfg_p = ro_dir / "ui.json"
    cfg_p.write_text("{bad", encoding="utf-8")
    monkeypatch.setattr(core, "GUI_CFG_PATH", str(cfg_p))
    monkeypatch.setattr(core, "LAST_UI_CFG_ERR", "corrupt")
    os.chmod(ro_dir, 0o500)
    try:
        with pytest.raises(OSError):
            core.save_ui_cfg({"width": 1280})
        assert core.LAST_UI_CFG_ERR == "corrupt"
    finally:
        os.chmod(ro_dir, 0o700)


def test_main_window_log_open_not_clobbered(qtbot, tmp_path, monkeypatch):
    cfg_p = tmp_path / "ui.json"
    monkeypatch.setattr(core, "GUI_CFG_PATH", str(cfg_p))
    monkeypatch.setattr(core, "GAMES_DIR", str(tmp_path / "games"))
    win = main_window.MainWindow(smoke_mode=True)
    qtbot.addWidget(win)
    win.show()
    qtbot.waitExposed(win)
    assert not win.log_drawer.isVisible()
    new_cfg = dict(win.ui_cfg)
    new_cfg["log_open"] = True
    win._on_settings_saved(new_cfg)
    assert win.log_drawer.isVisible()
    win._save_state()
    saved = json.loads(cfg_p.read_text(encoding="utf-8"))
    assert saved["log_open"] is True


def test_detect_proxy_overrides_protects_steamclient_and_proxies(tmp_path):
    fn = _load_script_ast_fn("split-add", "detect_proxy_overrides")
    exe = tmp_path / "game.exe"
    exe.write_bytes(b"MZ")
    (tmp_path / "winmm.dll").write_bytes(b"MZdlllist.txt")
    (tmp_path / "dlllist.txt").write_text("winmm.dll\nsteamclient.dll\nsteamclient64.dll\ncustom_fix.dll\n", encoding="utf-8")
    builtins, disabled = fn(str(tmp_path), str(exe))
    assert "winmm" in builtins
    low_d = {x.lower() for x in disabled}
    assert "winmm" not in low_d
    assert "steamclient" not in low_d
    assert "steamclient64" not in low_d
    assert "custom_fix" in low_d


def test_split_add_sqlite_escape_is_valid():
    src = (BIN / "split-add").read_text(encoding="utf-8")
    assert "ESCAPE '\\\\'" in src
    con = sqlite3.connect(":memory:")
    con.execute("CREATE TABLE games (name TEXT, slug TEXT, configpath TEXT, runner TEXT, installed INT, id INT)")
    con.execute("INSERT INTO games VALUES ('Demo', 'demo_1', 'demo_1-1', 'wine', 1, 1)")
    row = con.execute("SELECT name FROM games WHERE slug LIKE ? ESCAPE '\\' AND slug NOT LIKE ?", ("demo\\_1%", "%-split-screen%")).fetchone()
    assert row == ("Demo",)


def test_slug_guards_reject_dotdot():
    for nm in ("split-run", "split-stop", "split-add", "split-remove"):
        r = subprocess.run([str(BIN / nm), "foo..bar"], capture_output=True, text=True, timeout=5)
        assert r.returncode != 0, f"{nm} accepted foo..bar"


def test_split_tile_rejects_bad_players():
    r = subprocess.run([str(BIN / "split-tile"), "--players", "abc"], capture_output=True, text=True, timeout=5)
    assert r.returncode != 0


def test_split_register_and_remove_sanitize_desktop_title():
    for nm in ("split-register", "split-remove"):
        src = (BIN / nm).read_text(encoding="utf-8")
        assert '_safe_' in src and 'replace("..", "_")' in src


def test_editor_safe_load_and_invalid_profiles(qtbot, tmp_path, monkeypatch):
    gdir = tmp_path / "games"
    gdir.mkdir()
    (gdir / "bad.json").write_text(json.dumps({"name": "Bad", "players": "oops", "render_w": "bad", "profiles": ["Player1", "Player1"]}), encoding="utf-8")
    monkeypatch.setattr(core, "GAMES_DIR", str(gdir))
    pg = editor.GameEditorPage()
    qtbot.addWidget(pg)
    pg.load_game("bad")
    assert pg.sp_players.value() == 2
    assert pg.sp_rw.value() == 1280


def test_gamepad_no_reopen_loop_on_failed_path(monkeypatch):
    calls = []
    mon = gamepad.GamepadMonitor()
    monkeypatch.setattr(gamepad, "HAS_EVDEV", True)
    monkeypatch.setattr(mon, "_open_paths", lambda ps: calls.append(list(ps)))
    mon.configure(True, False, ["/dev/input/event99"])
    mon.configure(True, False, ["/dev/input/event99"])
    assert len(calls) == 1
    mon.reset_retry()
    mon.configure(True, False, ["/dev/input/event99"])
    assert len(calls) == 2


def test_safe_ovl_arg_with_comma_backslash_and_multi_lowerdir(tmp_path):
    safe_ovl_arg = _load_script_ast_fn("split-run", "safe_ovl_arg")
    ldir = tmp_path / "links"
    lo1 = tmp_path / "lo,a1"
    lo2 = tmp_path / "lo\\b"
    up = tmp_path / "up,1"
    wk = tmp_path / "wk,1"
    mn = tmp_path / "mn"
    for d in (lo1, lo2, up, wk, mn):
        d.mkdir()
    (lo1 / "f1.txt").write_text("1", encoding="utf-8")
    (lo2 / "f2.txt").write_text("2", encoding="utf-8")
    l1 = safe_ovl_arg(str(lo1), str(ldir), "L0")
    l2 = safe_ovl_arg(str(lo2), str(ldir), "L1")
    ua = safe_ovl_arg(str(up), str(ldir), "U")
    wa = safe_ovl_arg(str(wk), str(ldir), "W")
    cmd = ["fuse-overlayfs", "-o", f"lowerdir={l1}:{l2}", "-o", f"upperdir={ua}", "-o", f"workdir={wa}", str(mn)]
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode == 0:
        try:
            assert (mn / "f1.txt").is_file() and (mn / "f2.txt").is_file()
        finally:
            subprocess.run(["fusermount3", "-u", str(mn)], check=False)
    elif any(m in r.stderr.lower() for m in ("device not found", "permission denied", "operation not permitted")):
        pytest.skip(f"FUSE unavailable on runner: {r.stderr.strip()}")
    else:
        pytest.fail(f"fuse-overlayfs with safe_ovl_arg failed: {r.stderr}")


def test_safe_ovl_arg_colon_in_upperdir(tmp_path):
    safe_ovl_arg = _load_script_ast_fn("split-run", "safe_ovl_arg")
    ldir = tmp_path / "links"
    lo = tmp_path / "lo"
    up = tmp_path / "up:1"
    wk = tmp_path / "wk"
    mn = tmp_path / "mn"
    for d in (lo, up, wk, mn):
        d.mkdir()
    (lo / "f.txt").write_text("ok", encoding="utf-8")
    la = safe_ovl_arg(str(lo), str(ldir), "L0")
    ua = safe_ovl_arg(str(up), str(ldir), "U")
    wa = safe_ovl_arg(str(wk), str(ldir), "W")
    vr = subprocess.run(["fuse-overlayfs", "--version"], capture_output=True, text=True, check=False)
    ver = (vr.stdout + vr.stderr).splitlines()[0] if (vr.stdout + vr.stderr).strip() else "unknown"
    r = subprocess.run(["fuse-overlayfs", "-o", f"lowerdir={la}", "-o", f"upperdir={ua}", "-o", f"workdir={wa}", str(mn)], capture_output=True, text=True)
    if r.returncode == 0:
        try:
            assert (mn / "f.txt").is_file()
        finally:
            subprocess.run(["fusermount3", "-u", str(mn)], check=False)
    elif any(m in r.stderr.lower() for m in ("device not found", "permission denied", "operation not permitted")):
        pytest.skip(f"FUSE unavailable on runner: {r.stderr.strip()}")
    elif "cannot resolve path" in r.stderr.lower() or "cannot read upper dir" in r.stderr.lower():
        pytest.xfail(f"Upstream fuse-overlayfs ({ver}) splits realpath on ':' in upperdir: {r.stderr.strip()}")
    else:
        pytest.fail(f"Unexpected fuse-overlayfs failure ({ver}): {r.stderr}")
