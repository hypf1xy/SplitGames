// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Runtime `[[verify]]` probes, verification receipt (`receipt.json`), and
//! opt-in zero-PII compatibility report (`compat-report.jsonl`) (Section 6.10, P1-08).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use split_handler_spec::{
    CompatReportEntry, ErrorCode, GpuVendor, MixinRegistry, PadEventMode, ProbeCheckResult,
    ProbeStatus, RECEIPT_SCHEMA, ReportOutcome, Timestamp, VerificationReceipt, VerifyProbe,
    contains_forbidden_pii, parse_recipe_toml, resolve_recipe_toml, sanitize_no_pii_label,
    validate_compat_report_entry, validate_receipt,
};

use crate::archive::validate_rel_path;
use crate::handler_plan::{PLANS_DIR_NAME, PlanError, parse_opt_kv};
use crate::run::doctor::collect_system_report;
use crate::sha256::sha256_reader_hex;
use crate::sysutil::{base_dir, run_with_timeout, valid_slug, which, write_atomic};

pub const DIR_SNAPSHOT_SCHEMA: &str = "splitgames.dir-snapshot/v1";
pub const RECEIPT_FILE: &str = "receipt.json";
pub const COMPAT_REPORT_FILE: &str = "compat-report.jsonl";

const MAX_SNAPSHOT_FILES: usize = 50_000;
const MAX_SNAPSHOT_FILE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PROC_NET_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIntegrityRecord {
    pub rel_path: String,
    pub size: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirIntegritySnapshot {
    pub schema: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub files: Vec<FileIntegrityRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirIntegrityDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
}

impl DirIntegrityDiff {
    #[must_use]
    pub fn is_untouched(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.modified.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowObservation {
    pub pid: Option<i32>,
    pub app_class: Option<String>,
    pub mapped: bool,
    pub visible: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatPadObservation {
    pub seat: u8,
    pub assigned_device: String,
    pub observed_devices: Vec<String>,
    pub leaked_from_other_seat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LobbyJoinAction {
    Confirm,
    Deny,
    Skip,
}

#[derive(Debug, Clone, Default)]
pub struct ProbeRuntimeInputs {
    pub players: u8,
    pub game_dir: Option<PathBuf>,
    pub before_snapshot: Option<DirIntegritySnapshot>,
    pub game_build_sha256: Option<String>,
    pub seat_pids: Vec<i32>,
    pub windows: Option<Vec<WindowObservation>>,
    pub pad_observations: Option<Vec<SeatPadObservation>>,
    pub peers_per_seat: Option<Vec<u8>>,
    pub listening_udp_ports: Option<BTreeSet<u16>>,
    pub listening_tcp_ports: Option<BTreeSet<u16>>,
    pub sampled_frames: Vec<Vec<u8>>,
    pub proton_label: Option<String>,
    pub gamescope_version: Option<String>,
    pub compositor: Option<String>,
    pub kernel_release: Option<String>,
    pub gpu_vendor: Option<GpuVendor>,
}

#[derive(Debug, Clone, Default)]
pub struct VerifyRunConfig {
    /// Opt-in flag for writing `compat-report.jsonl`. MUST default to `false` (Section 6.10).
    pub compat_report_opt_in: bool,
    pub lobby_join: Option<LobbyJoinAction>,
    pub interactive_lobby_prompt: bool,
    pub receipt_out: Option<PathBuf>,
    pub compat_report_path: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyOutcome {
    pub receipt: VerificationReceipt,
    pub compat_entry: Option<CompatReportEntry>,
    pub receipt_path: Option<PathBuf>,
    pub compat_report_path: Option<PathBuf>,
}

// ---------- Directory integrity (`game_dir_untouched`) ----------

fn mtime_tuple(meta: &fs::Metadata) -> (i64, u32) {
    match meta.modified() {
        Ok(st) => match st.duration_since(UNIX_EPOCH) {
            Ok(d) => (i64::try_from(d.as_secs()).unwrap_or(i64::MAX), d.subsec_nanos()),
            Err(e) => {
                let d = e.duration();
                let secs = i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
                (-secs, d.subsec_nanos())
            }
        },
        Err(_) => (meta.mtime(), u32::try_from(meta.mtime_nsec().max(0)).unwrap_or(0)),
    }
}

fn collect_snapshot_recursive(
    root: &Path,
    cur: &Path,
    out: &mut Vec<FileIntegrityRecord>,
    total_bytes: &mut u64,
) -> Result<(), PlanError> {
    let mut entries: Vec<_> = fs::read_dir(cur)
        .map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "snapshot_game_dir",
                format!("read_dir {}: {e}", cur.display()),
                None,
            )
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "snapshot_game_dir",
                format!("read_dir entry {}: {e}", cur.display()),
                None,
            )
        })?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if out.len() >= MAX_SNAPSHOT_FILES {
            return Err(PlanError::new(
                ErrorCode::VfsFailed,
                "snapshot_game_dir",
                format!(
                    "Game directory exceeds {MAX_SNAPSHOT_FILES} file cap for integrity snapshot"
                ),
                None,
            ));
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "snapshot_game_dir",
                format!("stat {}: {e}", path.display()),
                None,
            )
        })?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_snapshot_recursive(root, &path, out, total_bytes)?;
            continue;
        }
        if !meta.file_type().is_file() {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| {
                PlanError::new(
                    ErrorCode::VfsFailed,
                    "snapshot_game_dir",
                    format!("strip_prefix {}: {e}", path.display()),
                    None,
                )
            })?
            .to_string_lossy()
            .into_owned();
        validate_rel_path(&rel).map_err(|e| {
            PlanError::new(ErrorCode::VfsFailed, "snapshot_game_dir", e, None)
        })?;

        let mut f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
            .open(&path)
            .map_err(|e| {
                PlanError::new(
                    ErrorCode::VfsFailed,
                    "snapshot_game_dir",
                    format!("open {}: {e}", path.display()),
                    None,
                )
            })?;
        let fmeta = f.metadata().map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "snapshot_game_dir",
                format!("stat {}: {e}", path.display()),
                None,
            )
        })?;
        if !fmeta.file_type().is_file() {
            continue;
        }
        let sha256 = sha256_reader_hex(&mut f, MAX_SNAPSHOT_FILE_BYTES).map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "snapshot_game_dir",
                format!("hash {}: {e}", path.display()),
                None,
            )
        })?;
        let (mtime_secs, mtime_nanos) = mtime_tuple(&fmeta);
        *total_bytes = total_bytes.saturating_add(fmeta.len());
        out.push(FileIntegrityRecord {
            rel_path: rel,
            size: fmeta.len(),
            mtime_secs,
            mtime_nanos,
            sha256,
        });
    }
    Ok(())
}

/// Captures a deterministic SHA-256 + `mtime` baseline snapshot of `game_dir`.
pub fn capture_dir_snapshot(game_dir: &Path) -> Result<DirIntegritySnapshot, PlanError> {
    let meta = fs::symlink_metadata(game_dir).map_err(|e| {
        PlanError::new(
            ErrorCode::VfsFailed,
            "snapshot_game_dir",
            format!("Cannot access game_dir {}: {e}", game_dir.display()),
            None,
        )
    })?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(PlanError::new(
            ErrorCode::VfsFailed,
            "snapshot_game_dir",
            format!("game_dir must be a real directory: {}", game_dir.display()),
            None,
        ));
    }
    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    collect_snapshot_recursive(game_dir, game_dir, &mut files, &mut total_bytes)?;
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(DirIntegritySnapshot {
        schema: DIR_SNAPSHOT_SCHEMA.to_string(),
        file_count: files.len(),
        total_bytes,
        files,
    })
}

