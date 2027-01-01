// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
pub use split_handler_spec::FORBIDDEN_BINARY_EXTS;
use split_handler_spec::Timestamp;

use crate::error::TrustError;

pub const SCHEMA_LOCK_FILE: &str = "schema.lock";
pub const SCHEMA_LOCK_SCHEMA: &str = "splitgames.schema-lock/v1";

/// Schema and mixin hash lock bundled inside every `.sgh` package (`schema.lock`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaLock {
    pub schema: String,
    pub recipe_schema: String,
    #[serde(default)]
    pub mixin_sha256: BTreeMap<String, String>,
    pub generated_at: Timestamp,
}

impl SchemaLock {
    pub fn parse_toml(input: &str) -> Result<Self, TrustError> {
        let lock: Self = toml::from_str(input)
            .map_err(|e| TrustError::Schema(format!("invalid {SCHEMA_LOCK_FILE}: {e}")))?;
        lock.validate()?;
        Ok(lock)
    }

    pub fn validate(&self) -> Result<(), TrustError> {
        if self.schema != SCHEMA_LOCK_SCHEMA {
            return Err(TrustError::Schema(format!(
                "unsupported {SCHEMA_LOCK_FILE} schema {:?}, expected {SCHEMA_LOCK_SCHEMA:?}",
                self.schema
            )));
        }
        if self.recipe_schema.trim().is_empty() {
            return Err(TrustError::Schema(format!(
                "{SCHEMA_LOCK_FILE}: recipe_schema must not be empty"
            )));
        }
        for (mixin_id, digest) in &self.mixin_sha256 {
            if mixin_id.trim().is_empty() {
                return Err(TrustError::Schema(format!(
                    "{SCHEMA_LOCK_FILE}: mixin_sha256 key must not be empty"
                )));
            }
            validate_sha256_hex(&format!("{SCHEMA_LOCK_FILE}.mixin_sha256[{mixin_id}]"), digest)?;
        }
        Ok(())
    }
}

/// Validates that a string is a 64-character lowercase hexadecimal SHA-256 digest.
pub fn validate_sha256_hex(field: &str, digest: &str) -> Result<(), TrustError> {
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(TrustError::Schema(format!(
            "{field} must be a 64-character lowercase hex SHA-256 digest: {digest:?}"
        )));
    }
    Ok(())
}

/// Validates a relative POSIX archive entry path, rejecting NUL, absolute paths, Windows drive
/// prefixes, backslashes, `.`, `..`, and empty segments.
pub fn validate_archive_rel_path(raw: &str) -> Result<String, TrustError> {
    if raw.is_empty() {
        return Err(TrustError::InvalidArchive("empty archive path rejected".to_string()));
    }
    if raw.contains('\0') {
        return Err(TrustError::InvalidArchive(format!(
            "NUL byte in archive path rejected: {raw:?}"
        )));
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.contains('\\') {
        return Err(TrustError::InvalidArchive(format!(
            "absolute or backslash archive path rejected: {raw:?}"
        )));
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(TrustError::InvalidArchive(format!(
            "Windows drive prefix in archive path rejected: {raw:?}"
        )));
    }
    let mut normalized = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() {
            return Err(TrustError::InvalidArchive(format!(
                "empty path segment in archive path rejected: {raw:?}"
            )));
        }
        if seg == "." || seg == ".." {
            return Err(TrustError::InvalidArchive(format!(
                "traversal segment `{seg}` in archive path rejected: {raw:?}"
            )));
        }
        normalized.push(seg);
    }
    Ok(normalized.join("/"))
}

/// Rejects forbidden executable/script extensions inside `.sgh` packages (`E_FORBIDDEN_BINARY = 31`).
///
/// Covers `.dll`, `.exe`, `.so` (plus versioned `.so.<digits>...`), `.bat`, `.sh`, and `.ps1`
/// case-insensitively.
pub fn check_forbidden_extension(rel_path: &str) -> Result<(), TrustError> {
    if split_handler_spec::has_forbidden_binary_ext(rel_path) {
        return Err(TrustError::ForbiddenBinary {
            path: rel_path.to_string(),
            reason: "extension is forbidden in .sgh packages".to_string(),
        });
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let lower = file_name.to_ascii_lowercase();
    // Any `.so` segment (`.so`, `.so.1`, `.so.1a`, `.so.dev`, `.so.1.so.2`)
    // is forbidden — not just digit-only version suffixes.
    if lower.split('.').skip(1).any(|part| part == "so") {
        return Err(TrustError::ForbiddenBinary {
            path: rel_path.to_string(),
            reason: "versioned shared library (.so.*) is forbidden in .sgh packages".to_string(),
        });
    }
    Ok(())
}
