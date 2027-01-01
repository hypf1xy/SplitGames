//! Save-directory snapshot, SHA-256 diff, and backup-first rollback guard.
//!
//! Snapshots live under `<snapshots_root>/<game_id>/<timestamp[-n]>/`:
//! - `manifest.json`: schema version, UTC timestamp, label, and SHA-256 map.
//! - `files/<relative_path>`: copied regular files (kept separate from `manifest.json`
//!   so a game's own `manifest.json` can never collide with guard metadata).
//!
//! Symlinks and special files (FIFOs, sockets, device nodes) are refused.

use crate::atomic::{AtomicError, atomic_write_json, unix_timestamp};
use crate::sha256::{Sha256Hasher, sha256_hex, sha256_reader_hex};
use crate::validate::valid_slug;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

pub const MANIFEST_SCHEMA_VER: u32 = 1;
pub const MANIFEST_FILE_NAME: &str = "manifest.json";
pub const FILES_DIR_NAME: &str = "files";
pub const MAX_SAVE_FILE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavePolicy {
    KeepIsolated,
    CommitMaster(u8),
    Rollback,
    DiffReview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub sha256: String,
    pub size: u64,
    pub mode: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub schema_ver: u32,
    pub game_id: String,
    pub label: String,
    pub created_unix: u64,
    pub files: BTreeMap<String, SnapshotFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffReport {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
}

impl DiffReport {
    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.added.is_empty() || !self.modified.is_empty() || !self.removed.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitReport {
    pub backup_snapshot: Option<PathBuf>,
    pub applied: usize,
    pub removed: usize,
    pub diff: DiffReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollbackReport {
    pub safety_backup: Option<PathBuf>,
    pub restored: usize,
    pub removed: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveGuardError {
    #[error("Geçersiz game_id: {0}")]
    InvalidGameId(String),
    #[error("Geçersiz göreli kayıt yolu: {0}")]
    InvalidRelativePath(String),
    #[error("UTF-8 olmayan dosya yolu reddedildi: {0}")]
    NonUtf8Path(PathBuf),
    #[error("Sembolik bağlantı reddedildi: {0}")]
    SymlinkRefused(PathBuf),
    #[error("Desteklenmeyen dosya türü (yalnızca normal dosya/dizin): {0}")]
    UnsupportedFileType(PathBuf),
    #[error("Dosya güvenlik boyut sınırını aştı ({size} > {limit} bayt): {path}")]
    FileTooLarge {
        path: PathBuf,
        size: u64,
        limit: u64,
    },
    #[error("Desteklenmeyen snapshot şema sürümü: {0}")]
    UnsupportedSchema(u32),
    #[error("Snapshot bulunamadı: {0}")]
    SnapshotNotFound(PathBuf),
    #[error("Snapshot dosyası eksik: {0}")]
    MissingSnapshotFile(PathBuf),
    #[error("SHA-256 doğrulaması başarısız ({path}): beklenen={expected}, bulunan={actual}")]
    IntegrityMismatch {
        path: String,
        expected: String,
        actual: String,
    },
    #[error(transparent)]
    Atomic(#[from] AtomicError),
    #[error("G/Ç hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON hatası: {0}")]
    Json(#[from] serde_json::Error),
}

fn validate_game_id(game_id: &str) -> Result<(), SaveGuardError> {
    if !valid_slug(game_id) {
        return Err(SaveGuardError::InvalidGameId(game_id.to_owned()));
    }
    Ok(())
}

fn validate_rel_key(rel: &str) -> Result<PathBuf, SaveGuardError> {
    if rel.is_empty() || rel.contains('\0') {
        return Err(SaveGuardError::InvalidRelativePath(rel.to_owned()));
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(SaveGuardError::InvalidRelativePath(rel.to_owned()));
    }
    let mut normalized = PathBuf::new();
    let mut count = 0usize;
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| SaveGuardError::InvalidRelativePath(rel.to_owned()))?;
                if s.is_empty() || s.contains('/') || s.contains('\\') {
                    return Err(SaveGuardError::InvalidRelativePath(rel.to_owned()));
                }
                normalized.push(s);
                count += 1;
            }
            _ => return Err(SaveGuardError::InvalidRelativePath(rel.to_owned())),
        }
    }
    if count == 0 {
        return Err(SaveGuardError::InvalidRelativePath(rel.to_owned()));
    }
    Ok(normalized)
}

fn read_regular_file_checked(path: &Path) -> Result<(Vec<u8>, u32), SaveGuardError> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(nix::libc::ELOOP) {
                SaveGuardError::SymlinkRefused(path.to_path_buf())
            } else {
                SaveGuardError::from(e)
            }
        })?;
    let meta = f.metadata()?;
    if !meta.file_type().is_file() {
        return Err(SaveGuardError::UnsupportedFileType(path.to_path_buf()));
    }
    let size = meta.len();
    if size > MAX_SAVE_FILE_BYTES {
        return Err(SaveGuardError::FileTooLarge {
            path: path.to_path_buf(),
            size,
            limit: MAX_SAVE_FILE_BYTES,
        });
    }
    let mode = (meta.permissions().mode() & 0o777) | 0o600;
    let mut data = Vec::with_capacity(size.min(64 * 1024) as usize);
    f.take(MAX_SAVE_FILE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_SAVE_FILE_BYTES {
        return Err(SaveGuardError::FileTooLarge {
            path: path.to_path_buf(),
            size: data.len() as u64,
            limit: MAX_SAVE_FILE_BYTES,
        });
    }
    Ok((data, mode))
}

