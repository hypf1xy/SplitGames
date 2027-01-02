// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed inputs/outputs and pure service logic for the nine §6.9 tools.
//! Stateful tools delegate to injectable [`crate::backends::Backends`];
//! `inspect_binary`, `diff_game_update` and `diff_logs` are pure.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use split_core::handler_plan::diff_plans;
use split_core::sigpatch::plan_aob_patch;
use split_handler_spec::{
    MixinRegistry, parse_recipe_toml, resolve_recipe_toml, validate_safe_rel_path,
};
use split_probe::static_inspect::{EngineGuess, inspect_binary_file};

use crate::backends::Backends;
use crate::error::{MAX_FILE_BYTES, McpError, read_capped_file};

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_recipe(path: &PathBuf) -> Result<String, McpError> {
    let bytes = read_capped_file(path, MAX_FILE_BYTES)?;
    String::from_utf8(bytes).map_err(|_| McpError::Spec(format!("{} is not valid UTF-8", path.display())))
}

fn read_text_file(path: &PathBuf, max_bytes: u64) -> Result<String, McpError> {
    let bytes = read_capped_file(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|_| McpError::Spec(format!("{} is not valid UTF-8", path.display())))
}

// --- splitgames_validate_recipe ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidateRecipeInput {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidateRecipeOutput {
    pub valid: bool,
    pub schema_version: Option<String>,
    pub computed_tier: Option<String>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub effective_capabilities: Option<serde_json::Value>,
}

pub fn validate_recipe(input: &ValidateRecipeInput) -> Result<ValidateRecipeOutput, McpError> {
    let text = read_recipe(&PathBuf::from(&input.path))?;
    match resolve_recipe_toml(&text, &MixinRegistry::builtin()) {
        Ok(resolved) => Ok(ValidateRecipeOutput {
            valid: true,
            schema_version: Some(resolved.recipe.schema.clone()),
            computed_tier: Some(format!("{:?}", resolved.computed_tier)),
            errors: Vec::new(),
            warnings: Vec::new(),
            effective_capabilities: Some(serde_json::to_value(&resolved.recipe.capabilities).map_err(|e| McpError::Spec(e.to_string()))?),
        }),
        Err(e) => Ok(ValidateRecipeOutput {
            valid: false,
            schema_version: None,
            computed_tier: None,
            errors: vec![e.to_string()],
            warnings: Vec::new(),
            effective_capabilities: None,
        }),
    }
}

