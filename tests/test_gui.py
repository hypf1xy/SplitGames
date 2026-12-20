import json, os, sys
from PySide6.QtWidgets import QMessageBox
import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GUI_DIR = os.path.join(ROOT, "gui")
if GUI_DIR not in sys.path:
    sys.path.insert(0, GUI_DIR)
import core, editor, main_window, settings  # ty: ignore[import-not-found]

@pytest.fixture
def isolated_paths(tmp_path, monkeypatch):
    games = tmp_path / "games"
    backups = tmp_path / "backups"
    games.mkdir()
    backups.mkdir()
    monkeypatch.setattr(core, "GUI_CFG_PATH", str(tmp_path / "ui.json"))
    monkeypatch.setattr(core, "GAMES_DIR", str(games))
    monkeypatch.setattr(core, "BACKUPS_DIR", str(backups))
    return tmp_path, games

def test_global_settings_save_and_validation(qtbot, isolated_paths, monkeypatch):
    tmp_path, _ = isolated_paths
    warns = []
    monkeypatch.setattr(QMessageBox, "warning", lambda *a: warns.append(a[2]))
    pg = settings.GlobalSettingsPage(core.load_ui_cfg())
    qtbot.addWidget(pg)

    saved = []
    pg.settingsSaved.connect(saved.append)

    pg.ed_profs.setText("../bad, P2")
    pg.save_current()
    assert warns and not saved

    pg.ed_profs.setText("P1, P1")
    pg.save_current()
    assert len(warns) == 2 and not saved

    pg.ed_profs.setText("Alpha, Beta, Gamma")
    pg.cb_proton.setEditText("Proton-GE Latest")
    pg.sp_fps.setValue(45)
    pg.sp_prune.setValue(4)
    pg.save_current()
    assert len(saved) == 1
    disk = json.load(open(tmp_path / "ui.json", encoding="utf-8"))
    assert disk["default_profiles"] == ["Alpha", "Beta", "Gamma"]
    assert disk["default_fps_limit"] == 45
    assert disk["prune_backups_keep"] == 4

def test_editor_unsaved_guard(qtbot, isolated_paths, monkeypatch):
    _, games = isolated_paths
    sample = {"name": "Demo", "players": 2, "netns": False, "env": {}}
    (games / "demo.json").write_text(json.dumps(sample), encoding="utf-8")
    ed = editor.GameEditorPage()
    qtbot.addWidget(ed)
    ed.refresh_games(core.list_games(), "demo", {})
    assert not ed.has_unsaved_changes()
    ed.cb_netns.setChecked(True)
    assert ed.has_unsaved_changes()
    ed.save_current()
    assert not ed.has_unsaved_changes()
    assert json.loads((games / "demo.json").read_text(encoding="utf-8"))["netns"] is True

def test_main_window_global_settings_nav_and_guard(qtbot, isolated_paths, monkeypatch):
    _, games = isolated_paths
    (games / "demo.json").write_text(json.dumps({"name": "Demo", "players": 2, "env": {}}), encoding="utf-8")
    monkeypatch.setattr(core, "get_pads", lambda: [])
    monkeypatch.setattr(core, "get_active_sessions", lambda: {})
    monkeypatch.setattr(core, "get_service_states", lambda: {"split-net.service": "active", "split-lan-relay.service": "active"})
    monkeypatch.setattr(core, "get_monitors", lambda: [(0, 0, 1920, 1080)])
    win = main_window.MainWindow(smoke_mode=True)
    qtbot.addWidget(win)
    assert len(win.nav_btns) == 6
    win.switch_page(5)
    assert win.stack.currentIndex() == 5
    win.switch_page(1)
    win.editor_page.cb_grab.setChecked(True)
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.No)
    win.switch_page(0)
    assert win.stack.currentIndex() == 1
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.Yes)
    win.switch_page(0)
    assert win.stack.currentIndex() == 0


def test_corrupt_ui_cfg_backup_and_bad_types(qtbot, isolated_paths):
    tmp_path, _ = isolated_paths
    cfg_p = tmp_path / "ui.json"
    cfg_p.write_text("{broken json", encoding="utf-8")
    loaded = core.load_ui_cfg()
    assert core.LAST_UI_CFG_ERR
    assert loaded["default_proton"] == "Proton-GE Latest"
    core.save_ui_cfg(loaded)
    assert list(tmp_path.glob("ui.json.corrupt.*"))

    cfg_p.write_text(json.dumps({"default_fps_limit": "oops", "prune_backups_keep": True, "width": None}), encoding="utf-8")
    loaded2 = core.load_ui_cfg()
    assert loaded2["default_fps_limit"] == 60
    assert loaded2["prune_backups_keep"] == 2
    assert loaded2["width"] == 1280
    pg = settings.GlobalSettingsPage({"default_players": "bad", "default_pause_between_starts": float("nan")})
    qtbot.addWidget(pg)
    assert pg.sp_players.value() == 2
    assert pg.sp_pause.value() == 1.0

def test_discard_resets_editor_and_guards_settings(qtbot, isolated_paths, monkeypatch):
    _, games = isolated_paths
    (games / "demo.json").write_text(json.dumps({"name": "Demo", "players": 2, "grab_cursor": False, "env": {}}), encoding="utf-8")
    monkeypatch.setattr(core, "get_pads", lambda: [])
    monkeypatch.setattr(core, "get_active_sessions", lambda: {})
    monkeypatch.setattr(core, "get_service_states", lambda: {"split-net.service": "active", "split-lan-relay.service": "active"})
    monkeypatch.setattr(core, "get_monitors", lambda: [(0, 0, 1920, 1080)])
    win = main_window.MainWindow(smoke_mode=True)
    qtbot.addWidget(win)

    win.switch_page(1)
    win.editor_page.cb_grab.setChecked(True)
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.Yes)
    win.switch_page(0)
    win.switch_page(1)
    assert not win.editor_page.cb_grab.isChecked()
    assert not win.editor_page.has_unsaved_changes()

    win.switch_page(5)
    win.settings_page.sp_fps.setValue(33)
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.No)
    win.switch_page(0)
    assert win.stack.currentIndex() == 5
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.Yes)
    win.switch_page(0)
    assert win.stack.currentIndex() == 0
    assert not win.settings_page.has_unsaved_changes()
