// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline `split-recipe check --matrix` simulation across:
//! `[2p, 3p, 4p] × [1080p, 1440p, 4K, ultrawide, dual-monitor] × [kwin, hyprland, niri]`.
//!
//! Zero game processes are launched and `$GAMEDIR` / user config directories are never modified.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use split_handler_spec::{ErrorCode, MixinRegistry, PlanLock, resolve_recipe_toml};

use crate::build_guard::{BuildMatchReport, evaluate_build_match};
use crate::handler_plan::{PlanError, PlanOptions, RootPaths, compile_plan_with_registry};
use crate::layout::{MonitorRect, SlotRect, compute_layout};
use crate::provider::ProviderAvailability;
use crate::run::doctor::{OVERLAYFS_SAFE_OPTS, SystemDoctorReport};
use crate::tile::{GeoRect, build_kwin_js_with_session, compute_tile_geo};

pub const MATRIX_CHECK_SCHEMA: &str = "splitgames.matrix-check/v1";

pub const MATRIX_PLAYER_COUNTS: [u8; 3] = [2, 3, 4];
pub const MATRIX_DISPLAY_PROFILES: [&str; 5] =
    ["1080p", "1440p", "4K", "ultrawide", "dual-monitor"];
pub const MATRIX_COMPOSITORS: [&str; 3] = ["kwin", "hyprland", "niri"];

