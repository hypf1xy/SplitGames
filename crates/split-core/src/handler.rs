//! Safe declarative handler engine (INI/Text/XML overlay patches, copy, cleanup, Zip-Slip guard).

use crate::archive::{ensure_no_symlink_components, safe_extract_zip, safe_join, validate_rel_path};
use crate::emu_cfg::OrderedIni;
use crate::sha256::sha256_hex;
use crate::sysutil::{base_dir, valid_slug, write_atomic};
use quick_xml::Reader;
use quick_xml::Writer;
use quick_xml::events::{BytesStart, BytesText, Event};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_XML_BYTES: u64 = 8 * 1024 * 1024;

fn ensure_no_symlink_under(root: &Path, target: &Path) -> Result<(), String> {
    let rel = target
        .strip_prefix(root)
        .map_err(|_| format!("Path escapes root: {}", target.display()))?;
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!("Refusing symlink path component: {}", cur.display()));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("symlink_metadata {}: {e}", cur.display())),
        }
    }
    Ok(())
}

fn levenshtein(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() {
        return bc.len();
    }
    if bc.is_empty() {
        return ac.len();
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut cur = vec![0usize; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bc.len()]
}

fn suggest_key<'a>(needle: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let max_dist = (needle.chars().count() / 2).clamp(2, 4);
    candidates
        .into_iter()
        .map(|c| (levenshtein(needle, c), c))
        .filter(|(d, _)| *d <= max_dist)
        .min_by_key(|(d, c)| (*d, *c))
        .map(|(_, c)| c)
}

fn format_ctx_value(v: &Value) -> String {
    match v {
        Value::String(st) => st.clone(),
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        other => other.to_string(),
    }
}

pub fn render_vars(val: &str, ctx: &serde_json::Map<String, Value>) -> String {
    let mut out = String::with_capacity(val.len());
    let mut rest = val;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('}') {
            let key = &after_open[..close];
            if let Some(v) = ctx.get(key) {
                out.push_str(&format_ctx_value(v));
                rest = &after_open[close + 1..];
                continue;
            }
            out.push('{');
            rest = after_open;
        } else {
            out.push_str(&rest[open..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

pub fn render_vars_strict(
    val: &str,
    ctx: &serde_json::Map<String, Value>,
) -> Result<String, String> {
    let mut out = String::with_capacity(val.len());
    let mut rest = val;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(stripped) = after_open.strip_prefix('{') {
            out.push('{');
            rest = stripped;
            continue;
        }
        let Some(close) = after_open.find('}') else {
            return Err(format!("E_TEMPLATE_INVALID: unclosed '{{' in {val:?}"));
        };
        let key = &after_open[..close];
        if key.is_empty() || key.contains('{') || key.contains('\n') {
            return Err(format!("E_TEMPLATE_INVALID: invalid placeholder '{{{key}}}' in {val:?}"));
        }
        let Some(v) = ctx.get(key) else {
            let hint = suggest_key(key, ctx.keys().map(String::as_str))
                .map(|s| format!(" (did you mean '{{{s}}}'?)"))
                .unwrap_or_default();
            return Err(format!(
                "E_TEMPLATE_INVALID: unknown template variable '{{{key}}}'{hint}"
            ));
        };
        out.push_str(&format_ctx_value(v));
        rest = &after_open[close + 1..];
    }
    if rest.contains("}}") {
        out.push_str(&rest.replace("}}", "}"));
    } else {
        out.push_str(rest);
    }
    Ok(out)
}

const VALID_ROOTS: &[&str] = &["game", "windata", "home", "prefix"];
const TOP_LEVEL_KEYS: &[&str] = &[
    "copy_files",
    "patches",
    "delete_on_close",
    "pre_hooks",
    "post_hooks",
    "schema_ver",
    "name",
    "id",
    "description",
    "notes",
    "meta",
];
const COPY_ITEM_KEYS: &[&str] = &[
    "src",
    "dst",
    "overwrite",
    "optional",
    "root",
    "src_root",
    "dst_root",
];
const PATCH_ITEM_KEYS: &[&str] = &[
    "type",
    "file",
    "root",
    "encoding",
    "section",
    "key",
    "value",
    "find",
    "replace",
    "regex",
    "xpath",
    "attr",
    "optional",
];
const DELETE_ITEM_KEYS: &[&str] = &["root", "file"];

fn check_allowed_keys(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    context: &str,
) -> Result<(), String> {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            let hint = suggest_key(k, allowed.iter().copied())
                .map(|s| format!(" (did you mean '{s}'?)"))
                .unwrap_or_default();
            return Err(format!("Unknown field '{k}' in {context}{hint}"));
        }
    }
    Ok(())
}

fn parse_root_field<'a>(
    obj: &'a serde_json::Map<String, Value>,
    field: &str,
    default: &'a str,
) -> Result<&'a str, String> {
    match obj.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if VALID_ROOTS.contains(&trimmed) {
                Ok(trimmed)
            } else {
                let hint = suggest_key(trimmed, VALID_ROOTS.iter().copied())
                    .map(|c| format!(" (did you mean '{c}'?)"))
                    .unwrap_or_default();
                Err(format!(
                    "Unknown root '{trimmed}' in '{field}'{hint}; expected one of: game, windata, home, prefix"
                ))
            }
        }
        Some(_) => Err(format!("Field '{field}' must be a string")),
    }
}

fn resolve_abs_existing_dir(label: &str, raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(format!("Missing or invalid '{label}' directory in handler context"));
    }
    let p = Path::new(raw);
    if !p.is_absolute() {
        return Err(format!("Root '{label}' must be an absolute path: {raw:?}"));
    }
    let meta = fs::symlink_metadata(p)
        .map_err(|e| format!("Root '{label}' is unavailable ({raw}): {e}"))?;
    if meta.file_type().is_symlink() {
        return Err(format!("Refusing symlink root '{label}': {raw}"));
    }
    if !meta.is_dir() {
        return Err(format!("Root '{label}' is not a directory: {raw}"));
    }
    fs::canonicalize(p).map_err(|e| format!("Cannot canonicalize root '{label}': {e}"))
}

fn resolve_named_root(
    root: &str,
    base_root: &Path,
    ctx: &serde_json::Map<String, Value>,
) -> Result<PathBuf, String> {
    match root {
        "game" => fs::canonicalize(base_root)
            .map_err(|e| format!("Cannot canonicalize game root {}: {e}", base_root.display())),
        "windata" => {
            let raw = ctx.get("windata").and_then(Value::as_str).unwrap_or("");
            resolve_abs_existing_dir("windata", raw)
        }
        "home" => {
            let raw = ctx
                .get("home")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| ctx.get("linux_home").and_then(Value::as_str))
                .unwrap_or("");
            resolve_abs_existing_dir("home", raw)
        }
        "prefix" => {
            let raw = ctx.get("prefix").and_then(Value::as_str).unwrap_or("");
            resolve_abs_existing_dir("prefix", raw)
        }
        other => Err(format!("Unknown root '{other}'")),
    }
}

/// Checks whether `no_overlay=true` would silently bypass active handler file(s).
/// Returns `Ok(Some(warning))` when explicitly overridden by `ignore_handler`,
/// `Ok(None)` when safe to proceed, or `Err(...)` to block silent skipping.
pub fn check_no_overlay_handler_conflict(
    slug: &str,
    handler_files: &[&Path],
    no_overlay: bool,
    ignore_handler: bool,
) -> Result<Option<String>, String> {
    if !no_overlay || handler_files.is_empty() {
        return Ok(None);
    }
    let names = handler_files
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect::<Vec<_>>()
        .join(", ");
    if ignore_handler {
        return Ok(Some(format!(
            "Skipping handler(s) [{names}] for '{slug}' because no_overlay=true and ignore_handler/--ignore-handler is set."
        )));
    }
    Err(format!(
        "Handler(s) [{names}] exist for '{slug}' but no_overlay=true prevents applying overlay patches. Disable no_overlay, or pass --ignore-handler (ignore_handler=true) to run without the handler."
    ))
}