fn collect_dir_entries(root: &Path) -> Result<BTreeMap<String, SnapshotFile>, SaveGuardError> {
    let mut out = BTreeMap::new();
    match fs::symlink_metadata(root) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SaveGuardError::SymlinkRefused(root.to_path_buf()));
            }
            if !meta.file_type().is_dir() {
                return Err(SaveGuardError::UnsupportedFileType(root.to_path_buf()));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    }
    walk_dir_recursive(root, root, &mut out)?;
    Ok(out)
}

fn walk_dir_recursive(
    root: &Path,
    current: &Path,
    out: &mut BTreeMap<String, SnapshotFile>,
) -> Result<(), SaveGuardError> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(current)? {
        entries.push(entry?.path());
    }
    entries.sort();

    for path in entries {
        let meta = fs::symlink_metadata(&path)?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            return Err(SaveGuardError::SymlinkRefused(path));
        }
        if ft.is_dir() {
            walk_dir_recursive(root, &path, out)?;
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| SaveGuardError::InvalidRelativePath(path.display().to_string()))?;
            let mut parts = Vec::new();
            for comp in rel.components() {
                match comp {
                    Component::Normal(seg) => {
                        let s = seg
                            .to_str()
                            .ok_or_else(|| SaveGuardError::NonUtf8Path(path.clone()))?;
                        parts.push(s);
                    }
                    _ => {
                        return Err(SaveGuardError::InvalidRelativePath(
                            rel.display().to_string(),
                        ));
                    }
                }
            }
            let key = parts.join("/");
            validate_rel_key(&key)?;
            let (data, mode) = read_regular_file_checked(&path)?;
            out.insert(
                key,
                SnapshotFile {
                    sha256: sha256_hex(&data),
                    size: data.len() as u64,
                    mode,
                },
            );
        } else {
            return Err(SaveGuardError::UnsupportedFileType(path));
        }
    }
    Ok(())
}

