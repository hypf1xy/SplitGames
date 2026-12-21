//! Pre-flight diagnostics (`split-run` doctor). Non-blocking advisory checks.

use super::cfg_str;
use super::prefix::{read_existing_steamid, stable_steamid};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const RELAY_HOST_IP: &str = "10.200.1.1";
const PLUTONIUM_MIN_SAFE_REV: u64 = 5202; // r5202 (2026-01-05) derives LAN GUID from username hash
const MAX_SCAN_FILE_BYTES: u64 = 256 * 1024;
const MAX_TOP_LEVEL_FILES: usize = 64;
const MAX_OVERLAY_ENTRIES: usize = 1024;
const MAX_JSON_DEPTH: usize = 8;

pub(super) struct DoctorCtx<'a> {
    pub cfg: &'a Map<String, Value>,
    pub base: &'a Path,
    pub game_dir: &'a Path,
    pub slug: &'a str,
    pub players: usize,
    pub prof_names: &'a [String],
    pub native: bool,
    pub use_netns: bool,
}

pub(super) fn run_preflight_warnings(ctx: &DoctorCtx<'_>) {
    for msg in collect_warnings(ctx) {
        println!("  [WARN] [doctor] {msg}");
    }
}

pub(super) fn collect_warnings(ctx: &DoctorCtx<'_>) -> Vec<String> {
    let mut warnings = Vec::new();
    check_relay_ip_hooks(ctx, &mut warnings);
    check_plutonium_revision(ctx, &mut warnings);
    check_duplicate_ids(ctx, &mut warnings);
    warnings
}

fn contains_relay_ip(text: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = RELAY_HOST_IP.as_bytes();
    let mut start = 0;
    while let Some(rel) = text[start..].find(RELAY_HOST_IP) {
        let pos = start + rel;
        let before_ok = pos == 0 || !bytes[pos - 1].is_ascii_digit() && bytes[pos - 1] != b'.';
        let after = pos + needle.len();
        let after_ok =
            after >= bytes.len() || !bytes[after].is_ascii_digit() && bytes[after] != b'.';
        if before_ok && after_ok {
            return true;
        }
        start = pos + needle.len();
    }
    false
}

fn read_small_regular_file(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_SCAN_FILE_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn is_script_or_cfg_ext(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("py" | "sh" | "json" | "cfg" | "ini")
    )
}

fn is_hook_script_str(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.ends_with(".py") || low.ends_with(".sh")
}

fn push_resolved_hook(out: &mut BTreeSet<PathBuf>, raw: &str, bases: &[&Path]) {
    let p = Path::new(raw);
    if p.is_absolute() {
        out.insert(p.to_path_buf());
        return;
    }
    for b in bases {
        let cand = b.join(p);
        if cand.exists() {
            out.insert(cand);
        }
    }
}

fn scan_json_value(
    v: &Value,
    depth: usize,
    bases: &[&Path],
    script_refs: &mut BTreeSet<PathBuf>,
    found_ip: &mut bool,
) {
    if depth > MAX_JSON_DEPTH {
        return;
    }
    match v {
        Value::String(s) => {
            if contains_relay_ip(s) {
                *found_ip = true;
            }
            if is_hook_script_str(s) {
                push_resolved_hook(script_refs, s.trim(), bases);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                scan_json_value(item, depth + 1, bases, script_refs, found_ip);
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                scan_json_value(val, depth + 1, bases, script_refs, found_ip);
            }
        }
        _ => {}
    }
}

