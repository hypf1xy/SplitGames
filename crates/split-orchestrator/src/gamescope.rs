// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::process::Command;

/// Parsed `gamescope` version (e.g. `3.17.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GamescopeVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl GamescopeVersion {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    pub const fn is_3_17_0(self) -> bool {
        self.major == 3 && self.minor == 17 && self.patch == 0
    }

    pub const fn is_3_16_30(self) -> bool {
        self.major == 3 && self.minor == 16 && self.patch == 30
    }
}

/// Extracts `MAJOR.MINOR.PATCH` from `gamescope --version` output.
pub fn parse_gamescope_version(output: &str) -> Option<GamescopeVersion> {
    for token in output.split(|c: char| !c.is_ascii_digit() && c != '.') {
        let mut parts = token.split('.');
        let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        if let (Ok(major), Ok(minor), Ok(patch)) = (a.parse(), b.parse(), c.parse()) {
            return Some(GamescopeVersion::new(major, minor, patch));
        }
    }
    None
}

/// Gamescope backend mode passed to `--backend`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamescopeBackend {
    #[default]
    Auto,
    Wayland,
    Headless,
    Drm,
    Sdl,
}

impl GamescopeBackend {
    pub const fn as_cli_value(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Wayland => Some("wayland"),
            Self::Headless => Some("headless"),
            Self::Drm => Some("drm"),
            Self::Sdl => Some("sdl"),
        }
    }
}

/// Declarative configuration for building an external `gamescope` command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamescopeLaunchConfig {
    pub width: u32,
    pub height: u32,
    pub nested_width: Option<u32>,
    pub nested_height: Option<u32>,
    pub refresh_hz: Option<u32>,
    #[serde(default)]
    pub backend: GamescopeBackend,
    /// Explicitly pass `--expose-wayland` (auto-enabled on `gamescope 3.17.0` non-headless per #2589).
    #[serde(default)]
    pub expose_wayland: bool,
    /// Pipe write FD for `-R` / `--ready-fd`.
    pub ready_fd: Option<i32>,
    /// Writes real child exit code to a sentinel file (guards `gamescope 3.17.0` #2540 & exit 139).
    #[serde(default)]
    pub exit_code_sentinel: bool,
    pub sentinel_path: Option<PathBuf>,
    /// True when launching nested Wine/`umu-launcher` inside gamescope (#2610/#2611 watchdog).
    #[serde(default)]
    pub umu_nested: bool,
    pub hang_timeout_ms: Option<u64>,
    #[serde(default)]
    pub extra_args: Vec<String>,
    pub child_program: String,
    #[serde(default)]
    pub child_args: Vec<String>,
}

/// Resulting external command specification (never embeds or links gamescope).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamescopeCommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub warnings: Vec<String>,
    pub expose_wayland_enabled: bool,
    pub uses_exit_code_sentinel: bool,
    pub sentinel_path: Option<PathBuf>,
    pub ready_fd: Option<i32>,
}

impl GamescopeCommandSpec {
    pub fn to_tokio_command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        cmd.envs(&self.env);
        cmd
    }
}

/// Builds a hardened external `gamescope` invocation with `3.17.0` workarounds:
/// - `#2540`: `exit_code_sentinel` wraps child with an injection-free positional `sh -c`
///   recorder that writes the real child exit status to `sentinel_path`.
/// - `#2589`: enables `--expose-wayland` when requested or on `gamescope 3.17.0` non-headless.
/// - `#2610`/`#2611`: emits watchdog warning for nested Wine/`umu-launcher` under `3.17.0`.
/// - `#2439`: warns on `gamescope 3.16.30`.
pub fn build_gamescope_command(
    cfg: &GamescopeLaunchConfig,
    version: Option<GamescopeVersion>,
) -> GamescopeCommandSpec {
    let mut args = Vec::new();
    let mut env = BTreeMap::new();
    let mut warnings = Vec::new();

    if let Some(v) = version {
        if v.is_3_16_30() {
            warnings.push(
                "gamescope 3.16.30 has a known window mapping regression (#2439); prefer --backend wayland or upgrade to 3.17.2+".to_string(),
            );
        } else if v.is_3_17_0() {
            warnings.push(
                "gamescope 3.17.0 known issues active: #2540 (headless exit code), #2589 (--expose-wayland), #2610/#2611 (nested Wine/umu hang)".to_string(),
            );
        }
    }

    if let Some(backend_val) = cfg.backend.as_cli_value() {
        args.push("--backend".to_string());
        args.push(backend_val.to_string());
    }

    args.push("-W".to_string());
    args.push(cfg.width.to_string());
    args.push("-H".to_string());
    args.push(cfg.height.to_string());

    if let (Some(nw), Some(nh)) = (cfg.nested_width, cfg.nested_height) {
        args.push("-w".to_string());
        args.push(nw.to_string());
        args.push("-h".to_string());
        args.push(nh.to_string());
    }

    if let Some(hz) = cfg.refresh_hz {
        args.push("-r".to_string());
        args.push(hz.to_string());
    }

    let auto_expose_wayland = version.is_some_and(GamescopeVersion::is_3_17_0)
        && cfg.backend != GamescopeBackend::Headless;
    let expose_wayland_enabled = cfg.expose_wayland || auto_expose_wayland;
    if expose_wayland_enabled {
        args.push("--expose-wayland".to_string());
    }

    if let Some(fd) = cfg.ready_fd {
        args.push("-R".to_string());
        args.push(fd.to_string());
    }

    // Reject disallowed overrides in extra_args (flag injection): `--`,
    // `-R` (ready fd), and `--backend` would override the computed plan.
    for arg in &cfg.extra_args {
        if arg == "--" || arg == "-R" || arg == "--backend" || arg.starts_with("--backend=") {
            warnings.push(format!("extra_args disallowed flag dropped: {arg}"));
        } else {
            args.push(arg.clone());
        }
    }
    args.push("--".to_string());

    let needs_sentinel = cfg.exit_code_sentinel
        || (version.is_some_and(GamescopeVersion::is_3_17_0)
            && cfg.backend == GamescopeBackend::Headless);
    let sentinel_path = if needs_sentinel {
        match cfg.sentinel_path.clone() {
            Some(p) => Some(p),
            None => {
                warnings.push("exit-code sentinel requested but sentinel_path is None; sentinel skipped".to_string());
                None
            }
        }
    } else {
        None
    };

    if let Some(ref sp) = sentinel_path {
        env.insert(
            "SPLIT_EXIT_SENTINEL".to_string(),
            sp.to_string_lossy().into_owned(),
        );
        // Zero shell interpolation: child program & args are passed positionally via "$@".
        args.push("sh".to_string());
        args.push("-c".to_string());
        args.push(
            r#""$@"; rc=$?; printf '%d\n' "$rc" > "$SPLIT_EXIT_SENTINEL"; exit "$rc""#.to_string(),
        );
        args.push("_".to_string());
    }

    args.push(cfg.child_program.clone());
    args.extend(cfg.child_args.iter().cloned());

    GamescopeCommandSpec {
        program: "gamescope".to_string(),
        args,
        env,
        warnings,
        expose_wayland_enabled,
        uses_exit_code_sentinel: sentinel_path.is_some(),
        sentinel_path,
        ready_fd: cfg.ready_fd,
    }
}

