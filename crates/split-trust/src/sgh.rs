// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic `.sgh` (`tar.zst`) packer, inspector, and safe extractor (Section 6.7 / P0-08).
//!
//! Enforces:
//! - Hard 64 MiB decompressed stream & extracted payload cap (`SGH_MAX_EXTRACTED_BYTES`).
//! - Zstd decoder window log limit (`SGH_ZSTD_WINDOW_LOG_MAX = 26`, 64 MiB).
//! - Rejection of absolute paths, `..`, `.`, backslashes, NUL bytes, Windows drives, duplicates
//!   (exact and ASCII-case-insensitive), symlinks, hardlinks, and special files.
//! - Rejection of forbidden binaries/scripts (`.dll`, `.exe`, `.so`, `.so.*`, `.bat`, `.sh`, `.ps1`
//!   → `E_FORBIDDEN_BINARY = 31`).
//! - Rejection of `.wasm` files when `capabilities.allow_wasm_plugin = false`.
//! - Deterministic GNU tar headers (`mtime = 0`, `uid = 0`, `gid = 0`, `mode = 0o644`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use split_handler_spec::{RecipeLock, RecipeV2, parse_recipe_lock_toml, parse_recipe_toml};
use tar::{Archive, Builder, EntryType, Header};
use tempfile::NamedTempFile;

use crate::error::TrustError;
use crate::policy::{SCHEMA_LOCK_FILE, SchemaLock, check_forbidden_extension, validate_archive_rel_path};
use crate::signing::{SignatureEnvelope, TrustPolicy, TrustTier, verify_envelope_with_policy};

pub const MANIFEST_SIG_FILE: &str = "manifest.sig";
pub const SIGSTORE_BUNDLE_FILE: &str = "bundle.sigstore.json";
pub const RECIPE_TOML_FILE: &str = "recipe.toml";
pub const RECIPE_LOCK_FILE: &str = "recipe.lock";
pub const README_FILE: &str = "README.md";

/// Maximum decompressed size allowed for a `.sgh` package (64 MiB).
pub const SGH_MAX_EXTRACTED_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum single file size inside a `.sgh` package (32 MiB).
pub const SGH_MAX_SINGLE_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum archive entry count.
pub const SGH_MAX_ENTRIES: usize = 4_096;
/// Maximum zstd window log (`2^26` = 64 MiB) against crafted window bombs.
pub const SGH_ZSTD_WINDOW_LOG_MAX: u32 = 26;
const SGH_ZSTD_LEVEL: i32 = 3;
const PAYLOAD_DOMAIN_PREFIX: &[u8] = b"splitgames.sgh.payload/v1\0";

/// Controls mandatory metadata checks when packing or inspecting `.sgh` archives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SghPackOptions {
    pub require_recipe_toml: bool,
    pub require_schema_lock: bool,
    pub require_readme: bool,
}

impl Default for SghPackOptions {
    fn default() -> Self {
        Self {
            require_recipe_toml: true,
            require_schema_lock: true,
            require_readme: true,
        }
    }
}

/// Verified metadata returned after inspecting or unpacking a `.sgh` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SghVerificationReport {
    pub trust_tier: TrustTier,
    pub payload_sha256: String,
    pub total_bytes: u64,
    pub file_count: usize,
    pub recipe_slug: Option<String>,
    pub signer_key_id: Option<String>,
}

/// Fully validated, in-memory representation of an unpacked `.sgh` package.
#[derive(Debug, Clone)]
pub struct SghContents {
    pub files: BTreeMap<String, Vec<u8>>,
    pub recipe: Option<RecipeV2>,
    pub recipe_lock: Option<RecipeLock>,
    pub schema_lock: Option<SchemaLock>,
    pub signature: Option<SignatureEnvelope>,
    pub report: SghVerificationReport,
}

/// Reader wrapper that strictly stops decompression once `limit` bytes have been read.
struct CappedReader<R: Read> {
    inner: R,
    read: u64,
    limit: u64,
}

impl<R: Read> CappedReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            read: 0,
            limit,
        }
    }
}

impl<R: Read> Read for CappedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n == 0 {
            return Ok(0);
        }
        self.read = self.read.saturating_add(n as u64);
        if self.read > self.limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("decompressed .sgh stream exceeded {} byte limit", self.limit),
            ));
        }
        Ok(n)
    }
}

