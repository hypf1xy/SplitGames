// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Canonical CLI error codes defined in Section 6.11 of Handler Rework spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ErrorCode {
    #[serde(rename = "OK")]
    Ok = 0,
    #[serde(rename = "E_SCHEMA_INVALID")]
    SchemaInvalid = 10,
    #[serde(rename = "E_BUILD_MISMATCH")]
    BuildMismatch = 11,
    #[serde(rename = "E_TEMPLATE_INVALID")]
    TemplateInvalid = 12,
    #[serde(rename = "E_AOB_MISMATCH")]
    AobMismatch = 13,
    #[serde(rename = "E_PLAN_DRIFT")]
    PlanDrift = 14,
    #[serde(rename = "E_CAPABILITY_DENIED")]
    CapabilityDenied = 20,
    #[serde(rename = "E_CAPABILITY_ESCALATION")]
    CapabilityEscalation = 21,
    #[serde(rename = "E_MIXIN_CONFLICT")]
    MixinConflict = 22,
    #[serde(rename = "E_SIGNATURE_INVALID")]
    SignatureInvalid = 30,
    #[serde(rename = "E_FORBIDDEN_BINARY")]
    ForbiddenBinary = 31,
    #[serde(rename = "E_VFS_FAILED")]
    VfsFailed = 40,
    #[serde(rename = "E_NETNS_FAILED")]
    NetnsFailed = 41,
    #[serde(rename = "E_READY_TIMEOUT")]
    ReadyTimeout = 50,
    #[serde(rename = "E_PROBE_FAILED")]
    ProbeFailed = 51,
    #[serde(rename = "E_DEPENDENCY_MISSING")]
    DependencyMissing = 60,
    #[serde(rename = "E_IO_FAILED")]
    IoFailed = 61,
    #[serde(rename = "E_SEAT_CRASHED")]
    SeatCrashed = 62,
    #[serde(rename = "E_INVALID_TRANSITION")]
    InvalidTransition = 63,
    #[serde(rename = "E_INTERRUPTED")]
    Interrupted = 64,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::SchemaInvalid => "E_SCHEMA_INVALID",
            Self::BuildMismatch => "E_BUILD_MISMATCH",
            Self::TemplateInvalid => "E_TEMPLATE_INVALID",
            Self::AobMismatch => "E_AOB_MISMATCH",
            Self::PlanDrift => "E_PLAN_DRIFT",
            Self::CapabilityDenied => "E_CAPABILITY_DENIED",
            Self::CapabilityEscalation => "E_CAPABILITY_ESCALATION",
            Self::MixinConflict => "E_MIXIN_CONFLICT",
            Self::SignatureInvalid => "E_SIGNATURE_INVALID",
            Self::ForbiddenBinary => "E_FORBIDDEN_BINARY",
            Self::VfsFailed => "E_VFS_FAILED",
            Self::NetnsFailed => "E_NETNS_FAILED",
            Self::ReadyTimeout => "E_READY_TIMEOUT",
            Self::ProbeFailed => "E_PROBE_FAILED",
            Self::DependencyMissing => "E_DEPENDENCY_MISSING",
            Self::IoFailed => "E_IO_FAILED",
            Self::SeatCrashed => "E_SEAT_CRASHED",
            Self::InvalidTransition => "E_INVALID_TRANSITION",
            Self::Interrupted => "E_INTERRUPTED",
        }
    }

    pub const fn exit_code(self) -> u8 {
        self as u8
    }
}

