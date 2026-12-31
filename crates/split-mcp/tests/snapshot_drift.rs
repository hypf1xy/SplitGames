// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::PathBuf;

use split_mcp::snapshot::tools_snapshot_json;

// Router `list_all` is sorted by name; snapshot order is deterministic.
const EXPECTED_TOOLS: [&str; 9] = [
    "splitgames_capture_tile_screenshot",
    "splitgames_diff_game_update",
    "splitgames_diff_logs",
    "splitgames_dry_run_matrix",
    "splitgames_inspect_binary",
    "splitgames_launch_headless_smoke",
    "splitgames_plan_and_diff",
    "splitgames_probe_game",
    "splitgames_validate_recipe",
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("crate lives under <repo>/crates/split-mcp")
        .to_path_buf()
}

#[test]
fn tools_snapshot_matches_file() {
    let generated = tools_snapshot_json().expect("snapshot generation");
    let path = repo_root().join("schemas").join("mcp-tools.snapshot.json");
    if std::env::var_os("UPDATE_MCP_SNAPSHOT").is_some_and(|v| v == "1") {
        fs::create_dir_all(path.parent().unwrap()).expect("create schemas/");
        fs::write(&path, &generated).expect("write snapshot");
        return;
    }
    let existing = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "missing snapshot {}: {e}\nRun: UPDATE_MCP_SNAPSHOT=1 cargo test -p split-mcp --test snapshot_drift",
            path.display()
        )
    });
    assert_eq!(
        existing, generated,
        "mcp-tools snapshot drift detected\nRun: UPDATE_MCP_SNAPSHOT=1 cargo test -p split-mcp --test snapshot_drift"
    );
}

#[test]
fn snapshot_has_nine_tools_with_schemas_and_annotations() {
    let generated = tools_snapshot_json().expect("snapshot generation");
    let tools: Vec<serde_json::Value> =
        serde_json::from_str(&generated).expect("snapshot is a JSON array");
    assert_eq!(tools.len(), 9);
    let names: Vec<&str> = tools.iter().filter_map(|t| t.get("name").and_then(|v| v.as_str())).collect();
    assert_eq!(names, EXPECTED_TOOLS);
    for tool in &tools {
        let input = tool.get("inputSchema").expect("inputSchema present");
        assert_eq!(
            input.get("$schema").and_then(|v| v.as_str()),
            Some("https://json-schema.org/draft/2020-12/schema"),
            "inputSchema must be JSON Schema 2020-12 for {}",
            tool.get("name").and_then(|v| v.as_str()).unwrap_or("?")
        );
        assert_eq!(
            input.get("additionalProperties").and_then(|v| v.as_bool()),
            Some(false),
            "inputSchema must forbid additionalProperties"
        );
        assert!(tool.get("outputSchema").is_some_and(|v| !v.is_null()), "outputSchema present");
        let annotations = tool.get("annotations").expect("annotations present");
        assert_eq!(
            annotations.get("destructiveHint").and_then(|v| v.as_bool()),
            Some(false),
            "destructiveHint must be explicitly false"
        );
        assert!(annotations.get("readOnlyHint").is_some(), "readOnlyHint present");
        assert!(annotations.get("idempotentHint").is_some(), "idempotentHint present");
        assert!(annotations.get("openWorldHint").is_some(), "openWorldHint present");
    }
}
