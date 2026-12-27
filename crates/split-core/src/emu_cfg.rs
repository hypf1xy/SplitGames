//! Read and safely edit per-game EOS, GOG Galaxy, and Goldberg overlay configuration.

use crate::atomic::unix_timestamp;
use crate::provider::{SeatIdentity, derive_seat_identity, parse_strategy_id, strategy_id};
use crate::sysutil::{base_dir, valid_slug, write_atomic};
use crate::validate::valid_steamid64;
use serde_json::{Map, Value};
use split_handler_spec::{HwidMode, NetworkStrategy, SteamIdMode};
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

fn atomic_backup_write(base: Option<&Path>, path: &Path, text: &str) -> Result<(), String> {
    if let Some(base_dir_path) = base
        && path.is_file()
    {
        let bdir = base_dir_path.join("backups/emu-cfg");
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

fn update_ini_files(
    base: Option<&Path>,
    paths: &[PathBuf],
    section: &str,
    updates: &[(&str, &str)],
) -> Result<usize, String> {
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

/// Applies deterministic Steam identity (and optional LAN listen port) to a Goldberg INI file.
pub fn apply_goldberg_seat_identity(
    user_ini: &Path,
    main_ini: Option<&Path>,
    profile_name: &str,
    steam_id64: u64,
    listen_port: Option<u16>,
    base_backup_dir: Option<&Path>,
) -> Result<(), String> {
    let sid_str = steam_id64.to_string();
    if !valid_steamid64(&sid_str) {
        return Err(format!("Invalid SteamID64: {steam_id64}"));
    }
    update_ini_files(
        base_backup_dir,
        &[user_ini.to_path_buf()],
        "user::general",
        &[
            ("account_name", profile_name),
            ("account_steamid", &sid_str),
        ],
    )?;
    if let (Some(mp), Some(port)) = (main_ini, listen_port) {
        if port < 1024 {
            return Err(format!("Goldberg listen_port must be >= 1024, got {port}"));
        }
        let port_str = port.to_string();
        update_ini_files(
            base_backup_dir,
            &[mp.to_path_buf()],
            "main::connectivity",
            &[("listen_port", &port_str)],
        )?;
    }
    Ok(())
}

/// Applies per-seat EOS EpicId/ProductUserId/UserName to `nemirtingasepicemu.json`.
pub fn apply_eos_seat_identity(
    json_path: &Path,
    profile_name: &str,
    epic_id: &str,
    puid: &str,
    base_backup_dir: Option<&Path>,
) -> Result<(), String> {
    if !valid_hex32(epic_id) {
        return Err(format!("epic_id must be 32 hex chars, got {epic_id:?}"));
    }
    if !valid_hex32(puid) {
        return Err(format!("puid must be 32 hex chars, got {puid:?}"));
    }
    let raw = fs::read(json_path).map_err(|e| format!("Cannot read {}: {e}", json_path.display()))?;
    let mut val: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("Invalid JSON in {}: {e}", json_path.display()))?;
    let obj = val
        .as_object_mut()
        .ok_or_else(|| format!("Root JSON in {} is not an object", json_path.display()))?;
    let emu = ensure_obj(obj, "EOSEmu");
    let u = ensure_obj(emu, "User");
    u.insert("UserName".into(), Value::String(profile_name.to_string()));
    u.insert("EpicId".into(), Value::String(epic_id.to_lowercase()));
    u.insert("ProductUserId".into(), Value::String(puid.to_lowercase()));
    let mut txt = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
    txt.push('\n');
    atomic_backup_write(base_backup_dir, json_path, &txt)
}

/// Applies per-seat GOG Galaxy identity to `nemirtingasgalaxyemu.json`.
pub fn apply_galaxy_seat_identity(
    json_path: &Path,
    profile_name: &str,
    galaxy_id: u64,
    base_backup_dir: Option<&Path>,
) -> Result<(), String> {
    if galaxy_id == 0 {
        return Err("galaxy_id must be > 0".to_string());
    }
    let raw = fs::read(json_path).map_err(|e| format!("Cannot read {}: {e}", json_path.display()))?;
    let mut val: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("Invalid JSON in {}: {e}", json_path.display()))?;
    let obj = val
        .as_object_mut()
        .ok_or_else(|| format!("Root JSON in {} is not an object", json_path.display()))?;
    obj.insert("username".into(), Value::String(profile_name.to_string()));
    obj.insert("galaxyid".into(), Value::Number(galaxy_id.into()));
    let mut txt = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
    txt.push('\n');
    atomic_backup_write(base_backup_dir, json_path, &txt)
}

/// Applies a derived [`SeatIdentity`] to the slot's emulator config files under `base/games/<slug>/overlay_p<slot>`.
pub fn apply_seat_identity(
    base: &Path,
    slug: &str,
    identity: &SeatIdentity,
    provider: NetworkStrategy,
    lan_port: Option<u16>,
) -> Result<usize, String> {
    if !valid_slug(slug) {
        return Err(format!("Invalid game slug: {slug:?}"));
    }
    let pdir = base
        .join("games")
        .join(slug)
        .join(format!("overlay_p{}", identity.slot));
    if !pdir.is_dir() {
        return Ok(0);
    }
    let mut updated = 0usize;
    match provider {
        NetworkStrategy::GbeForkRegular
        | NetworkStrategy::GbeForkExperimental
        | NetworkStrategy::ColdClientLoader => {
            let users = find_steam_ini(&pdir, "configs.user.ini");
            let mains = find_steam_ini(&pdir, "configs.main.ini");
            for (idx, uini) in users.iter().enumerate() {
                let main_opt = mains.get(idx).map(PathBuf::as_path);
                apply_goldberg_seat_identity(
                    uini,
                    main_opt,
                    &identity.profile_name,
                    identity.steam_id64,
                    lan_port,
                    Some(base),
                )?;
                updated += 1;
            }
        }
        NetworkStrategy::EosNemirtingas => {
            for p in walk_find_ci(&pdir, "nemirtingasepicemu.json") {
                apply_eos_seat_identity(
                    &p,
                    &identity.profile_name,
                    &identity.epic_id_hex32,
                    &identity.epic_puid_hex32,
                    Some(base),
                )?;
                updated += 1;
            }
        }
        NetworkStrategy::GogGalaxy => {
            for p in walk_find_ci(&pdir, "nemirtingasgalaxyemu.json") {
                apply_galaxy_seat_identity(
                    &p,
                    &identity.profile_name,
                    identity.galaxy_id,
                    Some(base),
                )?;
                updated += 1;
            }
        }
        NetworkStrategy::NativeLan
        | NetworkStrategy::DedicatedSidecar
        | NetworkStrategy::SplitNetns
        | NetworkStrategy::Relay
        | NetworkStrategy::HybridOnline => {}
    }
    Ok(updated)
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-emu-cfg --show <slug> | --set-eos <slug> [opts] | --set-eos-slot <slug> <1-4> [opts] | --set-galaxy <slug> [opts] | --set-galaxy-slot <slug> <1-4> [opts] | --set-goldberg <slug> [opts] | --apply-identity <slug> <1-4> [opts]"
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
                    if let Err(e) = atomic_backup_write(Some(&base), p, &txt) {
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
                if let Err(e) = atomic_backup_write(Some(&base), p, &txt) {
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
                    if let Err(e) = atomic_backup_write(Some(&base), p, &txt) {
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
                if let Err(e) = atomic_backup_write(Some(&base), p, &txt) {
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
                match update_ini_files(Some(&base), &fl.gb_main, "main::connectivity", &main_u) {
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
                match update_ini_files(
                    Some(&base),
                    &fl.gb_app,
                    "app::dlcs",
                    &[("unlock_all", v.as_str())],
                ) {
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
                match update_ini_files(Some(&base), &fl.gb_user, "user::general", &user_u) {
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
        "--apply-identity" => {
            if args.len() < 3 {
                eprintln!("ERROR: Usage: split-emu-cfg --apply-identity <slug> <1-4> [opts]");
                return 1;
            }
            let Ok(slot) = args[2].parse::<u8>() else {
                eprintln!("ERROR: Slot must be 1..=4.");
                return 1;
            };
            if !(1..=4).contains(&slot) {
                eprintln!("ERROR: Slot must be 1..=4.");
                return 1;
            }
            let opts = parse_opts(&args[3..]);
            let dry_run = args[3..].iter().any(|a| a == "--dry-run");
            let json_mode = args[3..].iter().any(|a| a == "--json");

            let provider = match opts.get("provider") {
                Some(raw) => match parse_strategy_id(raw) {
                    Some(p) => p,
                    None => {
                        eprintln!("ERROR: Unknown --provider {raw:?}");
                        return 1;
                    }
                },
                None => NetworkStrategy::GbeForkRegular,
            };
            let steam_id_mode = match opts
                .get("steam-id-mode")
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                None | Some("profile_deterministic") => SteamIdMode::ProfileDeterministic,
                Some("random_per_session") => SteamIdMode::RandomPerSession,
                Some(other) => {
                    eprintln!("ERROR: Invalid --steam-id-mode {other:?}");
                    return 1;
                }
            };
            let hwid_mode = match opts
                .get("hwid-mode")
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                None | Some("host") => HwidMode::Host,
                Some("virtual_per_seat") => HwidMode::VirtualPerSeat,
                Some(other) => {
                    eprintln!("ERROR: Invalid --hwid-mode {other:?}");
                    return 1;
                }
            };
            let lan_port = match opts.get("port") {
                Some(pv) => match pv.parse::<u16>() {
                    Ok(p) if p >= 1024 => Some(p),
                    _ => {
                        eprintln!("ERROR: --port must be in 1024..=65535");
                        return 1;
                    }
                },
                None => None,
            };
            let pname = opts
                .get("profile")
                .cloned()
                .unwrap_or_else(|| format!("Player{slot}"));
            let identity = match derive_seat_identity(
                slug,
                slot - 1,
                &pname,
                steam_id_mode,
                hwid_mode,
            ) {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            };
            let updated_files = if dry_run {
                0
            } else {
                match apply_seat_identity(&base, slug, &identity, provider, lan_port) {
                    Ok(n) => n,
                    Err(e) => {
                        eprintln!("ERROR: {e}");
                        return 1;
                    }
                }
            };
            if json_mode {
                let out = serde_json::json!({
                    "slug": slug,
                    "provider": strategy_id(provider),
                    "dry_run": dry_run,
                    "updated_files": updated_files,
                    "identity": identity,
                });
                println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            } else {
                println!(
                    "[split-emu-cfg] Seat P{slot} ({}): steam_id={}, provider={}, updated={updated_files}",
                    identity.profile_name,
                    identity.steam_id64,
                    strategy_id(provider)
                );
            }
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

    #[test]
    fn apply_seat_identity_updates_goldberg_eos_and_galaxy_per_slot() {
        let td = tempfile::tempdir().unwrap();
        let base = td.path();
        let p1_gb = base.join("games/demo-game/overlay_p1/steam_settings");
        let p2_gb = base.join("games/demo-game/overlay_p2/steam_settings");
        fs::create_dir_all(&p1_gb).unwrap();
        fs::create_dir_all(&p2_gb).unwrap();
        fs::write(
            p1_gb.join("configs.user.ini"),
            "[user::general]\naccount_name=Old\naccount_steamid=76561198000000000\n",
        )
        .unwrap();
        fs::write(
            p1_gb.join("configs.main.ini"),
            "[main::connectivity]\nlisten_port=47584\n",
        )
        .unwrap();
        fs::write(
            p2_gb.join("configs.user.ini"),
            "[user::general]\naccount_name=KeepP2\naccount_steamid=76561198000000099\n",
        )
        .unwrap();

        let id1 = derive_seat_identity(
            "demo-game",
            0,
            "Player1",
            SteamIdMode::ProfileDeterministic,
            HwidMode::VirtualPerSeat,
        )
        .unwrap();
        let n_gb = apply_seat_identity(
            base,
            "demo-game",
            &id1,
            NetworkStrategy::GbeForkRegular,
            Some(47590),
        )
        .unwrap();
        assert_eq!(n_gb, 1);
        let p1_txt = fs::read_to_string(p1_gb.join("configs.user.ini")).unwrap();
        assert!(p1_txt.contains("account_name=Player1"));
        assert!(p1_txt.contains("account_steamid=76561197960287931"));
        let p1_main = fs::read_to_string(p1_gb.join("configs.main.ini")).unwrap();
        assert!(p1_main.contains("listen_port=47590"));
        // Slot 2 untouched when updating slot 1.
        let p2_txt = fs::read_to_string(p2_gb.join("configs.user.ini")).unwrap();
        assert!(p2_txt.contains("account_name=KeepP2"));

        // EOS and Galaxy per-slot updates.
        let p1_eos = base.join("games/demo-game/overlay_p1/nepice_settings/NemirtingasEpicEmu.json");
        fs::create_dir_all(p1_eos.parent().unwrap()).unwrap();
        fs::write(&p1_eos, "{}\n").unwrap();
        let n_eos = apply_seat_identity(base, "demo-game", &id1, NetworkStrategy::EosNemirtingas, None)
            .unwrap();
        assert_eq!(n_eos, 1);
        let eos_v: Value = serde_json::from_str(&fs::read_to_string(&p1_eos).unwrap()).unwrap();
        assert_eq!(eos_v["EOSEmu"]["User"]["UserName"], "Player1");
        assert_eq!(eos_v["EOSEmu"]["User"]["EpicId"], id1.epic_id_hex32);
        assert_eq!(eos_v["EOSEmu"]["User"]["ProductUserId"], id1.epic_puid_hex32);

        let p1_gal = base.join("games/demo-game/overlay_p1/ngalaxye_settings/NemirtingasGalaxyEmu.json");
        fs::create_dir_all(p1_gal.parent().unwrap()).unwrap();
        fs::write(&p1_gal, "{}\n").unwrap();
        let n_gal = apply_seat_identity(base, "demo-game", &id1, NetworkStrategy::GogGalaxy, None)
            .unwrap();
        assert_eq!(n_gal, 1);
        let gal_v: Value = serde_json::from_str(&fs::read_to_string(&p1_gal).unwrap()).unwrap();
        assert_eq!(gal_v["username"], "Player1");
        assert_eq!(gal_v["galaxyid"], id1.galaxy_id);
    }
}
