// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::PathBuf;

use split_trust::{
    GITHUB_OIDC_ISSUER, RegistryIndex, SigstoreTrustPolicy, generate_registry_index_schema,
    generate_trust_policy_schema, parse_registry_index, parse_trust_policy,
};

const POLICY: &str = r#"{
  "schema": "splitgames.trust-policy/v1",
  "oidc_issuer": "https://token.actions.githubusercontent.com",
  "san_regex": "^https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/.*@refs/tags/v[0-9]+\\.[0-9]+\\.[0-9]+$",
  "instance": "public-good",
  "require_transparency_log": true,
  "require_sct": true
}"#;

const INDEX: &str = r#"{
  "schema": "splitgames.registry/v1",
  "generated_at": "2026-12-31T12:00:00Z",
  "entries": [
    {
      "slug": "sample-game",
      "version": "1.0.0",
      "url": "https://github.com/hypf1xy/SplitGames-Handlers/releases/download/v1.0.0/sample-game-1.0.0.sgh",
      "archive_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "payload_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
      "bundle_sha256": "1111111111111111111111111111111111111111111111111111111111111111"
    },
    {
      "slug": "other-game",
      "version": "2.0.0",
      "url": "https://github.com/hypf1xy/SplitGames-Handlers/releases/download/v2.0.0/other-game-2.0.0.sgh",
      "archive_sha256": "2222222222222222222222222222222222222222222222222222222222222222",
      "payload_sha256": "3333333333333333333333333333333333333333333333333333333333333333",
      "bundle_sha256": "4444444444444444444444444444444444444444444444444444444444444444"
    }
  ]
}"#;

#[test]
fn trust_policy_validates_and_matches_san() {
    let policy = parse_trust_policy(POLICY.as_bytes()).expect("valid policy");
    assert_eq!(policy.oidc_issuer, GITHUB_OIDC_ISSUER);
    assert!(policy.san_matches(
        "https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/release.yml@refs/tags/v1.0.0"
    ));
    assert!(!policy.san_matches(
        "https://github.com/evil/Handlers/.github/workflows/release.yml@refs/tags/v1.0.0"
    ));
    assert!(!policy.san_matches("https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/release.yml@refs/heads/main"));
    // Full-string match only: a prefix/suffix around a valid SAN must not pass.
    assert!(!policy.san_matches("xhttps://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/release.yml@refs/tags/v1.0.0"));
    assert!(!policy.san_matches("https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/release.yml@refs/tags/v1.0.0extra"));
    let round_trip = serde_json::to_string(&policy).expect("serialize policy");
    let decoded = parse_trust_policy(round_trip.as_bytes()).expect("round-trip policy");
    assert_eq!(decoded, policy);
}

#[test]
fn trust_policy_rejects_wrong_issuer_and_relaxed_flags() {
    // An unanchored pattern is accepted but still matched as a full string:
    // it must not match a SAN with extra leading/trailing characters.
    let unanchored = parse_trust_policy(POLICY.replace(['^', '$'], "").as_bytes())
        .expect("unanchored pattern is wrapped as \\A(?:…)\\z");
    assert!(unanchored.san_matches(
        "https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/release.yml@refs/tags/v1.0.0"
    ));
    assert!(!unanchored.san_matches(
        "https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/release.yml@refs/tags/v1.0.0x"
    ));
    assert!(parse_trust_policy(
        POLICY.replace("https://github.com/hypf1xy", "https://github.com/([invalid").as_bytes()
    )
    .is_err());
    assert!(parse_trust_policy(
        POLICY.replace("\"san_regex\": \"^https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/.*@refs/tags/v[0-9]+\\\\.[0-9]+\\\\.[0-9]+$\"",
            "\"san_regex\": \"^.*$\"").as_bytes()
    )
    .is_err());
    assert!(parse_trust_policy(
        POLICY.replace(GITHUB_OIDC_ISSUER, "https://accounts.google.com").as_bytes()
    )
    .is_err());
    assert!(parse_trust_policy(
        POLICY.replace("\"require_transparency_log\": true", "\"require_transparency_log\": false")
            .as_bytes()
    )
    .is_err());
    assert!(parse_trust_policy(
        POLICY.replace("\"require_sct\": true", "\"require_sct\": false").as_bytes()
    )
    .is_err());
    assert!(parse_trust_policy(
        POLICY.replace("\"instance\": \"public-good\"", "\"instance\": \"github\"").as_bytes()
    )
    .is_err());
    assert!(parse_trust_policy(POLICY.replace("\"san_regex\"", "\"san_regexx\"").as_bytes()).is_err());
    // Alternation is only allowed as full alternatives: `^foo|bar$` must not
    // match `foobar`, `xfoo`, or `barx`.
    let alternation = parse_trust_policy(
        POLICY.replace(
            "\"san_regex\": \"^https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/.*@refs/tags/v[0-9]+\\\\.[0-9]+\\\\.[0-9]+$\"",
            "\"san_regex\": \"^foo|bar$\"",
        )
        .as_bytes(),
    )
    .expect("alternation policy parses");
    assert!(alternation.san_matches("foo"));
    assert!(alternation.san_matches("bar"));
    assert!(!alternation.san_matches("foobar"));
    assert!(!alternation.san_matches("xfoo"));
    assert!(!alternation.san_matches("barx"));
}

fn policy_with_san_regex(regex: &str) -> SigstoreTrustPolicy {
    let json = format!(
        r#"{{"schema": "splitgames.trust-policy/v1", "oidc_issuer": "{GITHUB_OIDC_ISSUER}", "san_regex": "{regex}", "instance": "public-good", "require_transparency_log": true, "require_sct": true}}"#
    );
    parse_trust_policy(json.as_bytes()).expect("policy with custom san_regex")
}

