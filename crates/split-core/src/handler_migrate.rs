// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Migration from legacy v1 JSON recipes/handlers to `splitgames.recipe/v2` (`recipe.toml`).
//!
//! Original `.json` files are never overwritten or modified.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use split_handler_spec::{
    ConfigFormat, ConfigOp, ConfigRoot, ErrorCode, MixinRegistry, NetworkMode, OptionSpec,
    OptionType, RECIPE_V2_SCHEMA, ReadyExpr, RunnerKind, StoreKind, VfsStrategy,
    resolve_recipe_toml,
};

use crate::handler_plan::PlanError;
use crate::sysutil::{valid_slug, write_atomic};

const MAX_LEGACY_JSON_BYTES: u64 = 4 * 1024 * 1024;

pub const BUILTIN_V2_RECIPES: &[(&str, &str)] = &[
    (
        "cod-bo2-plutonium",
        include_str!("../../../recipes/cod-bo2-plutonium/recipe.toml"),
    ),
    (
        "dead-island-2",
        include_str!("../../../recipes/dead-island-2/recipe.toml"),
    ),
    (
        "minecraft-java",
        include_str!("../../../recipes/minecraft-java/recipe.toml"),
    ),
];

/// Returns the embedded v2 `recipe.toml` text for a built-in recipe slug, if any.
#[must_use]
pub fn builtin_recipe_v2_toml(slug: &str) -> Option<&'static str> {
    BUILTIN_V2_RECIPES
        .iter()
        .find(|(id, _)| *id == slug)
        .map(|(_, toml)| *toml)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationFileResult {
    pub source: PathBuf,
    pub output: PathBuf,
    pub slug: String,
    pub mixins: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationSummary {
    pub migrated: Vec<MigrationFileResult>,
}

#[derive(Debug, Clone)]
pub struct MigrationOutput {
    pub slug: String,
    pub toml: String,
    pub mixins: Vec<String>,
    pub warnings: Vec<String>,
}

fn read_regular_json_capped(path: &Path) -> Result<Vec<u8>, PlanError> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            let msg = if e.raw_os_error() == Some(nix::libc::ELOOP) {
                format!("Refusing symlink input: {}", path.display())
            } else {
                format!("Cannot open {}: {e}", path.display())
            };
            PlanError::new(ErrorCode::CapabilityDenied, "migrate_read", msg, None)
        })?;
    let meta = f.metadata().map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "migrate_read", e.to_string(), None)
    })?;
    if !meta.file_type().is_file() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_read",
            format!("Not a regular file: {}", path.display()),
            None,
        ));
    }
    if meta.len() > MAX_LEGACY_JSON_BYTES {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_read",
            format!("Input exceeds {MAX_LEGACY_JSON_BYTES} byte limit"),
            None,
        ));
    }
    let mut buf = Vec::new();
    f.take(MAX_LEGACY_JSON_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "migrate_read", e.to_string(), None)
        })?;
    if buf.len() as u64 > MAX_LEGACY_JSON_BYTES {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_read",
            format!("Input exceeds {MAX_LEGACY_JSON_BYTES} byte limit"),
            None,
        ));
    }
    Ok(buf)
}

fn normalize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 62 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() < 2 {
        "migrated-game".to_string()
    } else {
        out
    }
}

fn sanitize_option_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '_' {
            if out.is_empty() && lower.is_ascii_digit() {
                out.push('o');
            }
            out.push(lower);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
        if out.len() >= 40 {
            break;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "opt".to_string()
    } else {
        out
    }
}

fn sanitize_rel_exe(raw: &str) -> String {
    let cleaned = raw
        .trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string();
    let parts: Vec<&str> = cleaned
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.is_empty() {
        "game.exe".to_string()
    } else {
        parts.join("/")
    }
}

fn translate_legacy_args(raw: &str) -> (Vec<String>, Vec<String>) {
    let mut warnings = Vec::new();
    let toks = split_shlex_simple(raw);
    let mut out = Vec::with_capacity(toks.len());
    for tok in toks {
        let mut t = tok
            .replace("{iw}", "{tile.w}")
            .replace("{ih}", "{tile.h}")
            .replace("{ow}", "{tile.w}")
            .replace("{oh}", "{tile.h}")
            .replace("{slot}", "{seat}")
            .replace("{profile}", "Player{seat}")
            .replace("{player}", "Player{seat}");
        if t.contains("{gameroot}") {
            t = t.replace("{gameroot}", ".");
            warnings.push("Replaced legacy {gameroot} placeholder in launch.args with '.'.".to_string());
        }
        if t.contains("{steamid}") {
            t = t.replace("{steamid}", "0");
            warnings.push("Replaced legacy {steamid} placeholder in launch.args with '0'.".to_string());
        }
        out.push(t);
    }
    (out, warnings)
}

fn split_shlex_simple(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => {
                quote = None;
            }
            Some(_) if c == '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
            }
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn map_legacy_root(raw: Option<&str>) -> ConfigRoot {
    match raw.unwrap_or("game").trim().to_ascii_lowercase().as_str() {
        "windata" => ConfigRoot::Windata,
        "home" => ConfigRoot::Home,
        "prefix" => ConfigRoot::Prefix,
        _ => ConfigRoot::Game,
    }
}