fn check_relay_ip_hooks(ctx: &DoctorCtx<'_>, warnings: &mut Vec<String>) {
    if ctx.use_netns {
        return;
    }

    let mut cfg_hits = Vec::new();
    let mut candidate_files = BTreeSet::new();
    let handlers_dir = ctx.base.join("handlers");
    let base_dirs = [ctx.game_dir, handlers_dir.as_path()];

    for key in ["args", "env"] {
        if let Some(val) = ctx.cfg.get(key) {
            let mut found_ip = false;
            scan_json_value(val, 0, &base_dirs, &mut candidate_files, &mut found_ip);
            if found_ip {
                cfg_hits.push(key.to_string());
            }
        }
    }
    for (k, val) in ctx.cfg {
        if matches!(
            k.as_str(),
            "args" | "env" | "name" | "exe" | "cwd" | "dir" | "game_dir" | "steam_runtime"
        ) {
            continue;
        }
        if matches!(k.as_str(), "handler" | "handler_file" | "pre_hook" | "post_hook" | "hook" | "hooks")
            && let Some(s) = val.as_str()
        {
            push_resolved_hook(&mut candidate_files, s.trim(), &base_dirs);
        }
        let mut found_ip = false;
        scan_json_value(val, 0, &base_dirs, &mut candidate_files, &mut found_ip);
        if found_ip {
            cfg_hits.push(k.clone());
        }
    }

    if !cfg_hits.is_empty() {
        cfg_hits.sort();
        cfg_hits.dedup();
        warnings.push(format!(
            "Game config ({}) references {RELAY_HOST_IP} while netns=false. Enable netns or update the config.",
            cfg_hits.join(", ")
        ));
    }

    let h_cfg = cfg_str(ctx.cfg, "handler");
    if !h_cfg.is_empty() {
        push_resolved_hook(&mut candidate_files, &h_cfg, &base_dirs);
    }
    for extra in [
        ctx.game_dir.join("handler.json"),
        handlers_dir.join(format!("{}.json", ctx.slug)),
        handlers_dir.join(format!("{}.py", ctx.slug)),
        handlers_dir.join(format!("{}.sh", ctx.slug)),
    ] {
        if extra.exists() {
            candidate_files.insert(extra);
        }
    }

    if let Ok(rd) = fs::read_dir(ctx.game_dir) {
        let mut count = 0usize;
        for entry in rd.flatten() {
            if count >= MAX_TOP_LEVEL_FILES {
                break;
            }
            let p = entry.path();
            if let Ok(ft) = entry.file_type()
                && !ft.is_symlink()
                && ft.is_file()
                && is_script_or_cfg_ext(&p)
            {
                candidate_files.insert(p);
                count += 1;
            }
        }
    }

    let mut visited = BTreeSet::new();
    let mut queue: Vec<PathBuf> = candidate_files.into_iter().collect();
    while let Some(path) = queue.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let Some(content) = read_small_regular_file(&path) else {
            continue;
        };
        if contains_relay_ip(&content) {
            warnings.push(format!(
                "Hook/config file '{}' references {RELAY_HOST_IP} while netns=false. Enable netns or update the hook.",
                path.display()
            ));
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && let Ok(val) = serde_json::from_str::<Value>(&content)
        {
            let parent = path.parent().unwrap_or(ctx.game_dir);
            let nested_bases = [parent, ctx.game_dir, handlers_dir.as_path()];
            let mut nested_refs = BTreeSet::new();
            let mut ignored_ip = false;
            scan_json_value(&val, 0, &nested_bases, &mut nested_refs, &mut ignored_ip);
            for np in nested_refs {
                if !visited.contains(&np) {
                    queue.push(np);
                }
            }
        }
    }
}

