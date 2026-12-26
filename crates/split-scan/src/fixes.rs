//! Layered, case-insensitive game fix catalog, matcher, and declarative pre-flight checks.

use crate::pe_version::extract_pe_version_info;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const FIX_SCHEMA_VER: u32 = 1;
const MAX_JSON_READ_BYTES: u64 = 512 * 1024;
const MAX_PE_READ_BYTES: u64 = 48 * 1024 * 1024;
const MAX_RECIPE_BYTES: u64 = 1024 * 1024;
const MAX_SCAN_DEPTH: usize = 6;

const BUILTIN_RECIPES: [&str; 3] = [
    include_str!("../../../recipes/cod-bo2-plutonium.json"),
    include_str!("../../../recipes/dead-island-2.json"),
    include_str!("../../../recipes/minecraft-java.json"),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FixMatchRule {
    #[serde(default)]
    pub steam_appids: Vec<u64>,
    #[serde(default)]
    pub gog_ids: Vec<String>,
    #[serde(default)]
    pub epic_ids: Vec<String>,
    #[serde(default)]
    pub umu_ids: Vec<String>,
    #[serde(default)]
    pub exe_names: Vec<String>,
    #[serde(default)]
    pub pe_product_names: Vec<String>,
    #[serde(default)]
    pub pe_original_filenames: Vec<String>,
    #[serde(default)]
    pub required_files: Vec<String>,
    #[serde(default)]
    pub any_files: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FixVariant {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub copy_files: Vec<Value>,
    #[serde(default)]
    pub patches: Vec<Value>,
    #[serde(default)]
    pub delete_on_close: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FixCheck {
    JsonMinInt {
        file: String,
        field: String,
        min: i64,
        #[serde(default = "default_warn")]
        severity: String,
        message: String,
        #[serde(default)]
        fix_hint: Option<String>,
    },
    FileExists {
        file: String,
        #[serde(default = "default_info")]
        severity: String,
        message: String,
        #[serde(default)]
        fix_hint: Option<String>,
    },
    FileMissingWarn {
        file: String,
        #[serde(default = "default_warn")]
        severity: String,
        message: String,
        #[serde(default)]
        fix_hint: Option<String>,
    },
    WarnIfNetnsOffWithIp {
        ip: String,
        #[serde(default = "default_warn")]
        severity: String,
        message: String,
        #[serde(default)]
        fix_hint: Option<String>,
    },
    RequireArgsFlag {
        flag: String,
        #[serde(default = "default_warn")]
        severity: String,
        message: String,
        #[serde(default)]
        fix_hint: Option<String>,
    },
}

fn default_warn() -> String {
    "warn".to_owned()
}

fn default_info() -> String {
    "info".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FixRecipe {
    #[serde(default = "default_schema_ver")]
    pub schema_ver: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "match")]
    pub match_rule: FixMatchRule,
    #[serde(default)]
    pub variants: Vec<FixVariant>,
    #[serde(default)]
    pub checks: Vec<FixCheck>,
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub copy_files: Vec<Value>,
    #[serde(default)]
    pub patches: Vec<Value>,
    #[serde(default)]
    pub delete_on_close: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

fn default_schema_ver() -> u32 {
    FIX_SCHEMA_VER
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchTier {
    Exact,
    High,
    Metadata,
    Suggested,
    NoMatch,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckResult {
    pub severity: String,
    pub passed: bool,
    pub message: String,
    pub fix_hint: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvaluatedFix {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub tier: MatchTier,
    pub confidence: u8,
    pub needs_confirmation: bool,
    pub reasons: Vec<String>,
    pub variants: Vec<FixVariant>,
    pub checks: Vec<CheckResult>,
    pub has_errors: bool,
    pub has_warnings: bool,
    pub notes: String,
    pub can_apply: bool,
}

#[derive(Debug, Clone, Default)]
pub struct GameProbe {
    pub game_root: PathBuf,
    pub overlay_dirs: Vec<PathBuf>,
    pub display_name: String,
    pub exe_rel: Option<String>,
    pub args: String,
    pub netns: bool,
    pub steam_appids: BTreeSet<u64>,
    pub gog_ids: BTreeSet<String>,
    pub epic_ids: BTreeSet<String>,
    pub umu_ids: BTreeSet<String>,
    pub exe_names: BTreeSet<String>,
    pub pe_product_names: BTreeSet<String>,
    pub pe_original_filenames: BTreeSet<String>,
    pub hook_text: String,
}

pub fn valid_fix_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with(['.', '-'])
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn normalize_title(raw: &str) -> String {
    let mut s = raw.to_ascii_lowercase();
    for noise in [
        "(split-screen)",
        "goty",
        "game of the year",
        "definitive edition",
        "remastered",
        "enhanced edition",
        "deluxe edition",
        "(mp)",
        "(zm)",
        "(zombies)",
    ] {
        s = s.replace(noise, " ");
    }
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Resolves a relative path case-insensitively inside `root`, rejecting traversal and symlinks.
#[must_use]
pub fn resolve_ci_path(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return None;
    }
    let norm = rel.replace('\\', "/");
    if norm.starts_with('/') {
        return None;
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let mut cur = root.to_path_buf();
    let mut walked = 0usize;
    for part in norm.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        let exact = cur.join(part);
        let next = if let Ok(meta) = fs::symlink_metadata(&exact) {
            if meta.file_type().is_symlink() {
                return None;
            }
            exact
        } else {
            let rd = fs::read_dir(&cur).ok()?;
            let mut found = None;
            for ent in rd.flatten() {
                let name = ent.file_name();
                if name.to_string_lossy().eq_ignore_ascii_case(part) {
                    let cand = ent.path();
                    if fs::symlink_metadata(&cand).is_ok_and(|m| !m.file_type().is_symlink()) {
                        found = Some(cand);
                    }
                    break;
                }
            }
            found?
        };
        cur = next;
        walked += 1;
    }
    if walked == 0 {
        None
    } else {
        let has_parent = cur.components().any(|c| matches!(c, Component::ParentDir));
        (!has_parent).then_some(cur)
    }
}

fn resolve_across_roots(probe: &GameProbe, rel: &str) -> Option<PathBuf> {
    for ovl in &probe.overlay_dirs {
        if let Some(p) = resolve_ci_path(ovl, rel) {
            return Some(p);
        }
    }
    resolve_ci_path(&probe.game_root, rel)
}

fn read_small_regular(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read(path).ok()
}

fn parse_ini_appids(text: &str, out: &mut BTreeSet<u64>) {
    let clean = text.strip_prefix('\u{feff}').unwrap_or(text);
    for ln in clean.lines() {
        if let Some((k, v)) = ln.split_once('=') {
            let kl = k.trim().to_ascii_lowercase();
            if matches!(kl.as_str(), "appid" | "realappid") {
                let raw = v.split([';', '#']).next().unwrap_or("").trim();
                if let Ok(id) = raw.parse::<u64>()
                    && id > 0
                {
                    out.insert(id);
                }
            }
        }
    }
}

fn inspect_pe_metadata(exe_path: &Path, probe: &mut GameProbe) {
    let Some(bytes) = read_small_regular(exe_path, MAX_PE_READ_BYTES) else {
        return;
    };
    if let Some(vi) = extract_pe_version_info(&bytes) {
        if let Some(pn) = vi.product_name {
            probe.pe_product_names.insert(pn.to_ascii_lowercase());
        }
        if let Some(of) = vi.original_filename {
            probe.pe_original_filenames.insert(of.to_ascii_lowercase());
        }
    }
}

fn probe_walk_dir(cur: &Path, depth: usize, probe: &mut GameProbe) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        if meta.is_dir() {
            if lower == ".egstore"
                && let Ok(erd) = fs::read_dir(&p)
            {
                for m_ent in erd.flatten() {
                    let mp = m_ent.path();
                    if mp
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("manifest"))
                        && let Some(raw) = read_small_regular(&mp, MAX_JSON_READ_BYTES)
                        && let Ok(v) = serde_json::from_slice::<Value>(&raw)
                        && let Some(app) = v.get("AppName").and_then(Value::as_str)
                        && !app.trim().is_empty()
                    {
                        probe.epic_ids.insert(app.trim().to_ascii_lowercase());
                    }
                }
            }
            probe_walk_dir(&p, depth + 1, probe);
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        if lower == "steam_appid.txt" {
            if let Some(raw) = read_small_regular(&p, 4096)
                && let Some(tok) = String::from_utf8_lossy(&raw).split_whitespace().next()
                && let Ok(id) = tok.parse::<u64>()
                && id > 0
            {
                probe.steam_appids.insert(id);
            }
        } else if matches!(lower.as_str(), "steam_emu.ini" | "coldclientloader.ini") {
            if let Some(raw) = read_small_regular(&p, 65_536) {
                parse_ini_appids(&String::from_utf8_lossy(&raw), &mut probe.steam_appids);
            }
        } else if lower.starts_with("goggame-") && lower.ends_with(".info") {
            if let Some(raw) = read_small_regular(&p, MAX_JSON_READ_BYTES)
                && let Ok(v) = serde_json::from_slice::<Value>(&raw)
                && let Some(gid) = v.get("gameId").and_then(Value::as_str)
                && !gid.trim().is_empty()
            {
                probe.gog_ids.insert(gid.trim().to_owned());
            }
        } else if lower == "nemirtingasepicemu.json" {
            if let Some(raw) = read_small_regular(&p, MAX_JSON_READ_BYTES)
                && let Ok(v) = serde_json::from_slice::<Value>(&raw)
            {
                let aid = v
                    .get("EOSEmu")
                    .and_then(|e| e.get("Application"))
                    .and_then(|a| a.get("AppId"))
                    .and_then(Value::as_str)
                    .or_else(|| v.get("appid").and_then(Value::as_str));
                if let Some(s) = aid.map(str::trim).filter(|s| !s.is_empty()) {
                    probe.epic_ids.insert(s.to_ascii_lowercase());
                }
            }
        } else if lower.ends_with(".exe") && depth <= 3 {
            probe.exe_names.insert(lower.clone());
            if !lower.contains("unins") && !lower.contains("crash") && !lower.contains("redist") {
                inspect_pe_metadata(&p, probe);
            }
        }
    }
}

fn check_heroic_manifests(home: &Path, probe: &mut GameProbe) {
    let target = probe
        .game_root
        .to_string_lossy()
        .trim_end_matches('/')
        .to_owned();
    if target.is_empty() {
        return;
    }
    let gog_idx = home.join(".config/heroic/gog_store/installed.json");
    if let Some(raw) = read_small_regular(&gog_idx, 2 * 1024 * 1024)
        && let Ok(v) = serde_json::from_slice::<Value>(&raw)
        && let Some(arr) = v.get("installed").and_then(Value::as_array)
    {
        for item in arr {
            let ip = item
                .get("install_path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_end_matches('/');
            if !ip.is_empty()
                && ip == target
                && let Some(gid) = item.get("appName").and_then(Value::as_str)
            {
                probe.gog_ids.insert(gid.to_owned());
            }
        }
    }
    let leg_idx = home.join(".config/heroic/legendaryConfig/legendary/installed.json");
    if let Some(raw) = read_small_regular(&leg_idx, 2 * 1024 * 1024)
        && let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&raw)
    {
        for (app_name, entry) in map {
            let ip = entry
                .get("install_path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_end_matches('/');
            if !ip.is_empty() && ip == target {
                probe.epic_ids.insert(app_name.to_ascii_lowercase());
            }
        }
    }
}

/// Parses an offline `umu-database.csv` snapshot to enrich `umu_ids` by codename or exe string.
fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.trim_end_matches('\r').chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                chars.next();
                cur.push('"');
            }
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => fields.push(std::mem::take(&mut cur)),
            other => cur.push(other),
        }
    }
    fields.push(cur);
    fields
}

pub fn enrich_from_umu_csv(csv_text: &str, probe: &mut GameProbe) {
    let mut lines = csv_text.lines();
    let _header = lines.next();
    for line in lines {
        let owned_cols: Vec<String> = parse_csv_line(line);
        let cols: Vec<&str> = owned_cols.iter().map(|s| s.trim()).collect();
        if cols.len() < 4 {
            continue;
        }
        let codename = cols[2].to_ascii_lowercase();
        let umu_id = cols[3].to_ascii_lowercase();
        if !umu_id.starts_with("umu-") {
            continue;
        }
        let exe_col = cols
            .get(6)
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let codename_hit = !codename.is_empty()
            && (probe.gog_ids.iter().any(|g| g.eq_ignore_ascii_case(&codename))
                || probe.epic_ids.iter().any(|e| e.eq_ignore_ascii_case(&codename)));
        let exe_hit = !exe_col.is_empty()
            && probe
                .exe_names
                .iter()
                .any(|exe| exe_col.split(';').any(|tok| tok.trim() == exe));
        if codename_hit || exe_hit {
            probe.umu_ids.insert(umu_id);
        }
    }
}

fn check_local_umu_db(home: &Path, probe: &mut GameProbe) {
    for rel_root in [
        ".local/share/lutris/runners/wine",
        ".local/share/Steam/compatibilitytools.d",
    ] {
        let dir = home.join(rel_root);
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in rd.flatten() {
            let csv = ent.path().join("protonfixes/umu-database.csv");
            if let Some(raw) = read_small_regular(&csv, 4 * 1024 * 1024) {
                enrich_from_umu_csv(&String::from_utf8_lossy(&raw), probe);
                return;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_probe(
    game_root: &Path,
    overlay_dirs: Vec<PathBuf>,
    display_name: String,
    exe_rel: Option<String>,
    cfg_steam_appid: Option<u64>,
    args: String,
    netns: bool,
    hook_text: String,
    home: Option<&Path>,
) -> GameProbe {
    let mut probe = GameProbe {
        game_root: game_root.to_path_buf(),
        overlay_dirs,
        display_name,
        exe_rel: exe_rel.clone(),
        args,
        netns,
        hook_text,
        ..GameProbe::default()
    };
    if let Some(id) = cfg_steam_appid.filter(|&v| v > 0) {
        probe.steam_appids.insert(id);
        probe.umu_ids.insert(format!("umu-{id}"));
    }
    if let Some(rel) = exe_rel.as_deref() {
        let bn = rel
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(rel)
            .to_ascii_lowercase();
        if !bn.is_empty() {
            probe.exe_names.insert(bn);
        }
        if let Some(full) = resolve_across_roots(&probe, rel) {
            inspect_pe_metadata(&full, &mut probe);
        }
    }
    if game_root.is_dir() {
        probe_walk_dir(game_root, 0, &mut probe);
    }
    let ovls = probe.overlay_dirs.clone();
    for ovl in ovls {
        if ovl.is_dir() {
            probe_walk_dir(&ovl, 0, &mut probe);
        }
    }
    if let Some(h) = home {
        check_heroic_manifests(h, &mut probe);
        check_local_umu_db(h, &mut probe);
    }
    probe
}

fn contains_ip_token(text: &str, ip: &str) -> bool {
    if ip.is_empty() {
        return false;
    }
    let bytes = text.as_bytes();
    let needle = ip.as_bytes();
    let mut start = 0;
    while let Some(rel) = text[start..].find(ip) {
        let pos = start + rel;
        let before_ok = pos == 0 || (!bytes[pos - 1].is_ascii_digit() && bytes[pos - 1] != b'.');
        let after = pos + needle.len();
        let after_ok =
            after >= bytes.len() || (!bytes[after].is_ascii_digit() && bytes[after] != b'.');
        if before_ok && after_ok {
            return true;
        }
        start = pos + needle.len();
    }
    false
}

fn read_json_field_i64(val: &Value, field: &str) -> Option<i64> {
    let mut cur = val;
    for seg in field.split('.') {
        cur = cur.get(seg)?;
    }
    match cur {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn evaluate_checks(recipe: &FixRecipe, probe: &GameProbe) -> Vec<CheckResult> {
    let mut out = Vec::with_capacity(recipe.checks.len());
    for chk in &recipe.checks {
        match chk {
            FixCheck::JsonMinInt {
                file,
                field,
                min,
                severity,
                message,
                fix_hint,
            } => {
                if let Some(fp) = resolve_across_roots(probe, file)
                    && let Some(raw) = read_small_regular(&fp, MAX_JSON_READ_BYTES)
                    && let Ok(val) = serde_json::from_slice::<Value>(&raw)
                    && let Some(found) = read_json_field_i64(&val, field)
                {
                    let passed = found >= *min;
                    out.push(CheckResult {
                        severity: severity.clone(),
                        passed,
                        message: message.clone(),
                        fix_hint: fix_hint.clone(),
                        detail: Some(format!("{} {field}={found} (min {min})", fp.display())),
                    });
                } else {
                    out.push(CheckResult {
                        severity: "info".to_owned(),
                        passed: true,
                        message: message.clone(),
                        fix_hint: None,
                        detail: Some(format!("{file} not found (skipped)")),
                    });
                }
            }
            FixCheck::FileExists {
                file,
                severity,
                message,
                fix_hint,
            }
            | FixCheck::FileMissingWarn {
                file,
                severity,
                message,
                fix_hint,
            } => {
                let found = resolve_across_roots(probe, file);
                out.push(CheckResult {
                    severity: severity.clone(),
                    passed: found.is_some(),
                    message: message.clone(),
                    fix_hint: fix_hint.clone(),
                    detail: found.map(|p| p.display().to_string()),
                });
            }
            FixCheck::WarnIfNetnsOffWithIp {
                ip,
                severity,
                message,
                fix_hint,
            } => {
                let hit = !probe.netns
                    && (contains_ip_token(&probe.args, ip)
                        || contains_ip_token(&probe.hook_text, ip));
                out.push(CheckResult {
                    severity: severity.clone(),
                    passed: !hit,
                    message: message.clone(),
                    fix_hint: fix_hint.clone(),
                    detail: hit.then(|| format!("netns=false with {ip}")),
                });
            }
            FixCheck::RequireArgsFlag {
                flag,
                severity,
                message,
                fix_hint,
            } => {
                let ok = probe
                    .args
                    .split_whitespace()
                    .any(|tok| tok.eq_ignore_ascii_case(flag));
                out.push(CheckResult {
                    severity: severity.clone(),
                    passed: ok,
                    message: message.clone(),
                    fix_hint: fix_hint.clone(),
                    detail: (!ok).then(|| format!("missing {flag}")),
                });
            }
        }
    }
    out
}

pub fn evaluate_recipe(recipe: &FixRecipe, source: &str, probe: &GameProbe) -> EvaluatedFix {
    let m = &recipe.match_rule;
    let mut tier = MatchTier::NoMatch;
    let mut confidence = 0u8;
    let mut reasons = Vec::new();

    if let Some(id) = m.steam_appids.iter().find(|id| probe.steam_appids.contains(id)) {
        tier = MatchTier::Exact;
        confidence = 100;
        reasons.push(format!("Steam AppID {id}"));
    }
    if let Some(id) = m
        .gog_ids
        .iter()
        .find(|id| probe.gog_ids.iter().any(|g| g.eq_ignore_ascii_case(id)))
    {
        tier = MatchTier::Exact;
        confidence = 100;
        reasons.push(format!("GOG ID {id}"));
    }
    if let Some(id) = m
        .epic_ids
        .iter()
        .find(|id| probe.epic_ids.iter().any(|e| e.eq_ignore_ascii_case(id)))
    {
        tier = MatchTier::Exact;
        confidence = 100;
        reasons.push(format!("Epic ID {id}"));
    }
    if let Some(id) = m
        .umu_ids
        .iter()
        .find(|id| probe.umu_ids.iter().any(|u| u.eq_ignore_ascii_case(id)))
    {
        tier = MatchTier::Exact;
        confidence = 100;
        reasons.push(format!("UMU ID {id}"));
    }

    let exe_hit = m
        .exe_names
        .iter()
        .find(|e| probe.exe_names.contains(&e.to_ascii_lowercase()));
    let req_ok = !m.required_files.is_empty()
        && m.required_files
            .iter()
            .all(|f| resolve_across_roots(probe, f).is_some());
    let any_hit = m
        .any_files
        .iter()
        .find(|f| resolve_across_roots(probe, f).is_some());

    if let Some(eh) = exe_hit {
        if req_ok {
            let mut score = 88u8;
            if let Some(ah) = any_hit {
                score = 92;
                reasons.push(format!("EXE {eh} + required + {ah}"));
            } else {
                reasons.push(format!("EXE {eh} + required files"));
            }
            if score > confidence {
                tier = MatchTier::High;
                confidence = score;
            }
        } else if m.required_files.is_empty() && let Some(ah) = any_hit {
            if 85 > confidence {
                tier = MatchTier::High;
                confidence = 85;
            }
            reasons.push(format!("EXE {eh} + {ah}"));
        }
    }

    let pe_prod_hit = m.pe_product_names.iter().find(|want| {
        let wl = want.to_ascii_lowercase();
        probe.pe_product_names.iter().any(|got| got.contains(&wl))
    });
    let pe_orig_hit = m.pe_original_filenames.iter().find(|want| {
        let wl = want.to_ascii_lowercase();
        probe.pe_original_filenames.contains(&wl)
    });
    if pe_prod_hit.is_some() || pe_orig_hit.is_some() {
        let sc = if m.required_files.is_empty() || req_ok {
            70
        } else {
            50
        };
        if sc > confidence {
            tier = MatchTier::Metadata;
            confidence = sc;
        }
        if let Some(pp) = pe_prod_hit {
            reasons.push(format!("PE ProductName: {pp}"));
        }
        if let Some(po) = pe_orig_hit {
            reasons.push(format!("PE OriginalFilename: {po}"));
        }
    }

    let norm_disp = normalize_title(&probe.display_name);
    let norm_folder = probe
        .game_root
        .file_name()
        .map(|s| normalize_title(&s.to_string_lossy()))
        .unwrap_or_default();
    if tier == MatchTier::NoMatch
        && let Some(al) = m.aliases.iter().find(|al| {
            let na = normalize_title(al);
            !na.is_empty() && (norm_disp.contains(&na) || norm_folder.contains(&na))
        })
    {
        tier = MatchTier::Suggested;
        confidence = 35;
        reasons.push(format!("Alias: {al}"));
    }

    let checks = if tier != MatchTier::NoMatch {
        evaluate_checks(recipe, probe)
    } else {
        Vec::new()
    };
    let has_errors = checks.iter().any(|c| !c.passed && c.severity == "error");
    let has_warnings = checks.iter().any(|c| !c.passed && c.severity == "warn");
    let can_apply = !recipe.variants.is_empty()
        || !recipe.settings.is_empty()
        || recipe.args.is_some()
        || !recipe.env.is_empty()
        || !recipe.patches.is_empty()
        || !recipe.copy_files.is_empty();

    EvaluatedFix {
        id: recipe.id.clone(),
        name: recipe.name.clone(),
        description: recipe.description.clone(),
        source: source.to_owned(),
        tier,
        confidence,
        needs_confirmation: tier == MatchTier::Suggested,
        reasons,
        variants: recipe.variants.clone(),
        checks,
        has_errors,
        has_warnings,
        notes: recipe.notes.clone(),
        can_apply,
    }
}

/// Loads embedded built-in recipes and merges validated overrides from `user_recipes_dir`.
#[must_use]
pub fn load_catalog(user_recipes_dir: Option<&Path>) -> Vec<(String, FixRecipe)> {
    let mut map: BTreeMap<String, (String, FixRecipe)> = BTreeMap::new();
    for raw in BUILTIN_RECIPES {
        if let Ok(rec) = serde_json::from_str::<FixRecipe>(raw)
            && rec.schema_ver == FIX_SCHEMA_VER
            && valid_fix_id(&rec.id)
        {
            map.insert(rec.id.clone(), ("builtin".to_owned(), rec));
        }
    }
    if let Some(dir) = user_recipes_dir
        && dir.is_dir()
        && let Ok(rd) = fs::read_dir(dir)
    {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .is_none_or(|e| !e.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            if let Some(raw) = read_small_regular(&p, MAX_RECIPE_BYTES)
                && let Ok(rec) = serde_json::from_slice::<FixRecipe>(&raw)
                && rec.schema_ver == FIX_SCHEMA_VER
                && valid_fix_id(&rec.id)
            {
                map.insert(rec.id.clone(), ("local".to_owned(), rec));
            }
        }
    }
    map.into_values().collect()
}

pub fn match_catalog(catalog: &[(String, FixRecipe)], probe: &GameProbe) -> Vec<EvaluatedFix> {
    let mut results: Vec<EvaluatedFix> = catalog
        .iter()
        .map(|(src, rec)| evaluate_recipe(rec, src, probe))
        .collect();
    results.sort_by(|a, b| {
        b.confidence
            .cmp(&a.confidence)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    results
}

/// Concrete `ManifestImporter` converting `FixRecipe` JSON into canonical `GameManifest`.
#[derive(Debug, Default, Clone, Copy)]
pub struct FixRecipeImporter;

impl crate::traits::ManifestImporter for FixRecipeImporter {
    fn can_import(&self, raw: &str) -> bool {
        let Ok(v) = serde_json::from_str::<Value>(raw) else {
            return false;
        };
        v.get("id").and_then(Value::as_str).is_some()
            && v.get("name").and_then(Value::as_str).is_some()
            && (v.get("schema_ver").is_some() || v.get("match").is_some())
    }

    fn import(&self, raw: &str) -> Result<crate::manifest::GameManifest, crate::traits::ScanError> {
        let recipe: FixRecipe = serde_json::from_str(raw)
            .map_err(|e| crate::traits::ScanError::Parse(e.to_string()))?;
        if recipe.schema_ver != FIX_SCHEMA_VER {
            return Err(crate::traits::ScanError::UnsupportedSchema(recipe.schema_ver));
        }
        if !valid_fix_id(&recipe.id) {
            return Err(crate::traits::ScanError::Parse(format!(
                "Invalid fix recipe id: {}",
                recipe.id
            )));
        }

        let executable = recipe
            .match_rule
            .exe_names
            .first()
            .map(PathBuf::from)
            .unwrap_or_default();
        let mut backends = Vec::new();
        if let Some(&appid) = recipe.match_rule.steam_appids.first() {
            let force_offline = recipe
                .settings
                .get("goldberg_mode")
                .and_then(Value::as_str)
                .is_some_and(|m| m != "none");
            backends.push(crate::manifest::BackendSpec::SteamLan {
                app_id: u32::try_from(appid).ok(),
                force_offline,
            });
        }
        if recipe
            .settings
            .get("eos_mode")
            .and_then(Value::as_str)
            .is_some_and(|m| m != "none")
        {
            backends.push(crate::manifest::BackendSpec::EosLan {
                product_id: recipe.match_rule.epic_ids.first().cloned(),
                sandbox_id: None,
            });
        }
        if recipe
            .settings
            .get("galaxy_mode")
            .and_then(Value::as_str)
            .is_some_and(|m| m != "none")
        {
            backends.push(crate::manifest::BackendSpec::GalaxyLan {
                product_id: recipe.match_rule.gog_ids.first().cloned(),
            });
        }
        let launch_args = recipe
            .args
            .as_deref()
            .map(|s| s.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        let env_overrides = recipe.env.into_iter().collect();
        let notes = if recipe.notes.trim().is_empty() {
            None
        } else {
            Some(recipe.notes)
        };

        Ok(crate::manifest::GameManifest {
            schema_ver: crate::manifest::CURRENT_SCHEMA_VER,
            id: recipe.id,
            name: recipe.name,
            executable,
            arch: crate::manifest::BinaryArch::Unknown,
            engine: crate::manifest::EngineKind::Unknown,
            backends,
            launch_args,
            env_overrides,
            save_rules: Vec::new(),
            input: crate::manifest::InputProfile::default(),
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix_recipe_importer_converts_builtin_recipes_to_manifest() {
        use crate::traits::ManifestImporter;
        let importer = FixRecipeImporter;
        let raw = include_str!("../../../recipes/dead-island-2.json");
        assert!(importer.can_import(raw));
        let manifest = importer.import(raw).expect("import dead-island-2");
        assert_eq!(manifest.id, "dead-island-2");
        assert_eq!(manifest.executable, PathBuf::from("deadisland-win64-shipping.exe"));
        assert!(!manifest.launch_args.is_empty());
        assert!(manifest.backends.iter().any(|b| matches!(
            b,
            crate::manifest::BackendSpec::SteamLan { app_id: Some(934700), force_offline: true }
        )));
        assert!(manifest.backends.iter().any(|b| matches!(
            b,
            crate::manifest::BackendSpec::EosLan { .. }
        )));

        let bad_schema = r#"{"schema_ver": 99, "id": "demo", "name": "Demo"}"#;
        assert!(matches!(
            importer.import(bad_schema),
            Err(crate::traits::ScanError::UnsupportedSchema(99))
        ));
    }

    #[test]
    fn builtin_catalog_loads_cleanly() {
        let cat = load_catalog(None);
        assert_eq!(cat.len(), 3);
        assert!(cat.iter().any(|(_, r)| r.id == "cod-bo2-plutonium"));
        assert!(cat.iter().any(|(_, r)| r.id == "dead-island-2"));
        assert!(cat.iter().any(|(_, r)| r.id == "minecraft-java"));
    }

    #[test]
    fn resolve_ci_path_handles_case_and_blocks_traversal() {
        let td = tempfile::tempdir().unwrap();
        let info = td.path().join("plutonium/info.json");
        fs::create_dir_all(info.parent().unwrap()).unwrap();
        fs::write(&info, r#"{"revision": 4822}"#).unwrap();

        assert!(resolve_ci_path(td.path(), "Plutonium/INFO.JSON").is_some());
        assert!(resolve_ci_path(td.path(), "../secret").is_none());
        assert!(resolve_ci_path(td.path(), "/etc/passwd").is_none());
        assert!(resolve_ci_path(td.path(), "C:\\Windows\\win.ini").is_none());
    }

    #[test]
    fn bo2_plutonium_matches_and_catches_r4822_and_netns_warning() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("Black Ops II");
        let ovl = td.path().join("overlay");
        fs::create_dir_all(root.join("zone/all")).unwrap();
        fs::write(root.join("zone/all/common_mp.ff"), b"ff").unwrap();
        fs::create_dir_all(ovl.join("plutonium")).unwrap();
        fs::write(ovl.join("plutonium/plutonium-bootstrapper-win32.exe"), b"MZ").unwrap();
        fs::write(ovl.join("plutonium/info.json"), r#"{"revision":4822}"#).unwrap();

        let probe = build_probe(
            &root,
            vec![ovl.clone()],
            "Call of Duty: Black Ops II (MP)".to_owned(),
            Some("plutonium/plutonium-bootstrapper-win32.exe".to_owned()),
            None,
            "t6mp -name P1".to_owned(),
            false,
            "target = 10.200.1.1:4976".to_owned(),
            None,
        );
        let cat = load_catalog(None);
        let bo2 = match_catalog(&cat, &probe)
            .into_iter()
            .find(|e| e.id == "cod-bo2-plutonium")
            .unwrap();
        assert_eq!(bo2.tier, MatchTier::High);
        assert!(bo2.confidence >= 88);
        assert!(bo2.has_errors, "should catch revision 4822 < 5202");
        assert!(bo2.has_warnings, "should catch 10.200.1.1 + missing -lan");

        fs::write(ovl.join("plutonium/info.json"), r#"{"revision":5369}"#).unwrap();
        let probe_ok = build_probe(
            &root,
            vec![ovl],
            "Call of Duty: Black Ops II (MP)".to_owned(),
            Some("plutonium/plutonium-bootstrapper-win32.exe".to_owned()),
            None,
            "t6mp -lan -name P1".to_owned(),
            true,
            String::new(),
            None,
        );
        let bo2_ok = match_catalog(&cat, &probe_ok)
            .into_iter()
            .find(|e| e.id == "cod-bo2-plutonium")
            .unwrap();
        assert!(!bo2_ok.has_errors);
        assert!(!bo2_ok.has_warnings);
    }

    #[test]
    fn tier1_steam_gog_epic_umu_and_tier4_alias_fallback() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("random_folder");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("steam_appid.txt"), "934700\n").unwrap();
        fs::write(root.join("goggame-12345.info"), r#"{"gameId":"12345"}"#).unwrap();
        fs::write(
            root.join("NemirtingasEpicEmu.json"),
            r#"{"EOSEmu":{"Application":{"AppId":"dead-epic"}}}"#,
        )
        .unwrap();

        let mut probe = build_probe(
            &root,
            vec![],
            "Unknown".to_owned(),
            None,
            None,
            String::new(),
            true,
            String::new(),
            None,
        );
        assert!(probe.steam_appids.contains(&934700));
        assert!(probe.gog_ids.contains("12345"));
        assert!(probe.epic_ids.contains("dead-epic"));
        enrich_from_umu_csv(
            "TITLE,STORE,CODENAME,UMU_ID,ACR,NOTE,EXE\nDI2,egs,dead-epic,umu-934700,, ,di2.exe\n",
            &mut probe,
        );
        assert!(probe.umu_ids.contains("umu-934700"));

        let cat = load_catalog(None);
        let di2 = match_catalog(&cat, &probe)
            .into_iter()
            .find(|e| e.id == "dead-island-2")
            .unwrap();
        assert_eq!(di2.tier, MatchTier::Exact);
        assert_eq!(di2.confidence, 100);

        let sug_probe = build_probe(
            td.path(),
            vec![],
            "My BO2 Copy".to_owned(),
            None,
            None,
            String::new(),
            false,
            String::new(),
            None,
        );
        let bo2_sug = match_catalog(&cat, &sug_probe)
            .into_iter()
            .find(|e| e.id == "cod-bo2-plutonium")
            .unwrap();
        assert_eq!(bo2_sug.tier, MatchTier::Suggested);
        assert!(bo2_sug.needs_confirmation);
        assert!(!contains_ip_token("127.0.0.1", ""));
        assert!(contains_ip_token("host=127.0.0.1;", "127.0.0.1"));
        assert!(!contains_ip_token("host=127.0.0.10;", "127.0.0.1"));
    }
}
