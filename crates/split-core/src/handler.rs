//! Safe declarative handler engine (INI/Text/XML overlay patches, copy, cleanup, Zip-Slip guard).

use crate::archive::{safe_extract_zip, safe_join};
use crate::emu_cfg::OrderedIni;
use crate::sysutil::{base_dir, valid_slug, write_atomic};
use quick_xml::Reader;
use quick_xml::Writer;
use quick_xml::events::{BytesStart, BytesText, Event};
use regex::Regex;
use serde_json::Value;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::Command;

const MAX_XML_BYTES: u64 = 8 * 1024 * 1024;

pub fn render_vars(val: &str, ctx: &serde_json::Map<String, Value>) -> String {
    let mut s = val.to_string();
    for (k, v) in ctx {
        let rep = match v {
            Value::String(st) => st.clone(),
            Value::Null => "None".to_string(),
            Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            other => other.to_string(),
        };
        s = s.replace(&format!("{{{k}}}"), &rep);
    }
    s
}

pub fn apply_ini_patch(path: &Path, section: &str, key: &str, value: &str) -> Result<(), String> {
    let txt = fs::read_to_string(path).unwrap_or_default();
    let mut ini = OrderedIni::parse(&txt);
    ini.set(section, key, value);
    write_atomic(path, ini.render().as_bytes(), 0o644).map_err(|e| e.to_string())
}

pub fn apply_text_replace(
    path: &Path,
    pattern: &str,
    repl: &str,
    use_regex: bool,
) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    let txt = String::from_utf8_lossy(&raw);
    let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
    let out = if use_regex {
        let re = Regex::new(pattern).map_err(|e| format!("Invalid regex {pattern:?}: {e}"))?;
        re.replace_all(txt, repl).into_owned()
    } else {
        txt.replace(pattern, repl)
    };
    write_atomic(path, out.as_bytes(), 0o644).map_err(|e| e.to_string())
}

fn decode_xml_bytes(raw: &[u8]) -> String {
    if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        let s = String::from_utf8_lossy(raw);
        s.strip_prefix('\u{feff}').unwrap_or(&s).to_string()
    }
}

#[derive(Debug, Clone)]
struct XPathStep {
    descendant: bool,
    tag: String,
    attr_eq: Option<(String, String)>,
}

fn parse_xpath(xpath: &str) -> Vec<XPathStep> {
    let mut s = xpath.trim();
    if let Some(rest) = s.strip_prefix("./") {
        s = rest;
    } else if s.starts_with('/') {
        s = s.trim_start_matches('/');
    }
    let mut steps = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let (descendant, next_part) = if let Some(r) = rest.strip_prefix("//") {
            (true, r)
        } else if let Some(r) = rest.strip_prefix('/') {
            (false, r)
        } else {
            (false, rest)
        };
        let split_at = next_part.find('/').unwrap_or(next_part.len());
        let seg = next_part[..split_at].trim();
        rest = &next_part[split_at..];
        if seg.is_empty() || seg == "." {
            continue;
        }
        let (tag, attr_eq) = if let Some((t, pred)) = seg.split_once("[@") {
            let pred = pred.strip_suffix(']').unwrap_or(pred);
            let eq = pred.split_once('=').map(|(k, v)| {
                let vk = v.trim().trim_matches(|c| c == '\'' || c == '"');
                (k.trim().to_string(), vk.to_string())
            });
            (t.trim().to_string(), eq)
        } else {
            (seg.to_string(), None)
        };
        steps.push(XPathStep {
            descendant,
            tag,
            attr_eq,
        });
    }
    steps
}

fn step_matches(step: &XPathStep, tag: &str, attrs: &[(String, String)]) -> bool {
    if step.tag != "*" && step.tag != tag {
        return false;
    }
    if let Some((ak, av)) = &step.attr_eq {
        return attrs.iter().any(|(k, v)| k == ak && v == av);
    }
    true
}

