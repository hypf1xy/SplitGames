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
) -> Result<GamescopeCommandSpec, String> {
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
    // `-R` (ready fd), `-W`/`-H`/`-w`/`-h`/`-r` (geometry), `--backend`,
    // `--expose-wayland`, and `--ready-fd*` would override the computed plan.
    let mut extra_idx = 0;
    while extra_idx < cfg.extra_args.len() {
        let arg = &cfg.extra_args[extra_idx];
        // Exact flags, attached short forms (-W1920, -R3), and long
        // equivalents (--output-width, --nested-width, --ready-fd, ...).
        let attached_short = arg.len() > 2
            && matches!(arg.as_str().get(0..2), Some("-W") | Some("-H") | Some("-w") | Some("-h") | Some("-r") | Some("-R"));
        let long_takes_value = matches!(
            arg.as_str(),
            "--backend" | "--output-width" | "--output-height" | "--nested-width" | "--nested-height" | "--refresh-hz" | "--ready-fd"
        );
        let takes_value = matches!(arg.as_str(), "-R" | "-W" | "-H" | "-w" | "-h" | "-r") || long_takes_value;
        let disallowed = arg == "--"
            || attached_short
            || takes_value
            || arg.starts_with("--backend=")
            || arg.starts_with("--output-width=")
            || arg.starts_with("--output-height=")
            || arg.starts_with("--nested-width=")
            || arg.starts_with("--nested-height=")
            || arg.starts_with("--refresh-hz=")
            || arg.starts_with("--ready-fd=")
            || arg == "--expose-wayland";
        if disallowed {
            warnings.push(format!("extra_args disallowed flag dropped: {arg}"));
            // Skip the following value token for flags that take one
            // (attached/= forms already carry the value).
            extra_idx += if takes_value && !attached_short && !arg.contains('=') && extra_idx + 1 < cfg.extra_args.len() { 2 } else { 1 };
        } else {
            args.push(arg.clone());
            extra_idx += 1;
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
                return Err("exit-code sentinel required but sentinel_path is None".to_owned());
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

    Ok(GamescopeCommandSpec {
        program: "gamescope".to_string(),
        args,
        env,
        warnings,
        expose_wayland_enabled,
        uses_exit_code_sentinel: sentinel_path.is_some(),
        sentinel_path,
        ready_fd: cfg.ready_fd,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_args_geometry_and_backend_overrides_are_dropped() {
        let cfg = GamescopeLaunchConfig {
            width: 1920,
            height: 1080,
            nested_width: None,
            nested_height: None,
            refresh_hz: None,
            backend: GamescopeBackend::Headless,
            expose_wayland: false,
            ready_fd: None,
            exit_code_sentinel: false,
            sentinel_path: None,
            umu_nested: false,
            hang_timeout_ms: None,
            extra_args: vec!["-W".into(), "9999".into(), "--expose-wayland".into(), "--backend=wayland".into(), "--safe".into()],
            child_program: "child".into(),
            child_args: Vec::new(),
        };
        let spec = build_gamescope_command(&cfg, None).expect("spec");
        assert_eq!(spec.args.iter().filter(|a| *a == "-W").count(), 1);
        assert!(!spec.args.contains(&"9999".to_string()));
        assert!(!spec.args.contains(&"--expose-wayland".to_string()));
        assert!(!spec.args.contains(&"--backend=wayland".to_string()));
        assert!(spec.args.contains(&"--safe".to_string()));
        assert!(spec.warnings.iter().any(|w| w.contains("disallowed")));
    }

    #[test]
    fn sentinel_required_without_path_is_error_and_attached_flags_dropped() {
        let cfg = GamescopeLaunchConfig {
            width: 1920,
            height: 1080,
            nested_width: None,
            nested_height: None,
            refresh_hz: None,
            backend: GamescopeBackend::Headless,
            expose_wayland: false,
            ready_fd: None,
            exit_code_sentinel: true,
            sentinel_path: None,
            umu_nested: false,
            hang_timeout_ms: None,
            extra_args: vec![],
            child_program: "child".into(),
            child_args: Vec::new(),
        };
        assert!(build_gamescope_command(&cfg, None).is_err());
        let cfg2 = GamescopeLaunchConfig {
            sentinel_path: Some(std::path::PathBuf::from("/tmp/sentinel-test")),
            extra_args: vec!["-W9999".into(), "-R3".into(), "--nested-width".into(), "999".into(), "--output-width=800".into(), "--safe".into()],
            ..cfg
        };
        let spec = build_gamescope_command(&cfg2, None).expect("spec");
        assert!(!spec.args.contains(&"9999".to_string()));
        assert!(!spec.args.contains(&"999".to_string()));
        assert!(!spec.args.contains(&"800".to_string()));
        assert!(spec.args.contains(&"--safe".to_string()));
    }
}