const MAX_RECIPE_BYTES: u64 = 4 * 1024 * 1024;
const MIN_HARD_TILE_W: i32 = 160;
const MIN_HARD_TILE_H: i32 = 120;
const MIN_WARN_TILE_W: i32 = 640;
const MIN_WARN_TILE_H: i32 = 360;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatrixCellStatus {
    Passed,
    SkippedOutOfRange,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixSeatGeometry {
    pub seat: u8,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub iw: i32,
    pub ih: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixCellResult {
    pub players: u8,
    pub display: String,
    pub compositor: String,
    pub status: MatrixCellStatus,
    pub seats: Vec<MatrixSeatGeometry>,
    pub computed_tier: Option<String>,
    pub network_provider: Option<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub error_code: Option<ErrorCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixCheckReport {
    pub schema: String,
    pub recipe_slug: String,
    pub recipe_version: String,
    pub mixins_resolved: Vec<String>,
    pub total_cells: usize,
    pub passed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub build_match: Option<BuildMatchReport>,
    pub warnings: Vec<String>,
    pub cells: Vec<MatrixCellResult>,
}

#[derive(Debug, Clone, Default)]
pub struct MatrixCheckOptions {
    pub options: BTreeMap<String, String>,
    pub profiles: Vec<String>,
    pub legacy_netns_opt_in: bool,
    pub game_dir: Option<PathBuf>,
    pub build_id: Option<String>,
    pub strict_build_match: bool,
}

#[must_use]
pub fn display_profile_monitors(name: &str) -> Option<Vec<MonitorRect>> {
    match name {
        "1080p" => Some(vec![MonitorRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        }]),
        "1440p" => Some(vec![MonitorRect {
            x: 0,
            y: 0,
            w: 2560,
            h: 1440,
        }]),
        "4K" => Some(vec![MonitorRect {
            x: 0,
            y: 0,
            w: 3840,
            h: 2160,
        }]),
        "ultrawide" => Some(vec![MonitorRect {
            x: 0,
            y: 0,
            w: 3440,
            h: 1440,
        }]),
        "dual-monitor" => Some(vec![
            MonitorRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
            MonitorRect {
                x: 1920,
                y: 0,
                w: 1920,
                h: 1080,
            },
        ]),
        _ => None,
    }
}

fn synthetic_doctor_for_matrix() -> SystemDoctorReport {
    SystemDoctorReport {
        kernel_version: "7.2.0-matrix-sim".to_string(),
        userns: true,
        pivot_root: true,
        empty_mntns_supported: true,
        bwrap_version: Some("0.13.1".to_string()),
        bwrap_is_setuid: Some(false),
        bwrap_has_openat2: true,
        overlayfs_tmpfs_userxattr_probe: true,
        overlayfs_safe_opts: OVERLAYFS_SAFE_OPTS.to_string(),
        fuse_overlayfs: true,
        fuse_overlayfs_version: Some("1.18.0".to_string()),
        umu_version: Some("1.4.4".to_string()),
        landlock_abi: Some(10),
        reflink_supported: true,
        uinput: true,
        pasta_version: Some("2026_12_23.4f22a85".to_string()),
        netns: true,
        systemd_version: Some(257),
        cgroup_v2: true,
        gamescope_version: Some("3.17.4".to_string()),
        libei_ok: true,
        ntsync: true,
        vram_total_mb: None,
        vram_used_mb: None,
        known_issues: Vec::new(),
        warnings: Vec::new(),
    }
}

fn slots_overlap(a: &SlotRect, b: &SlotRect) -> bool {
    let ax2 = i64::from(a.x) + i64::from(a.w);
    let ay2 = i64::from(a.y) + i64::from(a.h);
    let bx2 = i64::from(b.x) + i64::from(b.w);
    let by2 = i64::from(b.y) + i64::from(b.h);
    i64::from(a.x) < bx2 && ax2 > i64::from(b.x) && i64::from(a.y) < by2 && ay2 > i64::from(b.y)
}

fn slot_fits_any_monitor(s: &SlotRect, mons: &[MonitorRect]) -> bool {
    let sx2 = i64::from(s.x) + i64::from(s.w);
    let sy2 = i64::from(s.y) + i64::from(s.h);
    mons.iter().any(|m| {
        let mx2 = i64::from(m.x) + i64::from(m.w);
        let my2 = i64::from(m.y) + i64::from(m.h);
        i64::from(s.x) >= i64::from(m.x)
            && i64::from(s.y) >= i64::from(m.y)
            && sx2 <= mx2
            && sy2 <= my2
    })
}

fn validate_layout_and_compositor(
    players: u8,
    display: &str,
    compositor: &str,
    mons: &[MonitorRect],
    slots: &[SlotRect],
    plan: Option<&PlanLock>,
) -> Result<Vec<String>, (ErrorCode, String)> {
    let mut warnings = Vec::new();
    if slots.len() != usize::from(players) {
        return Err((
            ErrorCode::SchemaInvalid,
            format!("Expected {} slots, computed {}", players, slots.len()),
        ));
    }

    // Verify consistency between layout::compute_layout and tile::compute_tile_geo.
    let tuples: Vec<(i32, i32, i32, i32)> = mons.iter().map(|m| (m.x, m.y, m.w, m.h)).collect();
    let tile_geo = compute_tile_geo(&tuples, usize::from(players), true, false, "auto", 0, &[]);
    if tile_geo.len() != slots.len() {
        return Err((
            ErrorCode::SchemaInvalid,
            format!(
                "tile::compute_tile_geo returned {} rects vs {} slots",
                tile_geo.len(),
                slots.len()
            ),
        ));
    }

    for (idx, (s, g)) in slots.iter().zip(tile_geo.iter()).enumerate() {
        if s.w <= 0 || s.h <= 0 || s.iw <= 0 || s.ih <= 0 {
            return Err((
                ErrorCode::SchemaInvalid,
                format!("Seat {} produced non-positive dimensions {}x{}", idx + 1, s.w, s.h),
            ));
        }
        if s.w < MIN_HARD_TILE_W || s.h < MIN_HARD_TILE_H {
            return Err((
                ErrorCode::SchemaInvalid,
                format!(
                    "Seat {} tile {}x{} is below hard minimum {MIN_HARD_TILE_W}x{MIN_HARD_TILE_H}",
                    idx + 1,
                    s.w,
                    s.h
                ),
            ));
        }
        if (s.x, s.y, s.w, s.h) != (g.x, g.y, g.w, g.h) {
            return Err((
                ErrorCode::SchemaInvalid,
                format!(
                    "Seat {} layout/tile geometry mismatch: layout=({}, {}, {}, {}), tile=({}, {}, {}, {})",
                    idx + 1,
                    s.x,
                    s.y,
                    s.w,
                    s.h,
                    g.x,
                    g.y,
                    g.w,
                    g.h
                ),
            ));
        }
        if !slot_fits_any_monitor(s, mons) {
            return Err((
                ErrorCode::SchemaInvalid,
                format!(
                    "Seat {} tile ({}, {}, {}x{}) overflows display profile {display}",
                    idx + 1,
                    s.x,
                    s.y,
                    s.w,
                    s.h
                ),
            ));
        }
        if s.w < MIN_WARN_TILE_W || s.h < MIN_WARN_TILE_H {
            warnings.push(format!(
                "Seat {} tile {}x{} on {display} is compact (< {MIN_WARN_TILE_W}x{MIN_WARN_TILE_H})",
                idx + 1,
                s.w,
                s.h
            ));
        }
    }

    for i in 0..slots.len() {
        for j in (i + 1)..slots.len() {
            if slots_overlap(&slots[i], &slots[j]) {
                return Err((
                    ErrorCode::SchemaInvalid,
                    format!(
                        "Seat {} and seat {} overlap on {display}",
                        i + 1,
                        j + 1
                    ),
                ));
            }
        }
    }

    if let Some(pl) = plan {
        for (idx, seat_plan) in pl.seats.iter().enumerate() {
            let expected = &slots[idx];
            if seat_plan.tile_width != expected.iw as u32
                || seat_plan.tile_height != expected.ih as u32
            {
                return Err((
                    ErrorCode::SchemaInvalid,
                    format!(
                        "Compiled seat {} plan tile {}x{} != expected {}x{}",
                        idx, seat_plan.tile_width, seat_plan.tile_height, expected.iw, expected.ih
                    ),
                ));
            }
        }
    }

    match compositor {
        "kwin" => {
            let geo: Vec<GeoRect> = slots
                .iter()
                .map(|s| GeoRect {
                    x: s.x,
                    y: s.y,
                    w: s.w,
                    h: s.h,
                })
                .collect();
            let js = build_kwin_js_with_session(&geo, &[], &[], Some("matrix-sim-token"), true);
            if !js.contains("tileAll") || !js.contains("frameGeometry") {
                return Err((
                    ErrorCode::SchemaInvalid,
                    "KWin script simulation failed sanity check".to_string(),
                ));
            }
        }
        "hyprland" => {
            if display == "dual-monitor" && players > 2 {
                warnings.push(
                    "Hyprland 3P/4P on dual-monitor places all tiles on monitor 0 unless player_monitors is configured."
                        .to_string(),
                );
            }
        }
        "niri" => {
            if display == "ultrawide" && players == 2 {
                warnings.push(
                    "niri 2P ultrawide uses floating explicit geometry (move-window-to-floating)."
                        .to_string(),
                );
            }
        }
        other => {
            return Err((
                ErrorCode::SchemaInvalid,
                format!("Unsupported matrix compositor: {other:?}"),
            ));
        }
    }

    Ok(warnings)
}

fn read_recipe_capped(path: &Path) -> Result<String, PlanError> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "load_recipe",
                format!("Cannot open {}: {e}", path.display()),
                None,
            )
        })?;
    let meta = f.metadata().map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_recipe",
            format!("Cannot stat {}: {e}", path.display()),
            None,
        )
    })?;
    if !meta.file_type().is_file() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_recipe",
            format!("Refusing non-regular file: {}", path.display()),
            None,
        ));
    }
    if meta.len() > MAX_RECIPE_BYTES {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_recipe",
            format!("Recipe exceeds {MAX_RECIPE_BYTES} byte limit: {}", path.display()),
            None,
        ));
    }
    use std::io::Read;
    let mut raw = Vec::new();
    f.take(MAX_RECIPE_BYTES.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "load_recipe",
                format!("Cannot read {}: {e}", path.display()),
                None,
            )
        })?;
    if raw.len() as u64 > MAX_RECIPE_BYTES {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_recipe",
            format!("Recipe exceeds {MAX_RECIPE_BYTES} byte limit: {}", path.display()),
            None,
        ));
    }
    String::from_utf8(raw).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_recipe",
            format!("Recipe is not valid UTF-8: {e}"),
            None,
        )
    })
}

