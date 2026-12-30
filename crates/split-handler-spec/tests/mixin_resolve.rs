// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;
use split_handler_spec::{
    CapabilityTier, ErrorCode, MIXIN_V1_SCHEMA, MixinRegistry, NetworkStrategy, RunnerKind,
    UpscalerMode, VfsLayerKind, parse_mixin_toml, resolve_recipe_toml,
};

const EXPECTED_BUILTIN_IDS: &[&str] = &[
    "engine:unreal4@1",
    "engine:unreal5@2",
    "engine:unity-mono@1",
    "engine:unity-il2cpp@1",
    "engine:source@1",
    "native:linux-sdl@1",
    "engine:godot4@1",
    "game:minecraft-java@1",
    "net:gbe-fork-invites@2026",
    "net:gbe-coldclient@2026",
    "net:eos-nemirtingas@2026",
    "input:xinput-isolated@1",
    "runtime:proton-umu@1",
];

#[test]
fn all_13_builtin_mixins_load_and_validate() {
    let reg = MixinRegistry::builtin();
    for id in EXPECTED_BUILTIN_IDS {
        assert!(reg.get(id).is_some(), "missing built-in mixin {id}");
    }
    assert_eq!(reg.ids().count(), EXPECTED_BUILTIN_IDS.len());
}

#[test]
fn resolves_minimal_delta_recipe_with_archetype_and_helpers() {
    let reg = MixinRegistry::builtin();
    let delta_recipe = r#"
schema = "splitgames.recipe/v2"
extends = ["engine:unreal5@2", "net:gbe-coldclient@2026", "input:xinput-isolated@1", "runtime:proton-umu@1"]

[meta]
slug = "minimal-ue5-coop"
name = "Minimal UE5 Coop"
version = "1.0.0"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "virtual_lan_only"

[launch]
exe = "Binaries/Win64/Game.exe"
umu_gameid = "123456"
umu_store = "steam"
args = ["-SkipIntro"]
"#;

    let resolved = resolve_recipe_toml(delta_recipe, &reg).expect("delta recipe resolves");
    assert_eq!(
        resolved.mixins_resolved,
        vec![
            "engine:unreal5@2",
            "net:gbe-coldclient@2026",
            "input:xinput-isolated@1",
            "runtime:proton-umu@1",
        ]
    );
    assert_eq!(resolved.computed_tier, CapabilityTier::Tier3);
    assert_eq!(resolved.recipe.launch.runner, RunnerKind::Umu);
    assert_eq!(resolved.recipe.launch.min_vram_mb, 2048);
    assert_eq!(
        resolved.recipe.performance.default_upscaler,
        UpscalerMode::Fsr
    );
    assert_eq!(
        resolved.recipe.launch.args,
        vec!["-windowed", "-ResX={tile.w}", "-ResY={tile.h}", "-SkipIntro"]
    );
    assert_eq!(
        resolved.recipe.network.strategy,
        vec![NetworkStrategy::ColdClientLoader]
    );
    assert_eq!(resolved.recipe.vfs.layers.len(), 1);
    assert_eq!(resolved.recipe.vfs.layers[0].kind, VfsLayerKind::Emulator);
    assert_eq!(resolved.recipe.vfs.layers[0].id, "gbe-coldclient");
    assert!(resolved.recipe.needs.distinct_identity);
    assert!(resolved.recipe.needs.input_without_focus);
}

#[test]
fn rejects_capability_escalation_with_exit_21() {
    let reg = MixinRegistry::builtin();
    let escalated = r#"
schema = "splitgames.recipe/v2"
extends = ["net:gbe-coldclient@2026"]

[meta]
slug = "restricted-game"
name = "Restricted Game"
version = "1.0.0"
min_players = 2
max_players = 2

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "none"

[launch]
exe = "Game.exe"
umu_gameid = "999999"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#;

    let err = resolve_recipe_toml(escalated, &reg).expect_err("must reject escalation");
    assert_eq!(err.code(), ErrorCode::CapabilityEscalation);
    assert_eq!(err.code().exit_code(), 21);
    assert!(
        err.to_string().contains("net:gbe-coldclient@2026"),
        "unexpected error: {err}"
    );
    assert!(
        err.suggestion()
            .is_some_and(|s| s.contains("virtual_lan_only")),
        "missing actionable suggestion: {:?}",
        err.suggestion()
    );
}