/// Canonical payload byte serialization used by [`compute_payload_sha256`]:
/// domain prefix, then for each non-envelope file (sorted by `BTreeMap`)
/// the big-endian `u64` path length, the path bytes, the big-endian `u64`
/// data length, and `SHA-256(data)`. Signing these bytes with
/// `cosign sign-blob` yields a Bundle v0.3 whose message digest is exactly
/// `payload_sha256` (the SHA-256 of this serialization), which is what
/// `verify_sigstore_bundle` checks against.
pub fn payload_canonical_bytes(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::from(PAYLOAD_DOMAIN_PREFIX);
    for (path, data) in files {
        if path == MANIFEST_SIG_FILE || path == SIGSTORE_BUNDLE_FILE {
            continue;
        }
        let path_bytes = path.as_bytes();
        out.extend_from_slice(&(path_bytes.len() as u64).to_be_bytes());
        out.extend_from_slice(path_bytes);
        out.extend_from_slice(&(data.len() as u64).to_be_bytes());
        out.extend_from_slice(Sha256::digest(data).as_slice());
    }
    out
}

/// Computes the canonical, length-prefixed SHA-256 digest of `.sgh` payload files,
/// excluding detached signature envelopes (`manifest.sig`, `bundle.sigstore.json`).
pub fn compute_payload_sha256(files: &BTreeMap<String, Vec<u8>>) -> String {
    hex::encode(Sha256::digest(payload_canonical_bytes(files)))
}

struct ValidatedPackage {
    recipe: Option<RecipeV2>,
    recipe_lock: Option<RecipeLock>,
    schema_lock: Option<SchemaLock>,
    total_bytes: u64,
}