fn xpath_matches_stack(steps: &[XPathStep], stack: &[(String, Vec<(String, String)>)]) -> bool {
    if steps.is_empty() || stack.is_empty() {
        return false;
    }
    // Python ElementTree `root.find(xpath)` searches children relative to root (skip root element itself).
    let path = &stack[1..];
    if path.is_empty() {
        return false;
    }
    fn rec(steps: &[XPathStep], path: &[(String, Vec<(String, String)>)], si: usize, pi: usize) -> bool {
        if si == steps.len() {
            return pi == path.len();
        }
        let st = &steps[si];
        if st.descendant {
            for k in pi..path.len() {
                if step_matches(st, &path[k].0, &path[k].1) && rec(steps, path, si + 1, k + 1) {
                    return true;
                }
            }
            false
        } else {
            pi < path.len()
                && step_matches(st, &path[pi].0, &path[pi].1)
                && rec(steps, path, si + 1, pi + 1)
        }
    }
    rec(steps, path, 0, 0)
}

fn collect_attrs(bs: &BytesStart<'_>) -> Result<Vec<(String, String)>, String> {
    let mut attrs = Vec::new();
    for a in bs.attributes() {
        let attr = a.map_err(|e| format!("Invalid XML attribute: {e}"))?;
        let key = attr.key.into_inner().to_string();
        let val = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|e| format!("Invalid XML attribute value: {e}"))?
            .into_owned();
        attrs.push((key, val));
    }
    Ok(attrs)
}

