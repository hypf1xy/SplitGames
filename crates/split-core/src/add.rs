//! `split-add` implementation: Lutris DB/YAML, Steam ACF, PE/ELF detection (goblin 0.10),
//! Goldberg/EOS/GOG Galaxy overlay generation, proxy dlllist detection, steam_interfaces extraction.

use crate::config::{safe_f64, safe_i64};
use crate::emu_cfg::walk_find_ci;
use crate::register::register_game;
use crate::sha256::sha256_hex;
use crate::sysutil::{
    base_dir, home_dir, normalize_lexical, posix_shlex_split, resolve_goldberg_root, valid_slug,
    write_atomic,
};
use goblin::elf::Elf;
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

const BAD_SEGS: &[&str] = &[
    "server",
    "redist",
    "tools",
    "sdk",
    "_commonredist",
    "__installer",
];

fn load_global_defaults(home: &Path) -> Map<String, Value> {
    let cfg_p = home.join(".config/split-gui/ui.json");
    if !cfg_p.is_file() {
        return Map::new();
    }
    match fs::read(&cfg_p) {
        Ok(raw) => match serde_json::from_slice::<Value>(&raw) {
            Ok(Value::Object(map)) => map,
            Ok(_) => {
                eprintln!(
                    "[split-add] WARN: {} root is not a JSON object; ignoring defaults.",
                    cfg_p.display()
                );
                Map::new()
            }
            Err(exc) => {
                eprintln!(
                    "[split-add] WARN: Failed to parse {}: {exc}; ignoring defaults.",
                    cfg_p.display()
                );
                Map::new()
            }
        },
        Err(exc) => {
            eprintln!(
                "[split-add] WARN: Failed to parse {}: {exc}; ignoring defaults.",
                cfg_p.display()
            );
            Map::new()
        }
    }
}

fn g_int(d: &Map<String, Value>, key: &str, fallback: i64, lo: i64, hi: i64) -> i64 {
    let v = d.get(key).map_or(fallback, |val| safe_i64(val, fallback));
    v.clamp(lo, hi)
}

fn g_float(d: &Map<String, Value>, key: &str, fallback: f64, lo: f64, hi: f64) -> f64 {
    let v = d.get(key).map_or(fallback, |val| safe_f64(val, fallback));
    v.clamp(lo, hi)
}

fn g_str(d: &Map<String, Value>, key: &str, fallback: &str) -> String {
    match d.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => String::new(),
        Some(other) => other.to_string(),
        None => fallback.to_string(),
    }
}

fn is_single_path_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains('/')
        && !s.contains('\\')
        && !s.contains('\0')
}

fn g_bool(d: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    match d.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" | "" => false,
            _ => fallback,
        },
        Some(Value::Null) => false,
        Some(_) => fallback,
        None => fallback,
    }
}

fn valid_profiles_opt(val: Option<&Value>) -> Option<Vec<String>> {
    let arr = val?.as_array()?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for x in arr {
        let s = match x {
            Value::String(st) => st.trim().to_string(),
            other => other.to_string().trim().to_string(),
        };
        if s.is_empty() {
            continue;
        }
        if s == "." || s == ".." || s.contains(['/', '\\']) || !seen.insert(s.clone()) {
            return None;
        }
        out.push(s);
    }
    if out.is_empty() { None } else { Some(out) }
}

fn parse_yml_tree(path: &Path) -> Map<String, Value> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    const MAX_YAML_BYTES: u64 = 4 * 1024 * 1024;
    let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
    else {
        return Map::new();
    };
    let Ok(meta) = file.metadata() else {
        return Map::new();
    };
    if !meta.file_type().is_file() || meta.len() > MAX_YAML_BYTES {
        return Map::new();
    }
    let mut bytes = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    if file.take(MAX_YAML_BYTES + 1).read_to_end(&mut bytes).is_err()
        || bytes.len() as u64 > MAX_YAML_BYTES
    {
        return Map::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let opts = serde_saphyr::options! {
        strict_booleans: true,
        leading_zero_numbers_as_strings: true,
        allow_numeric_underscores: false,
        lowercase_radix_prefixes_only: true,
        reject_unsupported_tags: true,
        emit_comments: false,
        merge_keys: serde_saphyr::MergeKeyPolicy::Error,
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        budget: serde_saphyr::budget! {
            max_documents: 1,
            max_depth: 32,
            max_events: 100_000,
            max_merge_keys: 0,
        },
    };
    match serde_saphyr::from_str_with_options::<Value>(&text, opts) {
        Ok(Value::Object(map)) => map,
        Ok(_) => Map::new(),
        Err(err)
            if err.budget_breach().is_some()
                || matches!(err, serde_saphyr::Error::DuplicateMappingKey { .. }) =>
        {
            Map::new()
        }
        Err(_) => parse_yml_fallback(&text),
    }
}

fn parse_yml_fallback(text: &str) -> Map<String, Value> {
    let mut stack: Vec<(i32, String)> = vec![(-1, String::new())];
    let mut root = Map::new();

    for raw in text.lines() {
        let st = raw.trim();
        if st.is_empty() || st.starts_with('#') || st.starts_with('-') {
            continue;
        }
        let Some((k, v_raw)) = st.split_once(':') else {
            continue;
        };
        let ind = (raw.len() - raw.trim_start_matches(' ').len()) as i32;
        while stack.len() > 1 && stack.last().is_some_and(|top| ind <= top.0) {
            stack.pop();
        }
        let key = k.trim().to_string();
        let mut val = v_raw.trim().to_string();
        let path_keys: Vec<String> = stack[1..].iter().map(|(_, p)| p.clone()).collect();
        let mut target = &mut root;
        for pk in &path_keys {
            target = ensure_obj(target, pk);
        }
        if val.is_empty() {
            target.insert(key.clone(), Value::Object(Map::new()));
            stack.push((ind, key));
        } else {
            if val.len() >= 2
                && ((val.starts_with('\'') && val.ends_with('\''))
                    || (val.starts_with('"') && val.ends_with('"')))
            {
                val = val[1..val.len() - 1].to_string();
            }
            target.insert(key, Value::String(val));
        }
    }
    root
}

/// Detects `(is_native_linux, arch)` using `goblin 0.10` for ELF and bounded PE COFF header reads.
pub fn detect_binary(exe_path: &Path) -> (bool, &'static str) {
    let Ok(mut f) = File::open(exe_path) else {
        return (false, "x64");
    };
    let mut hdr = [0u8; 64];
    let n = f.read(&mut hdr).unwrap_or(0);
    if n >= 20
        && &hdr[..4] == b"\x7fELF"
        && let Ok(eh) = Elf::parse_header(&hdr[..n])
    {
        if eh.e_machine == 0xB7 {
            return (true, "ARM64");
        }
        if eh.e_machine == 0x03 || hdr[4] == 1 {
            return (true, "x86");
        }
        return (true, "x64");
    }
    if n >= 64 && &hdr[..2] == b"MZ" {
        let pe_off = u32::from_le_bytes([hdr[0x3C], hdr[0x3D], hdr[0x3E], hdr[0x3F]]) as u64;
        if pe_off <= 64 * 1024 * 1024 && f.seek(SeekFrom::Start(pe_off)).is_ok() {
            let mut pe_buf = [0u8; 512];
            let pn = f.read(&mut pe_buf).unwrap_or(0);
            if pn >= 6 && &pe_buf[..4] == b"PE\0\0" {
                let mut combined = Vec::with_capacity(pe_off as usize + pn);
                let _ = f.seek(SeekFrom::Start(0));
                if pe_off <= 65_536 {
                    combined.resize(pe_off as usize + pn, 0);
                    let _ = f.read_exact(&mut combined);
                    if let Ok(pe_hdr) = goblin::pe::header::Header::parse(&combined) {
                        return match pe_hdr.coff_header.machine {
                            0x8664 => (false, "x64"),
                            0xAA64 => (false, "ARM64"),
                            _ => (false, "x86"),
                        };
                    }
                }
                let mach = u16::from_le_bytes([pe_buf[4], pe_buf[5]]);
                return match mach {
                    0x8664 => (false, "x64"),
                    0xAA64 => (false, "ARM64"),
                    _ => (false, "x86"),
                };
            }
        }
        return (false, "x64");
    }
    let low = exe_path.to_string_lossy().to_lowercase();
    if (n >= 2 && &hdr[..2] == b"#!") || low.ends_with(".sh") {
        let mach = std::env::consts::ARCH;
        return (true, if mach == "aarch64" { "ARM64" } else { "x64" });
    }
    (false, "x64")
}

pub(crate) fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

/// Her iki dosya da okunabilip eslesirse true; okuma hatasinda false (overlay DLL silinmez).
pub(crate) fn files_match_sha256(a: &Path, b: &Path) -> bool {
    matches!(
        (file_sha256(a), file_sha256(b)),
        (Ok(ref ha), Ok(ref hb)) if ha == hb
    )
}

/// Kaynak okunamiyorsa kopyalamayi iptal eder; hedef okunamiyorsa uyarip yeniler.
pub(crate) fn should_copy_sha256(src: &Path, dst: &Path) -> bool {
    let hs = match file_sha256(src) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[sha256] WARN: {e}; skipping copy");
            return false;
        }
    };
    match file_sha256(dst) {
        Ok(hd) => hs != hd,
        Err(e) => {
            eprintln!("[sha256] WARN: {e}; refreshing from source");
            true
        }
    }
}

fn is_ue_root(d: &Path) -> bool {
    d.join("Engine/Binaries").is_dir() || d.join("Engine/Content").is_dir()
}

fn resolve_gameroot(gameroot: &Path, exe_abs: &Path) -> PathBuf {
    let cur = normalize_lexical(gameroot);
    if is_ue_root(&cur) {
        return gameroot.to_path_buf();
    }
    let exedir = exe_abs
        .parent()
        .map(normalize_lexical)
        .unwrap_or_else(|| cur.clone());
    let parts: Vec<String> = exedir
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    if parts.len() >= 2
        && matches!(parts[parts.len() - 1].as_str(), "win64" | "win32")
        && parts[parts.len() - 2] == "binaries"
    {
        let c1 = exedir.parent().and_then(Path::parent);
        let c2 = c1.and_then(Path::parent);
        for cand in [c1, c2].into_iter().flatten() {
            if is_ue_root(cand) && cur.starts_with(cand) {
                return cand.to_path_buf();
            }
        }
    }
    gameroot.to_path_buf()
}

fn rel_depth(root: &Path, dir: &Path) -> usize {
    dir.strip_prefix(root)
        .map(|p| p.components().count())
        .unwrap_or(0)
}

fn is_bad_rel(root: &Path, dir: &Path) -> bool {
    dir.strip_prefix(root)
        .map(|p| {
            p.components().any(|c| {
                let s = c.as_os_str().to_string_lossy().to_lowercase();
                BAD_SEGS.contains(&s.as_str())
            })
        })
        .unwrap_or(false)
}

fn find_all_dlls(
    root: &Path,
    exe_abs: &Path,
    want_name: &str,
    other_name: &str,
) -> Vec<(PathBuf, String)> {
    let exe_dir = exe_abs
        .parent()
        .map(normalize_lexical)
        .unwrap_or_else(|| normalize_lexical(root));
    let mut hits_want = Vec::new();
    let mut hits_other = Vec::new();

    fn walk(
        root: &Path,
        cur: &Path,
        want: &str,
        other: &str,
        hw: &mut Vec<(PathBuf, String)>,
        ho: &mut Vec<(PathBuf, String)>,
    ) {
        if rel_depth(root, cur) >= 9 {
            return;
        }
        let Ok(rd) = fs::read_dir(cur) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::metadata(&p) else { continue };
            if meta.is_dir() {
                walk(root, &p, want, other, hw, ho);
            } else if let Some(nm) = p.file_name().and_then(|n| n.to_str()) {
                let low = nm.to_lowercase();
                if low == want {
                    hw.push((cur.to_path_buf(), nm.to_string()));
                } else if low == other {
                    ho.push((cur.to_path_buf(), nm.to_string()));
                }
            }
        }
    }

    walk(root, root, want_name, other_name, &mut hits_want, &mut hits_other);
    let mut hits = if !hits_want.is_empty() {
        hits_want
    } else {
        hits_other
    };
    if hits.is_empty() {
        return Vec::new();
    }

    hits.sort_by_key(|(r, _)| {
        let same = usize::from(normalize_lexical(r) != exe_dir);
        let bad = usize::from(is_bad_rel(root, r));
        let dist = rel_depth(&exe_dir, r)
            .max(rel_depth(root, r).saturating_add(rel_depth(root, &exe_dir)));
        let rlen = r
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().len())
            .unwrap_or(0);
        (same, bad, dist, rlen)
    });

    let good: Vec<_> = hits
        .iter()
        .filter(|(r, _)| !is_bad_rel(root, r))
        .cloned()
        .collect();
    if good.is_empty() {
        vec![hits[0].clone()]
    } else {
        good
    }
}

pub(crate) fn is_valid_eos_bin(path: &Path, is_linux: bool) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut hdr = [0u8; 4];
    let n = f.read(&mut hdr).unwrap_or(0);
    if is_linux {
        n == 4 && &hdr == b"\x7fELF"
    } else {
        n >= 2 && &hdr[..2] == b"MZ"
    }
}