/// Effective exit status derived after applying `exit_code_sentinel` (#2540) and segfault-139 guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamescopeExitDecision {
    pub raw_exit_code: Option<i32>,
    pub effective_exit_code: Option<i32>,
    pub used_sentinel: bool,
    pub masked_segfault_139: bool,
    pub sentinel_missing_warning: bool,
}

/// Resolves the true child exit code from `gamescope`'s exit status + optional sentinel file.
pub fn resolve_gamescope_exit_code(
    raw_exit_code: Option<i32>,
    sentinel_path: Option<&Path>,
    backend: GamescopeBackend,
    version: Option<GamescopeVersion>,
) -> GamescopeExitDecision {
    if let Some(sp) = sentinel_path {
        if let Ok(content) = std::fs::read_to_string(sp)
            && let Ok(code) = content.trim().parse::<i32>()
        {
            let masked_segfault_139 = raw_exit_code == Some(139) && code == 0;
            return GamescopeExitDecision {
                raw_exit_code,
                effective_exit_code: Some(code),
                used_sentinel: true,
                masked_segfault_139,
                sentinel_missing_warning: false,
            };
        }
        let warn_missing = version.is_some_and(GamescopeVersion::is_3_17_0)
            && backend == GamescopeBackend::Headless
            && raw_exit_code == Some(0);
        return GamescopeExitDecision {
            raw_exit_code,
            effective_exit_code: if warn_missing { None } else { raw_exit_code },
            used_sentinel: false,
            masked_segfault_139: false,
            sentinel_missing_warning: warn_missing,
        };
    }

    let warn_missing = version.is_some_and(GamescopeVersion::is_3_17_0)
        && backend == GamescopeBackend::Headless
        && raw_exit_code == Some(0);
    GamescopeExitDecision {
        raw_exit_code,
        effective_exit_code: if warn_missing { None } else { raw_exit_code },
        used_sentinel: false,
        masked_segfault_139: false,
        sentinel_missing_warning: warn_missing,
    }
}

/// Watchdog recovery action when nested Wine/`umu-launcher` hangs under `gamescope` (#2610/#2611).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamescopeWatchdogAction {
    FallbackToWaylandBackend,
    RestartWithXwayland,
    Abort,
}

/// Picks the next fallback action after a detected gamescope startup hang.
pub fn decide_hang_fallback(
    version: Option<GamescopeVersion>,
    backend: GamescopeBackend,
    umu_nested: bool,
    attempt: u32,
) -> GamescopeWatchdogAction {
    let is_3170 = version.is_some_and(GamescopeVersion::is_3_17_0);
    if is_3170 && umu_nested {
        match attempt {
            0 if backend != GamescopeBackend::Wayland => {
                GamescopeWatchdogAction::FallbackToWaylandBackend
            }
            0 | 1 => GamescopeWatchdogAction::RestartWithXwayland,
            _ => GamescopeWatchdogAction::Abort,
        }
    } else if attempt == 0 {
        GamescopeWatchdogAction::RestartWithXwayland
    } else {
        GamescopeWatchdogAction::Abort
    }
}
