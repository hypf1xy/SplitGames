// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! PartyDeck `.pd2` (zip with root `handler.json`, `spec_ver` 3) and bare
//! `handler.json` v3 conversion. Lossless for the fields that have a
//! `recipe.toml` v2 equivalent; everything else is preserved in
//! `MIGRATION_NOTES.md`.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use split_handler_spec::{FsWriteAlias, NetworkMode, RunnerKind, StoreKind};

use crate::draft::{SourceKind, build_draft};
use crate::error::ImportError;
use crate::io::{normalize_slug, sanitize_rel_exe, split_shlex_simple};
use crate::render::RenderInput;

#[derive(Debug, Deserialize, Default)]
pub struct PartyDeckHandler {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub info: String,
    #[serde(default)]
    pub spec_ver: Option<u16>,
    #[serde(default)]
    pub path_gameroot: String,
    #[serde(default)]
    pub runtime: String,
    #[serde(default)]
    pub exec: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub env: String,
    #[serde(default)]
    pub is32bit: bool,
    #[serde(default)]
    pub sdl2_override: String,
    #[serde(default)]
    pub pause_between_starts: Option<f64>,
    #[serde(default)]
    pub use_mangohud: bool,
    #[serde(default)]
    pub use_goldberg: bool,
    #[serde(default)]
    pub ps_xinput: bool,
    #[serde(default)]
    pub steam_appid: Option<u32>,
    #[serde(default)]
    pub game_null_paths: Vec<String>,
    #[serde(default)]
    pub overrides: BTreeMap<String, Value>,
}

const KNOWN_KEYS: &[&str] = &[
    "name",
    "author",
    "version",
    "info",
    "spec_ver",
    "path_gameroot",
    "runtime",
    "exec",
    "args",
    "env",
    "is32bit",
    "sdl2_override",
    "pause_between_starts",
    "use_mangohud",
    "use_goldberg",
    "ps_xinput",
    "steam_appid",
    "game_null_paths",
    "overrides",
];