// --- splitgames_plan_and_diff ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanAndDiffInput {
    pub path: String,
    pub players: u8,
    #[serde(default)]
    pub compare_plan: Option<String>,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IniDiff {
    pub seat: u8,
    pub root: String,
    pub file: String,
    pub format: Option<String>,
    pub key: String,
    pub action: String,
    pub before: Option<serde_json::Value>,
    pub after: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanAndDiffOutput {
    pub plan_lock: serde_json::Value,
    pub ini_diffs: Vec<IniDiff>,
    pub sample_bwrap_args: Vec<String>,
    pub plan_delta: Option<serde_json::Value>,
}

pub fn plan_and_diff(input: &PlanAndDiffInput, backends: &Backends) -> Result<PlanAndDiffOutput, McpError> {
    if !(1..=16).contains(&input.players) {
        return Err(McpError::InvalidInput(format!("players must be in 1..=16, got {}", input.players)));
    }
    let plan = backends.plan.compile(&PathBuf::from(&input.path), input.players)?;
    let ini_diffs = plan.config_diffs.iter().map(|d| IniDiff {
        seat: d.seat,
        root: format!("{:?}", d.root).to_lowercase(),
        file: d.file.clone(),
        format: d.format.as_ref().map(|f| format!("{f:?}").to_lowercase()),
        key: d.key.clone(),
        action: format!("{:?}", d.action).to_lowercase(),
        before: d.before.clone(),
        after: d.after.clone(),
    }).collect();
    let sample_bwrap_args = plan.seats.first().map(|s| s.bwrap_args.clone()).unwrap_or_default();
    let plan_delta = match &input.compare_plan {
        Some(compare) => {
            let other = backends.plan.load_compare(&PathBuf::from(compare))?;
            Some(serde_json::to_value(diff_plans(&plan, &other)).map_err(|e| McpError::Spec(e.to_string()))?)
        }
        None => None,
    };
    Ok(PlanAndDiffOutput {
        plan_lock: serde_json::to_value(&plan).map_err(|e| McpError::Spec(e.to_string()))?,
        ini_diffs,
        sample_bwrap_args,
        plan_delta,
    })
}

// --- splitgames_dry_run_matrix ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DryRunMatrixInput {
    pub path: String,
    pub players: Vec<u8>,
    pub resolutions: Vec<String>,
    pub compositors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatrixCase {
    pub players: u8,
    pub display: String,
    pub compositor: String,
    pub status: String,
    pub computed_tier: Option<String>,
    pub network_provider: Option<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DryRunMatrixOutput {
    pub passed: bool,
    pub cases: Vec<MatrixCase>,
    pub failed_cases: Vec<MatrixCase>,
}

pub fn dry_run_matrix(input: &DryRunMatrixInput, backends: &Backends) -> Result<DryRunMatrixOutput, McpError> {
    let report = backends.matrix.run(
        &PathBuf::from(&input.path),
        &input.players,
        &input.resolutions,
        &input.compositors,
    )?;
    let cases: Vec<MatrixCase> = report.cells.iter().map(|c| MatrixCase {
        players: c.players,
        display: c.display.clone(),
        compositor: c.compositor.clone(),
        status: format!("{:?}", c.status).to_lowercase(),
        computed_tier: c.computed_tier.clone(),
        network_provider: c.network_provider.clone(),
        warnings: c.warnings.clone(),
        error: c.error.clone(),
        error_code: c.error_code.as_ref().map(|e| format!("{e:?}")),
    }).collect();
    let failed_cases = cases.iter().filter(|c| c.status == "failed").cloned().collect();
    Ok(DryRunMatrixOutput {
        passed: report.failed == 0 && !cases.is_empty(),
        cases,
        failed_cases,
    })
}

// --- splitgames_inspect_binary ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectBinaryInput {
    pub exe_path: String,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectBinaryOutput {
    pub format: String,
    pub imports: Vec<String>,
    pub engine_guess: String,
    pub anticheat_flags: Vec<String>,
    pub recommended_mixins: Vec<String>,
}

fn recommended_mixins(guess: EngineGuess) -> Vec<String> {
    match guess {
        EngineGuess::Unity => vec!["engine:unity-mono@1".to_owned()],
        EngineGuess::Unreal => vec!["engine:unreal5@2".to_owned()],
        EngineGuess::Godot => vec!["engine:godot4@1".to_owned()],
        EngineGuess::NativeLinux => vec!["native:linux-sdl@1".to_owned()],
        EngineGuess::Unknown => Vec::new(),
    }
}

pub fn inspect_binary(input: &InspectBinaryInput) -> Result<InspectBinaryOutput, McpError> {
    let inspect = inspect_binary_file(&PathBuf::from(&input.exe_path))
        .map_err(|e| McpError::Probe(e.to_string()))?;
    Ok(InspectBinaryOutput {
        format: format!("{:?}", inspect.format).to_lowercase(),
        imports: inspect.imports,
        engine_guess: format!("{:?}", inspect.engine_guess).to_lowercase(),
        anticheat_flags: inspect.anti_cheat_markers,
        recommended_mixins: recommended_mixins(inspect.engine_guess),
    })
}

// --- splitgames_probe_game ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeGameInput {
    pub game_dir: String,
    pub duration_sec: u32,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeOutput {
    pub engine_guess: String,
    pub confidence: f32,
    pub sdks: Vec<String>,
    pub save_paths: Vec<String>,
    pub mutexes: Vec<String>,
    pub ports: Vec<String>,
    pub draft_recipe_toml: String,
}

pub fn probe_game(input: &ProbeGameInput, backends: &Backends) -> Result<ProbeOutput, McpError> {
    if input.duration_sec > 300 {
        return Err(McpError::InvalidInput("duration_sec must be in 0..=300".to_owned()));
    }
    backends.probe.probe(&PathBuf::from(&input.game_dir), input.duration_sec)
}

// --- splitgames_launch_headless_smoke ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaunchHeadlessSmokeInput {
    pub path: String,
    pub seats: u8,
    pub timeout_sec: u32,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SmokeOutput {
    pub run_id: String,
    pub status: String,
    pub child_exit_code: Option<i32>,
    pub reached_state: String,
    pub elapsed_ms: u64,
    pub failed_stage: Option<String>,
    pub screenshots: Vec<String>,
}

pub fn launch_headless_smoke(input: &LaunchHeadlessSmokeInput, backends: &Backends) -> Result<SmokeOutput, McpError> {
    if !(1..=4).contains(&input.seats) {
        return Err(McpError::InvalidInput(format!("seats must be in 1..=4, got {}", input.seats)));
    }
    if !(1..=600).contains(&input.timeout_sec) {
        return Err(McpError::InvalidInput("timeout_sec must be in 1..=600".to_owned()));
    }
    match backends.smoke.launch(&PathBuf::from(&input.path), input.seats, input.timeout_sec) {
        Ok(output) => Ok(output),
        Err(McpError::BackendUnavailable(_)) => Ok(SmokeOutput {
            run_id: String::new(),
            status: "unavailable".to_owned(),
            child_exit_code: None,
            reached_state: "unavailable".to_owned(),
            elapsed_ms: 0,
            failed_stage: Some("backend_unavailable".to_owned()),
            screenshots: Vec::new(),
        }),
        Err(e) => Err(e),
    }
}

// --- splitgames_diff_game_update ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffGameUpdateInput {
    pub recipe_path: String,
    pub game_dir: String,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AobMismatch {
    pub file: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffGameUpdateOutput {
    pub build_changed: bool,
    pub aob_mismatches: Vec<AobMismatch>,
    pub missing_paths: Vec<String>,
    pub errors: Vec<String>,
    pub suggested_patch: Option<String>,
}

/// Rejects any symlink component (intermediate or leaf) under `game_dir`.
fn reject_symlink_components(game_dir: &Path, rel: &str) -> Result<(), McpError> {
    let mut cur = game_dir.to_path_buf();
    for comp in std::path::Path::new(rel).components() {
        cur.push(comp);
        if let Ok(m) = std::fs::symlink_metadata(&cur)
            && m.file_type().is_symlink()
        {
            return Err(McpError::InvalidInput(format!(
                "symlink component in {rel:?}: {}",
                cur.display()
            )));
        }
    }
    Ok(())
}

pub fn diff_game_update(input: &DiffGameUpdateInput) -> Result<DiffGameUpdateOutput, McpError> {
    let recipe = parse_recipe_toml(&read_recipe(&PathBuf::from(&input.recipe_path))?)
        .map_err(|e| McpError::Spec(e.to_string()))?;
    let game_dir = PathBuf::from(&input.game_dir);
    let mut missing_paths: BTreeSet<String> = BTreeSet::new();
    let mut errors: Vec<String> = Vec::new();
    let mut aob_mismatches: Vec<AobMismatch> = Vec::new();
    let mut build_changed = false;

    validate_safe_rel_path("launch.exe", &recipe.launch.exe)
        .map_err(|e| McpError::Spec(e.to_string()))?;
    reject_symlink_components(&game_dir, &recipe.launch.exe)?;
    let exe_path = game_dir.join(&recipe.launch.exe);
    match read_capped_file(&exe_path, 64 * 1024 * 1024) {
        Ok(bytes) => {
            if !recipe.match_info.exe_sha256.is_empty()
                && !recipe.match_info.exe_sha256.iter().any(|h| h.eq_ignore_ascii_case(&sha256_hex(&bytes)))
            {
                build_changed = true;
            }
        }
        Err(McpError::Oversize(_)) => {
            build_changed = true;
            aob_mismatches.push(AobMismatch {
                file: recipe.launch.exe.clone(),
                detail: "executable exceeds 64 MiB inspect cap".to_owned(),
            });
        }
        Err(e) => {
            if matches!(e, McpError::Io { ref source, .. } if source.kind() == std::io::ErrorKind::NotFound) {
                missing_paths.insert(recipe.launch.exe.clone());
            } else {
                errors.push(format!("{}: {e}", recipe.launch.exe));
            }
            build_changed = true;
        }
    }

    for patch in &recipe.patches {
        validate_safe_rel_path("patch.file", &patch.file).map_err(|e| McpError::Spec(e.to_string()))?;
        reject_symlink_components(&game_dir, &patch.file)?;
        let target = game_dir.join(&patch.file);
        match read_capped_file(&target, 64 * 1024 * 1024) {
            Ok(bytes) => match plan_aob_patch(&bytes, patch) {
                Ok((planned, warning)) => {
                    if planned.status == split_handler_spec::PatchPlanStatus::Mismatch
                        || planned.match_offsets.len() != usize::try_from(planned.expected_matches).unwrap_or(0)
                    {
                        aob_mismatches.push(AobMismatch {
                            file: patch.file.clone(),
                            detail: warning.unwrap_or_else(|| format!("patch status {:?}", planned.status)),
                        });
                    }
                }
                Err(e) => aob_mismatches.push(AobMismatch {
                    file: patch.file.clone(),
                    detail: e.to_string(),
                }),
            },
            Err(McpError::Oversize(_)) => {
                aob_mismatches.push(AobMismatch {
                    file: patch.file.clone(),
                    detail: "patch target exceeds 64 MiB inspect cap".to_owned(),
                });
            }
            Err(e) => {
                if matches!(e, McpError::Io { ref source, .. } if source.kind() == std::io::ErrorKind::NotFound) {
                    missing_paths.insert(patch.file.clone());
                    aob_mismatches.push(AobMismatch {
                        file: patch.file.clone(),
                        detail: "patch target file missing".to_owned(),
                    });
                } else {
                    errors.push(format!("{}: {e}", patch.file));
                    aob_mismatches.push(AobMismatch {
                        file: patch.file.clone(),
                        detail: e.to_string(),
                    });
                }
            }
        }
    }

    let suggested_patch = if build_changed || !aob_mismatches.is_empty() {
        Some("Re-probe with split-probe trace and update match.exe_sha256 / patch patterns for the new build; MCP does not apply patches.".to_owned())
    } else {
        None
    };
    Ok(DiffGameUpdateOutput {
        build_changed,
        aob_mismatches,
        missing_paths: missing_paths.into_iter().collect(),
        errors,
        suggested_patch,
    })
}

// --- splitgames_diff_logs ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffLogsInput {
    pub run_a: String,
    pub run_b: String,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffLogsOutput {
    pub added_errors: Vec<String>,
    pub missing_events: Vec<String>,
    pub summary: String,
}

struct LogDigest {
    lines: usize,
    malformed: usize,
    errors: BTreeSet<String>,
    events: BTreeSet<String>,
}

fn digest_log(path: &PathBuf) -> Result<LogDigest, McpError> {
    let text = read_text_file(path, MAX_FILE_BYTES)?;
    let mut digest = LogDigest {
        lines: 0,
        malformed: 0,
        errors: BTreeSet::new(),
        events: BTreeSet::new(),
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        digest.lines += 1;
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            digest.malformed += 1;
            continue;
        };
        if let Some(event) = value.get("event").and_then(|v| v.as_str())
            .or_else(|| value.get("type").and_then(|v| v.as_str()))
        {
            digest.events.insert(event.to_owned());
        }
        let is_error = value.get("level").and_then(|v| v.as_str()).is_some_and(|l| l.eq_ignore_ascii_case("error"))
            || value.get("error").is_some();
        if is_error {
            let message = value.get("error").and_then(|v| v.as_str())
                .or_else(|| value.get("message").and_then(|v| v.as_str()))
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            digest.errors.insert(message);
        }
    }
    Ok(digest)
}

pub fn diff_logs(input: &DiffLogsInput) -> Result<DiffLogsOutput, McpError> {
    let a = digest_log(&PathBuf::from(&input.run_a))?;
    let b = digest_log(&PathBuf::from(&input.run_b))?;
    let added_errors: Vec<String> = b.errors.difference(&a.errors).cloned().collect();
    let missing_events: Vec<String> = a.events.difference(&b.events).cloned().collect();
    Ok(DiffLogsOutput {
        summary: format!(
            "a_lines={} b_lines={} a_malformed={} b_malformed={} added_errors={} missing_events={}",
            a.lines,
            b.lines,
            a.malformed,
            b.malformed,
            added_errors.len(),
            missing_events.len()
        ),
        added_errors,
        missing_events,
    })
}

// --- splitgames_capture_tile_screenshot ---

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptureTileScreenshotInput {
    pub run_id: String,
    pub seat: u8,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotOutput {
    pub width: u32,
    pub height: u32,
    pub sha256: String,
    pub mime_type: String,
    pub artifact_path: String,
}

pub fn capture_tile_screenshot(input: &CaptureTileScreenshotInput, backends: &Backends) -> Result<ScreenshotOutput, McpError> {
    if input.run_id.trim().is_empty()
        || input.run_id.len() > 64
        || input.run_id.starts_with(['.', '-'])
        || input.run_id.contains('/')
        || input.run_id.contains('\\')
        || input.run_id.contains("..")
        || input.run_id.contains('\0')
        || !input.run_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(McpError::InvalidInput(
            "run_id must be a 1..=64 char single component [A-Za-z0-9._-] without `/`, `\\` or `..`".to_owned(),
        ));
    }
    if input.seat > 3 {
        return Err(McpError::InvalidInput("seat must be in 0..=3".to_owned()));
    }
    backends.screenshot.capture(&input.run_id, input.seat)
}
