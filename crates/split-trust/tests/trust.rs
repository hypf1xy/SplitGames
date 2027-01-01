// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::symlink;

use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};
use split_handler_spec::{
    ArtifactRole, ArtifactTargetLayer, ErrorCode, LockArtifact, RECIPE_LOCK_SCHEMA, RecipeLock,
    Timestamp,
};
use split_trust::{
    MANIFEST_SIG_FILE, SCHEMA_LOCK_FILE, SGH_MAX_EXTRACTED_BYTES, SghPackOptions, SignerRole,
    TrustError, TrustPolicy, TrustTier, compute_payload_sha256, inspect_sgh_bytes,
    inspect_sgh_file, pack_sgh_bytes, pack_sgh_dir, pack_sgh_from_map, put_artifact_bytes,
    remove_blob_if_regular, sign_package_payload, unpack_sgh_file, verify_artifact_cached,
    verify_envelope_with_policy, verify_lock_cache,
};
use tar::{EntryType, Header};
use tempfile::TempDir;

const SAMPLE_RECIPE: &str = r#"
schema = "splitgames.recipe/v2"
extends = ["game:minecraft-java@1"]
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

const SAMPLE_SCHEMA_LOCK: &str = r#"
schema = "splitgames.schema-lock/v1"
recipe_schema = "splitgames.recipe/v2"
generated_at = "2026-12-28T08:00:00Z"
[mixin_sha256]
"#;

fn base_files() -> BTreeMap<String, Vec<u8>> {
    let mut map = BTreeMap::new();
    map.insert("recipe.toml".to_string(), SAMPLE_RECIPE.as_bytes().to_vec());
    map.insert(
        SCHEMA_LOCK_FILE.to_string(),
        SAMPLE_SCHEMA_LOCK.as_bytes().to_vec(),
    );
    map.insert("README.md".to_string(), b"# Sample Game\n".to_vec());
    map.insert(
        "patches/default.ini".to_string(),
        b"[video]\nfullscreen=0\n".to_vec(),
    );
    map
}

fn build_raw_tar_zst(entries: &[(&str, EntryType, &[u8])]) -> Vec<u8> {
    let mut tar_bytes = Vec::new();
    for (name, etype, data) in entries {
        let mut hdr = Header::new_gnu();
        hdr.set_entry_type(*etype);
        hdr.set_mtime(0);
        hdr.set_uid(0);
        hdr.set_gid(0);
        hdr.set_mode(0o644);
        {
            let raw = hdr.as_mut_bytes();
            let name_bytes = name.as_bytes();
            assert!(name_bytes.len() <= 100);
            raw[..100].fill(0);
            raw[..name_bytes.len()].copy_from_slice(name_bytes);
            if matches!(etype, EntryType::Symlink | EntryType::Link) {
                assert!(data.len() <= 100);
                raw[157..257].fill(0);
                raw[157..157 + data.len()].copy_from_slice(data);
            }
        }
        if matches!(etype, EntryType::Symlink | EntryType::Link) {
            hdr.set_size(0);
        } else {
            hdr.set_size(data.len() as u64);
        }
        hdr.set_cksum();
        tar_bytes.extend_from_slice(hdr.as_bytes());
        if !matches!(etype, EntryType::Symlink | EntryType::Link) {
            tar_bytes.extend_from_slice(data);
            let rem = data.len() % 512;
            if rem != 0 {
                tar_bytes.resize(tar_bytes.len() + (512 - rem), 0);
            }
        }
    }
    // Two 512-byte zero blocks terminate a tar stream.
    tar_bytes.resize(tar_bytes.len() + 1024, 0);

    let mut out = Vec::new();
    let mut encoder = zstd::stream::write::Encoder::new(&mut out, 3).expect("zstd init");
    encoder.write_all(&tar_bytes).expect("zstd write");
    encoder.finish().expect("zstd finish");
    out
}

