// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::sync::Arc;

use split_mcp::backends::{
    Backends, MatrixBackend, PlanBackend, ProbeBackend, ScreenshotBackend, SmokeBackend,
};
use split_mcp::error::McpError;
use split_mcp::tools::{
    CaptureTileScreenshotInput, DiffGameUpdateInput, DiffLogsInput, DryRunMatrixInput,
    InspectBinaryInput, LaunchHeadlessSmokeInput, PlanAndDiffInput, ProbeGameInput,
    ScreenshotOutput, SmokeOutput, ValidateRecipeInput, capture_tile_screenshot,
    diff_game_update, diff_logs, dry_run_matrix, inspect_binary, launch_headless_smoke,
    plan_and_diff, probe_game, validate_recipe,
};
use split_mcp::tools::{ProbeOutput, ValidateRecipeOutput};

const MINIMAL_RECIPE: &str = r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "test-game"
name = "Test Game"
version = "1.0.0"
min_players = 1
max_players = 2
[capabilities]
network = "none"
allow_wasm_plugin = false
allow_unsandboxed_helper = false
[launch]
exe = "game.exe"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
[vfs]
layers = []
"#;

fn write_file(dir: &Path, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents.as_ref()).expect("write fixture");
    path
}

struct FakePlanBackend;
impl PlanBackend for FakePlanBackend {
    fn compile(&self, _path: &Path, _players: u8) -> Result<split_handler_spec::PlanLock, McpError> {
        let json = r#"{
          "schema": "splitgames.plan/v1",
          "generated_at": "2026-12-26T16:00:00Z",
          "recipe_slug": "test-game",
          "recipe_version": "1.0.0",
          "players": 2,
          "computed_tier": "tier0",
          "network_provider": "native-lan",
          "vfs_backend": "kernel_overlayfs",
          "host": {"ntsync_available": true},
          "seats": [{"seat": 0, "tile_width": 960, "tile_height": 1080, "bwrap_args": ["--bind", "/game"], "gamescope_args": [], "launch_args": []}, {"seat": 1, "tile_width": 960, "tile_height": 1080, "bwrap_args": [], "gamescope_args": [], "launch_args": []}],
          "config_diffs": [{"seat": 0, "root": "windata", "file": "cfg.ini", "key": "Video.Width", "action": "set"}],
          "patches": [],
          "warnings": []
        }"#;
        split_handler_spec::parse_plan_lock_json(json).map_err(|e| McpError::Spec(e.to_string()))
    }

    fn load_compare(&self, _path: &Path) -> Result<split_handler_spec::PlanLock, McpError> {
        self.compile(_path, 2)
    }
}

struct FakeMatrixBackend;
impl MatrixBackend for FakeMatrixBackend {
    fn run(
        &self,
        _path: &Path,
        _players: &[u8],
        _resolutions: &[String],
        _compositors: &[String],
    ) -> Result<split_core::recipe_matrix::MatrixCheckReport, McpError> {
        Ok(split_core::recipe_matrix::MatrixCheckReport {
            schema: split_core::recipe_matrix::MATRIX_CHECK_SCHEMA.to_owned(),
            recipe_slug: "test-game".to_owned(),
            recipe_version: "1.0.0".to_owned(),
            mixins_resolved: Vec::new(),
            total_cells: 3,
            passed: 2,
            skipped: 0,
            failed: 1,
            build_match: None,
            warnings: Vec::new(),
            cells: vec![
                split_core::recipe_matrix::MatrixCellResult {
                    players: 2,
                    display: "1080p".to_owned(),
                    compositor: "kwin".to_owned(),
                    status: split_core::recipe_matrix::MatrixCellStatus::Passed,
                    seats: Vec::new(),
                    computed_tier: Some("Tier0".to_owned()),
                    network_provider: None,
                    warnings: Vec::new(),
                    error: None,
                    error_code: None,
                },
                split_core::recipe_matrix::MatrixCellResult {
                    players: 3,
                    display: "4K".to_owned(),
                    compositor: "niri".to_owned(),
                    status: split_core::recipe_matrix::MatrixCellStatus::Failed,
                    seats: Vec::new(),
                    computed_tier: None,
                    network_provider: None,
                    warnings: Vec::new(),
                    error: Some("tile too small".to_owned()),
                    error_code: None,
                },
            ],
        })
    }
}

struct FakeProbeBackend;
impl ProbeBackend for FakeProbeBackend {
    fn probe(&self, _game_dir: &Path, _duration_sec: u32) -> Result<ProbeOutput, McpError> {
        Ok(ProbeOutput {
            engine_guess: "unknown".to_owned(),
            confidence: 0.25,
            sdks: Vec::new(),
            save_paths: Vec::new(),
            mutexes: Vec::new(),
            ports: Vec::new(),
            draft_recipe_toml: "schema = \"splitgames.recipe/v2\"\n".to_owned(),
        })
    }
}