/// Removes unmodified legacy handler-generated copies from `upperdir` so they cannot shadow
/// updated game files or the fresh `generated_dir` config layer. User/game-modified files
/// (whose SHA-256 differs from the recorded hash) are preserved untouched.
pub fn prune_stale_upper_copies(
    upperdir: &Path,
    generated_dir: &Path,
    state_file: &Path,
    written_game_rels: &[PathBuf],
) -> Result<Vec<PathBuf>, String> {
    let mut prev_hashes: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(meta) = fs::symlink_metadata(state_file)
        && meta.file_type().is_file()
        && let Ok(raw) = read_capped_regular_handler(state_file, 1024 * 1024)
        && let Ok(val) = serde_json::from_slice::<Value>(&raw)
        && let Some(files) = val.get("files").and_then(Value::as_object)
    {
        for (k, v) in files {
            if let Some(h) = v.as_str() {
                prev_hashes.insert(k.clone(), h.to_string());
            }
        }
    }

    let mut removed = Vec::new();
    if upperdir.is_dir()
        && let Ok(upper_real) = fs::canonicalize(upperdir)
    {
        for (rel_s, prev_sha) in &prev_hashes {
            let Ok(rel_clean) = validate_rel_path(rel_s) else {
                continue;
            };
            if rel_clean.as_os_str().is_empty() {
                continue;
            }
            if ensure_no_symlink_components(&upper_real, &rel_clean).is_err() {
                continue;
            }
            let up_p = upper_real.join(&rel_clean);
            if let Ok(meta) = fs::symlink_metadata(&up_p)
                && meta.file_type().is_file()
                && let Ok(bytes) = read_capped_regular_handler(&up_p, MAX_COPY_BYTES)
            {
                let cur_sha = sha256_hex(&bytes);
                if cur_sha == *prev_sha {
                    if fs::remove_file(&up_p).is_ok() {
                        removed.push(rel_clean);
                    }
                } else {
                    eprintln!(
                        "[split-handler] WARN: Keeping modified file in upperdir (may shadow generated config): {}",
                        up_p.display()
                    );
                }
            }
        }
    }

    let mut next_hashes = serde_json::Map::new();
    if generated_dir.is_dir()
        && let Ok(gen_real) = fs::canonicalize(generated_dir)
    {
        for rel in written_game_rels {
            let rel_s = rel.to_string_lossy().into_owned();
            if rel_s.is_empty() {
                continue;
            }
            let gp = gen_real.join(rel);
            if let Ok(meta) = fs::symlink_metadata(&gp)
                && meta.file_type().is_file()
                && let Ok(bytes) = read_capped_regular_handler(&gp, MAX_COPY_BYTES)
            {
                next_hashes.insert(rel_s, Value::String(sha256_hex(&bytes)));
            }
        }
    }

    if let Some(par) = state_file.parent() {
        fs::create_dir_all(par).map_err(|e| e.to_string())?;
    }
    let payload = serde_json::json!({ "files": next_hashes }).to_string();
    write_atomic(state_file, payload.as_bytes(), 0o600).map_err(|e| e.to_string())?;
    Ok(removed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16LeBom,
    Utf16BeBom,
    Utf16Le,
    Utf16Be,
}

pub fn parse_text_encoding(spec: &str) -> Result<TextEncoding, String> {
    match spec.trim().to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => Ok(TextEncoding::Utf8),
        "utf-8-bom" | "utf8-bom" => Ok(TextEncoding::Utf8Bom),
        "utf-16" | "utf-16le-bom" | "utf16le-bom" | "utf-16-le-bom" => Ok(TextEncoding::Utf16LeBom),
        "utf-16be-bom" | "utf16be-bom" | "utf-16-be-bom" => Ok(TextEncoding::Utf16BeBom),
        "utf-16le" | "utf16le" | "utf-16-le" => Ok(TextEncoding::Utf16Le),
        "utf-16be" | "utf16be" | "utf-16-be" => Ok(TextEncoding::Utf16Be),
        other => Err(format!("Unsupported encoding {other:?}")),
    }
}

fn decode_utf16_strict(bytes: &[u8], be: bool) -> Result<String, String> {
    let (chunks, rem) = bytes.as_chunks::<2>();
    if !rem.is_empty() {
        return Err("Invalid UTF-16 data: odd byte length".to_string());
    }
    let u16s: Vec<u16> = chunks
        .iter()
        .map(|&c| if be { u16::from_be_bytes(c) } else { u16::from_le_bytes(c) })
        .collect();
    String::from_utf16(&u16s).map_err(|e| format!("Invalid UTF-16 sequence: {e}"))
}

fn looks_like_utf16(raw: &[u8]) -> Option<TextEncoding> {
    let (chunks, rem) = raw.as_chunks::<2>();
    if chunks.len() < 2 || !rem.is_empty() {
        return None;
    }
    let mut even_nul = 0usize;
    let mut odd_nul = 0usize;
    for &[b0, b1] in chunks {
        if b0 == 0 {
            even_nul += 1;
        }
        if b1 == 0 {
            odd_nul += 1;
        }
    }
    let n = chunks.len();
    if odd_nul * 4 >= n && even_nul * 4 < n && decode_utf16_strict(raw, false).is_ok() {
        Some(TextEncoding::Utf16Le)
    } else if even_nul * 4 >= n && odd_nul * 4 < n && decode_utf16_strict(raw, true).is_ok() {
        Some(TextEncoding::Utf16Be)
    } else {
        None
    }
}

pub(crate) fn decode_text_bytes(raw: &[u8], hint: Option<TextEncoding>) -> Result<(String, TextEncoding), String> {
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Ok((String::from_utf8_lossy(rest).into_owned(), TextEncoding::Utf8Bom));
    }
    if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
        return Ok((decode_utf16_strict(rest, false)?, TextEncoding::Utf16LeBom));
    }
    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        return Ok((decode_utf16_strict(rest, true)?, TextEncoding::Utf16BeBom));
    }
    if let Some(enc) = hint {
        return match enc {
            TextEncoding::Utf16Le | TextEncoding::Utf16LeBom => {
                Ok((decode_utf16_strict(raw, false)?, enc))
            }
            TextEncoding::Utf16Be | TextEncoding::Utf16BeBom => {
                Ok((decode_utf16_strict(raw, true)?, enc))
            }
            TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
                Ok((String::from_utf8_lossy(raw).into_owned(), enc))
            }
        };
    }
    if let Some(enc) = looks_like_utf16(raw) {
        let be = enc == TextEncoding::Utf16Be;
        return Ok((decode_utf16_strict(raw, be)?, enc));
    }
    Ok((String::from_utf8_lossy(raw).into_owned(), TextEncoding::Utf8))
}

pub(crate) fn encode_text(text: &str, enc: TextEncoding) -> Vec<u8> {
    match enc {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(3 + text.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            out
        }
        TextEncoding::Utf16LeBom => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        TextEncoding::Utf16BeBom => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        TextEncoding::Utf16Le => text
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect(),
        TextEncoding::Utf16Be => text
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect(),
    }
}

pub fn apply_ini_patch(path: &Path, section: &str, key: &str, value: &str) -> Result<(), String> {
    apply_ini_patch_with_encoding(path, section, key, value, None)
}

const MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_COPY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_HANDLER_JSON_BYTES: u64 = 4 * 1024 * 1024;
const MAX_REGEX_PATTERN_LEN: usize = 4096;
const MAX_XML_DEPTH: usize = 128;
const MAX_XPATH_STEPS: usize = 32;

fn read_capped_regular_handler(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(nix::libc::ELOOP) {
                format!("Refusing symlink file: {}", path.display())
            } else {
                e.to_string()
            }
        })?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() {
        return Err(format!("Refusing non-regular file: {}", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!("File exceeds {max_bytes} byte limit: {}", path.display()));
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    f.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("File exceeds {max_bytes} byte limit: {}", path.display()));
    }
    Ok(buf)
}

fn copy_regular_capped(src: &Path, dst: &Path, max_bytes: u64) -> Result<(), String> {
    use std::io::{self, Read};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    if let Ok(dm) = fs::symlink_metadata(dst)
        && dm.file_type().is_symlink()
    {
        return Err(format!("Refusing to overwrite symlink: {}", dst.display()));
    }
    let src_f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(src)
        .map_err(|e| {
            if e.raw_os_error() == Some(nix::libc::ELOOP) {
                format!("Refusing symlink source: {}", src.display())
            } else {
                e.to_string()
            }
        })?;
    let meta = src_f.metadata().map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() {
        return Err(format!("Refusing non-regular source: {}", src.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!("Source exceeds {max_bytes} byte limit: {}", src.display()));
    }
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut dst_f = tmp.reopen().map_err(|e| e.to_string())?;
    let mut limited = src_f.take(max_bytes.saturating_add(1));
    let written = io::copy(&mut limited, &mut dst_f).map_err(|e| e.to_string())?;
    if written > max_bytes {
        return Err(format!("Source grew beyond {max_bytes} byte limit: {}", src.display()));
    }
    let mode = meta.permissions().mode() & 0o777;
    let safe_mode = if mode == 0 { 0o644 } else { mode };
    let _ = dst_f.set_permissions(fs::Permissions::from_mode(safe_mode));
    dst_f.sync_all().map_err(|e| e.to_string())?;
    tmp.persist(dst)
        .map_err(|e| format!("persist {}: {}", dst.display(), e.error))?;
    Ok(())
}

pub(crate) fn is_valid_xml_attr_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
        && !name.as_bytes()[0].is_ascii_digit()
}

pub fn apply_ini_patch_with_encoding(
    path: &Path,
    section: &str,
    key: &str,
    value: &str,
    enc_hint: Option<TextEncoding>,
) -> Result<(), String> {
    let (txt, detected_enc) = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (String::new(), enc_hint.unwrap_or(TextEncoding::Utf8))
        }
        Err(e) => return Err(e.to_string()),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("Refusing symlink file: {}", path.display()));
        }
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(format!("Refusing non-regular file: {}", path.display()));
        }
        Ok(_) => {
            let raw = read_capped_regular_handler(path, MAX_TEXT_BYTES)?;
            decode_text_bytes(&raw, enc_hint)?
        }
    };
    let uses_crlf = txt.contains("\r\n");
    let norm = if uses_crlf { txt.replace("\r\n", "\n") } else { txt };
    let mut ini = OrderedIni::parse(&norm);
    ini.set(section, key, value);
    let mut rendered = ini.render();
    if uses_crlf {
        rendered = rendered.replace('\n', "\r\n");
    }
    let out_bytes = encode_text(&rendered, enc_hint.unwrap_or(detected_enc));
    write_atomic(path, &out_bytes, 0o644).map_err(|e| e.to_string())
}