/// Compares a baseline snapshot against the current contents of `game_dir`.
pub fn verify_dir_untouched(
    before: &DirIntegritySnapshot,
    game_dir: &Path,
) -> Result<DirIntegrityDiff, PlanError> {
    let after = capture_dir_snapshot(game_dir)?;
    let before_map: BTreeMap<&str, &FileIntegrityRecord> = before
        .files
        .iter()
        .map(|r| (r.rel_path.as_str(), r))
        .collect();
    let after_map: BTreeMap<&str, &FileIntegrityRecord> = after
        .files
        .iter()
        .map(|r| (r.rel_path.as_str(), r))
        .collect();

    let mut diff = DirIntegrityDiff::default();
    for (&rel, &b_rec) in &before_map {
        match after_map.get(rel) {
            None => diff.removed.push(rel.to_string()),
            Some(&a_rec) => {
                if a_rec.size != b_rec.size
                    || a_rec.mtime_secs != b_rec.mtime_secs
                    || a_rec.mtime_nanos != b_rec.mtime_nanos
                    || a_rec.sha256 != b_rec.sha256
                {
                    diff.modified.push(rel.to_string());
                }
            }
        }
    }
    for &rel in after_map.keys() {
        if !before_map.contains_key(rel) {
            diff.added.push(rel.to_string());
        }
    }
    Ok(diff)
}

// ---------- Individual probes ----------

/// Evaluates `window_visible` against observed compositor windows.
#[must_use]
pub fn evaluate_window_visible(
    players: u8,
    expected_pids: &[i32],
    observed: &[WindowObservation],
) -> (ProbeStatus, String) {
    if !expected_pids.is_empty() {
        let mut missing = Vec::new();
        for &pid in expected_pids {
            let ok = observed
                .iter()
                .any(|w| w.pid == Some(pid) && w.mapped && w.visible);
            if !ok {
                missing.push(pid.to_string());
            }
        }
        if missing.is_empty() {
            return (
                ProbeStatus::Pass,
                format!("{}/{} seat PIDs visible", expected_pids.len(), expected_pids.len()),
            );
        }
        return (
            ProbeStatus::Fail,
            format!("missing visible window(s) for PID(s): {}", missing.join(",")),
        );
    }

    let visible_count = observed.iter().filter(|w| w.mapped && w.visible).count();
    let need = usize::from(players);
    if visible_count >= need && need > 0 {
        (ProbeStatus::Pass, format!("{visible_count}/{need} windows visible"))
    } else {
        (
            ProbeStatus::Fail,
            format!("only {visible_count}/{need} mapped visible windows found"),
        )
    }
}

/// Collects live window visibility from the active compositor (`hyprland`, `niri`, or `/proc/<pid>` fallback).
pub fn collect_windows_for_compositor(
    compositor: &str,
    expected_pids: &[i32],
) -> Vec<WindowObservation> {
    if compositor == "hyprland" && which("hyprctl").is_some() {
        let mut cmd = std::process::Command::new("hyprctl");
        cmd.args(["-j", "clients"]);
        if let Some(out) = run_with_timeout(&mut cmd, Duration::from_secs(3))
            && out.status.success()
            && let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&out.stdout)
        {
            return items
                .into_iter()
                .map(|v| WindowObservation {
                    pid: v.get("pid").and_then(Value::as_i64).and_then(|p| i32::try_from(p).ok()),
                    app_class: v.get("class").and_then(Value::as_str).map(str::to_string),
                    mapped: v.get("mapped").and_then(Value::as_bool).unwrap_or(false),
                    visible: !v.get("hidden").and_then(Value::as_bool).unwrap_or(false),
                })
                .collect();
        }
    }

    if compositor == "niri" && which("niri").is_some() {
        let mut cmd = std::process::Command::new("niri");
        cmd.args(["msg", "-j", "windows"]);
        if let Some(out) = run_with_timeout(&mut cmd, Duration::from_secs(3))
            && out.status.success()
            && let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&out.stdout)
        {
            return items
                .into_iter()
                .map(|v| WindowObservation {
                    pid: v.get("pid").and_then(Value::as_i64).and_then(|p| i32::try_from(p).ok()),
                    app_class: v.get("app_id").and_then(Value::as_str).map(str::to_string),
                    mapped: true,
                    visible: true,
                })
                .collect();
        }
    }

    // Fallback: verify expected seat PIDs exist and are not zombie/dead in /proc.
    expected_pids
        .iter()
        .filter_map(|&pid| {
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let rparen = stat.rfind(')')?;
            let state = stat.get(rparen + 2..rparen + 3)?;
            let alive = state != "Z" && state != "X";
            Some(WindowObservation {
                pid: Some(pid),
                app_class: Some("proc-seat".to_string()),
                mapped: alive,
                visible: alive,
            })
        })
        .collect()
}

/// Evaluates `pad_events` isolation mode (`own_only` / `any` / `ignore`).
#[must_use]
pub fn evaluate_pad_events(
    mode: PadEventMode,
    players: u8,
    observations: &[SeatPadObservation],
) -> (ProbeStatus, String) {
    match mode {
        PadEventMode::Ignore => (ProbeStatus::Skipped, "pad_events = ignore".to_string()),
        PadEventMode::Any => {
            if observations.is_empty() {
                (
                    ProbeStatus::Fail,
                    "no pad event observations recorded".to_string(),
                )
            } else {
                (
                    ProbeStatus::Pass,
                    format!("{} seat pad stream(s) active (mode=any)", observations.len()),
                )
            }
        }
        PadEventMode::OwnOnly => {
            if observations.len() < usize::from(players) {
                return (
                    ProbeStatus::Fail,
                    format!(
                        "only {}/{} seats have pad isolation telemetry",
                        observations.len(),
                        players
                    ),
                );
            }
            let mut seen_assigned = BTreeSet::new();
            for obs in observations {
                if obs.leaked_from_other_seat {
                    return (
                        ProbeStatus::Fail,
                        format!("seat {} received cross-seat pad events", obs.seat),
                    );
                }
                if obs.assigned_device.trim().is_empty() {
                    return (
                        ProbeStatus::Fail,
                        format!("seat {} has empty assigned_device", obs.seat),
                    );
                }
                if players > 1 && !seen_assigned.insert(obs.assigned_device.clone()) {
                    return (
                        ProbeStatus::Fail,
                        format!(
                            "duplicate assigned_device {:?} across multiple seats",
                            obs.assigned_device
                        ),
                    );
                }
                for dev in &obs.observed_devices {
                    if dev != &obs.assigned_device {
                        return (
                            ProbeStatus::Fail,
                            format!(
                                "seat {} observed foreign pad device {:?} (assigned {:?})",
                                obs.seat, dev, obs.assigned_device
                            ),
                        );
                    }
                }
            }
            (
                ProbeStatus::Pass,
                format!("own_only verified for {} seat(s)", observations.len()),
            )
        }
    }
}

/// Evaluates `peers_discovered` across active seats.
#[must_use]
pub fn evaluate_peers_discovered(
    expected_min_peers: u8,
    players: u8,
    observed_per_seat: &[u8],
) -> (ProbeStatus, String) {
    if observed_per_seat.len() < usize::from(players) {
        return (
            ProbeStatus::Fail,
            format!(
                "only {}/{} seats reported peer discovery counts",
                observed_per_seat.len(),
                players
            ),
        );
    }
    for (idx, &count) in observed_per_seat.iter().enumerate() {
        if count < expected_min_peers {
            return (
                ProbeStatus::Fail,
                format!(
                    "seat {idx} discovered {count} peer(s), expected >= {expected_min_peers}"
                ),
            );
        }
    }
    (
        ProbeStatus::Pass,
        format!(
            "all {} seat(s) discovered >= {expected_min_peers} peer(s)",
            observed_per_seat.len()
        ),
    )
}