struct FakeSmokeBackend;
impl SmokeBackend for FakeSmokeBackend {
    fn launch(&self, _path: &Path, _seats: u8, _timeout_sec: u32) -> Result<SmokeOutput, McpError> {
        Ok(SmokeOutput {
            run_id: "run-1".to_owned(),
            status: "passed".to_owned(),
            child_exit_code: Some(0),
            reached_state: "ready".to_owned(),
            elapsed_ms: 42,
            failed_stage: None,
            screenshots: Vec::new(),
        })
    }
}

struct FakeScreenshotBackend;
impl ScreenshotBackend for FakeScreenshotBackend {
    fn capture(&self, _run_id: &str, _seat: u8) -> Result<ScreenshotOutput, McpError> {
        Ok(ScreenshotOutput {
            width: 960,
            height: 1080,
            sha256: "00".repeat(32),
            mime_type: "image/png".to_owned(),
            artifact_path: "/tmp/tile.png".to_owned(),
        })
    }
}

fn backends_with_fakes() -> Backends {
    Backends {
        plan: Arc::new(FakePlanBackend),
        matrix: Arc::new(FakeMatrixBackend),
        probe: Arc::new(FakeProbeBackend),
        smoke: Arc::new(FakeSmokeBackend),
        screenshot: Arc::new(FakeScreenshotBackend),
    }
}

#[test]
fn validate_recipe_accepts_valid_and_reports_invalid_without_error() {
    let td = tempfile::tempdir().unwrap();
    let path = write_file(td.path(), "recipe.toml", MINIMAL_RECIPE);
    let out: ValidateRecipeOutput =
        validate_recipe(&ValidateRecipeInput { path: path.to_string_lossy().into_owned() }).expect("valid");
    assert!(out.valid);
    assert_eq!(out.schema_version.as_deref(), Some("splitgames.recipe/v2"));
    assert_eq!(out.computed_tier.as_deref(), Some("Tier0"));
    assert!(out.effective_capabilities.is_some());

    let bad = MINIMAL_RECIPE.replace("slug = \"test-game\"", "slug = \"Bad Slug\"");
    let bad_path = write_file(td.path(), "bad.toml", bad);
    let out = validate_recipe(&ValidateRecipeInput { path: bad_path.to_string_lossy().into_owned() }).expect("invalid is structured, not error");
    assert!(!out.valid);
    assert!(!out.errors.is_empty());
}

#[test]
fn plan_and_diff_uses_backend_and_reports_diffs() {
    let td = tempfile::tempdir().unwrap();
    let path = write_file(td.path(), "recipe.toml", MINIMAL_RECIPE);
    let out = plan_and_diff(
        &PlanAndDiffInput {
            path: path.to_string_lossy().into_owned(),
            players: 2,
            compare_plan: None,
        },
        &backends_with_fakes(),
    )
    .expect("plan");
    assert_eq!(out.ini_diffs.len(), 1);
    assert_eq!(out.ini_diffs[0].key, "Video.Width");
    assert_eq!(out.sample_bwrap_args, vec!["--bind", "/game"]);
    assert!(out.plan_delta.is_none());
    assert!(plan_and_diff(
        &PlanAndDiffInput { path: path.to_string_lossy().into_owned(), players: 0, compare_plan: None },
        &backends_with_fakes(),
    )
    .is_err());
}

#[test]
fn dry_run_matrix_maps_failed_cases() {
    let td = tempfile::tempdir().unwrap();
    let path = write_file(td.path(), "recipe.toml", MINIMAL_RECIPE);
    let out = dry_run_matrix(
        &DryRunMatrixInput {
            path: path.to_string_lossy().into_owned(),
            players: vec![2, 3],
            resolutions: vec!["1080p".to_owned(), "4K".to_owned()],
            compositors: vec!["kwin".to_owned(), "niri".to_owned()],
        },
        &backends_with_fakes(),
    )
    .expect("matrix");
    assert!(!out.passed);
    assert_eq!(out.cases.len(), 2);
    assert_eq!(out.failed_cases.len(), 1);
}

#[test]
fn dry_run_matrix_real_backend_filters_to_requested_axes() {
    let td = tempfile::tempdir().unwrap();
    let path = write_file(td.path(), "recipe.toml", MINIMAL_RECIPE);
    let out = dry_run_matrix(
        &DryRunMatrixInput {
            path: path.to_string_lossy().into_owned(),
            players: vec![2],
            resolutions: vec!["1080p".to_owned()],
            compositors: vec!["kwin".to_owned()],
        },
        &Backends::default(),
    )
    .expect("real matrix");
    assert_eq!(out.cases.len(), 1);
    assert!(out.passed);
}