/// Validates package-wide invariants (paths, forbidden extensions, size limits, schema files,
/// and `allow_wasm_plugin` policy).
fn validate_package_entries(
    files: &BTreeMap<String, Vec<u8>>,
    options: SghPackOptions,
) -> Result<ValidatedPackage, TrustError> {
    if files.len() > SGH_MAX_ENTRIES {
        return Err(TrustError::InvalidArchive(format!(
            ".sgh package exceeds max entry count ({SGH_MAX_ENTRIES})"
        )));
    }

    let mut seen_lower = BTreeSet::new();
    let mut total_bytes = 0u64;
    let mut wasm_paths = Vec::new();

    for (raw_path, data) in files {
        let rel = validate_archive_rel_path(raw_path)?;
        if rel != *raw_path {
            return Err(TrustError::InvalidArchive(format!(
                "non-canonical archive path rejected: {raw_path:?}"
            )));
        }
        let lower = rel.to_ascii_lowercase();
        if !seen_lower.insert(lower) {
            return Err(TrustError::InvalidArchive(format!(
                "case-colliding duplicate archive path rejected: {rel:?}"
            )));
        }
        check_forbidden_extension(&rel)?;

        let len = data.len() as u64;
        if len > SGH_MAX_SINGLE_FILE_BYTES {
            return Err(TrustError::InvalidArchive(format!(
                "entry {rel:?} exceeds single-file cap ({SGH_MAX_SINGLE_FILE_BYTES} bytes)"
            )));
        }
        total_bytes = total_bytes
            .checked_add(len)
            .ok_or_else(|| TrustError::InvalidArchive(".sgh size overflow".to_string()))?;
        if total_bytes > SGH_MAX_EXTRACTED_BYTES {
            return Err(TrustError::InvalidArchive(format!(
                ".sgh uncompressed payload exceeds {SGH_MAX_EXTRACTED_BYTES} byte limit"
            )));
        }
        if rel.to_ascii_lowercase().ends_with(".wasm") {
            wasm_paths.push(rel);
        }
    }

    let recipe = if let Some(raw) = files.get(RECIPE_TOML_FILE) {
        let text = std::str::from_utf8(raw).map_err(|e| {
            TrustError::Schema(format!("{RECIPE_TOML_FILE} is not valid UTF-8: {e}"))
        })?;
        Some(parse_recipe_toml(text)?)
    } else if options.require_recipe_toml {
        return Err(TrustError::Schema(format!(
            "missing required file {RECIPE_TOML_FILE} in .sgh package"
        )));
    } else {
        None
    };

    let schema_lock = if let Some(raw) = files.get(SCHEMA_LOCK_FILE) {
        let text = std::str::from_utf8(raw).map_err(|e| {
            TrustError::Schema(format!("{SCHEMA_LOCK_FILE} is not valid UTF-8: {e}"))
        })?;
        Some(SchemaLock::parse_toml(text)?)
    } else if options.require_schema_lock {
        return Err(TrustError::Schema(format!(
            "missing required file {SCHEMA_LOCK_FILE} in .sgh package"
        )));
    } else {
        None
    };

    if options.require_readme && !files.contains_key(README_FILE) {
        return Err(TrustError::Schema(format!(
            "missing required file {README_FILE} in .sgh package"
        )));
    }

    let recipe_lock = if let Some(raw) = files.get(RECIPE_LOCK_FILE) {
        let text = std::str::from_utf8(raw).map_err(|e| {
            TrustError::Schema(format!("{RECIPE_LOCK_FILE} is not valid UTF-8: {e}"))
        })?;
        Some(parse_recipe_lock_toml(text)?)
    } else {
        None
    };

    if let Some(ref lock) = recipe_lock
        && !wasm_paths.is_empty()
    {
        let pinned: std::collections::HashSet<String> = lock
            .artifacts
            .iter()
            .filter(|a| matches!(a.role, split_handler_spec::ArtifactRole::WasmPlugin))
            .map(|a| a.sha256.to_ascii_lowercase())
            .collect();
        for rel in &wasm_paths {
            let digest = {
                use sha2::{Digest, Sha256};
                let mut h = Sha256::new();
                h.update(files.get(rel).map(|v| v.as_slice()).unwrap_or(&[]));
                hex::encode(h.finalize())
            };
            if !pinned.contains(&digest.to_ascii_lowercase()) {
                return Err(TrustError::Schema(format!(
                    ".wasm entry {rel:?} SHA-256 is not pinned in {RECIPE_LOCK_FILE}"
                )));
            }
        }
    }

    if let Some(ref rec) = recipe {
        if !wasm_paths.is_empty() && !rec.capabilities.allow_wasm_plugin {
            return Err(TrustError::CapabilityDenied(format!(
                ".wasm entry ({}) is forbidden when capabilities.allow_wasm_plugin = false",
                wasm_paths.join(", ")
            )));
        }
        if rec.capabilities.allow_wasm_plugin && !wasm_paths.is_empty() && recipe_lock.is_none() {
            return Err(TrustError::Schema(format!(
                "{RECIPE_LOCK_FILE} is required when packaging a .wasm plugin"
            )));
        }
    } else if !wasm_paths.is_empty() {
        return Err(TrustError::CapabilityDenied(format!(
            ".wasm entry ({}) requires {RECIPE_TOML_FILE} with allow_wasm_plugin = true",
            wasm_paths.join(", ")
        )));
    }

    Ok(ValidatedPackage {
        recipe,
        recipe_lock,
        schema_lock,
        total_bytes,
    })
}

fn append_deterministic_file<W: Write>(
    builder: &mut Builder<W>,
    rel: &str,
    data: &[u8],
) -> Result<(), TrustError> {
    let mut header = Header::new_gnu();
    header.set_entry_type(EntryType::Regular);
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header
        .set_username("")
        .map_err(|e| TrustError::InvalidArchive(format!("tar username header: {e}")))?;
    header
        .set_groupname("")
        .map_err(|e| TrustError::InvalidArchive(format!("tar groupname header: {e}")))?;
    header.set_cksum();

    builder
        .append_data(&mut header, rel, data)
        .map_err(|e| TrustError::InvalidArchive(format!("tar append ({rel}): {e}")))
}

/// Packs an in-memory map of POSIX relative paths → bytes into a deterministic `.sgh` (`tar.zst`)
/// byte buffer.
pub fn pack_sgh_bytes(
    files: &BTreeMap<String, Vec<u8>>,
    options: SghPackOptions,
) -> Result<Vec<u8>, TrustError> {
    let _ = validate_package_entries(files, options)?;

    let mut out = Vec::new();
    let encoder = zstd::stream::write::Encoder::new(&mut out, SGH_ZSTD_LEVEL)
        .map_err(|e| TrustError::InvalidArchive(format!("zstd encoder init failed: {e}")))?;
    let mut tar = Builder::new(encoder);
    tar.mode(tar::HeaderMode::Deterministic);

    // BTreeMap guarantees strictly sorted archive order.
    for (rel, data) in files {
        append_deterministic_file(&mut tar, rel, data)?;
    }

    let encoder = tar
        .into_inner()
        .map_err(|e| TrustError::InvalidArchive(format!("tar finalize failed: {e}")))?;
    encoder
        .finish()
        .map_err(|e| TrustError::InvalidArchive(format!("zstd finalize failed: {e}")))?;

    Ok(out)
}