pub fn apply_xml_patch(
    path: &Path,
    xpath: &str,
    text_val: &str,
    attr_opt: Option<&str>,
) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_XML_BYTES {
        return Ok(());
    }
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    let xml = decode_xml_bytes(&raw);
    let low = xml.to_lowercase();
    if low.contains("<!doctype") || low.contains("<!entity") {
        return Err(format!(
            "Refusing XML with DTD/ENTITY declaration: {}",
            path.display()
        ));
    }

    let steps = parse_xpath(xpath);
    let mut reader = Reader::from_str(&xml);
    let mut writer = Writer::new(Cursor::new(Vec::<u8>::new()));
    let mut stack: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut patched = false;
    let mut replace_text_depth: Option<usize> = None;
    let mut wrote_replacement_text = false;

    loop {
        let ev = reader
            .read_event()
            .map_err(|e| format!("XML parse error in {}: {e}", path.display()))?;
        match ev {
            Event::DocType(_) => {
                return Err(format!(
                    "Refusing XML with DTD/ENTITY declaration: {}",
                    path.display()
                ));
            }
            Event::Start(e) => {
                let tag = e.name().into_inner().to_string();
                let attrs = collect_attrs(&e)?;
                stack.push((tag.clone(), attrs.clone()));
                if !patched && xpath_matches_stack(&steps, &stack) {
                    patched = true;
                    if let Some(target_attr) = attr_opt {
                        let mut ne = BytesStart::new(tag);
                        let mut found = false;
                        for (k, v) in attrs {
                            if k == target_attr {
                                ne.push_attribute((k.as_str(), text_val));
                                found = true;
                            } else {
                                ne.push_attribute((k.as_str(), v.as_str()));
                            }
                        }
                        if !found {
                            ne.push_attribute((target_attr, text_val));
                        }
                        writer
                            .write_event(Event::Start(ne))
                            .map_err(|er| er.to_string())?;
                    } else {
                        writer
                            .write_event(Event::Start(e.into_owned()))
                            .map_err(|er| er.to_string())?;
                        writer
                            .write_event(Event::Text(BytesText::new(text_val)))
                            .map_err(|er| er.to_string())?;
                        replace_text_depth = Some(stack.len());
                        wrote_replacement_text = true;
                    }
                } else {
                    writer
                        .write_event(Event::Start(e.into_owned()))
                        .map_err(|er| er.to_string())?;
                }
            }
            Event::Empty(e) => {
                let tag = e.name().into_inner().to_string();
                let attrs = collect_attrs(&e)?;
                stack.push((tag.clone(), attrs.clone()));
                let matched = !patched && xpath_matches_stack(&steps, &stack);
                if matched {
                    patched = true;
                    if let Some(target_attr) = attr_opt {
                        let mut ne = BytesStart::new(tag);
                        let mut found = false;
                        for (k, v) in attrs {
                            if k == target_attr {
                                ne.push_attribute((k.as_str(), text_val));
                                found = true;
                            } else {
                                ne.push_attribute((k.as_str(), v.as_str()));
                            }
                        }
                        if !found {
                            ne.push_attribute((target_attr, text_val));
                        }
                        writer
                            .write_event(Event::Empty(ne))
                            .map_err(|er| er.to_string())?;
                    } else {
                        let open = e.into_owned();
                        let end = open.to_end().into_owned();
                        writer
                            .write_event(Event::Start(open))
                            .map_err(|er| er.to_string())?;
                        writer
                            .write_event(Event::Text(BytesText::new(text_val)))
                            .map_err(|er| er.to_string())?;
                        writer
                            .write_event(Event::End(end))
                            .map_err(|er| er.to_string())?;
                    }
                } else {
                    writer
                        .write_event(Event::Empty(e.into_owned()))
                        .map_err(|er| er.to_string())?;
                }
                stack.pop();
            }
            Event::End(e) => {
                if replace_text_depth == Some(stack.len()) {
                    replace_text_depth = None;
                    wrote_replacement_text = false;
                }
                writer
                    .write_event(Event::End(e.into_owned()))
                    .map_err(|er| er.to_string())?;
                stack.pop();
            }
            Event::Text(e) => {
                if !(replace_text_depth == Some(stack.len()) && wrote_replacement_text) {
                    writer
                        .write_event(Event::Text(e.into_owned()))
                        .map_err(|er| er.to_string())?;
                }
            }
            Event::Eof => break,
            other => {
                if !(replace_text_depth == Some(stack.len())
                    && matches!(other, Event::CData(_) | Event::GeneralRef(_)))
                {
                    writer
                        .write_event(other.into_owned())
                        .map_err(|er| er.to_string())?;
                }
            }
        }
    }

    if patched {
        let out = writer.into_inner().into_inner();
        write_atomic(path, &out, 0o644).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn apply_handler(
    handler_path: &Path,
    base_root: &Path,
    ctx: &serde_json::Map<String, Value>,
    phase: &str,
    allow_hooks: bool,
) -> Result<(), String> {
    let raw = fs::read(handler_path)
        .map_err(|e| format!("Cannot read handler {}: {e}", handler_path.display()))?;
    let h_val: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("Invalid handler JSON {}: {e}", handler_path.display()))?;
    let Value::Object(h) = h_val else {
        return Err("Handler JSON root must be an object.".to_string());
    };
    let upperdir_s = ctx
        .get("upperdir")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing 'upperdir' in handler context".to_string())?;
    let upperdir = Path::new(upperdir_s);

    if phase == "pre" {
        if let Some(items) = h.get("copy_files").and_then(Value::as_array) {
            for cp_item in items {
                let Some(obj) = cp_item.as_object() else {
                    continue;
                };
                let src_rel = obj.get("src").and_then(Value::as_str).unwrap_or("");
                let dst_rel = obj.get("dst").and_then(Value::as_str).unwrap_or("");
                let src = safe_join(base_root, &render_vars(src_rel, ctx))?;
                let dst = safe_join(upperdir, &render_vars(dst_rel, ctx))?;
                let overwrite = obj.get("overwrite").and_then(Value::as_bool).unwrap_or(false);
                if src.is_file() && (overwrite || !dst.exists()) {
                    if let Some(p) = dst.parent() {
                        fs::create_dir_all(p).map_err(|e| e.to_string())?;
                    }
                    fs::copy(&src, &dst).map_err(|e| e.to_string())?;
                }
            }
        }
        if let Some(patches) = h.get("patches").and_then(Value::as_array) {
            for pt in patches {
                let Some(obj) = pt.as_object() else {
                    continue;
                };
                let file_raw = obj.get("file").and_then(Value::as_str).unwrap_or("");
                let rel = render_vars(file_raw, ctx);
                let target = safe_join(upperdir, &rel)?;
                let base_src = safe_join(base_root, &rel)?;
                if !target.exists() && base_src.is_file() {
                    if let Some(p) = target.parent() {
                        fs::create_dir_all(p).map_err(|e| e.to_string())?;
                    }
                    fs::copy(&base_src, &target).map_err(|e| e.to_string())?;
                }
                match obj.get("type").and_then(Value::as_str) {
                    Some("ini") => {
                        let sec = obj.get("section").and_then(Value::as_str).unwrap_or("");
                        let key = obj.get("key").and_then(Value::as_str).unwrap_or("");
                        let val_s = obj.get("value").map(val_as_str).unwrap_or_default();
                        apply_ini_patch(&target, sec, key, &render_vars(&val_s, ctx))?;
                    }
                    Some("text") => {
                        let find = obj.get("find").and_then(Value::as_str).unwrap_or("");
                        let repl = obj.get("replace").map(val_as_str).unwrap_or_default();
                        let use_rx = obj.get("regex").and_then(Value::as_bool).unwrap_or(false);
                        apply_text_replace(&target, find, &render_vars(&repl, ctx), use_rx)?;
                    }
                    Some("xml") => {
                        let xpath = obj.get("xpath").and_then(Value::as_str).unwrap_or("");
                        let val_s = obj.get("value").map(val_as_str).unwrap_or_default();
                        let attr = obj.get("attr").and_then(Value::as_str);
                        apply_xml_patch(&target, xpath, &render_vars(&val_s, ctx), attr)?;
                    }
                    _ => {}
                }
            }
        }
        if allow_hooks
            && let Some(hooks) = h.get("pre_hooks").and_then(Value::as_array)
        {
            for cmd_v in hooks {
                if let Some(cmd_arr) = cmd_v.as_array()
                    && !cmd_arr.is_empty()
                {
                    let rendered: Vec<String> = cmd_arr
                        .iter()
                        .map(|x| render_vars(&val_as_str(x), ctx))
                        .collect();
                    let st = Command::new(&rendered[0])
                        .args(&rendered[1..])
                        .status()
                        .map_err(|e| format!("pre_hook {} failed: {e}", rendered[0]))?;
                    if !st.success() {
                        return Err(format!("pre_hook {} exited with {st}", rendered[0]));
                    }
                }
            }
        }
    } else if phase == "post" {
        if let Some(dels) = h.get("delete_on_close").and_then(Value::as_array) {
            for rel_v in dels {
                let rel = rel_v.as_str().unwrap_or("");
                let tp = safe_join(upperdir, &render_vars(rel, ctx))?;
                if let Ok(meta) = fs::symlink_metadata(&tp) {
                    if meta.file_type().is_symlink() || meta.is_file() {
                        let _ = fs::remove_file(&tp);
                    } else if meta.is_dir() {
                        let _ = fs::remove_dir_all(&tp);
                    }
                }
            }
        }
        if allow_hooks
            && let Some(hooks) = h.get("post_hooks").and_then(Value::as_array)
        {
            for cmd_v in hooks {
                if let Some(cmd_arr) = cmd_v.as_array()
                    && !cmd_arr.is_empty()
                {
                    let rendered: Vec<String> = cmd_arr
                        .iter()
                        .map(|x| render_vars(&val_as_str(x), ctx))
                        .collect();
                    let _ = Command::new(&rendered[0]).args(&rendered[1..]).status();
                }
            }
        }
    } else {
        return Err(format!("Invalid handler phase: {phase}"));
    }
    Ok(())
}