fn parse_revision(val: &Value) -> Option<u64> {
    match val {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn check_plutonium_revision(ctx: &DoctorCtx<'_>, warnings: &mut Vec<String>) {
    if ctx.use_netns {
        return;
    }

    let mut checked = BTreeSet::new();
    for i in 0..ctx.players {
        let slot = i + 1;
        let pname = ctx
            .prof_names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Player{slot}"));
        let p_ovl = ctx.game_dir.join(format!("overlay_p{slot}"));
        let mut candidates = vec![
            ctx.base
                .join("profiles")
                .join(&pname)
                .join("windata/AppData/Local/Plutonium/info.json"),
            p_ovl.join("Plutonium/info.json"),
            p_ovl.join("plutonium/info.json"),
            ctx.game_dir.join("overlay/Plutonium/info.json"),
            ctx.game_dir.join("overlay/plutonium/info.json"),
            ctx.game_dir.join("Plutonium/info.json"),
            ctx.game_dir.join("plutonium/info.json"),
        ];
        if !ctx.native {
            candidates.insert(
                0,
                ctx.base
                    .join("prefixes")
                    .join(ctx.slug)
                    .join(format!("p{slot}"))
                    .join("drive_c/users/steamuser/AppData/Local/Plutonium/info.json"),
            );
        }

        for path in candidates {
            if !checked.insert(path.clone()) {
                continue;
            }
            let Some(raw) = read_small_regular_file(&path) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if let Some(rev) = v.get("revision").and_then(parse_revision)
                && rev < PLUTONIUM_MIN_SAFE_REV
            {
                warnings.push(format!(
                    "P{slot} ({pname}) Plutonium revision {rev} < {PLUTONIUM_MIN_SAFE_REV} with netns=false (random LAN GUID can cause 'You are already connected to the server.'). Update Plutonium to r{PLUTONIUM_MIN_SAFE_REV}+ or enable netns."
                ));
            }
        }
    }
}

fn read_eos_ids(raw: &str) -> (Option<String>, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return (None, None);
    };
    let user = v
        .get("EOSEmu")
        .and_then(|e| e.get("User"))
        .and_then(Value::as_object);
    let epic = user
        .and_then(|u| u.get("EpicId"))
        .or_else(|| v.get("epicid"))
        .or_else(|| v.get("EpicId"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let puid = user
        .and_then(|u| u.get("ProductUserId"))
        .or_else(|| v.get("productuserid"))
        .or_else(|| v.get("ProductUserId"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    (epic, puid)
}

fn collect_slot_eos_ids(p_ovl: &Path) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut epics = BTreeSet::new();
    let mut puids = BTreeSet::new();
    if !p_ovl.is_dir() {
        return (epics, puids);
    }

    let mut stack = vec![p_ovl.to_path_buf()];
    let mut seen_entries = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            seen_entries += 1;
            if seen_entries > MAX_OVERLAY_ENTRIES {
                return (epics, puids);
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            let fnm = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if fnm == "nemirtingasepicemu.json"
                && let Some(raw) = read_small_regular_file(&p)
            {
                let (ep, pu) = read_eos_ids(&raw);
                if let Some(ep) = ep {
                    epics.insert(ep);
                }
                if let Some(pu) = pu {
                    puids.insert(pu);
                }
            }
        }
    }
    (epics, puids)
}

fn format_slots(slots: &[(usize, String)]) -> String {
    slots
        .iter()
        .map(|(slot, pname)| format!("P{slot} ({pname})"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn check_duplicate_ids(ctx: &DoctorCtx<'_>, warnings: &mut Vec<String>) {
    let mut steam_map: BTreeMap<u64, Vec<(usize, String)>> = BTreeMap::new();
    let mut epic_map: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    let mut puid_map: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();

    for i in 0..ctx.players {
        let slot = i + 1;
        let pname = ctx
            .prof_names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Player{slot}"));
        let prof_dir = ctx.base.join("profiles").join(&pname);
        let gse_ini = prof_dir.join("steam/settings/configs.user.ini");
        let win_ini = prof_dir.join("windata/AppData/Roaming/GSE Saves/settings/configs.user.ini");
        let lin_ini = prof_dir.join("linuxdata/home/.local/share/GSE Saves/settings/configs.user.ini");
        let sid = read_existing_steamid(&[gse_ini, win_ini, lin_ini])
            .unwrap_or_else(|| stable_steamid(&pname));
        steam_map.entry(sid).or_default().push((slot, pname.clone()));

        let p_ovl = ctx.game_dir.join(format!("overlay_p{slot}"));
        let (epics, puids) = collect_slot_eos_ids(&p_ovl);
        for ep in epics {
            epic_map.entry(ep).or_default().push((slot, pname.clone()));
        }
        for pu in puids {
            puid_map.entry(pu).or_default().push((slot, pname.clone()));
        }
    }

    for (sid, owners) in steam_map {
        if owners.len() > 1 {
            warnings.push(format!(
                "Duplicate SteamID {sid} across active players: {}. Give each profile a unique account_steamid in configs.user.ini.",
                format_slots(&owners)
            ));
        }
    }
    for (ep, owners) in epic_map {
        if owners.len() > 1 {
            warnings.push(format!(
                "Duplicate EOS EpicId '{ep}' across active players: {}. Run: split-upgrade {}",
                format_slots(&owners),
                ctx.slug
            ));
        }
    }
    for (pu, owners) in puid_map {
        if owners.len() > 1 {
            warnings.push(format!(
                "Duplicate EOS ProductUserId '{pu}' across active players: {}. Run: split-upgrade {}",
                format_slots(&owners),
                ctx.slug
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn mk_ctx<'a>(
        cfg: &'a Map<String, Value>,
        base: &'a Path,
        game_dir: &'a Path,
        prof_names: &'a [String],
        use_netns: bool,
    ) -> DoctorCtx<'a> {
        DoctorCtx {
            cfg,
            base,
            game_dir,
            slug: "test-game",
            players: prof_names.len(),
            prof_names,
            native: false,
            use_netns,
        }
    }

    #[test]
    fn warns_on_hook_referencing_relay_ip_without_netns() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("bo2_res_hook.py"), "SERVER = '10.200.1.1'\n").unwrap();
        fs::write(game_dir.join("other.py"), "OTHER = '10.200.1.10'\n").unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string(), "Player2".to_string()];

        let w_off = collect_warnings(&mk_ctx(&cfg, &base, &game_dir, &profs, false));
        assert_eq!(w_off.len(), 1);
        assert!(w_off[0].contains("bo2_res_hook.py"));
        assert!(w_off[0].contains("10.200.1.1"));

        let w_on = collect_warnings(&mk_ctx(&cfg, &base, &game_dir, &profs, true));
        assert!(w_on.is_empty());
    }

    #[test]
    fn warns_on_old_plutonium_revision_without_netns() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        let p1_info = base.join("prefixes/test-game/p1/drive_c/users/steamuser/AppData/Local/Plutonium/info.json");
        let p2_info = base.join("prefixes/test-game/p2/drive_c/users/steamuser/AppData/Local/Plutonium/info.json");
        fs::create_dir_all(p1_info.parent().unwrap()).unwrap();
        fs::create_dir_all(p2_info.parent().unwrap()).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(&p1_info, r#"{"revision": 5201}"#).unwrap();
        fs::write(&p2_info, r#"{"revision": 5202}"#).unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string(), "Player2".to_string()];

        let w_off = collect_warnings(&mk_ctx(&cfg, &base, &game_dir, &profs, false));
        assert_eq!(w_off.len(), 1);
        assert!(w_off[0].contains("5201"));

        let w_on = collect_warnings(&mk_ctx(&cfg, &base, &game_dir, &profs, true));
        assert!(w_on.is_empty());
    }

    #[test]
    fn warns_on_duplicate_steamid_and_eos_ids_across_slots() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        for p in ["Player1", "Player2"] {
            let ini = base.join("profiles").join(p).join("steam/settings/configs.user.ini");
            fs::create_dir_all(ini.parent().unwrap()).unwrap();
            fs::write(
                &ini,
                "[user::general]\naccount_name=X\naccount_steamid=76561198123456789\n",
            )
            .unwrap();
        }
        let ov1_a = game_dir.join("overlay_p1/a/NemirtingasEpicEmu.json");
        let ov1_b = game_dir.join("overlay_p1/b/NemirtingasEpicEmu.json");
        let ov2 = game_dir.join("overlay_p2/a/NemirtingasEpicEmu.json");
        for p in [&ov1_a, &ov1_b, &ov2] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        let eos_new = json!({"EOSEmu": {"User": {"EpicId": "AAA1", "ProductUserId": "BBB1"}}}).to_string();
        let eos_old = json!({"epicid": "aaa1", "productuserid": "ccc2"}).to_string();
        fs::write(&ov1_a, &eos_new).unwrap();
        fs::write(&ov1_b, &eos_new).unwrap(); // same-slot copy must not false-positive
        fs::write(&ov2, &eos_old).unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string(), "Player2".to_string()];
        let warnings = collect_warnings(&mk_ctx(&cfg, &base, &game_dir, &profs, true));
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().any(|w| w.contains("Duplicate SteamID 76561198123456789")));
        assert!(warnings.iter().any(|w| w.contains("Duplicate EOS EpicId 'aaa1'")));
    }

    #[test]
    fn skips_symlink_hook_files() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        let secret = dir.path().join("outside.py");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(&secret, "HOST = '10.200.1.1'\n").unwrap();
        std::os::unix::fs::symlink(&secret, game_dir.join("link_hook.py")).unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string()];
        let warnings = collect_warnings(&mk_ctx(&cfg, &base, &game_dir, &profs, false));
        assert!(warnings.is_empty());
    }
}