pub(crate) fn find_nucleus_eos_dll(
    gb_root: &Path,
    dll_name: &str,
    arch: &str,
    tag: &str,
) -> Option<PathBuf> {
    let nuc = gb_root.join("nucleus");
    let roots: Vec<PathBuf> = if nuc.is_dir() {
        vec![nuc, gb_root.to_path_buf()]
    } else {
        vec![gb_root.to_path_buf()]
    };
    let target = dll_name.to_lowercase();
    let is_linux = target.ends_with(".so");
    let is64 = target.contains("win64") || (target.contains("linux") && arch == "x64");
    let is_arm = target.contains("arm64") || arch == "ARM64";
    let mut cands = Vec::new();
    let mut skipped = Vec::new();

    fn walk(
        sr: &Path,
        is_gb_root: bool,
        cur: &Path,
        target: &str,
        is_linux: bool,
        cands: &mut Vec<PathBuf>,
        skipped: &mut Vec<PathBuf>,
    ) {
        let depth = cur.strip_prefix(sr).map(|p| p.components().count()).unwrap_or(0);
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let Ok(rd) = fs::read_dir(cur) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            let ft = meta.file_type();
            if ft.is_symlink() {
                continue;
            }
            let nm = entry.file_name().to_string_lossy().into_owned();
            if ft.is_dir() {
                if is_gb_root && cur == sr && (nm == "nucleus" || nm.contains(".bak.")) {
                    continue;
                }
                walk(sr, is_gb_root, &p, target, is_linux, cands, skipped);
            } else if ft.is_file() && nm.eq_ignore_ascii_case(target) {
                if is_valid_eos_bin(&p, is_linux) {
                    cands.push(p);
                } else {
                    skipped.push(p);
                }
            }
        }
    }

    for sr in &roots {
        if !is_real_dir(sr) {
            continue;
        }
        walk(
            sr,
            sr == gb_root,
            sr,
            &target,
            is_linux,
            &mut cands,
            &mut skipped,
        );
        if !cands.is_empty() {
            break;
        }
    }
    if cands.is_empty() {
        for sp in skipped {
            println!("[{tag}] WARN: Skipped invalid/encrypted EOS file: {}", sp.display());
        }
        return None;
    }

    cands.into_iter().min_by_key(|p| {
        let low = p.to_string_lossy().to_lowercase();
        let dlow = p
            .parent()
            .map(|d| d.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_dbg = usize::from(low.contains("debug"));
        let is_rel = usize::from(!low.contains("release"));
        let arch_ok = if is_arm {
            usize::from(!(dlow.contains("arm64") || dlow.contains("aarch64")))
        } else {
            usize::from(!((is64 && dlow.contains("64")) || (!is64 && (dlow.contains("32") || dlow.contains("86")))))
        };
        (is_dbg, is_rel, arch_ok, low.len())
    })
}

fn find_existing_eos_cfg(
    root: &Path,
    exe_abs: &Path,
    eos_dir: Option<&Path>,
) -> (Option<Map<String, Value>>, Vec<String>) {
    let abs_root = normalize_lexical(root);
    let mut pref = vec![
        normalize_lexical(exe_abs.parent().unwrap_or(&abs_root))
            .join("nepice_settings/NemirtingasEpicEmu.json"),
    ];
    if let Some(ed) = eos_dir {
        pref.push(normalize_lexical(ed).join("nepice_settings/NemirtingasEpicEmu.json"));
    }
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for p in pref {
        if p.is_file() && seen.insert(p.clone()) {
            found.push(p);
        }
    }
    fn walk(root: &Path, cur: &Path, seen: &mut BTreeSet<PathBuf>, found: &mut Vec<PathBuf>) {
        if rel_depth(root, cur) >= 9 {
            return;
        }
        let Ok(rd) = fs::read_dir(cur) else { return };
        let is_nep = cur
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("nepice_settings"));
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(root, &p, seen, found);
            } else if is_nep
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("nemirtingasepicemu.json"))
            {
                let ap = normalize_lexical(&p);
                if seen.insert(ap.clone()) {
                    found.push(ap);
                }
            }
        }
    }
    walk(&abs_root, &abs_root, &mut seen, &mut found);

    let mut cfg_data = None;
    let mut rel_dirs = Vec::new();
    for p in found {
        if let Some(pdir) = p.parent().and_then(Path::parent)
            && let Ok(rel) = pdir.strip_prefix(&abs_root)
        {
            let rs = if rel.as_os_str().is_empty() {
                ".".to_string()
            } else {
                rel.to_string_lossy().into_owned()
            };
            if !rel_dirs.contains(&rs) {
                rel_dirs.push(rs);
            }
        }
        if cfg_data.is_none()
            && let Ok(raw) = fs::read(&p)
            && let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&raw)
        {
            cfg_data = Some(m);
        }
    }
    (cfg_data, rel_dirs)
}

fn resolve_eos_appid(
    eos_appid_opt: Option<&str>,
    cfg_data: Option<&Map<String, Value>>,
    extra_args: &str,
    gname: &str,
    slug: &str,
) -> String {
    if let Some(ea) = eos_appid_opt.filter(|s| !s.is_empty()) {
        return ea.to_string();
    }
    if let Some(cd) = cfg_data {
        let cand = cd
            .get("EOSEmu")
            .and_then(Value::as_object)
            .and_then(|e| e.get("Application"))
            .and_then(Value::as_object)
            .and_then(|a| a.get("AppId"))
            .and_then(Value::as_str)
            .or_else(|| cd.get("appid").and_then(Value::as_str))
            .unwrap_or("")
            .trim();
        let low = cand.to_lowercase();
        if !cand.is_empty()
            && !matches!(
                low.as_str(),
                "invalidappid" | "defaultappid" | "00000000000000000000000000000000"
            )
        {
            return cand.to_string();
        }
    }
    for tok in posix_shlex_split(extra_args) {
        if tok.to_lowercase().starts_with("-epicapp=") && tok.len() > 9
            && let Some((_, val)) = tok.split_once('=')
            && !val.trim().is_empty()
        {
            return val.trim().to_string();
        }
    }
    let clean = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect()
    };
    let g = clean(gname);
    if !g.is_empty() {
        return g;
    }
    let sg = clean(slug);
    if !sg.is_empty() {
        sg
    } else {
        "InvalidAppid".to_string()
    }
}

fn ensure_obj<'a>(m: &'a mut Map<String, Value>, k: &str) -> &'a mut Map<String, Value> {
    if !m.get(k).is_some_and(Value::is_object) {
        m.insert(k.to_string(), Value::Object(Map::new()));
    }
    match m.get_mut(k) {
        Some(Value::Object(obj)) => obj,
        _ => unreachable!("inserted Value::Object above"),
    }
}

fn make_eos_cfg(
    base_cfg: Option<&Map<String, Value>>,
    appid: &str,
    pname: &str,
    epic_id: &str,
    puid: &str,
) -> Value {
    let is_new = base_cfg.is_some_and(|b| b.contains_key("EOSEmu"));
    let mut cfg_e = if is_new {
        base_cfg.cloned().unwrap_or_default()
    } else {
        Map::new()
    };
    let emu = ensure_obj(&mut cfg_e, "EOSEmu");
    ensure_obj(emu, "Achievements")
        .entry("OnlineDatabase".to_string())
        .or_insert_with(|| Value::String(String::new()));
    let app = ensure_obj(emu, "Application");
    app.insert("AppId".into(), Value::String(appid.to_string()));
    app.entry("DisableCrashDump")
        .or_insert(Value::Bool(false));
    app.insert("DisableOnlineNetworking".into(), Value::Bool(false));
    app.insert("LogLevel".into(), Value::String("off".to_string()));
    app.insert("SavePath".into(), Value::String("appdata".to_string()));
    let ecom = ensure_obj(emu, "Ecom");
    if let Some(bc) = base_cfg
        && !is_new
        && let Some(u) = bc.get("unlock_dlcs")
    {
        ecom.insert("UnlockDlcs".into(), Value::Bool(matches!(u, Value::Bool(true))));
    } else {
        ecom.entry("UnlockDlcs").or_insert(Value::Bool(false));
    }
    let ovl = ensure_obj(ensure_obj(emu, "Plugins"), "Overlay");
    ovl.entry("DelayDetection")
        .or_insert_with(|| Value::String("5s".to_string()));
    ovl.insert("Enabled".into(), Value::Bool(false));
    let usr = ensure_obj(emu, "User");
    usr.entry("EnableVoiceChat")
        .or_insert(Value::Bool(false));
    usr.insert("EpicId".into(), Value::String(epic_id.to_string()));
    if let Some(bc) = base_cfg
        && !is_new
        && let Some(lang) = bc.get("language").and_then(Value::as_str)
        && !lang.is_empty()
    {
        usr.insert("Language".into(), Value::String(lang.to_string()));
    } else {
        usr.entry("Language")
            .or_insert_with(|| Value::String("en".to_string()));
    }
    usr.insert("ProductUserId".into(), Value::String(puid.to_string()));
    usr.entry("SteamCrossplayIdOverride")
        .or_insert_with(|| Value::Number(0.into()));
    usr.insert("UserName".into(), Value::String(pname.to_string()));
    let net = ensure_obj(&mut cfg_e, "Network");
    net.insert("IceServers".into(), Value::Array(Vec::new()));
    let nplg = ensure_obj(net, "Plugins");
    let brd = ensure_obj(nplg, "Broadcast");
    brd.insert("EnableLog".into(), Value::Bool(false));
    brd.insert("Enabled".into(), Value::Bool(true));
    let ws = ensure_obj(nplg, "WebSocket");
    ws.insert("EnableLog".into(), Value::Bool(false));
    ws.insert("SignalingServers".into(), Value::Array(Vec::new()));
    Value::Object(cfg_e)
}

pub(crate) fn add_dll_override(cur_ov: &str, dll_key: &str, mode: &str) -> String {
    let low_key = dll_key.to_lowercase();
    let want_mode = mode.trim().to_lowercase();
    let match_modes: &[&str] = match want_mode.as_str() {
        "n,b" => &["n,b", "native,builtin"],
        "b,n" => &["b,n", "builtin,native"],
        "b" => &["b", "builtin"],
        "n" => &["n", "native"],
        "d" => &["d", "disable", "disabled", ""],
        _ => &[],
    };
    if cur_ov.is_empty() {
        return format!("{dll_key}={mode}");
    }
    let mut out = Vec::new();
    let mut already_ok = false;
    for raw_item in cur_ov.split(';') {
        let item = raw_item.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((kpart, vpart)) = item.split_once('=') {
            let vlow = vpart.trim().to_lowercase();
            let mut kept = Vec::new();
            for n in kpart.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if n.to_lowercase() == low_key {
                    let is_match = if match_modes.is_empty() {
                        vlow == want_mode
                    } else {
                        match_modes.contains(&vlow.as_str())
                    };
                    if is_match {
                        already_ok = true;
                        kept.push(n);
                    }
                } else {
                    kept.push(n);
                }
            }
            if !kept.is_empty() {
                out.push(format!("{}={vpart}", kept.join(",")));
            }
        } else if item.to_lowercase() != low_key {
            out.push(item.to_string());
        }
    }
    if !already_ok {
        out.push(format!("{dll_key}={mode}"));
    }
    out.join(";")
}

pub(crate) fn remove_dll_override(cur_ov: &str, dll_key: &str) -> String {
    if cur_ov.is_empty() {
        return String::new();
    }
    let low_key = dll_key.to_lowercase();
    let mut out = Vec::new();
    for raw_item in cur_ov.split(';') {
        let item = raw_item.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((kpart, vpart)) = item.split_once('=') {
            let kept: Vec<&str> = kpart
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.to_lowercase() != low_key)
                .collect();
            if !kept.is_empty() {
                out.push(format!("{}={vpart}", kept.join(",")));
            }
        } else if item.to_lowercase() != low_key {
            out.push(item.to_string());
        }
    }
    out.join(";")
}

fn dll_references_dlllist(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() > 4 * 1024 * 1024 {
        return false;
    }
    let Ok(raw) = fs::read(path) else {
        return false;
    };
    let lower: Vec<u8> = raw.iter().map(|b| b.to_ascii_lowercase()).collect();
    let ascii_tok = b"dlllist.txt";
    let utf16_tok: Vec<u8> = ascii_tok.iter().flat_map(|&b| [b, 0u8]).collect();
    lower.windows(ascii_tok.len()).any(|w| w == ascii_tok)
        || lower.windows(utf16_tok.len()).any(|w| w == utf16_tok.as_slice())
}

fn parse_dlllist_entry(ln: &str) -> Option<String> {
    static STEM_RE: OnceLock<Regex> = OnceLock::new();
    let stem_re = STEM_RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._+-]+$").unwrap());
    let mut s = ln.trim();
    if s.is_empty() || s.starts_with('#') || s.starts_with(';') {
        return None;
    }
    if let Some(after_q) = s.strip_prefix('"') {
        let end_q = after_q.find('"')?;
        s = after_q[..end_q].trim();
    } else {
        if let Some((before, _)) = s.split_once('#') {
            s = before.trim();
        }
        if let Some((before, _)) = s.split_once(';') {
            s = before.trim();
        }
    }
    if s.is_empty() {
        return None;
    }
    let bn = s.replace('\\', "/");
    let bn = bn.rsplit('/').next().unwrap_or(&bn);
    if bn.is_empty() {
        return None;
    }
    let (stem, ext) = match bn.rsplit_once('.') {
        Some((st, ex)) => (st, ex.to_lowercase()),
        None => (bn, String::new()),
    };
    if !ext.is_empty() && ext != "dll" {
        return None;
    }
    if stem.is_empty() || !stem_re.is_match(stem) {
        return None;
    }
    Some(stem.to_string())
}