fn bool_setting(map: &serde_json::Map<String, Value>, key: &str) -> bool {
    map.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn str_setting<'a>(map: &'a serde_json::Map<String, Value>, key: &str) -> &'a str {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

/// Converts a v1 JSON recipe or legacy handler JSON string into a validated `recipe.toml` v2 document.
pub fn migrate_v1_json_to_v2_toml(
    raw_json: &str,
    fallback_slug: Option<&str>,
) -> Result<MigrationOutput, PlanError> {
    let val: Value = serde_json::from_str(raw_json).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_parse",
            format!("Invalid v1 JSON: {e}"),
            None,
        )
    })?;
    let obj = val.as_object().ok_or_else(|| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_parse",
            "v1 recipe JSON root must be an object",
            None,
        )
    })?;

    let raw_id = obj
        .get("id")
        .and_then(Value::as_str)
        .or(fallback_slug)
        .unwrap_or("migrated-game");
    let slug = normalize_slug(raw_id);
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&slug)
        .chars()
        .take(120)
        .collect::<String>();

    let mut warnings = Vec::new();
    let mut settings = obj
        .get("settings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let mut options: Vec<OptionSpec> = Vec::new();
    let mut raw_args = obj
        .get("args")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_default();

    if let Some(variants) = obj.get("variants").and_then(Value::as_array)
        && !variants.is_empty()
    {
        let mut choices = Vec::new();
        for v in variants {
            if let Some(vid) = v.get("id").and_then(Value::as_str) {
                choices.push(vid.trim().to_string());
            }
        }
        if !choices.is_empty() {
            options.push(OptionSpec {
                id: "variant".to_string(),
                option_type: OptionType::Enum,
                default: Value::String(choices[0].clone()),
                label: "Game variant".to_string(),
                choices,
                min: None,
                max: None,
                pattern: None,
            });
            if let Some(first_var) = variants[0].as_object() {
                if let Some(vs) = first_var.get("settings").and_then(Value::as_object) {
                    for (k, v) in vs {
                        settings.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
                if raw_args.is_empty()
                    && let Some(va) = first_var.get("args").and_then(Value::as_str)
                {
                    raw_args = va.to_string();
                }
            }
            if variants.len() > 1 {
                warnings.push(format!(
                    "Mapped {} v1 variants into [[options]] id='variant'; review variant-specific args manually.",
                    variants.len()
                ));
            }
        }
    }

    let match_obj = obj.get("match").and_then(Value::as_object);
    let steam_appid = match_obj
        .and_then(|m| m.get("steam_appids"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_u64)
        .and_then(|u| u32::try_from(u).ok());
    let has_gog = match_obj
        .and_then(|m| m.get("gog_ids"))
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let has_epic = match_obj
        .and_then(|m| m.get("epic_ids"))
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let umu_id = match_obj
        .and_then(|m| m.get("umu_ids"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("umu-default"))
        .map(str::to_string);

    let mut exe_names: Vec<String> = match_obj
        .and_then(|m| m.get("exe_names"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let first_any_file = match_obj
        .and_then(|m| m.get("any_files"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str);

    let exe = first_any_file
        .filter(|p| p.to_ascii_lowercase().ends_with(".exe") || p.contains('/'))
        .or_else(|| exe_names.first().map(String::as_str))
        .map(sanitize_rel_exe)
        .unwrap_or_else(|| "game.exe".to_string());
    if exe_names.is_empty() {
        exe_names.push(
            exe.rsplit('/')
                .next()
                .unwrap_or(exe.as_str())
                .to_string(),
        );
    }

    let is_native = bool_setting(&settings, "native");
    let eos_mode = str_setting(&settings, "eos_mode");
    let gb_mode = str_setting(&settings, "goldberg_mode");
    let netns = bool_setting(&settings, "netns");
    let no_overlay = bool_setting(&settings, "no_overlay");
    let sony_xinput = bool_setting(&settings, "sony_xinput");

    let mut extends: Vec<String> = Vec::new();
    if is_native {
        if slug.contains("minecraft") {
            extends.push("game:minecraft-java@1".to_string());
        } else {
            extends.push("native:linux-sdl@1".to_string());
        }
    } else {
        if raw_args.contains("-ResX=") || raw_args.contains("-ResY=") {
            extends.push("engine:unreal4@1".to_string());
        }
        if eos_mode.eq_ignore_ascii_case("dll") {
            extends.push("net:eos-nemirtingas@2026".to_string());
        } else if gb_mode.eq_ignore_ascii_case("dll") {
            extends.push("net:gbe-fork-invites@2026".to_string());
        } else if gb_mode.eq_ignore_ascii_case("steamclient") {
            extends.push("net:gbe-coldclient@2026".to_string());
        }
        if sony_xinput || !is_native {
            extends.push("input:xinput-isolated@1".to_string());
        }
        extends.push("runtime:proton-umu@1".to_string());
    }

    let mut network_mode = if netns || gb_mode.eq_ignore_ascii_case("steamclient") {
        NetworkMode::VirtualLanOnly
    } else if eos_mode.eq_ignore_ascii_case("dll")
        || gb_mode.eq_ignore_ascii_case("dll")
        || slug.contains("minecraft")
        || raw_args.contains("-lan")
    {
        NetworkMode::Lan
    } else {
        NetworkMode::None
    };
    if extends.iter().any(|m| m == "net:gbe-coldclient@2026") {
        network_mode = NetworkMode::VirtualLanOnly;
    } else if extends
        .iter()
        .any(|m| matches!(m.as_str(), "net:eos-nemirtingas@2026" | "net:gbe-fork-invites@2026" | "game:minecraft-java@1"))
        && network_mode == NetworkMode::None
    {
        network_mode = NetworkMode::Lan;
    }

    let (launch_args, arg_warns) = translate_legacy_args(&raw_args);
    warnings.extend(arg_warns);

    let mut configs: Vec<ConfigOp> = Vec::new();
    let mut needs_windata_write = !is_native;
    if let Some(patches) = obj.get("patches").and_then(Value::as_array) {
        let mut grouped: BTreeMap<(u8, String, u8), BTreeMap<String, Value>> = BTreeMap::new();
        for (idx, p) in patches.iter().enumerate() {
            let Some(po) = p.as_object() else { continue };
            let ptype = po.get("type").and_then(Value::as_str).unwrap_or("");
            let root = map_legacy_root(po.get("root").and_then(Value::as_str));
            if root == ConfigRoot::Windata {
                needs_windata_write = true;
            }
            let file_raw = po.get("file").and_then(Value::as_str).unwrap_or("");
            let file = sanitize_rel_exe(file_raw);
            match ptype {
                "ini" => {
                    let sec = po.get("section").and_then(Value::as_str).unwrap_or("").trim();
                    let key = po.get("key").and_then(Value::as_str).unwrap_or("").trim();
                    if key.is_empty() {
                        warnings.push(format!("Skipped v1 ini patch[{idx}] with empty key."));
                        continue;
                    }
                    let full_key = if sec.is_empty() {
                        key.to_string()
                    } else {
                        format!("{sec}.{key}")
                    };
                    let val_s = po
                        .get("value")
                        .map(|v| match v {
                            Value::String(s) => translate_legacy_args(s).0.join(" "),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    let root_ord = match root {
                        ConfigRoot::Game => 0,
                        ConfigRoot::Windata => 1,
                        ConfigRoot::Home => 2,
                        ConfigRoot::Prefix => 3,
                    };
                    grouped
                        .entry((root_ord, file, 0))
                        .or_default()
                        .insert(full_key, Value::String(val_s));
                }
                "xml" => {
                    let xpath = po.get("xpath").and_then(Value::as_str).unwrap_or("").trim();
                    if xpath.is_empty() {
                        warnings.push(format!("Skipped v1 xml patch[{idx}] with empty xpath."));
                        continue;
                    }
                    let attr = po.get("attr").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                    let key = match attr {
                        Some(a) => format!("{xpath}@{a}"),
                        None => xpath.to_string(),
                    };
                    let val_s = po
                        .get("value")
                        .map(|v| match v {
                            Value::String(s) => translate_legacy_args(s).0.join(" "),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    let root_ord = match root {
                        ConfigRoot::Game => 0,
                        ConfigRoot::Windata => 1,
                        ConfigRoot::Home => 2,
                        ConfigRoot::Prefix => 3,
                    };
                    grouped
                        .entry((root_ord, file, 1))
                        .or_default()
                        .insert(key, Value::String(val_s));
                }
                other => {
                    warnings.push(format!(
                        "Legacy patch[{idx}] type='{other}' for '{file}' cannot be auto-converted; review manually."
                    ));
                }
            }
        }
        for ((root_ord, file, fmt_ord), set) in grouped {
            let root = match root_ord {
                1 => ConfigRoot::Windata,
                2 => ConfigRoot::Home,
                3 => ConfigRoot::Prefix,
                _ => ConfigRoot::Game,
            };
            let format = if fmt_ord == 1 {
                ConfigFormat::Xml
            } else {
                ConfigFormat::Ini
            };
            configs.push(ConfigOp {
                root,
                file,
                format,
                merge: Default::default(),
                set,
                ops: Vec::new(),
            });
        }
    }

    for hook_field in ["pre_hooks", "post_hooks"] {
        if let Some(arr) = obj.get(hook_field).and_then(Value::as_array)
            && !arr.is_empty()
        {
            warnings.push(format!(
                "Stripped {} legacy {hook_field} entry(s); v2 forbids shell hooks.",
                arr.len()
            ));
        }
    }
    if let Some(arr) = obj.get("copy_files").and_then(Value::as_array)
        && !arr.is_empty()
    {
        warnings.push(format!(
            "Skipped {} legacy copy_files entry(s); move assets into [[vfs.layers]].",
            arr.len()
        ));
    }

    let store = if steam_appid.is_some() || umu_id.is_some() {
        Some(StoreKind::Steam)
    } else if has_gog {
        Some(StoreKind::Gog)
    } else if has_epic {
        Some(StoreKind::Epic)
    } else {
        None
    };

    let runner = if is_native {
        RunnerKind::NativeLinux
    } else {
        RunnerKind::Umu
    };
    let (umu_gameid, umu_store) = if runner == RunnerKind::Umu {
        let gid = umu_id
            .or_else(|| steam_appid.map(|id| format!("umu-{id}")))
            .unwrap_or_else(|| format!("umu-{slug}"));
        let st = match store {
            Some(StoreKind::Gog) => "gog",
            Some(StoreKind::Epic) => "egs",
            _ => "steam",
        };
        (Some(gid), Some(st.to_string()))
    } else {
        (None, None)
    };

    // Keep options id deduplicated even if extended mixins add options.
    let mut seen_opts = BTreeSet::new();
    options.retain(|o| seen_opts.insert(sanitize_option_id(&o.id)));

    let mut fs_write = vec!["$SAVES".to_string()];
    if needs_windata_write {
        fs_write.push("$WINDATA".to_string());
    }

    let mut doc = toml_edit::DocumentMut::new();
    doc.insert("schema", toml_edit::value(RECIPE_V2_SCHEMA));
    if !extends.is_empty() {
        let mut arr = toml_edit::Array::new();
        for ext in &extends {
            arr.push(ext.as_str());
        }
        doc.insert("extends", toml_edit::Item::Value(toml_edit::Value::Array(arr)));
    }

    let mut meta = toml_edit::Table::new();
    meta.insert("slug", toml_edit::value(slug.as_str()));
    meta.insert("name", toml_edit::value(name.as_str()));
    meta.insert("version", toml_edit::value("2.0.0"));
    meta.insert("min_players", toml_edit::value(if is_native { 1 } else { 2 }));
    meta.insert("max_players", toml_edit::value(4));
    doc.insert("meta", toml_edit::Item::Table(meta));

    let mut match_tbl = toml_edit::Table::new();
    if let Some(appid) = steam_appid {
        match_tbl.insert("steam_appid", toml_edit::value(i64::from(appid)));
    }
    if let Some(st) = store {
        let st_str = match st {
            StoreKind::Steam => "steam",
            StoreKind::Gog => "gog",
            StoreKind::Epic => "epic",
            StoreKind::Itch => "itch",
            StoreKind::Local => "local",
        };
        match_tbl.insert("store", toml_edit::value(st_str));
    }
    let mut exe_arr = toml_edit::Array::new();
    for ex in &exe_names {
        exe_arr.push(ex.as_str());
    }
    match_tbl.insert("exe_names", toml_edit::Item::Value(toml_edit::Value::Array(exe_arr)));
    doc.insert("match", toml_edit::Item::Table(match_tbl));

    let mut caps = toml_edit::Table::new();
    let mut fr = toml_edit::Array::new();
    fr.push("$GAMEDIR");
    caps.insert("fs_read", toml_edit::Item::Value(toml_edit::Value::Array(fr)));
    let mut fw = toml_edit::Array::new();
    for w in &fs_write {
        fw.push(w.as_str());
    }
    caps.insert("fs_write", toml_edit::Item::Value(toml_edit::Value::Array(fw)));
    let net_str = match network_mode {
        NetworkMode::None => "none",
        NetworkMode::Loopback => "loopback",
        NetworkMode::Lan => "lan",
        NetworkMode::VirtualLanOnly => "virtual_lan_only",
        NetworkMode::Internet => "internet",
    };
    caps.insert("network", toml_edit::value(net_str));
    doc.insert("capabilities", toml_edit::Item::Table(caps));

    let mut launch = toml_edit::Table::new();
    launch.insert("exe", toml_edit::value(exe.as_str()));
    if let Some(gid) = &umu_gameid {
        launch.insert("umu_gameid", toml_edit::value(gid.as_str()));
    }
    if let Some(st) = &umu_store {
        launch.insert("umu_store", toml_edit::value(st.as_str()));
    }
    if !launch_args.is_empty() {
        let mut a_arr = toml_edit::Array::new();
        for a in &launch_args {
            a_arr.push(a.as_str());
        }
        launch.insert("args", toml_edit::Item::Value(toml_edit::Value::Array(a_arr)));
    }
    if !extends
        .iter()
        .any(|m| m.starts_with("engine:") || m.starts_with("native:") || m.starts_with("game:"))
    {
        let _ = ReadyExpr::GamescopeReadyFd;
        let mut all_of = toml_edit::Array::new();
        all_of.push("gamescope_ready_fd");
        let mut wm = toml_edit::InlineTable::new();
        wm.insert("timeout_ms", toml_edit::Value::from(30000));
        let mut wm_wrap = toml_edit::InlineTable::new();
        wm_wrap.insert("window_mapped", toml_edit::Value::InlineTable(wm));
        all_of.push(toml_edit::Value::InlineTable(wm_wrap));
        let mut ready = toml_edit::InlineTable::new();
        ready.insert("all_of", toml_edit::Value::Array(all_of));
        launch.insert("ready_when", toml_edit::Item::Value(toml_edit::Value::InlineTable(ready)));
    }
    doc.insert("launch", toml_edit::Item::Table(launch));

    if no_overlay {
        let mut vfs = toml_edit::Table::new();
        let _ = VfsStrategy::Auto;
        vfs.insert("strategy", toml_edit::value("auto"));
        doc.insert("vfs", toml_edit::Item::Table(vfs));
    }

    if !options.is_empty() {
        let mut aot = toml_edit::ArrayOfTables::new();
        for opt in &options {
            let mut tbl = toml_edit::Table::new();
            tbl.insert("id", toml_edit::value(opt.id.as_str()));
            let typ = match opt.option_type {
                OptionType::Bool => "bool",
                OptionType::Enum => "enum",
                OptionType::Int => "int",
                OptionType::String => "string",
            };
            tbl.insert("type", toml_edit::value(typ));
            if let Some(s) = opt.default.as_str() {
                tbl.insert("default", toml_edit::value(s));
            } else if let Some(b) = opt.default.as_bool() {
                tbl.insert("default", toml_edit::value(b));
            } else if let Some(n) = opt.default.as_i64() {
                tbl.insert("default", toml_edit::value(n));
            }
            tbl.insert("label", toml_edit::value(opt.label.as_str()));
            if !opt.choices.is_empty() {
                let mut ch = toml_edit::Array::new();
                for c in &opt.choices {
                    ch.push(c.as_str());
                }
                tbl.insert("choices", toml_edit::Item::Value(toml_edit::Value::Array(ch)));
            }
            aot.push(tbl);
        }
        doc.insert("options", toml_edit::Item::ArrayOfTables(aot));
    }

    if !configs.is_empty() {
        let mut aot = toml_edit::ArrayOfTables::new();
        for cfg in &configs {
            let mut tbl = toml_edit::Table::new();
            let root_str = match cfg.root {
                ConfigRoot::Game => "game",
                ConfigRoot::Windata => "windata",
                ConfigRoot::Home => "home",
                ConfigRoot::Prefix => "prefix",
            };
            let fmt_str = match cfg.format {
                ConfigFormat::Xml => "xml",
                _ => "ini",
            };
            tbl.insert("root", toml_edit::value(root_str));
            tbl.insert("file", toml_edit::value(cfg.file.as_str()));
            tbl.insert("format", toml_edit::value(fmt_str));
            let mut set_tbl = toml_edit::InlineTable::new();
            for (k, v) in &cfg.set {
                if let Some(s) = v.as_str() {
                    set_tbl.insert(k.as_str(), toml_edit::Value::from(s));
                }
            }
            tbl.insert("set", toml_edit::Item::Value(toml_edit::Value::InlineTable(set_tbl)));
            aot.push(tbl);
        }
        doc.insert("config", toml_edit::Item::ArrayOfTables(aot));
    }

    let toml_body = format!(
        "# SPDX-FileCopyrightText: 2026 SplitGames Contributors\n# SPDX-License-Identifier: GPL-3.0-or-later\n{}",
        doc
    );
    let resolved = resolve_recipe_toml(&toml_body, &MixinRegistry::builtin())
        .map_err(|e| PlanError::from_spec("migrate_validate", &e))?;

    Ok(MigrationOutput {
        slug: resolved.recipe.meta.slug,
        toml: toml_body,
        mixins: resolved.mixins_resolved,
        warnings,
    })
}

fn default_output_for_file(input: &Path, out: Option<&Path>, slug: &str) -> Result<PathBuf, PlanError> {
    if !valid_slug(slug) {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_output",
            format!("Invalid migrated slug: {slug:?}"),
            None,
        ));
    }
    match out {
        Some(p) => {
            if let Ok(meta) = fs::symlink_metadata(p)
                && meta.file_type().is_symlink()
            {
                return Err(PlanError::new(
                    ErrorCode::CapabilityDenied,
                    "migrate_output",
                    format!("Refusing symlink output path: {}", p.display()),
                    None,
                ));
            }
            if p.is_dir()
                || p.extension()
                    .and_then(|s| s.to_str())
                    .is_none_or(|ext| !ext.eq_ignore_ascii_case("toml"))
            {
                Ok(p.join(format!("{slug}.recipe.toml")))
            } else {
                Ok(p.to_path_buf())
            }
        }
        None => {
            let parent = input
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if matches!(stem, "recipe" | "handler") {
                Ok(parent.join("recipe.toml"))
            } else {
                Ok(parent.join(format!("{slug}.recipe.toml")))
            }
        }
    }
}

fn migrate_single_file(
    input: &Path,
    out: Option<&Path>,
    force: bool,
) -> Result<MigrationFileResult, PlanError> {
    let raw = read_regular_json_capped(input)?;
    let raw_str = String::from_utf8(raw).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_read",
            format!("{} is not valid UTF-8: {e}", input.display()),
            None,
        )
    })?;
    let fallback_slug = input.file_stem().and_then(|s| s.to_str());
    let migrated = migrate_v1_json_to_v2_toml(&raw_str, fallback_slug)?;
    let out_path = default_output_for_file(input, out, &migrated.slug)?;

    if out_path == input {
        return Err(PlanError::new(
            ErrorCode::CapabilityDenied,
            "migrate_output",
            "Refusing to overwrite input JSON file",
            None,
        ));
    }
    match fs::symlink_metadata(&out_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(PlanError::new(
                    ErrorCode::CapabilityDenied,
                    "migrate_output",
                    format!("Refusing symlink destination: {}", out_path.display()),
                    None,
                ));
            }
            if !force {
                return Err(PlanError::new(
                    ErrorCode::PlanDrift,
                    "migrate_output",
                    format!(
                        "Destination already exists: {} (pass --force to overwrite)",
                        out_path.display()
                    ),
                    Some("Pass --force or choose a different --out path.".to_string()),
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(PlanError::new(
                ErrorCode::SchemaInvalid,
                "migrate_output",
                format!("Cannot stat {}: {e}", out_path.display()),
                None,
            ));
        }
    }
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| {
            PlanError::new(ErrorCode::VfsFailed, "migrate_write", e.to_string(), None)
        })?;
    }
    write_atomic(&out_path, migrated.toml.as_bytes(), 0o644).map_err(|e| {
        PlanError::new(ErrorCode::VfsFailed, "migrate_write", e.to_string(), None)
    })?;

    Ok(MigrationFileResult {
        source: input.to_path_buf(),
        output: out_path,
        slug: migrated.slug,
        mixins: migrated.mixins,
        warnings: migrated.warnings,
    })
}

/// Migrates a v1 JSON file or directory of `*.json` files into `recipe.toml` v2 outputs.
pub fn migrate_path(
    input: &Path,
    out: Option<&Path>,
    force: bool,
) -> Result<MigrationSummary, PlanError> {
    let meta = fs::symlink_metadata(input).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_input",
            format!("Cannot stat {}: {e}", input.display()),
            None,
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(PlanError::new(
            ErrorCode::CapabilityDenied,
            "migrate_input",
            format!("Refusing symlink input: {}", input.display()),
            None,
        ));
    }
    if meta.is_file() {
        return Ok(MigrationSummary {
            migrated: vec![migrate_single_file(input, out, force)?],
        });
    }
    if !meta.is_dir() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_input",
            format!("Input must be a JSON file or directory: {}", input.display()),
            None,
        ));
    }

    let out_dir = out.unwrap_or(input);
    if let Ok(om) = fs::symlink_metadata(out_dir) {
        if om.file_type().is_symlink() || !om.is_dir() {
            return Err(PlanError::new(
                ErrorCode::CapabilityDenied,
                "migrate_output",
                format!("Output must be a non-symlink directory: {}", out_dir.display()),
                None,
            ));
        }
    } else {
        fs::create_dir_all(out_dir).map_err(|e| {
            PlanError::new(ErrorCode::VfsFailed, "migrate_output", e.to_string(), None)
        })?;
    }

    let rd = fs::read_dir(input).map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "migrate_scan", e.to_string(), None)
    })?;
    let mut files = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && fs::symlink_metadata(&p).is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
        {
            files.push(p);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "migrate_scan",
            format!("No *.json recipe files found in {}", input.display()),
            None,
        ));
    }

    let mut migrated = Vec::with_capacity(files.len());
    for f in files {
        migrated.push(migrate_single_file(&f, Some(out_dir), force)?);
    }
    Ok(MigrationSummary { migrated })
}

