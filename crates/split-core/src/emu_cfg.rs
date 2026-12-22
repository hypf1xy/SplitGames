//! Read and safely edit per-game EOS, GOG Galaxy, and Goldberg overlay configuration.

use crate::atomic::unix_timestamp;
use crate::sysutil::{base_dir, valid_slug, write_atomic};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IniEntry {
    Kv(String, String),
    Raw(String),
}

/// Minimal ordered INI model preserving comments, blank lines, preamble lines, and key order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct OrderedIni {
    pub(crate) preamble: Vec<IniEntry>,
    pub(crate) sections: Vec<(String, Vec<IniEntry>)>,
}

impl OrderedIni {
    pub(crate) fn parse(text: &str) -> Self {
        let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut preamble: Vec<IniEntry> = Vec::new();
        let mut sections: Vec<(String, Vec<IniEntry>)> = Vec::new();
        let mut cur_idx: Option<usize> = None;

        for raw in stripped.lines() {
            let st = raw.trim();
            if st.is_empty() || st.starts_with('#') || st.starts_with(';') {
                let entry = IniEntry::Raw(raw.to_string());
                if let Some(idx) = cur_idx {
                    sections[idx].1.push(entry);
                } else {
                    preamble.push(entry);
                }
                continue;
            }
            if st.starts_with('[') && st.ends_with(']') && st.len() >= 2 {
                let sec = st[1..st.len() - 1].trim().to_string();
                if let Some(pos) = sections.iter().position(|(s, _)| s == &sec) {
                    cur_idx = Some(pos);
                } else {
                    sections.push((sec, Vec::new()));
                    cur_idx = Some(sections.len() - 1);
                }
                continue;
            }
            if let Some((k, v)) = st.split_once('=') {
                let key = k.trim().to_string();
                let val = v.trim().to_string();
                let entries = if let Some(idx) = cur_idx {
                    &mut sections[idx].1
                } else {
                    &mut preamble
                };
                if let Some(IniEntry::Kv(_, ev)) = entries
                    .iter_mut()
                    .find(|e| matches!(e, IniEntry::Kv(ek, _) if ek == &key))
                {
                    *ev = val;
                } else {
                    entries.push(IniEntry::Kv(key, val));
                }
            } else {
                let entry = IniEntry::Raw(raw.to_string());
                if let Some(idx) = cur_idx {
                    sections[idx].1.push(entry);
                } else {
                    preamble.push(entry);
                }
            }
        }
        Self { preamble, sections }
    }

    pub(crate) fn set(&mut self, section: &str, key: &str, value: &str) {
        let entries = if section.is_empty() {
            &mut self.preamble
        } else {
            let idx = if let Some(pos) = self.sections.iter().position(|(s, _)| s == section) {
                pos
            } else {
                self.sections.push((section.to_string(), Vec::new()));
                self.sections.len() - 1
            };
            &mut self.sections[idx].1
        };
        if let Some(IniEntry::Kv(_, ev)) = entries
            .iter_mut()
            .find(|e| matches!(e, IniEntry::Kv(ek, _) if ek == key))
        {
            *ev = value.to_string();
        } else {
            let mut insert_at = entries.len();
            while insert_at > 0 && matches!(&entries[insert_at - 1], IniEntry::Raw(s) if s.trim().is_empty()) {
                insert_at -= 1;
            }
            entries.insert(insert_at, IniEntry::Kv(key.to_string(), value.to_string()));
        }
    }

