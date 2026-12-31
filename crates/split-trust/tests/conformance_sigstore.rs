// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(feature = "sigstore")]

use sha2::{Digest, Sha256};
use split_trust::{SigstoreTrustPolicy, verify_sigstore_bundle};

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conformance/happy-path-v0.3")
}

/// Positive path: a real Sigstore Bundle v0.3 from
/// `sigstore/sigstore-conformance` (Apache-2.0), signed with the
/// GitHub Actions OIDC issuer against the public-good instance. It verifies
/// offline against the embedded `SIGSTORE_PRODUCTION_TRUSTED_ROOT` (no
/// network, no `tuf`). The signed artifact digest is the SHA-256 of
/// `a.txt` (`a0cfc71271d6e278e57cd332ff957c3f7043fdda354c4cbb190a30d56efa01bf`),
/// matching the `payload_sha256` binding used for `.sgh` archives.
/// This is the only positive cryptographic test; the `trust-policy.json`
/// path is exercised with fail-closed rejection tests.
#[test]
fn conformance_v03_bundle_verifies_offline_with_production_root() {
    let dir = fixture_dir();
    let artifact = std::fs::read(dir.join("a.txt")).expect("fixture artifact");
    let payload_sha256 = hex::encode(Sha256::digest(&artifact));
    assert_eq!(
        payload_sha256,
        "a0cfc71271d6e278e57cd332ff957c3f7043fdda354c4cbb190a30d56efa01bf"
    );
    let bundle = std::fs::read(dir.join("bundle.sigstore.json")).expect("fixture bundle");
    // The conformance bundle uses a different repository than
    // `SplitGames-Handlers`, so the policy is constructed directly
    // (not via parse_trust_policy, which pins the registry repository).
    let policy = SigstoreTrustPolicy {
        schema: "splitgames.trust-policy/v1".to_string(),
        oidc_issuer: "https://token.actions.githubusercontent.com".to_string(),
        san_regex: "^https://github.com/sigstore-conformance/extremely-dangerous-public-oidc-beacon/.github/workflows/extremely-dangerous-oidc-beacon.yml@refs/heads/main$".to_string(),
        instance: "public-good".to_string(),
        require_transparency_log: true,
        require_sct: true,
    };
    let report = verify_sigstore_bundle(&bundle, &payload_sha256, &policy, None)
        .expect("conformance Bundle v0.3 must verify offline");
    assert_eq!(
        report.identity,
        "https://github.com/sigstore-conformance/extremely-dangerous-public-oidc-beacon/.github/workflows/extremely-dangerous-oidc-beacon.yml@refs/heads/main"
    );
    assert_eq!(report.issuer, "https://token.actions.githubusercontent.com");
    assert_eq!(report.payload_sha256, payload_sha256);
    assert!(report.certificate_verified);
    assert!(report.sct_verified);
    assert!(report.tlog_verified);
}

#[test]
fn conformance_v03_bundle_rejects_wrong_digest_and_wrong_san() {
    let dir = fixture_dir();
    let bundle = std::fs::read(dir.join("bundle.sigstore.json")).expect("fixture bundle");
    let policy = SigstoreTrustPolicy {
        schema: "splitgames.trust-policy/v1".to_string(),
        oidc_issuer: "https://token.actions.githubusercontent.com".to_string(),
        san_regex: "^https://github.com/sigstore-conformance/extremely-dangerous-public-oidc-beacon/.github/workflows/extremely-dangerous-oidc-beacon.yml@refs/heads/main$".to_string(),
        instance: "public-good".to_string(),
        require_transparency_log: true,
        require_sct: true,
    };
    let wrong_digest = "0000000000000000000000000000000000000000000000000000000000000000";
    assert!(verify_sigstore_bundle(&bundle, wrong_digest, &policy, None).is_err());
    let wrong_san_policy = SigstoreTrustPolicy {
        san_regex: "^https://github.com/other-repo/.github/workflows/x.yml@refs/heads/main$".to_string(),
        ..policy.clone()
    };
    let artifact = std::fs::read(dir.join("a.txt")).expect("fixture artifact");
    let payload_sha256 = hex::encode(Sha256::digest(&artifact));
    assert!(verify_sigstore_bundle(&bundle, &payload_sha256, &wrong_san_policy, None).is_err());
}