/// Parses Linux `/proc/net/{tcp,tcp6,udp,udp6}` socket tables and returns bound/listening ports.
#[must_use]
pub fn parse_proc_net_ports(contents: &str, is_tcp: bool) -> BTreeSet<u16> {
    let mut ports = BTreeSet::new();
    for line in contents.lines().skip(1) {
        let mut fields = line.split_whitespace();
        let Some(_sl) = fields.next() else {
            continue;
        };
        let Some(local_addr) = fields.next() else {
            continue;
        };
        let Some(_rem_addr) = fields.next() else {
            continue;
        };
        let Some(state) = fields.next() else {
            continue;
        };
        // TCP: 0A = TCP_LISTEN. UDP: 07 = TCP_CLOSE (bound unconnected), 01 = ESTABLISHED.
        let state_ok = if is_tcp {
            state.eq_ignore_ascii_case("0A")
        } else {
            state.eq_ignore_ascii_case("07") || state.eq_ignore_ascii_case("01")
        };
        if !state_ok {
            continue;
        }
        if let Some((_, port_hex)) = local_addr.rsplit_once(':')
            && let Ok(port) = u16::from_str_radix(port_hex, 16)
            && port != 0
        {
            ports.insert(port);
        }
    }
    ports
}

fn read_proc_net_file(path: &Path, is_tcp: bool, out: &mut BTreeSet<u16>) {
    let Ok(f) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_CLOEXEC)
        .open(path)
    else {
        return;
    };
    let mut buf = String::new();
    if std::io::Read::read_to_string(&mut std::io::Read::take(f, MAX_PROC_NET_BYTES), &mut buf)
        .is_ok()
    {
        out.extend(parse_proc_net_ports(&buf, is_tcp));
    }
}

/// Collects listening/bound UDP and TCP ports from host `/proc/net/*` and optional seat PID netns.
#[must_use]
pub fn collect_listening_ports(seat_pids: &[i32]) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let mut udp = BTreeSet::new();
    let mut tcp = BTreeSet::new();

    for p in ["/proc/net/udp", "/proc/net/udp6"] {
        read_proc_net_file(Path::new(p), false, &mut udp);
    }
    for p in ["/proc/net/tcp", "/proc/net/tcp6"] {
        read_proc_net_file(Path::new(p), true, &mut tcp);
    }

    for &pid in seat_pids {
        if pid <= 0 {
            continue;
        }
        for sub in ["udp", "udp6"] {
            read_proc_net_file(&PathBuf::from(format!("/proc/{pid}/net/{sub}")), false, &mut udp);
        }
        for sub in ["tcp", "tcp6"] {
            read_proc_net_file(&PathBuf::from(format!("/proc/{pid}/net/{sub}")), true, &mut tcp);
        }
    }
    (udp, tcp)
}

/// Evaluates `expected_ports_udp` or `expected_ports_tcp`.
#[must_use]
pub fn evaluate_expected_ports(
    proto: &str,
    expected: &[u16],
    active: &BTreeSet<u16>,
) -> (ProbeStatus, String) {
    let missing: Vec<String> = expected
        .iter()
        .filter(|p| !active.contains(p))
        .map(u16::to_string)
        .collect();
    if missing.is_empty() {
        (
            ProbeStatus::Pass,
            format!("all {} {proto} port(s) bound", expected.len()),
        )
    } else {
        (
            ProbeStatus::Fail,
            format!("missing {proto} port(s): {}", missing.join(",")),
        )
    }
}

/// Computes normalized frame variance to detect solid-black and frozen frames.
///
/// - When `frames.len() >= 2`: returns mean squared normalized difference across consecutive
///   frame pairs (`0.0` for both black and frozen screens).
/// - When `frames.len() == 1`: returns normalized spatial pixel variance (`0.0` for uniform/black).
/// - When `frames.is_empty()`: returns `0.0`.
#[must_use]
pub fn compute_frame_variance(frames: &[&[u8]]) -> f64 {
    if frames.is_empty() {
        return 0.0;
    }
    if frames.len() == 1 {
        let px = frames[0];
        if px.is_empty() {
            return 0.0;
        }
        let n = px.len() as f64;
        let mean = px.iter().map(|&b| f64::from(b) / 255.0).sum::<f64>() / n;
        return px
            .iter()
            .map(|&b| {
                let d = (f64::from(b) / 255.0) - mean;
                d * d
            })
            .sum::<f64>()
            / n;
    }

    let mut pair_sum = 0.0;
    let mut pair_count = 0usize;
    for win in frames.windows(2) {
        let a = win[0];
        let b = win[1];
        let len = a.len().min(b.len());
        if len == 0 {
            continue;
        }
        let mse = a[..len]
            .iter()
            .zip(&b[..len])
            .map(|(&pa, &pb)| {
                let d = (f64::from(pa) - f64::from(pb)) / 255.0;
                d * d
            })
            .sum::<f64>()
            / (len as f64);
        pair_sum += mse;
        pair_count += 1;
    }
    if pair_count == 0 {
        0.0
    } else {
        pair_sum / (pair_count as f64)
    }
}

/// Evaluates `min_nonzero_frame_variance`.
#[must_use]
pub fn evaluate_frame_variance(min_var: f64, frames: &[Vec<u8>]) -> (ProbeStatus, f64, String) {
    let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    let var = compute_frame_variance(&refs);
    let ok = var >= min_var && (min_var == 0.0 || var > 0.0);
    if ok {
        (
            ProbeStatus::Pass,
            var,
            format!("frame_variance={var:.6} >= {min_var:.6}"),
        )
    } else {
        (
            ProbeStatus::Fail,
            var,
            format!("frame_variance={var:.6} < {min_var:.6} (black/frozen frame detected)"),
        )
    }
}

/// Resolves the human-confirmed `lobby_join` step without blocking non-interactive runs.
pub fn resolve_lobby_join(
    preset: Option<LobbyJoinAction>,
    interactive_prompt: bool,
) -> ProbeStatus {
    match preset {
        Some(LobbyJoinAction::Confirm) => ProbeStatus::HumanConfirmed,
        Some(LobbyJoinAction::Deny) => ProbeStatus::Fail,
        Some(LobbyJoinAction::Skip) => ProbeStatus::Skipped,
        None => {
            if !interactive_prompt {
                return ProbeStatus::NotRun;
            }
            eprint!(
                "[split-verify] Human check: did all players join the same lobby? [y=confirm / n=fail / s=skip]: "
            );
            let _ = io::stderr().flush();
            let mut line = String::new();
            if io::stdin().lock().read_line(&mut line).is_err() {
                return ProbeStatus::Skipped;
            }
            match line.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" | "evet" => ProbeStatus::HumanConfirmed,
                "n" | "no" | "hayir" | "hayır" => ProbeStatus::Fail,
                _ => ProbeStatus::Skipped,
            }
        }
    }
}

// ---------- Zero-PII host telemetry ----------