    pub(crate) fn render(&self) -> String {
        let mut lines = Vec::new();
        for ent in &self.preamble {
            match ent {
                IniEntry::Kv(k, v) => lines.push(format!("{k}={v}")),
                IniEntry::Raw(r) => lines.push(r.clone()),
            }
        }
        for (i, (sec, kvs)) in self.sections.iter().enumerate() {
            if (i > 0 || !self.preamble.is_empty())
                && !lines.last().is_some_and(|l| l.is_empty())
            {
                lines.push(String::new());
            }
            lines.push(format!("[{sec}]"));
            for ent in kvs {
                match ent {
                    IniEntry::Kv(k, v) => lines.push(format!("{k}={v}")),
                    IniEntry::Raw(r) => lines.push(r.clone()),
                }
            }
        }
        let mut out = lines.join("\n");
        while out.ends_with('\n') {
            out.pop();
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out
    }

    pub(crate) fn to_json_value(&self) -> Value {
        let mut root = Map::new();
        for (sec, kvs) in &self.sections {
            let mut smap = Map::new();
            for ent in kvs {
                if let IniEntry::Kv(k, v) = ent {
                    smap.insert(k.clone(), Value::String(v.clone()));
                }
            }
            root.insert(sec.clone(), Value::Object(smap));
        }
        Value::Object(root)
    }
}

pub(crate) fn valid_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn atomic_backup_write(base: &Path, path: &Path, text: &str) -> Result<(), String> {
    if path.is_file() {
        let bdir = base.join("backups/emu-cfg");
        fs::create_dir_all(&bdir).map_err(|e| e.to_string())?;
        let bn = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "cfg".to_string());
        let bak = bdir.join(format!("{bn}.{}", unix_timestamp()));
        let _ = fs::copy(path, bak);
    }
    write_atomic(path, text.as_bytes(), 0o644).map_err(|e| e.to_string())
}

pub(crate) fn walk_find_ci(root: &Path, target_lower: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn rec(dir: &Path, target_lower: &str, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                rec(&p, target_lower, out);
            } else if let Some(nm) = p.file_name().and_then(|n| n.to_str())
                && nm.eq_ignore_ascii_case(target_lower)
            {
                out.push(p);
            }
        }
    }
    if root.is_dir() {
        rec(root, target_lower, &mut out);
    }
    out.sort();
    out
}

fn find_steam_ini(gdir: &Path, fname: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn rec(dir: &Path, fname: &str, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            if p.file_name().and_then(|n| n.to_str()) == Some("steam_settings") {
                let cand = p.join(fname);
                if cand.is_file() {
                    out.push(cand);
                }
            }
            rec(&p, fname, out);
        }
    }
    if gdir.is_dir() {
        rec(gdir, fname, &mut out);
    }
    out.sort();
    out
}

struct EmuFiles {
    eos: BTreeMap<String, Vec<PathBuf>>,
    galaxy: BTreeMap<String, Vec<PathBuf>>,
    gb_main: Vec<PathBuf>,
    gb_app: Vec<PathBuf>,
    gb_user: Vec<PathBuf>,
}

fn find_files(base: &Path, slug: &str) -> EmuFiles {
    let gdir = base.join("games").join(slug);
    let mut eos = BTreeMap::new();
    let mut galaxy = BTreeMap::new();
    for sl in ["1", "2", "3", "4"] {
        let pdir = gdir.join(format!("overlay_p{sl}"));
        let ef = walk_find_ci(&pdir, "nemirtingasepicemu.json");
        let gf = walk_find_ci(&pdir, "nemirtingasgalaxyemu.json");
        if !ef.is_empty() {
            eos.insert(sl.to_string(), ef);
        }
        if !gf.is_empty() {
            galaxy.insert(sl.to_string(), gf);
        }
    }
    EmuFiles {
        eos,
        galaxy,
        gb_main: find_steam_ini(&gdir, "configs.main.ini"),
        gb_app: find_steam_ini(&gdir, "configs.app.ini"),
        gb_user: find_steam_ini(&gdir, "configs.user.ini"),
    }
}

fn parse_opts(args: &[String]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(rest) = a.strip_prefix("--") {
            if let Some((k, v)) = rest.split_once('=') {
                out.insert(k.to_string(), v.to_string());
                i += 1;
            } else if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                out.insert(rest.to_string(), args[i + 1].clone());
                i += 2;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn ensure_obj<'a>(parent: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    if !parent.get(key).is_some_and(Value::is_object) {
        parent.insert(key.to_string(), Value::Object(Map::new()));
    }
    parent
        .get_mut(key)
        .and_then(Value::as_object_mut)
        .expect("inserted object")
}

