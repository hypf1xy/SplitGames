//! Add/update a SplitGames entry as a Non-Steam shortcut in Steam's binary shortcuts.vdf.

use crate::atomic::unix_timestamp;
use crate::register::shlex_quote;
use crate::sysutil::{base_dir, home_dir, resolve_persistent_tool, valid_slug, write_atomic};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TYPE_MAP: u8 = 0x00;
const TYPE_STR: u8 = 0x01;
const TYPE_INT: u8 = 0x02;
const TYPE_END: u8 = 0x08;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VdfVal {
    Map(Vec<(String, VdfVal)>),
    Str(String),
    Int(u32),
}

impl VdfVal {
    fn as_map_mut(&mut self) -> Option<&mut Vec<(String, VdfVal)>> {
        match self {
            Self::Map(m) => Some(m),
            _ => None,
        }
    }
    fn get_str(&self, key: &str) -> Option<&str> {
        let Self::Map(entries) = self else {
            return None;
        };
        entries.iter().find_map(|(k, v)| match v {
            Self::Str(s) if k == key => Some(s.as_str()),
            _ => None,
        })
    }
}

fn read_cstr(buf: &[u8], pos: &mut usize) -> Result<String, String> {
    let slice = buf
        .get(*pos..)
        .ok_or_else(|| "Unexpected EOF in shortcuts.vdf".to_string())?;
    let rel_end = slice
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| "Unterminated string in shortcuts.vdf".to_string())?;
    let s = String::from_utf8_lossy(&slice[..rel_end]).into_owned();
    *pos += rel_end + 1;
    Ok(s)
}

const MAX_VDF_DEPTH: usize = 64;

fn read_map(buf: &[u8], pos: &mut usize, depth: usize) -> Result<Vec<(String, VdfVal)>, String> {
    if depth > MAX_VDF_DEPTH {
        return Err("Binary VDF nesting depth exceeded".to_string());
    }
    let mut out = Vec::new();
    while *pos < buf.len() {
        let tag = buf[*pos];
        *pos += 1;
        if tag == TYPE_END {
            return Ok(out);
        }
        let key = read_cstr(buf, pos)?;
        let val = match tag {
            TYPE_MAP => VdfVal::Map(read_map(buf, pos, depth + 1)?),
            TYPE_STR => VdfVal::Str(read_cstr(buf, pos)?),
            TYPE_INT => {
                let end = *pos + 4;
                let Some(slice) = buf.get(*pos..end) else {
                    return Err("Truncated uint32 in shortcuts.vdf".to_string());
                };
                let arr: [u8; 4] = slice
                    .try_into()
                    .map_err(|_| "Truncated uint32 in shortcuts.vdf".to_string())?;
                *pos = end;
                VdfVal::Int(u32::from_le_bytes(arr))
            }
            other => return Err(format!("Unsupported binary VDF tag: {other:#x}")),
        };
        out.push((key, val));
    }
    Err("Unexpected EOF in shortcuts.vdf".to_string())
}

pub fn load_binary_vdf(path: &Path) -> Result<Vec<(String, VdfVal)>, String> {
    if !path.is_file() || fs::metadata(path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Ok(vec![("shortcuts".to_string(), VdfVal::Map(Vec::new()))]);
    }
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    let mut pos = 0usize;
    let mut root = read_map(&raw, &mut pos, 0)?;
    if !root
        .iter()
        .any(|(k, v)| k == "shortcuts" && matches!(v, VdfVal::Map(_)))
    {
        root.retain(|(k, _)| k != "shortcuts");
        root.push(("shortcuts".to_string(), VdfVal::Map(Vec::new())));
    }
    Ok(root)
}

fn encode_map(entries: &[(String, VdfVal)], out: &mut Vec<u8>, depth: usize) -> Result<(), String> {
    if depth > MAX_VDF_DEPTH {
        return Err("Binary VDF nesting depth exceeded".to_string());
    }
    for (k, v) in entries {
        if k.contains('\0') {
            return Err("NUL byte in VDF key".to_string());
        }
        match v {
            VdfVal::Map(sub) => {
                out.push(TYPE_MAP);
                out.extend_from_slice(k.as_bytes());
                out.push(0);
                encode_map(sub, out, depth + 1)?;
                out.push(TYPE_END);
            }
            VdfVal::Int(n) => {
                out.push(TYPE_INT);
                out.extend_from_slice(k.as_bytes());
                out.push(0);
                out.extend_from_slice(&n.to_le_bytes());
            }
            VdfVal::Str(s) => {
                if s.contains('\0') {
                    return Err("NUL byte in VDF string value".to_string());
                }
                out.push(TYPE_STR);
                out.extend_from_slice(k.as_bytes());
                out.push(0);
                out.extend_from_slice(s.as_bytes());
                out.push(0);
            }
        }
    }
    Ok(())
}

