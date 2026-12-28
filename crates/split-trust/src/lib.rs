// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Supply-chain trust verification for SplitGames `.sgh` packages and `recipe.lock` caches.
//!
//! Covers Handler Rework Section 6.7 / P0-08:
//! - Deterministic `tar.zst` `.sgh` packing, inspection, and safe extraction (≤ 64 MiB).
//! - Forbidden executable/script extension rejection (`E_FORBIDDEN_BINARY = 31`).
//! - Content-addressed `recipe.lock` cache and constant-time SHA-256 verification.
//! - Domain-separated Ed25519 signing and strict verification (`verify_strict()`).

pub mod error;
pub mod lock_cache;
pub mod policy;
pub mod sgh;
pub mod signing;

pub use error::TrustError;
pub use lock_cache::{
    CacheVerificationReport, artifact_blob_path, put_artifact_bytes, remove_blob_if_regular,
    verify_artifact_cached, verify_bytes_sha256, verify_file_sha256, verify_lock_cache,
};
pub use policy::{
    FORBIDDEN_BINARY_EXTS, SCHEMA_LOCK_FILE, SCHEMA_LOCK_SCHEMA, SchemaLock,
    check_forbidden_extension, validate_archive_rel_path, validate_sha256_hex,
};
pub use sgh::{
    MANIFEST_SIG_FILE, SGH_MAX_ENTRIES, SGH_MAX_EXTRACTED_BYTES, SGH_MAX_SINGLE_FILE_BYTES,
    SGH_ZSTD_WINDOW_LOG_MAX, SghContents, SghPackOptions, SghVerificationReport,
    compute_payload_sha256, inspect_sgh_bytes, inspect_sgh_file, pack_sgh_bytes, pack_sgh_dir,
    pack_sgh_from_map, unpack_sgh_file,
};
pub use signing::{
    SIGNATURE_SCHEMA, SignatureEnvelope, SignerRole, TrustPolicy, TrustTier, key_id_from_pubkey,
    sign_package_payload, verify_envelope_with_policy,
};
