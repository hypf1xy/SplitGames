// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Janus `.js` conversion: `Game.*` sheet fields and `Janus.addOption`
//! calls map to `recipe.toml` v2; callbacks (`Game.play` etc.) become
//! `MIGRATION_NOTES.md` entries marked `# TODO(wasm-hook)`.

use split_handler_spec::{FsWriteAlias, NetworkMode, OptionSpec, OptionType, ResizePolicy, RunnerKind, StoreKind};

use crate::draft::{SourceKind, build_draft};
use crate::error::ImportError;
use crate::io::{normalize_slug, sanitize_rel_exe, split_shlex_simple};
use crate::js_ast::{JsExtract, JsValue};
use crate::render::RenderInput;

/// Normalizes a Janus option id to `^[a-z][a-z0-9_]{0,47}$`.
fn normalize_option_id(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while let Some(first) = out.chars().next() {
        if first.is_ascii_lowercase() {
            break;
        }
        out.remove(0);
    }
    if out.len() > 48 {
        out.truncate(48);
    }
    if out.is_empty() {
        "option".to_string()
    } else {
        out
    }
}

pub fn convert_janus_js(extract: &JsExtract, source_path: &str, file_stem: &str) -> Result<crate::draft::ImportedDraft, ImportError> {
    let get = |key: &str| extract.assignments.get(key);
    let get_str = |key: &str| get(key).and_then(JsValue::as_str).map(str::to_string);
    let get_bool = |key: &str| get(key).and_then(JsValue::as_bool);
    let get_int = |key: &str| get(key).and_then(JsValue::as_int);

    let name = get_str("Game.name")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ImportError::MissingField("Game.name".to_string()))?;
    let slug = normalize_slug(&name);

    let mut warnings: Vec<String> = Vec::new();
    let exe_name = get_str("Game.exeName").filter(|s| !s.is_empty());
    let launch_command = get_str("Game.launchCommand").filter(|s| !s.is_empty());
    let (exe, mut args) = match (exe_name, launch_command) {
        (Some(e), _) => (sanitize_rel_exe(&e), Vec::new()),
        (None, Some(cmd)) => {
            let tokens = split_shlex_simple(&cmd);
            let first = tokens.first().cloned().unwrap_or_else(|| "game".to_string());
            (sanitize_rel_exe(&first), tokens.into_iter().skip(1).collect())
        }
        // Many Janus handlers omit exeName/launchCommand and let Janus
        // discover the executable, or declare it in `Game.buildCommand`.
        (None, None) => match &extract.build_command_exe {
            Some(bc) => (sanitize_rel_exe(bc), Vec::new()),
            None => {
                warnings.push(
                    "No Game.exeName/Game.launchCommand/Game.buildCommand: draft uses placeholder exe `game`; Janus discovers the executable from the install.".to_string(),
                );
                ("game".to_string(), Vec::new())
            }
        },
    };
    if let Some(extra) = get_str("Game.gameArgs").filter(|s| !s.is_empty()) {
        args.extend(split_shlex_simple(&extra));
    }

    let steam_appid = get_int("Game.appid").and_then(|n| u32::try_from(n).ok());
    let is_wine = exe.to_ascii_lowercase().ends_with(".exe");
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

    let max_players = get_int("Game.maxPlayers").map(|n| n.clamp(1, 16) as u8).unwrap_or(4);
    let goldberg = get_bool("Game.goldberg").unwrap_or(false);
    let goldberg_invites = get_bool("Game.goldbergInvites").unwrap_or(false);
    let disable_lan = get_bool("Game.goldbergDisableLan").unwrap_or(false);

    let mut extends: Vec<String> = Vec::new();
    if !is_wine {
        extends.push("native:linux-sdl@1".to_string());
    }
    if goldberg {
        extends.push("net:gbe-fork-invites@2026".to_string());
    }
    extends.push("input:xinput-isolated@1".to_string());
    if is_wine {
        extends.push("runtime:proton-umu@1".to_string());
    }
    extends.sort();
    extends.dedup();

    let network = if goldberg {
        if disable_lan {
            NetworkMode::VirtualLanOnly
        } else {
            NetworkMode::Lan
        }
    } else {
        NetworkMode::None
    };

    let fs_write = if is_wine {
        vec![FsWriteAlias::Saves, FsWriteAlias::WinData]
    } else {
        vec![FsWriteAlias::Saves]
    };

    let mut notes = Vec::new();
    let mut hooks: Vec<String> = Vec::new();
    for hook in &extract.hooks {
        hooks.push(format!("`{hook}` callback body was not converted."));
    }
    for f in &extract.functions {
        hooks.push(format!("helper function `{f}` was not converted."));
    }
    for non_literal in &extract.non_literal {
        notes.push(format!("`{non_literal}` is non-literal and was not converted."));
    }

    let mut options: Vec<OptionSpec> = Vec::new();
    if get_bool("Game.unityUiScale").unwrap_or(false) {
        options.push(OptionSpec {
            id: "ui_scale".to_string(),
            option_type: OptionType::Bool,
            default: serde_json::Value::Bool(true),
            label: "UI scale".to_string(),
            choices: Vec::new(),
            min: None,
            max: None,
            pattern: None,
        });
    }
    for call in &extract.calls {
        if call.path == "Janus.addOption" {
            // Janus.addOption("id", { label, type, choices, default })
            let Some(spec) = call.arg_objects.get(1).and_then(|o| o.as_ref()) else {
                hooks.push("`Janus.addOption` call without a literal option object was not converted.".to_string());
                continue;
            };
            let raw_id = call
                .first_arg_string
                .clone()
                .or_else(|| spec.get("id").and_then(JsValue::as_str).map(str::to_string))
                .unwrap_or_else(|| "option".to_string());
            let id = normalize_option_id(&raw_id);
            let label = spec
                .get("label")
                .and_then(JsValue::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| id.clone());
            let (option_type, choices) = match spec.get("type").and_then(JsValue::as_str) {
                Some("choice") => (
                    OptionType::Enum,
                    spec.get("choices")
                        .and_then(JsValue::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(JsValue::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default(),
                ),
                Some("bool") => (OptionType::Bool, Vec::new()),
                Some("number") => (OptionType::Int, Vec::new()),
                Some("string") => (OptionType::String, Vec::new()),
                _ => (OptionType::String, Vec::new()),
            };
            let default = match spec.get("default") {
                Some(JsValue::String(s)) => serde_json::Value::String(s.clone()),
                Some(JsValue::Bool(b)) => serde_json::Value::Bool(*b),
                Some(JsValue::Int(n)) => serde_json::Value::Number((*n).into()),
                _ => serde_json::Value::String("".to_string()),
            };
            if options.iter().any(|o| o.id == id) {
                warnings.push(format!("Duplicate Janus option `{id}` skipped."));
            } else {
                options.push(OptionSpec {
                    id,
                    option_type,
                    default,
                    label,
                    choices,
                    min: None,
                    max: None,
                    pattern: None,
                });
            }
        } else {
            hooks.push(format!(
                "`{}` call ({} arg(s)) was not executed or converted.",
                call.path,
                call.arg_count
            ));
        }
    }

    let on_resize = match get_str("Game.resizeGame").as_deref() {
        Some("unity") | Some("file") => {
            hooks.push("`Game.resizeGame` (unity/file) needs a Wasm hook to re-flow the tile.".to_string());
            ResizePolicy::WasmHook
        }
        Some("window") => {
            notes.push("`Game.resizeGame = \"window\"` mapped to lifecycle.on_resize = notify_bridge.".to_string());
            ResizePolicy::NotifyBridge
        }
        Some(other) => {
            notes.push(format!("Unknown `Game.resizeGame` value `{other}`; draft uses on_resize = none."));
            ResizePolicy::None
        }
        None => ResizePolicy::None,
    };

    if goldberg_invites {
        notes.push("`Game.goldbergInvites` mapped to net:gbe-fork-invites@2026 (invite-based joins).".to_string());
    }
    if let Some(isolation) = get_str("Game.isolation") {
        notes.push(format!("`Game.isolation` = `{isolation}` has no direct recipe.toml v2 equivalent."))
    }
    if let Some(msg) = get_str("Game.launchMessage") {
        notes.push(format!("launchMessage: {msg}"));
    }
    if let Some(v) = get_str("Game.minimumJanusVersion") {
        notes.push(format!("minimumJanusVersion `{v}` preserved in notes."));
    }
    if let Some(p) = get("Game.bepinexPlugins") {
        notes.push(format!(
            "bepinexPlugins `{p:?}` are plugin binaries; not copied into the draft."
        ));
    }
    if let Some(m) = get("Game.mirrorCopyInstead") {
        notes.push(format!("mirrorCopyInstead `{m:?}` has no recipe.toml v2 equivalent."));
    }
    const MAPPED: &[&str] = &[
        "Game.appid",
        "Game.name",
        "Game.maxPlayers",
        "Game.exeName",
        "Game.launchCommand",
        "Game.gameArgs",
        "Game.goldberg",
        "Game.goldbergInvites",
        "Game.goldbergDisableLan",
        "Game.unityUiScale",
        "Game.resizeGame",
    ];
    for key in extract.assignments.keys() {
        if !MAPPED.contains(&key.as_str()) {
            notes.push(format!("Unmapped Janus field `{key}` preserved only in notes."));
        }
    }
    let _ = file_stem;

    build_draft(
        SourceKind::Janus,
        source_path,
        RenderInput {
            slug,
            name,
            authors: Vec::new(),
            min_players: 2,
            max_players,
            steam_appid,
            store: steam_appid.map(|_| StoreKind::Steam),
            exe_names: vec![exe.rsplit('/').next().unwrap_or(&exe).to_string()],
            extends,
            fs_write,
            network,
            exe,
            runner,
            umu_gameid,
            umu_store,
            args,
            env: Default::default(),
            on_resize,
            stagger_ms: None,
            options,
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
    fn falls_back_to_build_command_exe() {
        let src = r#"
            Game.appid = 251570;
            Game.name = "7 Days to Die";
            Game.maxPlayers = 8;
            Game.goldberg = true;
            Game.buildCommand = function (ctx) { return [`${ctx.gameDir}/7DaysToDie.x86_64`]; };
        "#;
        let extract = parse_js(src, "demo.js").expect("parse");
        assert_eq!(extract.build_command_exe.as_deref(), Some("7DaysToDie.x86_64"));
        let draft = convert_janus_js(&extract, "demo.js", "demo").expect("convert");
        assert!(draft.toml.contains("exe = \"7DaysToDie.x86_64\""));
    }

    #[test]
    fn converts_janus_goldberg_invites_and_ui_scale() {
        let src = r#"
            Game.appid = 632360;
            Game.name = "Risk of Rain 2";
            Game.maxPlayers = 4;
            Game.exeName = "Risk of Rain 2.exe";
            Game.goldberg = true;
            Game.goldbergDisableLan = false;
            Game.goldbergInvites = true;
            Game.unityUiScale = true;
            Game.resizeGame = "unity";
            Game.gameArgs = "--disableCrossplay";
            Game.play = function (ctx) {};
        Janus.addOption("uiScale", { label: "UI scale", type: "choice", choices: ["auto", "1.0"], default: "auto" });
        "#;
        let extract = parse_js(src, "demo.js").expect("parse");
        let draft = convert_janus_js(&extract, "demo.js", "demo").expect("convert");
        assert_eq!(draft.slug, "risk-of-rain-2");
        assert!(draft.toml.contains("steam_appid = 632360"));
        assert!(draft.toml.contains("net:gbe-fork-invites@2026"));
        assert!(draft.toml.contains("id = \"ui_scale\""));
        assert!(draft.toml.contains("on_resize = \"wasm_hook\""));
        assert!(draft.toml.contains("--disableCrossplay"));
        assert!(draft.notes.contains("# TODO(wasm-hook)"));
    }
}
