// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Verification receipt (`receipt.json`) and zero-PII opt-in compatibility report
//! (`compat-report.jsonl`) models and validators (Section 6.10).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use schemars::JsonSchema;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::error::SpecError;
use crate::types::Timestamp;

pub const COMPAT_REPORT_SCHEMA: &str = "1.0";
pub const RECEIPT_SCHEMA: &str = "splitgames.receipt/v1";

static SLUG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9-]{1,62}$").expect("valid slug regex"));
static SHA256_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9a-f]{64}$").expect("valid sha256 regex"));
static PROBE_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{1,47}$").expect("valid probe key regex"));

// PII detectors (Section 6.10 forbidden fields: hostname, username, abs home path,
// IP address, SteamID64, serial number, device UUID).
static IPV4_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^0-9])(?:(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\.){3}(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)(?:$|[^0-9])")
        .expect("valid ipv4 regex")
});
static IPV6_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\b(?:[0-9a-f]{1,4}:){2,7}[0-9a-f]{1,4}\b|(?:[0-9a-f]{1,4}:){1,7}:[0-9a-f]{0,4}|::(?:[0-9a-f]{1,4}:){0,6}[0-9a-f]{1,4}\b)")
        .expect("valid ipv6 regex")
});
static STEAMID64_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b7656119[0-9]{10}\b").expect("valid steamid64 regex"));
static UUID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
        .expect("valid uuid regex")
});
static HOME_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:/home/|/users/|/var/home/|[a-z]:\\users\\|~/|[a-z0-9._-]+@[a-z0-9._-]+)")
        .expect("valid home/user path regex")
});

/// Known probe status values recorded in `receipt.json` and `compat-report.jsonl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProbeStatus {
    Pass,
    Fail,
    Skipped,
    HumanConfirmed,
    NotRun,
}

/// Overall verification run outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportOutcome {
    Pass,
    Fail,
}

/// Coarse GPU vendor classification (zero device/PCI serials or UUIDs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Amd,
    Nvidia,
    Intel,
    Software,
    Unknown,
}

/// Individual probe outcome stored in local `receipt.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeCheckResult {
    pub probe: String,
    pub status: ProbeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Local verification receipt (`receipt.json`, P1-08).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationReceipt {
    pub schema: String,
    pub generated_at: Timestamp,
    pub recipe_slug: String,
    pub recipe_version: Version,
    pub players: u8,
    #[serde(default)]
    pub compat_report_opt_in: bool,
    #[serde(default)]
    pub game_build_sha256: Option<String>,
    #[serde(default)]
    pub proton: Option<String>,
    #[serde(default)]
    pub gamescope: Option<String>,
    #[serde(default)]
    pub kernel: Option<String>,
    pub gpu_vendor: GpuVendor,
    #[serde(default)]
    pub compositor: Option<String>,
    #[serde(default)]
    pub probe_results: Vec<ProbeCheckResult>,
    pub lobby_join: ProbeStatus,
    pub outcome: ReportOutcome,
    #[serde(default)]
    pub failure_stage: Option<String>,
}

/// Opt-in, zero-PII compatibility report line written to `compat-report.jsonl` (Section 6.10).
///
/// Forbidden fields (must never appear in schema or values):
/// `hostname`, username, absolute home path, IP address, SteamID64, serial number, device UUID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompatReportEntry {
    pub schema: String,
    pub recipe_slug: String,
    pub recipe_version: Version,
    #[serde(default)]
    pub game_build_sha256: Option<String>,
    #[serde(default)]
    pub proton: Option<String>,
    #[serde(default)]
    pub gamescope: Option<String>,
    #[serde(default)]
    pub kernel: Option<String>,
    pub gpu_vendor: GpuVendor,
    #[serde(default)]
    pub compositor: Option<String>,
    pub probes: BTreeMap<String, ProbeStatus>,
    pub outcome: ReportOutcome,
    #[serde(default)]
    pub failure_stage: Option<String>,
}

impl VerificationReceipt {
    /// Projects this local receipt into a zero-PII `CompatReportEntry` (Section 6.10).
    pub fn to_compat_report(&self) -> Result<CompatReportEntry, SpecError> {
        let mut probes = BTreeMap::new();
        for res in &self.probe_results {
            probes.insert(res.probe.clone(), res.status);
        }
        probes.insert("lobby_join".to_string(), self.lobby_join);

        let entry = CompatReportEntry {
            schema: COMPAT_REPORT_SCHEMA.to_string(),
            recipe_slug: self.recipe_slug.clone(),
            recipe_version: self.recipe_version.clone(),
            game_build_sha256: self.game_build_sha256.clone(),
            proton: self.proton.as_deref().and_then(sanitize_no_pii_label),
            gamescope: self.gamescope.as_deref().and_then(sanitize_no_pii_label),
            kernel: self.kernel.as_deref().and_then(sanitize_no_pii_label),
            gpu_vendor: self.gpu_vendor,
            compositor: self.compositor.as_deref().and_then(sanitize_no_pii_label),
            probes,
            outcome: self.outcome,
            failure_stage: self
                .failure_stage
                .as_deref()
                .and_then(sanitize_no_pii_label),
        };
        validate_compat_report_entry(&entry)?;
        Ok(entry)
    }
}