pub fn apply_text_replace(
    path: &Path,
    pattern: &str,
    repl: &str,
    use_regex: bool,
) -> Result<(), String> {
    apply_text_replace_with_encoding(path, pattern, repl, use_regex, None)
}

pub fn apply_text_replace_with_encoding(
    path: &Path,
    pattern: &str,
    repl: &str,
    use_regex: bool,
    enc_hint: Option<TextEncoding>,
) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("Refusing symlink file: {}", path.display()));
        }
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(format!("Refusing non-regular file: {}", path.display()));
        }
        Ok(_) => {}
    }
    let raw = read_capped_regular_handler(path, MAX_TEXT_BYTES)?;
    let (txt, detected_enc) = decode_text_bytes(&raw, enc_hint)?;
    let max_out = (MAX_TEXT_BYTES as usize).saturating_add(1024 * 1024);
    let out = if use_regex {
        if pattern.len() > MAX_REGEX_PATTERN_LEN {
            return Err(format!("Regex pattern exceeds {MAX_REGEX_PATTERN_LEN} bytes"));
        }
        let re = regex::RegexBuilder::new(pattern)
            .size_limit(1024 * 1024)
            .dfa_size_limit(1024 * 1024)
            .build()
            .map_err(|e| format!("Invalid regex {pattern:?}: {e}"))?;
        let mut buf = String::with_capacity(txt.len().min(64 * 1024));
        let mut expanded = String::new();
        let mut last = 0usize;
        for caps in re.captures_iter(&txt) {
            let m = caps.get(0).expect("full match");
            let seg = &txt[last..m.start()];
            expanded.clear();
            caps.expand(repl, &mut expanded);
            if buf.len().saturating_add(seg.len()).saturating_add(expanded.len()) > max_out {
                return Err("Text patch output exceeds size limit".to_string());
            }
            buf.push_str(seg);
            buf.push_str(&expanded);
            last = m.end();
        }
        let tail = &txt[last..];
        if buf.len().saturating_add(tail.len()) > max_out {
            return Err("Text patch output exceeds size limit".to_string());
        }
        buf.push_str(tail);
        buf
    } else if pattern.is_empty() {
        if repl.len().saturating_mul(txt.chars().count().saturating_add(1)).saturating_add(txt.len()) > max_out {
            return Err("Text patch output exceeds size limit".to_string());
        }
        txt.replace(pattern, repl)
    } else {
        let mut buf = String::with_capacity(txt.len().min(64 * 1024));
        let mut rest = txt.as_str();
        while let Some(pos) = rest.find(pattern) {
            if buf.len().saturating_add(pos).saturating_add(repl.len()) > max_out {
                return Err("Text patch output exceeds size limit".to_string());
            }
            buf.push_str(&rest[..pos]);
            buf.push_str(repl);
            rest = &rest[pos + pattern.len()..];
        }
        if buf.len().saturating_add(rest.len()) > max_out {
            return Err("Text patch output exceeds size limit".to_string());
        }
        buf.push_str(rest);
        buf
    };
    let out_bytes = encode_text(&out, enc_hint.unwrap_or(detected_enc));
    write_atomic(path, &out_bytes, 0o644).map_err(|e| e.to_string())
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