fn allocate_snapshot_dir(
    snapshots_root: &Path,
    game_id: &str,
    created_unix: u64,
) -> Result<PathBuf, SaveGuardError> {
    let game_dir = snapshots_root.join(game_id);
    fs::create_dir_all(&game_dir)?;
    if fs::symlink_metadata(&game_dir)?.file_type().is_symlink() {
        return Err(SaveGuardError::SymlinkRefused(game_dir));
    }
    let base = game_dir.join(created_unix.to_string());
    match fs::create_dir(&base) {
        Ok(()) => return Ok(base),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    for n in 1u32..=9999 {
        let cand = game_dir.join(format!("{created_unix}-{n}"));
        match fs::create_dir(&cand) {
            Ok(()) => return Ok(cand),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(SaveGuardError::Io(std::io::Error::new(
        ErrorKind::AlreadyExists,
        "Aynı saniye içinde çok fazla snapshot oluşturuldu",
    )))
}

fn streaming_sha256(path: &Path) -> Result<String, SaveGuardError> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(SaveGuardError::from)?;
    if !f.metadata()?.file_type().is_file() {
        return Err(SaveGuardError::UnsupportedFileType(path.to_path_buf()));
    }
    Ok(sha256_reader_hex(&mut f, MAX_SAVE_FILE_BYTES)?)
}

fn copy_and_verify(
    src: &Path,
    dst: &Path,
    rel_key: &str,
    expected_sha256: &str,
    mode: u32,
) -> Result<(), SaveGuardError> {
    // Stream-copy in chunks, hashing the source once as it is written
    // (no 256 MiB Vec materialization, no double read of the source).
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    let mut src_f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(src)
        .map_err(SaveGuardError::from)?;
    if !src_f.metadata()?.file_type().is_file() {
        return Err(SaveGuardError::UnsupportedFileType(src.to_path_buf()));
    }
    if src_f.metadata()?.len() > MAX_SAVE_FILE_BYTES {
        return Err(SaveGuardError::FileTooLarge {
            path: src.to_path_buf(),
            size: src_f.metadata()?.len(),
            limit: MAX_SAVE_FILE_BYTES,
        });
    }
    let safe_mode = if (mode & 0o777) == 0 { 0o600 } else { mode & 0o777 };
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut dst_f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .custom_flags(nix::libc::O_CLOEXEC)
        .mode(safe_mode)
        .open(dst)
        .map_err(SaveGuardError::from)?;
    let mut hasher = Sha256Hasher::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = src_f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_SAVE_FILE_BYTES {
            return Err(SaveGuardError::FileTooLarge {
                path: src.to_path_buf(),
                size: total,
                limit: MAX_SAVE_FILE_BYTES,
            });
        }
        hasher.update(&buf[..n]);
        dst_f.write_all(&buf[..n])?;
    }
    dst_f.sync_all()?;
    drop(dst_f);
    let actual = hasher.finalize_hex();
    if actual != expected_sha256 {
        return Err(SaveGuardError::IntegrityMismatch {
            path: rel_key.to_owned(),
            expected: expected_sha256.to_owned(),
            actual,
        });
    }
    // Verify the written file by streaming hash (bounded memory).
    let actual_dst = streaming_sha256(dst)?;
    if actual_dst != expected_sha256 {
        return Err(SaveGuardError::IntegrityMismatch {
            path: rel_key.to_owned(),
            expected: expected_sha256.to_owned(),
            actual: actual_dst,
        });
    }
    Ok(())
}

fn lock_save_guard(root: &Path, game_id: &str) -> Result<nix::fcntl::Flock<std::fs::File>, SaveGuardError> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(root)?;
    let fp = root.join(format!(".{game_id}.lock"));
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .mode(0o600)
        .open(fp)
        .map_err(SaveGuardError::from)?;
    let guard = nix::fcntl::Flock::lock(file, nix::fcntl::FlockArg::LockExclusive)
        .map_err(|(_, e)| SaveGuardError::Io(std::io::Error::from(e)))?;
    Ok(guard)
}

