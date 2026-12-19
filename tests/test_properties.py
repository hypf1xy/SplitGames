import ast, os, re, shlex, sys
from typing import Any
from hypothesis import given, settings, strategies as st

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "bin")
GUI_DIR = os.path.join(ROOT, "gui")
if GUI_DIR not in sys.path:
    sys.path.insert(0, GUI_DIR)
import core  # ty: ignore[import-not-found]

def _load_funcs(path, names):
    src = open(path, encoding="utf-8").read()
    tree = ast.parse(src, filename=path)
    want = set(names)
    body: list[ast.stmt] = [n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name in want]
    mod = ast.Module(body=body, type_ignores=[])
    ns: dict[str, Any] = {"os": os, "re": re, "shlex": shlex}
    exec(compile(mod, path, "exec"), ns)
    return ns

ADD_FNS = _load_funcs(os.path.join(BIN, "split-add"), ("add_dll_override", "remove_dll_override", "valid_profiles"))
RUN_FNS = _load_funcs(os.path.join(BIN, "split-run"), ("fmt_args", "esc_ovl"))

@settings(max_examples=200)
@given(
    mw=st.integers(min_value=320, max_value=7680),
    mh=st.integers(min_value=240, max_value=4320),
    players=st.integers(min_value=1, max_value=4),
    vert=st.booleans(),
    force_split=st.booleans(),
    lowres=st.booleans(),
    stretch=st.booleans(),
    f169=st.booleans(),
    rw=st.integers(min_value=320, max_value=3840),
    rh=st.integers(min_value=240, max_value=2160),
)
def test_compute_layout_invariants(mw, mh, players, vert, force_split, lowres, stretch, f169, rw, rh):
    cfg = {"lowres_600p": lowres, "stretch_wide": stretch, "force_16_9": f169, "render_w": rw, "render_h": rh}
    slots = core.compute_layout([(0, 0, mw, mh)], players, vert, force_split, cfg)
    assert len(slots) == players
    for s in slots:
        assert s["w"] > 0 and s["h"] > 0
        assert s["iw"] > 0 and s["ih"] > 0
        assert 0 <= s["x"] and s["x"] + s["w"] <= mw
        assert 0 <= s["y"] and s["y"] + s["h"] <= mh
    for i in range(len(slots)):
        for j in range(i + 1, len(slots)):
            a, b = slots[i], slots[j]
            no_overlap = (a["x"] + a["w"] <= b["x"] or b["x"] + b["w"] <= a["x"] or a["y"] + a["h"] <= b["y"] or b["y"] + b["h"] <= a["y"])
            assert no_overlap

@settings(max_examples=200)
@given(items=st.lists(st.text(max_size=24), max_size=8))
def test_validate_profiles_safety(items):
    cleaned, err = core.validate_profiles(items)
    if cleaned is not None:
        assert err == ""
        assert len(cleaned) == len(set(cleaned))
        for nm in cleaned:
            assert nm and nm not in (".", "..") and "/" not in nm and "\\" not in nm
        assert ADD_FNS["valid_profiles"](cleaned) == cleaned
    else:
        assert bool(err)

@settings(max_examples=150)
@given(n=st.integers(min_value=0, max_value=10**15))
def test_fmt_size_valid(n):
    txt = core.fmt_size(n)
    assert txt.endswith((" B", " KiB", " MiB", " GiB"))

@settings(max_examples=150)
@given(
    cur=st.text(alphabet=st.characters(whitelist_categories=("L", "N"), whitelist_characters="=;,_"), max_size=40),
    dll=st.sampled_from(["steam_api64", "steam_api", "EOSSDK-Win64-Shipping", "dinput8"]),
)
def test_dll_override_idempotent(cur, dll):
    add_fn = ADD_FNS["add_dll_override"]
    rm_fn = ADD_FNS["remove_dll_override"]
    once = add_fn(cur, dll)
    twice = add_fn(once, dll)
    assert once == twice
    removed = rm_fn(once, dll)
    assert dll.lower() not in removed.lower()

@settings(max_examples=150)
@given(
    iw=st.integers(min_value=1, max_value=7680),
    ih=st.integers(min_value=1, max_value=4320),
    ow=st.integers(min_value=1, max_value=7680),
    oh=st.integers(min_value=1, max_value=4320),
    slot=st.integers(min_value=1, max_value=4),
)
def test_fmt_args_replaces_placeholders(iw, ih, ow, oh, slot):
    toks = RUN_FNS["fmt_args"]("-w {iw} -h {ih} -ow {ow} -oh {oh} -s {slot}", iw, ih, ow, oh, slot)
    assert toks == ["-w", str(iw), "-h", str(ih), "-ow", str(ow), "-oh", str(oh), "-s", str(slot)]

@settings(max_examples=150)
@given(p=st.text(alphabet=st.characters(whitelist_categories=("L", "N"), whitelist_characters="/:,\\ _-"), min_size=1, max_size=60))
def test_esc_ovl_no_unescaped_delims(p):
    esc = RUN_FNS["esc_ovl"](p)
    assert re.search(r"(?<!\\)(?:\\\\)*[: ,]", esc.replace(" ", "a")) is None
    once = re.sub(chr(92)*2 + "(.)", chr(92) + "1", esc)
    assert re.sub(chr(92)*2 + "(.)", chr(92) + "1", once) == p