fn parse_xpath(xpath: &str) -> (Vec<XPathStep>, bool) {
    let mut s = xpath.trim();
    let mut anchored_root = false;
    if let Some(rest) = s.strip_prefix("./") {
        s = rest;
    } else if s.starts_with("//") {
        // Preserve leading `//` so the first step gets `descendant = true`
    } else if let Some(rest) = s.strip_prefix('/') {
        s = rest;
        anchored_root = true;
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
    (steps, anchored_root)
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

fn xpath_matches_stack(
    steps: &[XPathStep],
    anchored_root: bool,
    stack: &[(String, Vec<(String, String)>)],
) -> bool {
    if steps.is_empty() || stack.is_empty() {
        return false;
    }
    let path = if anchored_root
        || steps[0].descendant
        || (steps.len() >= 2 && step_matches(&steps[0], &stack[0].0, &stack[0].1))
        || (stack.len() == 1 && step_matches(&steps[0], &stack[0].0, &stack[0].1))
    {
        stack
    } else if stack.len() > 1 {
        &stack[1..]
    } else {
        return false;
    };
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

pub(crate) fn contains_dtd_or_entity(xml: &str) -> bool {
    let low = xml.to_ascii_lowercase();
    let mut rest = low.as_str();
    while let Some(pos) = rest.find("<!") {
        let after = rest[pos + 2..].trim_start();
        if after.starts_with("doctype") || after.starts_with("entity") {
            return true;
        }
        rest = &rest[pos + 2..];
    }
    false
}

pub fn apply_xml_patch(
    path: &Path,
    xpath: &str,
    text_val: &str,
    attr_opt: Option<&str>,
) -> Result<(), String> {
    if let Some(target_attr) = attr_opt
        && !is_valid_xml_attr_name(target_attr)
    {
        return Err(format!("Invalid XML attribute name: {target_attr:?}"));
    }
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!("Refusing symlink XML file: {}", path.display()));
        }
        Ok(m) if !m.file_type().is_file() => {
            return Err(format!("Refusing non-regular XML file: {}", path.display()));
        }
        Ok(m) => m,
    };
    if meta.len() > MAX_XML_BYTES {
        return Ok(());
    }
    let raw = read_capped_regular_handler(path, MAX_XML_BYTES)?;
    let xml_enc = if raw.starts_with(&[0xFF, 0xFE]) {
        TextEncoding::Utf16LeBom
    } else if raw.starts_with(&[0xFE, 0xFF]) {
        TextEncoding::Utf16BeBom
    } else if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        TextEncoding::Utf8Bom
    } else {
        TextEncoding::Utf8
    };
    let xml = decode_xml_bytes(&raw);
    if contains_dtd_or_entity(&xml) {
        return Err(format!(
            "Refusing XML with DTD/ENTITY declaration: {}",
            path.display()
        ));
    }

    let (steps, anchored_root) = parse_xpath(xpath);
    if steps.is_empty() || steps.len() > MAX_XPATH_STEPS || xpath.matches("//").count() > 6 {
        return Err(format!("XPath exceeds max complexity ({MAX_XPATH_STEPS}): {xpath:?}"));
    }
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().check_comments = true;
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
                if stack.len() >= MAX_XML_DEPTH {
                    return Err(format!("XML nesting depth exceeded in {}", path.display()));
                }
                let tag = e.name().into_inner().to_string();
                let attrs = collect_attrs(&e)?;
                stack.push((tag.clone(), attrs.clone()));
                if replace_text_depth.is_some_and(|d| stack.len() > d) {
                    continue;
                }
                if !patched && xpath_matches_stack(&steps, anchored_root, &stack) {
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
                if replace_text_depth.is_some() {
                    continue;
                }
                if stack.len() >= MAX_XML_DEPTH {
                    return Err(format!("XML nesting depth exceeded in {}", path.display()));
                }
                let tag = e.name().into_inner().to_string();
                let attrs = collect_attrs(&e)?;
                stack.push((tag.clone(), attrs.clone()));
                let matched = !patched && xpath_matches_stack(&steps, anchored_root, &stack);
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
                if replace_text_depth.is_some_and(|d| stack.len() > d) {
                    stack.pop();
                    continue;
                }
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
                if !(replace_text_depth.is_some_and(|d| stack.len() >= d) && wrote_replacement_text) {
                    writer
                        .write_event(Event::Text(e.into_owned()))
                        .map_err(|er| er.to_string())?;
                }
            }
            Event::Eof => break,
            other => {
                if !replace_text_depth.is_some_and(|d| stack.len() > d)
                    && !(replace_text_depth == Some(stack.len())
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
        if out.len() as u64 > MAX_XML_BYTES.saturating_add(1024 * 1024) {
            return Err(format!("Patched XML exceeds size limit: {}", path.display()));
        }
        let out_bytes = if xml_enc == TextEncoding::Utf8 {
            out
        } else {
            let s = String::from_utf8_lossy(&out);
            encode_text(&s, xml_enc)
        };
        write_atomic(path, &out_bytes, 0o644).map_err(|e| e.to_string())?;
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
    apply_handler_layered(&[handler_path], base_root, ctx, phase, allow_hooks).map(|_| ())
}

/// Applies one or more handler JSON layers in order (e.g., recipe-managed `.fix.json`
/// followed by user-managed `.json`).
///
/// When `ctx["generated_dir"]` is provided during `pre`, `root = "game"` outputs are written
/// into that fresh config layer rather than polluting persistent `upperdir` (`gamesaves/<slug>`).
/// Each `(root, rel)` target file is seeded from the pristine source at most once per call so
/// multiple layers compose cleanly while repeated launches always rebuild deterministically.
pub fn apply_handler_layered(
    handler_paths: &[&Path],
    base_root: &Path,
    ctx: &serde_json::Map<String, Value>,
    phase: &str,
    allow_hooks: bool,
) -> Result<Vec<PathBuf>, String> {
    if !matches!(phase, "pre" | "post") {
        return Err(format!("Invalid handler phase: {phase}"));
    }
    let upperdir_s = ctx
        .get("upperdir")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing 'upperdir' in handler context".to_string())?;
    let upperdir = Path::new(upperdir_s);
    if upperdir_s.is_empty() || upperdir_s.contains('\0') || !upperdir.is_absolute() {
        return Err("Invalid 'upperdir' in handler context".to_string());
    }
    fs::create_dir_all(upperdir).map_err(|e| e.to_string())?;
    let upperdir_real = fs::canonicalize(upperdir).map_err(|e| e.to_string())?;

    let gen_dir_real = match ctx.get("generated_dir").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => {
            if s.contains('\0') || !Path::new(s).is_absolute() {
                return Err("Invalid 'generated_dir' in handler context".to_string());
            }
            if let Ok(m) = fs::symlink_metadata(s)
                && m.file_type().is_symlink()
            {
                return Err(format!("Refusing symlink generated_dir: {s}"));
            }
            fs::create_dir_all(s).map_err(|e| e.to_string())?;
            Some(fs::canonicalize(s).map_err(|e| e.to_string())?)
        }
        _ => None,
    };
    let game_write_root = gen_dir_real.as_deref().unwrap_or(&upperdir_real);
    let base_real_opt = fs::canonicalize(base_root).ok();

    let mut seeded_targets: HashSet<(String, PathBuf)> = HashSet::new();
    let mut written_game_rels: Vec<PathBuf> = Vec::new();
    let mut record_written_game = |rel: &Path| {
        if !written_game_rels.iter().any(|p| p == rel) {
            written_game_rels.push(rel.to_path_buf());
        }
    };

    for handler_path in handler_paths {
        let raw = read_capped_regular_handler(handler_path, MAX_HANDLER_JSON_BYTES)
            .map_err(|e| format!("Cannot read handler {}: {e}", handler_path.display()))?;
        let h_val: Value = serde_json::from_slice(&raw)
            .map_err(|e| format!("Invalid handler JSON {}: {e}", handler_path.display()))?;
        let Value::Object(h) = h_val else {
            return Err("Handler JSON root must be an object.".to_string());
        };
        check_allowed_keys(&h, TOP_LEVEL_KEYS, "handler root")?;
        // Trusted roots for interpreter script hooks: the handler's own
        // directory and the game base root (canonicalized).
        let mut script_roots: Vec<PathBuf> = Vec::new();
        if let Some(parent) = handler_path.parent()
            && let Ok(canon) = fs::canonicalize(parent)
        {
            script_roots.push(canon);
        }
        if let Some(base_real) = &base_real_opt {
            script_roots.push(base_real.clone());
        }

        if phase == "pre" {
            if let Some(items_v) = h.get("copy_files") {
                let items = items_v
                    .as_array()
                    .ok_or_else(|| "Field 'copy_files' must be an array".to_string())?;
                for (idx, cp_item) in items.iter().enumerate() {
                    let obj = cp_item
                        .as_object()
                        .ok_or_else(|| format!("copy_files[{idx}] must be an object"))?;
                    check_allowed_keys(obj, COPY_ITEM_KEYS, &format!("copy_files[{idx}]"))?;
                    let default_root = parse_root_field(obj, "root", "game")?;
                    let src_root_name = parse_root_field(obj, "src_root", default_root)?;
                    let dst_root_name = parse_root_field(obj, "dst_root", default_root)?;
                    let optional = obj.get("optional").and_then(Value::as_bool).unwrap_or(false);
                    let src_rel = obj.get("src").and_then(Value::as_str).unwrap_or("");
                    let dst_rel = obj.get("dst").and_then(Value::as_str).unwrap_or("");
                    let src_rel_r = render_vars_strict(src_rel, ctx)?;
                    let dst_rel_r = render_vars_strict(dst_rel, ctx)?;
                    let src_clean = validate_rel_path(&src_rel_r)?;
                    let dst_clean = validate_rel_path(&dst_rel_r)?;
                    if src_clean.as_os_str().is_empty() || dst_clean.as_os_str().is_empty() {
                        return Err(format!("Empty path in handler copy_files[{idx}]"));
                    }
                    let src_root_dir = resolve_named_root(src_root_name, base_root, ctx)?;
                    ensure_no_symlink_components(&src_root_dir, &src_clean)?;
                    let dst_root_dir = if dst_root_name == "game" {
                        game_write_root.to_path_buf()
                    } else {
                        resolve_named_root(dst_root_name, base_root, ctx)?
                    };
                    ensure_no_symlink_components(&dst_root_dir, &dst_clean)?;
                    let src = safe_join(&src_root_dir, &src_rel_r)?;
                    let dst = safe_join(&dst_root_dir, &dst_rel_r)?;
                    ensure_no_symlink_under(&dst_root_dir, &dst)?;
                    let overwrite = obj
                        .get("overwrite")
                        .and_then(Value::as_bool)
                        .unwrap_or(gen_dir_real.is_some() && dst_root_name == "game");
                    let src_exists = fs::symlink_metadata(&src)
                        .is_ok_and(|m| m.file_type().is_file());
                    if !src_exists {
                        if optional {
                            continue;
                        }
                        return Err(format!(
                            "Missing copy source in copy_files[{idx}] (root='{src_root_name}'): {}",
                            src.display()
                        ));
                    }
                    if overwrite || fs::symlink_metadata(&dst).is_err() {
                        copy_regular_capped(&src, &dst, MAX_COPY_BYTES)?;
                        if dst_root_name == "game" {
                            seeded_targets.insert(("game".to_string(), dst_clean.clone()));
                            record_written_game(&dst_clean);
                        }
                    }
                }
            }
            if let Some(patches_v) = h.get("patches") {
                let patches = patches_v
                    .as_array()
                    .ok_or_else(|| "Field 'patches' must be an array".to_string())?;
                for (idx, pt) in patches.iter().enumerate() {
                    let obj = pt
                        .as_object()
                        .ok_or_else(|| format!("patches[{idx}] must be an object"))?;
                    check_allowed_keys(obj, PATCH_ITEM_KEYS, &format!("patches[{idx}]"))?;
                    let patch_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
                    if !matches!(patch_type, "ini" | "text" | "xml") {
                        let hint = suggest_key(patch_type, ["ini", "text", "xml"])
                            .map(|s| format!(" (did you mean '{s}'?)"))
                            .unwrap_or_default();
                        return Err(format!(
                            "Unknown patch type '{patch_type}' in patches[{idx}]{hint}; expected one of: ini, text, xml"
                        ));
                    }
                    let root_name = parse_root_field(obj, "root", "game")?;
                    let file_raw = obj.get("file").and_then(Value::as_str).unwrap_or("");
                    let rel = render_vars_strict(file_raw, ctx)?;
                    let rel_clean = validate_rel_path(&rel)?;
                    if rel_clean.as_os_str().is_empty() {
                        return Err(format!("Empty path in handler patches[{idx}]"));
                    }
                    let (target, seed_key) = if root_name == "game" {
                        ensure_no_symlink_components(game_write_root, &rel_clean)?;
                        if let Some(ref base_real) = base_real_opt {
                            ensure_no_symlink_components(base_real, &rel_clean)?;
                        }
                        let target = safe_join(game_write_root, &rel)?;
                        ensure_no_symlink_under(game_write_root, &target)?;
                        let base_src = safe_join(base_root, &rel)?;
                        let key = ("game".to_string(), rel_clean.clone());
                        // Re-seed from pristine game source once per launch/apply call so
                        // repeated runs (and resolution/layout changes) never double-patch.
                        if seeded_targets.insert(key.clone()) {
                            if fs::symlink_metadata(&base_src)
                                .is_ok_and(|m| m.file_type().is_file())
                            {
                                copy_regular_capped(&base_src, &target, MAX_COPY_BYTES)?;
                            } else if gen_dir_real.is_some()
                                && fs::symlink_metadata(&target)
                                    .is_ok_and(|m| m.file_type().is_file())
                            {
                                let _ = fs::remove_file(&target);
                            }
                        }
                        record_written_game(&rel_clean);
                        (target, key)
                    } else {
                        let root_dir = resolve_named_root(root_name, base_root, ctx)?;
                        ensure_no_symlink_components(&root_dir, &rel_clean)?;
                        let target = safe_join(&root_dir, &rel)?;
                        ensure_no_symlink_under(&root_dir, &target)?;
                        let key = (root_name.to_string(), rel_clean.clone());
                        (target, key)
                    };
                    let _ = seed_key;
                    let enc_hint = match obj.get("encoding").and_then(Value::as_str) {
                        Some(s) if !s.trim().is_empty() => Some(parse_text_encoding(s)?),
                        _ => None,
                    };
                    match patch_type {
                        "ini" => {
                            let sec = obj.get("section").and_then(Value::as_str).unwrap_or("");
                            let key = obj.get("key").and_then(Value::as_str).unwrap_or("");
                            let val_s = obj.get("value").map(val_as_str).unwrap_or_default();
                            apply_ini_patch_with_encoding(
                                &target,
                                sec,
                                key,
                                &render_vars_strict(&val_s, ctx)?,
                                enc_hint,
                            )?;
                        }
                        "text" => {
                            let find = obj.get("find").and_then(Value::as_str).unwrap_or("");
                            let repl = obj.get("replace").map(val_as_str).unwrap_or_default();
                            let use_rx = obj.get("regex").and_then(Value::as_bool).unwrap_or(false);
                            apply_text_replace_with_encoding(
                                &target,
                                find,
                                &render_vars_strict(&repl, ctx)?,
                                use_rx,
                                enc_hint,
                            )?;
                        }
                        "xml" => {
                            let xpath = obj.get("xpath").and_then(Value::as_str).unwrap_or("");
                            let val_s = obj.get("value").map(val_as_str).unwrap_or_default();
                            let attr = obj.get("attr").and_then(Value::as_str);
                            apply_xml_patch(
                                &target,
                                xpath,
                                &render_vars_strict(&val_s, ctx)?,
                                attr,
                            )?;
                        }
                        _ => unreachable!(),
                    }
                }
            }
            if let Some(hooks_v) = h.get("pre_hooks") {
                let hooks = hooks_v
                    .as_array()
                    .ok_or_else(|| "Field 'pre_hooks' must be an array".to_string())?;
                if !allow_hooks && !hooks.is_empty() {
                    eprintln!(
                        "[split-handler] WARN: Skipping {} pre_hook(s) in {} because allow_handler_hooks is disabled.",
                        hooks.len(),
                        handler_path.display()
                    );
                } else if allow_hooks {
                    for (idx, cmd_v) in hooks.iter().enumerate() {
                        let cmd_arr = cmd_v
                            .as_array()
                            .filter(|a| !a.is_empty())
                            .ok_or_else(|| {
                                format!("pre_hooks[{idx}] must be a non-empty array")
                            })?;
                        let mut rendered = Vec::with_capacity(cmd_arr.len());
                        for x in cmd_arr {
                            rendered.push(render_vars_strict(&val_as_str(x), ctx)?);
                        }
                        run_hook_command("pre_hook", &rendered, &script_roots)?;
                    }
                }
            }
        } else {
            if let Some(dels_v) = h.get("delete_on_close") {
                let dels = dels_v
                    .as_array()
                    .ok_or_else(|| "Field 'delete_on_close' must be an array".to_string())?;
                for (idx, rel_v) in dels.iter().enumerate() {
                    let (root_name, rel_raw) = match rel_v {
                        Value::String(s) => ("game", s.as_str()),
                        Value::Object(obj) => {
                            check_allowed_keys(
                                obj,
                                DELETE_ITEM_KEYS,
                                &format!("delete_on_close[{idx}]"),
                            )?;
                            let r = parse_root_field(obj, "root", "game")?;
                            let f = obj
                                .get("file")
                                .and_then(Value::as_str)
                                .ok_or_else(|| {
                                    format!("delete_on_close[{idx}] missing string 'file'")
                                })?;
                            (r, f)
                        }
                        _ => {
                            return Err(format!(
                                "delete_on_close[{idx}] must be a string or {{root, file}} object"
                            ));
                        }
                    };
                    let rel_r = render_vars_strict(rel_raw, ctx)?;
                    let rel_clean = validate_rel_path(&rel_r)?;
                    if rel_clean.as_os_str().is_empty() {
                        return Err(format!("Empty path in handler delete_on_close[{idx}]"));
                    }
                    let roots_to_clean: Vec<PathBuf> = if root_name == "game" {
                        let mut v = vec![upperdir_real.clone()];
                        if let Some(ref gd) = gen_dir_real
                            && gd != &upperdir_real
                        {
                            v.push(gd.clone());
                        }
                        v
                    } else {
                        vec![resolve_named_root(root_name, base_root, ctx)?]
                    };
                    for target_root in roots_to_clean {
                        if let Some(par_rel) = rel_clean.parent()
                            && !par_rel.as_os_str().is_empty()
                        {
                            ensure_no_symlink_components(&target_root, par_rel)?;
                        }
                        let tp = target_root.join(&rel_clean);
                        if !tp.starts_with(&target_root) || tp == target_root {
                            return Err(format!(
                                "Path escapes root '{root_name}': {rel_r:?}"
                            ));
                        }
                        if let Ok(meta) = fs::symlink_metadata(&tp) {
                            if meta.file_type().is_symlink() || meta.is_file() {
                                fs::remove_file(&tp).map_err(|e| e.to_string())?;
                            } else if meta.is_dir() {
                                fs::remove_dir_all(&tp).map_err(|e| e.to_string())?;
                            }
                        }
                    }
                }
            }
            if let Some(hooks_v) = h.get("post_hooks") {
                let hooks = hooks_v
                    .as_array()
                    .ok_or_else(|| "Field 'post_hooks' must be an array".to_string())?;
                if !allow_hooks && !hooks.is_empty() {
                    eprintln!(
                        "[split-handler] WARN: Skipping {} post_hook(s) in {} because allow_handler_hooks is disabled.",
                        hooks.len(),
                        handler_path.display()
                    );
                } else if allow_hooks {
                    for (idx, cmd_v) in hooks.iter().enumerate() {
                        let cmd_arr = cmd_v
                            .as_array()
                            .filter(|a| !a.is_empty())
                            .ok_or_else(|| {
                                format!("post_hooks[{idx}] must be a non-empty array")
                            })?;
                        let mut rendered = Vec::with_capacity(cmd_arr.len());
                        for x in cmd_arr {
                            rendered.push(render_vars_strict(&val_as_str(x), ctx)?);
                        }
                        run_hook_command("post_hook", &rendered, &script_roots)?;
                    }
                }
            }
        }
    }
    Ok(written_game_rels)
}

