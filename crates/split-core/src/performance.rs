// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! P3-05 performance plumbing: pure helpers translating a validated
//! `PerformanceSpec` into `gamescope` flags and cgroups v2 weight targets.
//! No process is spawned and no cgroup file is written here except through
//! [`write_cgroup_weights`], which is fail-closed to the single allowed
//! base `/sys/fs/cgroup/splitgames`.

use std::path::{Path, PathBuf};

use split_handler_spec::{FrameGenTool, PerformanceSpec, UpscalerMode};

/// Allowed cgroups v2 base for seat weight files.
///
/// NOTE (0-sudo): on a stock desktop `/sys/fs/cgroup` is `root:root`, so
/// this base is not writable by the unprivileged user. Writing here
/// therefore requires an externally delegated writable cgroup directory
/// (e.g. a user `systemd-run --user --scope` unit or a delegated cgroup
/// subtree) — SplitGames never uses `sudo` and never creates the base.
/// [`write_cgroup_weights`] stays fail-closed: it writes only when the
/// seat directory already exists and writable by the caller.
pub const CGROUP_BASE: &str = "/sys/fs/cgroup/splitgames";

/// Effective `(cpu.weight, io.weight)` for a recipe: split weights win,
/// otherwise the legacy single weight applies to both.
pub fn effective_cgroup_weights(perf: &PerformanceSpec) -> Option<(u32, u32)> {
    let cpu = perf.cgroups_cpu_weight.or(perf.cgroups_weight);
    let io = perf.cgroups_io_weight.or(perf.cgroups_weight);
    match (cpu, io) {
        (Some(c), Some(i)) => Some((c, i)),
        (Some(c), None) => Some((c, c)),
        (None, Some(i)) => Some((i, i)),
        (None, None) => None,
    }
}

/// gamescope performance flags for a validated `PerformanceSpec` (verified
/// against gamescope 3.17.4 `--help`: `-F` filter, `--sharpness` 0..=20,
/// `-m` max-scale, `--prefer-vk-device` PCI id). Returns an error string
/// instead of emitting flags for out-of-range values, so callers fail
/// closed rather than launching with unsafe flags.
pub fn gamescope_performance_args(perf: &PerformanceSpec) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    match perf.default_upscaler {
        UpscalerMode::None => {}
        UpscalerMode::Integer => args.extend(["-S".to_string(), "integer".to_string()]),
        UpscalerMode::Fsr => args.extend(["-F".to_string(), "fsr".to_string()]),
        UpscalerMode::Nis => args.extend(["-F".to_string(), "nis".to_string()]),
        UpscalerMode::Sgsr => args.extend(["-F".to_string(), "sgsr".to_string()]),
    }
    if let Some(sharpness) = perf.sharpness {
        if !sharpness.is_finite() || !(0.0..=20.0).contains(&sharpness) {
            return Err(format!("sharpness {sharpness} out of gamescope range 0..=20"));
        }
        args.extend(["--sharpness".to_string(), sharpness.round().to_string()]);
    }
    if let Some(scale) = perf.render_scale_default {
        if !scale.is_finite() || scale <= 0.0 || scale > 4.0 {
            return Err(format!("render_scale_default {scale} out of range (0, 4]"));
        }
        args.extend(["-m".to_string(), format!("{scale:.2}")]);
    }
    if let Some(device) = &perf.prefer_vk_device {
        let parts: Vec<&str> = device.split(':').collect();
        if parts.len() != 2
            || !parts.iter().all(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(format!("prefer_vk_device {device:?} is not a PCI id like 1002:7300"));
        }
        args.extend(["--prefer-vk-device".to_string(), device.clone()]);
    }
    Ok(args)
}

/// Rendered cgroups v2 weight targets for one seat (pure; no I/O).
pub fn cgroup_weight_targets(
    slug: &str,
    seat: u8,
    perf: &PerformanceSpec,
) -> Option<Vec<(PathBuf, u32)>> {
    let (cpu, io) = effective_cgroup_weights(perf)?;
    let dir = Path::new(CGROUP_BASE).join(slug).join(format!("seat-{seat}"));
    Some(vec![
        (dir.join("cpu.weight"), cpu),
        (dir.join("io.weight"), io),
    ])
}