/// Computes a deterministic SHA-256 diff from `master_dir` (baseline) to `candidate_dir`.
pub fn diff_dirs(master_dir: &Path, candidate_dir: &Path) -> Result<DiffReport, SaveGuardError> {
    let base = collect_dir_entries(master_dir)?;
    let cand = collect_dir_entries(candidate_dir)?;
    let mut report = DiffReport::default();

    for (key, cand_meta) in &cand {
        match base.get(key) {
            None => report.added.push(key.clone()),
            Some(base_meta) if base_meta.sha256 != cand_meta.sha256 => {
                report.modified.push(key.clone());
            }
            Some(_) => report.unchanged.push(key.clone()),
        }
    }
    for key in base.keys() {
        if !cand.contains_key(key) {
            report.removed.push(key.clone());
        }
    }
    Ok(report)
}

/// Creates a verified snapshot of `source_dir` under `<snapshots_root>/<game_id>/<ts[-n]>/`.
pub fn create_snapshot(
    snapshots_root: &Path,
    game_id: &str,
    source_dir: &Path,
    label: &str,
) -> Result<(PathBuf, SnapshotManifest), SaveGuardError> {
    validate_game_id(game_id)?;
    let _guard = lock_save_guard(snapshots_root, game_id)?;
    create_snapshot_inner(snapshots_root, game_id, source_dir, label)
}

fn create_snapshot_inner(
    snapshots_root: &Path,
    game_id: &str,
    source_dir: &Path,
    label: &str,
) -> Result<(PathBuf, SnapshotManifest), SaveGuardError> {
    validate_game_id(game_id)?;
    let entries = collect_dir_entries(source_dir)?;
    let created_unix = unix_timestamp();
    let snap_dir = allocate_snapshot_dir(snapshots_root, game_id, created_unix)?;
    struct PartialSnapGuard(Option<PathBuf>);
    impl Drop for PartialSnapGuard {
        fn drop(&mut self) {
            if let Some(ref p) = self.0 {
                let _ = fs::remove_dir_all(p);
            }
        }
    }
    let mut cleanup_guard = PartialSnapGuard(Some(snap_dir.clone()));
    let files_dir = snap_dir.join(FILES_DIR_NAME);
    fs::create_dir_all(&files_dir)?;

    for (rel_key, meta) in &entries {
        let rel_path = validate_rel_key(rel_key)?;
        copy_and_verify(
            &source_dir.join(&rel_path),
            &files_dir.join(&rel_path),
            rel_key,
            &meta.sha256,
            meta.mode,
        )?;
    }

    let manifest = SnapshotManifest {
        schema_ver: MANIFEST_SCHEMA_VER,
        game_id: game_id.to_owned(),
        label: label.to_owned(),
        created_unix,
        files: entries,
    };
    atomic_write_json(&snap_dir.join(MANIFEST_FILE_NAME), &manifest, 0o600)?;
    cleanup_guard.0 = None;
    Ok((snap_dir, manifest))
}

