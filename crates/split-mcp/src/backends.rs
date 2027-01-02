// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Injectable backends for the stateful / launch-adjacent tools.
//!
//! Default backends are fail-closed: `launch_headless_smoke` and
//! `capture_tile_screenshot` never spawn a game or gamescope unless the
//! smoke backend is explicitly enabled (P3-03 opt-in). `probe_game` is
//! static-only (no live trace collection, no waiting).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use split_orchestrator::{
    GamescopeBackend, GamescopeLaunchConfig, build_gamescope_command, resolve_gamescope_exit_code,
};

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

use crate::error::{McpError, read_capped_file};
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
        // Canonicalize first: lexical strip_prefix is escapable via symlinks.
        let canon_dir = std::fs::canonicalize(game_dir).map_err(|source| McpError::Io {
            path: game_dir.to_path_buf(),
            source,
        })?;
        let profile = scan_layout(&canon_dir, 4).map_err(|e| McpError::Probe(e.to_string()))?;
        let exe_canon = std::fs::canonicalize(&profile.draft.executable).map_err(|source| {
            McpError::Io {
                path: profile.draft.executable.clone(),
                source,
            }
        })?;
        if !exe_canon.starts_with(&canon_dir) {
            return Err(McpError::Probe(
                "scanned executable escapes the canonical game directory".to_owned(),
            ));
        }
        let exe_rel = exe_canon
            .strip_prefix(&canon_dir)
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(|_| McpError::Probe("scanned executable is outside the game directory".to_owned()))?;
        let static_inspect = inspect_binary_file(&exe_canon)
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

/// Fail-closed: no gamescope / game launch unless explicitly enabled.
pub struct UnavailableSmoke;

impl SmokeBackend for UnavailableSmoke {
    fn launch(&self, _path: &Path, _seats: u8, _timeout_sec: u32) -> Result<SmokeOutput, McpError> {
        Err(McpError::BackendUnavailable(
            "headless smoke backend unavailable; set SPLIT_MCP_ENABLE_HEADLESS_SMOKE=1 with gamescope on PATH to enable".to_owned(),
        ))
    }
}

/// Opt-in real smoke backend (P3-03): one `gamescope --backend headless`
/// instance running the recipe's first seat, with `exit_code_sentinel`
/// (#2540) and a hard timeout. Only enabled via `Backends::from_env`.
pub struct GamescopeSmokeBackend {
    pub program: String,
}

impl Default for GamescopeSmokeBackend {
    fn default() -> Self {
        Self {
            program: "gamescope".to_owned(),
        }
    }
}

impl GamescopeSmokeBackend {
    fn run_id(slug: &str, seats: u8) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("smoke-{slug}-{seats}-{nanos}")
    }
}

