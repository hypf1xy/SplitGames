#!/usr/bin/env python3
"""Safe declarative handler engine (INI/Text/XML overlay patches, copy, cleanup, Zip-Slip guard)."""
import configparser, json, os, re, shutil, stat, subprocess, sys, zipfile
import xml.etree.ElementTree as ET


def safe_join(root, rel):
    if not isinstance(rel, str) or not rel or os.path.isabs(rel) or "\x00" in rel:
        raise ValueError(f"Invalid relative path: {rel!r}")
    root_r = os.path.realpath(root)
    cand = os.path.realpath(os.path.join(root_r, rel.replace("\\", "/")))
    if os.path.commonpath([cand, root_r]) != root_r or cand == root_r:
        raise ValueError(f"Path escapes root: {rel!r}")
    return cand


def extract_handler_zip(zip_path, dst_dir):
    dst_r = os.path.realpath(dst_dir)
    os.makedirs(dst_r, exist_ok=True)
    with zipfile.ZipFile(zip_path, "r") as zf:
        for info in zf.infolist():
            nm = info.filename.replace("\\", "/")
            if not nm or nm.startswith("/") or "\x00" in nm:
                raise ValueError(f"Unsafe archive entry: {info.filename!r}")
            if stat.S_ISLNK(info.external_attr >> 16):
                raise ValueError(f"Symlink refused in handler archive: {info.filename!r}")
            parts = [p for p in nm.split("/") if p]
            if ".." in parts:
                raise ValueError(f"Traversal refused in handler archive: {info.filename!r}")
            out_p = os.path.realpath(os.path.join(dst_r, *parts))
            if os.path.commonpath([out_p, dst_r]) != dst_r:
                raise ValueError(f"Entry escapes destination: {info.filename!r}")
            if info.is_dir():
                os.makedirs(out_p, exist_ok=True)
            else:
                os.makedirs(os.path.dirname(out_p), exist_ok=True)
                with zf.open(info, "r") as src, open(out_p, "wb") as dst:
                    shutil.copyfileobj(src, dst)


def render_vars(val, ctx):
    s = str(val)
    for k, v in ctx.items():
        s = s.replace("{" + str(k) + "}", str(v))
    return s


def apply_ini_patch(path, section, key, value):
    cp = configparser.ConfigParser(interpolation=None)
    cp.optionxform = str  # ty: ignore[invalid-assignment]
    if os.path.isfile(path):
        cp.read(path, encoding="utf-8-sig")
    if not cp.has_section(section):
        cp.add_section(section)
    cp.set(section, key, str(value))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        cp.write(f, space_around_delimiters=False)


def apply_text_replace(path, pattern, repl, use_regex=False):
    if not os.path.isfile(path):
        return
    txt = open(path, encoding="utf-8-sig", errors="ignore").read()
    out = re.sub(pattern, repl, txt) if use_regex else txt.replace(pattern, repl)
    with open(path, "w", encoding="utf-8") as f:
        f.write(out)


def apply_xml_patch(path, xpath, text_val, attr=None):
    if not os.path.isfile(path) or os.path.getsize(path) > 8 * 1024 * 1024:
        return
    with open(path, "rb") as _xf:
        raw = _xf.read()
    _enc = "utf-16" if raw.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
    _low = raw.decode(_enc, errors="ignore").lower()
    if "<!doctype" in _low or "<!entity" in _low:
        raise ValueError(f"Refusing XML with DTD/ENTITY declaration: {path}")
    root = ET.fromstring(raw)  # nosec B314
    el = root.find(xpath)
    if el is not None:
        if attr:
            el.set(attr, str(text_val))
        else:
            el.text = str(text_val)
        ET.ElementTree(root).write(path, encoding="utf-8", xml_declaration=True)


def apply_handler(handler_path, base_root, ctx, phase="pre", allow_hooks=False):
    with open(handler_path, encoding="utf-8") as f:
        h = json.load(f)
    if not isinstance(h, dict):
        raise ValueError("Handler JSON root must be an object.")
    upperdir = ctx["upperdir"]
    if phase == "pre":
        for cp_item in h.get("copy_files", []):
            src = safe_join(base_root, render_vars(cp_item["src"], ctx))
            dst = safe_join(upperdir, render_vars(cp_item["dst"], ctx))
            if os.path.isfile(src) and (cp_item.get("overwrite", False) or not os.path.exists(dst)):
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                shutil.copy2(src, dst)
        for pt in h.get("patches", []):
            rel = render_vars(pt["file"], ctx)
            target = safe_join(upperdir, rel)
            base_src = safe_join(base_root, rel)
            if not os.path.exists(target) and os.path.isfile(base_src):
                os.makedirs(os.path.dirname(target), exist_ok=True)
                shutil.copy2(base_src, target)
            kind = pt.get("type")
            if kind == "ini":
                apply_ini_patch(target, pt["section"], pt["key"], render_vars(pt["value"], ctx))
            elif kind == "text":
                apply_text_replace(target, pt["find"], render_vars(pt["replace"], ctx), bool(pt.get("regex", False)))
            elif kind == "xml":
                apply_xml_patch(target, pt["xpath"], render_vars(pt["value"], ctx), pt.get("attr"))
        if allow_hooks:
            for cmd in h.get("pre_hooks", []):
                if isinstance(cmd, list) and cmd:
                    subprocess.run([render_vars(x, ctx) for x in cmd], check=True)
    elif phase == "post":
        for rel in h.get("delete_on_close", []):
            tp = safe_join(upperdir, render_vars(rel, ctx))
            if os.path.islink(tp) or os.path.isfile(tp):
                os.remove(tp)
            elif os.path.isdir(tp):
                shutil.rmtree(tp, ignore_errors=True)
        if allow_hooks:
            for cmd in h.get("post_hooks", []):
                if isinstance(cmd, list) and cmd:
                    subprocess.run([render_vars(x, ctx) for x in cmd], check=False)


if __name__ == "__main__":
    args = sys.argv[1:]
    if not args or args[0] in ("-h", "--help"):
        print("Usage: split-handler.py <handler.json> <base_root> <ctx.json> <pre|post> [--allow-hooks] | --import-zip <archive.zip> <slug>")
        sys.exit(0)
    if args[0] == "--import-zip" and len(args) >= 3:
        _zslug = args[2]
        if not _zslug or _zslug.startswith((".", "-")) or ".." in _zslug or not re.match(r"^[A-Za-z0-9._-]+$", _zslug):
            sys.stderr.write(f"ERROR: Invalid slug: {_zslug}\n")
            sys.exit(1)
        _dst = os.path.expanduser(f"~/.local/share/split-screen/handlers/{_zslug}")
        extract_handler_zip(args[1], _dst)
        print(f"[split-handler] Extracted handler safely -> {_dst}")
        sys.exit(0)
    allow_h = "--allow-hooks" in args
    pos = [a for a in args if a != "--allow-hooks"]
    if len(pos) < 4 or pos[3] not in ("pre", "post"):
        sys.exit(1)
    with open(pos[2], encoding="utf-8") as _cf:
        _ctx = json.load(_cf)
    apply_handler(pos[0], pos[1], _ctx, pos[3], allow_hooks=allow_h)
