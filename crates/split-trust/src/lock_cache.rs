// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Content-addressed `recipe.lock` cache and SHA-256 verifier (Section 6.7 / P0-08).
//!
//! Layout: `<cache_root>/sha256/<first-2-hex>/<64-char-sha256>`.
//! Refuses symlinks (`O_NOFOLLOW`), validates exact byte sizes, and compares SHA-256 digests in
//! constant time (`subtle::ConstantTimeEq`).

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use split_handler_spec::{LockArtifact, RecipeLock, validate_recipe_lock, validate_safe_rel_path};
use subtle::ConstantTimeEq;
use tempfile::NamedTempFile;

use crate::error::TrustError;
use crate::policy::validate_sha256_hex;
use crate::sgh::ensure_no_symlink_components;

/// Summary produced by [`verify_lock_cache`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheVerificationReport {
    pub verified: Vec<String>,
    pub missing: Vec<String>,
    pub corrupted: Vec<(String, String)>,
}

impl CacheVerificationReport {
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty() && self.corrupted.is_empty()
    }
}

/// Computes the content-addressed path for a validated lowercase SHA-256 digest.
pub fn artifact_blob_path(cache_root: &Path, sha256: &str) -> Result<PathBuf, TrustError> {
    validate_sha256_hex("artifact.sha256", sha256)?;
    let prefix = &sha256[..2];
    Ok(cache_root.join("sha256").join(prefix).join(sha256))
}

/// Verifies an in-memory buffer against an expected SHA-256 digest and exact byte length.
pub fn verify_bytes_sha256(
    bytes: &[u8],
    expected_sha256: &str,
    expected_size: u64,
) -> Result<(), TrustError> {
    validate_sha256_hex("expected_sha256", expected_sha256)?;
    let actual_size = bytes.len() as u64;
    if actual_size != expected_size {
        return Err(TrustError::SignatureInvalid(format!(
            "artifact size mismatch: expected {expected_size} bytes, got {actual_size}"
        )));
    }
    let actual_hex = hex::encode(Sha256::digest(bytes));
    if actual_hex.as_bytes().ct_eq(expected_sha256.as_bytes()).unwrap_u8() != 1 {
        return Err(TrustError::SignatureInvalid(format!(
            "artifact SHA-256 mismatch: expected {expected_sha256}, got {actual_hex}"
        )));
    }
    Ok(())
}

/// Streams a regular non-symlink file, enforcing `expected_size` and constant-time SHA-256 match.
pub fn verify_file_sha256(
    path: &Path,
    expected_sha256: &str,
    expected_size: u64,
) -> Result<(), TrustError> {
    validate_sha256_hex("expected_sha256", expected_sha256)?;
    let meta = fs::symlink_metadata(path)
        .map_err(|e| TrustError::io(format!("lstat {}", path.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(TrustError::InvalidArchive(format!(
            "cache blob is not a regular file or is a symlink: {}",
            path.display()
        )));
    }
    if meta.len() != expected_size {
        return Err(TrustError::SignatureInvalid(format!(
            "artifact size mismatch ({}): expected {expected_size}, got {}",
            path.display(),
            meta.len()
        )));
    }

    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| TrustError::io(format!("open {}", path.display()), e))?;

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| TrustError::io(format!("read {}", path.display()), e))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > expected_size {
            return Err(TrustError::SignatureInvalid(format!(
                "artifact grew beyond expected {expected_size} bytes: {}",
                path.display()
            )));
        }
        hasher.update(&buf[..n]);
    }
    if total != expected_size {
        return Err(TrustError::SignatureInvalid(format!(
            "artifact size mismatch ({}): expected {expected_size}, read {total}",
            path.display()
        )));
    }

    let actual_hex = hex::encode(hasher.finalize());
    if actual_hex.as_bytes().ct_eq(expected_sha256.as_bytes()).unwrap_u8() != 1 {
        return Err(TrustError::SignatureInvalid(format!(
            "artifact SHA-256 mismatch ({}): expected {expected_sha256}, got {actual_hex}",
            path.display()
        )));
    }
    Ok(())
}