/// Drop guard: kills and reaps the smoke child on any early return / unwind,
/// so a failed launch cannot leak a gamescope process. The sentinel
/// `TempDir` already cleans up its directory on drop.
struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl SmokeBackend for GamescopeSmokeBackend {
    fn launch(&self, path: &Path, seats: u8, timeout_sec: u32) -> Result<SmokeOutput, McpError> {
        let start = Instant::now();
        let bytes = read_capped_file(&path.to_path_buf(), crate::error::MAX_FILE_BYTES)?;
        let text = String::from_utf8(bytes).map_err(|_| {
            McpError::Spec(format!("{} is not valid UTF-8", path.display()))
        })?;
        let recipe = split_handler_spec::parse_recipe_toml(&text)
            .map_err(|e| McpError::Spec(e.to_string()))?;
        // `launch.exe` must be a safe relative path (no `..`, no absolute).
        split_handler_spec::validate_safe_rel_path("launch.exe", &recipe.launch.exe)
            .map_err(|e| McpError::Spec(e.to_string()))?;
        let doctor = collect_system_report();
        let opts = PlanOptions {
            players: seats,
            skip_build_check: true,
            ..PlanOptions::default()
        };
        let plan = compile_plan(path, &opts, &doctor).map_err(|e| McpError::Spec(e.to_string()))?;
        let Some(seat0) = plan.seats.first() else {
            return Err(McpError::Spec("compiled plan has no seats".to_owned()));
        };
        let run_id = Self::run_id(&recipe.meta.slug, seats);
        // Private 0o700 directory for the sentinel: no predictable shared
        // temp path. `TempDir` cleans it up on drop, including on error.
        let sentinel_dir = tempfile::Builder::new()
            .prefix("split-mcp-smoke-")
            .tempdir()
            .map_err(|source| McpError::Io {
                path: PathBuf::from("tempdir"),
                source,
            })?;
        let _ = std::fs::set_permissions(sentinel_dir.path(), fs::Permissions::from_mode(0o700));
        let sentinel_path = sentinel_dir.path().join(format!("{run_id}.sentinel"));
        // Relative `launch.exe` (validated above) resolved against recipe dir.
        let child_program = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(&recipe.launch.exe)
            .to_string_lossy()
            .into_owned();
        let cfg = GamescopeLaunchConfig {
            width: seat0.tile_width,
            height: seat0.tile_height,
            nested_width: None,
            nested_height: None,
            refresh_hz: None,
            backend: GamescopeBackend::Headless,
            expose_wayland: false,
            ready_fd: None,
            exit_code_sentinel: true,
            sentinel_path: Some(sentinel_path.clone()),
            umu_nested: false,
            hang_timeout_ms: None,
            extra_args: Vec::new(),
            child_program,
            child_args: seat0.launch_args.clone(),
        };
        let mut spec = build_gamescope_command(&cfg, None).map_err(McpError::Spec)?;
        spec.program = self.program.clone();
        let Some(sentinel_path) = spec.sentinel_path.clone() else {
            return Err(McpError::Spec(
                "gamescope command did not enable exit_code_sentinel".to_owned(),
            ));
        };
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args).envs(&spec.env);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = ChildGuard(cmd.spawn().map_err(|source| McpError::Io {
            path: PathBuf::from(&spec.program),
            source,
        })?);
        let deadline = start + Duration::from_secs(u64::from(timeout_sec));
        let (timed_out, raw_code) = loop {
            match child.0.try_wait() {
                Ok(Some(status)) => break (false, status.code()),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.0.kill();
                        let _ = child.0.wait();
                        break (true, None);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(source) => {
                    let _ = child.0.kill();
                    let _ = child.0.wait();
                    return Err(McpError::Io {
                        path: PathBuf::from(&spec.program),
                        source,
                    });
                }
            }
        };
        let decision = resolve_gamescope_exit_code(
            raw_code,
            Some(&sentinel_path),
            GamescopeBackend::Headless,
            None,
        );
        let _ = std::fs::remove_file(&sentinel_path);
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let (status, failed_stage) = if timed_out {
            ("failed".to_owned(), Some("timeout".to_owned()))
        } else if decision.effective_exit_code == Some(0) {
            ("passed".to_owned(), None)
        } else {
            let stage = if decision.sentinel_missing_warning {
                "sentinel_missing"
            } else {
                "child_exit"
            };
            ("failed".to_owned(), Some(stage.to_owned()))
        };
        Ok(SmokeOutput {
            run_id,
            status,
            child_exit_code: decision.effective_exit_code,
            reached_state: "headless".to_owned(),
            elapsed_ms,
            failed_stage,
            screenshots: Vec::new(),
        })
    }
}

fn gamescope_in_path() -> bool {
    std::env::var("PATH")
        .ok()
        .map(|p| {
            p.split(':').filter(|dir| !dir.is_empty()).any(|dir| {
                let candidate = Path::new(dir).join("gamescope");
                std::fs::metadata(&candidate)
                    .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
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

impl Backends {
    /// Default stays fail-closed. The real headless smoke backend is used
    /// only when `SPLIT_MCP_ENABLE_HEADLESS_SMOKE=1` and `gamescope` is
    /// executable on `PATH` (P3-03 opt-in; CI never enables this).
    pub fn from_env() -> Self {
        let mut backends = Self::default();
        if std::env::var("SPLIT_MCP_ENABLE_HEADLESS_SMOKE").as_deref() == Ok("1")
            && gamescope_in_path()
        {
            backends.smoke = Arc::new(GamescopeSmokeBackend::default());
        }
        backends
    }
}
