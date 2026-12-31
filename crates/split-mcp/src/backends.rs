// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Injectable backends for the stateful / launch-adjacent tools.
//!
//! Default backends are fail-closed: `launch_headless_smoke` and
//! `capture_tile_screenshot` never spawn a game or gamescope in this build.
//! `probe_game` is static-only (no live trace collection, no waiting).

use std::path::Path;
use std::sync::Arc;

use split_core::handler_plan::{PlanOptions, compile_plan, load_plan_lock};
use split_core::recipe_matrix::{
    MATRIX_COMPOSITORS, MATRIX_DISPLAY_PROFILES, MATRIX_PLAYER_COUNTS, MatrixCheckOptions,
    MatrixCheckReport, run_matrix_check,
};
use split_core::run::doctor::collect_system_report;
use split_handler_spec::PlanLock;
use split_probe::DraftOptions;
use split_probe::build_report;
use split_probe::render_draft_recipe;
use split_probe::static_inspect::{EngineGuess, inspect_binary_file, scan_layout};
use split_probe::trace::TraceFacts;

use crate::error::McpError;
use crate::tools::{ProbeOutput, ScreenshotOutput, SmokeOutput};

pub trait PlanBackend: Send + Sync {
    fn compile(&self, path: &Path, players: u8) -> Result<PlanLock, McpError>;
    fn load_compare(&self, path: &Path) -> Result<PlanLock, McpError>;
}

pub struct RealPlanBackend;

impl PlanBackend for RealPlanBackend {
    fn compile(&self, path: &Path, players: u8) -> Result<PlanLock, McpError> {
        let doctor = collect_system_report();
        let opts = PlanOptions {
            players,
            ..PlanOptions::default()
        };
        compile_plan(path, &opts, &doctor).map_err(|e| McpError::Spec(e.to_string()))
    }

    fn load_compare(&self, path: &Path) -> Result<PlanLock, McpError> {
        load_plan_lock(path).map_err(|e| McpError::Spec(e.to_string()))
    }
}

pub trait MatrixBackend: Send + Sync {
    fn run(
        &self,
        path: &Path,
        players: &[u8],
        resolutions: &[String],
        compositors: &[String],
    ) -> Result<MatrixCheckReport, McpError>;
}

pub struct RealMatrixBackend;

impl MatrixBackend for RealMatrixBackend {
    fn run(
        &self,
        path: &Path,
        players: &[u8],
        resolutions: &[String],
        compositors: &[String],
    ) -> Result<MatrixCheckReport, McpError> {
        if players.is_empty() || resolutions.is_empty() || compositors.is_empty() {
            return Err(McpError::InvalidInput(
                "players, resolutions and compositors must be non-empty".to_owned(),
            ));
        }
        for p in players {
            if !MATRIX_PLAYER_COUNTS.contains(p) {
                return Err(McpError::InvalidInput(format!(
                    "unsupported player count {p}; supported: {MATRIX_PLAYER_COUNTS:?}"
                )));
            }
        }
        for r in resolutions {
            if !MATRIX_DISPLAY_PROFILES.contains(&r.as_str()) {
                return Err(McpError::InvalidInput(format!(
                    "unsupported resolution {r:?}; supported: {MATRIX_DISPLAY_PROFILES:?}"
                )));
            }
        }
        for c in compositors {
            if !MATRIX_COMPOSITORS.contains(&c.as_str()) {
                return Err(McpError::InvalidInput(format!(
                    "unsupported compositor {c:?}; supported: {MATRIX_COMPOSITORS:?}"
                )));
            }
        }
        let mut report = run_matrix_check(path, &MatrixCheckOptions::default())
            .map_err(|e| McpError::Spec(e.to_string()))?;
        let players_set: Vec<u8> = players.to_vec();
        let resolutions_set: Vec<&str> = resolutions.iter().map(String::as_str).collect();
        let compositors_set: Vec<&str> = compositors.iter().map(String::as_str).collect();
        report.cells.retain(|cell| {
            players_set.contains(&cell.players)
                && resolutions_set.contains(&cell.display.as_str())
                && compositors_set.contains(&cell.compositor.as_str())
        });
        report.total_cells = report.cells.len();
        report.passed = report
            .cells
            .iter()
            .filter(|c| matches!(c.status, split_core::recipe_matrix::MatrixCellStatus::Passed))
            .count();
        report.skipped = report
            .cells
            .iter()
            .filter(|c| {
                matches!(c.status, split_core::recipe_matrix::MatrixCellStatus::SkippedOutOfRange)
            })
            .count();
        report.failed = report
            .cells
            .iter()
            .filter(|c| matches!(c.status, split_core::recipe_matrix::MatrixCellStatus::Failed))
            .count();
        Ok(report)
    }
}

