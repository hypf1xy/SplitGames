// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Sigstore Bundle v0.3 verification for `.sgh` payloads (Handler Rework
//! §6.7 / P3-04, `sigstore` feature only).
//!
//! Backend: `sigstore-verify >= 0.17.0` (pinned to 0.18.0 in the workspace;
//! the GHSA-2j42-fv92-333f / October 2026 Trail of Bits fixes land in
//! 0.17.0 — the May 2026 0.8.0 release is never used). No `tuf` feature:
//! verification is offline against the embedded public-good trusted root or a
//! caller-supplied `TrustedRoot` JSON. Full verification only: transparency
//! log, SCT and certificate chain are always required; the `skip_*_unsafe`
//! policy escapes are never used. The issuer is pinned exactly in
//! `VerificationPolicy` and the `san_regex` from `trust-policy.json` is
//! checked against the SAN of the *verified* certificate.
//!
//! Binding: the bundle signs the `.sgh` `payload_sha256`
//! (`compute_payload_sha256`, excluding `manifest.sig`/`bundle.sigstore.json`),
//! so verification uses the digest API rather than archive bytes.
//! Signing expectation: `cosign sign-blob` under GitHub Actions OIDC
//! (public-good) — SHA-256 message digest, Rekor transparency log and SCT
//! required, never skipped. A caller-supplied `trusted_root_json` (e.g.
//! the embedded staging root) is honoured; the production root is the
//! default and is never fetched over the network in this path.

use sha2::{Digest, Sha256};
use sigstore_verify::trust_root::{SIGSTORE_PRODUCTION_TRUSTED_ROOT, TrustedRoot};
use sigstore_verify::types::{Bundle, Sha256Hash};
use sigstore_verify::{VerificationPolicy, Verifier};

use crate::error::TrustError;
use crate::policy::validate_sha256_hex;
use crate::registry::{RegistryEntry, SigstoreTrustPolicy};
use crate::sgh::{SIGSTORE_BUNDLE_FILE, SghPackOptions, inspect_sgh_bytes};
use crate::signing::TrustPolicy;

const MAX_BUNDLE_BYTES: usize = 1024 * 1024;

/// Report returned only after full Sigstore verification succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigstoreVerificationReport {
    pub identity: String,
    pub issuer: String,
    pub payload_sha256: String,
    pub certificate_verified: bool,
    pub sct_verified: bool,
    pub tlog_verified: bool,
}

/// Verifies a Sigstore Bundle v0.3 against `payload_sha256` under `policy`.
///
/// `trusted_root_json`, when supplied, replaces the embedded public-good
/// trusted root; it must be authenticated by the caller (TUF) out of band.
pub fn verify_sigstore_bundle(
    bundle_bytes: &[u8],
    payload_sha256: &str,
    policy: &SigstoreTrustPolicy,
    trusted_root_json: Option<&[u8]>,
) -> Result<SigstoreVerificationReport, TrustError> {
    validate_sha256_hex("payload_sha256", payload_sha256)
        .map_err(|e| TrustError::SignatureInvalid(e.to_string()))?;
    if bundle_bytes.len() > MAX_BUNDLE_BYTES {
        return Err(TrustError::SignatureInvalid(format!(
            "bundle.sigstore.json exceeds {MAX_BUNDLE_BYTES} byte cap"
        )));
    }
    let bundle_text = std::str::from_utf8(bundle_bytes)
        .map_err(|e| TrustError::SignatureInvalid(format!("bundle.sigstore.json is not UTF-8: {e}")))?;
    let bundle = Bundle::from_json(bundle_text)
        .map_err(|e| TrustError::SignatureInvalid(format!("invalid Sigstore bundle JSON: {e}")))?;
    if bundle.media_type().as_str() != "application/vnd.dev.sigstore.bundle.v0.3+json" {
        return Err(TrustError::SignatureInvalid(format!(
            "Sigstore bundle media type {:?} is not Bundle v0.3",
            bundle.media_type().as_str()
        )));
    }

    let root = match trusted_root_json {
        Some(json) => TrustedRoot::from_json(
            std::str::from_utf8(json)
                .map_err(|e| TrustError::SignatureInvalid(format!("trusted root is not UTF-8: {e}")))?,
        )
        .map_err(|e| TrustError::SignatureInvalid(format!("invalid trusted root JSON: {e}")))?,
        None => TrustedRoot::from_json(SIGSTORE_PRODUCTION_TRUSTED_ROOT)
            .map_err(|e| TrustError::SignatureInvalid(format!("embedded trusted root failed: {e}")))?,
    };
    let digest = Sha256Hash::from_hex(payload_sha256)
        .map_err(|e| TrustError::SignatureInvalid(format!("invalid payload digest: {e}")))?;
    let verifier = Verifier::new(&root)
        .map_err(|e| TrustError::SignatureInvalid(format!("trusted root rejected: {e}")))?;
    // Issuer pinned exactly; SAN checked post-hoc against san_regex below.
    // No skip_tlog_unsafe / skip_sct / skip_certificate_chain, ever.
    let verification_policy = VerificationPolicy::any_identity().require_issuer(&policy.oidc_issuer);
    if !verification_policy.verifies_tlog() {
        return Err(TrustError::SignatureInvalid(
            "verification policy must require transparency-log verification".to_string(),
        ));
    }
    let result = verifier
        .verify(digest, &bundle, &verification_policy)
        .map_err(|e| TrustError::SignatureInvalid(format!("Sigstore verification failed: {e}")))?;

    if !result.certificate_verified() || !result.sct_verified() || !result.tlog_verified() {
        return Err(TrustError::SignatureInvalid(
            "Sigstore verification did not check certificate chain, SCT and transparency log"
                .to_string(),
        ));
    }
    let identity = result
        .identity()
        .ok_or_else(|| TrustError::SignatureInvalid("verified bundle has no SAN identity".to_string()))?
        .as_str()
        .to_string();
    if !policy.san_matches(&identity) {
        return Err(TrustError::SignatureInvalid(format!(
            "verified SAN {identity:?} does not match trust-policy san_regex {:?}",
            policy.san_regex
        )));
    }
    let issuer = result
        .issuer()
        .ok_or_else(|| TrustError::SignatureInvalid("verified bundle has no OIDC issuer".to_string()))?
        .to_string();
    if issuer != policy.oidc_issuer {
        return Err(TrustError::SignatureInvalid(format!(
            "verified issuer {issuer:?} != policy oidc_issuer {:?}",
            policy.oidc_issuer
        )));
    }

    Ok(SigstoreVerificationReport {
        identity,
        issuer,
        payload_sha256: payload_sha256.to_string(),
        certificate_verified: true,
        sct_verified: true,
        tlog_verified: true,
    })
}