pub fn save_binary_vdf(path: &Path, root: &[(String, VdfVal)]) -> Result<(), String> {
    let mut raw = Vec::new();
    encode_map(root, &mut raw, 0)?;
    raw.push(TYPE_END);
    if path.is_file() {
        let bak = PathBuf::from(format!("{}.bak.{}", path.display(), unix_timestamp()));
        let _ = fs::copy(path, bak);
    }
    write_atomic(path, &raw, 0o644).map_err(|e| e.to_string())
}

pub fn compute_shortcut_appid(exe_quoted: &str, title: &str) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(exe_quoted.as_bytes());
    h.update(title.as_bytes());
    h.finalize() | 0x8000_0000
}

pub fn upsert_shortcut(
    vdf_path: &Path,
    slug: &str,
    title: &str,
    run_bin: &Path,
    icon: &str,
) -> Result<(String, u32), String> {
    let mut root = load_binary_vdf(vdf_path)?;
    let exe_q = format!("\"{}\"", run_bin.display());
    let start_dir = run_bin
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let start_q = format!("\"{start_dir}\"");
    let launch_opts = format!("{} --wait", shlex_quote(slug));
    let appid = compute_shortcut_appid(&exe_q, title);

    let entry = VdfVal::Map(vec![
        ("appid".into(), VdfVal::Int(appid)),
        ("AppName".into(), VdfVal::Str(title.to_string())),
        ("Exe".into(), VdfVal::Str(exe_q.clone())),
        ("StartDir".into(), VdfVal::Str(start_q)),
        ("icon".into(), VdfVal::Str(icon.to_string())),
        ("ShortcutPath".into(), VdfVal::Str(String::new())),
        ("LaunchOptions".into(), VdfVal::Str(launch_opts.clone())),
        ("IsHidden".into(), VdfVal::Int(0)),
        ("AllowDesktopConfig".into(), VdfVal::Int(1)),
        ("AllowOverlay".into(), VdfVal::Int(1)),
        ("OpenVR".into(), VdfVal::Int(0)),
        ("Devkit".into(), VdfVal::Int(0)),
        ("DevkitGameID".into(), VdfVal::Str(String::new())),
        ("DevkitOverrideAppID".into(), VdfVal::Int(0)),
        ("LastPlayTime".into(), VdfVal::Int(0)),
        ("FlatpakAppID".into(), VdfVal::Str(String::new())),
        (
            "tags".into(),
            VdfVal::Map(vec![("0".into(), VdfVal::Str("SplitGames".into()))]),
        ),
    ]);

    let sc = root
        .iter_mut()
        .find_map(|(k, v)| (k == "shortcuts").then_some(v))
        .and_then(VdfVal::as_map_mut)
        .ok_or_else(|| "Missing shortcuts map".to_string())?;

    let existing_pos = sc.iter().position(|(_, v)| {
        v.get_str("Exe") == Some(exe_q.as_str())
            && v.get_str("LaunchOptions") == Some(launch_opts.as_str())
    });

    let target_key = if let Some(idx) = existing_pos {
        let key = sc[idx].0.clone();
        sc[idx].1 = entry;
        key
    } else {
        let max_num = sc
            .iter()
            .filter_map(|(k, _)| k.parse::<u64>().ok())
            .max();
        let next_key = max_num.map_or(0, |m| m + 1).to_string();
        sc.push((next_key.clone(), entry));
        next_key
    };

    save_binary_vdf(vdf_path, &root)?;
    Ok((target_key, appid))
}