/// Validates and atomically stores an artifact blob in the content-addressed cache (`0o444`).
pub fn put_artifact_bytes(
    cache_root: &Path,
    artifact: &LockArtifact,
    bytes: &[u8],
) -> Result<PathBuf, TrustError> {
    validate_artifact_paths(artifact)?;
    verify_bytes_sha256(bytes, &artifact.sha256, artifact.size_bytes)?;

    fs::create_dir_all(cache_root)
        .map_err(|e| TrustError::io(format!("create_dir_all {}", cache_root.display()), e))?;
    let root_real = fs::canonicalize(cache_root)
        .map_err(|e| TrustError::io(format!("canonicalize {}", cache_root.display()), e))?;
    let rel = Path::new("sha256")
        .join(&artifact.sha256[..2])
        .join(&artifact.sha256);
    ensure_no_symlink_components(&root_real, &rel)?;

    let blob_path = root_real.join(rel);
    let parent = blob_path
        .parent()
        .ok_or_else(|| TrustError::InvalidArchive("invalid cache blob path".to_string()))?;
    fs::create_dir_all(parent)
        .map_err(|e| TrustError::io(format!("create_dir_all {}", parent.display()), e))?;

    let mut tmp = NamedTempFile::new_in(parent)
        .map_err(|e| TrustError::io(format!("create temp blob in {}", parent.display()), e))?;
    tmp.write_all(bytes)
        .map_err(|e| TrustError::io("write temp blob", e))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| TrustError::io("sync temp blob", e))?;
    fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o444))
        .map_err(|e| TrustError::io("chmod temp blob", e))?;
    tmp.persist(&blob_path)
        .map_err(|e| TrustError::io(format!("persist {}", blob_path.display()), e.error))?;
    Ok(blob_path)
}

/// Checks whether `artifact` is present in `cache_root` and passes size + SHA-256 verification.
pub fn verify_artifact_cached(
    cache_root: &Path,
    artifact: &LockArtifact,
) -> Result<PathBuf, TrustError> {
    validate_artifact_paths(artifact)?;
    let root_real = if cache_root.exists() {
        fs::canonicalize(cache_root)
            .map_err(|e| TrustError::io(format!("canonicalize {}", cache_root.display()), e))?
    } else {
        return Err(TrustError::MissingArtifact(format!(
            "artifact `{}` ({}) not cached",
            artifact.id, artifact.sha256
        )));
    };
    let rel = Path::new("sha256")
        .join(&artifact.sha256[..2])
        .join(&artifact.sha256);
    ensure_no_symlink_components(&root_real, &rel)?;
    let blob_path = root_real.join(rel);
    if !blob_path.exists() {
        return Err(TrustError::MissingArtifact(format!(
            "artifact `{}` ({}) not cached",
            artifact.id, artifact.sha256
        )));
    }
    verify_file_sha256(&blob_path, &artifact.sha256, artifact.size_bytes)?;
    Ok(blob_path)
}

/// Validates `lock` and verifies every pinned artifact in `cache_root`.
pub fn verify_lock_cache(
    cache_root: &Path,
    lock: &RecipeLock,
) -> Result<CacheVerificationReport, TrustError> {
    validate_recipe_lock(lock)?;
    let mut report = CacheVerificationReport::default();
    for artifact in &lock.artifacts {
        match verify_artifact_cached(cache_root, artifact) {
            Ok(_) => report.verified.push(artifact.id.clone()),
            Err(TrustError::MissingArtifact(_)) => report.missing.push(artifact.id.clone()),
            Err(err) => report.corrupted.push((artifact.id.clone(), err.to_string())),
        }
    }
    Ok(report)
}

/// Removes a cached blob only if it is a regular non-symlink file.
pub fn remove_blob_if_regular(cache_root: &Path, sha256: &str) -> Result<bool, TrustError> {
    validate_sha256_hex("artifact.sha256", sha256)?;
    let root_real = match fs::canonicalize(cache_root) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(TrustError::io(format!("canonicalize {}", cache_root.display()), e)),
    };
    let rel = Path::new("sha256").join(&sha256[..2]).join(sha256);
    ensure_no_symlink_components(&root_real, &rel)?;
    let blob = root_real.join(rel);
    match fs::symlink_metadata(&blob) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
            fs::remove_file(&blob)
                .map_err(|e| TrustError::io(format!("remove {}", blob.display()), e))?;
            Ok(true)
        }
        Ok(_) => Err(TrustError::InvalidArchive(format!(
            "refusing to remove non-regular cache entry: {}",
            blob.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(TrustError::io(format!("lstat {}", blob.display()), e)),
    }
}

fn validate_artifact_paths(artifact: &LockArtifact) -> Result<(), TrustError> {
    validate_sha256_hex("artifact.sha256", &artifact.sha256)?;
    if artifact.size_bytes == 0 {
        return Err(TrustError::Schema(format!(
            "artifact `{}` size_bytes must be > 0",
            artifact.id
        )));
    }
    for rel in &artifact.extract_only {
        validate_safe_rel_path("artifact.extract_only", rel)?;
    }
    Ok(())
}
