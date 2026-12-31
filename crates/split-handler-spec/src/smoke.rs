// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless QA contract (`qa/smoke.toml`, Handler Rework §6.10 / P3-03).
//!
//! `exit_code_sentinel` is fail-closed: a headless smoke run without the
//! sentinel cannot distinguish a real child exit code from gamescope 3.17.0
//! always exiting 0 (#2540) or masking a 139 segfault, so it is rejected.

use serde::Deserialize;

use crate::error::SpecError;

/// Schema version expected in `qa/smoke.toml`.
pub const SMOKE_SCHEMA: &str = "1.0";

/// Only backend supported by the headless QA contract.
pub const SMOKE_BACKEND_HEADLESS: &str = "gamescope-headless";

/// Assertions evaluated by a headless smoke run.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmokeAssertions {
    pub all_windows_mapped: bool,
    pub no_crash_exit: bool,
    pub original_game_dir_untouched: bool,
    pub expected_ports_udp: Vec<u16>,
    pub min_nonzero_frame_variance: f64,
}

/// Headless QA contract parsed from `qa/smoke.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmokeConfig {
    pub schema: String,
    pub seats: u8,
    pub backend: String,
    pub timeout_sec: u32,
    pub exit_code_sentinel: bool,
    pub assertions: SmokeAssertions,
}

/// Parses and validates a `qa/smoke.toml` document.
pub fn parse_smoke_toml(input: &str) -> Result<SmokeConfig, SpecError> {
    let cfg: SmokeConfig =
        toml::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_smoke_config(&cfg)?;
    Ok(cfg)
}

pub fn validate_smoke_config(cfg: &SmokeConfig) -> Result<(), SpecError> {
    if cfg.schema != SMOKE_SCHEMA {
        return Err(SpecError::schema(format!(
            "qa/smoke.toml schema must be {SMOKE_SCHEMA:?}, got {:?}",
            cfg.schema
        )));
    }
    if !(1..=4).contains(&cfg.seats) {
        return Err(SpecError::schema(format!(
            "qa/smoke.toml seats must be in 1..=4, got {}",
            cfg.seats
        )));
    }
    if cfg.backend != SMOKE_BACKEND_HEADLESS {
        return Err(SpecError::schema(format!(
            "qa/smoke.toml backend must be {SMOKE_BACKEND_HEADLESS:?}, got {:?}",
            cfg.backend
        )));
    }
    if !(1..=600).contains(&cfg.timeout_sec) {
        return Err(SpecError::schema(format!(
            "qa/smoke.toml timeout_sec must be in 1..=600, got {}",
            cfg.timeout_sec
        )));
    }
    if !cfg.exit_code_sentinel {
        return Err(SpecError::schema_with_suggestion(
            "qa/smoke.toml exit_code_sentinel must be true for gamescope-headless (#2540)",
            "Set exit_code_sentinel = true so the real child exit code is recorded.",
        ));
    }
    let a = &cfg.assertions;
    if !a.all_windows_mapped || !a.no_crash_exit || !a.original_game_dir_untouched {
        return Err(SpecError::schema(
            "qa/smoke.toml assertions all_windows_mapped, no_crash_exit and original_game_dir_untouched must all be true",
        ));
    }
    if a.expected_ports_udp.is_empty() {
        return Err(SpecError::schema(
            "qa/smoke.toml assertions.expected_ports_udp must be non-empty",
        ));
    }
    if !(a.min_nonzero_frame_variance > 0.0 && a.min_nonzero_frame_variance <= 1.0) {
        return Err(SpecError::schema(format!(
            "qa/smoke.toml assertions.min_nonzero_frame_variance must be in (0, 1], got {}",
            a.min_nonzero_frame_variance
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
schema = "1.0"
seats = 2
backend = "gamescope-headless"
timeout_sec = 90
exit_code_sentinel = true

[assertions]
all_windows_mapped = true
no_crash_exit = true
original_game_dir_untouched = true
expected_ports_udp = [47584]
min_nonzero_frame_variance = 0.01
"#;

    #[test]
    fn valid_smoke_config_parses() {
        let cfg = parse_smoke_toml(VALID).expect("valid smoke config");
        assert_eq!(cfg.seats, 2);
        assert!(cfg.exit_code_sentinel);
        assert_eq!(cfg.assertions.expected_ports_udp, vec![47584]);
    }

    #[test]
    fn sentinel_disabled_is_rejected() {
        let bad = VALID.replace("exit_code_sentinel = true", "exit_code_sentinel = false");
        assert!(parse_smoke_toml(&bad).is_err());
    }

    #[test]
    fn unknown_field_and_wrong_backend_rejected() {
        assert!(parse_smoke_toml(&VALID.replace("seats = 2", "seats = 2\nextra = true")).is_err());
        let bad = VALID.replace("gamescope-headless", "wayland");
        assert!(parse_smoke_toml(&bad).is_err());
    }

    #[test]
    fn seats_and_timeout_bounds_rejected() {
        assert!(parse_smoke_toml(&VALID.replace("seats = 2", "seats = 5")).is_err());
        assert!(parse_smoke_toml(&VALID.replace("timeout_sec = 90", "timeout_sec = 0")).is_err());
    }

    #[test]
    fn false_assertions_rejected() {
        let bad = VALID.replace("no_crash_exit = true", "no_crash_exit = false");
        assert!(parse_smoke_toml(&bad).is_err());
    }
}