#[test]
fn san_matches_rejects_alternation_and_multiline_bypasses() {
    // `^foo|bar$` without grouping: `^` binds only to `foo`, `$` only to
    // `bar`, so an unanchored `is_match` would accept `xbar`/`foobar`.
    // Full-string `\A(?:…)\z` + exact `(0, len)` range must reject those.
    let alt = policy_with_san_regex("^foo|bar$");
    assert!(alt.san_matches("foo"));
    assert!(alt.san_matches("bar"));
    assert!(!alt.san_matches("xbar"));
    assert!(!alt.san_matches("foobar"));
    assert!(!alt.san_matches("foo\nbar"));
    assert!(!alt.san_matches("bar\nfoo"));

    // `(?m)` makes `^`/`$` match at line boundaries in `regex`; the outer
    // `\A…\z` anchors must still require the whole SAN, not one line.
    let multi = policy_with_san_regex("(?m)^foo$");
    assert!(multi.san_matches("foo"));
    assert!(!multi.san_matches("foo\nbar"));
    assert!(!multi.san_matches("bar\nfoo"));
    assert!(!multi.san_matches("\nfoo"));
    assert!(!multi.san_matches("foo\n"));

    // Unanchored pattern still requires the entire SAN.
    let plain = policy_with_san_regex("foo");
    assert!(plain.san_matches("foo"));
    assert!(!plain.san_matches("xfoo"));
    assert!(!plain.san_matches("foox"));
    assert!(!plain.san_matches("foo bar"));
}

#[test]
fn registry_index_validates_and_looks_up() {
    let index = parse_registry_index(INDEX.as_bytes()).expect("valid index");
    let entry = index.lookup("sample-game", "1.0.0").expect("lookup");
    assert_eq!(entry.archive_sha256, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
    assert!(index.lookup("sample-game", "9.9.9").is_none());
    let round_trip = serde_json::to_string(&index).expect("serialize index");
    let decoded = parse_registry_index(round_trip.as_bytes()).expect("round-trip index");
    assert_eq!(decoded, index);
}

#[test]
fn registry_index_rejects_http_bad_slug_and_duplicates() {
    assert!(parse_registry_index(INDEX.replace("https://", "http://").as_bytes()).is_err());
    assert!(parse_registry_index(INDEX.replace("\"sample-game\"", "\"../evil\"").as_bytes()).is_err());
    assert!(parse_registry_index(INDEX.replace("\"sample-game\"", "\".hidden\"").as_bytes()).is_err());
    let duplicate = INDEX
        .replace("\"slug\": \"other-game\"", "\"slug\": \"sample-game\"")
        .replace("\"version\": \"2.0.0\"", "\"version\": \"1.0.0\"");
    assert!(parse_registry_index(duplicate.as_bytes()).is_err());
    let duplicate_archive = INDEX.replace(
        "\"2222222222222222222222222222222222222222222222222222222222222222\"",
        "\"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"",
    );
    assert!(parse_registry_index(duplicate_archive.as_bytes()).is_err());
    assert!(parse_registry_index(INDEX.replace("\"bundle_sha256\"", "\"bundle_sha\"").as_bytes()).is_err());
}

#[test]
fn registry_index_rejects_empty_and_bad_digests() {
    let empty = r#"{"schema": "splitgames.registry/v1", "generated_at": "2026-12-31T12:00:00Z", "entries": []}"#;
    assert!(parse_registry_index(empty.as_bytes()).is_err());
    assert!(parse_registry_index(
        INDEX.replace(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "0123456789ABCDEF",
        )
        .as_bytes()
    )
    .is_err());
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("crate lives under <repo>/crates/split-trust")
        .to_path_buf()
}

fn check_or_update_schema(filename: &str, generated: &str) {
    let parsed: serde_json::Value =
        serde_json::from_str(generated).expect("generated schema is valid JSON");
    assert_eq!(
        parsed.get("$schema").and_then(|v| v.as_str()),
        Some("https://json-schema.org/draft/2020-12/schema"),
        "{filename} must use JSON Schema Draft 2020-12"
    );
    assert_eq!(
        parsed.get("additionalProperties").and_then(|v| v.as_bool()),
        Some(false),
        "{filename} root object must forbid additionalProperties"
    );
    let path = repo_root().join("schemas").join(filename);
    if std::env::var_os("UPDATE_SCHEMAS").is_some_and(|v| v == "1") {
        fs::create_dir_all(path.parent().unwrap()).expect("create schemas/");
        fs::write(&path, generated).expect("write schema file");
        return;
    }
    let existing = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "missing schema file {}: {e}\nRun: UPDATE_SCHEMAS=1 cargo test -p split-trust --test registry",
            path.display()
        )
    });
    assert_eq!(
        existing, generated,
        "schema drift detected in {}\nRun: UPDATE_SCHEMAS=1 cargo test -p split-trust --test registry",
        path.display()
    );
}

#[test]
fn schema_files_match_rust_types() {
    check_or_update_schema("trust-policy-v1.schema.json", &generate_trust_policy_schema().expect("trust policy schema"));
    check_or_update_schema("registry-index-v1.schema.json", &generate_registry_index_schema().expect("registry index schema"));
}

#[test]
fn policy_and_index_types_are_directly_constructible() {
    let _policy: SigstoreTrustPolicy = serde_json::from_str(POLICY).expect("deserialize policy");
    let _index: RegistryIndex = serde_json::from_str(INDEX).expect("deserialize index");
}
