// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Nucleus Co-op `.js` / `.nc` (zip with root `handler.js`) conversion.
//! Only the user's local file is read; no Nucleus handler content is
//! copied into the repository. Imperative `Game.*` hooks become
//! `MIGRATION_NOTES.md` entries marked `# TODO(wasm-hook)`.

use split_handler_spec::{FsWriteAlias, NetworkMode, RunnerKind, StoreKind};

use crate::draft::{SourceKind, build_draft};
use crate::error::ImportError;
use crate::io::{normalize_slug, sanitize_rel_exe, split_shlex_simple};
use crate::js_ast::{JsExtract, JsValue};
use crate::render::RenderInput;

pub fn convert_nucleus_js(extract: &JsExtract, source_path: &str, file_stem: &str) -> Result<crate::draft::ImportedDraft, ImportError> {
    let get = |key: &str| extract.assignments.get(key);
    let get_str = |key: &str| get(key).and_then(JsValue::as_str).map(str::to_string);
    let get_bool = |key: &str| get(key).and_then(JsValue::as_bool);
    let get_int = |key: &str| get(key).and_then(JsValue::as_int);

    let exe_names: Vec<String> = match get("Game.ExecutableNames") {
        Some(JsValue::Array(items)) => items
            .iter()
            .filter_map(JsValue::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    let exe_single = get_str("Game.ExecutableName");
    let exe_name = exe_names
        .first()
        .cloned()
        .or(exe_single)
        .ok_or_else(|| ImportError::MissingField("Game.ExecutableName".to_string()))?;
    let mut exe_names = exe_names;
    if exe_names.is_empty() {
        exe_names.push(exe_name.clone());
    }

    let bin_folder = get_str("Game.BinariesFolder").filter(|s| !s.is_empty());
    let exe = match &bin_folder {
        Some(folder) => sanitize_rel_exe(&format!("{folder}/{exe_name}")),
        None => sanitize_rel_exe(&exe_name),
    };

    let guid = get_str("Game.GUID").filter(|s| !s.is_empty());
    let name = get_str("Game.GameName")
        .filter(|s| !s.is_empty())
        .or(guid.clone())
        .ok_or_else(|| ImportError::MissingField("Game.GUID/Game.GameName".to_string()))?;
    let slug = normalize_slug(guid.as_deref().unwrap_or(file_stem));

    let steam_appid = get_str("Game.SteamID")
        .and_then(|s| s.parse::<u32>().ok())
        .or_else(|| get_str("Game.GameID").and_then(|s| s.parse::<u32>().ok()));
    let is_wine = exe_name.to_ascii_lowercase().ends_with(".exe");
    let runner = if is_wine { RunnerKind::Umu } else { RunnerKind::NativeLinux };
    let (umu_gameid, umu_store) = if runner == RunnerKind::Umu {
        (
            Some(
                steam_appid
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| format!("umu-{slug}")),
            ),
            Some("steam".to_string()),
        )
    } else {
        (None, None)
    };

    let max_players = get_int("Game.MaxPlayers")
        .or_else(|| get_int("Game.MaxPlayersOneMonitor"))
        .map(|n| n.clamp(1, 16) as u8)
        .unwrap_or(4);
    let min_players = if is_wine { 2 } else { 1 };

    let use_goldberg = get_bool("Game.UseGoldberg").unwrap_or(false);
    let needs_steam_emulation = get_bool("Game.NeedsSteamEmulation").unwrap_or(false);
    let mut extends: Vec<String> = Vec::new();
    if !is_wine {
        extends.push("native:linux-sdl@1".to_string());
    }
    if use_goldberg || needs_steam_emulation {
        extends.push("net:gbe-fork-invites@2026".to_string());
    }
    extends.push("input:xinput-isolated@1".to_string());
    if is_wine {
        extends.push("runtime:proton-umu@1".to_string());
    }
    extends.sort();
    extends.dedup();

    let network = if use_goldberg || needs_steam_emulation {
        NetworkMode::Lan
    } else {
        NetworkMode::None
    };

    let args = get_str("Game.StartArguments")
        .filter(|s| !s.is_empty())
        .map(|s| split_shlex_simple(&s))
        .unwrap_or_default();

    let fs_write = if is_wine {
        vec![FsWriteAlias::Saves, FsWriteAlias::WinData]
    } else {
        vec![FsWriteAlias::Saves]
    };

    let mut warnings = Vec::new();
    let mut notes = Vec::new();
    let mut hooks: Vec<String> = Vec::new();
    for hook in &extract.hooks {
        hooks.push(format!("`{hook}` function body was not converted."));
    }
    for call in &extract.calls {
        hooks.push(format!(
            "`{}` call ({} arg(s)) was not executed or converted.",
            call.path,
            call.arg_count
        ));
    }
    for f in &extract.functions {
        hooks.push(format!("helper function `{f}` was not converted."));
    }
    for non_literal in &extract.non_literal {
        notes.push(format!(
            "`{non_literal}` is non-literal and was not converted."
        ));
    }

    const MAPPED: &[&str] = &[
        "Game.ExecutableName",
        "Game.ExecutableNames",
        "Game.ExecutablePath",
        "Game.BinariesFolder",
        "Game.WorkingFolder",
        "Game.GUID",
        "Game.GameName",
        "Game.SteamID",
        "Game.GameID",
        "Game.MaxPlayers",
        "Game.MaxPlayersOneMonitor",
        "Game.UseGoldberg",
        "Game.NeedsSteamEmulation",
        "Game.StartArguments",
    ];
    for key in extract.assignments.keys() {
        if !MAPPED.contains(&key.as_str()) {
            notes.push(format!("Unmapped Nucleus field `{key}` preserved only in notes."));
        }
    }
    if let Some(wf) = get_str("Game.WorkingFolder").filter(|s| !s.is_empty()) {
        notes.push(format!("WorkingFolder `{wf}` has no recipe.toml v2 equivalent."));
    }
    if let Some(launcher) = get_str("Game.LauncherExe").filter(|s| !s.is_empty()) {
        notes.push(format!(
            "LauncherExe `{launcher}` is not used as launch.exe; the draft launches `{exe}`."
        ));
    }
    if let Some(ids) = get("Game.PlayerSteamIDs") {
        notes.push(format!(
            "PlayerSteamIDs `{ids:?}` are per-instance identities; recipe.toml v2 derives them deterministically."
        ));
    }
    if max_players > 4 {
        warnings.push(format!(
            "Game.MaxPlayers={max_players} exceeds the usual 2-4 seat layout; draft keeps the declared value."
        ));
    }

    build_draft(
        SourceKind::Nucleus,
        source_path,
        RenderInput {
            slug,
            name,
            authors: Vec::new(),
            min_players,
            max_players,
            steam_appid,
            store: steam_appid.map(|_| StoreKind::Steam),
            exe_names,
            extends,
            fs_write,
            network,
            exe,
            runner,
            umu_gameid,
            umu_store,
            args,
            env: Default::default(),
            on_resize: split_handler_spec::ResizePolicy::None,
            stagger_ms: None,
            options: Vec::new(),
        },
        warnings,
        notes,
        hooks,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_ast::parse_js;

    #[test]
    fn converts_nucleus_literal_handler() {
        let src = r#"
            Game.ExecutableName = "Borderlands3.exe";
            Game.GUID = "Borderlands 3";
            Game.GameName = "Borderlands 3";
            Game.SteamID = "397540";
            Game.MaxPlayers = 4;
            Game.BinariesFolder = "OakGame\\Binaries\\Win64";
            Game.UseGoldberg = true;
            Game.StartArguments = "-windowed";
            Game.play = function (ctx) {};
        "#;
        let extract = parse_js(src, "demo.js").expect("parse");
        let draft = convert_nucleus_js(&extract, "demo.js", "demo").expect("convert");
        assert_eq!(draft.slug, "borderlands-3");
        assert!(draft.toml.contains("steam_appid = 397540"));
        assert!(draft.toml.contains("OakGame/Binaries/Win64/Borderlands3.exe"));
        assert!(draft.notes.contains("# TODO(wasm-hook)"));
        assert!(draft.notes.contains("Game.play"));
    }
}