/// Validates a snapshot manifest and verifies every archived file's SHA-256 digest.
pub fn verify_snapshot(snapshot_dir: &Path) -> Result<SnapshotManifest, SaveGuardError> {
    match fs::symlink_metadata(snapshot_dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(SaveGuardError::SymlinkRefused(snapshot_dir.to_path_buf()));
        }
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) | Err(_) => return Err(SaveGuardError::SnapshotNotFound(snapshot_dir.to_path_buf())),
    }
    let manifest_path = snapshot_dir.join(MANIFEST_FILE_NAME);
    match fs::symlink_metadata(&manifest_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(SaveGuardError::SymlinkRefused(manifest_path));
        }
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) | Err(_) => return Err(SaveGuardError::SnapshotNotFound(snapshot_dir.to_path_buf())),
    }
    let (raw, _) = read_regular_file_checked(&manifest_path)?;
    let manifest: SnapshotManifest = serde_json::from_slice(&raw)?;
    if manifest.schema_ver != MANIFEST_SCHEMA_VER {
        return Err(SaveGuardError::UnsupportedSchema(manifest.schema_ver));
    }
    validate_game_id(&manifest.game_id)?;

    let files_dir = snapshot_dir.join(FILES_DIR_NAME);
    if !manifest.files.is_empty() {
        match fs::symlink_metadata(&files_dir) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SaveGuardError::SymlinkRefused(files_dir));
            }
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => return Err(SaveGuardError::UnsupportedFileType(files_dir)),
            Err(_) => return Err(SaveGuardError::MissingSnapshotFile(files_dir)),
        }
    }

    for (rel_key, expected) in &manifest.files {
        let rel_path = validate_rel_key(rel_key)?;
        let fp = files_dir.join(&rel_path);
        match fs::symlink_metadata(&fp) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SaveGuardError::SymlinkRefused(fp));
            }
            Ok(_) => {}
            Err(_) => return Err(SaveGuardError::MissingSnapshotFile(fp)),
        }
        let (data, _) = read_regular_file_checked(&fp)?;
        let actual = sha256_hex(&data);
        if actual != expected.sha256 {
            return Err(SaveGuardError::IntegrityMismatch {
                path: rel_key.clone(),
                expected: expected.sha256.clone(),
                actual,
            });
        }
    }
    if fs::symlink_metadata(&files_dir).is_ok() {
        let actual_entries = collect_dir_entries(&files_dir)?;
        for extra_key in actual_entries.keys() {
            if !manifest.files.contains_key(extra_key) {
                return Err(SaveGuardError::IntegrityMismatch {
                    path: extra_key.clone(),
                    expected: "<absent>".to_owned(),
                    actual: "<unexpected extra file>".to_owned(),
                });
            }
        }
    }
    Ok(manifest)
}

/// Promotes changes from `slot_dir` into `master_dir` after taking a verified backup snapshot.
///
/// Files present only in `master_dir` are preserved unless `prune_removed` is `true`.
pub fn commit_master(
    snapshots_root: &Path,
    game_id: &str,
    master_dir: &Path,
    slot_dir: &Path,
    prune_removed: bool,
) -> Result<CommitReport, SaveGuardError> {
    validate_game_id(game_id)?;
    let diff = diff_dirs(master_dir, slot_dir)?;
    if !diff.has_changes() {
        return Ok(CommitReport {
            backup_snapshot: None,
            applied: 0,
            removed: 0,
            diff,
        });
    }

    let slot_entries = collect_dir_entries(slot_dir)?;
    let _guard = lock_save_guard(snapshots_root, game_id)?;
    let (backup_dir, _) = create_snapshot_inner(snapshots_root, game_id, master_dir, "pre-commit")?;
    verify_snapshot(&backup_dir)?;
    if fs::symlink_metadata(master_dir)?.file_type().is_symlink() {
        return Err(SaveGuardError::SymlinkRefused(master_dir.to_path_buf()));
    }
    let master_real = fs::canonicalize(master_dir)?;

    let mut applied = 0usize;
    for key in diff.added.iter().chain(diff.modified.iter()) {
        if let Some(meta) = slot_entries.get(key) {
            let rel_path = validate_rel_key(key)?;
            crate::archive::ensure_no_symlink_components(&master_real, &rel_path)
                .map_err(|_| SaveGuardError::SymlinkRefused(master_real.join(&rel_path)))?;
            copy_and_verify(
                &slot_dir.join(&rel_path),
                &master_real.join(&rel_path),
                key,
                &meta.sha256,
                meta.mode,
            )?;
            applied += 1;
        }
    }

    let mut removed = 0usize;
    if prune_removed {
        for key in &diff.removed {
            let rel_path = validate_rel_key(key)?;
            crate::archive::ensure_no_symlink_components(&master_real, &rel_path)
                .map_err(|_| SaveGuardError::SymlinkRefused(master_real.join(&rel_path)))?;
            let target = master_real.join(&rel_path);
            if let Ok(meta) = fs::symlink_metadata(&target)
                && !meta.file_type().is_symlink()
                && meta.file_type().is_file()
            {
                fs::remove_file(&target)?;
                removed += 1;
            }
        }
    }

    Ok(CommitReport {
        backup_snapshot: Some(backup_dir),
        applied,
        removed,
        diff,
    })
}