#[test]
fn payload_canonical_bytes_hash_matches_compute_payload_sha256() {
    let mut files = base_files();
    files.insert("bundle.sigstore.json".to_string(), b"{} ".to_vec());
    let canonical = split_trust::payload_canonical_bytes(&files);
    assert_eq!(
        hex::encode(Sha256::digest(&canonical)),
        compute_payload_sha256(&files),
        "SHA-256 of the canonical payload bytes must equal payload_sha256 (cosign sign-blob binding)"
    );
    // Envelopes are excluded from the canonical serialization.
    files.remove("bundle.sigstore.json");
    assert_eq!(canonical, split_trust::payload_canonical_bytes(&files));
}

fn sign_files(
    files: &mut BTreeMap<String, Vec<u8>>,
    seed: [u8; 32],
    role: SignerRole,
) -> [u8; 32] {
    let digest = compute_payload_sha256(files);
    let ts = Timestamp::parse("2026-12-28T08:00:00Z").expect("timestamp");
    let env = sign_package_payload(seed, role, &digest, ts).expect("sign");
    files.insert(
        MANIFEST_SIG_FILE.to_string(),
        env.to_json_pretty().expect("serialize sig"),
    );
    SigningKey::from_bytes(&seed).verifying_key().to_bytes()
}

#[test]
fn deterministic_pack_produces_identical_bytes() {
    let files_a = base_files();
    let mut files_b = BTreeMap::new();
    for (k, v) in files_a.iter().rev() {
        files_b.insert(k.clone(), v.clone());
    }

    let bytes_a = pack_sgh_bytes(&files_a, SghPackOptions::default()).expect("pack a");
    let bytes_b = pack_sgh_bytes(&files_b, SghPackOptions::default()).expect("pack b");
    assert_eq!(bytes_a, bytes_b, ".sgh archives must be byte-for-byte deterministic");

    let contents = inspect_sgh_bytes(
        &bytes_a,
        SghPackOptions::default(),
        &TrustPolicy::allow_unsigned(),
    )
    .expect("inspect unsigned");
    assert_eq!(contents.report.trust_tier, TrustTier::Unsigned);
    assert_eq!(contents.report.recipe_slug.as_deref(), Some("sample-game"));
}

#[test]
fn signed_author_and_hub_round_trip_via_disk() {
    let dir = TempDir::new().expect("tempdir");
    let src_dir = dir.path().join("pkg");
    let out_sgh = dir.path().join("sample-game-1.0.0.sgh");
    let unpack_dir = dir.path().join("unpacked");

    let mut files = base_files();
    let author_pub = sign_files(&mut files, [0x11; 32], SignerRole::Author);

    for (rel, data) in &files {
        let target = src_dir.join(rel);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, data).unwrap();
    }

    let digest_dir = pack_sgh_dir(&src_dir, &out_sgh, SghPackOptions::default()).expect("pack dir");
    let policy = TrustPolicy::strict().with_author_key(author_pub);
    let report = unpack_sgh_file(&out_sgh, &unpack_dir, SghPackOptions::default(), &policy)
        .expect("unpack author signed");
    assert_eq!(report.trust_tier, TrustTier::AuthorSigned);
    assert_eq!(report.payload_sha256, digest_dir);
    assert!(unpack_dir.join("recipe.toml").is_file());
    assert!(unpack_dir.join("patches/default.ini").is_file());

    // Author signature must be rejected under hub_only policy.
    let hub_policy = TrustPolicy::hub_only().with_author_key(author_pub);
    let err = inspect_sgh_file(&out_sgh, SghPackOptions::default(), &hub_policy).unwrap_err();
    assert_eq!(err.code(), ErrorCode::SignatureInvalid);

    // Hub signature passes hub_only policy.
    let mut hub_files = base_files();
    let hub_pub = sign_files(&mut hub_files, [0x22; 32], SignerRole::Hub);
    let hub_sgh = dir.path().join("sample-game-hub.sgh");
    pack_sgh_from_map(&hub_files, &hub_sgh, SghPackOptions::default()).expect("pack hub");
    let hub_only = TrustPolicy::hub_only().with_hub_key(hub_pub);
    let hub_contents =
        inspect_sgh_file(&hub_sgh, SghPackOptions::default(), &hub_only).expect("inspect hub");
    assert_eq!(hub_contents.report.trust_tier, TrustTier::HubVerified);
}