/// Runs the 45-cell offline `--matrix` simulation on a `recipe.toml` v2 file.
pub fn run_matrix_check(
    recipe_path: &Path,
    opts: &MatrixCheckOptions,
) -> Result<MatrixCheckReport, PlanError> {
    run_matrix_check_with_registry(recipe_path, opts, &MixinRegistry::builtin())
}

/// Runs the 45-cell offline `--matrix` simulation with an explicit [`MixinRegistry`].
pub fn run_matrix_check_with_registry(
    recipe_path: &Path,
    opts: &MatrixCheckOptions,
    registry: &MixinRegistry,
) -> Result<MatrixCheckReport, PlanError> {
    let recipe_str = read_recipe_capped(recipe_path)?;
    let resolved = resolve_recipe_toml(&recipe_str, registry)
        .map_err(|e| PlanError::from_spec("resolve_mixins", &e))?;
    let recipe = &resolved.recipe;

    let mut global_warnings = Vec::new();
    let build_match = if opts.game_dir.is_some()
        || opts.build_id.is_some()
        || !recipe.match_info.tested_build_ids.is_empty()
        || !recipe.match_info.exe_sha256.is_empty()
    {
        let rep = evaluate_build_match(
            recipe,
            opts.game_dir.as_deref(),
            opts.build_id.as_deref(),
            None,
            opts.strict_build_match,
        )?;
        global_warnings.extend(rep.warnings.clone());
        Some(rep)
    } else {
        None
    };

    let sim_state_dir = tempfile::Builder::new()
        .prefix("sg_matrix_state_")
        .tempdir()
        .map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "matrix_setup",
                format!("Cannot create isolated state dir: {e}"),
                None,
            )
        })?;
    let doctor = synthetic_doctor_for_matrix();
    let sim_avail = ProviderAvailability {
        gbe_regular_win: true,
        gbe_experimental_win: true,
        gbe_regular_linux: true,
        gbe_experimental_linux: true,
        cold_client_loader: true,
        eos_nemirtingas: true,
        gog_galaxy: true,
        dedicated_sidecar: true,
        pasta_bin: Some(PathBuf::from("pasta")),
        pasta_version: Some("2026_12_23.4f22a85".to_string()),
        legacy_netns_available: opts.legacy_netns_opt_in,
        legacy_netns_opt_in: opts.legacy_netns_opt_in,
        host_arch: std::env::consts::ARCH.to_string(),
    };

    let mut cells = Vec::with_capacity(
        MATRIX_PLAYER_COUNTS.len() * MATRIX_DISPLAY_PROFILES.len() * MATRIX_COMPOSITORS.len(),
    );
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for players in MATRIX_PLAYER_COUNTS {
        let in_range =
            players >= recipe.meta.min_players && players <= recipe.meta.max_players;
        for display in MATRIX_DISPLAY_PROFILES {
            let mons = display_profile_monitors(display).expect("known display profile");
            let slots = compute_layout(&mons, players, true, false, None);
            let seat_geos: Vec<MatrixSeatGeometry> = slots
                .iter()
                .map(|s| MatrixSeatGeometry {
                    seat: s.slot.saturating_sub(1),
                    x: s.x,
                    y: s.y,
                    w: s.w,
                    h: s.h,
                    iw: s.iw,
                    ih: s.ih,
                })
                .collect();

            for compositor in MATRIX_COMPOSITORS {
                if !in_range {
                    let mut warnings = vec![format!(
                        "{players}p is outside recipe range {}..={}",
                        recipe.meta.min_players, recipe.meta.max_players
                    )];
                    let mut err = None;
                    let mut err_code = None;
                    match validate_layout_and_compositor(
                        players, display, compositor, &mons, &slots, None,
                    ) {
                        Ok(w) => warnings.extend(w),
                        Err((code, msg)) => {
                            err = Some(msg);
                            err_code = Some(code);
                        }
                    }
                    if err.is_some() {
                        failed += 1;
                        cells.push(MatrixCellResult {
                            players,
                            display: display.to_string(),
                            compositor: compositor.to_string(),
                            status: MatrixCellStatus::Failed,
                            seats: seat_geos.clone(),
                            computed_tier: None,
                            network_provider: None,
                            warnings,
                            error: err,
                            error_code: err_code,
                        });
                    } else {
                        skipped += 1;
                        cells.push(MatrixCellResult {
                            players,
                            display: display.to_string(),
                            compositor: compositor.to_string(),
                            status: MatrixCellStatus::SkippedOutOfRange,
                            seats: seat_geos.clone(),
                            computed_tier: None,
                            network_provider: None,
                            warnings,
                            error: None,
                            error_code: None,
                        });
                    }
                    continue;
                }

                let first_slot = slots.first().copied().unwrap_or(SlotRect {
                    slot: 1,
                    x: 0,
                    y: 0,
                    w: 960,
                    h: 1080,
                    iw: 960,
                    ih: 1080,
                    stretch: false,
                });
                let seat_tiles: Vec<(u32, u32)> = slots
                    .iter()
                    .map(|s| (s.iw.max(1) as u32, s.ih.max(1) as u32))
                    .collect();
                let plan_opts = PlanOptions {
                    players,
                    tile_width: first_slot.iw.max(1) as u32,
                    tile_height: first_slot.ih.max(1) as u32,
                    seat_tiles,
                    roots: RootPaths {
                        game: opts.game_dir.clone(),
                        ..Default::default()
                    },
                    options: opts.options.clone(),
                    state_dir: Some(sim_state_dir.path().to_path_buf()),
                    legacy_netns_opt_in: opts.legacy_netns_opt_in,
                    profiles: opts.profiles.clone(),
                    provider_availability: Some(sim_avail.clone()),
                    build_id: opts.build_id.clone(),
                    strict_build_match: opts.strict_build_match,
                    skip_build_check: true,
                };

                match compile_plan_with_registry(recipe_path, &plan_opts, &doctor, registry) {
                    Ok(mut plan) => {
                        plan.host.compositor = Some(compositor.to_string());
                        match validate_layout_and_compositor(
                            players,
                            display,
                            compositor,
                            &mons,
                            &slots,
                            Some(&plan),
                        ) {
                            Ok(mut cell_warnings) => {
                                cell_warnings.extend(plan.warnings);
                                passed += 1;
                                cells.push(MatrixCellResult {
                                    players,
                                    display: display.to_string(),
                                    compositor: compositor.to_string(),
                                    status: MatrixCellStatus::Passed,
                                    seats: seat_geos.clone(),
                                    computed_tier: Some(format!("{:?}", plan.computed_tier)),
                                    network_provider: Some(format!("{:?}", plan.network_provider)),
                                    warnings: cell_warnings,
                                    error: None,
                                    error_code: None,
                                });
                            }
                            Err((code, msg)) => {
                                failed += 1;
                                cells.push(MatrixCellResult {
                                    players,
                                    display: display.to_string(),
                                    compositor: compositor.to_string(),
                                    status: MatrixCellStatus::Failed,
                                    seats: seat_geos.clone(),
                                    computed_tier: Some(format!("{:?}", plan.computed_tier)),
                                    network_provider: Some(format!("{:?}", plan.network_provider)),
                                    warnings: plan.warnings,
                                    error: Some(msg),
                                    error_code: Some(code),
                                });
                            }
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        cells.push(MatrixCellResult {
                            players,
                            display: display.to_string(),
                            compositor: compositor.to_string(),
                            status: MatrixCellStatus::Failed,
                            seats: seat_geos.clone(),
                            computed_tier: None,
                            network_provider: None,
                            warnings: Vec::new(),
                            error: Some(e.envelope.message),
                            error_code: Some(e.envelope.code),
                        });
                    }
                }
            }
        }
    }

    Ok(MatrixCheckReport {
        schema: MATRIX_CHECK_SCHEMA.to_string(),
        recipe_slug: recipe.meta.slug.clone(),
        recipe_version: recipe.meta.version.to_string(),
        mixins_resolved: resolved.mixins_resolved,
        total_cells: cells.len(),
        passed,
        skipped,
        failed,
        build_match,
        warnings: global_warnings,
        cells,
    })
}