/// Checks whether a string contains PII patterns forbidden by Section 6.10.
pub fn contains_forbidden_pii(value: &str) -> Option<&'static str> {
    if HOME_PATH_RE.is_match(value) {
        return Some("home/user path or user@host marker");
    }
    if IPV4_RE.is_match(value) {
        return Some("IPv4 address");
    }
    if IPV6_RE.is_match(value) {
        return Some("IPv6 address");
    }
    if STEAMID64_RE.is_match(value) {
        return Some("SteamID64");
    }
    if UUID_RE.is_match(value) {
        return Some("device UUID");
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("serial") || lower.contains("hostname") {
        return Some("serial/hostname marker");
    }
    None
}

/// Scrubs a label (e.g. Proton directory name or kernel string) so no paths or PII leak.
/// Returns `None` if the value is empty or cannot be sanitized free of PII.
pub fn sanitize_no_pii_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Never pass filesystem paths verbatim; reduce path-like runner inputs to final component.
    let candidate = if trimmed.contains('/') || trimmed.contains('\\') {
        let last = trimmed.rsplit(['/', '\\']).find(|s| !s.is_empty())?;
        last.trim()
    } else {
        trimmed
    };
    if candidate.is_empty() || candidate.len() > 96 {
        return None;
    }
    if contains_forbidden_pii(candidate).is_some() {
        return None;
    }
    Some(candidate.to_string())
}

fn ensure_no_pii_field(field: &str, value: &str) -> Result<(), SpecError> {
    if value.contains('\0') {
        return Err(SpecError::schema(format!(
            "{field} must not contain NUL bytes"
        )));
    }
    if value.starts_with('/') || value.contains("/home/") || value.contains('\\') {
        return Err(SpecError::schema(format!(
            "{field} must not contain filesystem paths (zero-PII policy)"
        )));
    }
    if let Some(kind) = contains_forbidden_pii(value) {
        return Err(SpecError::schema(format!(
            "{field} contains forbidden PII ({kind}): {value:?}"
        )));
    }
    Ok(())
}

/// Success badge label for an opt-in compat report (P3-05): only a `Pass`
/// outcome where **every** probe is `Pass` or `HumanConfirmed` earns the
/// badge. `HumanConfirmed` (e.g. `lobby_join` attested by a human) counts
/// as positive evidence, not a skip. `Fail`, `Skipped` and `NotRun`
/// probes earn none, so a badge never claims success that probes did not
/// establish.
pub fn compat_success_badge(entry: &CompatReportEntry) -> Option<&'static str> {
    if entry.outcome != ReportOutcome::Pass || entry.probes.is_empty() {
        return None;
    }
    if entry
        .probes
        .values()
        .any(|s| !matches!(s, ProbeStatus::Pass | ProbeStatus::HumanConfirmed))
    {
        return None;
    }
    Some("verified")
}

/// Parses and validates a single `compat-report.jsonl` JSON line.
pub fn parse_compat_report_json(input: &str) -> Result<CompatReportEntry, SpecError> {
    let entry: CompatReportEntry =
        serde_json::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_compat_report_entry(&entry)?;
    Ok(entry)
}

/// Parses and validates a `receipt.json` document.
pub fn parse_receipt_json(input: &str) -> Result<VerificationReceipt, SpecError> {
    let receipt: VerificationReceipt =
        serde_json::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_receipt(&receipt)?;
    Ok(receipt)
}

