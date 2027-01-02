// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Federated signed registry contracts (Handler Rework §6.7 / §7 P3-04).
//!
//! - `trust-policy.json` (`splitgames.trust-policy/v1`): locks the expected
//!   GitHub OIDC issuer and an anchored `san_regex` for Sigstore Bundle v0.3.
//! - Static `index.json` (`splitgames.registry/v1`): HTTPS-only `.sgh`
//!   entries pinning `archive_sha256`, `payload_sha256` (see `sgh.rs`) and
//!   `bundle_sha256` (SHA-256 of the extracted `bundle.sigstore.json`).
//!
//! Both formats are fail-closed: `#[serde(deny_unknown_fields)]`,
//! `additionalProperties: false` in generated schemas, and full validation
//! on parse. Cryptographic verification itself lives in `sigstore.rs`
//! behind the `sigstore` feature.
//!
//! Anti-rollback boundary: parsing a single `index.json` snapshot does not
//! enforce monotonic `generated_at` or version pinning — that is the
//! caller's responsibility (pinned index + `trust-policy.json` + digest
//! pins). `verify_registry_entry` checks digest equality and full
//! cryptographic verification, not index freshness.

use std::collections::BTreeSet;

use regex::Regex;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use split_handler_spec::Timestamp;

use crate::error::TrustError;
use crate::policy::validate_sha256_hex;
use crate::sgh::{SIGSTORE_BUNDLE_FILE, SghPackOptions, inspect_sgh_bytes};
use crate::signing::TrustPolicy;

pub const TRUST_POLICY_SCHEMA: &str = "splitgames.trust-policy/v1";
pub const REGISTRY_INDEX_SCHEMA: &str = "splitgames.registry/v1";
/// The only OIDC issuer accepted by the public-good profile in P3-04.
pub const GITHUB_OIDC_ISSUER: &str = "https://token.actions.githubusercontent.com";
pub const SIGSTORE_INSTANCE_PUBLIC_GOOD: &str = "public-good";

/// `trust-policy.json` locking Sigstore identity expectations (§6.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SigstoreTrustPolicy {
    pub schema: String,
    pub oidc_issuer: String,
    pub san_regex: String,
    pub instance: String,
    pub require_transparency_log: bool,
    pub require_sct: bool,
}

impl SigstoreTrustPolicy {
    pub fn parse_json(bytes: &[u8]) -> Result<Self, TrustError> {
        let policy: Self = serde_json::from_slice(bytes)
            .map_err(|e| TrustError::Schema(format!("invalid trust-policy.json: {e}")))?;
        policy.validate()?;
        Ok(policy)
    }

    pub fn validate(&self) -> Result<(), TrustError> {
        if self.schema != TRUST_POLICY_SCHEMA {
            return Err(TrustError::Schema(format!(
                "unsupported trust-policy schema {:?}, expected {TRUST_POLICY_SCHEMA:?}",
                self.schema
            )));
        }
        if self.oidc_issuer != GITHUB_OIDC_ISSUER {
            return Err(TrustError::Schema(format!(
                "trust-policy oidc_issuer must be exactly {GITHUB_OIDC_ISSUER:?} (public-good GitHub OIDC), got {:?}",
                self.oidc_issuer
            )));
        }
        if self.instance != SIGSTORE_INSTANCE_PUBLIC_GOOD {
            return Err(TrustError::Schema(format!(
                "trust-policy instance must be {SIGSTORE_INSTANCE_PUBLIC_GOOD:?}, got {:?}",
                self.instance
            )));
        }
        if !self.require_transparency_log || !self.require_sct {
            return Err(TrustError::Schema(
                "trust-policy must require both transparency-log and SCT verification".to_string(),
            ));
        }
        let compiled = anchored_san_regex(&self.san_regex).map_err(|e| {
            TrustError::Schema(format!("invalid trust-policy san_regex {:?}: {e}", self.san_regex))
        })?;
        if compiled.is_match("") {
            return Err(TrustError::Schema(
                "trust-policy san_regex must not match the empty string".to_string(),
            ));
        }
        Ok(())
    }

    /// Whether a verified certificate SAN matches this policy's `san_regex`.
    ///
    /// This is a post-check on the SAN returned by cryptographic verification;
    /// `sigstore-verify` itself only supports exact identity matching, so the
    /// issuer is pinned exactly there and the SAN pattern is applied here.
    ///
    /// Matching is a **full-string** match: the pattern is wrapped as
    /// `\A(?:…)\z` (a leading `^` / trailing `$` is stripped first) and the
    /// match range must be exactly `(0, san.len())`, so a pattern that only
    /// matches a substring never passes.
    pub fn san_matches(&self, san: &str) -> bool {
        anchored_san_regex(&self.san_regex).is_ok_and(|re| {
            re.find(san).is_some_and(|m| m.start() == 0 && m.end() == san.len())
        })
    }
}