/// Structured `--json` error envelope (Section 6.11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliErrorEnvelope {
    pub schema: String,
    pub code: ErrorCode,
    pub exit_code: u8,
    pub stage: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl CliErrorEnvelope {
    pub const SCHEMA: &'static str = "splitgames.cli-error/v1";

    pub fn from_spec_error(stage: impl Into<String>, err: &SpecError) -> Self {
        let code = err.code();
        Self {
            schema: Self::SCHEMA.to_string(),
            code,
            exit_code: code.exit_code(),
            stage: stage.into(),
            message: err.to_string(),
            suggestion: err.suggestion().map(str::to_string),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SpecError {
    #[error("{code}: {message}", code = .code.as_str())]
    Validation {
        code: ErrorCode,
        message: String,
        suggestion: Option<String>,
    },
    #[error("E_SCHEMA_INVALID: parse error: {message}")]
    Parse {
        message: String,
        suggestion: Option<String>,
    },
    #[error("E_SCHEMA_INVALID: serialization error: {0}")]
    Serialize(String),
}

impl SpecError {
    pub fn schema(message: impl Into<String>) -> Self {
        Self::Validation {
            code: ErrorCode::SchemaInvalid,
            message: message.into(),
            suggestion: None,
        }
    }

    pub fn schema_with_suggestion(
        message: impl Into<String>,
        suggestion: impl Into<String>,
    ) -> Self {
        Self::Validation {
            code: ErrorCode::SchemaInvalid,
            message: message.into(),
            suggestion: Some(suggestion.into()),
        }
    }

    pub fn template(message: impl Into<String>, suggestion: Option<String>) -> Self {
        Self::Validation {
            code: ErrorCode::TemplateInvalid,
            message: message.into(),
            suggestion,
        }
    }

    pub fn capability_denied(message: impl Into<String>) -> Self {
        Self::Validation {
            code: ErrorCode::CapabilityDenied,
            message: message.into(),
            suggestion: None,
        }
    }

    pub fn capability_escalation(
        message: impl Into<String>,
        suggestion: impl Into<String>,
    ) -> Self {
        Self::Validation {
            code: ErrorCode::CapabilityEscalation,
            message: message.into(),
            suggestion: Some(suggestion.into()),
        }
    }

    pub fn mixin_conflict(message: impl Into<String>) -> Self {
        Self::Validation {
            code: ErrorCode::MixinConflict,
            message: message.into(),
            suggestion: None,
        }
    }

    pub fn parse_enriched(raw: &str) -> Self {
        let (message, suggestion) = enrich_unknown_field_message(raw);
        Self::Parse {
            message,
            suggestion,
        }
    }

    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Validation { code, .. } => *code,
            Self::Parse { .. } | Self::Serialize(_) => ErrorCode::SchemaInvalid,
        }
    }

    pub fn suggestion(&self) -> Option<&str> {
        match self {
            Self::Validation { suggestion, .. } | Self::Parse { suggestion, .. } => {
                suggestion.as_deref()
            }
            Self::Serialize(_) => None,
        }
    }
}

/// Computes the Levenshtein edit distance between two Unicode strings.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() {
        return bc.len();
    }
    if bc.is_empty() {
        return ac.len();
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut cur = vec![0usize; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bc.len()]
}

/// Finds the closest candidate string within a proportional edit-distance bound.
pub fn suggest_closest<'a>(
    needle: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let max_dist = (needle.chars().count() / 2).clamp(2, 4);
    candidates
        .into_iter()
        .map(|c| (levenshtein(needle, c), c))
        .filter(|(d, _)| *d <= max_dist)
        .min_by_key(|(d, c)| (*d, *c))
        .map(|(_, c)| c)
}

/// Extracts `unknown field` and `expected` candidates from serde errors to add a hint.
pub fn enrich_unknown_field_message(raw: &str) -> (String, Option<String>) {
    let marker = "unknown field `";
    let Some(start) = raw.find(marker) else {
        return (raw.to_string(), None);
    };
    let rest = &raw[start + marker.len()..];
    let Some(end_field) = rest.find('`') else {
        return (raw.to_string(), None);
    };
    let unknown = &rest[..end_field];
    let after = &rest[end_field + 1..];

    let mut candidates = Vec::new();
    let mut cursor = after;
    while let Some(open) = cursor.find('`') {
        let tail = &cursor[open + 1..];
        let Some(close) = tail.find('`') else {
            break;
        };
        candidates.push(&tail[..close]);
        cursor = &tail[close + 1..];
        // Stop collecting if serde moved on to a different sentence/clause (e.g. line info).
        if cursor.starts_with('\n') {
            break;
        }
    }

    if let Some(best) = suggest_closest(unknown, candidates) {
        let suggestion = format!("did you mean `{best}`?");
        let enriched = format!("{raw} ({suggestion})");
        (enriched, Some(suggestion))
    } else {
        (raw.to_string(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levenshtein_and_suggestion_work() {
        assert_eq!(levenshtein("players", "playrs"), 1);
        assert_eq!(levenshtein("slug", "slug"), 0);
        assert_eq!(
            suggest_closest("playrs", ["seat", "players", "tile.w"]),
            Some("players")
        );
        assert_eq!(suggest_closest("zzzzzzzz", ["a", "b"]), None);
    }

    #[test]
    fn enrich_unknown_field_adds_hint() {
        let raw = "unknown field `slgu`, expected one of `slug`, `name`, `version`";
        let (msg, sug) = enrich_unknown_field_message(raw);
        assert_eq!(sug.as_deref(), Some("did you mean `slug`?"));
        assert!(msg.contains("did you mean `slug`?"), "got: {msg}");
    }
}