fn val_as_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-handler <handler.json> <base_root> <ctx.json> <pre|post> [--allow-hooks] | --import-zip <archive.zip> <slug>"
        );
        return 0;
    }
    if args[0] == "--import-zip" && args.len() >= 3 {
        let slug = &args[2];
        if !valid_slug(slug) {
            eprintln!("ERROR: Invalid slug: {slug}");
            return 1;
        }
        let dst = base_dir().join("handlers").join(slug);
        return match safe_extract_zip(Path::new(&args[1]), &dst) {
            Ok(()) => {
                println!("[split-handler] Extracted handler safely -> {}", dst.display());
                0
            }
            Err(e) => {
                eprintln!("ERROR: {e}");
                1
            }
        };
    }
    let allow_h = args.iter().any(|a| a == "--allow-hooks");
    let pos: Vec<&String> = args.iter().filter(|a| a.as_str() != "--allow-hooks").collect();
    if pos.len() < 4 || !matches!(pos[3].as_str(), "pre" | "post") {
        return 1;
    }
    let Ok(raw_ctx) = fs::read(pos[2]) else {
        eprintln!("ERROR: Cannot read ctx file {}", pos[2]);
        return 1;
    };
    let Ok(Value::Object(ctx)) = serde_json::from_slice::<Value>(&raw_ctx) else {
        eprintln!("ERROR: Invalid ctx JSON");
        return 1;
    };
    match apply_handler(
        Path::new(pos[0]),
        Path::new(pos[1]),
        &ctx,
        pos[3],
        allow_h,
    ) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ERROR: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_rejects_doctype_and_entity() {
        let dir = tempfile::tempdir().expect("td");
        let f1 = dir.path().join("dtd.xml");
        fs::write(&f1, r#"<!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><r><a/></r>"#).unwrap();
        assert!(apply_xml_patch(&f1, "a", "1", None).is_err());

        let f2 = dir.path().join("ent.xml");
        fs::write(&f2, "<r><!entity x 'y'><a/></r>").unwrap();
        assert!(apply_xml_patch(&f2, "a", "1", None).is_err());
    }

    #[test]
    fn xml_patches_text_and_attr_safely() {
        let dir = tempfile::tempdir().expect("td");
        let fp = dir.path().join("cfg.xml");
        fs::write(&fp, "<config><video width=\"800\"/><player>Old</player></config>").unwrap();
        apply_xml_patch(&fp, "video", "1280", Some("width")).expect("attr patch");
        apply_xml_patch(&fp, "player", "Player1", None).expect("text patch");
        let out = fs::read_to_string(&fp).unwrap();
        assert!(out.contains("width=\"1280\""), "got: {out}");
        assert!(out.contains("<player>Player1</player>"), "got: {out}");
    }

    #[test]
    fn handler_applies_ini_text_xml_and_delete_on_close() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("upper");
        fs::create_dir_all(&base_root).unwrap();
        fs::create_dir_all(&upper).unwrap();
        fs::write(base_root.join("settings.ini"), "[Video]\nWidth=800\n").unwrap();
        fs::write(base_root.join("name.txt"), "NAME=default\n").unwrap();
        let hp = dir.path().join("h.json");
        fs::write(
            &hp,
            serde_json::json!({
                "patches": [
                    {"type": "ini", "file": "settings.ini", "section": "Video", "key": "Width", "value": "{iw}"},
                    {"type": "text", "file": "name.txt", "find": "NAME=.*", "replace": "NAME={player}", "regex": true}
                ],
                "delete_on_close": ["name.txt"]
            })
            .to_string(),
        )
        .unwrap();
        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));
        ctx.insert("iw".into(), Value::Number(960.into()));
        ctx.insert("player".into(), Value::String("Player1".into()));
        apply_handler(&hp, &base_root, &ctx, "pre", false).expect("pre");
        assert!(fs::read_to_string(upper.join("settings.ini")).unwrap().contains("Width=960"));
        assert_eq!(fs::read_to_string(upper.join("name.txt")).unwrap(), "NAME=Player1\n");
        apply_handler(&hp, &base_root, &ctx, "post", false).expect("post");
        assert!(!upper.join("name.txt").exists());
    }
}