/// Validates Section 6.10 invariants and strict zero-PII guarantees on a `CompatReportEntry`.
pub fn validate_compat_report_entry(entry: &CompatReportEntry) -> Result<(), SpecError> {
    if entry.schema != COMPAT_REPORT_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported compat-report schema {:?}, expected {COMPAT_REPORT_SCHEMA:?}",
                entry.schema
            ),
            format!("set schema = {COMPAT_REPORT_SCHEMA:?}"),
        ));
    }
    if !SLUG_RE.is_match(&entry.recipe_slug) {
        return Err(SpecError::schema(format!(
            "compat-report.recipe_slug {:?} must match ^[a-z0-9][a-z0-9-]{{1,62}}$",
            entry.recipe_slug
        )));
    }
    if let Some(sha) = &entry.game_build_sha256
        && !SHA256_RE.is_match(sha)
    {
        return Err(SpecError::schema(format!(
            "compat-report.game_build_sha256 must be 64 lowercase hex chars, got {sha:?}"
        )));
    }
    for (field, opt) in [
        ("compat-report.proton", entry.proton.as_deref()),
        ("compat-report.gamescope", entry.gamescope.as_deref()),
        ("compat-report.kernel", entry.kernel.as_deref()),
        ("compat-report.compositor", entry.compositor.as_deref()),
        ("compat-report.failure_stage", entry.failure_stage.as_deref()),
    ] {
        if let Some(val) = opt {
            ensure_no_pii_field(field, val)?;
        }
    }
    if entry.probes.is_empty() {
        return Err(SpecError::schema(
            "compat-report.probes must contain at least one probe entry",
        ));
    }
    for k in entry.probes.keys() {
        if !PROBE_KEY_RE.is_match(k) {
            return Err(SpecError::schema(format!(
                "compat-report.probes key {k:?} must be snake_case [a-z][a-z0-9_]{{1,47}}"
            )));
        }
    }
    Ok(())
}

/// Validates a `VerificationReceipt`.
pub fn validate_receipt(receipt: &VerificationReceipt) -> Result<(), SpecError> {
    if receipt.schema != RECEIPT_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported receipt schema {:?}, expected {RECEIPT_SCHEMA:?}",
                receipt.schema
            ),
            format!("set schema = {RECEIPT_SCHEMA:?}"),
        ));
    }
    if !SLUG_RE.is_match(&receipt.recipe_slug) {
        return Err(SpecError::schema(format!(
            "receipt.recipe_slug {:?} must match ^[a-z0-9][a-z0-9-]{{1,62}}$",
            receipt.recipe_slug
        )));
    }
    if receipt.players < 1 || receipt.players > 16 {
        return Err(SpecError::schema(format!(
            "receipt.players ({}) must be in 1..=16",
            receipt.players
        )));
    }
    if let Some(sha) = &receipt.game_build_sha256
        && !SHA256_RE.is_match(sha)
    {
        return Err(SpecError::schema(format!(
            "receipt.game_build_sha256 must be 64 lowercase hex chars, got {sha:?}"
        )));
    }
    for (field, opt) in [
        ("receipt.proton", receipt.proton.as_deref()),
        ("receipt.gamescope", receipt.gamescope.as_deref()),
        ("receipt.kernel", receipt.kernel.as_deref()),
        ("receipt.compositor", receipt.compositor.as_deref()),
        ("receipt.failure_stage", receipt.failure_stage.as_deref()),
    ] {
        if let Some(val) = opt {
            ensure_no_pii_field(field, val)?;
        }
    }
    for res in &receipt.probe_results {
        if !PROBE_KEY_RE.is_match(&res.probe) {
            return Err(SpecError::schema(format!(
                "receipt.probe_results[].probe {:?} must be snake_case",
                res.probe
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn entry(outcome: ReportOutcome, probes: BTreeMap<String, ProbeStatus>) -> CompatReportEntry {
        CompatReportEntry {
            schema: COMPAT_REPORT_SCHEMA.to_string(),
            recipe_slug: "sample-game".to_string(),
            recipe_version: semver::Version::new(1, 0, 0),
            game_build_sha256: None,
            proton: None,
            gamescope: None,
            kernel: None,
            gpu_vendor: GpuVendor::Amd,
            compositor: None,
            probes,
            outcome,
            failure_stage: None,
        }
    }

    #[test]
    fn compat_success_badge_only_for_passing_probes() {
        let mut probes = BTreeMap::new();
        probes.insert("window_visible".to_string(), ProbeStatus::Pass);
        probes.insert("lobby_join".to_string(), ProbeStatus::HumanConfirmed);
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Pass, probes.clone())), Some("verified"));
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Fail, probes.clone())), None);
        probes.insert("pad_events".to_string(), ProbeStatus::Fail);
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Pass, probes.clone())), None);
        // Skipped / NotRun must never earn a badge, even with a Pass outcome.
        let mut skipped = BTreeMap::new();
        skipped.insert("window_visible".to_string(), ProbeStatus::Pass);
        skipped.insert("pad_events".to_string(), ProbeStatus::Skipped);
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Pass, skipped)), None);
        let mut not_run = BTreeMap::new();
        not_run.insert("window_visible".to_string(), ProbeStatus::Pass);
        not_run.insert("pad_events".to_string(), ProbeStatus::NotRun);
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Pass, not_run)), None);
        // HumanConfirmed alone (no Pass probes) is positive evidence.
        let mut human_only = BTreeMap::new();
        human_only.insert("lobby_join".to_string(), ProbeStatus::HumanConfirmed);
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Pass, human_only.clone())), Some("verified"));
        assert_eq!(compat_success_badge(&entry(ReportOutcome::Fail, human_only)), None);
    }
}