#[test]
fn rejects_tampered_payload_corrupted_stream_and_revoked_key() {
    let mut files = base_files();
    let author_pub = sign_files(&mut files, [0x33; 32], SignerRole::Author);
    let policy = TrustPolicy::strict().with_author_key(author_pub);

    // 1. Modify 1 byte in payload after signing.
    let mut tampered = files.clone();
    tampered.get_mut("README.md").unwrap()[0] ^= 0x01;
    let tampered_bytes = pack_sgh_bytes(&tampered, SghPackOptions::default()).expect("pack");
    let err = inspect_sgh_bytes(&tampered_bytes, SghPackOptions::default(), &policy).unwrap_err();
    assert_eq!(err.code(), ErrorCode::SignatureInvalid);
    assert_eq!(err.exit_code(), 30);

    // 2. Flip 1 byte in the compressed .sgh archive itself.
    let mut archive_bytes = pack_sgh_bytes(&files, SghPackOptions::default()).expect("pack");
    let mid = archive_bytes.len() / 2;
    archive_bytes[mid] ^= 0x01;
    assert!(inspect_sgh_bytes(&archive_bytes, SghPackOptions::default(), &policy).is_err());

    // 3. Revoked key must fail even when also listed as trusted.
    let revoked_policy = TrustPolicy::strict()
        .with_author_key(author_pub)
        .with_revoked_key(author_pub);
    let valid_bytes = pack_sgh_bytes(&files, SghPackOptions::default()).expect("pack valid");
    let err = inspect_sgh_bytes(&valid_bytes, SghPackOptions::default(), &revoked_policy)
        .unwrap_err();
    assert_eq!(err.code(), ErrorCode::SignatureInvalid);

    // 4. Role downgrade in manifest.sig fails domain-separated verify_strict().
    let mut env =
        split_trust::SignatureEnvelope::parse_json(files.get(MANIFEST_SIG_FILE).unwrap())
            .expect("parse sig");
    env.role = SignerRole::Hub;
    let err = verify_envelope_with_policy(
        &env,
        &compute_payload_sha256(&files),
        &TrustPolicy::hub_only().with_hub_key(author_pub),
    )
    .unwrap_err();
    assert_eq!(err.code(), ErrorCode::SignatureInvalid);

    // 5. Missing manifest.sig fails strict policy.
    let unsigned_bytes = pack_sgh_bytes(&base_files(), SghPackOptions::default()).expect("pack");
    let err = inspect_sgh_bytes(&unsigned_bytes, SghPackOptions::default(), &policy).unwrap_err();
    assert_eq!(err.code(), ErrorCode::SignatureInvalid);
}

#[test]
fn verify_strict_rejects_small_order_identity_pubkey() {
    // Canonical Ed25519 identity point (order 1, compressed = 0x01 followed by zeros).
    let mut small_order_pk = [0u8; 32];
    small_order_pk[0] = 0x01;
    let zero_sig = [0u8; 64];
    let payload_sha = "a".repeat(64);
    let ts = Timestamp::parse("2026-12-28T08:00:00Z").expect("ts");

    let env = split_trust::SignatureEnvelope {
        schema: split_trust::SIGNATURE_SCHEMA.to_string(),
        algorithm: "ed25519".to_string(),
        key_id: split_trust::key_id_from_pubkey(&small_order_pk),
        role: SignerRole::Author,
        public_key_hex: hex::encode(small_order_pk),
        signature_hex: hex::encode(zero_sig),
        payload_sha256: payload_sha.clone(),
        signed_at: ts,
    };
    let policy = TrustPolicy::strict().with_author_key(small_order_pk);
    let err = verify_envelope_with_policy(&env, &payload_sha, &policy).unwrap_err();
    assert_eq!(err.code(), ErrorCode::SignatureInvalid);
    assert!(
        err.to_string().contains("verify_strict"),
        "expected verify_strict error, got: {err}"
    );
}

