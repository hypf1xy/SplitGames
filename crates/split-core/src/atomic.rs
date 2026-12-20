use crate::paths::SplitPaths;
use crate::validate::{ValidationError, valid_slug};
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::Builder;

#[derive(Debug, thiserror::Error)]
pub enum AtomicError {
    #[error("Geçersiz hedef dosya yolu (üst dizin yok): {0}")]
    MissingParent(PathBuf),
    #[error(transparent)]
    Validation(#[from] ValidationError),
    #[error("G/Ç hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON hatası: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Geçici dosya kalıcılaştırılamadı: {0}")]
    Persist(#[from] tempfile::PersistError),
}

pub fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn atomic_write_bytes(path: &Path, data: &[u8], mode: u32) -> Result<(), AtomicError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| AtomicError::MissingParent(path.to_path_buf()))?;
    fs::create_dir_all(parent)?;

    let mut tmp = Builder::new().prefix(".tmp_").tempfile_in(parent)?;
    tmp.as_file_mut().write_all(data)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T, mode: u32) -> Result<(), AtomicError> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    atomic_write_bytes(path, &bytes, mode)
}

/// `core.py::save_game_json` eşleniği: `_` önekli iç anahtarları temizler ve yedek alır.
pub fn save_game_json<T: Serialize>(
    paths: &SplitPaths,
    slug: &str,
    value: &T,
) -> Result<Option<PathBuf>, AtomicError> {
    if !valid_slug(slug) {
        return Err(AtomicError::Validation(ValidationError::InvalidSlug(
            slug.to_string(),
        )));
    }
    let target = paths.game_json(slug);
    let mut backup_created = None;

    if target.is_file() {
        let backups = paths.backups_dir();
        fs::create_dir_all(&backups)?;
        let bak_path = backups.join(format!("{slug}.json.bak.{}", unix_timestamp()));
        fs::copy(&target, &bak_path)?;
        backup_created = Some(bak_path);
    }

    let cleaned = match serde_json::to_value(value)? {
        Value::Object(map) => {
            let filtered: Map<String, Value> = map
                .into_iter()
                .filter(|(k, _)| !k.starts_with('_'))
                .collect();
            Value::Object(filtered)
        }
        other => other,
    };

    atomic_write_json(&target, &cleaned, 0o644)?;
    Ok(backup_created)
}

/// Bozuk dosyayı kopyalayarak `<dosya>.corrupt.<ts>` olarak yedekler (orijinali ezmeden önce).
pub fn backup_corrupt_copy(path: &Path) -> Result<Option<PathBuf>, AtomicError> {
    if !path.is_file() {
        return Ok(None);
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ui.json".to_string());
    let backup_path = path.with_file_name(format!("{file_name}.corrupt.{}", unix_timestamp()));
    fs::copy(path, &backup_path)?;
    Ok(Some(backup_path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn atomic_write_respects_mode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fp = dir.path().join("sub/file.json");
        let payload = serde_json::json!({"ok": true});
        atomic_write_json(&fp, &payload, 0o600).expect("write");
        let mode = fs::metadata(&fp).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn save_game_json_strips_internal_keys_and_backs_up() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = SplitPaths::from_roots(dir.path(), dir.path(), dir.path(), dir.path());
        assert!(save_game_json(&paths, "../evil", &serde_json::json!({})).is_err());

        let mut map = BTreeMap::new();
        map.insert("name", serde_json::json!("Demo"));
        map.insert("_slug", serde_json::json!("demo"));
        assert!(save_game_json(&paths, "demo", &map).expect("first").is_none());

        let saved: Value =
            serde_json::from_slice(&fs::read(paths.game_json("demo")).expect("read")).expect("json");
        assert!(saved.get("_slug").is_none());
        assert_eq!(saved["name"], "Demo");

        let bak = save_game_json(&paths, "demo", &map)
            .expect("second")
            .expect("expected backup");
        assert!(bak.is_file());
    }
}
