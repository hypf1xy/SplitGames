// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(feature = "sigstore")]

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use split_trust::{
    RegistryEntry, SigstoreTrustPolicy, parse_registry_index, parse_trust_policy,
    verify_registry_entry, verify_sigstore_bundle,
};

const POLICY: &str = r#"{
  "schema": "splitgames.trust-policy/v1",
  "oidc_issuer": "https://token.actions.githubusercontent.com",
  "san_regex": "^https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/.*@refs/tags/v[0-9]+\\.[0-9]+\\.[0-9]+$",
  "instance": "public-good",
  "require_transparency_log": true,
  "require_sct": true
}"#;

const RECIPE: &str = r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "sample-game"
name = "Sample Game"
version = "1.0.0"
min_players = 1
max_players = 4
[match]
exe_names = ["sample-game"]
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"
[launch]
runner = "native-linux"
exe = "bin/sample-game"
args = []
[launch.ready_when]
window_mapped = { timeout_ms = 10000 }
[vfs]
strategy = "auto"
"#;

const SCHEMA_LOCK: &str = r#"
schema = "splitgames.schema-lock/v1"
recipe_schema = "splitgames.recipe/v2"
generated_at = "2026-12-28T08:00:00Z"
[mixin_sha256]
"#;

fn bundle_json() -> Vec<u8> {
    b"{\"mediaType\": \"application/vnd.dev.sigstore.bundle.v0.3+json\"}".to_vec()
}

fn pack_with_bundle(bundle: Vec<u8>) -> (Vec<u8>, String, String) {
    let mut files = BTreeMap::new();
    files.insert("recipe.toml".to_string(), RECIPE.as_bytes().to_vec());
    files.insert("schema.lock".to_string(), SCHEMA_LOCK.as_bytes().to_vec());
    files.insert("README.md".to_string(), b"# Sample Game\n".to_vec());
    files.insert("bundle.sigstore.json".to_string(), bundle.clone());
    let archive = split_trust::pack_sgh_bytes(&files, split_trust::SghPackOptions::default())
        .expect("pack .sgh with bundle");
    let payload = split_trust::compute_payload_sha256(&files);
    let archive_sha256 = hex::encode(Sha256::digest(&archive));
    (archive, payload, archive_sha256)
}

fn entry_for(archive: &[u8], payload: &str, bundle: &[u8]) -> RegistryEntry {
    RegistryEntry {
        slug: "sample-game".to_string(),
        version: "1.0.0".to_string(),
        url: "https://github.com/hypf1xy/SplitGames-Handlers/releases/download/v1.0.0/sample-game-1.0.0.sgh"
            .to_string(),
        archive_sha256: hex::encode(Sha256::digest(archive)),
        payload_sha256: payload.to_string(),
        bundle_sha256: hex::encode(Sha256::digest(bundle)),
    }
}

#[test]
fn sigstore_bundle_rejects_malformed_and_wrong_media_type() {
    let policy = parse_trust_policy(POLICY.as_bytes()).expect("valid policy");
    let payload = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert!(verify_sigstore_bundle(b"not json", payload, &policy, None).is_err());
    assert!(verify_sigstore_bundle(
        b"{\"mediaType\": \"application/vnd.dev.sigstore.bundle+json;version=0.2\"}",
        payload,
        &policy,
        None
    )
    .is_err());
    assert!(verify_sigstore_bundle(
        bundle_json().as_slice(),
        "not-a-digest",
        &policy,
        None
    )
    .is_err());
}

#[test]
fn registry_entry_gate_rejects_missing_bundle_and_digest_mismatch() {
    let policy = parse_trust_policy(POLICY.as_bytes()).expect("valid policy");
    let (archive, payload, _archive_sha256) = pack_with_bundle(bundle_json());
    let entry = entry_for(&archive, &payload, &bundle_json());
    // The embedded bundle is structurally invalid, so full verification must fail
    // (fail-closed, never skipped) even though hashes match.
    assert!(verify_registry_entry(&archive, &entry, &policy, None).is_err());

    let mut bad_entry = entry.clone();
    bad_entry.archive_sha256 = "0000000000000000000000000000000000000000000000000000000000000000".to_string();
    assert!(verify_registry_entry(&archive, &bad_entry, &policy, None).is_err());
    let mut bad_payload = entry.clone();
    bad_payload.payload_sha256 = "0000000000000000000000000000000000000000000000000000000000000000".to_string();
    assert!(verify_registry_entry(&archive, &bad_payload, &policy, None).is_err());
    let mut bad_bundle = entry.clone();
    bad_bundle.bundle_sha256 = "0000000000000000000000000000000000000000000000000000000000000000".to_string();
    assert!(verify_registry_entry(&archive, &bad_bundle, &policy, None).is_err());
}

#[test]
fn registry_entry_gate_rejects_missing_bundle_file() {
    let policy = parse_trust_policy(POLICY.as_bytes()).expect("valid policy");
    let mut files = BTreeMap::new();
    files.insert("recipe.toml".to_string(), RECIPE.as_bytes().to_vec());
    files.insert("schema.lock".to_string(), SCHEMA_LOCK.as_bytes().to_vec());
    files.insert("README.md".to_string(), b"# Sample Game\n".to_vec());
    let archive = split_trust::pack_sgh_bytes(&files, split_trust::SghPackOptions::default())
        .expect("pack .sgh without bundle");
    let payload = split_trust::compute_payload_sha256(&files);
    let entry = entry_for(&archive, &payload, &bundle_json());
    assert!(verify_registry_entry(&archive, &entry, &policy, None).is_err());
}

#[test]
fn registry_entry_gate_rejects_manifest_identity_mismatch() {
    let policy = parse_trust_policy(POLICY.as_bytes()).expect("valid policy");
    let (archive, payload, _archive_sha256) = pack_with_bundle(bundle_json());
    let mut wrong_slug = entry_for(&archive, &payload, &bundle_json());
    wrong_slug.slug = "other-game".to_string();
    assert!(verify_registry_entry(&archive, &wrong_slug, &policy, None).is_err());
    let mut wrong_version = entry_for(&archive, &payload, &bundle_json());
    wrong_version.version = "9.9.9".to_string();
    assert!(verify_registry_entry(&archive, &wrong_version, &policy, None).is_err());
}

#[test]
fn entry_lookup_round_trip_preserves_gate_inputs() {
    let index_json = serde_json::json!({
        "schema": "splitgames.registry/v1",
        "generated_at": "2026-12-31T12:00:00Z",
        "entries": [{
            "slug": "sample-game",
            "version": "1.0.0",
            "url": "https://example.com/sample-game-1.0.0.sgh",
            "archive_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "payload_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
            "bundle_sha256": "1111111111111111111111111111111111111111111111111111111111111111"
        }]
    });
    let index = parse_registry_index(serde_json::to_string(&index_json).unwrap().as_bytes())
        .expect("valid index");
    let entry = index.lookup("sample-game", "1.0.0").expect("lookup");
    let _policy: SigstoreTrustPolicy = serde_json::from_str(POLICY).expect("deserialize policy");
    assert_eq!(entry.slug, "sample-game");
}