/// Verifies a local `.sgh` archive against a registry entry and a
/// `trust-policy.json`: archive/payload/bundle SHA-256 must match the entry,
/// the archive must pass the existing safe `.sgh` inspection, and the embedded
/// `bundle.sigstore.json` must verify (full, offline) against the entry's
/// `payload_sha256`.
///
/// This is a gate, not an install: nothing is extracted or downloaded here.
pub fn verify_registry_entry(
    archive_bytes: &[u8],
    entry: &RegistryEntry,
    policy: &SigstoreTrustPolicy,
    trusted_root_json: Option<&[u8]>,
) -> Result<SigstoreVerificationReport, TrustError> {
    let archive_sha256 = hex::encode(Sha256::digest(archive_bytes));
    if archive_sha256 != entry.archive_sha256 {
        return Err(TrustError::SignatureInvalid(format!(
            "archive SHA-256 {archive_sha256} != registry entry {}",
            entry.archive_sha256
        )));
    }
    // Safe inspection first (traversal/forbidden-binary/Ed25519 policy).
    // Ed25519 `manifest.sig` remains enforced when present; unsigned
    // archives are allowed here because Sigstore is the gate in this path.
    let contents = inspect_sgh_bytes(
        archive_bytes,
        SghPackOptions::default(),
        &TrustPolicy::allow_unsigned(),
    )?;
    if contents.report.payload_sha256 != entry.payload_sha256 {
        return Err(TrustError::SignatureInvalid(format!(
            "payload SHA-256 {} != registry entry {}",
            contents.report.payload_sha256, entry.payload_sha256
        )));
    }
    // Manifest identity must match the registry entry (slug + version),
    // otherwise a correctly-hashed archive for a different game passes.
    let recipe = contents.recipe.as_ref().ok_or_else(|| {
        TrustError::SignatureInvalid("archive has no recipe.toml identity".to_string())
    })?;
    if recipe.meta.slug != entry.slug || recipe.meta.version.to_string() != entry.version {
        return Err(TrustError::SignatureInvalid(format!(
            "manifest identity {} {} != registry entry {} {}",
            recipe.meta.slug,
            recipe.meta.version,
            entry.slug,
            entry.version
        )));
    }
    let bundle_bytes = contents
        .files
        .get(SIGSTORE_BUNDLE_FILE)
        .ok_or_else(|| TrustError::SignatureInvalid(
            "registry entry requires embedded bundle.sigstore.json".to_string(),
        ))?;
    let bundle_sha256 = hex::encode(Sha256::digest(bundle_bytes));
    if bundle_sha256 != entry.bundle_sha256 {
        return Err(TrustError::SignatureInvalid(format!(
            "bundle SHA-256 {bundle_sha256} != registry entry {}",
            entry.bundle_sha256
        )));
    }
    verify_sigstore_bundle(bundle_bytes, &entry.payload_sha256, policy, trusted_root_json)
}