#[test]
fn inspect_binary_reports_unknown_stub() {
    let td = tempfile::tempdir().unwrap();
    let exe = write_file(td.path(), "game.exe", b"MZstub");
    let out = inspect_binary(&InspectBinaryInput { exe_path: exe.to_string_lossy().into_owned() }).expect("inspect");
    assert_eq!(out.format, "unknown");
    assert_eq!(out.engine_guess, "unknown");
    assert!(out.recommended_mixins.is_empty());
}

#[test]
fn probe_game_uses_fake_backend_and_rejects_long_duration() {
    let out = probe_game(
        &ProbeGameInput { game_dir: "/nonexistent".to_owned(), duration_sec: 10 },
        &backends_with_fakes(),
    )
    .expect("probe fake");
    assert_eq!(out.engine_guess, "unknown");
    assert!(probe_game(
        &ProbeGameInput { game_dir: "/nonexistent".to_owned(), duration_sec: 301 },
        &backends_with_fakes(),
    )
    .is_err());
}

#[test]
fn launch_headless_smoke_is_fail_closed_by_default() {
    let out = launch_headless_smoke(
        &LaunchHeadlessSmokeInput { path: "recipe.toml".to_owned(), seats: 2, timeout_sec: 30 },
        &Backends::default(),
    )
    .expect("unavailable is structured");
    assert_eq!(out.status, "unavailable");
    assert_eq!(out.failed_stage.as_deref(), Some("backend_unavailable"));
    assert_eq!(out.child_exit_code, None);

    let ok = launch_headless_smoke(
        &LaunchHeadlessSmokeInput { path: "recipe.toml".to_owned(), seats: 2, timeout_sec: 30 },
        &backends_with_fakes(),
    )
    .expect("fake smoke");
    assert_eq!(ok.status, "passed");
}

#[test]
fn diff_game_update_detects_build_change_and_aob_mismatch() {
    let td = tempfile::tempdir().unwrap();
    let game = td.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    // Empty exe: sha256 e3b0da82... is the known empty hash.
    std::fs::write(game.join("game.exe"), b"").unwrap();
    let recipe = format!(
        "{MINIMAL_RECIPE}\n[match]\nexe_sha256 = [\"0000000000000000000000000000000000000000000000000000000000000000\"]\n[[patches]]\nkind = \"aob\"\nfile = \"game.exe\"\npattern = \"48 8B 4? ?? 74 10\"\nreplace_at = 4\nreplace_bytes = \"EB\"\n"
    );
    let recipe_path = write_file(td.path(), "recipe.toml", recipe);
    let out = diff_game_update(&DiffGameUpdateInput {
        recipe_path: recipe_path.to_string_lossy().into_owned(),
        game_dir: game.to_string_lossy().into_owned(),
    })
    .expect("diff");
    // exe_sha256 above is deliberately wrong (all zeros, not the empty-file hash).
    assert!(out.build_changed);
    assert!(out.suggested_patch.is_some());
}

#[test]
fn diff_game_update_reports_missing_exe() {
    let td = tempfile::tempdir().unwrap();
    let game = td.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let recipe_path = write_file(td.path(), "recipe.toml", MINIMAL_RECIPE);
    let out = diff_game_update(&DiffGameUpdateInput {
        recipe_path: recipe_path.to_string_lossy().into_owned(),
        game_dir: game.to_string_lossy().into_owned(),
    })
    .expect("diff missing");
    assert!(out.build_changed);
    assert_eq!(out.missing_paths, vec!["game.exe".to_owned()]);
}

#[test]
fn diff_logs_reports_added_errors_and_missing_events() {
    let td = tempfile::tempdir().unwrap();
    let a = write_file(
        td.path(),
        "a.jsonl",
        "{\"event\":\"ready\",\"level\":\"info\"}\n{\"event\":\"crash\",\"level\":\"error\",\"message\":\"segfault\"}\n",
    );
    let b = write_file(
        td.path(),
        "b.jsonl",
        "{\"event\":\"ready\",\"level\":\"info\"}\n{\"event\":\"new_error\",\"level\":\"error\",\"message\":\"timeout\"}\n",
    );
    let out = diff_logs(&DiffLogsInput {
        run_a: a.to_string_lossy().into_owned(),
        run_b: b.to_string_lossy().into_owned(),
    })
    .expect("diff logs");
    assert_eq!(out.added_errors, vec!["timeout".to_owned()]);
    assert_eq!(out.missing_events, vec!["crash".to_owned()]);
    assert!(out.summary.contains("added_errors=1"));
}

#[test]
fn capture_tile_screenshot_is_fail_closed_by_default() {
    assert!(capture_tile_screenshot(
        &CaptureTileScreenshotInput { run_id: "run-1".to_owned(), seat: 0 },
        &Backends::default(),
    )
    .is_err());
    let ok = capture_tile_screenshot(
        &CaptureTileScreenshotInput { run_id: "run-1".to_owned(), seat: 1 },
        &backends_with_fakes(),
    )
    .expect("fake screenshot");
    assert_eq!(ok.width, 960);
    assert_eq!(ok.mime_type, "image/png");
}