/// Detects GPU vendor strictly from PCI vendor IDs without reading serials or device UUIDs.
#[must_use]
pub fn detect_gpu_vendor() -> GpuVendor {
    let Ok(rd) = fs::read_dir("/sys/class/drm") else {
        return GpuVendor::Unknown;
    };
    let mut found_intel = false;
    for entry in rd.flatten() {
        let name = entry.file_name();
        let ns = name.to_string_lossy();
        if !ns.starts_with("card") || ns.contains('-') {
            continue;
        }
        let vendor_path = entry.path().join("device/vendor");
        let Ok(raw) = fs::read_to_string(vendor_path) else {
            continue;
        };
        match raw.trim().to_ascii_lowercase().as_str() {
            "0x1002" => return GpuVendor::Amd,
            "0x10de" => return GpuVendor::Nvidia,
            "0x8086" => found_intel = true,
            _ => {}
        }
    }
    if found_intel {
        GpuVendor::Intel
    } else {
        GpuVendor::Unknown
    }
}

/// Extracts only `major.minor.patch` (or `major.minor`) from a kernel release string (no hostname).
#[must_use]
pub fn sanitize_kernel_release(raw: &str) -> Option<String> {
    let prefix = raw
        .trim()
        .split(['-', ' ', '+'])
        .next()
        .unwrap_or("")
        .trim();
    if prefix.is_empty()
        || !prefix
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b'x')
    {
        return None;
    }
    sanitize_no_pii_label(prefix)
}

fn detect_sanitized_compositor() -> Option<String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return Some("hyprland".to_string());
    }
    if std::env::var_os("NIRI_SOCKET").is_some() {
        return Some("niri".to_string());
    }
    if let Ok(desk) = std::env::var("XDG_CURRENT_DESKTOP") {
        let lower = desk.to_ascii_lowercase();
        if lower.contains("kde") {
            return Some("kwin-wayland".to_string());
        }
        if let Some(clean) = sanitize_no_pii_label(&lower) {
            return Some(clean);
        }
    }
    None
}

fn read_system_hostname() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn runtime_sensitive_tokens() -> Vec<String> {
    let mut tokens = Vec::new();
    for var in ["USER", "LOGNAME", "HOME"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if trimmed.len() >= 3 {
                tokens.push(trimmed.to_ascii_lowercase());
            }
        }
    }
    if let Some(host) = read_system_hostname()
        && host.len() >= 3
    {
        tokens.push(host.to_ascii_lowercase());
    }
    tokens
}

/// Ensures no runtime username, home path, or hostname leaked into a serialized JSON string.
pub fn assert_runtime_zero_pii(json_text: &str) -> Result<(), PlanError> {
    if let Some(kind) = contains_forbidden_pii(json_text) {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "zero_pii_guard",
            format!("Refusing to emit compat-report entry containing {kind}"),
            None,
        ));
    }
    let lower = json_text.to_ascii_lowercase();
    for tok in runtime_sensitive_tokens() {
        // Check delimited/word boundary or path occurrences so e.g. common 3-letter substrings
        // don't false-positive while exact host/user/home tokens are caught.
        let quoted = format!("\"{tok}\"");
        let slashed = format!("/{tok}");
        if lower.contains(&quoted) || lower.contains(&slashed) || (tok.len() >= 5 && lower.contains(&tok)) {
            return Err(PlanError::new(
                ErrorCode::SchemaInvalid,
                "zero_pii_guard",
                "Refusing to emit compat-report entry containing host/user identifier",
                None,
            ));
        }
    }
    Ok(())
}

// ---------- Probe runner & persistence ----------

fn record_probe(
    results: &mut Vec<ProbeCheckResult>,
    failure_stage: &mut Option<String>,
    probe: &str,
    status: ProbeStatus,
    after_sec: Option<u64>,
    measured: Option<String>,
    detail: Option<String>,
) {
    if status == ProbeStatus::Fail && failure_stage.is_none() {
        *failure_stage = Some(probe.to_string());
    }
    results.push(ProbeCheckResult {
        probe: probe.to_string(),
        status,
        after_sec,
        measured,
        detail,
    });
}

fn default_receipt_path(slug: &str, state_dir: Option<&Path>) -> Result<PathBuf, PlanError> {
    if let Some(dir) = state_dir {
        if let Ok(meta) = fs::symlink_metadata(dir)
            && meta.file_type().is_symlink()
        {
            return Err(PlanError::new(
                ErrorCode::VfsFailed,
                "receipt_path",
                format!("Refusing symlink state_dir: {}", dir.display()),
                None,
            ));
        }
        return Ok(dir.join(RECEIPT_FILE));
    }
    if !valid_slug(slug) {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "receipt_path",
            format!("Invalid recipe slug: {slug:?}"),
            None,
        ));
    }
    Ok(base_dir().join(PLANS_DIR_NAME).join(slug).join(RECEIPT_FILE))
}

fn default_compat_report_path() -> PathBuf {
    base_dir().join(COMPAT_REPORT_FILE)
}

fn append_compat_report_line(path: &Path, entry: &CompatReportEntry) -> Result<(), PlanError> {
    if let Some(parent) = path.parent() {
        if let Ok(meta) = fs::symlink_metadata(parent)
            && meta.file_type().is_symlink()
        {
            return Err(PlanError::new(
                ErrorCode::VfsFailed,
                "write_compat_report",
                format!("Refusing symlink parent dir: {}", parent.display()),
                None,
            ));
        }
        fs::create_dir_all(parent).map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "write_compat_report",
                format!("create_dir_all {}: {e}", parent.display()),
                None,
            )
        })?;
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(PlanError::new(
            ErrorCode::VfsFailed,
            "write_compat_report",
            format!("Refusing symlink compat-report target: {}", path.display()),
            None,
        ));
    }

    validate_compat_report_entry(entry).map_err(|e| PlanError::from_spec("write_compat_report", &e))?;
    let line = serde_json::to_string(entry).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "write_compat_report",
            format!("Failed to serialize compat-report entry: {e}"),
            None,
        )
    })?;
    assert_runtime_zero_pii(&line)?;

    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .mode(0o600)
        .open(path)
        .map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "write_compat_report",
                format!("open {}: {e}", path.display()),
                None,
            )
        })?;
    writeln!(file, "{line}").map_err(|e| {
        PlanError::new(
            ErrorCode::VfsFailed,
            "write_compat_report",
            format!("write {}: {e}", path.display()),
            None,
        )
    })?;
    file.sync_all().map_err(|e| {
        PlanError::new(
            ErrorCode::VfsFailed,
            "write_compat_report",
            format!("sync {}: {e}", path.display()),
            None,
        )
    })?;
    Ok(())
}

