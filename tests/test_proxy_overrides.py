import ast, os, re, sys
from typing import Any

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "bin")

def _load(path, names, assigns=()):
    src = open(path, encoding="utf-8").read()
    tree = ast.parse(src, filename=path)
    body: list[ast.stmt] = []
    for n in tree.body:
        if isinstance(n, ast.Assign) and any(isinstance(t, ast.Name) and t.id in assigns for t in n.targets):
            body.append(n)
        elif isinstance(n, ast.FunctionDef) and n.name in names:
            body.append(n)
    ns: dict[str, Any] = {"os": os, "re": re, "sys": sys}
    exec(compile(ast.Module(body=body, type_ignores=[]), path, "exec"), ns)
    return ns

ADD = _load(
    os.path.join(BIN, "split-add"),
    ("_parse_dlllist_entry", "_dll_references_dlllist", "detect_proxy_overrides", "add_dll_override"),
    ("_DLL_STEM_RE",),
)

def test_parse_dlllist_entry_edge_cases():
    p = ADD["_parse_dlllist_entry"]
    assert p("OnlineFix64.dll # comment") == "OnlineFix64"
    assert p('"sub\\CustomLoader.DLL" ; note') == "CustomLoader"
    assert p("# full comment") == ""
    assert p("readme.txt") == ""
    assert p("bad=name,foo.dll") == ""

def test_detect_proxy_overrides_bepinex_and_comments(tmp_path):
    game = tmp_path / "Game"
    sub = game / "Binaries" / "Win64"
    sub.mkdir(parents=True)
    (game / "BepInEx").mkdir()
    exe = sub / "game.exe"
    exe.write_bytes(b"MZ")
    (sub / "winhttp.dll").write_bytes(b"MZ")
    (sub / "dlllist.txt").write_text("# header\nOnlineFix64.dll # inline\nbad=entry\n", encoding="utf-8")
    b_list, d_list = ADD["detect_proxy_overrides"](str(game), str(exe))
    assert "winhttp" not in [x.lower() for x in b_list]
    assert d_list == ["OnlineFix64"]

def test_add_dll_override_disabled_aliases():
    fn = ADD["add_dll_override"]
    assert fn("foo=disabled", "foo", "d") == "foo=disabled"
    assert fn("foo=", "foo", "d") == "foo="
    assert fn("foo=n,b", "foo", "d") == "foo=d"