#[test]
fn rejects_forbidden_binaries_and_scripts_with_code_31() {
    let bad_names = [
        "patches/steam_api64.dll",
        "patches/HELPER.DLL",
        "bin/launcher.exe",
        "lib/hook.so",
        "lib/libfoo.so.1.2",
        "run.bat",
        "setup.sh",
        "install.ps1",
    ];
    for name in bad_names {
        let mut files = base_files();
        files.insert(name.to_string(), b"bad".to_vec());
        let err = pack_sgh_bytes(&files, SghPackOptions::default()).unwrap_err();
        assert_eq!(err.code(), ErrorCode::ForbiddenBinary, "for {name}");
        assert_eq!(err.exit_code(), 31, "for {name}");

        let raw = build_raw_tar_zst(&[(name, EntryType::Regular, b"bad")]);
        let err = inspect_sgh_bytes(
            &raw,
            SghPackOptions {
                require_recipe_toml: false,
                require_schema_lock: false,
                require_readme: false,
            },
            &TrustPolicy::allow_unsigned(),
        )
        .unwrap_err();
        assert_eq!(err.code(), ErrorCode::ForbiddenBinary, "unpack {name}");
    }
}

#[test]
fn rejects_wasm_when_capability_disabled() {
    let mut files = base_files();
    files.insert("components/plugin.wasm".to_string(), b"\0asm\x01\0\0\0".to_vec());
    let err = pack_sgh_bytes(&files, SghPackOptions::default()).unwrap_err();
    assert!(matches!(err, TrustError::CapabilityDenied(_)));
    assert_eq!(err.code(), ErrorCode::CapabilityDenied);

    // Allowed when allow_wasm_plugin = true AND recipe.lock is bundled.
    let wasm_recipe = SAMPLE_RECIPE.replace(
        "network = \"lan\"",
        "network = \"lan\"\nallow_wasm_plugin = true",
    );
    let wasm_sha = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"\0asm\x01\0\0\0");
        hex::encode(h.finalize())
    };
    let wasm_lock = format!(r#"
schema = "splitgames.lock/v1"
generated_at = "2026-12-28T08:00:00Z"

[[artifacts]]
id = "sample-wasm"
role = "wasm-plugin"
version = "1.0.0"
url = "https://example.invalid/plugin.wasm"
sha256 = "{wasm_sha}"
size_bytes = 8
license = "GPL-3.0-or-later"
target_layer = "wasm_plugin"
"#);
    files.insert("recipe.toml".to_string(), wasm_recipe.into_bytes());
    files.insert("recipe.lock".to_string(), wasm_lock.as_bytes().to_vec());
    let packed = pack_sgh_bytes(&files, SghPackOptions::default()).expect("wasm allowed with lock");
    let inspected =
        inspect_sgh_bytes(&packed, SghPackOptions::default(), &TrustPolicy::allow_unsigned())
            .expect("inspect wasm");
    assert!(inspected.recipe_lock.is_some());
}

#[test]
fn rejects_traversal_absolute_symlink_hardlink_and_duplicates() {
    let relaxed = SghPackOptions {
        require_recipe_toml: false,
        require_schema_lock: false,
        require_readme: false,
    };
    let policy = TrustPolicy::allow_unsigned();

    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "absolute",
            build_raw_tar_zst(&[("/etc/passwd", EntryType::Regular, b"root")]),
        ),
        (
            "dotdot",
            build_raw_tar_zst(&[("patches/../../escape.txt", EntryType::Regular, b"x")]),
        ),
        (
            "backslash",
            build_raw_tar_zst(&[(r"patches\escape.ini", EntryType::Regular, b"x")]),
        ),
        (
            "win_drive",
            build_raw_tar_zst(&[("C:/Windows/a.ini", EntryType::Regular, b"x")]),
        ),
        (
            "symlink",
            build_raw_tar_zst(&[("link", EntryType::Symlink, b"/etc/passwd")]),
        ),
        (
            "hardlink",
            build_raw_tar_zst(&[("hlink", EntryType::Link, b"README.md")]),
        ),
        (
            "case_duplicate",
            build_raw_tar_zst(&[
                ("README.md", EntryType::Regular, b"a"),
                ("readme.md", EntryType::Regular, b"b"),
            ]),
        ),
    ];

    for (label, raw) in cases {
        let err = inspect_sgh_bytes(&raw, relaxed, &policy).unwrap_err();
        assert!(
            matches!(err, TrustError::InvalidArchive(_)),
            "case `{label}` expected InvalidArchive, got: {err}"
        );
    }

    // Symlinked .sgh file on disk must be refused.
    let dir = TempDir::new().unwrap();
    let real_sgh = dir.path().join("real.sgh");
    let link_sgh = dir.path().join("link.sgh");
    pack_sgh_from_map(&base_files(), &real_sgh, SghPackOptions::default()).unwrap();
    symlink(&real_sgh, &link_sgh).unwrap();
    assert!(inspect_sgh_file(&link_sgh, SghPackOptions::default(), &policy).is_err());
}