fn evaluate_single_verify_block(
    probe: &VerifyProbe,
    inputs: &ProbeRuntimeInputs,
    compositor_label: Option<&str>,
    results: &mut Vec<ProbeCheckResult>,
    failure_stage: &mut Option<String>,
) -> Result<(), PlanError> {
    let after = Some(probe.after_sec);

    if probe.window_visible == Some(true) {
        let observed = match &inputs.windows {
            Some(w) => w.clone(),
            None => collect_windows_for_compositor(
                compositor_label.unwrap_or("kwin-wayland"),
                &inputs.seat_pids,
            ),
        };
        let (status, detail) =
            evaluate_window_visible(inputs.players, &inputs.seat_pids, &observed);
        record_probe(
            results,
            failure_stage,
            "window_visible",
            status,
            after,
            Some(format!("{} window(s)", observed.len())),
            Some(detail),
        );
    }

    if probe.game_dir_untouched == Some(true) {
        match (&inputs.before_snapshot, &inputs.game_dir) {
            (Some(before), Some(dir)) => {
                let diff = verify_dir_untouched(before, dir)?;
                if diff.is_untouched() {
                    record_probe(
                        results,
                        failure_stage,
                        "game_dir_untouched",
                        ProbeStatus::Pass,
                        after,
                        Some(format!("{} file(s) unchanged", before.file_count)),
                        None,
                    );
                } else {
                    let detail = format!(
                        "added={:?} removed={:?} modified={:?}",
                        diff.added, diff.removed, diff.modified
                    );
                    record_probe(
                        results,
                        failure_stage,
                        "game_dir_untouched",
                        ProbeStatus::Fail,
                        after,
                        None,
                        Some(detail),
                    );
                }
            }
            _ => {
                record_probe(
                    results,
                    failure_stage,
                    "game_dir_untouched",
                    ProbeStatus::Fail,
                    after,
                    None,
                    Some("missing game_dir or baseline snapshot for integrity check".to_string()),
                );
            }
        }
    }

    if let Some(mode) = probe.pad_events {
        let obs = inputs.pad_observations.as_deref().unwrap_or(&[]);
        let (status, detail) = evaluate_pad_events(mode, inputs.players, obs);
        record_probe(
            results,
            failure_stage,
            "pad_own_only",
            status,
            after,
            None,
            Some(detail),
        );
    }

    if let Some(expected_peers) = probe.peers_discovered {
        let counts = inputs.peers_per_seat.as_deref().unwrap_or(&[]);
        let (status, detail) = evaluate_peers_discovered(expected_peers, inputs.players, counts);
        record_probe(
            results,
            failure_stage,
            "peers_discovered",
            status,
            after,
            Some(format!("expected >= {expected_peers}")),
            Some(detail),
        );
    }

    let (collected_udp, collected_tcp) = if (!probe.expected_ports_udp.is_empty()
        && inputs.listening_udp_ports.is_none())
        || (!probe.expected_ports_tcp.is_empty() && inputs.listening_tcp_ports.is_none())
    {
        collect_listening_ports(&inputs.seat_pids)
    } else {
        (BTreeSet::new(), BTreeSet::new())
    };

    if !probe.expected_ports_udp.is_empty() {
        let active = inputs.listening_udp_ports.as_ref().unwrap_or(&collected_udp);
        let (status, detail) = evaluate_expected_ports("udp", &probe.expected_ports_udp, active);
        record_probe(
            results,
            failure_stage,
            "expected_ports_udp",
            status,
            after,
            None,
            Some(detail),
        );
    }

    if !probe.expected_ports_tcp.is_empty() {
        let active = inputs.listening_tcp_ports.as_ref().unwrap_or(&collected_tcp);
        let (status, detail) = evaluate_expected_ports("tcp", &probe.expected_ports_tcp, active);
        record_probe(
            results,
            failure_stage,
            "expected_ports_tcp",
            status,
            after,
            None,
            Some(detail),
        );
    }

    if let Some(min_var) = probe.min_nonzero_frame_variance {
        let (status, measured, detail) = evaluate_frame_variance(min_var, &inputs.sampled_frames);
        record_probe(
            results,
            failure_stage,
            "min_nonzero_frame_variance",
            status,
            after,
            Some(format!("{measured:.6}")),
            Some(detail),
        );
    }

    Ok(())
}

/// Executes all `[[verify]]` probes for a resolved recipe, writes `receipt.json`, and
/// emits a single zero-PII NDJSON line to `compat-report.jsonl` ONLY if `compat_report_opt_in` is true.
pub fn run_verify_probes(
    recipe_toml: &str,
    inputs: &ProbeRuntimeInputs,
    config: &VerifyRunConfig,
) -> Result<VerifyOutcome, PlanError> {
    let registry = MixinRegistry::builtin();
    let resolved = resolve_recipe_toml(recipe_toml, &registry)
        .map_err(|e| PlanError::from_spec("resolve_recipe", &e))?;
    let recipe = &resolved.recipe;
    let players = if inputs.players == 0 {
        recipe.meta.min_players
    } else {
        inputs.players
    };
    if players < recipe.meta.min_players || players > recipe.meta.max_players {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "verify_players",
            format!(
                "players ({players}) outside recipe range {}..={}",
                recipe.meta.min_players, recipe.meta.max_players
            ),
            None,
        ));
    }

    let mut eff_inputs = inputs.clone();
    eff_inputs.players = players;

    let doctor = if eff_inputs.gamescope_version.is_none() || eff_inputs.kernel_release.is_none() {
        Some(collect_system_report())
    } else {
        None
    };

    let kernel = eff_inputs
        .kernel_release
        .as_deref()
        .or_else(|| doctor.as_ref().map(|d| d.kernel_version.as_str()))
        .and_then(sanitize_kernel_release);
    let gamescope = eff_inputs
        .gamescope_version
        .as_deref()
        .or_else(|| doctor.as_ref().and_then(|d| d.gamescope_version.as_deref()))
        .and_then(sanitize_no_pii_label);
    let proton = eff_inputs
        .proton_label
        .as_deref()
        .and_then(sanitize_no_pii_label);
    let compositor = eff_inputs
        .compositor
        .as_deref()
        .and_then(sanitize_no_pii_label)
        .or_else(detect_sanitized_compositor);
    let gpu_vendor = eff_inputs.gpu_vendor.unwrap_or_else(detect_gpu_vendor);

    let mut probe_results = Vec::new();
    let mut failure_stage: Option<String> = None;

    for probe in &recipe.verify {
        evaluate_single_verify_block(
            probe,
            &eff_inputs,
            compositor.as_deref(),
            &mut probe_results,
            &mut failure_stage,
        )?;
    }

    let lobby_join = resolve_lobby_join(config.lobby_join, config.interactive_lobby_prompt);
    if lobby_join == ProbeStatus::Fail && failure_stage.is_none() {
        failure_stage = Some("lobby_join".to_string());
    }

    let outcome = if failure_stage.is_some() {
        ReportOutcome::Fail
    } else {
        ReportOutcome::Pass
    };

    let generated_at = Timestamp::now_utc()
        .map_err(|e| PlanError::new(ErrorCode::SchemaInvalid, "verify_timestamp", e, None))?;

    let receipt = VerificationReceipt {
        schema: RECEIPT_SCHEMA.to_string(),
        generated_at,
        recipe_slug: recipe.meta.slug.clone(),
        recipe_version: recipe.meta.version.clone(),
        players,
        compat_report_opt_in: config.compat_report_opt_in,
        game_build_sha256: eff_inputs.game_build_sha256.clone(),
        proton,
        gamescope,
        kernel,
        gpu_vendor,
        compositor,
        probe_results,
        lobby_join,
        outcome,
        failure_stage,
    };
    validate_receipt(&receipt).map_err(|e| PlanError::from_spec("validate_receipt", &e))?;

    let receipt_path = match &config.receipt_out {
        Some(p) => Some(p.clone()),
        None => Some(default_receipt_path(
            &recipe.meta.slug,
            config.state_dir.as_deref(),
        )?),
    };
    if let Some(ref rpath) = receipt_path {
        if let Some(parent) = rpath.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                PlanError::new(
                    ErrorCode::VfsFailed,
                    "write_receipt",
                    format!("create_dir_all {}: {e}", parent.display()),
                    None,
                )
            })?;
        }
        let mut bytes = serde_json::to_vec_pretty(&receipt).map_err(|e| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "write_receipt",
                e.to_string(),
                None,
            )
        })?;
        bytes.push(b'\n');
        write_atomic(rpath, &bytes, 0o600).map_err(|e| {
            PlanError::new(ErrorCode::VfsFailed, "write_receipt", e.to_string(), None)
        })?;
    }

    // Opt-in ONLY: never create or append to compat-report.jsonl unless explicitly enabled.
    let (compat_entry, compat_report_path) = if config.compat_report_opt_in {
        let entry = receipt
            .to_compat_report()
            .map_err(|e| PlanError::from_spec("compat_report", &e))?;
        let cpath = config
            .compat_report_path
            .clone()
            .unwrap_or_else(default_compat_report_path);
        append_compat_report_line(&cpath, &entry)?;
        (Some(entry), Some(cpath))
    } else {
        (None, None)
    };

    Ok(VerifyOutcome {
        receipt,
        compat_entry,
        receipt_path,
        compat_report_path,
    })
}