/// Writes `cpu.weight` / `io.weight` only under the exact allowed base
/// [`CGROUP_BASE`] and only when the seat directory already exists (the
/// caller owns cgroup creation). Any other base, missing directory, or
/// out-of-range weight is rejected — never a silent write elsewhere.
pub fn write_cgroup_weights(
    base: &Path,
    slug: &str,
    seat: u8,
    perf: &PerformanceSpec,
) -> Result<(), String> {
    if base != Path::new(CGROUP_BASE) {
        return Err(format!(
            "refusing to write cgroup weights under {}; only {CGROUP_BASE} is allowed",
            base.display()
        ));
    }
    let (cpu, io) = effective_cgroup_weights(perf)
        .ok_or("no effective cgroup weights configured")?;
    for weight in [cpu, io] {
        if !(1..=10000).contains(&weight) {
            return Err(format!("cgroup weight {weight} out of range 1..=10000"));
        }
    }
    let dir = base.join(slug).join(format!("seat-{seat}"));
    if !dir.is_dir() {
        return Err(format!("cgroup seat directory {} does not exist", dir.display()));
    }
    std::fs::write(dir.join("cpu.weight"), format!("{cpu}\n"))
        .map_err(|e| format!("write cpu.weight: {e}"))?;
    std::fs::write(dir.join("io.weight"), format!("{io}\n"))
        .map_err(|e| format!("write io.weight: {e}"))?;
    Ok(())
}

/// Detects whether `gamescope --help` output advertises a `-F` filter
/// (e.g. `sgsr`). Returns `None` when the help text is unavailable, so
/// callers fail closed instead of guessing a version number.
pub fn gamescope_supports_filter(help_output: Option<&str>, filter: &str) -> Option<bool> {
    let help = help_output?;
    Some(help.to_lowercase().contains(&filter.to_lowercase()))
}

/// Fail-closed variant of [`gamescope_performance_args`]: `sgsr` is only
/// emitted when `gamescope --help` was probed and advertises it. Unknown
/// or absent support rejects the flag instead of breaking the launch
/// with an unknown `-F` value.
pub fn gamescope_performance_args_checked(
    perf: &PerformanceSpec,
    help_output: Option<&str>,
) -> Result<Vec<String>, String> {
    if perf.default_upscaler == UpscalerMode::Sgsr
        && gamescope_supports_filter(help_output, "sgsr") != Some(true)
    {
        return Err(
            "sgsr requested but gamescope --help does not advertise it (unknown or unsupported); refusing to emit -F sgsr"
                .to_string(),
        );
    }
    gamescope_performance_args(perf)
}

/// Pure `systemd-run --user --scope` argument prefix applying the recipe's
/// effective cgroup weights without `sudo` and without spawning anything:
/// `systemd-run --user --scope -p CPUWeight=<N> -p IOWeight=<N> -- <cmd...>`.
/// Returns `None` when no weights are configured; out-of-range weights
/// are rejected (fail-closed).
pub fn systemd_run_scope_args(perf: &PerformanceSpec, command: &[String]) -> Option<Vec<String>> {
    let (cpu, io) = effective_cgroup_weights(perf)?;
    if !(1..=10000).contains(&cpu) || !(1..=10000).contains(&io) {
        return None;
    }
    let mut args = vec![
        "systemd-run".to_string(),
        "--user".to_string(),
        "--scope".to_string(),
        "-p".to_string(),
        format!("CPUWeight={cpu}"),
        "-p".to_string(),
        format!("IOWeight={io}"),
        "--".to_string(),
    ];
    args.extend(command.iter().cloned());
    Some(args)
}