#[test]
fn rejects_decompression_bomb_over_64_mib() {
    let mut out = Vec::new();
    let mut encoder = zstd::stream::write::Encoder::new(&mut out, 3).expect("zstd init");
    let chunk = vec![0u8; 1024 * 1024]; // 1 MiB of zeros compresses extremely well
    let total_chunks = (SGH_MAX_EXTRACTED_BYTES / (1024 * 1024)) as usize + 2; // 66 MiB
    for _ in 0..total_chunks {
        encoder.write_all(&chunk).expect("write zeros");
    }
    encoder.finish().expect("finish");

    let err = inspect_sgh_bytes(
        &out,
        SghPackOptions {
            require_recipe_toml: false,
            require_schema_lock: false,
            require_readme: false,
        },
        &TrustPolicy::allow_unsigned(),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("limit") || err.to_string().contains("exceed"),
        "expected bomb size-limit error, got: {err}"
    );
}

#[test]
fn recipe_lock_cache_verifies_sha256_size_and_symlinks() {
    let dir = TempDir::new().unwrap();
    let cache = dir.path().join("cache");
    let payload = b"emulator-archive-bytes-v1";
    let sha = hex::encode(Sha256::digest(payload));

    let art = LockArtifact {
        id: "gbe-fork-test".to_string(),
        role: ArtifactRole::SteamEmu,
        version: "release-2026_09_27".to_string(),
        url: "https://example.invalid/gbe_fork.7z".to_string(),
        sha256: sha.clone(),
        size_bytes: payload.len() as u64,
        extract_only: vec!["steam_api64.dll".to_string()],
        license: "LGPL-3.0-or-later".to_string(),
        target_layer: ArtifactTargetLayer::Emulator,
    };
    let lock = RecipeLock {
        schema: RECIPE_LOCK_SCHEMA.to_string(),
        generated_at: Timestamp::parse("2026-12-28T08:00:00Z").unwrap(),
        artifacts: vec![art.clone()],
    };

    // Missing initially.
    let rep = verify_lock_cache(&cache, &lock).unwrap();
    assert_eq!(rep.missing, vec!["gbe-fork-test"]);
    assert!(!rep.is_ok());

    // Wrong size or digest rejected on put.
    assert!(put_artifact_bytes(&cache, &art, b"wrong").is_err());

    // Valid put verifies cleanly.
    let blob_path = put_artifact_bytes(&cache, &art, payload).unwrap();
    assert_eq!(verify_artifact_cached(&cache, &art).unwrap(), blob_path);
    let rep = verify_lock_cache(&cache, &lock).unwrap();
    assert!(rep.is_ok());
    assert_eq!(rep.verified, vec!["gbe-fork-test"]);

    // Tampered cached blob reported as corrupted.
    let mut perms = std::fs::metadata(&blob_path).unwrap().permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o644);
        std::fs::set_permissions(&blob_path, perms).unwrap();
    }
    let mut corrupted = payload.to_vec();
    corrupted[0] ^= 0xff;
    std::fs::write(&blob_path, &corrupted).unwrap();
    let rep = verify_lock_cache(&cache, &lock).unwrap();
    assert_eq!(rep.corrupted.len(), 1);
    assert!(!rep.is_ok());

    // Removing regular blob succeeds; symlink replacement is rejected.
    assert!(remove_blob_if_regular(&cache, &sha).unwrap());
    let outside = dir.path().join("outside");
    std::fs::write(&outside, payload).unwrap();
    symlink(&outside, &blob_path).unwrap();
    assert!(verify_artifact_cached(&cache, &art).is_err());
    assert!(remove_blob_if_regular(&cache, &sha).is_err());
}