/// Enforces `ReportOutcome::Pass`, returning `ErrorCode::ProbeFailed` (51) if any probe failed.
pub fn enforce_verify_outcome(outcome: &VerifyOutcome) -> Result<(), PlanError> {
    if outcome.receipt.outcome == ReportOutcome::Pass {
        return Ok(());
    }
    let stage = outcome
        .receipt
        .failure_stage
        .as_deref()
        .unwrap_or("verify_probe");
    let failed_details: Vec<String> = outcome
        .receipt
        .probe_results
        .iter()
        .filter(|r| r.status == ProbeStatus::Fail)
        .map(|r| match &r.detail {
            Some(d) => format!("{}: {d}", r.probe),
            None => r.probe.clone(),
        })
        .collect();
    let msg = if failed_details.is_empty() {
        format!("Verification probe failed at stage '{stage}'")
    } else {
        format!("Verification probe failed: {}", failed_details.join("; "))
    };
    Err(PlanError::new(
        ErrorCode::ProbeFailed,
        stage,
        msg,
        Some("Inspect receipt.json for per-probe diagnostics.".to_string()),
    ))
}

// ---------- CLI (`split-handler verify` / `split-recipe verify`) ----------

fn emit_verify_err(err: &PlanError, json_mode: bool) -> i32 {
    if json_mode {
        if let Ok(s) = serde_json::to_string_pretty(&err.envelope) {
            println!("{s}");
        }
    } else {
        eprintln!("ERROR: {}", err.envelope.message);
        if let Some(sug) = &err.envelope.suggestion {
            eprintln!("HINT: {sug}");
        }
    }
    err.exit_code()
}

fn parse_csv_u16(raw: &str, flag: &str) -> Result<BTreeSet<u16>, PlanError> {
    let mut set = BTreeSet::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let port = part.parse::<u16>().map_err(|_| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                format!("Invalid port {part:?} in {flag}"),
                None,
            )
        })?;
        if port == 0 {
            return Err(PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                format!("Port 0 is invalid in {flag}"),
                None,
            ));
        }
        set.insert(port);
    }
    Ok(set)
}

fn parse_csv_i32(raw: &str, flag: &str) -> Result<Vec<i32>, PlanError> {
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let val = part.parse::<i32>().map_err(|_| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                format!("Invalid integer {part:?} in {flag}"),
                None,
            )
        })?;
        out.push(val);
    }
    Ok(out)
}

fn parse_csv_u8(raw: &str, flag: &str) -> Result<Vec<u8>, PlanError> {
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let val = part.parse::<u8>().map_err(|_| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                format!("Invalid u8 {part:?} in {flag}"),
                None,
            )
        })?;
        out.push(val);
    }
    Ok(out)
}