pub fn convert_partydeck_json(raw: &str, source_path: &str) -> Result<crate::draft::ImportedDraft, ImportError> {
    let value: Value = serde_json::from_str(raw).map_err(|e| ImportError::Parse(format!(
        "invalid PartyDeck handler.json: {e}"
    )))?;
    let obj = value.as_object().ok_or_else(|| {
        ImportError::Parse("PartyDeck handler.json root must be an object".to_string())
    })?;
    let spec_ver = obj.get("spec_ver").and_then(Value::as_u64);
    let mut warnings = Vec::new();
    let mut notes = Vec::new();
    match spec_ver {
        Some(3) => {}
        // `spec_ver: 0` is the legacy/unversioned PartyDeck format; fields
        // are the same, so convert with a warning.
        Some(0) => {
            warnings.push("spec_ver 0 (legacy/unversioned PartyDeck handler); converted as v3".to_string());
        }
        Some(v) => {
            return Err(ImportError::UnsupportedSpecVersion(u16::try_from(v).unwrap_or(0)));
        }
        None => warnings.push("spec_ver missing; assumed PartyDeck v3".to_string()),
    }
    for key in obj.keys() {
        if !KNOWN_KEYS.contains(&key.as_str()) {
            notes.push(format!("Unknown PartyDeck field `{key}` preserved only in notes."));
        }
    }

    let handler: PartyDeckHandler = serde_json::from_value(value).map_err(|e| ImportError::Parse(format!(
        "invalid PartyDeck handler.json fields: {e}"
    )))?;

    let name = handler.name.trim().to_string();
    if name.is_empty() {
        return Err(ImportError::MissingField("name".to_string()));
    }
    let exec_raw = handler.exec.trim();
    if exec_raw.is_empty() {
        return Err(ImportError::MissingField("exec".to_string()));
    }
    let exe = sanitize_rel_exe(exec_raw);
    let exe_basename = exe.rsplit('/').next().unwrap_or(&exe).to_string();

    let is_wine = exe_basename.to_ascii_lowercase().ends_with(".exe")
        || exe_basename.to_ascii_lowercase().ends_with(".bat")
        || exe_basename.to_ascii_lowercase().ends_with(".cmd");
    let runner = if is_wine { RunnerKind::Umu } else { RunnerKind::NativeLinux };

    let (umu_gameid, umu_store) = if runner == RunnerKind::Umu {
        let gid = handler
            .steam_appid
            .map(|id| id.to_string())
            .unwrap_or_else(|| format!("umu-{}", normalize_slug(&name)));
        (Some(gid), Some("steam".to_string()))
    } else {
        (None, None)
    };

    let mut extends: Vec<String> = Vec::new();
    if !is_wine {
        extends.push("native:linux-sdl@1".to_string());
    }
    if handler.use_goldberg {
        extends.push("net:gbe-fork-invites@2026".to_string());
    }
    if handler.ps_xinput {
        extends.push("input:xinput-isolated@1".to_string());
    } else {
        notes.push("ps_xinput=false: no input:xinput-isolated mixin added.".to_string());
    }
    if is_wine {
        extends.push("runtime:proton-umu@1".to_string());
    }
    extends.sort();
    extends.dedup();

    let network = if handler.use_goldberg {
        NetworkMode::Lan
    } else {
        NetworkMode::None
    };

    let args: Vec<String> = if handler.args.trim().is_empty() {
        Vec::new()
    } else {
        split_shlex_simple(&handler.args)
            .into_iter()
            .map(|t| {
                t.replace("{iw}", "{tile.w}")
                    .replace("{ih}", "{tile.h}")
                    .replace("{ow}", "{tile.w}")
                    .replace("{oh}", "{tile.h}")
                    .replace("{slot}", "{seat}")
                    .replace("{player}", "{seat}")
                    .replace("{profile}", "Player{seat}")
            })
            .collect()
    };
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    if !handler.env.trim().is_empty() {
        for tok in split_shlex_simple(&handler.env) {
            match tok.split_once('=') {
                Some((k, v)) if !k.is_empty() => {
                    env.insert(k.to_string(), v.to_string());
                }
                _ => warnings.push(format!("Unparsed PartyDeck env token `{tok}` skipped.")),
            }
        }
    }

    let fs_write = if is_wine {
        vec![FsWriteAlias::Saves, FsWriteAlias::WinData]
    } else {
        vec![FsWriteAlias::Saves]
    };

    if !handler.author.is_empty() {
        notes.push(format!("author `{}` preserved as meta.authors.", handler.author));
    }
    if !handler.version.is_empty() && handler.version != "2.0.0" {
        notes.push(format!(
            "PartyDeck version `{}` is not a semver; draft uses recipe version 2.0.0.",
            handler.version
        ));
    }
    if !handler.info.is_empty() {
        notes.push(format!("info: {}", handler.info));
    }
    if !handler.path_gameroot.is_empty() {
        notes.push(format!(
            "path_gameroot `{}` is a local install path and was not copied into the draft.",
            handler.path_gameroot
        ));
    }
    if !handler.runtime.is_empty() {
        notes.push(format!("runtime `{}` has no recipe.toml v2 equivalent.", handler.runtime));
    }
    if handler.is32bit {
        notes.push("is32bit=true: 32-bit executable (WOW64 behaviour not encoded).".to_string());
    }
    if !handler.sdl2_override.is_empty() && handler.sdl2_override != "No" {
        notes.push(format!(
            "sdl2_override `{}` has no recipe.toml v2 equivalent.",
            handler.sdl2_override
        ));
    }
    if handler.use_mangohud {
        notes.push("use_mangohud=true: MangoHud toggle not encoded in recipe.toml v2.".to_string());
    }
    for p in &handler.game_null_paths {
        notes.push(format!(
            "game_null_paths `{p}` (PartyDeck null-path mount) has no recipe.toml v2 equivalent."
        ));
    }
    for (k, v) in &handler.overrides {
        match k.as_str() {
            "proton_wow64" => {
                if v.as_bool() == Some(false) {
                    env.insert("PROTON_USE_WOW64".to_string(), "0".to_string());
                }
            }
            "proton_version" => {
                if let Some(s) = v.as_str()
                    && !s.is_empty()
                {
                    notes.push(format!("overrides.proton_version `{s}` not encoded."))
                }
            }
            _ => notes.push(format!("overrides.{k} = {v} has no recipe.toml v2 equivalent.")),
        }
    }

    let stagger_ms = handler.pause_between_starts.filter(|s| *s > 0.0).map(|s| (s * 1000.0).round() as u64);

    build_draft(
        SourceKind::PartyDeck,
        source_path,
        RenderInput {
            slug: normalize_slug(&name),
            name,
            authors: if handler.author.is_empty() {
                Vec::new()
            } else {
                vec![handler.author]
            },
            min_players: 2,
            max_players: 4,
            steam_appid: handler.steam_appid,
            store: handler.steam_appid.map(|_| StoreKind::Steam),
            exe_names: vec![exe_basename],
            extends,
            fs_write,
            network,
            exe,
            runner,
            umu_gameid,
            umu_store,
            args,
            env,
            on_resize: split_handler_spec::ResizePolicy::None,
            stagger_ms,
            options: Vec::new(),
        },
        warnings,
        notes,
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_partydeck_v3_handler_json() {
        let raw = r#"{
            "name": "Dead Island 2", "author": "test", "version": "2", "info": "",
            "spec_ver": 3, "path_gameroot": "", "runtime": "", "exec": "deadisland-win64-shipping.exe",
            "args": "-ResX={iw} -ResY={ih}", "env": "", "is32bit": false,
            "sdl2_override": "No", "pause_between_starts": null, "use_mangohud": false,
            "use_goldberg": true, "ps_xinput": true, "steam_appid": 934700,
            "game_null_paths": [], "overrides": {}
        }"#;
        let draft = convert_partydeck_json(raw, "demo.pd2").expect("convert");
        assert_eq!(draft.slug, "dead-island-2");
        assert!(draft.toml.contains("steam_appid = 934700"));
        assert!(draft.toml.contains("net:gbe-fork-invites@2026"));
        assert!(draft.toml.contains("deadisland-win64-shipping.exe"));
    }

    #[test]
    fn accepts_legacy_spec_ver_zero() {
        let raw = r#"{"name":"Hollow Knight: Silksong","exec":"Hollow Knight Silksong.exe","spec_ver":0,"steam_appid":1030300}"#;
        let draft = convert_partydeck_json(raw, "x.pd2").expect("convert");
        assert_eq!(draft.slug, "hollow-knight-silksong");
        assert!(draft.warnings.iter().any(|w| w.contains("spec_ver 0")));
    }

    #[test]
    fn rejects_non_v3_spec() {
        let raw = r#"{"name":"X","exec":"x.exe","spec_ver":2}"#;
        assert!(matches!(
            convert_partydeck_json(raw, "x.pd2"),
            Err(ImportError::UnsupportedSpecVersion(2))
        ));
    }
}
