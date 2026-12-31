// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(feature = "sigstore")]

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use split_trust::{
    RegistryEntry, parse_trust_policy, verify_registry_entry,
};

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/github-v0.1.0")
}

fn build_archive() -> (Vec<u8>, String, String, String) {
    let dir = fixture_dir();
    let sample = dir.join("handlers/sample-game");
    let mut files = BTreeMap::new();
    for name in ["README.md", "recipe.toml", "schema.lock"] {
        files.insert(name.to_string(), std::fs::read(sample.join(name)).expect("fixture file"));
    }
    let payload = split_trust::compute_payload_sha256(&files);
    assert_eq!(
        payload,
        "26bc7b2236b25cbf43ea10f8465c5a794491ae646500aa006353cc0ad2194862",
        "canonical payload digest must match the signed bundle"
    );
    let bundle = std::fs::read(dir.join("bundle.sigstore.json")).expect("fixture bundle");
    files.insert("bundle.sigstore.json".to_string(), bundle.clone());
    let archive = split_trust::pack_sgh_bytes(&files, split_trust::SghPackOptions::default())
        .expect("pack .sgh with real bundle");
    let archive_sha256 = hex::encode(Sha256::digest(&archive));
    let bundle_sha256 = hex::encode(Sha256::digest(&bundle));
    (archive, payload, archive_sha256, bundle_sha256)
}

fn entry_for(archive_sha256: &str, payload: &str, bundle_sha256: &str) -> RegistryEntry {
    RegistryEntry {
        slug: "sample-game".to_string(),
        version: "1.0.0".to_string(),
        url: "https://github.com/hypf1xy/SplitGames-Handlers/releases/download/v0.1.0/sample-game-1.0.0.sgh".to_string(),
        archive_sha256: archive_sha256.to_string(),
        payload_sha256: payload.to_string(),
        bundle_sha256: bundle_sha256.to_string(),
    }
}

/// Positive path with a real GitHub Actions OIDC bundle (tag v0.1.0,
/// `hypf1xy/SplitGames-Handlers`): the full `verify_registry_entry` gate
/// succeeds offline against the embedded production trusted root.
#[test]
fn github_actions_bundle_verifies_registry_entry_offline() {
    let dir = fixture_dir();
    let policy = parse_trust_policy(
        std::fs::read(dir.join("trust-policy.json")).expect("fixture policy").as_slice(),
    )
    .expect("published trust-policy.json must parse");
    let (archive, payload, archive_sha256, bundle_sha256) = build_archive();
    let entry = entry_for(&archive_sha256, &payload, &bundle_sha256);
    let report = verify_registry_entry(&archive, &entry, &policy, None)
        .expect("real GitHub OIDC Bundle v0.3 must verify offline");
    assert_eq!(
        report.identity,
        "https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/sign.yml@refs/tags/v0.1.0"
    );
    assert_eq!(report.issuer, "https://token.actions.githubusercontent.com");
    assert_eq!(report.payload_sha256, payload);
    assert!(report.certificate_verified);
    assert!(report.sct_verified);
    assert!(report.tlog_verified);
}

#[test]
fn github_actions_bundle_rejects_wrong_workflow_san() {
    let dir = fixture_dir();
    let mut policy = parse_trust_policy(
        std::fs::read(dir.join("trust-policy.json")).expect("fixture policy").as_slice(),
    )
    .expect("published trust-policy.json must parse");
    policy.san_regex =
        "^https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/other.yml@refs/tags/v[0-9]+\\.[0-9]+\\.[0-9]+$"
            .to_string();
    let (archive, payload, archive_sha256, bundle_sha256) = build_archive();
    let entry = entry_for(&archive_sha256, &payload, &bundle_sha256);
    assert!(verify_registry_entry(&archive, &entry, &policy, None).is_err());
}