/// Atomically writes a deterministic `.sgh` archive from an in-memory file map.
pub fn pack_sgh_from_map(
    files: &BTreeMap<String, Vec<u8>>,
    out_path: &Path,
    options: SghPackOptions,
) -> Result<String, TrustError> {
    let archive_bytes = pack_sgh_bytes(files, options)?;
    let payload_sha256 = compute_payload_sha256(files);
    write_atomic_bytes(out_path, &archive_bytes)?;
    Ok(payload_sha256)
}

/// Collects regular files from `src_dir` (refusing symlinks and special files) and writes a
/// deterministic `.sgh` archive to `out_path`.
pub fn pack_sgh_dir(
    src_dir: &Path,
    out_path: &Path,
    options: SghPackOptions,
) -> Result<String, TrustError> {
    let root_meta = fs::symlink_metadata(src_dir)
        .map_err(|e| TrustError::io(format!("stat {}", src_dir.display()), e))?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(TrustError::InvalidArchive(format!(
            "source directory is missing or a symlink: {}",
            src_dir.display()
        )));
    }

    let mut files = BTreeMap::new();
    let mut total_bytes = 0u64;
    collect_dir_files(src_dir, "", &mut files, &mut total_bytes)?;
    pack_sgh_from_map(&files, out_path, options)
}

fn collect_dir_files(
    dir: &Path,
    prefix: &str,
    out: &mut BTreeMap<String, Vec<u8>>,
    total_bytes: &mut u64,
) -> Result<(), TrustError> {
    let mut entries = Vec::new();
    for ent in fs::read_dir(dir)
        .map_err(|e| TrustError::io(format!("read_dir {}", dir.display()), e))?
    {
        let ent = ent.map_err(|e| TrustError::io(format!("dir entry {}", dir.display()), e))?;
        entries.push(ent);
    }
    entries.sort_by_key(|e| e.file_name());

    for ent in entries {
        let name = ent
            .file_name()
            .into_string()
            .map_err(|_| TrustError::InvalidArchive("non-UTF-8 filename rejected".to_string()))?;
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let rel = validate_archive_rel_path(&rel)?;

        let path = ent.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| TrustError::io(format!("lstat {}", path.display()), e))?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            return Err(TrustError::InvalidArchive(format!(
                "symlink refused when packing .sgh: {rel:?}"
            )));
        }
        if ft.is_dir() {
            collect_dir_files(&path, &rel, out, total_bytes)?;
            continue;
        }
        if !ft.is_file() {
            return Err(TrustError::InvalidArchive(format!(
                "special file refused when packing .sgh: {rel:?}"
            )));
        }

        check_forbidden_extension(&rel)?;
        if out.len() >= SGH_MAX_ENTRIES {
            return Err(TrustError::InvalidArchive(format!(
                ".sgh package exceeds max entry count ({SGH_MAX_ENTRIES})"
            )));
        }

        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .map_err(|e| TrustError::io(format!("open {}", path.display()), e))?;
        let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
        file.take(SGH_MAX_SINGLE_FILE_BYTES.saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|e| TrustError::io(format!("read {}", path.display()), e))?;
        if buf.len() as u64 > SGH_MAX_SINGLE_FILE_BYTES {
            return Err(TrustError::InvalidArchive(format!(
                "entry {rel:?} exceeds single-file cap ({SGH_MAX_SINGLE_FILE_BYTES} bytes)"
            )));
        }
        *total_bytes = total_bytes
            .checked_add(buf.len() as u64)
            .ok_or_else(|| TrustError::InvalidArchive(".sgh size overflow".to_string()))?;
        if *total_bytes > SGH_MAX_EXTRACTED_BYTES {
            return Err(TrustError::InvalidArchive(format!(
                ".sgh uncompressed payload exceeds {SGH_MAX_EXTRACTED_BYTES} byte limit"
            )));
        }
        out.insert(rel, buf);
    }
    Ok(())
}

