import ast, os, re
from typing import Any

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "bin")

def _load(path, names, assigns=()):
    src = open(path, encoding="utf-8").read()
    tree = ast.parse(src, filename=path)
    want_f = set(names)
    want_a = set(assigns)
    body: list[ast.stmt] = []
    for n in tree.body:
        if isinstance(n, ast.Assign) and any(isinstance(t, ast.Name) and t.id in want_a for t in n.targets):
            body.append(n)
        elif isinstance(n, ast.FunctionDef) and n.name in want_f:
            body.append(n)
    ns: dict[str, Any] = {"os": os, "re": re}
    exec(compile(ast.Module(body=body, type_ignores=[]), path, "exec"), ns)
    return ns

ADD = _load(os.path.join(BIN, "split-add"), ("extract_steam_interfaces", "find_steam_install_dir", "pick_steam_exe"), ("STEAM_IFACE_RE",))
RUN = _load(os.path.join(BIN, "split-run"), ("resolve_steam_runtime",))

def test_extract_steam_interfaces(tmp_path):
    blob = tmp_path / "libsteam_api.so"
    blob.write_bytes(b"\x00SteamClient017\x00noise_SteamFake999\x00SteamUser020\x00STEAMAPPS_INTERFACE_VERSION008\x00STEAMHTMLSURFACE_INTERFACE_VERSION_005\x00STEAMINVENTORY_INTERFACE_V003\x00STEAMTIMELINE_INTERFACE_V004\x00SteamMatchGameSearch001\x00SteamUtils009\x00")
    assert ADD["extract_steam_interfaces"](str(blob)) == [
        "STEAMAPPS_INTERFACE_VERSION008",
        "STEAMHTMLSURFACE_INTERFACE_VERSION_005",
        "STEAMINVENTORY_INTERFACE_V003",
        "STEAMTIMELINE_INTERFACE_V004",
        "SteamClient017",
        "SteamMatchGameSearch001",
        "SteamUser020",
        "SteamUtils009",
    ]

def test_find_steam_install_dir_and_pick_exe(tmp_path):
    lib = tmp_path / "steamlib"
    game = lib / "steamapps" / "common" / "DemoGame"
    game.mkdir(parents=True)
    (lib / "steamapps" / "appmanifest_225840.acf").write_text('"AppState"\n{\n\t"installdir"\t\t"DemoGame"\n}\n', encoding="utf-8")
    sh = game / "demo.sh"
    sh.write_text("#!/bin/sh\n", encoding="utf-8")
    (game / "demo_server.sh").write_text("#!/bin/sh\n", encoding="utf-8")
    assert ADD["find_steam_install_dir"]("225840", [str(lib)]) == str(game)
    picked, _ = ADD["pick_steam_exe"](str(game))
    assert picked == str(sh)

def test_resolve_steam_runtime(tmp_path):
    lib = tmp_path / "steam"
    sol = lib / "steamapps" / "common" / "SteamLinuxRuntime_soldier" / "_v2-entry-point"
    sct = lib / "steamapps" / "common" / "SteamLinuxRuntime" / "scout-on-soldier-entry-point-v2"
    sol.parent.mkdir(parents=True)
    sct.parent.mkdir(parents=True)
    sol.write_text("#!/bin/sh\n", encoding="utf-8")
    sct.write_text("#!/bin/sh\n", encoding="utf-8")
    os.chmod(sol, 0o700)
    os.chmod(sct, 0o700)

    # Non-Steam native game stays untouched under auto
    assert RUN["resolve_steam_runtime"]("auto", "/home/user/Games/Native", "x86", [str(lib)]) == ([], [], "none")
    # Explicit none disables runtime even for Steam path
    assert RUN["resolve_steam_runtime"]("none", "/x/steamapps/common/Demo", "x86", [str(lib)]) == ([], [], "none")
    # 32-bit Steam game selects soldier + scout-on-soldier
    dirs, pref, lbl = RUN["resolve_steam_runtime"]("auto", "/x/steamapps/common/Demo", "x86", [str(lib)])
    assert lbl == "scout" and len(dirs) == 2 and pref[0] == str(sol) and pref[3] == str(sct)