/// One entry in a static registry `index.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegistryEntry {
    pub slug: String,
    pub version: String,
    pub url: String,
    pub archive_sha256: String,
    pub payload_sha256: String,
    pub bundle_sha256: String,
}

impl RegistryEntry {
    fn validate(&self) -> Result<(), TrustError> {
        if !valid_registry_slug(&self.slug) {
            return Err(TrustError::Schema(format!(
                "registry entry has invalid slug {:?}",
                self.slug
            )));
        }
        if self.version.is_empty()
            || self.version.len() > 64
            || self.version.chars().any(|c| c.is_whitespace())
        {
            return Err(TrustError::Schema(format!(
                "registry entry {:?} has invalid version {:?}",
                self.slug, self.version
            )));
        }
        let parsed = url::Url::parse(&self.url).ok();
        if parsed.is_none()
            || parsed.as_ref().map(|u| u.scheme() != "https").unwrap_or(true)
            || parsed.as_ref().map(|u| u.host().is_none()).unwrap_or(true)
            || parsed.as_ref().map(|u| u.username() != "").unwrap_or(true)
            || parsed.as_ref().map(|u| u.password().is_some()).unwrap_or(true)
            || parsed.as_ref().map(|u| !u.path().to_ascii_lowercase().ends_with(".sgh")).unwrap_or(true)
        {
            return Err(TrustError::Schema(format!(
                "registry entry {:?} url must be a parsed https:// URL without userinfo ending in .sgh: {:?}",
                self.slug, self.url
            )));
        }
        for (field, digest) in [
            ("archive_sha256", &self.archive_sha256),
            ("payload_sha256", &self.payload_sha256),
            ("bundle_sha256", &self.bundle_sha256),
        ] {
            validate_sha256_hex(&format!("registry.{field}"), digest)?;
        }
        Ok(())
    }
}

/// Static registry `index.json` (`splitgames.registry/v1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegistryIndex {
    pub schema: String,
    pub generated_at: Timestamp,
    pub entries: Vec<RegistryEntry>,
}

impl RegistryIndex {
    pub fn parse_json(bytes: &[u8]) -> Result<Self, TrustError> {
        let index: Self = serde_json::from_slice(bytes)
            .map_err(|e| TrustError::Schema(format!("invalid index.json: {e}")))?;
        index.validate()?;
        Ok(index)
    }

    pub fn validate(&self) -> Result<(), TrustError> {
        if self.schema != REGISTRY_INDEX_SCHEMA {
            return Err(TrustError::Schema(format!(
                "unsupported index schema {:?}, expected {REGISTRY_INDEX_SCHEMA:?}",
                self.schema
            )));
        }
        if self.entries.is_empty() {
            return Err(TrustError::Schema("registry index must contain at least one entry".to_string()));
        }
        let mut seen_keys = BTreeSet::new();
        let mut seen_archive = BTreeSet::new();
        let mut seen_payload = BTreeSet::new();
        for entry in &self.entries {
            entry.validate()?;
            let key = (entry.slug.clone(), entry.version.clone());
            if !seen_keys.insert(key) {
                return Err(TrustError::Schema(format!(
                    "duplicate registry entry for {}@{}",
                    entry.slug, entry.version
                )));
            }
            if !seen_archive.insert(entry.archive_sha256.clone()) {
                return Err(TrustError::Schema(format!(
                    "duplicate archive_sha256 in registry index: {}",
                    entry.archive_sha256
                )));
            }
            if !seen_payload.insert(entry.payload_sha256.clone()) {
                return Err(TrustError::Schema(format!(
                    "duplicate payload_sha256 in registry index: {}",
                    entry.payload_sha256
                )));
            }
        }
        Ok(())
    }

    pub fn lookup(&self, slug: &str, version: &str) -> Option<&RegistryEntry> {
        self.entries
            .iter()
            .find(|e| e.slug == slug && e.version == version)
    }
}

/// Compiles `pattern` as a full-string match: strips one leading `^` and one
/// trailing `$` (if present) and wraps the remainder in `\A(?:…)\z`.
/// The outer `\A`/`\z` plus the exact `(0, len)` range check in `san_matches`
/// still require the whole SAN even when an inner `(?m)` makes `^`/`$`
/// line-relative.
fn anchored_san_regex(pattern: &str) -> Result<Regex, regex::Error> {
    let inner = pattern.strip_prefix('^').unwrap_or(pattern);
    let inner = inner.strip_suffix('$').unwrap_or(inner);
    Regex::new(&format!(r"\A(?:{inner})\z"))
}