/// Inspects and verifies an in-memory `.sgh` (`tar.zst`) archive against `options` and `policy`.
pub fn inspect_sgh_bytes(
    archive_bytes: &[u8],
    options: SghPackOptions,
    policy: &TrustPolicy,
) -> Result<SghContents, TrustError> {
    let mut decoder = zstd::stream::read::Decoder::new(Cursor::new(archive_bytes))
        .map_err(|e| TrustError::InvalidArchive(format!("invalid zstd stream: {e}")))?;
    decoder
        .window_log_max(SGH_ZSTD_WINDOW_LOG_MAX)
        .map_err(|e| TrustError::InvalidArchive(format!("failed to set zstd window limit: {e}")))?;

    let capped = CappedReader::new(decoder, SGH_MAX_EXTRACTED_BYTES);
    let mut archive = Archive::new(capped);
    archive.set_preserve_permissions(false);
    archive.set_preserve_ownerships(false);
    archive.set_unpack_xattrs(false);

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower = BTreeSet::new();
    let mut entry_count = 0usize;
    let mut total_payload = 0u64;

    let entries = archive
        .entries()
        .map_err(|e| TrustError::InvalidArchive(format!("failed to read tar entries: {e}")))?;

    for ent_res in entries {
        entry_count += 1;
        if entry_count > SGH_MAX_ENTRIES {
            return Err(TrustError::InvalidArchive(format!(
                ".sgh archive exceeds max entry count ({SGH_MAX_ENTRIES})"
            )));
        }
        let mut entry = ent_res
            .map_err(|e| TrustError::InvalidArchive(format!("invalid tar entry: {e}")))?;

        let raw_path_bytes = entry.path_bytes();
        let raw_path = std::str::from_utf8(raw_path_bytes.as_ref()).map_err(|e| {
            TrustError::InvalidArchive(format!("non-UTF-8 tar entry path rejected: {e}"))
        })?;
        let trimmed_dir = raw_path.strip_suffix('/').unwrap_or(raw_path);

        let etype = entry.header().entry_type();
        if let Ok(mode) = entry.header().mode() {
            let ftype = mode & 0o170000;
            if ftype != 0 && ftype != 0o100000 && ftype != 0o040000 {
                return Err(TrustError::InvalidArchive(format!(
                    "special file mode ({ftype:#o}) refused in .sgh: {raw_path:?}"
                )));
            }
        }

        match etype {
            EntryType::Directory => {
                let _ = validate_archive_rel_path(trimmed_dir)?;
                continue;
            }
            EntryType::Regular => {}
            other => {
                return Err(TrustError::InvalidArchive(format!(
                    "unsafe tar entry type ({other:?}) refused in .sgh: {raw_path:?}"
                )));
            }
        }

        let rel = validate_archive_rel_path(raw_path)?;
        check_forbidden_extension(&rel)?;

        let lower = rel.to_ascii_lowercase();
        if !seen_lower.insert(lower) {
            return Err(TrustError::InvalidArchive(format!(
                "duplicate or case-colliding entry in .sgh: {rel:?}"
            )));
        }

        let declared_size = entry.header().size().map_err(|e| {
            TrustError::InvalidArchive(format!("invalid tar size header ({rel}): {e}"))
        })?;
        if declared_size > SGH_MAX_SINGLE_FILE_BYTES {
            return Err(TrustError::InvalidArchive(format!(
                "entry {rel:?} exceeds single-file cap ({SGH_MAX_SINGLE_FILE_BYTES} bytes)"
            )));
        }

        let mut data = Vec::with_capacity(declared_size.min(64 * 1024) as usize);
        let max_read = SGH_MAX_SINGLE_FILE_BYTES
            .min(SGH_MAX_EXTRACTED_BYTES.saturating_sub(total_payload));
        entry
            .by_ref()
            .take(max_read.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(|e| TrustError::InvalidArchive(format!("read tar entry ({rel}): {e}")))?;

        let actual_len = data.len() as u64;
        if actual_len > max_read {
            return Err(TrustError::InvalidArchive(format!(
                ".sgh entry {rel:?} exceeded extraction size limit"
            )));
        }
        if actual_len != declared_size {
            return Err(TrustError::InvalidArchive(format!(
                "tar entry {rel:?} size mismatch: header={declared_size}, actual={actual_len}"
            )));
        }

        total_payload = total_payload
            .checked_add(actual_len)
            .ok_or_else(|| TrustError::InvalidArchive(".sgh size overflow".to_string()))?;
        if total_payload > SGH_MAX_EXTRACTED_BYTES {
            return Err(TrustError::InvalidArchive(format!(
                ".sgh uncompressed payload exceeds {SGH_MAX_EXTRACTED_BYTES} byte limit"
            )));
        }

        files.insert(rel, data);
    }

    // Drain any trailing zstd bytes through CappedReader to catch padded bombs.
    let mut capped = archive.into_inner();
    let mut sink = [0u8; 4096];
    loop {
        match capped.read(&mut sink) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(TrustError::InvalidArchive(format!(
                    "trailing .sgh stream error: {e}"
                )));
            }
        }
    }

    let ValidatedPackage {
        recipe,
        recipe_lock,
        schema_lock,
        total_bytes: validated_bytes,
    } = validate_package_entries(&files, options)?;
    let payload_sha256 = compute_payload_sha256(&files);

    let (signature, trust_tier, signer_key_id) = if let Some(sig_bytes) = files.get(MANIFEST_SIG_FILE)
    {
        let env = SignatureEnvelope::parse_json(sig_bytes)?;
        let tier = verify_envelope_with_policy(&env, &payload_sha256, policy)?;
        let key_id = env.key_id.clone();
        (Some(env), tier, Some(key_id))
    } else {
        let tier = policy.enforce_unsigned()?;
        (None, tier, None)
    };

    let report = SghVerificationReport {
        trust_tier,
        payload_sha256,
        total_bytes: validated_bytes,
        file_count: files.len(),
        recipe_slug: recipe.as_ref().map(|r| r.meta.slug.clone()),
        signer_key_id,
    };

    Ok(SghContents {
        files,
        recipe,
        recipe_lock,
        schema_lock,
        signature,
        report,
    })
}