/// CLI entrypoint for `split-handler migrate`.
pub fn cli_migrate(args: &[String], json_mode: bool) -> i32 {
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut force = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--force" => {
                force = true;
                i += 1;
            }
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_migrate_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --out",
                            None,
                        ),
                        json_mode,
                    );
                };
                out = Some(PathBuf::from(val));
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return emit_migrate_err(
                    &PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "parse_args",
                        format!("Unknown flag: {flag}"),
                        None,
                    ),
                    json_mode,
                );
            }
            pos => {
                if input.is_none() {
                    input = Some(PathBuf::from(pos));
                } else {
                    return emit_migrate_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            format!("Unexpected argument: {pos}"),
                            None,
                        ),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    let Some(in_path) = input else {
        return emit_migrate_err(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-handler migrate <input.json|dir> [--out <recipe.toml|dir>] [--force] [--json]",
                None,
            ),
            json_mode,
        );
    };

    match migrate_path(&in_path, out.as_deref(), force) {
        Ok(summary) => {
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summary).unwrap_or_default()
                );
            } else {
                for item in &summary.migrated {
                    println!(
                        "[split-handler] Migrated {} -> {} (mixins: {})",
                        item.source.display(),
                        item.output.display(),
                        item.mixins.join(", ")
                    );
                    for w in &item.warnings {
                        eprintln!("[split-handler] WARN ({}): {w}", item.slug);
                    }
                }
            }
            0
        }
        Err(e) => emit_migrate_err(&e, json_mode),
    }
}