fn valid_registry_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 128
        && !slug.starts_with('.')
        && !slug.starts_with('-')
        && !slug.contains("..")
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Generates a deterministic JSON Schema Draft 2020-12 document for `T`.
fn generate_schema_json<T: JsonSchema>() -> Result<String, TrustError> {
    let settings = SchemaSettings::draft2020_12();
    let generator = settings.into_generator();
    let schema = generator.into_root_schema_for::<T>();
    let mut rendered = serde_json::to_string_pretty(&schema)
        .map_err(|e| TrustError::Schema(format!("serialize schema: {e}")))?;
    rendered.push('\n');
    Ok(rendered)
}

pub fn trust_policy_v1_schema_json() -> Result<String, TrustError> {
    generate_schema_json::<SigstoreTrustPolicy>()
}

pub fn registry_index_v1_schema_json() -> Result<String, TrustError> {
    generate_schema_json::<RegistryIndex>()
}

/// Parse and validate a `trust-policy.json` document.
pub fn parse_trust_policy(bytes: &[u8]) -> Result<SigstoreTrustPolicy, TrustError> {
    SigstoreTrustPolicy::parse_json(bytes)
}

/// Parse and validate a static registry `index.json` document.
pub fn parse_registry_index(bytes: &[u8]) -> Result<RegistryIndex, TrustError> {
    RegistryIndex::parse_json(bytes)
}

/// Generate the `trust-policy.json` JSON Schema (Draft 2020-12).
pub fn generate_trust_policy_schema() -> Result<String, TrustError> {
    trust_policy_v1_schema_json()
}

/// Generate the `index.json` JSON Schema (Draft 2020-12).
pub fn generate_registry_index_schema() -> Result<String, TrustError> {
    registry_index_v1_schema_json()
}

/// Builds one registry entry from a local `.sgh` archive.
///
/// The archive is first passed through the same safe inspection used by
/// `verify_registry_entry` (traversal, forbidden-binary, size caps), then
/// `archive_sha256` (archive bytes), `payload_sha256` (canonical payload,
/// excluding `manifest.sig`/`bundle.sigstore.json`) and `bundle_sha256`
/// (embedded `bundle.sigstore.json` bytes) are computed and the entry is
/// validated. This does **not** cryptographically verify the embedded
/// Sigstore bundle — that is the `sigstore`-feature `verify_registry_entry`
/// gate; publishing must sign the payload externally (e.g. `cosign sign-blob`)
/// before calling this. Fails closed when the archive has no embedded bundle.
pub fn registry_entry_from_archive(
    slug: &str,
    version: &str,
    url: &str,
    archive_bytes: &[u8],
) -> Result<RegistryEntry, TrustError> {
    let contents = inspect_sgh_bytes(
        archive_bytes,
        SghPackOptions::default(),
        &TrustPolicy::allow_unsigned(),
    )?;
    let bundle_bytes = contents.files.get(SIGSTORE_BUNDLE_FILE).ok_or_else(|| {
        TrustError::SignatureInvalid(
            "registry entry requires embedded bundle.sigstore.json".to_string(),
        )
    })?;
    let entry = RegistryEntry {
        slug: slug.to_string(),
        version: version.to_string(),
        url: url.to_string(),
        archive_sha256: hex::encode(Sha256::digest(archive_bytes)),
        payload_sha256: contents.report.payload_sha256,
        bundle_sha256: hex::encode(Sha256::digest(bundle_bytes)),
    };
    entry.validate()?;
    Ok(entry)
}

/// Builds a validated `RegistryIndex` from entries (non-empty, no
/// duplicate slug/version or digest pins).
pub fn build_registry_index(
    generated_at: Timestamp,
    entries: Vec<RegistryEntry>,
) -> Result<RegistryIndex, TrustError> {
    let index = RegistryIndex {
        schema: REGISTRY_INDEX_SCHEMA.to_string(),
        generated_at,
        entries,
    };
    index.validate()?;
    Ok(index)
}

/// Serializes a registry index as pretty JSON (with trailing newline).
/// The output is re-parsed and re-validated before returning, so a
/// caller can publish the bytes without a separate parse step.
pub fn serialize_registry_index(index: &RegistryIndex) -> Result<String, TrustError> {
    index.validate()?;
    let mut rendered = serde_json::to_string_pretty(index)
        .map_err(|e| TrustError::Schema(format!("serialize index.json: {e}")))?;
    rendered.push('\n');
    RegistryIndex::parse_json(rendered.as_bytes())?;
    Ok(rendered)
}