pub fn detect_proxy_overrides(
    gameroot: &Path,
    exe_abs: &Path,
    api_dir: Option<&Path>,
) -> (Vec<String>, Vec<String>) {
    let mut scan_dirs = Vec::new();
    let mut push_dir = |p: PathBuf| {
        let np = normalize_lexical(&p);
        if np.is_dir() && !scan_dirs.contains(&np) {
            scan_dirs.push(np);
        }
    };
    if let Some(ed) = exe_abs.parent() {
        push_dir(ed.to_path_buf());
    }
    push_dir(gameroot.to_path_buf());
    if let Some(ad) = api_dir {
        push_dir(ad.to_path_buf());
    }

    let gr_abs = normalize_lexical(gameroot);
    let mut check_dirs = scan_dirs.clone();
    for d in &scan_dirs {
        if let Some(parent) = d.parent() {
            let np = normalize_lexical(parent);
            if np.is_dir() && !check_dirs.contains(&np) && np.starts_with(&gr_abs) {
                check_dirs.push(np);
            }
        }
    }
    let has_bepinex_tree = check_dirs.iter().any(|d| {
        fs::read_dir(d)
            .ok()
            .is_some_and(|rd| {
                rd.flatten().any(|e| {
                    let nm = e.file_name().to_string_lossy().to_lowercase();
                    matches!(nm.as_str(), "bepinex" | "doorstop_config.ini" | ".doorstop_version")
                })
            })
    });

    let proxy_cands = [
        "winmm.dll",
        "winhttp.dll",
        "version.dll",
        "dinput8.dll",
        "dsound.dll",
        "wsock32.dll",
    ];
    let protected: BTreeSet<&str> = [
        "steam_api",
        "steam_api64",
        "steamclient",
        "steamclient64",
        "gameoverlayrenderer",
        "gameoverlayrenderer64",
        "eossdk-win64-shipping",
        "eossdk-win32-shipping",
        "galaxy",
        "galaxy64",
        "winmm",
        "winhttp",
        "version",
        "dinput8",
        "dsound",
        "wsock32",
    ]
    .into_iter()
    .collect();

    let mut builtin_dlls = Vec::new();
    let mut disabled_dlls = Vec::new();
    let mut seen_b = BTreeSet::new();
    let mut seen_d = BTreeSet::new();

    for sd in &scan_dirs {
        let Ok(rd) = fs::read_dir(sd) else { continue };
        let mut low_map = BTreeMap::new();
        for e in rd.flatten() {
            let nm = e.file_name().to_string_lossy().into_owned();
            low_map.insert(nm.to_lowercase(), nm);
        }
        let Some(dl_name) = low_map.get("dlllist.txt") else {
            continue;
        };
        let dl_path = sd.join(dl_name);
        let txt = match fs::read(&dl_path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(exc) => {
                eprintln!("[split-add] WARN: Could not read {}: {exc}", dl_path.display());
                continue;
            }
        };
        let mut has_entries = false;
        for ln in txt.lines() {
            let Some(stem) = parse_dlllist_entry(ln) else {
                continue;
            };
            has_entries = true;
            let sl = stem.to_lowercase();
            if !protected.contains(sl.as_str()) && seen_d.insert(sl) {
                disabled_dlls.push(stem);
            }
        }
        if !has_entries {
            continue;
        }
        for pk in proxy_cands {
            let Some(real_nm) = low_map.get(pk) else {
                continue;
            };
            let fp = sd.join(real_nm);
            if pk == "winmm.dll"
                || dll_references_dlllist(&fp)
                || (pk == "winhttp.dll"
                    && !low_map.contains_key("winmm.dll")
                    && !has_bepinex_tree)
            {
                let stem = real_nm
                    .rsplit_once('.')
                    .map(|(st, _)| st.to_string())
                    .unwrap_or_else(|| real_nm.clone());
                let sl = stem.to_lowercase();
                if seen_b.insert(sl) {
                    builtin_dlls.push(stem);
                }
            }
        }
    }
    (builtin_dlls, disabled_dlls)
}

fn read_appid_dir(d: &Path) -> Option<u64> {
    if !d.is_dir() {
        return None;
    }
    let mut fallback_480 = None;
    let apf = d.join("steam_appid.txt");
    if apf.is_file()
        && let Ok(raw) = fs::read(&apf)
    {
        let txt = String::from_utf8_lossy(&raw);
        let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
        if let Some(tok) = txt.split_whitespace().next()
            && let Ok(val) = tok.parse::<u64>()
        {
            if val != 480 {
                return Some(val);
            }
            fallback_480 = Some(val);
        }
    }
    let Ok(rd) = fs::read_dir(d) else {
        return fallback_480;
    };
    let mut low_files = BTreeMap::new();
    for e in rd.flatten() {
        let nm = e.file_name().to_string_lossy().into_owned();
        low_files.insert(nm.to_lowercase(), nm);
    }
    let scan_ini = |ip: &Path, keys: &[&str]| -> Option<u64> {
        let raw = fs::read(ip).ok()?;
        let txt = String::from_utf8_lossy(&raw);
        let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
        let mut fb = None;
        for ln in txt.lines() {
            if let Some((k, v)) = ln.split_once('=') {
                let kl = k.trim().to_lowercase();
                if keys.contains(&kl.as_str()) {
                    let val_s = v
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .trim();
                    if let Ok(val) = val_s.parse::<u64>() {
                        if val > 0 && val != 480 {
                            return Some(val);
                        }
                        if val == 480 {
                            fb = Some(val);
                        }
                    }
                }
            }
        }
        fb
    };
    for ini in ["steam_emu.ini", "coldclientloader.ini"] {
        if let Some(nm) = low_files.get(ini) {
            let ip = d.join(nm);
            if ip.is_file()
                && let Some(val) = scan_ini(&ip, &["appid", "realappid"])
            {
                if val != 480 {
                    return Some(val);
                }
                fallback_480 = Some(val);
            }
        }
    }
    for (low_nm, real_nm) in &low_files {
        if !low_nm.ends_with(".ini")
            || matches!(low_nm.as_str(), "steam_emu.ini" | "coldclientloader.ini")
        {
            continue;
        }
        let ip = d.join(real_nm);
        if ip.is_file()
            && fs::metadata(&ip).is_ok_and(|m| m.len() <= 65_536)
            && let Some(val) = scan_ini(&ip, &["realappid"])
        {
            if val != 480 {
                return Some(val);
            }
            fallback_480 = Some(val);
        }
    }
    fallback_480
}

fn guess_appid(root: &Path, exe_abs: Option<&Path>, api_dir: Option<&Path>) -> Option<u64> {
    let mut prio = Vec::new();
    if let Some(ad) = api_dir {
        prio.push(ad.to_path_buf());
        prio.push(ad.join("steam_settings"));
    }
    if let Some(ex) = exe_abs
        && let Some(exd) = ex.parent()
    {
        prio.push(exd.to_path_buf());
        prio.push(exd.join("steam_settings"));
    }
    prio.push(root.to_path_buf());
    prio.push(root.join("steam_settings"));
    for pd in prio {
        if let Some(aid) = read_appid_dir(&pd) {
            return Some(aid);
        }
    }
    fn walk(root: &Path, cur: &Path) -> Option<u64> {
        if rel_depth(root, cur) >= 9 {
            return None;
        }
        let rd = fs::read_dir(cur).ok()?;
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(aid) = read_appid_dir(&p) {
                    return Some(aid);
                }
                if let Some(aid) = walk(root, &p) {
                    return Some(aid);
                }
            }
        }
        None
    }
    walk(root, root)
}

pub(crate) fn update_configs_main_file(src_opt: Option<&Path>, dst: &Path) -> Result<bool, String> {
    let req: [(&str, &[(&str, &str)]); 2] = [
        ("[main::general]", &[("new_app_ticket", "1"), ("gc_token", "1")]),
        (
            "[main::connectivity]",
            &[
                ("disable_lan_only", "1"),
                ("disable_networking", "0"),
                ("listen_port", "47584"),
                ("offline", "0"),
            ],
        ),
    ];
    let Some(src) = src_opt.filter(|p| p.is_file()) else {
        let content = "[main::general]\nnew_app_ticket=1\ngc_token=1\n\n[main::connectivity]\ndisable_lan_only=1\ndisable_networking=0\nlisten_port=47584\noffline=0\n";
        write_atomic(dst, content.as_bytes(), 0o644).map_err(|e| e.to_string())?;
        return Ok(true);
    };
    let raw = fs::read(src).map_err(|e| e.to_string())?;
    let txt = String::from_utf8_lossy(&raw);
    let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
    let mut out = Vec::new();
    let mut cur_sec = String::new();
    let mut seen_keys: BTreeMap<&str, BTreeSet<&str>> = req
        .iter()
        .map(|(s, _)| (*s, BTreeSet::new()))
        .collect();
    let mut seen_secs: BTreeSet<&str> = BTreeSet::new();
    let mut changed = false;

    let flush_sec = |sec: &str,
                     seen_keys: &mut BTreeMap<&str, BTreeSet<&str>>,
                     out: &mut Vec<String>,
                     changed: &mut bool| {
        if let Some((_, kvs)) = req.iter().find(|(sn, _)| *sn == sec)
            && let Some(sk) = seen_keys.get_mut(sec)
        {
            for (rk, rv) in *kvs {
                if sk.insert(*rk) {
                    out.push(format!("{rk}={rv}"));
                    *changed = true;
                }
            }
        }
    };

    for ln in txt.lines() {
        let st = ln.trim();
        if st.starts_with('[') && st.ends_with(']') {
            flush_sec(&cur_sec, &mut seen_keys, &mut out, &mut changed);
            cur_sec = st.to_lowercase();
            if let Some((sn, _)) = req.iter().find(|(sn, _)| *sn == cur_sec.as_str()) {
                seen_secs.insert(*sn);
            }
            out.push(ln.to_string());
            continue;
        }
        if let Some((_, kvs)) = req.iter().find(|(sn, _)| *sn == cur_sec.as_str())
            && !st.is_empty()
            && !st.starts_with('#')
            && !st.starts_with(';')
            && let Some((k, v)) = st.split_once('=')
        {
            let kl = k.trim().to_lowercase();
            if let Some((rk, rv)) = kvs.iter().find(|(rk, _)| *rk == kl.as_str())
                && let Some(sk) = seen_keys.get_mut(cur_sec.as_str())
            {
                if sk.insert(*rk) {
                    if v.trim() != *rv {
                        out.push(format!("{rk}={rv}"));
                        changed = true;
                    } else {
                        out.push(ln.to_string());
                    }
                } else {
                    changed = true;
                }
                continue;
            }
        }
        out.push(ln.to_string());
    }
    flush_sec(&cur_sec, &mut seen_keys, &mut out, &mut changed);
    for (sn, kvs) in req {
        if !seen_secs.contains(sn) {
            out.push(String::new());
            out.push(sn.to_string());
            for (rk, rv) in kvs {
                out.push(format!("{rk}={rv}"));
            }
            changed = true;
        }
    }
    if changed || src != dst {
        let mut rendered = out.join("\n");
        rendered.push('\n');
        write_atomic(dst, rendered.as_bytes(), 0o644).map_err(|e| e.to_string())?;
    }
    Ok(changed)
}

pub fn extract_steam_interfaces(bin_path: &Path) -> Vec<String> {
    static IFACE_RE: OnceLock<Regex> = OnceLock::new();
    let re = IFACE_RE.get_or_init(|| {
        Regex::new(r"^(?:Steam(?:Client|GameServer|GameServerStats|User|Friends|Utils|MatchMaking|MatchMakingServers|MatchGameSearch|GameSearch|UserStats|GameStats|Apps|Networking|RemoteStorage|Screenshots|HTTP|UnifiedMessages|Controller|UGC|AppList|Music|MusicRemote|HTMLSurface|Inventory|Video|TV|MasterServerUpdater|Input|Parties|ParentalSettings|RemotePlay|Timeline)[A-Za-z0-9_]*[0-9]{3}|STEAM[A-Z0-9_]+_INTERFACE_V(?:ERSION)?_?[0-9]{3})$").unwrap()
    });
    let Ok(raw) = fs::read(bin_path) else {
        return Vec::new();
    };
    let mut found = BTreeSet::new();
    let mut cur = Vec::with_capacity(80);
    let mut flush = |buf: &mut Vec<u8>| {
        if (8..=80).contains(&buf.len())
            && let Ok(s) = std::str::from_utf8(buf)
            && re.is_match(s)
        {
            found.insert(s.to_string());
        }
        buf.clear();
    };
    for &b in &raw {
        if (0x20..=0x7E).contains(&b) {
            cur.push(b);
        } else {
            flush(&mut cur);
        }
    }
    flush(&mut cur);
    found.into_iter().collect()
}

fn find_steam_roots(home: &Path) -> Vec<PathBuf> {
    let re = Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
    let mut roots = Vec::new();
    let mut seen = BTreeSet::new();
    fn add_root(roots: &mut Vec<PathBuf>, seen: &mut BTreeSet<PathBuf>, p: PathBuf) {
        if !p.is_dir() {
            return;
        }
        let rp = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if seen.insert(rp) {
            roots.push(p);
        }
    }
    for rel in [".local/share/Steam", ".steam/steam", ".steam/root"] {
        add_root(&mut roots, &mut seen, home.join(rel));
    }
    let mut idx = 0;
    while idx < roots.len() {
        let vdf = roots[idx].join("steamapps/libraryfolders.vdf");
        idx += 1;
        if let Ok(raw) = fs::read(&vdf) {
            let txt = String::from_utf8_lossy(&raw);
            for caps in re.captures_iter(&txt) {
                add_root(&mut roots, &mut seen, PathBuf::from(caps[1].replace("\\\\", "\\")));
            }
        }
    }
    roots
}