/// Opens a `.sgh` file without following symlinks and inspects/verifies it.
pub fn inspect_sgh_file(
    archive_path: &Path,
    options: SghPackOptions,
    policy: &TrustPolicy,
) -> Result<SghContents, TrustError> {
    let bytes = read_regular_no_follow(archive_path, SGH_MAX_EXTRACTED_BYTES)?;
    inspect_sgh_bytes(&bytes, options, policy)
}

/// Verifies a `.sgh` archive and safely extracts its regular files into `dst_dir`.
///
/// Nothing is written to `dst_dir` unless the entire archive, schema, forbidden-extension policy,
/// and signature verification succeed.
pub fn unpack_sgh_file(
    archive_path: &Path,
    dst_dir: &Path,
    options: SghPackOptions,
    policy: &TrustPolicy,
) -> Result<SghVerificationReport, TrustError> {
    let contents = inspect_sgh_file(archive_path, options, policy)?;

    fs::create_dir_all(dst_dir)
        .map_err(|e| TrustError::io(format!("create_dir_all {}", dst_dir.display()), e))?;
    let dst_real = fs::canonicalize(dst_dir)
        .map_err(|e| TrustError::io(format!("canonicalize {}", dst_dir.display()), e))?;

    // Anchor all writes to a dirfd opened with O_NOFOLLOW on the canonical
    // destination; intermediate dirs and the leaf are opened via openat
    // (mkdirat on ENOENT), so a parent swap after the checks cannot redirect
    // the write outside dst_real.
    use std::os::unix::fs::OpenOptionsExt;
    let dst_file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(&dst_real)
        .map_err(|e| TrustError::io(format!("open dirfd {}", dst_real.display()), e))?;
    let root_fd = std::os::fd::AsRawFd::as_raw_fd(&dst_file);
    for (rel, data) in &contents.files {
        let rel_path = Path::new(rel);
        ensure_no_symlink_components(&dst_real, rel_path)?;
        write_via_dirfd(root_fd, rel_path, data, &dst_real)?;
    }

    Ok(contents.report)
}

pub(crate) fn read_regular_no_follow(path: &Path, max_bytes: u64) -> Result<Vec<u8>, TrustError> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| TrustError::io(format!("lstat {}", path.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(TrustError::InvalidArchive(format!(
            "refusing non-regular or symlink file: {}",
            path.display()
        )));
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| TrustError::io(format!("open {}", path.display()), e))?;
    // Re-check on the opened fd (TOCTOU: lstat alone is not enough).
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(TrustError::InvalidArchive(format!(
            "opened fd is not a regular file: {}",
            path.display()
        )));
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| TrustError::io(format!("read {}", path.display()), e))?;
    if buf.len() as u64 > max_bytes {
        return Err(TrustError::InvalidArchive(format!(
            "file {} exceeds {max_bytes} byte limit",
            path.display()
        )));
    }
    Ok(buf)
}