fn find_shortcut_files(home: &Path) -> Vec<PathBuf> {
    let ud_roots = [
        home.join(".local/share/Steam/userdata"),
        home.join(".steam/steam/userdata"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/userdata"),
    ];
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for root in &ud_roots {
        if !root.is_dir() {
            continue;
        }
        let mut uids: Vec<PathBuf> = fs::read_dir(root)
            .ok()
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        uids.sort();
        for udir in uids {
            let cand = udir.join("config/shortcuts.vdf");
            if cand.is_file() {
                let rp = fs::canonicalize(&cand).unwrap_or_else(|_| cand.clone());
                if seen.insert(rp) {
                    found.push(cand);
                }
            }
        }
    }
    if found.is_empty() {
        for root in [
            home.join(".local/share/Steam/userdata"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/userdata"),
        ] {
            if !root.is_dir() {
                continue;
            }
            let mut uids: Vec<PathBuf> = fs::read_dir(&root)
                .ok()
                .map(|rd| rd.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            uids.sort();
            for udir in uids {
                let uid = udir.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !uid.is_empty() && uid != "0" && uid.bytes().all(|b| b.is_ascii_digit()) {
                    let cand = udir.join("config/shortcuts.vdf");
                    let rp = fs::canonicalize(&cand).unwrap_or_else(|_| cand.clone());
                    if seen.insert(rp) {
                        found.push(cand);
                    }
                }
            }
        }
    }
    found
}

fn find_icon(home: &Path, slug: &str, cfg: &Value) -> String {
    let mut slugs = vec![slug.to_string()];
    if let Some(ls) = cfg.get("lutris_slug").and_then(Value::as_str)
        && !ls.is_empty()
        && ls != slug
    {
        slugs.push(ls.to_string());
    }
    for isg in slugs {
        let hicolor = home.join(".local/share/icons/hicolor");
        let mut hits = Vec::new();
        let pref = format!("lutris_{isg}.");
        if let Ok(rd) = fs::read_dir(&hicolor) {
            for e in rd.flatten() {
                if let Ok(ard) = fs::read_dir(e.path().join("apps")) {
                    for f in ard.flatten() {
                        if f.file_name().to_string_lossy().starts_with(&pref) {
                            hits.push(f.path());
                        }
                    }
                }
            }
        }
        if !hits.is_empty() {
            hits.sort();
            if let Some(hit) = hits.pop() {
                return hit.to_string_lossy().into_owned();
            }
        }
        let licons = home.join(".local/share/lutris/icons");
        let pref2 = format!("{isg}.");
        let mut lhits = Vec::new();
        if let Ok(rd) = fs::read_dir(&licons) {
            for f in rd.flatten() {
                if f.file_name().to_string_lossy().starts_with(&pref2) {
                    lhits.push(f.path());
                }
            }
        }
        if !lhits.is_empty() {
            lhits.sort();
            if let Some(hit) = lhits.pop() {
                return hit.to_string_lossy().into_owned();
            }
        }
    }
    if let Some(aid) = cfg.get("steam_appid").and_then(Value::as_u64) {
        for sr in [".local/share/Steam", ".steam/steam", ".steam/root"] {
            let root = home.join(sr);
            for rel in [
                format!("appcache/librarycache/{aid}_icon.jpg"),
                format!("appcache/librarycache/{aid}_library_600x900.jpg"),
                format!("appcache/librarycache/{aid}/library_600x900.jpg"),
            ] {
                let cp = root.join(rel);
                if cp.is_file() {
                    return cp.to_string_lossy().into_owned();
                }
            }
        }
    }
    String::new()
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: split-steam-shortcut <game-slug> [--force] [--vdf <path>]");
        return if !args.is_empty() && matches!(args[0].as_str(), "-h" | "--help") {
            0
        } else {
            1
        };
    }
    let slug = &args[0];
    if !valid_slug(slug) {
        println!("ERROR: Invalid game slug: {slug}");
        return 1;
    }
    let force = args.iter().any(|a| a == "--force");
    let home = home_dir();
    let vdf_ovr = if let Some(idx) = args.iter().position(|a| a == "--vdf") {
        let Some(val) = args.get(idx + 1) else {
            println!("ERROR: --vdf requires a file path");
            return 1;
        };
        let p = if let Some(rest) = val.strip_prefix("~/") {
            home.join(rest)
        } else {
            PathBuf::from(val)
        };
        Some(p)
    } else {
        None
    };

    if !force
        && vdf_ovr.is_none()
        && Command::new("pgrep")
            .args(["-x", "steam"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        println!("ERROR: Close Steam before editing shortcuts.vdf (or pass --force).");
        return 1;
    }

    let cfg_p = base_dir().join("games").join(format!("{slug}.json"));
    if !cfg_p.is_file() {
        println!("ERROR: {} not found.", cfg_p.display());
        return 1;
    }
    let Ok(raw) = fs::read(&cfg_p) else { return 1 };
    let Ok(cfg) = serde_json::from_slice::<Value>(&raw) else {
        return 1;
    };
    let gname = cfg.get("name").and_then(Value::as_str).unwrap_or(slug);
    let title = format!("{gname} (Split-Screen)");
    let run_bin = resolve_persistent_tool("split-run");
    let targets = match vdf_ovr {
        Some(p) => vec![p],
        None => find_shortcut_files(&home),
    };
    if targets.is_empty() {
        println!("ERROR: No Steam userdata shortcuts.vdf found.");
        return 1;
    }
    let icon = find_icon(&home, slug, &cfg);
    for vp in targets {
        match upsert_shortcut(&vp, slug, &title, &run_bin, &icon) {
            Ok((key, aid)) => {
                println!(
                    "[split-steam-shortcut] Added/updated '{title}' (idx={key}, appid={aid}) -> {}",
                    vp.display()
                );
            }
            Err(e) => {
                println!("ERROR: {e}");
                return 1;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_vdf_round_trip_and_unknown_tag() {
        let dir = tempfile::tempdir().expect("td");
        let vp = dir.path().join("shortcuts.vdf");
        let (k1, id1) = upsert_shortcut(
            &vp,
            "dead-island-2",
            "Dead Island 2 (Split-Screen)",
            Path::new("/home/u/.local/bin/split-run"),
            "",
        )
        .expect("first upsert");
        assert_eq!(k1, "0");
        assert_ne!(id1 & 0x8000_0000, 0);

        let (k2, id2) = upsert_shortcut(
            &vp,
            "dead-island-2",
            "Dead Island 2 (Split-Screen)",
            Path::new("/home/u/.local/bin/split-run"),
            "/tmp/icon.png",
        )
        .expect("second upsert");
        assert_eq!(k2, "0");
        assert_eq!(id2, id1);

        let parsed = load_binary_vdf(&vp).expect("reload");
        let sc = match &parsed[0].1 {
            VdfVal::Map(m) => m,
            _ => panic!("expected map"),
        };
        assert_eq!(sc.len(), 1);
        assert_eq!(sc[0].1.get_str("icon"), Some("/tmp/icon.png"));

        let bad = dir.path().join("bad.vdf");
        fs::write(&bad, [0x7Fu8, b'x', 0x00, 0x08]).unwrap();
        assert!(load_binary_vdf(&bad).is_err());

        let trunc_int = dir.path().join("trunc_int.vdf");
        fs::write(&trunc_int, [TYPE_INT, b'a', 0x00, 0x01, 0x02]).unwrap();
        assert!(load_binary_vdf(&trunc_int).is_err());
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    fn vdf_val_strategy() -> impl Strategy<Value = VdfVal> {
        let leaf = prop_oneof![
            "[^\0]{0,24}".prop_map(VdfVal::Str),
            any::<u32>().prop_map(VdfVal::Int),
        ];
        leaf.prop_recursive(2, 16, 4, |inner| {
            prop::collection::vec(("[^\0]{0,16}", inner), 0..4).prop_map(VdfVal::Map)
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn binary_vdf_round_trips_nested_maps(
            entries in prop::collection::vec(("[^\0]{0,16}", vdf_val_strategy()), 0..6),
        ) {
            let mut buf = Vec::new();
            encode_map(&entries, &mut buf, 0).expect("encode valid VDF map");
            buf.push(TYPE_END);
            let mut pos = 0usize;
            let decoded = read_map(&buf, &mut pos, 0).expect("decode valid VDF map");
            prop_assert_eq!(pos, buf.len());
            prop_assert_eq!(decoded, entries);
        }

        #[test]
        fn read_map_never_panics_on_arbitrary_bytes(
            data in prop::collection::vec(any::<u8>(), 0..256),
        ) {
            let mut pos = 0usize;
            let _ = read_map(&data, &mut pos, 0);
        }
    }

    #[test]
    fn binary_vdf_rejects_excessive_nesting_depth() {
        let mut raw = Vec::new();
        for _ in 0..=MAX_VDF_DEPTH + 2 {
            raw.extend_from_slice(&[TYPE_MAP, b'a', 0]);
        }
        let mut pos = 0usize;
        assert!(read_map(&raw, &mut pos, 0).is_err());
    }
}