#[must_use]
pub fn format_matrix_report_text(rep: &MatrixCheckReport) -> String {
    let mut out = Vec::new();
    out.push(format!(
        "[split-recipe] Matrix check for {} v{}: {} total | {} passed | {} skipped | {} failed",
        rep.recipe_slug, rep.recipe_version, rep.total_cells, rep.passed, rep.skipped, rep.failed
    ));
    if !rep.mixins_resolved.is_empty() {
        out.push(format!("  mixins: {}", rep.mixins_resolved.join(", ")));
    }
    if let Some(bm) = &rep.build_match {
        out.push(format!(
            "  build_match: {:?} (build_id={:?}, exe_sha256={:?})",
            bm.status, bm.detected_build_id, bm.detected_exe_sha256
        ));
    }
    for w in &rep.warnings {
        out.push(format!("  WARN: {w}"));
    }
    for c in &rep.cells {
        if c.status == MatrixCellStatus::Failed {
            out.push(format!(
                "  FAIL [{}p / {} / {}]: {:?} - {}",
                c.players,
                c.display,
                c.compositor,
                c.error_code.unwrap_or(ErrorCode::SchemaInvalid),
                c.error.as_deref().unwrap_or("unknown error")
            ));
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write_sample_recipe(dir: &Path, extra: &str) -> PathBuf {
        let rp = dir.join("recipe.toml");
        let content = format!(
            r#"
schema = "splitgames.recipe/v2"
extends = ["engine:unity-mono@1", "runtime:proton-umu@1"]

[meta]
slug = "matrix-demo"
name = "Matrix Demo"
version = "1.0.0"
min_players = 2
max_players = 4

[match]
steam_appid = 480
tested_build_ids = ["16204910"]

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "lan"

[launch]
exe = "Demo.exe"
runner = "umu"
umu_gameid = "480"
umu_store = "steam"
args = ["-w", "{{tile.w}}", "-h", "{{tile.h}}", "-seat", "{{seat}}", "-players", "{{players}}", "-ip", "{{ip}}", "-ui", "{{opt.ui_scale}}"]
ready_when = "gamescope_ready_fd"

[[options]]
id = "ui_scale"
type = "bool"
default = true
label = "Large UI"

{extra}
"#
        );
        fs::write(&rp, content).unwrap();
        rp
    }

    #[test]
    fn matrix_simulates_all_45_combinations_without_side_effects() {
        let td = tempdir().unwrap();
        let rp = write_sample_recipe(td.path(), "");
        let rep = run_matrix_check(&rp, &MatrixCheckOptions::default()).unwrap();
        assert_eq!(rep.total_cells, 45);
        assert_eq!(rep.passed, 45);
        assert_eq!(rep.skipped, 0);
        assert_eq!(rep.failed, 0);

        // Verify 2P dual-monitor gives each player a full 1920x1080 monitor.
        let dual_2p: Vec<_> = rep
            .cells
            .iter()
            .filter(|c| c.players == 2 && c.display == "dual-monitor")
            .collect();
        assert_eq!(dual_2p.len(), 3);
        for c in dual_2p {
            assert_eq!(c.seats.len(), 2);
            assert_eq!((c.seats[0].x, c.seats[0].w, c.seats[0].h), (0, 1920, 1080));
            assert_eq!((c.seats[1].x, c.seats[1].w, c.seats[1].h), (1920, 1920, 1080));
        }

        // Verify 4K 4P produces four 1920x1080 tiles.
        let uhd_4p = rep
            .cells
            .iter()
            .find(|c| c.players == 4 && c.display == "4K" && c.compositor == "kwin")
            .unwrap();
        assert!(uhd_4p.seats.iter().all(|s| s.w == 1920 && s.h == 1080));
    }

    #[test]
    fn matrix_marks_out_of_range_player_counts_skipped_and_catches_bad_templates() {
        let td = tempdir().unwrap();
        let rp = td.path().join("two_only.toml");
        fs::write(
            &rp,
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "two-only"
name = "Two Only"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"
[launch]
exe = "Game.exe"
runner = "native-linux"
args = ["-w", "{tile.w}"]
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();
        let rep = run_matrix_check(&rp, &MatrixCheckOptions::default()).unwrap();
        assert_eq!(rep.total_cells, 45);
        assert_eq!(rep.passed, 15); // 1 player count * 5 displays * 3 compositors
        assert_eq!(rep.skipped, 30); // 3p + 4p
        assert_eq!(rep.failed, 0);

        // Unknown placeholder triggers E_TEMPLATE_INVALID (exit 12) before launching any cell.
        let bad_rp = write_sample_recipe(td.path(), "");
        let bad_txt = fs::read_to_string(&bad_rp)
            .unwrap()
            .replace("{tile.w}", "{unknown_placeholder}");
        fs::write(&bad_rp, bad_txt).unwrap();
        let bad_err = run_matrix_check(&bad_rp, &MatrixCheckOptions::default()).unwrap_err();
        assert_eq!(bad_err.envelope.code, ErrorCode::TemplateInvalid);
        assert_eq!(bad_err.exit_code(), 12);
    }

    #[test]
    fn matrix_strict_build_match_fails_with_build_mismatch() {
        let td = tempdir().unwrap();
        let rp = write_sample_recipe(td.path(), "");
        let opts = MatrixCheckOptions {
            build_id: Some("99999999".to_string()),
            strict_build_match: true,
            ..Default::default()
        };
        let err = run_matrix_check(&rp, &opts).unwrap_err();
        assert_eq!(err.envelope.code, ErrorCode::BuildMismatch);
        assert_eq!(err.exit_code(), 11);
    }
}
