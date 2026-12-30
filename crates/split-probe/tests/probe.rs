// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use split_handler_spec::{ConfigFormat, ConfigRoot, parse_recipe_toml, validate_recipe};
use split_probe::{load_snapshot, render_config_fragment, teach, TeachOptions};

fn write_tree(root: &Path, files: &[(&str, &str)]) {
    for (rel, contents) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
    }
}

fn snapshot(files: &[(&str, &str)]) -> split_probe::Snapshot {
    let dir = tempfile::tempdir().unwrap();
    write_tree(dir.path(), files);
    // load_snapshot copies bytes, so the tempdir can drop after the load.
    load_snapshot(dir.path()).unwrap()
}

const BASELINE_INI: &str = "[Video]\nWidth=1920\nHeight=1080\nLastSeen=100\n";
const ROUND1_INI: &str = "[Video]\nWidth=1280\nHeight=1080\nLastSeen=200\nOneRound=1\n";
const ROUND2_INI: &str = "[Video]\nWidth=1280\nHeight=1080\nLastSeen=300\n";

#[test]
fn ini_two_round_accepts_stable_change_and_rejects_noise() {
    let base = snapshot(&[("config.ini", BASELINE_INI)]);
    let r1 = snapshot(&[("config.ini", ROUND1_INI)]);
    let r2 = snapshot(&[("config.ini", ROUND2_INI)]);
    let result = teach(
        &base,
        &r1,
        &r2,
        &TeachOptions {
            root: ConfigRoot::Game,
            slug: Some("demo".to_string()),
        },
    )
    .unwrap();
    assert_eq!(result.accepted.len(), 1);
    let op = &result.accepted[0];
    assert_eq!(op.file, "config.ini");
    assert_eq!(op.format, ConfigFormat::Ini);
    assert_eq!(
        op.set,
        BTreeMap::from([("Video.Width".to_string(), serde_json::json!("1280"))])
    );
    assert!(op.ops.is_empty());
    // LastSeen differs between rounds (volatile) and OneRound is single-round.
    assert_eq!(result.rejected.len(), 2);
    let keys: Vec<&str> = result.rejected.iter().map(|r| r.key.as_str()).collect();
    assert!(keys.contains(&"Video.LastSeen"));
    assert!(keys.contains(&"Video.OneRound"));
}

#[test]
fn registry_two_round_produces_user_reg_block() {
    let base = snapshot(&[(
        "user.reg",
        "WINE REGISTRY Version 2\n\n[Software\\\\Demo\\\\Video]\n\"Width\"=dword:00000780\n",
    )]);
    let changed = snapshot(&[(
        "user.reg",
        "WINE REGISTRY Version 2\n\n[Software\\\\Demo\\\\Video]\n\"Width\"=dword:00000500\n",
    )]);
    let result = teach(
        &base,
        &changed,
        &changed,
        &TeachOptions {
            root: ConfigRoot::Prefix,
            slug: None,
        },
    )
    .unwrap();
    assert_eq!(result.accepted.len(), 1);
    assert_eq!(result.accepted[0].format, ConfigFormat::Registry);
    assert_eq!(result.accepted[0].root, ConfigRoot::Prefix);
    assert!(result.rejected.is_empty());
}

#[test]
fn json_removal_in_both_rounds_becomes_config_ops_remove() {
    let base = snapshot(&[("cfg.json", "{\"keep\": 1, \"drop\": 2}")]);
    let changed = snapshot(&[("cfg.json", "{\"keep\": 1}")]);
    let result = teach(
        &base,
        &changed,
        &changed,
        &TeachOptions {
            root: ConfigRoot::Windata,
            slug: None,
        },
    )
    .unwrap();
    assert_eq!(result.accepted.len(), 1);
    assert!(result.accepted[0].set.is_empty());
    assert_eq!(result.accepted[0].ops.len(), 1);
    assert_eq!(result.accepted[0].ops[0].path, "/drop");
    assert!(result.accepted[0].ops[0].remove);
}

#[test]
fn generated_fragment_parses_and_validates_as_recipe_config() {
    let base = snapshot(&[("config.ini", BASELINE_INI)]);
    let r1 = snapshot(&[("config.ini", ROUND1_INI)]);
    let r2 = snapshot(&[("config.ini", ROUND2_INI)]);
    let result = teach(
        &base,
        &r1,
        &r2,
        &TeachOptions {
            root: ConfigRoot::Game,
            slug: None,
        },
    )
    .unwrap();
    let fragment = render_config_fragment(&result.accepted);
    assert!(fragment.contains("[[config]]"));
    assert!(fragment.contains("\"Video.Width\" = \"1280\""));
    let recipe = format!(
        r#"schema = "splitgames.recipe/v2"
[meta]
slug = "demo"
name = "Demo"
version = "1.0.0"
min_players = 1
max_players = 2
[capabilities]
[launch]
exe = "demo.exe"
umu_gameid = "demo"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
{fragment}"#
    );
    let parsed = parse_recipe_toml(&recipe).expect("fragment must parse as recipe TOML");
    assert_eq!(parsed.config.len(), 1);
    validate_recipe(&parsed).expect("generated [[config]] must validate");
}

#[test]
fn symlink_in_snapshot_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("real.ini"), "a=1\n").unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("real.ini"),
        dir.path().join("link.ini"),
    )
    .unwrap();
    assert!(load_snapshot(dir.path()).is_err());
}

#[test]
fn invalid_slug_is_rejected() {
    let base = snapshot(&[("config.ini", BASELINE_INI)]);
    let err = teach(
        &base,
        &base,
        &base,
        &TeachOptions {
            root: ConfigRoot::Game,
            slug: Some(".bad".to_string()),
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("invalid slug"));
}