pub(crate) fn ensure_no_symlink_components(base_real: &Path, rel: &Path) -> Result<(), TrustError> {
    let mut cur = base_real.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(name) = comp else {
            return Err(TrustError::InvalidArchive(format!(
                "unexpected path component in {}",
                rel.display()
            )));
        };
        cur.push(name);
        if let Ok(meta) = fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return Err(TrustError::InvalidArchive(format!(
                "symlink component rejected: {}",
                cur.display()
            )));
        }
    }
    Ok(())
}

fn write_via_dirfd(root_fd: libc::c_int, rel: &Path, data: &[u8], dst_real: &Path) -> Result<(), TrustError> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::fd::FromRawFd;
    let comps: Vec<std::ffi::OsString> = rel.components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_owned()),
            _ => None,
        })
        .collect();
    if comps.is_empty() {
        return Err(TrustError::InvalidArchive(format!("empty rel path under {}", dst_real.display())));
    }
    let mut parent_fd = root_fd;
    for comp in &comps[..comps.len() - 1] {
        let cstr = CString::new(comp.as_bytes()).map_err(|_| TrustError::InvalidArchive("NUL in path component".to_string()))?;
        // SAFETY: parent_fd is a live dirfd; cstr is valid.
        let mut fd = unsafe { libc::openat(parent_fd, cstr.as_ptr(), libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
        if fd < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            // SAFETY: mkdirat on the anchored parent fd.
            let rc = unsafe { libc::mkdirat(parent_fd, cstr.as_ptr(), 0o700) };
            if rc != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
                return Err(TrustError::io(format!("mkdirat {}", comp.display()), std::io::Error::last_os_error()));
            }
            fd = unsafe { libc::openat(parent_fd, cstr.as_ptr(), libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
        }
        if fd < 0 {
            return Err(TrustError::io(format!("openat dir {}", comp.display()), std::io::Error::last_os_error()));
        }
        if parent_fd != root_fd {
            unsafe { libc::close(parent_fd) };
        }
        parent_fd = fd;
    }
    let last = CString::new(comps.last().unwrap().as_bytes()).map_err(|_| TrustError::InvalidArchive("NUL in path component".to_string()))?;
    // SAFETY: parent_fd is a live dirfd; O_NOFOLLOW prevents leaf symlink swaps.
    let fd = unsafe {
        libc::openat(parent_fd, last.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o644)
    };
    if fd < 0 {
        if parent_fd != root_fd { unsafe { libc::close(parent_fd) }; }
        return Err(TrustError::io(format!("openat write {}", rel.display()), std::io::Error::last_os_error()));
    }
    // SAFETY: fd is a fresh owned descriptor from openat.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    let res = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    if parent_fd != root_fd { unsafe { libc::close(parent_fd) }; }
    res.map_err(|e| TrustError::io(format!("write {}", rel.display()), e))?;
    Ok(())
}

pub(crate) fn write_atomic_bytes(out_path: &Path, data: &[u8]) -> Result<(), TrustError> {
    let parent = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| TrustError::io(format!("create_dir_all {}", parent.display()), e))?;
    let mut tmp = NamedTempFile::new_in(parent)
        .map_err(|e| TrustError::io(format!("create temp file in {}", parent.display()), e))?;
    tmp.write_all(data)
        .map_err(|e| TrustError::io("write temp file", e))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| TrustError::io("sync temp file", e))?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))
        .map_err(|e| TrustError::io("chmod temp file", e))?;
    tmp.persist(out_path).map_err(|e| {
        TrustError::io(format!("persist {}", out_path.display()), e.error)
    })?;
    Ok(())
}

/// Ensures `path` resolves strictly inside `base_real` without traversing symlinks.
#[allow(dead_code)]
pub(crate) fn safe_join_existing_root(base_real: &Path, rel: &str) -> Result<PathBuf, TrustError> {
    let clean = validate_archive_rel_path(rel)?;
    let rel_path = Path::new(&clean);
    ensure_no_symlink_components(base_real, rel_path)?;
    Ok(base_real.join(rel_path))
}