/// Restores `master_dir` from a verified snapshot after capturing a `pre-rollback` backup.
pub fn rollback_to_snapshot(
    snapshots_root: &Path,
    game_id: &str,
    master_dir: &Path,
    snapshot_dir: &Path,
    prune_extra: bool,
) -> Result<RollbackReport, SaveGuardError> {
    validate_game_id(game_id)?;
    let manifest = verify_snapshot(snapshot_dir)?;
    if manifest.game_id != game_id {
        return Err(SaveGuardError::IntegrityMismatch {
            path: MANIFEST_FILE_NAME.to_owned(),
            expected: game_id.to_owned(),
            actual: manifest.game_id,
        });
    }

    let safety_backup = if master_dir.exists() {
        let _guard = lock_save_guard(snapshots_root, game_id)?;
        let (bak, _) = create_snapshot_inner(snapshots_root, game_id, master_dir, "pre-rollback")?;
        verify_snapshot(&bak)?;
        Some(bak)
    } else {
        None
    };

    let current_entries = collect_dir_entries(master_dir)?;
    fs::create_dir_all(master_dir)?;
    if fs::symlink_metadata(master_dir)?.file_type().is_symlink() {
        return Err(SaveGuardError::SymlinkRefused(master_dir.to_path_buf()));
    }
    let master_real = fs::canonicalize(master_dir)?;
    let files_dir = snapshot_dir.join(FILES_DIR_NAME);
    let mut restored = 0usize;
    for (rel_key, meta) in &manifest.files {
        let rel_path = validate_rel_key(rel_key)?;
        crate::archive::ensure_no_symlink_components(&master_real, &rel_path)
            .map_err(|_| SaveGuardError::SymlinkRefused(master_real.join(&rel_path)))?;
        copy_and_verify(
            &files_dir.join(&rel_path),
            &master_real.join(&rel_path),
            rel_key,
            &meta.sha256,
            meta.mode,
        )?;
        restored += 1;
    }

    let mut removed = 0usize;
    if prune_extra {
        for key in current_entries.keys() {
            if !manifest.files.contains_key(key) {
                let rel_path = validate_rel_key(key)?;
                crate::archive::ensure_no_symlink_components(&master_real, &rel_path)
                    .map_err(|_| SaveGuardError::SymlinkRefused(master_real.join(&rel_path)))?;
                let target = master_real.join(&rel_path);
                if let Ok(meta) = fs::symlink_metadata(&target)
                    && !meta.file_type().is_symlink()
                    && meta.file_type().is_file()
                {
                    fs::remove_file(&target)?;
                    removed += 1;
                }
            }
        }
    }

    Ok(RollbackReport {
        safety_backup,
        restored,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn snapshot_and_diff_detect_added_modified_removed() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let snaps = tmp.path().join("snaps");
        let master = tmp.path().join("master");
        let slot = tmp.path().join("slot");

        fs::create_dir_all(master.join("sub")).expect("mkdir master");
        fs::create_dir_all(slot.join("sub")).expect("mkdir slot");

        fs::write(master.join("same.dat"), b"keep").expect("write");
        fs::write(slot.join("same.dat"), b"keep").expect("write");
        fs::write(master.join("edit.dat"), b"v1").expect("write");
        fs::write(slot.join("edit.dat"), b"v2").expect("write");
        fs::write(master.join("gone.dat"), b"old").expect("write");
        fs::write(slot.join("sub/new.dat"), b"fresh").expect("write");

        let diff = diff_dirs(&master, &slot).expect("diff");
        assert_eq!(diff.added, vec!["sub/new.dat"]);
        assert_eq!(diff.modified, vec!["edit.dat"]);
        assert_eq!(diff.removed, vec!["gone.dat"]);
        assert_eq!(diff.unchanged, vec!["same.dat"]);

        let (snap_dir, manifest) =
            create_snapshot(&snaps, "demo-game", &master, "baseline").expect("snap");
        assert_eq!(manifest.files.len(), 3);
        let verified = verify_snapshot(&snap_dir).expect("verify");
        assert_eq!(verified, manifest);
    }

    #[test]
    fn commit_master_backs_up_before_overwriting_and_rolls_back() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let snaps = tmp.path().join("snaps");
        let master = tmp.path().join("master");
        let slot = tmp.path().join("slot");

        fs::create_dir_all(&master).expect("mkdir");
        fs::create_dir_all(&slot).expect("mkdir");
        fs::write(master.join("slot1.sav"), b"master-v1").expect("write");
        fs::write(slot.join("slot1.sav"), b"player-v2").expect("write");
        fs::write(slot.join("extra.sav"), b"bonus").expect("write");

        let commit = commit_master(&snaps, "coop_game", &master, &slot, false).expect("commit");
        assert_eq!(commit.applied, 2);
        assert_eq!(commit.removed, 0);
        let backup = commit.backup_snapshot.expect("backup must exist");
        assert_eq!(
            fs::read(master.join("slot1.sav")).expect("read").as_slice(),
            b"player-v2"
        );
        assert_eq!(
            fs::read(master.join("extra.sav")).expect("read").as_slice(),
            b"bonus"
        );

        let rb =
            rollback_to_snapshot(&snaps, "coop_game", &master, &backup, true).expect("rollback");
        assert_eq!(rb.restored, 1);
        assert_eq!(rb.removed, 1);
        assert!(rb.safety_backup.is_some());
        assert_eq!(
            fs::read(master.join("slot1.sav")).expect("read").as_slice(),
            b"master-v1"
        );
        assert!(!master.join("extra.sav").exists());
    }

    #[test]
    fn detects_tampering_refuses_symlinks_and_bad_game_id() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let snaps = tmp.path().join("snaps");
        let master = tmp.path().join("master");
        fs::create_dir_all(&master).expect("mkdir");
        fs::write(master.join("save.bin"), b"integrity").expect("write");

        assert!(matches!(
            create_snapshot(&snaps, "../evil", &master, "bad"),
            Err(SaveGuardError::InvalidGameId(_))
        ));

        let (snap_dir, _) = create_snapshot(&snaps, "safe-id", &master, "init").expect("snap");
        fs::write(snap_dir.join("files/save.bin"), b"corrupted").expect("tamper");
        assert!(matches!(
            verify_snapshot(&snap_dir),
            Err(SaveGuardError::IntegrityMismatch { .. })
        ));

        let sym_target = tmp.path().join("outside.txt");
        fs::write(&sym_target, b"secret").expect("write");
        symlink(&sym_target, master.join("evil-link")).expect("symlink");
        assert!(matches!(
            create_snapshot(&snaps, "safe-id", &master, "sym"),
            Err(SaveGuardError::SymlinkRefused(_))
        ));

        let (good_snap, _) = create_snapshot(&snaps, "game-a", &tmp.path().join("empty"), "a")
            .expect("snap a");
        assert!(matches!(
            rollback_to_snapshot(&snaps, "game-b", &tmp.path().join("out-b"), &good_snap, false),
            Err(SaveGuardError::IntegrityMismatch { .. })
        ));
    }

    #[test]
    fn rapid_snapshots_do_not_collide() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let snaps = tmp.path().join("snaps");
        let master = tmp.path().join("master");
        fs::create_dir_all(&master).expect("mkdir");
        fs::write(master.join("a.sav"), b"1").expect("write");

        let (s1, _) = create_snapshot(&snaps, "rapid", &master, "first").expect("s1");
        let (s2, _) = create_snapshot(&snaps, "rapid", &master, "second").expect("s2");
        assert_ne!(s1, s2);
        assert!(s1.is_dir() && s2.is_dir());
    }
}