/// Frame-generation toggle summary for a plan: the tool name and pinned
/// version only. No shader / `Lossless.dll` bytes are embedded or injected;
/// the user attests they installed the tool themselves (validated in
/// `split-handler-spec::validate_performance`).
pub fn frame_gen_summary(perf: &PerformanceSpec) -> Option<(String, String)> {
    match perf.frame_gen_tool {
        FrameGenTool::None => None,
        FrameGenTool::LsfgVk => Some(("lsfg-vk".to_string(), "2.1.0".to_string())),
        FrameGenTool::Mako => Some(("mako".to_string(), "5.9.0".to_string())),
    }
    .filter(|(_, pinned)| perf.frame_gen_version.as_deref() == Some(pinned.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perf() -> PerformanceSpec {
        PerformanceSpec::default()
    }

    #[test]
    fn gamescope_args_map_fsr_nis_sgsr_and_prefer_vk() {
        let mut p = perf();
        p.default_upscaler = UpscalerMode::Fsr;
        p.sharpness = Some(10.0);
        p.render_scale_default = Some(1.5);
        p.prefer_vk_device = Some("1002:7300".to_string());
        assert_eq!(
            gamescope_performance_args(&p).unwrap(),
            vec![
                "-F", "fsr", "--sharpness", "10", "-m", "1.50", "--prefer-vk-device", "1002:7300"
            ]
        );
        p.default_upscaler = UpscalerMode::Nis;
        assert!(gamescope_performance_args(&p).unwrap().contains(&"nis".to_string()));
        p.default_upscaler = UpscalerMode::Sgsr;
        assert!(gamescope_performance_args(&p).unwrap().contains(&"sgsr".to_string()));
        p.default_upscaler = UpscalerMode::Integer;
        assert_eq!(
            gamescope_performance_args(&p).unwrap(),
            vec!["-S", "integer", "--sharpness", "10", "-m", "1.50", "--prefer-vk-device", "1002:7300"]
        );
    }

    #[test]
    fn gamescope_args_reject_out_of_range_and_bad_pci() {
        let mut p = perf();
        p.sharpness = Some(21.0);
        assert!(gamescope_performance_args(&p).is_err());
        p.sharpness = Some(10.0);
        p.prefer_vk_device = Some("1002".to_string());
        assert!(gamescope_performance_args(&p).is_err());
        p.prefer_vk_device = Some("zzzz:7300".to_string());
        assert!(gamescope_performance_args(&p).is_err());
        p.prefer_vk_device = None;
        p.render_scale_default = Some(0.0);
        assert!(gamescope_performance_args(&p).is_err());
    }

    #[test]
    fn effective_weights_split_then_legacy() {
        let mut p = perf();
        p.cgroups_weight = Some(200);
        assert_eq!(effective_cgroup_weights(&p), Some((200, 200)));
        p.cgroups_cpu_weight = Some(300);
        assert_eq!(effective_cgroup_weights(&p), Some((300, 200)));
        p.cgroups_io_weight = Some(100);
        assert_eq!(effective_cgroup_weights(&p), Some((300, 100)));
    }

    #[test]
    fn cgroup_targets_and_write_refusal() {
        let mut p = perf();
        p.cgroups_cpu_weight = Some(100);
        p.cgroups_io_weight = Some(50);
        let targets = cgroup_weight_targets("sample-game", 1, &p).unwrap();
        assert_eq!(
            targets,
            vec![
                (PathBuf::from("/sys/fs/cgroup/splitgames/sample-game/seat-1/cpu.weight"), 100),
                (PathBuf::from("/sys/fs/cgroup/splitgames/sample-game/seat-1/io.weight"), 50),
            ]
        );
        assert!(write_cgroup_weights(Path::new("/tmp"), "sample-game", 1, &p).is_err());
        assert!(write_cgroup_weights(Path::new(CGROUP_BASE), "sample-game", 1, &p).is_err());
    }

    #[test]
    fn sgsr_capability_requires_help_advertising_sgsr() {
        let help_with = "-F, --filter upscaler filter (linear, nearest, fsr, nis, pixel, sgsr)";
        assert_eq!(gamescope_supports_filter(Some(help_with), "sgsr"), Some(true));
        let help_without = "-F, --filter upscaler filter (linear, nearest, fsr, nis, pixel)";
        assert_eq!(gamescope_supports_filter(Some(help_without), "sgsr"), Some(false));
        assert_eq!(gamescope_supports_filter(None, "sgsr"), None);
        let mut p = perf();
        p.default_upscaler = UpscalerMode::Sgsr;
        assert!(gamescope_performance_args_checked(&p, Some(help_with)).is_ok());
        assert!(gamescope_performance_args_checked(&p, Some(help_without)).is_err());
        assert!(gamescope_performance_args_checked(&p, None).is_err(), "unknown support must fail closed");
        p.default_upscaler = UpscalerMode::Fsr;
        assert!(gamescope_performance_args_checked(&p, None).is_ok(), "non-sgsr filters are unaffected");
    }

    #[test]
    fn systemd_run_scope_args_uses_user_scope_weights() {
        let mut p = perf();
        p.cgroups_cpu_weight = Some(300);
        p.cgroups_io_weight = Some(100);
        assert_eq!(
            systemd_run_scope_args(&p, &["gamescope".into(), "--".into()]).unwrap(),
            vec!["systemd-run", "--user", "--scope", "-p", "CPUWeight=300", "-p", "IOWeight=100", "--", "gamescope", "--"]
        );
        assert_eq!(systemd_run_scope_args(&perf(), &["x".into()]), None);
        p.cgroups_cpu_weight = Some(0);
        assert_eq!(systemd_run_scope_args(&p, &["x".into()]), None, "out-of-range weight must be rejected");
    }

    #[test]
    fn frame_gen_summary_requires_pinned_version() {
        let mut p = perf();
        p.frame_gen_tool = FrameGenTool::LsfgVk;
        assert_eq!(frame_gen_summary(&p), None);
        p.frame_gen_version = Some("2.1.0".to_string());
        assert_eq!(
            frame_gen_summary(&p),
            Some(("lsfg-vk".to_string(), "2.1.0".to_string()))
        );
        p.frame_gen_tool = FrameGenTool::Mako;
        assert_eq!(frame_gen_summary(&p), None);
        p.frame_gen_version = Some("5.9.0".to_string());
        assert_eq!(
            frame_gen_summary(&p),
            Some(("mako".to_string(), "5.9.0".to_string()))
        );
    }
}