/// Runs one rendered hook argv fail-closed: absolute regular-file
/// executable only, no NUL bytes, no `--`-style long-flag injection in
/// rendered args, a scrubbed environment, and a 10 s timeout.
fn run_hook_command(kind: &str, rendered: &[String], script_roots: &[PathBuf]) -> Result<(), String> {
    let Some(exe) = rendered.first() else {
        return Err(format!("{kind} hook argv is empty"));
    };
    let exe_path = Path::new(exe);
    if !exe_path.is_absolute() || exe.contains('\0') {
        return Err(format!("{kind} executable must be an absolute path: {exe:?}"));
    }
    // Canonicalize first: on merged-usr systems /bin is a symlink to
    // usr/bin, so the spelled path itself is a symlink and O_NOFOLLOW
    // on it would fail with ELOOP. Check the canonical parent, then
    // verify the canonical final component on the opened fd.
    let exe_path = fs::canonicalize(exe_path)
        .map_err(|e| format!("{kind} executable canonicalize failed: {e}"))?;
    // Per-binary deny list: system dirs alone do not make interpreters /
    // shell wrappers safe default hook executables.
    let base = exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        base.as_str(),
        "sh" | "bash" | "dash" | "zsh" | "env" | "awk" | "xargs" | "find" | "perl" | "ruby"
    ) {
        return Err(format!("{kind} executable is a denied interpreter/shell: {exe:?}"));
    }
    // Python hooks are allowed only as a .py script file under a trusted
    // root (handler dir or game base root) — never inline (`-c`, `-m`,
    // stdin) or from arbitrary paths.
    if base.starts_with("python") {
        let script = rendered.get(1).filter(|s| s.to_ascii_lowercase().ends_with(".py"));
        let script_canon = script
            .and_then(|s| {
                let p = Path::new(s);
                if p.is_absolute() {
                    fs::canonicalize(p).ok()
                } else {
                    // Relative script paths resolve against the handler dir.
                    script_roots.first().and_then(|root| fs::canonicalize(root.join(p)).ok())
                }
            })
            .filter(|p| p.is_file() && script_roots.iter().any(|root| p.starts_with(root)));
        if script_canon.is_none() {
            return Err(format!(
                "{kind} python hook requires a .py script under handler/game root: {exe:?}"
            ));
        }
    }
    // Restrict executables to canonical system directories, verified on the
    // opened fd (O_NOFOLLOW + fstat) instead of a TOCTOU metadata check.
    let parent_ok = matches!(
        exe_path.parent(),
        Some(p) if p == Path::new("/usr/bin")
            || p == Path::new("/usr/local/bin")
            || p == Path::new("/bin")
            || p == Path::new("/sbin")
            || p == Path::new("/usr/sbin")
    );
    if !parent_ok {
        return Err(format!("{kind} executable must be in a system dir: {exe:?}"));
    }
    {
        use std::os::unix::fs::OpenOptionsExt;
        let f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK)
            .open(&exe_path)
            .map_err(|e| format!("{kind} executable open failed: {e}"))?;
        if !f.metadata().map(|m| m.is_file()).unwrap_or(false) {
            return Err(format!("{kind} executable is not a regular file: {exe:?}"));
        }
    }
    for arg in &rendered[1..] {
        if arg.contains('\0') || arg.starts_with('-') {
            return Err(format!("{kind} argument rejected (NUL/flag injection): {arg:?}"));
        }
    }
    let mut cmd = Command::new(exe_path);
    cmd.args(&rendered[1..])
        .env_clear()
        .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("TERM", "dumb")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd.spawn().map_err(|e| format!("{kind} {exe} failed: {e}"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                if !st.success() {
                    return Err(format!("{kind} {exe} exited with {st}"));
                }
                return Ok(());
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{kind} {exe} timed out after 10s"));
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => return Err(format!("{kind} {exe} wait failed: {e}")),
        }
    }
}