fn find_steam_install_dir(home: &Path, steam_appid: &str) -> Option<PathBuf> {
    let aid = steam_appid.trim();
    if aid.is_empty() || !aid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let re = Regex::new(r#""installdir"\s+"([^"]+)""#).unwrap();
    for r in find_steam_roots(home) {
        let acf = r.join(format!("steamapps/appmanifest_{aid}.acf"));
        if let Ok(raw) = fs::read(&acf) {
            let txt = String::from_utf8_lossy(&raw);
            if let Some(caps) = re.captures(&txt)
                && is_single_path_segment(&caps[1])
            {
                let idir = r.join("steamapps/common").join(&caps[1]);
                if idir.is_dir() {
                    return Some(idir);
                }
            }
        }
    }
    None
}

fn pick_steam_exe(install_dir: &Path) -> (Option<PathBuf>, Vec<PathBuf>) {
    let bad_toks = [
        "server", "svends", "dedicated", "crash", "setup", "uninstall", "unins", "redist",
        "vc_redist",
    ];
    let mut entries: Vec<PathBuf> = fs::read_dir(install_dir)
        .ok()
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    entries.sort();
    let mut cands = Vec::new();
    for fp in entries {
        if !fp.is_file() {
            continue;
        }
        let low = fp
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if bad_toks.iter().any(|bt| low.contains(bt)) {
            continue;
        }
        if low.ends_with(".sh") || low.ends_with(".exe") {
            cands.push(fp);
        } else if fs::metadata(&fp).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
            && let Ok(mut f) = File::open(&fp)
        {
            let mut magic = [0u8; 4];
            if f.read_exact(&mut magic).is_ok() && &magic == b"\x7fELF" {
                cands.push(fp);
            }
        }
    }
    let sh_cands: Vec<_> = cands
        .iter()
        .filter(|p| p.to_string_lossy().to_lowercase().ends_with(".sh"))
        .cloned()
        .collect();
    if sh_cands.len() == 1 {
        return (Some(sh_cands[0].clone()), cands);
    }
    if cands.len() == 1 {
        return (Some(cands[0].clone()), cands);
    }
    (None, cands)
}

fn copy_tree_symlinks(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let sp = e.path();
        let dp = dst.join(e.file_name());
        let meta = fs::symlink_metadata(&sp).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            let tgt = fs::read_link(&sp).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&dp);
            std::os::unix::fs::symlink(tgt, &dp).map_err(|e| e.to_string())?;
        } else if meta.is_dir() {
            copy_tree_symlinks(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn write_steam_settings(
    st: &Path,
    appid: Option<u64>,
    api_dir: Option<&Path>,
    api_dll: Option<&str>,
) -> Result<(), String> {
    fs::create_dir_all(st).map_err(|e| e.to_string())?;
    let orig_st = api_dir.map(|d| d.join("steam_settings"));
    let iface_dst = st.join("steam_interfaces.txt");
    if let Some(ad) = api_dir {
        let mut copied = false;
        for cif in [
            ad.join("steam_settings/steam_interfaces.txt"),
            ad.join("steam_interfaces.txt"),
        ] {
            if cif.is_file() {
                fs::copy(&cif, &iface_dst).map_err(|e| e.to_string())?;
                copied = true;
                break;
            }
        }
        if !copied
            && let Some(dll) = api_dll
        {
            let api_bin = ad.join(dll);
            if api_bin.is_file() {
                let ifaces = extract_steam_interfaces(&api_bin);
                if !ifaces.is_empty() {
                    let body = format!("{}\n", ifaces.join("\n"));
                    write_atomic(&iface_dst, body.as_bytes(), 0o644).map_err(|e| e.to_string())?;
                    println!(
                        "[split-add] Generated steam_interfaces.txt ({} interfaces) from {dll}",
                        ifaces.len()
                    );
                }
            }
        }
        let skip_st: BTreeSet<&str> = [
            "steam_interfaces.txt",
            "configs.main.ini",
            "configs.user.ini",
            "configs.app.ini",
            "configs.overlay.ini",
            "custom_broadcasts.txt",
            "steam_appid.txt",
            "auto_accept_invite.txt",
            "auto_send_invite.txt",
            "local_save.txt",
            "force_account_name.txt",
            "force_steamid.txt",
            "disable_networking.txt",
            "offline.txt",
        ]
        .into_iter()
        .collect();
        if let Some(ref ost) = orig_st
            && ost.is_dir()
        {
            for e in fs::read_dir(ost).map_err(|e| e.to_string())?.flatten() {
                let ent = e.file_name().to_string_lossy().into_owned();
                let el = ent.to_lowercase();
                if skip_st.contains(el.as_str()) || el.ends_with(".bak") {
                    continue;
                }
                let src_e = e.path();
                let dst_e = st.join(&ent);
                if src_e.is_file() {
                    fs::copy(&src_e, &dst_e).map_err(|e| e.to_string())?;
                } else if src_e.is_dir() {
                    copy_tree_symlinks(&src_e, &dst_e)?;
                }
            }
            if ost.join("custom_broadcasts.txt").is_file() {
                write_atomic(&st.join("custom_broadcasts.txt"), b"", 0o644)
                    .map_err(|e| e.to_string())?;
            }
            for wf in [
                "local_save.txt",
                "force_account_name.txt",
                "force_steamid.txt",
                "disable_networking.txt",
                "offline.txt",
            ] {
                if ost.join(wf).is_file() {
                    println!(
                        "[split-add] WARN: Existing {}/{wf} may affect split-screen isolation (rename to .bak if needed).",
                        ost.display()
                    );
                }
            }
        }
    }
    if let Some(aid) = appid {
        write_atomic(
            &st.join("steam_appid.txt"),
            format!("{aid}\n").as_bytes(),
            0o644,
        )
        .map_err(|e| e.to_string())?;
    }
    write_atomic(&st.join("auto_accept_invite.txt"), b"", 0o644).map_err(|e| e.to_string())?;
    write_atomic(&st.join("auto_send_invite.txt"), b"", 0o644).map_err(|e| e.to_string())?;
    let user_ini = "[user::general]\n#account_name=\n#account_steamid=\n#language=english\n#ip_country=US\n\n[user::saves]\n#local_save_path=./path/relative/to/dll\nsaves_folder_name=GSE Saves\n";
    write_atomic(&st.join("configs.user.ini"), user_ini.as_bytes(), 0o644)
        .map_err(|e| e.to_string())?;
    let orig_main = orig_st.as_ref().map(|d| d.join("configs.main.ini"));
    update_configs_main_file(orig_main.as_deref(), &st.join("configs.main.ini"))?;
    let orig_app = orig_st.as_ref().map(|d| d.join("configs.app.ini"));
    if let Some(oa) = orig_app
        && oa.is_file()
    {
        fs::copy(&oa, st.join("configs.app.ini")).map_err(|e| e.to_string())?;
    } else {
        write_atomic(
            &st.join("configs.app.ini"),
            b"[app::dlcs]\nunlock_all=0\n",
            0o644,
        )
        .map_err(|e| e.to_string())?;
    }
    let orig_ovl = orig_st.as_ref().map(|d| d.join("configs.overlay.ini"));
    if let Some(oo) = orig_ovl
        && oo.is_file()
    {
        fs::copy(&oo, st.join("configs.overlay.ini")).map_err(|e| e.to_string())?;
    } else {
        write_atomic(
            &st.join("configs.overlay.ini"),
            b"[overlay::general]\nenable_experimental_overlay=0\ndisable_achievement_progress=1\n",
            0o644,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

const MAX_WALK_DEPTH: usize = 10;

pub(crate) fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir() && !m.file_type().is_symlink())
}

fn find_files_matching(root: &Path, pred: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn rec(dir: &Path, depth: usize, pred: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            let ft = meta.file_type();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                rec(&p, depth + 1, pred, out);
            } else if ft.is_file()
                && let Some(nm) = p.file_name().and_then(|n| n.to_str())
                && pred(&nm.to_lowercase())
            {
                out.push(p);
            }
        }
    }
    if is_real_dir(root) {
        rec(root, 0, pred, &mut out);
    }
    out.sort();
    out
}

fn remove_steam_settings_dirs(root: &Path) {
    fn rec(dir: &Path, depth: usize) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            let ft = meta.file_type();
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            if p.file_name().and_then(|n| n.to_str()) == Some("steam_settings") {
                let _ = fs::remove_dir_all(&p);
            } else {
                rec(&p, depth + 1);
            }
        }
    }
    if is_real_dir(root) {
        rec(root, 0);
    }
}