#[test]
fn rejects_fs_write_wasm_and_hidraw_escalations() {
    let mut reg = MixinRegistry::empty();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:fs-need@1"
[capabilities]
fs_write = ["$WINDATA"]
"#
    ))
    .unwrap();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:wasm-need@1"
[capabilities]
allow_wasm_plugin = true
"#
    ))
    .unwrap();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:hidraw-open@1"
[capabilities]
hide_unassigned_hidraw = false
"#
    ))
    .unwrap();

    let base = |ext: &str| {
        format!(
            r#"
schema = "splitgames.recipe/v2"
extends = ["{ext}"]
[meta]
slug = "cap-test"
name = "Cap Test"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "none"
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
"#
        )
    };

    for mixin in ["test:fs-need@1", "test:wasm-need@1", "test:hidraw-open@1"] {
        let err = resolve_recipe_toml(&base(mixin), &reg).expect_err("must escalate");
        assert_eq!(err.code(), ErrorCode::CapabilityEscalation, "{mixin}");
    }
}

#[test]
fn rejects_cycles_and_incompatible_mixin_versions_with_exit_22() {
    let mut reg = MixinRegistry::empty();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:a@1"
extends = ["test:b@1"]
"#
    ))
    .unwrap();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:b@1"
extends = ["test:a@1"]
"#
    ))
    .unwrap();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:c@1"
"#
    ))
    .unwrap();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:c@2"
"#
    ))
    .unwrap();

    let make_recipe = |extends: &str| {
        format!(
            r#"
schema = "splitgames.recipe/v2"
extends = [{extends}]
[meta]
slug = "cycle-test"
name = "Cycle Test"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
network = "none"
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
"#
        )
    };

    let cycle_err = resolve_recipe_toml(&make_recipe(r#""test:a@1""#), &reg)
        .expect_err("must reject cycle");
    assert_eq!(cycle_err.code(), ErrorCode::MixinConflict);
    assert_eq!(cycle_err.code().exit_code(), 22);
    assert!(cycle_err.to_string().contains("cycle"));

    let version_err = resolve_recipe_toml(&make_recipe(r#""test:c@1", "test:c@2""#), &reg)
        .expect_err("must reject conflicting majors");
    assert_eq!(version_err.code(), ErrorCode::MixinConflict);

    let missing_err = resolve_recipe_toml(&make_recipe(r#""test:missing@1""#), &reg)
        .expect_err("must reject unknown mixin");
    assert_eq!(missing_err.code(), ErrorCode::MixinConflict);
}

#[test]
fn merge_rules_cover_scalars_replace_sets_maps_diamond_and_max_tier() {
    let mut reg = MixinRegistry::empty();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "base:root@1"
tier = "tier2"

[match]
tested_build_ids = ["100", "200"]

[launch]
runner = "native-linux"
args = ["--old-1", "--old-2"]
ready_when = "gamescope_ready_fd"

[launch.env]
KEEP = "from_root"
OVERRIDE = "from_root"

[vfs]
persistent_paths = ["$SAVES/slot", "$SAVES/shared"]
layers = [{{ kind = "emulator", id = "old-emu" }}]

[[config]]
root = "windata"
file = "cfg.json"
format = "json"
[config.set]
"/ui" = {{ scale = 1, theme = "dark" }}
"/lang" = "en"

[[options]]
id = "mode"
type = "enum"
default = "coop"
label = "Mode"
choices = ["coop", "versus"]
"#
    ))
    .unwrap();

    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "mid:left@1"
extends = ["base:root@1"]
tier = "tier0"
[launch]
min_vram_mb = 1024
[vfs]
persistent_paths = ["$SAVES/shared", "$SAVES/left"]
"#
    ))
    .unwrap();

    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "mid:right@1"
extends = ["base:root@1"]
tier = "tier1"
[launch]
min_vram_mb = 2048
[launch.env]
OVERRIDE = "from_right"
"#
    ))
    .unwrap();

    let recipe = r#"
schema = "splitgames.recipe/v2"
extends = ["mid:left@1", "mid:right@1"]

[meta]
slug = "merge-demo"
name = "Merge Demo"
version = "1.0.0"
min_players = 2
max_players = 4

[match]
tested_build_ids = ["200", "300"]

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "none"

[launch]
exe = "game"
args = ["$REPLACE", "--fresh"]