fn val_as_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Extracts a handler zip into a same-filesystem staging dir, then
/// atomically renames it onto the destination (preserving the old tree
/// in a backup until the rename succeeds).
fn import_zip_atomic(zip_path: &Path, dst: &Path) -> Result<(), String> {
    let parent = dst.parent().ok_or("handler destination has no parent")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix(".handler-stage-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    safe_extract_zip(zip_path, staging.path())?;
    let staging_path = staging.path().to_path_buf();
    let had_old = dst.exists();
    let backup = if had_old {
        let mut b = None;
        for n in 0..100 {
            let candidate = parent.join(format!(".handler-backup-{}-{n}", std::process::id()));
            if !candidate.exists() {
                b = Some(candidate);
                break;
            }
        }
        let b = b.ok_or("no free handler backup path")?;
        fs::rename(dst, &b).map_err(|e| e.to_string())?;
        Some(b)
    } else {
        None
    };
    if let Err(e) = fs::rename(&staging_path, dst) {
        if let Some(b) = &backup {
            let _ = fs::remove_dir_all(dst);
            let _ = fs::rename(b, dst);
        }
        return Err(e.to_string());
    }
    if let Some(b) = &backup {
        let _ = fs::remove_dir_all(b);
    }
    Ok(())
}

pub fn cli_main(args: &[String]) -> i32 {
    if let Some(code) = crate::handler_plan::cli_subcommand(args) {
        return code;
    }
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage:\n  split-handler plan <recipe.toml> [--players N] [--tile WxH] [--out plan.lock] [--state-dir DIR] [--root k=v] [--opt k=v] [--json]\n  split-handler diff <plan_a.lock> <plan_b.lock> [--json]\n  split-handler apply <plan.lock> [--state-dir DIR] [--recipe recipe.toml] [--root k=v] [--force] [--json]\n  split-handler rollback <slug|snapshot.tar.zst> [--state-dir DIR] [--root k=v] [--json]\n  split-handler migrate <input.json|dir> [--out <recipe.toml|dir>] [--force] [--json]\n  split-handler verify <recipe.toml> [--players N] [--game-dir DIR] [--snapshot snapshot.json] [--pids P1,P2] [--udp PORT,...] [--tcp PORT,...] [--peers N,...] [--confirm-lobby-join|--deny-lobby-join|--skip-lobby-join] [--opt-in-compat-report] [--compat-report PATH] [--out receipt.json] [--state-dir DIR] [--json]\n  split-handler <handler.json> <base_root> <ctx.json> <pre|post> [--allow-hooks] | --import-zip <archive.zip> <slug>"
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
        return match import_zip_atomic(Path::new(&args[1]), &dst) {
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

        let f3 = dir.path().join("ws_dtd.xml");
        fs::write(&f3, "<r><!  DOCTYPE foo><a/></r>").unwrap();
        assert!(apply_xml_patch(&f3, "a", "1", None).is_err());

        let f4 = dir.path().join("ws_ent.xml");
        fs::write(&f4, "<r><!\n\tENTITY x 'y'><a/></r>").unwrap();
        assert!(apply_xml_patch(&f4, "a", "1", None).is_err());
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

    #[test]
    fn ini_patch_preserves_utf16_le_bom_and_crlf() {
        let dir = tempfile::tempdir().expect("td");
        let fp = dir.path().join("hardware.ini");
        let orig = "[Video]\r\nWidth=800\r\nHeight=600\r\n";
        fs::write(&fp, encode_text(orig, TextEncoding::Utf16LeBom)).unwrap();

        apply_ini_patch(&fp, "Video", "Width", "960").expect("patch");
        let raw = fs::read(&fp).unwrap();
        assert!(raw.starts_with(&[0xFF, 0xFE]));
        let (decoded, enc) = decode_text_bytes(&raw, None).unwrap();
        assert_eq!(enc, TextEncoding::Utf16LeBom);
        assert!(decoded.contains("Width=960\r\n"));
        assert!(decoded.contains("Height=600\r\n"));
    }

    #[test]
    fn ini_patch_preserves_utf16_variants_and_utf8_bom() {
        let dir = tempfile::tempdir().expect("td");
        for enc in [
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16Le,
            TextEncoding::Utf16BeBom,
        ] {
            let fp = dir.path().join(format!("{enc:?}.ini"));
            let orig = "[Display]\nWidth=800\nHeight=600\n";
            fs::write(&fp, encode_text(orig, enc)).unwrap();

            apply_ini_patch(&fp, "Display", "Width", "1280").expect("patch");
            let raw = fs::read(&fp).unwrap();
            let (decoded, got_enc) = decode_text_bytes(&raw, None).unwrap();
            assert_eq!(got_enc, enc);
            assert!(decoded.contains("Width=1280"));
            assert!(decoded.contains("Height=600"));
        }
    }

    #[test]
    fn text_replace_and_handler_declarative_encoding() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("upper");
        fs::create_dir_all(&base_root).unwrap();
        fs::create_dir_all(&upper).unwrap();

        let txt_fp = base_root.join("cfg.txt");
        fs::write(&txt_fp, encode_text("RES=800x600\r\n", TextEncoding::Utf16LeBom)).unwrap();

        let hp = dir.path().join("h.json");
        fs::write(
            &hp,
            serde_json::json!({
                "patches": [
                    {"type": "ini", "file": "new_bo2.ini", "section": "Video", "key": "Width", "value": "{iw}", "encoding": "utf-16le-bom"},
                    {"type": "text", "file": "cfg.txt", "find": "RES=.*", "replace": "RES={iw}x600", "regex": true}
                ]
            })
            .to_string(),
        )
        .unwrap();

        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));
        ctx.insert("iw".into(), Value::Number(960.into()));
        apply_handler(&hp, &base_root, &ctx, "pre", false).expect("pre");

        let new_raw = fs::read(upper.join("new_bo2.ini")).unwrap();
        assert!(new_raw.starts_with(&[0xFF, 0xFE]));
        let (new_dec, new_enc) = decode_text_bytes(&new_raw, None).unwrap();
        assert_eq!(new_enc, TextEncoding::Utf16LeBom);
        assert!(new_dec.contains("Width=960"));

        let txt_raw = fs::read(upper.join("cfg.txt")).unwrap();
        let (txt_dec, txt_enc) = decode_text_bytes(&txt_raw, None).unwrap();
        assert_eq!(txt_enc, TextEncoding::Utf16LeBom);
        assert!(txt_dec.contains("RES=960x600"));
    }

    #[test]
    fn utf16_patch_rejects_odd_byte_length() {
        let dir = tempfile::tempdir().expect("td");
        let fp = dir.path().join("broken.ini");
        fs::write(&fp, [0xFF, 0xFE, b'a']).unwrap();
        assert!(apply_ini_patch(&fp, "S", "k", "v").is_err());
    }

    // --- P0-03 reproduction & regression tests (Section 2.1 findings #1..#8) ---

    #[test]
    fn p0_03_finding_1_generated_layer_separated_and_game_update_not_shadowed() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("gamesaves");
        let gen_dir = dir.path().join("gen");
        let state_file = dir.path().join("state/handler-demo-1.json");
        fs::create_dir_all(&base_root).unwrap();
        fs::create_dir_all(&upper).unwrap();
        fs::write(base_root.join("settings.ini"), "[Video]\nVersion=1\nWidth=1920\n").unwrap();

        let hp = dir.path().join("h.json");
        fs::write(
            &hp,
            serde_json::json!({
                "patches": [
                    {"type": "ini", "file": "settings.ini", "section": "Video", "key": "Width", "value": "{iw}"}
                ]
            })
            .to_string(),
        )
        .unwrap();

        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));
        ctx.insert("generated_dir".into(), Value::String(gen_dir.to_string_lossy().into_owned()));
        ctx.insert("iw".into(), Value::Number(960.into()));

        // Run 1: generated config goes to gen_dir, NOT gamesaves/upperdir.
        let written = apply_handler_layered(&[hp.as_path()], &base_root, &ctx, "pre", false)
            .expect("pre 1");
        assert!(!upper.join("settings.ini").exists(), "generated config must not pollute gamesaves");
        let g1 = fs::read_to_string(gen_dir.join("settings.ini")).unwrap();
        assert!(g1.contains("Version=1") && g1.contains("Width=960"), "got: {g1}");
        prune_stale_upper_copies(&upper, &gen_dir, &state_file, &written).expect("prune 1");

        // Simulate legacy stale copy left in upperdir matching prior generated output.
        fs::write(upper.join("settings.ini"), &g1).unwrap();

        // Game updates base_root to Version=2.
        fs::write(base_root.join("settings.ini"), "[Video]\nVersion=2\nWidth=1920\n").unwrap();
        let written2 = apply_handler_layered(&[hp.as_path()], &base_root, &ctx, "pre", false)
            .expect("pre 2");
        let removed = prune_stale_upper_copies(&upper, &gen_dir, &state_file, &written2)
            .expect("prune 2");
        assert_eq!(removed, vec![PathBuf::from("settings.ini")]);
        assert!(!upper.join("settings.ini").exists(), "unmodified stale copy must be pruned");
        let g2 = fs::read_to_string(gen_dir.join("settings.ini")).unwrap();
        assert!(g2.contains("Version=2") && g2.contains("Width=960"), "got: {g2}");

        // User-modified file in upperdir must NOT be deleted.
        fs::write(upper.join("settings.ini"), "[Video]\nVersion=2\nWidth=777\nUserFlag=1\n").unwrap();
        let removed3 = prune_stale_upper_copies(&upper, &gen_dir, &state_file, &written2)
            .expect("prune 3");
        assert!(removed3.is_empty());
        assert!(upper.join("settings.ini").exists());
    }

    #[test]
    fn p0_03_finding_2_apply_twice_rebuilds_from_pristine_source() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("upper");
        fs::create_dir_all(&base_root).unwrap();
        fs::create_dir_all(&upper).unwrap();
        fs::write(base_root.join("cfg.txt"), "WIDTH=1920\nPLAYERS=1\n").unwrap();

        let hp = dir.path().join("h.json");
        fs::write(
            &hp,
            serde_json::json!({
                "patches": [
                    {"type": "text", "file": "cfg.txt", "find": "1920", "replace": "{iw}"},
                    {"type": "text", "file": "cfg.txt", "find": "PLAYERS=1", "replace": "PLAYERS={players}"}
                ]
            })
            .to_string(),
        )
        .unwrap();

        // First launch: 2p, 960 wide.
        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));
        ctx.insert("iw".into(), Value::Number(960.into()));
        ctx.insert("players".into(), Value::Number(2.into()));
        apply_handler(&hp, &base_root, &ctx, "pre", false).expect("run 1");
        assert_eq!(fs::read_to_string(upper.join("cfg.txt")).unwrap(), "WIDTH=960\nPLAYERS=2\n");

        // Second launch with different layout/player count: 4p, 640 wide.
        ctx.insert("iw".into(), Value::Number(640.into()));
        ctx.insert("players".into(), Value::Number(4.into()));
        apply_handler(&hp, &base_root, &ctx, "pre", false).expect("run 2");
        assert_eq!(fs::read_to_string(upper.join("cfg.txt")).unwrap(), "WIDTH=640\nPLAYERS=4\n");
    }

    #[test]
    fn p0_03_finding_3_and_6_multi_root_and_players_var() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("upper");
        let windata = dir.path().join("windata");
        let home = dir.path().join("home");
        let prefix = dir.path().join("prefix");
        for d in [&base_root, &upper, &windata, &home, &prefix] {
            fs::create_dir_all(d).unwrap();
        }
        fs::create_dir_all(windata.join("AppData/Local/Game")).unwrap();
        fs::write(windata.join("AppData/Local/Game/video.ini"), "[Display]\nW=800\n").unwrap();
        fs::write(home.join("prefs.txt"), "SLOTS=1\n").unwrap();
        fs::write(prefix.join("user.reg"), "REG=old\n").unwrap();
        fs::write(base_root.join("note.txt"), "ok").unwrap();

        let hp = dir.path().join("h.json");
        fs::write(
            &hp,
            serde_json::json!({
                "patches": [
                    {"type": "ini", "root": "windata", "file": "AppData/Local/Game/video.ini", "section": "Display", "key": "W", "value": "{iw}"},
                    {"type": "text", "root": "home", "file": "prefs.txt", "find": "SLOTS=1", "replace": "SLOTS={players}"},
                    {"type": "text", "root": "prefix", "file": "user.reg", "find": "old", "replace": "{player}"}
                ]
            })
            .to_string(),
        )
        .unwrap();

        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));
        ctx.insert("windata".into(), Value::String(windata.to_string_lossy().into_owned()));
        ctx.insert("home".into(), Value::String(home.to_string_lossy().into_owned()));
        ctx.insert("prefix".into(), Value::String(prefix.to_string_lossy().into_owned()));
        ctx.insert("iw".into(), Value::Number(1280.into()));
        ctx.insert("players".into(), Value::Number(3.into()));
        ctx.insert("player".into(), Value::String("Player2".into()));

        apply_handler(&hp, &base_root, &ctx, "pre", false).expect("multi-root pre");
        assert!(fs::read_to_string(windata.join("AppData/Local/Game/video.ini")).unwrap().contains("W=1280"));
        assert_eq!(fs::read_to_string(home.join("prefs.txt")).unwrap(), "SLOTS=3\n");
        assert_eq!(fs::read_to_string(prefix.join("user.reg")).unwrap(), "REG=Player2\n");

        // Unknown root fails closed.
        let bad_hp = dir.path().join("bad_root.json");
        fs::write(
            &bad_hp,
            serde_json::json!({
                "patches": [{"type": "ini", "root": "windat", "file": "a.ini", "section": "S", "key": "k", "value": "v"}]
            })
            .to_string(),
        )
        .unwrap();
        let err = apply_handler(&bad_hp, &base_root, &ctx, "pre", false).unwrap_err();
        assert!(err.contains("Unknown root") && err.contains("windata"), "got: {err}");
    }

    #[test]
    fn p0_03_finding_4_no_overlay_blocks_silent_skip() {
        let hp = Path::new("/tmp/demo.json");
        assert!(check_no_overlay_handler_conflict("demo", &[], true, false).unwrap().is_none());
        assert!(check_no_overlay_handler_conflict("demo", &[hp], false, false).unwrap().is_none());
        let err = check_no_overlay_handler_conflict("demo", &[hp], true, false).unwrap_err();
        assert!(err.contains("no_overlay") && err.contains("ignore-handler"), "got: {err}");
        let warn = check_no_overlay_handler_conflict("demo", &[hp], true, true)
            .unwrap()
            .expect("should return warning");
        assert!(warn.contains("Skipping handler"));
    }

    #[test]
    fn p0_03_finding_5_rejects_unknown_field_patch_type_missing_copy_and_placeholder() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("upper");
        fs::create_dir_all(&base_root).unwrap();
        fs::create_dir_all(&upper).unwrap();
        fs::write(base_root.join("cfg.ini"), "[S]\nk=1\n").unwrap();

        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));
        ctx.insert("players".into(), Value::Number(2.into()));

        // Unknown top-level field
        let hp = dir.path().join("h.json");
        fs::write(&hp, r#"{"patche": []}"#).unwrap();
        let e = apply_handler(&hp, &base_root, &ctx, "pre", false).unwrap_err();
        assert!(e.contains("Unknown field") && e.contains("patches"), "got: {e}");

        // Unknown patch field
        fs::write(&hp, r#"{"patches": [{"type": "ini", "file": "cfg.ini", "seciton": "S", "key": "k", "value": "1"}]}"#).unwrap();
        let e = apply_handler(&hp, &base_root, &ctx, "pre", false).unwrap_err();
        assert!(e.contains("Unknown field") && e.contains("section"), "got: {e}");

        // Unknown patch type
        fs::write(&hp, r#"{"patches": [{"type": "toml_magic", "file": "cfg.ini"}]}"#).unwrap();
        let e = apply_handler(&hp, &base_root, &ctx, "pre", false).unwrap_err();
        assert!(e.contains("Unknown patch type"), "got: {e}");

        // Missing copy source (non-optional)
        fs::write(&hp, r#"{"copy_files": [{"src": "missing.bin", "dst": "out.bin"}]}"#).unwrap();
        let e = apply_handler(&hp, &base_root, &ctx, "pre", false).unwrap_err();
        assert!(e.contains("Missing copy source"), "got: {e}");

        // Missing copy source with optional=true is allowed
        fs::write(&hp, r#"{"copy_files": [{"src": "missing.bin", "dst": "out.bin", "optional": true}]}"#).unwrap();
        apply_handler(&hp, &base_root, &ctx, "pre", false).expect("optional copy ok");

        // Unknown {placeholder} with Levenshtein suggestion
        fs::write(&hp, r#"{"patches": [{"type": "ini", "file": "cfg.ini", "section": "S", "key": "k", "value": "{playrs}"}]}"#).unwrap();
        let e = apply_handler(&hp, &base_root, &ctx, "pre", false).unwrap_err();
        assert!(e.contains("E_TEMPLATE_INVALID") && e.contains("players"), "got: {e}");
    }

    #[test]
    fn hook_command_rejects_relative_exe_and_long_flags() {
        assert!(run_hook_command("pre_hook", &["sh".into(), "-c".into(), "true".into()], &[]).is_err());
        assert!(run_hook_command("pre_hook", &["/bin/echo".into(), "--evil".into()], &[]).is_err());
        assert!(run_hook_command("pre_hook", &["/bin/echo".into(), "-x".into()], &[]).is_err());
        assert!(run_hook_command("pre_hook", &["/tmp/true".into()], &[]).is_err());
        assert!(run_hook_command("pre_hook", &["/bin/true".into()], &[]).is_ok());
    }

    #[test]
    fn hook_command_python_script_only_under_trusted_root() {
        if !Path::new("/usr/bin/python3").is_file() {
            return;
        }
        let dir = tempfile::tempdir().expect("td");
        let script = dir.path().join("hook.py");
        fs::write(&script, "pass\n").unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        assert!(
            run_hook_command(
                "pre_hook",
                &["/usr/bin/python3".into(), script.to_string_lossy().into_owned()],
                std::slice::from_ref(&root),
            )
            .is_ok(),
            "python .py script under trusted root must run"
        );
        // Inline code, non-.py, and outside-root scripts are denied.
        assert!(run_hook_command("pre_hook", &["/usr/bin/python3".into(), "-c".into(), "pass".into()], &[]).is_err());
        assert!(run_hook_command("pre_hook", &["/usr/bin/python3".into(), "/tmp/hook.txt".into()], std::slice::from_ref(&root)).is_err());
        let outside = tempfile::tempdir().expect("td2");
        let outside_script = outside.path().join("hook.py");
        fs::write(&outside_script, "pass\n").unwrap();
        assert!(run_hook_command(
            "pre_hook",
            &["/usr/bin/python3".into(), outside_script.to_string_lossy().into_owned()],
            &[root],
        ).is_err());
    }

    #[test]
    fn hook_command_canonicalizes_symlink_to_system_binary() {
        // Merged-usr systems spell /bin/true as a symlink to /usr/bin/true.
        // Canonicalize must resolve it before the O_NOFOLLOW open.
        let target = Path::new("/usr/bin/true");
        if !target.is_file() {
            return;
        }
        let dir = tempfile::tempdir().expect("td");
        let link = dir.path().join("true-link");
        std::os::unix::fs::symlink(target, &link).expect("symlink");
        assert!(
            run_hook_command("pre_hook", &[link.to_string_lossy().into_owned()], &[]).is_ok(),
            "symlink to a system binary must canonicalize and run"
        );
        // A symlink whose canonical target is outside system dirs must fail.
        let bad = dir.path().join("bad-link");
        let bad_target = dir.path().join("bad-target");
        fs::write(&bad_target, "").expect("write bad target");
        std::os::unix::fs::symlink(&bad_target, &bad).expect("symlink bad");
        assert!(run_hook_command("pre_hook", &[bad.to_string_lossy().into_owned()], &[]).is_err());
    }

    #[test]
    fn p0_03_finding_8_post_hook_failure_is_not_silently_ignored() {
        let dir = tempfile::tempdir().expect("td");
        let base_root = dir.path().join("game");
        let upper = dir.path().join("upper");
        fs::create_dir_all(&base_root).unwrap();
        fs::create_dir_all(&upper).unwrap();

        let hp = dir.path().join("h.json");
        fs::write(&hp, r#"{"post_hooks": [["/bin/sh", "-c", "exit 7"]]}"#).unwrap();
        let mut ctx = serde_json::Map::new();
        ctx.insert("upperdir".into(), Value::String(upper.to_string_lossy().into_owned()));

        let err = apply_handler(&hp, &base_root, &ctx, "post", true).unwrap_err();
        assert!(err.contains("post_hook"), "got: {err}");
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn text_encoding_round_trips_arbitrary_unicode(text in "\\PC{0,120}") {
            for enc in [
                TextEncoding::Utf8,
                TextEncoding::Utf8Bom,
                TextEncoding::Utf16LeBom,
                TextEncoding::Utf16BeBom,
                TextEncoding::Utf16Le,
                TextEncoding::Utf16Be,
            ] {
                let encoded = encode_text(&text, enc);
                let hint = match enc {
                    TextEncoding::Utf16Le | TextEncoding::Utf16Be => Some(enc),
                    _ => None,
                };
                let (decoded, got_enc) = decode_text_bytes(&encoded, hint).expect("decode");
                prop_assert_eq!(decoded, text.as_str());
                if !text.is_empty() || matches!(enc, TextEncoding::Utf8 | TextEncoding::Utf8Bom | TextEncoding::Utf16LeBom | TextEncoding::Utf16BeBom) {
                    prop_assert_eq!(got_enc, enc);
                }
            }
        }

        #[test]
        fn decode_xml_bytes_never_panics(raw in prop::collection::vec(any::<u8>(), 0..256)) {
            let _ = decode_xml_bytes(&raw);
        }

        #[test]
        fn xml_patch_always_rejects_doctype_and_entity(
            name in "[a-zA-Z]{1,8}",
            body in "[a-zA-Z0-9 ]{0,16}",
        ) {
            let td = tempfile::tempdir().unwrap();
            let f_dt = td.path().join("dt.xml");
            std::fs::write(&f_dt, format!("<!DOCTYPE {name} [<!ENTITY x \"1\">]><r>{body}</r>")).unwrap();
            prop_assert!(apply_xml_patch(&f_dt, "r", "v", None).is_err());

            let f_en = td.path().join("en.xml");
            std::fs::write(&f_en, format!("<r><!ENTITY {name} \"{body}\"></r>")).unwrap();
            prop_assert!(apply_xml_patch(&f_en, "r", "v", None).is_err());
        }
    }

    #[test]
    fn xml_patch_rejects_invalid_attr_deep_nesting_xpath_and_symlink() {
        let td = tempfile::tempdir().unwrap();
        let fp = td.path().join("cfg.xml");
        std::fs::write(&fp, r#"<r><a k="1"/></r>"#).unwrap();
        for bad_attr in ["", "1abc", "x=\"1\" evil", "a b"] {
            assert!(apply_xml_patch(&fp, "r/a", "v", Some(bad_attr)).is_err(), "{bad_attr:?}");
        }
        let long_xp = vec!["a"; MAX_XPATH_STEPS + 2].join("/");
        assert!(apply_xml_patch(&fp, &long_xp, "v", None).is_err());
        assert!(apply_xml_patch(&fp, "//a//a//a//a//a//a//a", "v", None).is_err());

        let deep_fp = td.path().join("deep.xml");
        let deep = format!(
            "{}x{}",
            "<a>".repeat(MAX_XML_DEPTH + 4),
            "</a>".repeat(MAX_XML_DEPTH + 4)
        );
        std::fs::write(&deep_fp, deep).unwrap();
        assert!(apply_xml_patch(&deep_fp, "a", "v", None).is_err());

        let sym = td.path().join("sym.xml");
        std::os::unix::fs::symlink(&fp, &sym).unwrap();
        assert!(apply_xml_patch(&sym, "r/a", "v", Some("k")).is_err());
    }

    #[test]
    fn text_and_ini_patch_reject_symlink_and_oversized_regex() {
        let td = tempfile::tempdir().unwrap();
        let real = td.path().join("cfg.ini");
        std::fs::write(&real, "[S]
k=1
").unwrap();
        let sym = td.path().join("sym.ini");
        std::os::unix::fs::symlink(&real, &sym).unwrap();

        assert!(apply_ini_patch_with_encoding(&sym, "S", "k", "2", None).is_err());
        assert!(apply_text_replace_with_encoding(&sym, "1", "2", false, None).is_err());

        let huge_pat = "a".repeat(MAX_REGEX_PATTERN_LEN + 1);
        assert!(apply_text_replace_with_encoding(&real, &huge_pat, "2", true, None).is_err());
        let huge_repl = "x".repeat(MAX_TEXT_BYTES as usize + 1024 * 1024 + 1);
        assert!(apply_text_replace_with_encoding(&real, "1", &huge_repl, false, None).is_err());
    }

    #[test]
    fn copy_regular_capped_refuses_symlinks_and_oversized_src() {
        let td = tempfile::tempdir().unwrap();
        let src = td.path().join("src.bin");
        let dst = td.path().join("dst.bin");
        std::fs::write(&src, b"0123456789").unwrap();
        let sym = td.path().join("sym.bin");
        std::os::unix::fs::symlink(&src, &sym).unwrap();

        assert!(copy_regular_capped(&sym, &dst, 64).is_err());
        assert!(copy_regular_capped(&src, &sym, 64).is_err());
        assert!(copy_regular_capped(&src, &dst, 4).is_err());
        copy_regular_capped(&src, &dst, 64).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"0123456789");
    }

    #[test]
    fn regex_capture_groups_and_xpath_root_descendant_work() {
        let td = tempfile::tempdir().unwrap();
        let tf = td.path().join("cap.txt");
        std::fs::write(&tf, "Width=800\nHeight=600\n").unwrap();
        apply_text_replace(&tf, r"(Width)=([0-9]+)", "$1=1280 (was $2)", true).unwrap();
        let txt = std::fs::read_to_string(&tf).unwrap();
        assert!(txt.contains("Width=1280 (was 800)"), "got: {txt}");

        let xf = td.path().join("root.xml");
        std::fs::write(&xf, "<root><a><deep>old</deep></a></root>").unwrap();
        apply_xml_patch(&xf, "//deep", "new", None).unwrap();
        assert!(std::fs::read_to_string(&xf).unwrap().contains("<deep>new</deep>"));

        let xf2 = td.path().join("single.xml");
        std::fs::write(&xf2, "<root>old</root>").unwrap();
        apply_xml_patch(&xf2, "/root", "new", None).unwrap();
        assert!(std::fs::read_to_string(&xf2).unwrap().contains("<root>new</root>"));
    }
}