pub fn cli_verify(args: &[String], json_mode: bool) -> i32 {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!(
            "Usage:\n  split-handler verify <recipe.toml> [--players N] [--game-dir DIR] [--snapshot snapshot.json] [--pids P1,P2] [--udp PORT,...] [--tcp PORT,...] [--peers N,...] [--proton LABEL] [--confirm-lobby-join|--deny-lobby-join|--skip-lobby-join] [--interactive-lobby-join] [--opt-in-compat-report] [--compat-report PATH] [--out receipt.json] [--state-dir DIR] [--json]\n  split-handler verify --snapshot-dir <game_dir> --out <snapshot.json> [--json]"
        );
        return 0;
    }

    let mut recipe_path: Option<PathBuf> = None;
    let mut snapshot_dir: Option<PathBuf> = None;
    let mut snapshot_in: Option<PathBuf> = None;
    let mut inputs = ProbeRuntimeInputs::default();
    let mut config = VerifyRunConfig::default();
    let mut _ignored_opts: BTreeMap<String, String> = BTreeMap::new();

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--snapshot-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --snapshot-dir",
                            None,
                        ),
                        json_mode,
                    );
                };
                snapshot_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--players" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --players",
                            None,
                        ),
                        json_mode,
                    );
                };
                match val.parse::<u8>() {
                    Ok(n) => inputs.players = n,
                    Err(_) => {
                        return emit_verify_err(
                            &PlanError::new(
                                ErrorCode::SchemaInvalid,
                                "parse_args",
                                format!("Invalid --players value: {val:?}"),
                                None,
                            ),
                            json_mode,
                        );
                    }
                }
                i += 2;
            }
            "--game-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --game-dir",
                            None,
                        ),
                        json_mode,
                    );
                };
                inputs.game_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--snapshot" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --snapshot",
                            None,
                        ),
                        json_mode,
                    );
                };
                snapshot_in = Some(PathBuf::from(val));
                i += 2;
            }
            "--pids" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --pids",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_csv_i32(val, "--pids") {
                    Ok(pids) => inputs.seat_pids = pids,
                    Err(e) => return emit_verify_err(&e, json_mode),
                }
                i += 2;
            }
            "--udp" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --udp",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_csv_u16(val, "--udp") {
                    Ok(set) => inputs.listening_udp_ports = Some(set),
                    Err(e) => return emit_verify_err(&e, json_mode),
                }
                i += 2;
            }
            "--tcp" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --tcp",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_csv_u16(val, "--tcp") {
                    Ok(set) => inputs.listening_tcp_ports = Some(set),
                    Err(e) => return emit_verify_err(&e, json_mode),
                }
                i += 2;
            }
            "--peers" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --peers",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_csv_u8(val, "--peers") {
                    Ok(v) => inputs.peers_per_seat = Some(v),
                    Err(e) => return emit_verify_err(&e, json_mode),
                }
                i += 2;
            }
            "--proton" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --proton",
                            None,
                        ),
                        json_mode,
                    );
                };
                inputs.proton_label = Some(val.clone());
                i += 2;
            }
            "--confirm-lobby-join" => {
                config.lobby_join = Some(LobbyJoinAction::Confirm);
                i += 1;
            }
            "--deny-lobby-join" => {
                config.lobby_join = Some(LobbyJoinAction::Deny);
                i += 1;
            }
            "--skip-lobby-join" => {
                config.lobby_join = Some(LobbyJoinAction::Skip);
                i += 1;
            }
            "--interactive-lobby-join" => {
                config.interactive_lobby_prompt = true;
                i += 1;
            }
            "--opt-in-compat-report" => {
                config.compat_report_opt_in = true;
                i += 1;
            }
            "--compat-report" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --compat-report",
                            None,
                        ),
                        json_mode,
                    );
                };
                config.compat_report_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --out",
                            None,
                        ),
                        json_mode,
                    );
                };
                config.receipt_out = Some(PathBuf::from(val));
                i += 2;
            }
            "--state-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --state-dir",
                            None,
                        ),
                        json_mode,
                    );
                };
                config.state_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--opt" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing k=v after --opt",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_opt_kv(val) {
                    Ok((k, v)) => {
                        _ignored_opts.insert(k, v);
                    }
                    Err(e) => return emit_verify_err(&e, json_mode),
                }
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return emit_verify_err(
                    &PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "parse_args",
                        format!("Unknown flag: {flag}"),
                        None,
                    ),
                    json_mode,
                );
            }
            pos => {
                if recipe_path.is_none() {
                    recipe_path = Some(PathBuf::from(pos));
                } else {
                    return emit_verify_err(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            format!("Unexpected argument: {pos}"),
                            None,
                        ),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    if let Some(dir) = snapshot_dir {
        let snap = match capture_dir_snapshot(&dir) {
            Ok(s) => s,
            Err(e) => return emit_verify_err(&e, json_mode),
        };
        let mut bytes = match serde_json::to_vec_pretty(&snap) {
            Ok(b) => b,
            Err(e) => {
                return emit_verify_err(
                    &PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "serialize_snapshot",
                        e.to_string(),
                        None,
                    ),
                    json_mode,
                );
            }
        };
        bytes.push(b'\n');
        if let Some(out) = config.receipt_out {
            if let Err(e) = write_atomic(&out, &bytes, 0o600) {
                return emit_verify_err(
                    &PlanError::new(ErrorCode::VfsFailed, "write_snapshot", e.to_string(), None),
                    json_mode,
                );
            }
        } else {
            print!("{}", String::from_utf8_lossy(&bytes));
        }
        return 0;
    }

    let Some(recipe_path) = recipe_path else {
        return emit_verify_err(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Missing <recipe.toml> path",
                None,
            ),
            json_mode,
        );
    };
    let recipe_toml = match fs::read_to_string(&recipe_path) {
        Ok(s) => s,
        Err(e) => {
            return emit_verify_err(
                &PlanError::new(
                    ErrorCode::VfsFailed,
                    "read_recipe",
                    format!("read {}: {e}", recipe_path.display()),
                    None,
                ),
                json_mode,
            );
        }
    };
    if let Err(e) = parse_recipe_toml(&recipe_toml) {
        return emit_verify_err(&PlanError::from_spec("parse_recipe", &e), json_mode);
    }

    if let Some(snap_path) = snapshot_in {
        let raw = match fs::read(&snap_path) {
            Ok(b) => b,
            Err(e) => {
                return emit_verify_err(
                    &PlanError::new(
                        ErrorCode::VfsFailed,
                        "read_snapshot",
                        format!("read {}: {e}", snap_path.display()),
                        None,
                    ),
                    json_mode,
                );
            }
        };
        match serde_json::from_slice::<DirIntegritySnapshot>(&raw) {
            Ok(snap) => inputs.before_snapshot = Some(snap),
            Err(e) => {
                return emit_verify_err(
                    &PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "parse_snapshot",
                        format!("invalid snapshot {}: {e}", snap_path.display()),
                        None,
                    ),
                    json_mode,
                );
            }
        }
    }

    let outcome = match run_verify_probes(&recipe_toml, &inputs, &config) {
        Ok(o) => o,
        Err(e) => return emit_verify_err(&e, json_mode),
    };

    if let Err(err) = enforce_verify_outcome(&outcome) {
        return emit_verify_err(&err, json_mode);
    }

    if json_mode {
        if let Ok(s) = serde_json::to_string_pretty(&outcome.receipt) {
            println!("{s}");
        }
    } else {
        println!(
            "[split-verify] PASS: {} ({} probes, lobby_join={:?}) -> {}",
            outcome.receipt.recipe_slug,
            outcome.receipt.probe_results.len(),
            outcome.receipt.lobby_join,
            outcome
                .receipt_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use split_handler_spec::parse_compat_report_json;

    const TEST_RECIPE_ALL_PROBES: &str = r#"
schema = "splitgames.recipe/v2"
extends = ["engine:unity-mono@1"]

[meta]
slug = "lethal-company"
name = "Lethal Company"
version = "2.0.0"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"

[launch]
exe = "LethalCompany.exe"
umu_gameid = "1966720"
umu_store = "steam"
ready_when = "gamescope_ready_fd"

[[verify]]
after_sec = 45
window_visible = true
game_dir_untouched = true
pad_events = "own_only"
peers_discovered = 1
expected_ports_udp = [47584]
expected_ports_tcp = [7777]
min_nonzero_frame_variance = 0.01
"#;

    #[test]
    fn dir_snapshot_detects_sha256_and_mtime_changes() {
        let td = tempfile::tempdir().unwrap();
        let game = td.path().join("game");
        fs::create_dir_all(game.join("Data")).unwrap();
        let exe = game.join("Game.exe");
        let cfg = game.join("Data/cfg.ini");
        fs::write(&exe, b"MZ-original-binary").unwrap();
        fs::write(&cfg, b"port=47584\n").unwrap();

        let snap = capture_dir_snapshot(&game).unwrap();
        assert_eq!(snap.file_count, 2);
        assert!(verify_dir_untouched(&snap, &game).unwrap().is_untouched());

        // Mutate file content (SHA-256 + size/mtime change)
        fs::write(&exe, b"MZ-tampered-binary").unwrap();
        let diff = verify_dir_untouched(&snap, &game).unwrap();
        assert!(!diff.is_untouched());
        assert_eq!(diff.modified, vec!["Game.exe"]);

        // Restore content but touch mtime via write + extra file
        fs::write(game.join("injected.dll"), b"bad").unwrap();
        let diff2 = verify_dir_untouched(&snap, &game).unwrap();
        assert_eq!(diff2.added, vec!["injected.dll"]);
    }

    #[test]
    fn parses_proc_net_udp_and_tcp_listening_ports() {
        let proc_udp = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
   0: 00000000:B9E0 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 12345 2 00000000 0
   1: 0100007F:1E61 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 12346 2 00000000 0
";
        let udp_ports = parse_proc_net_ports(proc_udp, false);
        assert!(udp_ports.contains(&47584)); // 0xB9E0 = 47584
        assert!(udp_ports.contains(&7777)); // 0x1E61 = 7777

        let proc_tcp = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:1E61 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 12347 1 00000000 100 0 0 10 0
   1: 00000000:22B8 00000000:0000 01 00000000:00000000 00:00000000 00000000  1000        0 12348 1 00000000 100 0 0 10 0
";
        let tcp_ports = parse_proc_net_ports(proc_tcp, true);
        assert!(tcp_ports.contains(&7777)); // 0x1E61 LISTEN (0A)
        assert!(!tcp_ports.contains(&8888)); // 0x22B8 ESTABLISHED (01) not LISTEN
    }

    #[test]
    fn frame_variance_rejects_black_and_frozen_frames() {
        let black1 = vec![0u8; 64];
        let black2 = vec![0u8; 64];
        let (_, var_black, _) = evaluate_frame_variance(0.01, &[black1.clone(), black2.clone()]);
        assert_eq!(var_black, 0.0);

        let frozen = vec![128u8; 64];
        let (st_frozen, var_frozen, _) =
            evaluate_frame_variance(0.01, &[frozen.clone(), frozen.clone()]);
        assert_eq!(st_frozen, ProbeStatus::Fail);
        assert_eq!(var_frozen, 0.0);

        let frame_a: Vec<u8> = (0..64).map(|i| (i * 3) as u8).collect();
        let frame_b: Vec<u8> = (0..64).map(|i| ((i * 7 + 80) % 255) as u8).collect();
        let (st_live, var_live, _) = evaluate_frame_variance(0.01, &[frame_a, frame_b]);
        assert_eq!(st_live, ProbeStatus::Pass);
        assert!(var_live > 0.01);
    }

    #[test]
    fn verify_probes_write_receipt_and_default_off_compat_report() {
        let td = tempfile::tempdir().unwrap();
        let game = td.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("LethalCompany.exe"), b"MZ-game").unwrap();
        let snap = capture_dir_snapshot(&game).unwrap();

        let state_dir = td.path().join("state");
        let compat_path = td.path().join("compat-report.jsonl");

        let inputs = ProbeRuntimeInputs {
            players: 2,
            game_dir: Some(game),
            before_snapshot: Some(snap),
            game_build_sha256: Some(
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string(),
            ),
            seat_pids: vec![101, 102],
            windows: Some(vec![
                WindowObservation {
                    pid: Some(101),
                    app_class: Some("gamescope".into()),
                    mapped: true,
                    visible: true,
                },
                WindowObservation {
                    pid: Some(102),
                    app_class: Some("gamescope".into()),
                    mapped: true,
                    visible: true,
                },
            ]),
            pad_observations: Some(vec![
                SeatPadObservation {
                    seat: 0,
                    assigned_device: "/dev/input/event10".into(),
                    observed_devices: vec!["/dev/input/event10".into()],
                    leaked_from_other_seat: false,
                },
                SeatPadObservation {
                    seat: 1,
                    assigned_device: "/dev/input/event11".into(),
                    observed_devices: vec!["/dev/input/event11".into()],
                    leaked_from_other_seat: false,
                },
            ]),
            peers_per_seat: Some(vec![1, 1]),
            listening_udp_ports: Some(BTreeSet::from([47584])),
            listening_tcp_ports: Some(BTreeSet::from([7777])),
            sampled_frames: vec![vec![10; 64], vec![220; 64]],
            // Intentionally pass a full home path to verify zero-PII scrubber strips it!
            proton_label: Some("/home/alice/.steam/root/compatibilitytools.d/GE-Proton11-18".into()),
            gamescope_version: Some("3.17.2".into()),
            compositor: Some("kwin-wayland".into()),
            kernel_release: Some("7.3.1-2-cachyos".into()),
            gpu_vendor: Some(GpuVendor::Amd),
        };

        // 1) Default config: compat_report_opt_in == false => compat-report.jsonl MUST NOT exist.
        let cfg_default = VerifyRunConfig {
            lobby_join: Some(LobbyJoinAction::Confirm),
            state_dir: Some(state_dir.clone()),
            compat_report_path: Some(compat_path.clone()),
            ..VerifyRunConfig::default()
        };
        assert!(!cfg_default.compat_report_opt_in);
        let out1 = run_verify_probes(TEST_RECIPE_ALL_PROBES, &inputs, &cfg_default).unwrap();
        enforce_verify_outcome(&out1).unwrap();
        assert!(out1.receipt_path.as_ref().unwrap().is_file());
        assert!(out1.compat_entry.is_none());
        assert!(!compat_path.exists(), "compat-report.jsonl must be opt-in only");
        assert_eq!(out1.receipt.lobby_join, ProbeStatus::HumanConfirmed);
        assert_eq!(out1.receipt.proton.as_deref(), Some("GE-Proton11-18"));
        assert_eq!(out1.receipt.kernel.as_deref(), Some("7.3.1"));

        // 2) Opt-in enabled: appends 1 valid zero-PII JSONL line.
        let cfg_opt_in = VerifyRunConfig {
            compat_report_opt_in: true,
            ..cfg_default
        };
        let out2 = run_verify_probes(TEST_RECIPE_ALL_PROBES, &inputs, &cfg_opt_in).unwrap();
        assert!(out2.compat_entry.is_some());
        let jsonl = fs::read_to_string(&compat_path).unwrap();
        let lines: Vec<&str> = jsonl.lines().collect();
        assert_eq!(lines.len(), 1);
        assert_runtime_zero_pii(lines[0]).unwrap();
        let parsed = parse_compat_report_json(lines[0]).unwrap();
        assert_eq!(parsed.outcome, ReportOutcome::Pass);
        assert_eq!(parsed.probes.get("lobby_join"), Some(&ProbeStatus::HumanConfirmed));
        assert_eq!(parsed.proton.as_deref(), Some("GE-Proton11-18"));
        assert!(!lines[0].contains("/home/"));
        assert!(!lines[0].contains("hostname"));
        assert!(!lines[0].contains("7656119"));
    }

    #[test]
    fn verify_probes_fail_with_probe_failed_on_pad_leak_or_missing_port() {
        let td = tempfile::tempdir().unwrap();
        let game = td.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("LethalCompany.exe"), b"MZ-game").unwrap();
        let snap = capture_dir_snapshot(&game).unwrap();

        let inputs = ProbeRuntimeInputs {
            players: 2,
            game_dir: Some(game),
            before_snapshot: Some(snap),
            seat_pids: vec![101, 102],
            windows: Some(vec![
                WindowObservation {
                    pid: Some(101),
                    app_class: None,
                    mapped: true,
                    visible: true,
                },
                WindowObservation {
                    pid: Some(102),
                    app_class: None,
                    mapped: true,
                    visible: true,
                },
            ]),
            pad_observations: Some(vec![
                SeatPadObservation {
                    seat: 0,
                    assigned_device: "/dev/input/event10".into(),
                    observed_devices: vec![
                        "/dev/input/event10".into(),
                        "/dev/input/event11".into(), // Cross-seat leak!
                    ],
                    leaked_from_other_seat: false,
                },
                SeatPadObservation {
                    seat: 1,
                    assigned_device: "/dev/input/event11".into(),
                    observed_devices: vec!["/dev/input/event11".into()],
                    leaked_from_other_seat: false,
                },
            ]),
            peers_per_seat: Some(vec![1, 0]), // Seat 1 discovered 0 peers!
            listening_udp_ports: Some(BTreeSet::new()), // Missing UDP 47584!
            listening_tcp_ports: Some(BTreeSet::from([7777])),
            sampled_frames: vec![vec![1; 32], vec![250; 32]],
            ..ProbeRuntimeInputs::default()
        };

        let cfg = VerifyRunConfig {
            state_dir: Some(td.path().join("state")),
            lobby_join: Some(LobbyJoinAction::Deny),
            ..VerifyRunConfig::default()
        };
        let out = run_verify_probes(TEST_RECIPE_ALL_PROBES, &inputs, &cfg).unwrap();
        assert_eq!(out.receipt.outcome, ReportOutcome::Fail);
        assert_eq!(out.receipt.failure_stage.as_deref(), Some("pad_own_only"));
        let err = enforce_verify_outcome(&out).unwrap_err();
        assert_eq!(err.envelope.code, ErrorCode::ProbeFailed);
        assert_eq!(err.exit_code(), 51);
    }

    #[test]
    fn runtime_zero_pii_guard_rejects_sensitive_values() {
        for bad in [
            r#"{"proton":"/home/alice/proton"}"#,
            r#"{"compositor":"192.168.10.5"}"#,
            r#"{"kernel":"2001:db8::1"}"#,
            r#"{"proton":"76561198000000001"}"#,
            r#"{"proton":"550e8400-e29b-41d4-a716-446655440000"}"#,
            r#"{"proton":"serial-ABC123"}"#,
            r#"{"hostname":"workstation"}"#,
        ] {
            assert!(
                assert_runtime_zero_pii(bad).is_err(),
                "expected PII guard rejection for: {bad}"
            );
        }

        if let Some(host) = read_system_hostname()
            && host.len() >= 3
        {
            let sample = format!(r#"{{"kernel":"{host}"}}"#);
            assert!(
                assert_runtime_zero_pii(&sample).is_err(),
                "expected runtime hostname rejection"
            );
        }
        if let Ok(user) = std::env::var("USER") {
            let u = user.trim();
            if u.len() >= 3 {
                let sample = format!(r#"{{"proton":"{u}"}}"#);
                assert!(
                    assert_runtime_zero_pii(&sample).is_err(),
                    "expected runtime USER rejection"
                );
            }
        }
    }
}