pub trait ProbeBackend: Send + Sync {
    fn probe(&self, game_dir: &Path, duration_sec: u32) -> Result<ProbeOutput, McpError>;
}

/// Static-only probe: layout scan + binary inspection, empty trace facts.
/// `duration_sec` is validated by the caller but never waited on or used to
/// collect a live trace in this build.
pub struct StaticProbeBackend;

impl ProbeBackend for StaticProbeBackend {
    fn probe(&self, game_dir: &Path, _duration_sec: u32) -> Result<ProbeOutput, McpError> {
        let profile = scan_layout(game_dir, 4).map_err(|e| McpError::Probe(e.to_string()))?;
        let exe_rel = profile
            .draft
            .executable
            .strip_prefix(game_dir)
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(|_| McpError::Probe("scanned executable is outside the game directory".to_owned()))?;
        let static_inspect = inspect_binary_file(&game_dir.join(&exe_rel))
            .map_err(|e| McpError::Probe(e.to_string()))?;
        let report = build_report(Some(static_inspect.clone()), TraceFacts::default());
        let slug = if split_core::valid_slug(&profile.draft.id) {
            profile.draft.id.clone()
        } else {
            game_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "game".to_owned())
        };
        let draft = render_draft_recipe(
            &report,
            &DraftOptions {
                slug,
                name: profile.draft.name.clone(),
                exe_rel,
                umu_gameid: None,
                umu_store: None,
            },
        )
        .map_err(|e| McpError::Probe(e.to_string()))?;
        Ok(ProbeOutput {
            engine_guess: engine_guess_name(static_inspect.engine_guess),
            confidence: report.confidence,
            sdks: static_inspect.sdks.iter().map(|s| format!("{s:?}").to_lowercase()).collect(),
            save_paths: Vec::new(),
            mutexes: Vec::new(),
            ports: Vec::new(),
            draft_recipe_toml: draft,
        })
    }
}

fn engine_guess_name(guess: EngineGuess) -> String {
    format!("{guess:?}").to_lowercase()
}

pub trait SmokeBackend: Send + Sync {
    fn launch(&self, path: &Path, seats: u8, timeout_sec: u32) -> Result<SmokeOutput, McpError>;
}

/// Fail-closed: no gamescope / game launch in P3-02. Real smoke runs are
/// P3-03 (`qa/smoke.toml`, `exit_code_sentinel`).
pub struct UnavailableSmoke;

impl SmokeBackend for UnavailableSmoke {
    fn launch(&self, _path: &Path, _seats: u8, _timeout_sec: u32) -> Result<SmokeOutput, McpError> {
        Err(McpError::BackendUnavailable(
            "headless smoke backend unavailable in this build; real gamescope launch is deferred to P3-03".to_owned(),
        ))
    }
}

pub trait ScreenshotBackend: Send + Sync {
    fn capture(&self, run_id: &str, seat: u8) -> Result<ScreenshotOutput, McpError>;
}

/// Fail-closed: no Wayland tile capture in P3-02.
pub struct UnavailableScreenshot;

impl ScreenshotBackend for UnavailableScreenshot {
    fn capture(&self, _run_id: &str, _seat: u8) -> Result<ScreenshotOutput, McpError> {
        Err(McpError::BackendUnavailable(
            "tile screenshot backend unavailable in this build; real Wayland capture needs hardware testing".to_owned(),
        ))
    }
}

#[derive(Clone)]
pub struct Backends {
    pub plan: Arc<dyn PlanBackend>,
    pub matrix: Arc<dyn MatrixBackend>,
    pub probe: Arc<dyn ProbeBackend>,
    pub smoke: Arc<dyn SmokeBackend>,
    pub screenshot: Arc<dyn ScreenshotBackend>,
}

impl Default for Backends {
    fn default() -> Self {
        Self {
            plan: Arc::new(RealPlanBackend),
            matrix: Arc::new(RealMatrixBackend),
            probe: Arc::new(StaticProbeBackend),
            smoke: Arc::new(UnavailableSmoke),
            screenshot: Arc::new(UnavailableScreenshot),
        }
    }
}