[launch.env]
GAME_ONLY = "1"

[vfs]
layers = [{ kind = "handler_assets", id = "$REPLACE" }, { kind = "handler_assets", id = "new-assets" }]
persistent_paths = ["$SAVES/left", "$WINDATA/cfg"]

[[config]]
root = "windata"
file = "cfg.json"
format = "json"
[config.set]
"/ui" = { scale = 2 }
"/audio" = "balanced"

[[options]]
id = "mode"
type = "enum"
default = "versus"
label = "Play Mode"
choices = ["coop", "versus"]
"#;

    let resolved = resolve_recipe_toml(recipe, &reg).expect("diamond DAG resolves");
    // Diamond base:root@1 appears once before mid:left@1 and mid:right@1.
    assert_eq!(
        resolved.mixins_resolved,
        vec!["base:root@1", "mid:left@1", "mid:right@1"]
    );
    // Effective tier cannot be downgraded below base:root@1's tier2 even though recipe has network=none and $REPLACE dropped emulator layer.
    assert_eq!(resolved.computed_tier, CapabilityTier::Tier2);
    // Scalar LWW: mid:right@1 overwrote mid:left@1.
    assert_eq!(resolved.recipe.launch.min_vram_mb, 2048);
    // Ordered arrays reset via $REPLACE.
    assert_eq!(resolved.recipe.launch.args, vec!["--fresh"]);
    assert_eq!(resolved.recipe.vfs.layers.len(), 1);
    assert_eq!(resolved.recipe.vfs.layers[0].id, "new-assets");
    // Sets union + deduplicate preserving order.
    assert_eq!(
        resolved.recipe.match_info.tested_build_ids,
        vec!["100", "200", "300"]
    );
    assert_eq!(
        resolved.recipe.vfs.persistent_paths,
        vec!["$SAVES/slot", "$SAVES/shared", "$SAVES/left", "$WINDATA/cfg"]
    );
    // Maps deep-merge.
    assert_eq!(resolved.recipe.launch.env["KEEP"], "from_root");
    assert_eq!(resolved.recipe.launch.env["OVERRIDE"], "from_right");
    assert_eq!(resolved.recipe.launch.env["GAME_ONLY"], "1");
    assert_eq!(
        resolved.recipe.config[0].set["/ui"],
        json!({ "scale": 2, "theme": "dark" })
    );
    assert_eq!(resolved.recipe.config[0].set["/lang"], json!("en"));
    assert_eq!(resolved.recipe.config[0].set["/audio"], json!("balanced"));
    assert_eq!(resolved.recipe.options.len(), 1);
    assert_eq!(resolved.recipe.options[0].default, json!("versus"));
}

#[test]
fn parse_mixin_rejects_unknown_fields() {
    let bad = format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:bad@1"
unknown_key = true
"#
    );
    assert!(parse_mixin_toml(&bad).is_err());
}

#[test]
fn mixin_lobby_merges_field_by_field_and_recipe_overrides() {
    let mut reg = MixinRegistry::empty();
    reg.insert_toml(&format!(
        r#"
schema = "{MIXIN_V1_SCHEMA}"
id = "test:lobby@1"
[lifecycle]
[lifecycle.lobby]
enabled = true
host_ready = {{ port_listening = {{ proto = "udp", port = 47584, timeout_ms = 5000 }} }}
join_timeout_ms = 5000
expected_peers = 3
join_method = "config"
"#
    ))
    .unwrap();

    let resolved = resolve_recipe_toml(
        r#"
schema = "splitgames.recipe/v2"
extends = ["test:lobby@1"]

[meta]
slug = "lobby-merge"
name = "Lobby Merge"
version = "1.0.0"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "virtual_lan_only"

[launch]
exe = "Game.exe"
umu_gameid = "1"
umu_store = "steam"
ready_when = "gamescope_ready_fd"

[lifecycle]
[lifecycle.lobby]
join_timeout_ms = 1000
"#,
        &reg,
    )
    .expect("mixin lobby merges");
    let lobby = resolved.recipe.lifecycle.lobby.expect("lobby merged");
    assert!(lobby.enabled);
    assert_eq!(lobby.host_seat, 1);
    assert_eq!(lobby.expected_peers, Some(3));
    assert_eq!(lobby.join_timeout_ms, Some(1000)); // recipe last-write-wins
    assert!(lobby.host_ready.is_some());
}
