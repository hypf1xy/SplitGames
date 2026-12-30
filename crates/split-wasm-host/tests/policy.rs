// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::parse_recipe_toml;
use split_wasm_host::policy::Policy;

const RECIPE: &str = r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "test-game"
name = "Test Game"
version = "1.0.0"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR", "$MODS"]
fs_write = ["$SAVES", "$TMP"]
network = "virtual_lan_only"
allow_wasm_plugin = true

[launch]
exe = "game"
umu_gameid = "123456"
umu_store = "steam"
ready_when = { all_of = ["gamescope_ready_fd"] }
"#;

#[test]
fn policy_maps_recipe_capabilities() {
    let recipe = parse_recipe_toml(RECIPE).expect("recipe parses");
    let policy = Policy::from_recipe(&recipe);
    assert!(policy.allow_read("gamedir"));
    assert!(policy.allow_read("mod_overlay"));
    assert!(!policy.allow_read("saves"));
    assert!(policy.allow_write("saves"));
    assert!(policy.allow_write("tmp"));
    assert!(!policy.allow_write("gamedir"));
    assert!(policy.allow_net_virtual_lan);
    assert!(!policy.allow_net_internet);
    assert!(!policy.allow_patch_ast);
    assert!(!policy.allow_ui_prompt);
}

#[test]
fn extra_allowances_widen_policy() {
    let policy = Policy::default()
        .with_extra_read(&["config".into()])
        .with_extra_write(&["windata".into()]);
    assert!(policy.allow_read("config"));
    assert!(policy.allow_write("windata"));
    assert!(!policy.allow_read("gamedir"));
}