fn expand_tilde(home: &Path, s: &str) -> String {
    if let Some(rest) = s.strip_prefix("~/") {
        home.join(rest).to_string_lossy().into_owned()
    } else if s == "~" {
        home.to_string_lossy().into_owned()
    } else {
        s.to_string()
    }
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn valid_add_goldberg_mode(mode: &str) -> bool {
    matches!(mode, "auto" | "dll" | "steamclient" | "none")
}

pub fn cli_main(args: &[String]) -> i32 {
    let is_help = args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "-h" | "--help"));
    if args.is_empty() || is_help {
        println!(
            "Usage: split-add <lutris-slug|file> [--slug name] [--players 2] [--appid ID] [--runner wine|linux] [--proton name|path] [--steam-runtime auto|none|scout|soldier|sniper|4] [--goldberg dll|steamclient|none] [--gb-variant regular|experimental] [--eos auto|dll|none] [--eos-appid ID] [--600p] [--horizontal] [--no-overlay|--overlay] [--netns|--no-netns] [--isolate-dbus] [--expose-wayland] [--reset-ids] [--register|--no-register]"
        );
        return if is_help { 0 } else { 1 };
    }

    let home = home_dir();
    let base = base_dir();
    let lutris_games = home.join(".local/share/lutris/games");
    let db_path = home.join(".local/share/lutris/pga.db");
    let gb_root = resolve_goldberg_root();
    let gcfg = load_global_defaults(&home);

    let target = &args[0];
    let opts = &args[1..];
    let mut slug: Option<String> = None;
    let mut players: Option<i64> = None;
    let mut appid: Option<u64> = None;
    let mut runner_opt: Option<String> = None;
    let mut proton_opt: Option<String> = None;
    let mut srt_opt: Option<String> = None;
    let mut gb_mode = "dll".to_string();
    let mut gb_explicit = false;
    let mut gb_variant: Option<String> = None;
    let mut eos_mode = "auto".to_string();
    let mut eos_explicit = false;
    let mut eos_appid_opt: Option<String> = None;
    let mut galaxy_mode = "auto".to_string();
    let mut galaxy_explicit = false;
    let mut galaxy_appid_opt: Option<String> = None;
    let mut lowres: Option<bool> = None;
    let mut vert: Option<bool> = None;
    let mut reset_ids = false;
    let mut reg_opt: Option<bool> = None;
    let mut no_overlay_opt = false;
    let mut force_overlay_opt = false;
    let mut netns_opt: Option<bool> = None;
    let mut iso_dbus_opt: Option<bool> = None;
    let mut exp_wl_opt: Option<bool> = None;

    let mut i = 0;
    while i < opts.len() {
        let a = opts[i].as_str();
        let next = |i: &mut usize| -> Option<String> {
            if *i + 1 < opts.len() {
                let v = opts[*i + 1].clone();
                *i += 2;
                Some(v)
            } else {
                *i += 1;
                None
            }
        };
        let need_val = |flag: &str, v: Option<String>| -> Result<String, i32> {
            v.ok_or_else(|| {
                println!("ERROR: {flag} requires a value");
                1
            })
        };
        if a == "--slug" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            slug = Some(v);
        } else if let Some(v) = a.strip_prefix("--slug=") {
            slug = Some(v.to_string());
            i += 1;
        } else if a == "--players" {
            let Ok(pv) = need_val(a, next(&mut i)) else { return 1 };
            let Ok(n) = pv.parse::<i64>() else {
                println!("ERROR: --players must be 1..4");
                return 1;
            };
            if !(1..=4).contains(&n) {
                println!("ERROR: --players must be 1..4");
                return 1;
            }
            players = Some(n);
        } else if let Some(pv) = a.strip_prefix("--players=") {
            let Ok(n) = pv.parse::<i64>() else {
                println!("ERROR: --players must be 1..4");
                return 1;
            };
            if !(1..=4).contains(&n) {
                println!("ERROR: --players must be 1..4");
                return 1;
            }
            players = Some(n);
            i += 1;
        } else if a == "--appid" {
            let Ok(av) = need_val(a, next(&mut i)) else { return 1 };
            if av.is_empty() || !av.bytes().all(|b| b.is_ascii_digit()) {
                println!("ERROR: --appid must be numeric");
                return 1;
            }
            appid = av.parse::<u64>().ok();
        } else if let Some(av) = a.strip_prefix("--appid=") {
            if av.is_empty() || !av.bytes().all(|b| b.is_ascii_digit()) {
                println!("ERROR: --appid must be numeric");
                return 1;
            }
            appid = av.parse::<u64>().ok();
            i += 1;
        } else if a == "--runner" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            runner_opt = Some(v.to_lowercase());
        } else if let Some(v) = a.strip_prefix("--runner=") {
            runner_opt = Some(v.to_lowercase());
            i += 1;
        } else if a == "--proton" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            proton_opt = Some(v.trim().to_string());
        } else if let Some(v) = a.strip_prefix("--proton=") {
            proton_opt = Some(v.trim().to_string());
            i += 1;
        } else if a == "--steam-runtime" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            srt_opt = Some(v.trim().to_lowercase());
        } else if let Some(v) = a.strip_prefix("--steam-runtime=") {
            srt_opt = Some(v.trim().to_lowercase());
            i += 1;
        } else if a == "--goldberg" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            let low = v.trim().to_lowercase();
            if !valid_add_goldberg_mode(&low) {
                println!("ERROR: Invalid --goldberg mode '{v}' (expected auto|dll|steamclient|none)");
                return 1;
            }
            if low != "auto" {
                gb_mode = low;
                gb_explicit = true;
            }
        } else if let Some(v) = a.strip_prefix("--goldberg=") {
            let low = v.trim().to_lowercase();
            if !valid_add_goldberg_mode(&low) {
                println!("ERROR: Invalid --goldberg mode '{v}' (expected auto|dll|steamclient|none)");
                return 1;
            }
            if low != "auto" {
                gb_mode = low;
                gb_explicit = true;
            }
            i += 1;
        } else if a == "--gb-variant" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            let low = v.trim().to_lowercase();
            if !matches!(low.as_str(), "regular" | "experimental") {
                println!("ERROR: Invalid --gb-variant '{v}' (expected regular|experimental)");
                return 1;
            }
            gb_variant = Some(low);
        } else if let Some(v) = a.strip_prefix("--gb-variant=") {
            let low = v.trim().to_lowercase();
            if !matches!(low.as_str(), "regular" | "experimental") {
                println!("ERROR: Invalid --gb-variant '{v}' (expected regular|experimental)");
                return 1;
            }
            gb_variant = Some(low);
            i += 1;
        } else if a == "--eos" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            let low = v.trim().to_lowercase();
            if !matches!(low.as_str(), "auto" | "dll" | "none") {
                println!("ERROR: Invalid --eos mode '{v}' (expected auto|dll|none)");
                return 1;
            }
            eos_mode = low;
            eos_explicit = true;
        } else if let Some(v) = a.strip_prefix("--eos=") {
            let low = v.trim().to_lowercase();
            if !matches!(low.as_str(), "auto" | "dll" | "none") {
                println!("ERROR: Invalid --eos mode '{v}' (expected auto|dll|none)");
                return 1;
            }
            eos_mode = low;
            eos_explicit = true;
            i += 1;
        } else if a == "--eos-appid" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            eos_appid_opt = Some(v);
        } else if let Some(v) = a.strip_prefix("--eos-appid=") {
            eos_appid_opt = Some(v.to_string());
            i += 1;
        } else if a == "--galaxy" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            let low = v.trim().to_lowercase();
            if !matches!(low.as_str(), "auto" | "dll" | "none") {
                println!("ERROR: Invalid --galaxy mode '{v}' (expected auto|dll|none)");
                return 1;
            }
            galaxy_mode = low;
            galaxy_explicit = true;
        } else if let Some(v) = a.strip_prefix("--galaxy=") {
            let low = v.trim().to_lowercase();
            if !matches!(low.as_str(), "auto" | "dll" | "none") {
                println!("ERROR: Invalid --galaxy mode '{v}' (expected auto|dll|none)");
                return 1;
            }
            galaxy_mode = low;
            galaxy_explicit = true;
            i += 1;
        } else if a == "--galaxy-appid" {
            let Ok(v) = need_val(a, next(&mut i)) else { return 1 };
            galaxy_appid_opt = Some(v);
        } else if let Some(v) = a.strip_prefix("--galaxy-appid=") {
            galaxy_appid_opt = Some(v.to_string());
            i += 1;
        } else {
            match a {
                "--600p" => lowres = Some(true),
                "--horizontal" => vert = Some(false),
                "--vertical" => vert = Some(true),
                "--no-overlay" => no_overlay_opt = true,
                "--overlay" => force_overlay_opt = true,
                "--netns" => netns_opt = Some(true),
                "--no-netns" => netns_opt = Some(false),
                "--isolate-dbus" => iso_dbus_opt = Some(true),
                "--no-isolate-dbus" => iso_dbus_opt = Some(false),
                "--expose-wayland" => exp_wl_opt = Some(true),
                "--no-expose-wayland" => exp_wl_opt = Some(false),
                "--reset-ids" => reset_ids = true,
                "--no-register" => reg_opt = Some(false),
                "--register" => reg_opt = Some(true),
                other => {
                    println!("ERROR: Unknown option: {other}");
                    return 1;
                }
            }
            i += 1;
        }
    }

    let target_path = Path::new(target);
    let slug = slug.unwrap_or_else(|| {
        if target_path.is_file() {
            let stem = target_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let re = Regex::new(r"[^A-Za-z0-9._-]+").unwrap();
            let cleaned = re
                .replace_all(&stem, "-")
                .trim_matches(|c| matches!(c, '.' | '_' | '-'))
                .to_string();
            if cleaned.is_empty() {
                "oyun".to_string()
            } else {
                cleaned
            }
        } else {
            target.clone()
        }
    });
    if !valid_slug(&slug) {
        println!("ERROR: Invalid game slug: {slug}");
        return 1;
    }

    let target_low = target.to_lowercase();
    let direct_exe = if target_path.is_file()
        && !target_low.ends_with(".yml")
        && !target_low.ends_with(".yaml")
    {
        Some(normalize_lexical(
            &std::env::current_dir()
                .unwrap_or_default()
                .join(target_path),
        ))
    } else {
        None
    };
    let mut yml_path = if target_path.is_file() && direct_exe.is_none() {
        Some(target_path.to_path_buf())
    } else {
        None
    };
    let mut orig_slug = slug.clone();
    let mut db_name: Option<String> = None;
    let mut db_runner: Option<String> = None;

    if direct_exe.is_none() && yml_path.is_none() && db_path.is_file() {
        match Connection::open(&db_path) {
            Ok(con) => {
                let _ = con.busy_timeout(Duration::from_secs(10));
                let esc_like = format!("{}%", escape_like(target));
                let row: Option<(String, String, Option<String>, Option<String>)> =
                    if let Some(ref ro) = runner_opt {
                        con.query_row(
                            "SELECT name, slug, configpath, runner FROM games WHERE slug = ?1 AND runner = ?2 ORDER BY installed DESC, id ASC",
                            params![target, ro],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                        )
                        .ok()
                        .or_else(|| {
                            con.query_row(
                                "SELECT name, slug, configpath, runner FROM games WHERE slug LIKE ?1 ESCAPE '\\' AND slug NOT LIKE '%-split-screen%' AND runner = ?2 ORDER BY installed DESC, length(slug) ASC",
                                params![esc_like, ro],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                            )
                            .ok()
                        })
                    } else {
                        con.query_row(
                            "SELECT name, slug, configpath, runner FROM games WHERE slug = ?1 ORDER BY installed DESC, (CASE WHEN runner = 'wine' THEN 0 ELSE 1 END), id ASC",
                            params![target],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                        )
                        .ok()
                        .or_else(|| {
                            con.query_row(
                                "SELECT name, slug, configpath, runner FROM games WHERE slug LIKE ?1 ESCAPE '\\' AND slug NOT LIKE '%-split-screen%' ORDER BY installed DESC, (CASE WHEN runner = 'wine' THEN 0 ELSE 1 END), length(slug) ASC",
                                params![esc_like],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                            )
                            .ok()
                        })
                    };
                if let Some((nm, sg, cp_opt, run_opt)) = row
                    && let Some(cp) = cp_opt
                    && is_single_path_segment(&cp)
                {
                    let cy = lutris_games.join(format!("{cp}.yml"));
                    if cy.is_file() {
                        yml_path = Some(cy);
                        db_name = Some(nm);
                        orig_slug = sg;
                        db_runner = run_opt;
                    }
                }
            }
            Err(exc) => eprintln!("[split-add] WARN: Lutris DB query failed: {exc}"),
        }
    }

    if direct_exe.is_none() && yml_path.is_none() {
        let mut cands = Vec::new();
        if let Ok(rd) = fs::read_dir(&lutris_games) {
            for e in rd.flatten() {
                let nm = e.file_name().to_string_lossy().into_owned();
                if nm.starts_with(target)
                    && nm.ends_with(".yml")
                    && !nm.contains("-split-screen-")
                {
                    cands.push(e.path());
                }
            }
        }
        cands.sort();
        let exact_re = Regex::new(&format!(r"^{}-[0-9]+\.yml$", regex::escape(target))).unwrap();
        let exact: Vec<_> = cands
            .iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| exact_re.is_match(n))
            })
            .cloned()
            .collect();
        if !exact.is_empty() {
            cands = exact;
        }
        if cands.is_empty() {
            println!("ERROR: Could not find Lutris YAML for {target}.");
            return 1;
        }
        yml_path = Some(cands[0].clone());
    }

    let mut tree = Map::new();
    let (mut exe_abs, mut gameroot, has_wdir, seed_pfx, extra_args) =
        if let Some(ref de) = direct_exe {
            let gr = de.parent().unwrap_or(Path::new("/")).to_path_buf();
            (de.clone(), gr, false, String::new(), String::new())
        } else if let Some(ref yp) = yml_path {
            tree = parse_yml_tree(yp);
            let gsec = tree
                .get("game")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut ex = g_str(&gsec, "exe", "");
            let wd = g_str(&gsec, "working_dir", "");
            let mut hw = !wd.trim().is_empty();
            let mut gr = if hw {
                PathBuf::from(wd.trim())
            } else {
                Path::new(&ex).parent().unwrap_or(Path::new("")).to_path_buf()
            };
            let sp = g_str(&gsec, "prefix", "");
            let ea = g_str(&gsec, "args", "");
            let steam_aid = g_str(&gsec, "appid", "").trim().to_string();
            if (db_runner.as_deref() == Some("steam") || !steam_aid.is_empty()) && ex.is_empty() {
                if appid.is_none()
                    && !steam_aid.is_empty()
                    && steam_aid.bytes().all(|b| b.is_ascii_digit())
                {
                    appid = steam_aid.parse::<u64>().ok();
                }
                let Some(s_idir) = find_steam_install_dir(&home, &steam_aid) else {
                    println!(
                        "ERROR: Lutris 'steam' runner (AppID={}) is not auto-resolvable. Use 'Select File' to pick the game executable inside your Steam library.",
                        if steam_aid.is_empty() { "?" } else { &steam_aid }
                    );
                    return 1;
                };
                let (picked, all_cands) = pick_steam_exe(&s_idir);
                let Some(picked_exe) = picked else {
                    let hint = if all_cands.is_empty() {
                        "none".to_string()
                    } else {
                        all_cands
                            .iter()
                            .take(6)
                            .map(|p| {
                                p.file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    println!(
                        "ERROR: Could not pick a single executable in {} (candidates: {hint}). Use 'Select File' to pick the exact executable.",
                        s_idir.display()
                    );
                    return 1;
                };
                println!(
                    "[split-add] Resolved Steam AppID {steam_aid} -> {}",
                    picked_exe.display()
                );
                ex = picked_exe.to_string_lossy().into_owned();
                gr = s_idir;
                hw = true;
            }
            (PathBuf::from(ex), gr, hw, sp, ea)
        } else {
            println!("ERROR: Missing game executable or Lutris YAML.");
            return 1;
        };

    if exe_abs.as_os_str().is_empty() || !exe_abs.is_file() || !gameroot.is_dir() {
        println!(
            "ERROR: Game executable or directory not found: {} / {}",
            exe_abs.display(),
            gameroot.display()
        );
        return 1;
    }
    gameroot = resolve_gameroot(&gameroot, &exe_abs);
    exe_abs = normalize_lexical(&std::env::current_dir().unwrap_or_default().join(&exe_abs));
    let abs_root = normalize_lexical(&std::env::current_dir().unwrap_or_default().join(&gameroot));
    let Ok(rel_exe_p) = exe_abs.strip_prefix(&abs_root) else {
        println!(
            "ERROR: EXE ({}) is outside game root ({}). Fix Lutris working_dir.",
            exe_abs.display(),
            abs_root.display()
        );
        return 1;
    };
    let rel_exe = rel_exe_p.to_string_lossy().into_owned();
    let rel_exe_dir = rel_exe_p
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());

    let mut gname = db_name.clone().unwrap_or_else(|| {
        slug.replace('-', " ")
            .split_whitespace()
            .map(|w| {
                let mut ch = w.chars();
                match ch.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str().to_lowercase()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    });
    if direct_exe.is_none()
        && db_name.is_none()
        && let Some(ref yp) = yml_path
        && let Ok(con) = Connection::open(&db_path)
    {
        let _ = con.busy_timeout(Duration::from_secs(10));
        let stem = yp
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Ok((rn, rs, rr)) = con.query_row(
            "SELECT name, slug, runner FROM games WHERE configpath = ?1",
            params![stem],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        ) {
            if let Some(n) = rn.filter(|s| !s.is_empty()) {
                gname = n;
            }
            if let Some(s) = rs.filter(|s| !s.is_empty()) {
                orig_slug = s;
            }
            if rr.is_some() {
                db_runner = rr;
            }
        }
    }

    let cfg_out = base.join("games").join(format!("{slug}.json"));
    let prev_cfg: Map<String, Value> = fs::read(&cfg_out)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default();

    let (mut native, mut arch) = detect_binary(&exe_abs);
    let exe_low = exe_abs.to_string_lossy().to_lowercase();
    if (db_runner.as_deref() == Some("linux") || runner_opt.as_deref() == Some("linux"))
        && !exe_low.ends_with(".exe")
        && !exe_low.ends_with(".bat")
        && !exe_low.ends_with(".cmd")
        && !exe_low.ends_with(".msi")
    {
        native = true;
    }
    if native && fs::metadata(&exe_abs).is_ok_and(|m| m.permissions().mode() & 0o111 == 0) {
        println!("[split-add] WARN: {} is not executable (+x).", exe_abs.display());
    }

    let sys_dirs = ["/", "/bin", "/sbin", "/usr", "/usr/bin", "/usr/sbin", "/usr/local/bin", "/opt"];
    let abs_root_s = abs_root.to_string_lossy().into_owned();
    let in_sys_dir = sys_dirs.contains(&abs_root_s.as_str());
    let apps_dir_u = normalize_lexical(&home.join("Applications"));
    let shared_app_dir = !has_wdir
        && (in_sys_dir || abs_root == apps_dir_u || exe_low.ends_with(".appimage"));
    let g_no_ovl = g_str(&gcfg, "default_no_overlay_mode", "auto").to_lowercase();
    let no_overlay = if no_overlay_opt || in_sys_dir {
        true
    } else if force_overlay_opt {
        false
    } else if prev_cfg.contains_key("no_overlay") {
        g_bool(&prev_cfg, "no_overlay", false)
    } else if matches!(g_no_ovl.as_str(), "true" | "false") {
        g_no_ovl == "true"
    } else {
        !has_wdir && (abs_root == apps_dir_u || exe_low.ends_with(".appimage"))
    };

    let want_64 = arch == "x64";
    let (api_hits, eos_hits) = if shared_app_dir {
        (Vec::new(), Vec::new())
    } else if native {
        let ah = find_all_dlls(&abs_root, &exe_abs, "libsteam_api.so", "libsteam_api64.so");
        let ew = if arch == "ARM64" {
            "libeossdk-linuxarm64-shipping.so"
        } else {
            "libeossdk-linux-shipping.so"
        };
        let eh = find_all_dlls(&abs_root, &exe_abs, ew, "libeossdk-linux-shipping.so");
        (ah, eh)
    } else {
        let (wa, oa) = if want_64 {
            ("steam_api64.dll", "steam_api.dll")
        } else {
            ("steam_api.dll", "steam_api64.dll")
        };
        let (we, oe) = if want_64 {
            ("eossdk-win64-shipping.dll", "eossdk-win32-shipping.dll")
        } else {
            ("eossdk-win32-shipping.dll", "eossdk-win64-shipping.dll")
        };
        (
            find_all_dlls(&abs_root, &exe_abs, wa, oa),
            find_all_dlls(&abs_root, &exe_abs, we, oe),
        )
    };

    let api_first = api_hits.first().cloned();
    let api_dir = api_first.as_ref().map(|(d, _)| d.as_path());
    let api_dll = api_first.as_ref().map(|(_, f)| f.as_str());
    if appid.is_none() && !shared_app_dir {
        appid = guess_appid(&abs_root, Some(&exe_abs), api_dir);
    }
    if appid.is_none()
        && let Some(prev_aid) = prev_cfg.get("steam_appid")
    {
        appid = prev_aid.as_u64();
    }
    let is64 = if native {
        if let (Some(ad), Some(af)) = (api_dir, api_dll) {
            arch = detect_binary(&ad.join(af)).1;
        }
        arch == "x64"
    } else if let Some(af) = api_dll {
        let f64 = af.eq_ignore_ascii_case("steam_api64.dll");
        if f64 != want_64 {
            println!("[split-add] WARN: EXE 64bit={want_64} but only {af} was found.");
        }
        f64
    } else {
        want_64
    };

    let eos_first = eos_hits.first().cloned();
    let eos_dir = eos_first.as_ref().map(|(d, _)| d.as_path());
    let eos_dll = eos_first.as_ref().map(|(_, f)| f.as_str());
    let g_eos_def = g_str(&gcfg, "default_eos_mode", "auto").to_lowercase();
    if eos_mode == "auto" {
        if !eos_explicit && prev_cfg.contains_key("eos_mode") {
            eos_mode = g_str(&prev_cfg, "eos_mode", "none");
        } else if !eos_explicit && g_eos_def == "none" {
            eos_mode = "none".to_string();
        } else {
            eos_mode = if eos_dll.is_some() { "dll" } else { "none" }.to_string();
        }
    }
    if !gb_explicit {
        let g_gb_def = g_str(&gcfg, "default_goldberg_mode", "auto").to_lowercase();
        if prev_cfg.contains_key("goldberg_mode") {
            gb_mode = g_str(&prev_cfg, "goldberg_mode", "none");
        } else if g_gb_def == "none" {
            gb_mode = "none".to_string();
        } else if g_gb_def == "steamclient" {
            gb_mode = if api_dll.is_some() { "steamclient" } else { "none" }.to_string();
        } else {
            gb_mode = if api_dll.is_some() { "dll" } else { "none" }.to_string();
        }
    }
    if no_overlay && (gb_mode == "dll" || eos_mode == "dll") {
        println!(
            "[split-add] WARN: Overlay DLLs are not applied when no_overlay=True. Use --overlay or --goldberg steamclient if needed."
        );
    }
    let gb_variant = gb_variant.unwrap_or_else(|| {
        let key = if native {
            "default_goldberg_variant_linux"
        } else {
            "default_goldberg_variant_win"
        };
        let fallback = if native { "regular" } else { "experimental" };
        let mut gvd = g_str(&gcfg, key, fallback).to_lowercase();
        if !matches!(gvd.as_str(), "regular" | "experimental") {
            gvd = fallback.to_string();
        }
        prev_cfg
            .get("goldberg_variant")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or(gvd)
    });
    let mut gb_linux_dir = gb_root.join("releaselinux").join(&gb_variant);
    if !gb_linux_dir.is_dir() {
        let alt_v = if gb_variant == "regular" {
            "experimental"
        } else {
            "regular"
        };
        let alt_p = gb_root.join("releaselinux").join(alt_v);
        if alt_p.is_dir() {
            gb_linux_dir = alt_p;
        }
    }

    let r_name = db_runner
        .as_deref()
        .or(runner_opt.as_deref())
        .unwrap_or(if native { "linux" } else { "wine" });
    let mut inh_env: BTreeMap<String, String> = BTreeMap::new();
    let mut runner_wsec: Map<String, Value> = Map::new();
    for lroot in [home.join(".config/lutris"), home.join(".local/share/lutris")] {
        for (yfp, is_run) in [
            (lroot.join("system.yml"), false),
            (lroot.join(format!("runners/{r_name}.yml")), true),
        ] {
            if !yfp.is_file() {
                continue;
            }
            let lt = parse_yml_tree(&yfp);
            if let Some(le) = lt
                .get("system")
                .and_then(Value::as_object)
                .and_then(|s| s.get("env"))
                .and_then(Value::as_object)
            {
                for (ek, ev) in le {
                    let vs = match ev {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    inh_env.insert(ek.clone(), vs);
                }
            }
            if is_run && let Some(ws) = lt.get("wine").and_then(Value::as_object) {
                for (wk, wv) in ws {
                    runner_wsec.insert(wk.clone(), wv.clone());
                }
            }
        }
    }

    let skip_env = [
        "WINEPREFIX",
        "PROTONPATH",
        "MANGOHUD",
        "MANGOHUD_CONFIG",
        "ENABLE_VKBASALT",
        "PROTON_USE_WOW64",
        "PROTON_ENABLE_WAYLAND",
    ];
    let inh_skip = [
        "WINEPREFIX",
        "PROTONPATH",
        "MANGOHUD",
        "MANGOHUD_CONFIG",
        "ENABLE_VKBASALT",
        "PROTON_USE_WOW64",
        "PROTON_ENABLE_WAYLAND",
        "MESA_LOADER_DRIVER_OVERRIDE",
        "GALLIUM_DRIVER",
        "LD_PRELOAD",
        "MANGOHUD_DLSYM",
        "ENABLE_GAMESCOPE_WSI",
        "GAMEID",
    ];
    let mut env_d: Map<String, Value> = Map::new();
    let val_to_str = |v: &Value| -> String {
        match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    };
    if let Some(ge) = gcfg.get("default_env").and_then(Value::as_object) {
        for (ek, ev) in ge {
            let eks = ek.trim();
            if !eks.is_empty() && !skip_env.contains(&eks) && !eks.starts_with("STEAM_") {
                env_d.insert(eks.to_string(), Value::String(val_to_str(ev)));
            }
        }
    }
    for (ek, ev) in &inh_env {
        if !inh_skip.contains(&ek.as_str()) && !ek.starts_with("STEAM_") {
            env_d.insert(ek.clone(), Value::String(ev.clone()));
        }
    }
    if let Some(pe) = prev_cfg.get("env").and_then(Value::as_object) {
        for (ek, ev) in pe {
            if !skip_env.contains(&ek.as_str()) && !ek.starts_with("STEAM_") {
                env_d.insert(ek.clone(), Value::String(val_to_str(ev)));
            }
        }
    }
    let ssec = tree
        .get("system")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let base_env = ssec.get("env").and_then(Value::as_object);
    if let Some(be) = base_env {
        for (ek, ev) in be {
            if !skip_env.contains(&ek.as_str()) && !ek.starts_with("STEAM_") {
                env_d.insert(ek.clone(), Value::String(val_to_str(ev)));
            }
        }
    }
    let mut all_env_raw = inh_env;
    if let Some(be) = base_env {
        for (ek, ev) in be {
            all_env_raw.insert(ek.clone(), val_to_str(ev));
        }
    }
    let vk_def = g_str(&gcfg, "default_vkbasalt", "auto").to_lowercase();
    let w64_def = g_str(&gcfg, "default_wow64", "auto").to_lowercase();
    let lutris_vkbasalt = all_env_raw
        .get("ENABLE_VKBASALT")
        .map_or(if matches!(vk_def.as_str(), "true" | "false") {
            vk_def == "true"
        } else {
            true
        }, |v| v == "1");
    let lutris_wow64 = all_env_raw
        .get("PROTON_USE_WOW64")
        .map_or(if matches!(w64_def.as_str(), "true" | "false") {
            w64_def == "true"
        } else {
            true
        }, |v| v == "1");
    let game_wsec = tree
        .get("wine")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let def_proton = if gcfg.contains_key("default_proton") {
        g_str(&gcfg, "default_proton", "").trim().to_string()
    } else {
        "Proton-GE Latest".to_string()
    };
    let proton_raw = proton_opt
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            game_wsec
                .get("version")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            prev_cfg
                .get("proton")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| (!def_proton.is_empty()).then_some(def_proton.as_str()))
        .or_else(|| {
            runner_wsec
                .get("version")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Proton-GE Latest");
    let proton_ver = expand_tilde(&home, proton_raw);
    if native {
        env_d.remove("WINEDLLOVERRIDES");
    }

    let gdir = base.join("games").join(&slug);
    let ovl_root = gdir.join("overlay");
    let set_override = |env_d: &mut Map<String, Value>, key: &str, mode: &str| {
        let cur = env_d
            .get("WINEDLLOVERRIDES")
            .and_then(Value::as_str)
            .unwrap_or("");
        env_d.insert(
            "WINEDLLOVERRIDES".into(),
            Value::String(add_dll_override(cur, key, mode)),
        );
    };
    let del_override = |env_d: &mut Map<String, Value>, key: &str| {
        if let Some(cur) = env_d.get("WINEDLLOVERRIDES").and_then(Value::as_str) {
            let nv = remove_dll_override(cur, key);
            if nv.is_empty() {
                env_d.remove("WINEDLLOVERRIDES");
            } else {
                env_d.insert("WINEDLLOVERRIDES".into(), Value::String(nv));
            }
        }
    };

    if gb_mode == "dll" {
        if native {
            let targets = if api_hits.is_empty() {
                vec![(None, "libsteam_api.so".to_string())]
            } else {
                api_hits
                    .iter()
                    .map(|(d, f)| (Some(d.as_path()), f.clone()))
                    .collect()
            };
            for (h_dir, h_dll) in targets {
                let h_arch = h_dir
                    .map(|d| detect_binary(&d.join(&h_dll)).1)
                    .unwrap_or(arch);
                let mut src_so = gb_linux_dir.join(h_arch).join("libsteam_api.so");
                if !src_so.is_file() {
                    src_so = gb_linux_dir.join("x64/libsteam_api.so");
                }
                let ovl_sub = h_dir
                    .and_then(|d| d.strip_prefix(&abs_root).ok())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| rel_exe_dir.clone());
                let ovl_target = if ovl_sub.is_empty() || ovl_sub == "." {
                    ovl_root.clone()
                } else {
                    ovl_root.join(ovl_sub)
                };
                let _ = fs::create_dir_all(&ovl_target);
                if src_so.is_file() {
                    let _ = fs::copy(&src_so, ovl_target.join(&h_dll));
                } else {
                    println!("[split-add] WARN: {} not found.", src_so.display());
                }
                if let Err(e) =
                    write_steam_settings(&ovl_target.join("steam_settings"), appid, h_dir, Some(&h_dll))
                {
                    eprintln!("[split-add] WARN: steam_settings failed: {e}");
                }
            }
        } else {
            let def_dll = if is64 { "steam_api64.dll" } else { "steam_api.dll" };
            let targets = if api_hits.is_empty() {
                vec![(None, def_dll.to_string())]
            } else {
                api_hits
                    .iter()
                    .map(|(d, f)| (Some(d.as_path()), f.clone()))
                    .collect()
            };
            let mut ovr_names = BTreeSet::new();
            for (h_dir, h_dll) in targets {
                let h_64 = h_dll.eq_ignore_ascii_case("steam_api64.dll");
                let win_var = if gb_variant == "regular" && gb_root.join("regular").is_dir() {
                    "regular"
                } else {
                    "experimental"
                };
                let src_dll = gb_root
                    .join(win_var)
                    .join(if h_64 { "x64" } else { "x86" })
                    .join(&h_dll);
                let ovl_sub = h_dir
                    .and_then(|d| d.strip_prefix(&abs_root).ok())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| rel_exe_dir.clone());
                let ovl_target = if ovl_sub.is_empty() || ovl_sub == "." {
                    ovl_root.clone()
                } else {
                    ovl_root.join(ovl_sub)
                };
                let _ = fs::create_dir_all(&ovl_target);
                if src_dll.is_file() {
                    let _ = fs::copy(&src_dll, ovl_target.join(&h_dll));
                } else {
                    println!("[split-add] WARN: {} not found.", src_dll.display());
                }
                if let Err(e) =
                    write_steam_settings(&ovl_target.join("steam_settings"), appid, h_dir, Some(&h_dll))
                {
                    eprintln!("[split-add] WARN: steam_settings failed: {e}");
                }
                if let Some(stem) = h_dll.strip_suffix(".dll").or_else(|| h_dll.strip_suffix(".DLL")) {
                    ovr_names.insert(stem.to_string());
                } else {
                    ovr_names.insert(h_dll[..h_dll.len().saturating_sub(4)].to_string());
                }
            }
            for onm in ovr_names {
                set_override(&mut env_d, &onm, "n,b");
            }
        }
    } else if gb_mode == "steamclient" {
        let _ = write_steam_settings(
            &gdir.join("goldberg_data/steam_settings"),
            appid,
            api_dir,
            api_dll,
        );
        for onm in ["steam_api64", "steam_api"] {
            del_override(&mut env_d, onm);
        }
        if native {
            let sc_dir = gdir.join("goldberg_steamclient").join(arch);
            let _ = fs::create_dir_all(&sc_dir);
            let sc_src = gb_linux_dir.join(arch).join("steamclient.so");
            if sc_src.is_file() {
                let _ = fs::copy(&sc_src, sc_dir.join("steamclient.so"));
            }
        }
        for old_api in find_files_matching(&ovl_root, &|n| {
            if native {
                n.starts_with("libsteam_api") && n.ends_with(".so")
            } else {
                n.starts_with("steam_api") && n.ends_with(".dll")
            }
        }) {
            let _ = fs::remove_file(old_api);
        }
        remove_steam_settings_dirs(&ovl_root);
    } else {
        remove_steam_settings_dirs(&ovl_root);
        for old_api in find_files_matching(&ovl_root, &|n| {
            (n.starts_with("steam_api") && n.ends_with(".dll"))
                || (n.starts_with("libsteam_api") && n.ends_with(".so"))
        }) {
            let _ = fs::remove_file(old_api);
        }
        for onm in ["steam_api64", "steam_api"] {
            del_override(&mut env_d, onm);
        }
    }

    let profiles: Vec<String> = valid_profiles_opt(prev_cfg.get("profiles"))
        .or_else(|| valid_profiles_opt(gcfg.get("default_profiles")))
        .unwrap_or_else(|| {
            vec![
                "Player1".into(),
                "Player2".into(),
                "Player3".into(),
                "Player4".into(),
            ]
        });

    let mut eos_info: Option<String> = None;
    if eos_mode == "dll" {
        let def_eos = if native {
            if arch == "ARM64" {
                "libEOSSDK-LinuxArm64-Shipping.so"
            } else {
                "libEOSSDK-Linux-Shipping.so"
            }
        } else if want_64 {
            "EOSSDK-Win64-Shipping.dll"
        } else {
            "EOSSDK-Win32-Shipping.dll"
        };
        let eos_targets = if eos_hits.is_empty() {
            vec![(None, def_eos.to_string())]
        } else {
            eos_hits
                .iter()
                .map(|(d, f)| (Some(d.as_path()), f.clone()))
                .collect()
        };
        let eos_target_dll = eos_targets[0].1.clone();
        if !native
            && let Some(ed) = eos_dll
            && ed.to_lowercase().contains("win64") != want_64
        {
            println!("[split-add] WARN: EXE 64bit={want_64} but only {ed} was found.");
        }
        let mut eos_stats = Vec::new();
        let mut eos_ovr = BTreeSet::new();
        let mut ovl_eos_rels = Vec::new();
        for (e_dir, e_dll) in &eos_targets {
            let src_eos = find_nucleus_eos_dll(&gb_root, e_dll, arch, "split-add");
            let ovl_eos_rel = e_dir
                .and_then(|d| d.strip_prefix(&abs_root).ok())
                .map(|p| {
                    if p.as_os_str().is_empty() {
                        ".".to_string()
                    } else {
                        p.to_string_lossy().into_owned()
                    }
                })
                .unwrap_or_else(|| rel_exe_dir.clone());
            ovl_eos_rels.push(ovl_eos_rel.clone());
            let ovl_eos_dir = if ovl_eos_rel.is_empty() || ovl_eos_rel == "." {
                ovl_root.clone()
            } else {
                ovl_root.join(&ovl_eos_rel)
            };
            let ovl_eos_file = ovl_eos_dir.join(e_dll);
            let orig_eos_file = e_dir.map(|d| d.join(e_dll));
            if let Some(se) = src_eos {
                let matches_orig = orig_eos_file
                    .as_ref()
                    .filter(|p| p.is_file())
                    .is_some_and(|op| {
                        files_match_sha256(&se, op)
                    });
                if matches_orig {
                    eos_stats.push("matches game file (skipped)");
                    if ovl_eos_file.is_file() {
                        let _ = fs::remove_file(&ovl_eos_file);
                    }
                } else {
                    let _ = fs::create_dir_all(&ovl_eos_dir);
                    let _ = fs::copy(&se, &ovl_eos_file);
                    eos_stats.push("copied into overlay/");
                }
            } else {
                eos_stats.push("not found in nucleus/");
                println!("[split-add] WARN: {e_dll} not found in nucleus/; keeping game file.");
            }
            if !native {
                eos_ovr.insert(e_dll[..e_dll.len().saturating_sub(4)].to_string());
            }
        }
        if !native {
            for onm in eos_ovr {
                set_override(&mut env_d, &onm, "n,b");
            }
        }
        let (existing_cfg, existing_rels) = if shared_app_dir {
            (None, Vec::new())
        } else {
            find_existing_eos_cfg(&abs_root, &exe_abs, eos_dir)
        };
        let resolved_eos_appid = resolve_eos_appid(
            eos_appid_opt.as_deref(),
            existing_cfg.as_ref(),
            &extra_args,
            &gname,
            &slug,
        );
        let mut nepice_rels = Vec::new();
        for r in std::iter::once(rel_exe_dir.clone())
            .chain(ovl_eos_rels)
            .chain(existing_rels)
        {
            if !nepice_rels.contains(&r) {
                nepice_rels.push(r);
            }
        }
        for slot in 1..=4usize {
            let pname = profiles
                .get(slot - 1)
                .cloned()
                .unwrap_or_else(|| format!("Player{slot}"));
            let mut old_ep = String::new();
            let mut old_pu = String::new();
            if !reset_ids {
                for old_nf in walk_find_ci(
                    &gdir.join(format!("overlay_p{slot}")),
                    "nemirtingasepicemu.json",
                ) {
                    if let Ok(raw) = fs::read(&old_nf)
                        && let Ok(v) = serde_json::from_slice::<Value>(&raw)
                        && let Some(u) = v
                            .get("EOSEmu")
                            .and_then(Value::as_object)
                            .and_then(|e| e.get("User"))
                            .and_then(Value::as_object)
                    {
                        let ep = u.get("EpicId").and_then(Value::as_str).unwrap_or("");
                        let pu = u.get("ProductUserId").and_then(Value::as_str).unwrap_or("");
                        if !ep.is_empty() && !pu.is_empty() {
                            old_ep = ep.to_string();
                            old_pu = pu.to_string();
                            break;
                        }
                    }
                }
            }
            let epic_id = if old_ep.is_empty() {
                sha256_hex(format!("split-eos-epic:{slot}:{pname}").as_bytes())[..32].to_string()
            } else {
                old_ep
            };
            let puid = if old_pu.is_empty() {
                format!(
                    "0002{}",
                    &sha256_hex(format!("split-eos-puid:{slot}:{pname}").as_bytes())[..28]
                )
            } else {
                old_pu
            };
            let eos_cfg = make_eos_cfg(existing_cfg.as_ref(), &resolved_eos_appid, &pname, &epic_id, &puid);
            let mut payload = serde_json::to_string_pretty(&eos_cfg).unwrap_or_default();
            payload.push('\n');
            for nrel in &nepice_rels {
                let base_ovl = gdir.join(format!("overlay_p{slot}"));
                let ndir = if nrel.is_empty() || nrel == "." {
                    base_ovl.join("nepice_settings")
                } else {
                    base_ovl.join(nrel).join("nepice_settings")
                };
                let _ = write_atomic(
                    &ndir.join("NemirtingasEpicEmu.json"),
                    payload.as_bytes(),
                    0o644,
                );
            }
        }
        eos_info = Some(format!(
            "{eos_target_dll} ({}, EosAppId={resolved_eos_appid})",
            eos_stats[0]
        ));
    } else {
        for old in find_files_matching(&ovl_root, &|n| {
            (n.starts_with("eossdk-win") && n.ends_with("-shipping.dll"))
                || (n.starts_with("libeossdk-linux") && n.ends_with("-shipping.so"))
        }) {
            let _ = fs::remove_file(old);
        }
        for sl in 1..=4 {
            for old in walk_find_ci(&gdir.join(format!("overlay_p{sl}")), "nemirtingasepicemu.json")
            {
                let _ = fs::remove_file(old);
            }
        }
        for onm in ["EOSSDK-Win64-Shipping", "EOSSDK-Win32-Shipping"] {
            del_override(&mut env_d, onm);
        }
    }

    let galaxy_hits = if shared_app_dir || native {
        Vec::new()
    } else {
        let (wg, og) = if want_64 {
            ("galaxy64.dll", "galaxy.dll")
        } else {
            ("galaxy.dll", "galaxy64.dll")
        };
        find_all_dlls(&abs_root, &exe_abs, wg, og)
    };
    let galaxy_dll = galaxy_hits.first().map(|(_, f)| f.as_str());
    if galaxy_mode == "auto" {
        let g_gal_def = g_str(&gcfg, "default_galaxy_mode", "auto").to_lowercase();
        if !galaxy_explicit && prev_cfg.contains_key("galaxy_mode") {
            galaxy_mode = g_str(&prev_cfg, "galaxy_mode", "none");
        } else if !galaxy_explicit && g_gal_def == "none" {
            galaxy_mode = "none".to_string();
        } else {
            galaxy_mode = if galaxy_dll.is_some() { "dll" } else { "none" }.to_string();
        }
    }
    let mut galaxy_info = String::new();
    if galaxy_mode == "dll" && !native {
        let def_gal = if want_64 { "Galaxy64.dll" } else { "Galaxy.dll" };
        let gal_targets = if galaxy_hits.is_empty() {
            vec![(None, def_gal.to_string())]
        } else {
            galaxy_hits
                .iter()
                .map(|(d, f)| (Some(d.as_path()), f.clone()))
                .collect()
        };
        let mut gal_ovr = BTreeSet::new();
        let mut ovl_gal_rels = Vec::new();
        let mut gal_stats = Vec::new();
        for (gd, gf) in &gal_targets {
            let src_gal = find_nucleus_eos_dll(&gb_root, gf, arch, "split-add");
            let ovl_g_rel = gd
                .and_then(|d| d.strip_prefix(&abs_root).ok())
                .map(|p| {
                    if p.as_os_str().is_empty() {
                        ".".to_string()
                    } else {
                        p.to_string_lossy().into_owned()
                    }
                })
                .unwrap_or_else(|| rel_exe_dir.clone());
            ovl_gal_rels.push(ovl_g_rel.clone());
            let ovl_g_dir = if ovl_g_rel.is_empty() || ovl_g_rel == "." {
                ovl_root.clone()
            } else {
                ovl_root.join(&ovl_g_rel)
            };
            let ovl_g_file = ovl_g_dir.join(gf);
            let orig_g_file = gd.map(|d| d.join(gf));
            if let Some(sg) = src_gal {
                let matches = orig_g_file
                    .as_ref()
                    .filter(|p| p.is_file())
                    .is_some_and(|op| files_match_sha256(&sg, op));
                if matches {
                    gal_stats.push("matches game file (skipped)");
                    if ovl_g_file.is_file() {
                        let _ = fs::remove_file(&ovl_g_file);
                    }
                } else {
                    let _ = fs::create_dir_all(&ovl_g_dir);
                    let _ = fs::copy(&sg, &ovl_g_file);
                    gal_stats.push("copied into overlay/");
                }
            } else {
                gal_stats.push("not found in nucleus/");
                println!("[split-add] WARN: {gf} not found in nucleus/; keeping game file.");
            }
            gal_ovr.insert(gf[..gf.len().saturating_sub(4)].to_string());
        }
        for onm in gal_ovr {
            set_override(&mut env_d, &onm, "n,b");
        }
        let base_gal_cfg: Map<String, Value> = walk_find_ci(&abs_root, "nemirtingasgalaxyemu.json")
            .into_iter()
            .find(|p| {
                p.parent()
                    .and_then(Path::file_name)
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("ngalaxye_settings"))
            })
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        let gal_pid = galaxy_appid_opt
            .clone()
            .or_else(|| base_gal_cfg.get("productid").map(val_to_str))
            .filter(|s| !s.is_empty())
            .or_else(|| appid.map(|a| a.to_string()))
            .unwrap_or_else(|| "0".to_string());
        let mut grels = Vec::new();
        for r in std::iter::once(rel_exe_dir.clone()).chain(ovl_gal_rels) {
            if !grels.contains(&r) {
                grels.push(r);
            }
        }
        for slot in 1..=4usize {
            let pname = profiles
                .get(slot - 1)
                .cloned()
                .unwrap_or_else(|| format!("Player{slot}"));
            let h = sha256_hex(format!("split-galaxy:{slot}:{pname}").as_bytes());
            let hnum = u64::from_str_radix(&h[..12], 16).unwrap_or(0);
            let gid_int = 100_000_000_000_000u64 + (hnum % 90_000_000_000_000u64);
            let mut gce = base_gal_cfg.clone();
            gce.entry("api_version")
                .or_insert_with(|| Value::String("1.152.0".to_string()));
            gce.insert("enable_overlay".into(), Value::Bool(false));
            gce.insert("galaxyid".into(), Value::Number(gid_int.into()));
            gce.entry("language")
                .or_insert_with(|| Value::String("english".to_string()));
            gce.insert("productid".into(), Value::String(gal_pid.clone()));
            gce.insert("username".into(), Value::String(pname));
            let mut payload = serde_json::to_string_pretty(&Value::Object(gce)).unwrap_or_default();
            payload.push('\n');
            for grel in &grels {
                let base_ovl = gdir.join(format!("overlay_p{slot}"));
                let gndir = if grel.is_empty() || grel == "." {
                    base_ovl.join("ngalaxye_settings")
                } else {
                    base_ovl.join(grel).join("ngalaxye_settings")
                };
                let _ = write_atomic(
                    &gndir.join("NemirtingasGalaxyEmu.json"),
                    payload.as_bytes(),
                    0o644,
                );
            }
        }
        galaxy_info = format!("{} ({}, ProductId={gal_pid})", gal_targets[0].1, gal_stats[0]);
    } else if galaxy_mode == "none" {
        for old in find_files_matching(&ovl_root, &|n| n.starts_with("galaxy") && n.ends_with(".dll"))
        {
            let _ = fs::remove_file(old);
        }
        for sl in 1..=4 {
            for old in walk_find_ci(
                &gdir.join(format!("overlay_p{sl}")),
                "nemirtingasgalaxyemu.json",
            ) {
                let _ = fs::remove_file(old);
            }
        }
        for onm in ["Galaxy64", "Galaxy"] {
            del_override(&mut env_d, onm);
        }
    }

    let mut proxy_info = String::new();
    let iso_emu_active = gb_mode == "steamclient"
        || ((gb_mode == "dll" || eos_mode == "dll" || galaxy_mode == "dll") && !no_overlay);
    if !native && !shared_app_dir && iso_emu_active {
        let (px_b, px_d) = detect_proxy_overrides(&abs_root, &exe_abs, api_dir);
        for onm in &px_b {
            set_override(&mut env_d, onm, "b");
        }
        for onm in &px_d {
            set_override(&mut env_d, onm, "d");
        }
        if !px_b.is_empty() || !px_d.is_empty() {
            let mut parts: Vec<String> = px_b.iter().map(|x| format!("{x}=b")).collect();
            parts.extend(px_d.iter().map(|x| format!("{x}=d")));
            proxy_info = parts.join(", ");
        }
    }

    let prev_args = g_str(&prev_cfg, "args", "");
    if !extra_args.is_empty() && !prev_args.is_empty() && extra_args != prev_args {
        println!("[split-add] WARN: Lutris args ({extra_args}) override previous args ({prev_args}).");
    }
    let g_net_def = g_str(&gcfg, "default_netns_mode", "auto").to_lowercase();
    let eff_netns = if let Some(n) = netns_opt {
        n
    } else if prev_cfg.contains_key("netns") {
        g_bool(&prev_cfg, "netns", false)
    } else if matches!(g_net_def.as_str(), "true" | "false") {
        g_net_def == "true"
    } else {
        gb_mode != "none" || eos_mode != "none" || galaxy_mode != "none"
    };
    let do_reg = if let Some(r) = reg_opt {
        r
    } else if prev_cfg.contains_key("no_register") {
        !g_bool(&prev_cfg, "no_register", false)
    } else {
        g_bool(&gcfg, "default_auto_register", true)
    };
    if !eff_netns && gb_mode != "none" {
        println!("[split-add] WARN: netns=False with Goldberg enabled; disable_lan_only=1 may allow external traffic.");
    }

    let mut cfg = prev_cfg.clone();
    cfg.insert("name".into(), Value::String(gname.clone()));
    cfg.insert("lutris_slug".into(), Value::String(orig_slug));
    cfg.insert("native".into(), Value::Bool(native));
    cfg.insert("arch".into(), Value::String(arch.to_string()));
    cfg.insert("no_overlay".into(), Value::Bool(no_overlay));
    cfg.insert("exe".into(), Value::String(rel_exe));
    cfg.insert("gameroot".into(), Value::String(abs_root_s));
    cfg.insert(
        "seed_prefix".into(),
        Value::String(if native { String::new() } else { seed_pfx }),
    );
    cfg.insert(
        "proton".into(),
        Value::String(if native { String::new() } else { proton_ver }),
    );
    cfg.insert(
        "players".into(),
        Value::Number(
            players
                .unwrap_or_else(|| {
                    g_int(
                        &prev_cfg,
                        "players",
                        g_int(&gcfg, "default_players", 2, 1, 4),
                        1,
                        4,
                    )
                })
                .into(),
        ),
    );
    cfg.insert(
        "profiles".into(),
        Value::Array(profiles.into_iter().map(Value::String).collect()),
    );
    cfg.insert(
        "vertical_2p".into(),
        Value::Bool(vert.unwrap_or_else(|| {
            g_bool(
                &prev_cfg,
                "vertical_2p",
                g_bool(&gcfg, "default_vertical_2p", true),
            )
        })),
    );
    cfg.insert(
        "single_monitor_split".into(),
        Value::Bool(g_bool(
            &prev_cfg,
            "single_monitor_split",
            g_bool(&gcfg, "default_single_monitor_split", false),
        )),
    );
    cfg.insert(
        "force_16_9".into(),
        Value::Bool(g_bool(
            &prev_cfg,
            "force_16_9",
            g_bool(&gcfg, "default_force_16_9", false),
        )),
    );
    cfg.insert(
        "render_w".into(),
        Value::Number(
            g_int(
                &prev_cfg,
                "render_w",
                g_int(&gcfg, "default_render_w", 1280, 320, 7680),
                320,
                7680,
            )
            .into(),
        ),
    );
    cfg.insert(
        "render_h".into(),
        Value::Number(
            g_int(
                &prev_cfg,
                "render_h",
                g_int(&gcfg, "default_render_h", 720, 240, 4320),
                240,
                4320,
            )
            .into(),
        ),
    );
    cfg.insert(
        "lowres_600p".into(),
        Value::Bool(lowres.unwrap_or_else(|| {
            g_bool(
                &prev_cfg,
                "lowres_600p",
                g_bool(&gcfg, "default_lowres_600p", false),
            )
        })),
    );
    cfg.insert(
        "stretch_wide".into(),
        Value::Bool(g_bool(
            &prev_cfg,
            "stretch_wide",
            g_bool(&gcfg, "default_stretch_wide", false),
        )),
    );
    cfg.insert(
        "wow64".into(),
        Value::Bool(if native {
            false
        } else if prev_cfg.contains_key("wow64") {
            g_bool(&prev_cfg, "wow64", lutris_wow64)
        } else {
            lutris_wow64
        }),
    );
    cfg.insert(
        "sony_xinput".into(),
        Value::Bool(if native {
            false
        } else {
            g_bool(
                &prev_cfg,
                "sony_xinput",
                g_bool(&gcfg, "default_sony_xinput", true),
            )
        }),
    );
    cfg.insert(
        "grab_cursor".into(),
        Value::Bool(g_bool(
            &prev_cfg,
            "grab_cursor",
            g_bool(&gcfg, "default_grab_cursor", false),
        )),
    );
    let pbs = g_float(
        &prev_cfg,
        "pause_between_starts",
        g_float(&gcfg, "default_pause_between_starts", 1.0, 0.0, 15.0),
        0.0,
        15.0,
    );
    if let Some(num) = serde_json::Number::from_f64(pbs) {
        cfg.insert("pause_between_starts".into(), Value::Number(num));
    }
    cfg.insert(
        "isolate_tmp".into(),
        Value::Bool(g_bool(
            &prev_cfg,
            "isolate_tmp",
            g_bool(&gcfg, "default_isolate_tmp", false),
        )),
    );
    cfg.insert(
        "isolate_dbus".into(),
        Value::Bool(iso_dbus_opt.unwrap_or_else(|| {
            g_bool(
                &prev_cfg,
                "isolate_dbus",
                g_bool(&gcfg, "default_isolate_dbus", false),
            )
        })),
    );
    cfg.insert(
        "expose_wayland".into(),
        Value::Bool(exp_wl_opt.unwrap_or_else(|| {
            g_bool(
                &prev_cfg,
                "expose_wayland",
                g_bool(&gcfg, "default_expose_wayland", false),
            )
        })),
    );
    cfg.insert(
        "isolate_dev".into(),
        Value::Bool(g_bool(
            &prev_cfg,
            "isolate_dev",
            g_bool(&gcfg, "default_isolate_dev", false),
        )),
    );
    cfg.insert("netns".into(), Value::Bool(eff_netns));
    cfg.insert(
        "fps_limit".into(),
        Value::Number(
            g_int(
                &prev_cfg,
                "fps_limit",
                g_int(&gcfg, "default_fps_limit", 60, 0, 360),
                0,
                360,
            )
            .into(),
        ),
    );
    cfg.insert(
        "vkbasalt".into(),
        Value::Bool(if prev_cfg.contains_key("vkbasalt") {
            g_bool(&prev_cfg, "vkbasalt", lutris_vkbasalt)
        } else {
            lutris_vkbasalt
        }),
    );
    cfg.insert(
        "mangohud_af".into(),
        Value::Number(
            g_int(
                &prev_cfg,
                "mangohud_af",
                g_int(&gcfg, "default_mangohud_af", 16, 0, 16),
                0,
                16,
            )
            .into(),
        ),
    );
    cfg.insert(
        "steam_appid".into(),
        appid.map_or(Value::Null, |a| Value::Number(a.into())),
    );
    cfg.insert("goldberg_mode".into(), Value::String(gb_mode.clone()));
    cfg.insert("eos_mode".into(), Value::String(eos_mode.clone()));
    cfg.insert("galaxy_mode".into(), Value::String(galaxy_mode.clone()));
    cfg.insert("no_register".into(), Value::Bool(!do_reg));
    cfg.insert(
        "goldberg_win_dir".into(),
        Value::String(
            gb_root
                .join("steamclient_experimental")
                .to_string_lossy()
                .into_owned(),
        ),
    );
    cfg.insert(
        "goldberg_linux_dir".into(),
        Value::String(gb_linux_dir.to_string_lossy().into_owned()),
    );
    cfg.insert("goldberg_variant".into(), Value::String(gb_variant));
    let srt_val = if let Some(ref s) = srt_opt {
        if matches!(
            s.as_str(),
            "auto" | "none" | "scout" | "soldier" | "sniper" | "4"
        ) {
            s.clone()
        } else {
            "auto".to_string()
        }
    } else if native {
        let cand = prev_cfg
            .get("steam_runtime")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                gcfg.get("default_steam_runtime")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("auto");
        cand.to_lowercase()
    } else {
        "none".to_string()
    };
    cfg.insert("steam_runtime".into(), Value::String(srt_val.clone()));
    cfg.insert(
        "args".into(),
        Value::String(if extra_args.is_empty() {
            prev_args
        } else {
            extra_args
        }),
    );
    cfg.insert("env".into(), Value::Object(env_d));

    let eff_scaler = prev_cfg
        .get("scaler")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            gcfg.get("default_scaler")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .map(str::trim)
        .unwrap_or("");
    if !eff_scaler.is_empty() {
        cfg.insert("scaler".into(), Value::String(eff_scaler.to_string()));
    }
    if let Some(hv) = prev_cfg.get("hidraw") {
        cfg.insert("hidraw".into(), hv.clone());
    } else {
        let dh = g_str(&gcfg, "default_hidraw", "auto").to_lowercase();
        if matches!(dh.as_str(), "true" | "false") {
            cfg.insert("hidraw".into(), Value::Bool(dh == "true"));
        }
    }
    for (dk, gk) in [
        ("net_backend", "default_net_backend"),
        ("layout_mode", "default_layout_mode"),
        ("wm_backend", "default_wm_backend"),
        ("border_color", "default_border_color"),
    ] {
        let dv = g_str(&gcfg, gk, "").trim().to_string();
        if !prev_cfg.contains_key(dk) && !dv.is_empty() && dv != "auto" {
            cfg.insert(dk.into(), Value::String(dv));
        }
    }
    let def_div = g_int(&gcfg, "default_divider_px", 0, 0, 16);
    if !prev_cfg.contains_key("divider_px") && def_div > 0 {
        cfg.insert("divider_px".into(), Value::Number(def_div.into()));
    }
    for (bk, gk) in [
        ("hide_panels", "default_hide_panels"),
        ("black_backdrop", "default_black_backdrop"),
    ] {
        if !prev_cfg.contains_key(bk) && g_bool(&gcfg, gk, false) {
            cfg.insert(bk.into(), Value::Bool(true));
        }
    }
    if !prev_cfg.contains_key("cpu_affinity")
        && g_str(&gcfg, "default_cpu_affinity", "") == "auto"
    {
        cfg.insert("cpu_affinity".into(), Value::String("auto".to_string()));
    }
    if !prev_cfg.contains_key("exit_chord")
        && matches!(gcfg.get("default_exit_chord"), Some(Value::Bool(false)))
    {
        cfg.insert("exit_chord".into(), Value::Bool(false));
    }

    let mut out_json = match serde_json::to_string_pretty(&Value::Object(cfg)) {
        Ok(s) => s,
        Err(e) => {
            println!("ERROR: JSON serialize failed: {e}");
            return 1;
        }
    };
    out_json.push('\n');
    if let Err(e) = write_atomic(&cfg_out, out_json.as_bytes(), 0o644) {
        println!("ERROR: Could not write {}: {e}", cfg_out.display());
        return 1;
    }

    let appid_disp = appid.map_or_else(|| "None".to_string(), |a| a.to_string());
    println!(
        "[split-add] {gname} -> {} (native={native}, arch={arch}, AppID={appid_disp}, Goldberg={gb_mode}, EOS={eos_mode}, SteamRT={srt_val})",
        cfg_out.display()
    );
    if let Some(ei) = eos_info {
        println!("  EOS: {ei}");
    }
    if !galaxy_info.is_empty() {
        println!("  Galaxy: {galaxy_info}");
    }
    if !proxy_info.is_empty() {
        println!("  Proxy loaders disabled (isolated LAN mode): {proxy_info}");
    }
    if do_reg
        && let Err(e) = register_game(&slug, false)
    {
        eprintln!("{e}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dll_overrides_and_dlllist_parser() {
        assert_eq!(add_dll_override("", "steam_api64", "n,b"), "steam_api64=n,b");
        assert_eq!(
            add_dll_override("d3d11=n,b;steam_api64=b", "steam_api64", "n,b"),
            "d3d11=n,b;steam_api64=n,b"
        );
        assert_eq!(
            remove_dll_override("steam_api64,EOSSDK-Win64-Shipping=n,b", "steam_api64"),
            "EOSSDK-Win64-Shipping=n,b"
        );
        assert_eq!(
            parse_dlllist_entry("\"sub\\OnlineFix64.dll\" # comment"),
            Some("OnlineFix64".to_string())
        );
        assert_eq!(parse_dlllist_entry("# disabled.dll"), None);
        assert_eq!(parse_dlllist_entry("bad.exe"), None);
    }

    #[test]
    fn extracts_steam_interfaces_and_parses_yaml() {
        let dir = tempfile::tempdir().expect("td");
        let bin = dir.path().join("libsteam_api.so");
        fs::write(
            &bin,
            b"\x00SteamUser021\x00SteamNetworkingSockets012\x00STEAMUTILS_INTERFACE_VERSION010\x00noise\x00",
        )
        .unwrap();
        let ifaces = extract_steam_interfaces(&bin);
        assert_eq!(
            ifaces,
            vec![
                "STEAMUTILS_INTERFACE_VERSION010",
                "SteamNetworkingSockets012",
                "SteamUser021"
            ]
        );

        let yml = parse_yml_fallback("game:\n  exe: /tmp/a\n  args: '-lan'\nsystem:\n  disable_runtime: true\n");
        assert_eq!(yml["game"]["exe"], "/tmp/a");
        assert_eq!(yml["game"]["args"], "-lan");
        assert_eq!(yml["system"]["disable_runtime"], "true");

        let yml_nested = parse_yml_fallback("game:\n  sub:\n    nested: value\n  sub: scalar\n  sub2:\n    k: v\n");
        assert_eq!(yml_nested["game"]["sub"], "scalar");
        assert_eq!(yml_nested["game"]["sub2"]["k"], "v");

        let yml_scalar_to_nested =
            parse_yml_fallback("game:\n  sub: scalar\n  bare continuation\n  sub:\n    nested: value\n");
        assert_eq!(yml_scalar_to_nested["game"]["sub"]["nested"], "value");
    }

    #[test]
    fn detects_elf64_and_pe64_headers() {
        let dir = tempfile::tempdir().expect("td");
        let elf = dir.path().join("demo");
        let mut eb = vec![0u8; 64];
        eb[..4].copy_from_slice(b"\x7fELF");
        eb[4] = 2; // 64-bit
        eb[5] = 1; // little endian
        eb[18..20].copy_from_slice(&0x3Eu16.to_le_bytes()); // x86_64
        fs::write(&elf, eb).unwrap();
        assert_eq!(detect_binary(&elf), (true, "x64"));

        let pe = dir.path().join("demo.exe");
        let mut pb = vec![0u8; 160];
        pb[..2].copy_from_slice(b"MZ");
        pb[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pb[0x80..0x84].copy_from_slice(b"PE\0\0");
        pb[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        fs::write(&pe, pb).unwrap();
        assert_eq!(detect_binary(&pe), (false, "x64"));
    }

    #[test]
    fn g_bool_and_single_segment_validation() {
        let mut m = Map::new();
        m.insert("f1".into(), Value::String("false".into()));
        m.insert("f2".into(), Value::String("0".into()));
        m.insert("f3".into(), Value::String("no".into()));
        m.insert("t1".into(), Value::String("true".into()));
        assert!(!g_bool(&m, "f1", true));
        assert!(!g_bool(&m, "f2", true));
        assert!(!g_bool(&m, "f3", true));
        assert!(g_bool(&m, "t1", false));
        assert!(is_single_path_segment("My Game"));
        assert!(!is_single_path_segment("../evil"));
        assert!(!is_single_path_segment("a/b"));
        assert!(!is_single_path_segment(".."));
        assert!(valid_add_goldberg_mode("dll"));
        assert!(valid_add_goldberg_mode("steamclient"));
        assert!(!valid_add_goldberg_mode("bogus"));
        assert_eq!(cli_main(&[]), 1);
        assert_eq!(cli_main(&["-h".into()]), 0);
        assert_eq!(cli_main(&["--help".into()]), 0);
        assert_eq!(cli_main(&["demo".into(), "--unknown-flag".into()]), 1);
        assert_eq!(cli_main(&["demo".into(), "--goldberg=bogus".into()]), 1);
    }
}