fn emit_migrate_err(err: &PlanError, json_mode: bool) -> i32 {
    if json_mode {
        if let Ok(s) = serde_json::to_string_pretty(&err.envelope) {
            println!("{s}");
        }
    } else {
        eprintln!("ERROR: {}", err.envelope.message);
        if let Some(sug) = &err.envelope.suggestion {
            eprintln!("HINT: {sug}");
        }
    }
    err.exit_code()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler_plan::{ApplyOptions, PlanOptions, RootPaths, apply_plan, compile_plan, rollback_plan};
    use crate::recipe_matrix::{MatrixCheckOptions, run_matrix_check};
    use crate::run::doctor::SystemDoctorReport;
    use crate::sha256::sha256_hex;
    use tempfile::tempdir;

    fn sample_doctor() -> SystemDoctorReport {
        SystemDoctorReport {
            kernel_version: "7.2.0".to_string(),
            userns: true,
            pivot_root: true,
            empty_mntns_supported: true,
            bwrap_version: Some("0.12.0".to_string()),
            bwrap_is_setuid: Some(false),
            bwrap_has_openat2: true,
            overlayfs_tmpfs_userxattr_probe: true,
            overlayfs_safe_opts: "userxattr".to_string(),
            fuse_overlayfs: true,
            fuse_overlayfs_version: Some("1.18.0".to_string()),
            umu_version: Some("1.4.4".to_string()),
            landlock_abi: Some(10),
            reflink_supported: false,
            uinput: true,
            pasta_version: None,
            netns: true,
            systemd_version: None,
            cgroup_v2: true,
            gamescope_version: Some("3.17.2".to_string()),
            libei_ok: true,
            ntsync: true,
            vram_total_mb: None,
            vram_used_mb: None,
            known_issues: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn tree_sha256(root: &Path) -> BTreeMap<PathBuf, String> {
        fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<PathBuf, String>) {
            let mut entries: Vec<PathBuf> = fs::read_dir(cur)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .collect();
            entries.sort();
            for p in entries {
                let meta = fs::symlink_metadata(&p).unwrap();
                if meta.is_dir() {
                    walk(base, &p, out);
                } else if meta.is_file() {
                    let rel = p.strip_prefix(base).unwrap().to_path_buf();
                    let bytes = fs::read(&p).unwrap();
                    out.insert(rel, sha256_hex(&bytes));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    #[test]
    fn migrate_existing_repo_recipes_preserves_originals_and_passes_matrix() {
        let td = tempdir().unwrap();
        let src_dir = td.path().join("src");
        let out_dir = td.path().join("out");
        fs::create_dir_all(&src_dir).unwrap();

        let originals = [
            ("cod-bo2-plutonium.json", include_str!("../../../recipes/cod-bo2-plutonium.json")),
            ("dead-island-2.json", include_str!("../../../recipes/dead-island-2.json")),
            ("minecraft-java.json", include_str!("../../../recipes/minecraft-java.json")),
        ];
        let mut orig_hashes = BTreeMap::new();
        for (name, body) in originals {
            let p = src_dir.join(name);
            fs::write(&p, body).unwrap();
            orig_hashes.insert(name, sha256_hex(body.as_bytes()));
        }

        let summary = migrate_path(&src_dir, Some(&out_dir), false).expect("migrate dir");
        assert_eq!(summary.migrated.len(), 3);

        for (name, expected_hash) in orig_hashes {
            let cur = fs::read(src_dir.join(name)).unwrap();
            assert_eq!(sha256_hex(&cur), expected_hash, "original {name} altered");
        }

        for item in &summary.migrated {
            assert!(item.output.is_file());
            let rep = run_matrix_check(&item.output, &MatrixCheckOptions::default())
                .expect("migrated recipe passes matrix");
            assert_eq!(rep.failed, 0, "matrix failed for {}", item.slug);
        }
    }

    #[test]
    fn migrate_refuses_overwrite_without_force_and_rejects_symlinks() {
        let td = tempdir().unwrap();
        let src = td.path().join("demo.json");
        fs::write(
            &src,
            r#"{"id":"demo-game","name":"Demo","settings":{"netns":false},"match":{"exe_names":["Demo.exe"]}}"#,
        )
        .unwrap();

        let out = td.path().join("demo.recipe.toml");
        migrate_path(&src, Some(&out), false).expect("first migrate");
        let err = migrate_path(&src, Some(&out), false).expect_err("must refuse overwrite");
        assert_eq!(err.envelope.code, ErrorCode::PlanDrift);
        migrate_path(&src, Some(&out), true).expect("--force overwrites");

        let sym = td.path().join("sym.json");
        std::os::unix::fs::symlink(&src, &sym).unwrap();
        let sym_err = migrate_path(&sym, None, false).expect_err("symlink must fail");
        assert_eq!(sym_err.envelope.code, ErrorCode::CapabilityDenied);
    }

    #[test]
    fn migrate_legacy_handler_json_maps_ini_xml_and_warns_on_hooks() {
        let raw = r#"{
            "id": "legacy-test",
            "name": "Legacy Test",
            "settings": {"sony_xinput": true},
            "patches": [
                {"type": "ini", "file": "cfg/video.ini", "section": "Display", "key": "Width", "value": "{iw}"},
                {"type": "xml", "root": "windata", "file": "user.xml", "xpath": "video", "attr": "h", "value": "{ih}"},
                {"type": "text", "file": "raw.txt", "find": "a", "replace": "b"}
            ],
            "pre_hooks": [["echo", "legacy"]]
        }"#;
        let out = migrate_v1_json_to_v2_toml(raw, Some("legacy-test")).unwrap();
        assert!(out.toml.contains("schema = \"splitgames.recipe/v2\""));
        assert!(out.toml.contains("cfg/video.ini"));
        assert!(out.toml.contains("user.xml"));
        assert!(out.warnings.iter().any(|w| w.contains("pre_hooks")));
        assert!(out.warnings.iter().any(|w| w.contains("type='text'")));
    }

    #[test]
    fn repo_three_delta_recipes_pass_matrix_and_plan_apply_rollback_without_touching_gamedir() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let specs = [
            (
                "cod-bo2-plutonium",
                repo_root.join("recipes/cod-bo2-plutonium/recipe.toml"),
                "players/splitgames.cfg",
                "r_fullscreen \"1\"\n",
                true,
            ),
            (
                "dead-island-2",
                repo_root.join("recipes/dead-island-2/recipe.toml"),
                "DeadIsland/Saved/Config/WindowsNoEditor/GameUserSettings.ini",
                "[SystemSettings]\nbUseVSync=False\n",
                true,
            ),
            (
                "minecraft-java",
                repo_root.join("recipes/minecraft-java/recipe.toml"),
                ".minecraft/splitgames-options.cfg",
                "pauseOnLostFocus \"true\"\n",
                false,
            ),
        ];

        for (slug, recipe_path, cfg_rel, seed_cfg, is_game_root) in specs {
            let raw = fs::read_to_string(&recipe_path).unwrap();
            let line_count = raw.lines().count();
            assert!(
                line_count <= 35,
                "{slug} delta recipe must be <= 35 lines (got {line_count})"
            );

            let matrix_rep = run_matrix_check(&recipe_path, &MatrixCheckOptions::default())
                .expect("matrix check");
            assert_eq!(matrix_rep.failed, 0, "matrix failed for {slug}");
            assert!(matrix_rep.passed > 0, "no passed matrix cells for {slug}");

            let td = tempdir().unwrap();
            let game_dir = td.path().join("gamedir");
            let gen_dir = td.path().join("generated");
            let home_dir = td.path().join("home");
            let windata_dir = td.path().join("windata");
            let state_dir = td.path().join("state");
            for d in [&game_dir, &gen_dir, &home_dir, &windata_dir, &state_dir] {
                fs::create_dir_all(d).unwrap();
            }

            // Populate pristine $GAMEDIR (including an exe and config file).
            fs::write(game_dir.join("marker.bin"), b"ORIGINAL_GAME_BINARY").unwrap();
            let game_cfg = game_dir.join(cfg_rel);
            fs::create_dir_all(game_cfg.parent().unwrap()).unwrap();
            fs::write(&game_cfg, seed_cfg).unwrap();

            if !is_game_root {
                let home_cfg = home_dir.join(cfg_rel);
                fs::create_dir_all(home_cfg.parent().unwrap()).unwrap();
                fs::write(&home_cfg, seed_cfg).unwrap();
            }

            let initial_game_hashes = tree_sha256(&game_dir);

            let plan_opts = PlanOptions {
                players: 2,
                tile_width: 960,
                tile_height: 1080,
                roots: RootPaths {
                    game: Some(game_dir.clone()),
                    generated: Some(gen_dir.clone()),
                    windata: Some(windata_dir.clone()),
                    home: Some(home_dir.clone()),
                    prefix: None,
                },
                state_dir: Some(state_dir.clone()),
                skip_build_check: true,
                ..PlanOptions::default()
            };
            let plan = compile_plan(&recipe_path, &plan_opts, &sample_doctor()).expect("compile plan");
            assert_eq!(plan.recipe_slug, slug);
            assert_eq!(tree_sha256(&game_dir), initial_game_hashes, "{slug}: plan mutated $GAMEDIR");

            let apply_opts = ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: plan_opts.roots.clone(),
                recipe_path: Some(recipe_path.clone()),
                force: false,
            };
            let applied = apply_plan(&plan, &apply_opts).expect("apply plan");
            assert!(applied.files_written >= 1, "{slug}: expected config file written");
            assert_eq!(tree_sha256(&game_dir), initial_game_hashes, "{slug}: apply mutated $GAMEDIR");

            if is_game_root {
                assert!(gen_dir.join(cfg_rel).is_file(), "{slug}: generated config missing");
            } else {
                let cur_home = fs::read_to_string(home_dir.join(cfg_rel)).unwrap();
                assert!(cur_home.contains("false"), "{slug}: home config not updated");
            }

            rollback_plan(slug, Some(&state_dir), &apply_opts.roots).expect("rollback plan");
            assert_eq!(tree_sha256(&game_dir), initial_game_hashes, "{slug}: rollback mutated $GAMEDIR");
            if is_game_root {
                assert!(!gen_dir.join(cfg_rel).exists(), "{slug}: generated config should be removed on rollback");
            } else {
                assert_eq!(
                    fs::read_to_string(home_dir.join(cfg_rel)).unwrap(),
                    seed_cfg,
                    "{slug}: home config not restored on rollback"
                );
            }
        }
    }
}