fn update_ini_files(base: &Path, paths: &[PathBuf], section: &str, updates: &[(&str, &str)]) -> Result<usize, String> {
    let mut n = 0usize;
    for p in paths {
        let bytes = fs::read(p).map_err(|e| format!("Cannot read {}: {e}", p.display()))?;
        let text = String::from_utf8(bytes)
            .map_err(|e| format!("Refusing to overwrite non-UTF-8 {}: {e}", p.display()))?;
        let mut ini = OrderedIni::parse(&text);
        for (k, v) in updates {
            ini.set(section, k, v);
        }
        atomic_backup_write(base, p, &ini.render())?;
        n += 1;
    }
    Ok(n)
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-emu-cfg --show <slug> | --set-eos <slug> [opts] | --set-eos-slot <slug> <1-4> [opts] | --set-galaxy <slug> [opts] | --set-galaxy-slot <slug> <1-4> [opts] | --set-goldberg <slug> [opts]"
        );
        return 0;
    }
    let cmd = args[0].as_str();
    if args.len() < 2 || !valid_slug(&args[1]) {
        eprintln!("ERROR: Invalid game slug.");
        return 1;
    }
    let slug = &args[1];
    let base = base_dir();
    let fl = find_files(&base, slug);

    match cmd {
        "--show" => {
            let mut eos_out = Map::new();
            for (sl, ps) in &fl.eos {
                if let Ok(raw) = fs::read(&ps[0])
                    && let Ok(v) = serde_json::from_slice::<Value>(&raw)
                {
                    eos_out.insert(sl.clone(), v);
                }
            }
            let mut gal_out = Map::new();
            for (sl, ps) in &fl.galaxy {
                if let Ok(raw) = fs::read(&ps[0])
                    && let Ok(v) = serde_json::from_slice::<Value>(&raw)
                {
                    gal_out.insert(sl.clone(), v);
                }
            }
            let mut gb_out = Map::new();
            for (k, ps) in [
                ("main", &fl.gb_main),
                ("app", &fl.gb_app),
                ("user", &fl.gb_user),
            ] {
                if let Some(p) = ps.first()
                    && let Ok(txt) = fs::read_to_string(p)
                {
                    gb_out.insert(k.to_string(), OrderedIni::parse(&txt).to_json_value());
                }
            }
            let mut root = Map::new();
            root.insert("slug".into(), Value::String(slug.clone()));
            root.insert("eos".into(), Value::Object(eos_out));
            root.insert("galaxy".into(), Value::Object(gal_out));
            root.insert("goldberg".into(), Value::Object(gb_out));
            if let Ok(s) = serde_json::to_string_pretty(&Value::Object(root)) {
                println!("{s}");
            }
            0
        }
        "--set-eos" => {
            let opts = parse_opts(&args[2..]);
            let mut cnt = 0usize;
            for ps in fl.eos.values() {
                for p in ps {
                    let Ok(raw) = fs::read(p) else { return 1 };
                    let Ok(mut val) = serde_json::from_slice::<Value>(&raw) else {
                        return 1;
                    };
                    let Some(obj) = val.as_object_mut() else {
                        return 1;
                    };
                    let emu = ensure_obj(obj, "EOSEmu");
                    if let Some(v) = opts.get("unlock-dlcs") {
                        ensure_obj(emu, "Ecom")
                            .insert("UnlockDlcs".into(), Value::Bool(v.eq_ignore_ascii_case("true")));
                    }
                    if let Some(v) = opts.get("language") {
                        ensure_obj(emu, "User").insert("Language".into(), Value::String(v.clone()));
                    }
                    if let Some(v) = opts.get("voice") {
                        ensure_obj(emu, "User").insert(
                            "EnableVoiceChat".into(),
                            Value::Bool(v.eq_ignore_ascii_case("true")),
                        );
                    }
                    if let Some(v) = opts.get("appid") {
                        ensure_obj(emu, "Application")
                            .insert("AppId".into(), Value::String(v.clone()));
                    }
                    if let Some(v) = opts.get("log-level") {
                        ensure_obj(emu, "Application")
                            .insert("LogLevel".into(), Value::String(v.clone()));
                    }
                    let Ok(mut txt) = serde_json::to_string_pretty(&val) else {
                        return 1;
                    };
                    txt.push('\n');
                    if let Err(e) = atomic_backup_write(&base, p, &txt) {
                        eprintln!("ERROR: {e}");
                        return 1;
                    }
                    cnt += 1;
                }
            }
            println!("[split-emu-cfg] Updated {cnt} EOS file(s).");
            0
        }
        "--set-eos-slot" => {
            if args.len() < 3 || !matches!(args[2].as_str(), "1" | "2" | "3" | "4") {
                return 1;
            }
            let sl = &args[2];
            let opts = parse_opts(&args[3..]);
            let Some(ps) = fl.eos.get(sl) else { return 1 };
            for k in ["epic-id", "puid"] {
                if let Some(v) = opts.get(k)
                    && !valid_hex32(v)
                {
                    eprintln!("ERROR: --{k} must be 32 hex chars.");
                    return 1;
                }
            }
            for p in ps {
                let Ok(raw) = fs::read(p) else { return 1 };
                let Ok(mut val) = serde_json::from_slice::<Value>(&raw) else {
                    return 1;
                };
                let Some(obj) = val.as_object_mut() else {
                    return 1;
                };
                let emu = ensure_obj(obj, "EOSEmu");
                let u = ensure_obj(emu, "User");
                if let Some(v) = opts.get("username") {
                    u.insert("UserName".into(), Value::String(v.clone()));
                }
                if let Some(v) = opts.get("epic-id") {
                    u.insert("EpicId".into(), Value::String(v.to_lowercase()));
                }
                if let Some(v) = opts.get("puid") {
                    u.insert("ProductUserId".into(), Value::String(v.to_lowercase()));
                }
                let Ok(mut txt) = serde_json::to_string_pretty(&val) else {
                    return 1;
                };
                txt.push('\n');
                if let Err(e) = atomic_backup_write(&base, p, &txt) {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            }
            println!("[split-emu-cfg] Updated EOS slot P{sl}.");
            0
        }
        "--set-galaxy" => {
            let opts = parse_opts(&args[2..]);
            let mut cnt = 0usize;
            for ps in fl.galaxy.values() {
                for p in ps {
                    let Ok(raw) = fs::read(p) else { return 1 };
                    let Ok(mut val) = serde_json::from_slice::<Value>(&raw) else {
                        return 1;
                    };
                    let Some(obj) = val.as_object_mut() else {
                        return 1;
                    };
                    if let Some(v) = opts.get("language") {
                        obj.insert("language".into(), Value::String(v.clone()));
                    }
                    if let Some(v) = opts.get("product-id") {
                        obj.insert("productid".into(), Value::String(v.clone()));
                    }
                    if let Some(v) = opts.get("overlay") {
                        obj.insert(
                            "enable_overlay".into(),
                            Value::Bool(v.eq_ignore_ascii_case("true")),
                        );
                    }
                    let Ok(mut txt) = serde_json::to_string_pretty(&val) else {
                        return 1;
                    };
                    txt.push('\n');
                    if let Err(e) = atomic_backup_write(&base, p, &txt) {
                        eprintln!("ERROR: {e}");
                        return 1;
                    }
                    cnt += 1;
                }
            }
            println!("[split-emu-cfg] Updated {cnt} Galaxy file(s).");
            0
        }
        "--set-galaxy-slot" => {
            if args.len() < 3 || !matches!(args[2].as_str(), "1" | "2" | "3" | "4") {
                return 1;
            }
            let sl = &args[2];
            let opts = parse_opts(&args[3..]);
            let Some(ps) = fl.galaxy.get(sl) else { return 1 };
            let parsed_gid = if let Some(v) = opts.get("galaxy-id") {
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                    return 1;
                }
                match v.parse::<u64>() {
                    Ok(n) => Some(n),
                    Err(_) => return 1,
                }
            } else {
                None
            };
            for p in ps {
                let Ok(raw) = fs::read(p) else { return 1 };
                let Ok(mut val) = serde_json::from_slice::<Value>(&raw) else {
                    return 1;
                };
                let Some(obj) = val.as_object_mut() else {
                    return 1;
                };
                if let Some(v) = opts.get("username") {
                    obj.insert("username".into(), Value::String(v.clone()));
                }
                if let Some(gid) = parsed_gid {
                    obj.insert("galaxyid".into(), Value::Number(gid.into()));
                }
                let Ok(mut txt) = serde_json::to_string_pretty(&val) else {
                    return 1;
                };
                txt.push('\n');
                if let Err(e) = atomic_backup_write(&base, p, &txt) {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            }
            println!("[split-emu-cfg] Updated Galaxy slot P{sl}.");
            0
        }
        "--set-goldberg" => {
            let opts = parse_opts(&args[2..]);
            let mut n = 0usize;
            let mut main_u: Vec<(&str, &str)> = Vec::new();
            if let Some(pv) = opts.get("listen-port") {
                let Ok(port) = pv.parse::<u32>() else { return 1 };
                if !(1024..=65535).contains(&port) {
                    return 1;
                }
                main_u.push(("listen_port", pv.as_str()));
            }
            if let Some(v) = opts.get("disable-lan-only")
                && matches!(v.as_str(), "0" | "1")
            {
                main_u.push(("disable_lan_only", v.as_str()));
            }
            if let Some(v) = opts.get("offline")
                && matches!(v.as_str(), "0" | "1")
            {
                main_u.push(("offline", v.as_str()));
            }
            if !main_u.is_empty() && !fl.gb_main.is_empty() {
                match update_ini_files(&base, &fl.gb_main, "main::connectivity", &main_u) {
                    Ok(c) => n += c,
                    Err(e) => {
                        eprintln!("ERROR: {e}");
                        return 1;
                    }
                }
            }
            if let Some(v) = opts.get("unlock-all")
                && matches!(v.as_str(), "0" | "1")
                && !fl.gb_app.is_empty()
            {
                match update_ini_files(&base, &fl.gb_app, "app::dlcs", &[("unlock_all", v.as_str())])
                {
                    Ok(c) => n += c,
                    Err(e) => {
                        eprintln!("ERROR: {e}");
                        return 1;
                    }
                }
            }
            let mut user_u: Vec<(&str, &str)> = Vec::new();
            if let Some(v) = opts.get("language") {
                user_u.push(("language", v.as_str()));
            }
            if let Some(v) = opts.get("ip-country").or_else(|| opts.get("ip_country")) {
                user_u.push(("ip_country", v.as_str()));
            }
            if !user_u.is_empty() && !fl.gb_user.is_empty() {
                match update_ini_files(&base, &fl.gb_user, "user::general", &user_u) {
                    Ok(c) => n += c,
                    Err(e) => {
                        eprintln!("ERROR: {e}");
                        return 1;
                    }
                }
            }
            println!("[split-emu-cfg] Updated {n} Goldberg INI file(s).");
            0
        }
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_ini_round_trip_and_hex32() {
        let mut ini = OrderedIni::parse("\u{feff}[main::connectivity]\nlisten_port=47584\noffline=0\n");
        ini.set("main::connectivity", "listen_port", "47585");
        ini.set("main::general", "new_app_ticket", "1");
        assert_eq!(
            ini.render(),
            "[main::connectivity]\nlisten_port=47585\noffline=0\n\n[main::general]\nnew_app_ticket=1\n"
        );
        assert!(valid_hex32("0123456789abcdef0123456789ABCDEF"));
        assert!(!valid_hex32("012345"));
        assert!(!valid_hex32("0123456789abcdef0123456789abcdeg"));
    }

    #[test]
    fn ordered_ini_preserves_comments_blank_lines_and_preamble() {
        let src = "; header comment\nroot_key=1\n\n[Video]\n# res comment\nWidth=800\n";
        let mut ini = OrderedIni::parse(src);
        ini.set("Video", "Width", "1280");
        ini.set("", "root_key", "2");
        let rendered = ini.render();
        assert_eq!(
            rendered,
            "; header comment\nroot_key=2\n\n[Video]\n# res comment\nWidth=1280\n"
        );
    }
}
