//! `split-backup`: sanitized `tar.zst` export/import/list of SplitGames configs.

use crate::archive::{ensure_no_symlink_components, safe_join, validate_rel_path};
use crate::paths::SplitPaths;
use crate::sysutil::write_atomic;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tar::{Archive, Builder, EntryType, Header};
use tempfile::NamedTempFile;

const BACKUP_FORMAT: &str = "splitgames-backup-v1";
const BACKUP_MAX_ENTRIES: usize = 5_000;
const BACKUP_MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const BACKUP_MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
const ZSTD_WINDOW_LOG_MAX: u32 = 27; // 128 MiB cap against crafted window bombs
const ZSTD_LEVEL: i32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackupManifest {
    format: String,
    version: String,
    created_unix: u64,
    files: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub written: usize,
    pub skipped_existing: usize,
    pub total_bytes: u64,
}

fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| !m.file_type().is_symlink() && m.is_file())
        .unwrap_or(false)
}

fn push_if_file(out: &mut Vec<(String, PathBuf)>, archive_rel: String, path: PathBuf) {
    if is_regular_non_symlink(&path) {
        out.push((archive_rel, path));
    }
}

fn collect_backup_files(paths: &SplitPaths) -> Vec<(String, PathBuf)> {
    let mut items = Vec::new();
    let root = paths.split_root();

    push_if_file(
        &mut items,
        "split-screen/pad_order.json".to_string(),
        root.join("pad_order.json"),
    );

    if let Ok(rd) = fs::read_dir(paths.games_dir()) {
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".json")
                && crate::validate::valid_slug(stem)
            {
                push_if_file(&mut items, format!("split-screen/games/{name}"), p);
            }
        }
    }

    if let Ok(rd) = fs::read_dir(paths.handlers_dir()) {
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".json")
                && crate::validate::valid_slug(stem)
            {
                push_if_file(&mut items, format!("split-screen/handlers/{name}"), p);
            }
        }
    }

    if let Ok(rd) = fs::read_dir(paths.profiles_dir()) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let pname = entry.file_name().to_string_lossy().into_owned();
            if !is_valid_backup_segment(&pname) {
                continue;
            }
            let pdir = entry.path();
            for rel in [
                "steam/settings/configs.user.ini",
                "windata/AppData/Roaming/GSE Saves/settings/configs.user.ini",
                "linuxdata/home/.local/share/GSE Saves/settings/configs.user.ini",
            ] {
                push_if_file(
                    &mut items,
                    format!("split-screen/profiles/{pname}/{rel}"),
                    pdir.join(rel),
                );
            }
        }
    }

    push_if_file(
        &mut items,
        "config/split-gui/ui.json".to_string(),
        paths.ui_json(),
    );

    items.sort_by(|a, b| a.0.cmp(&b.0));
    items
}

fn append_bytes<W: Write>(builder: &mut Builder<W>, rel: &str, data: &[u8]) -> Result<(), String> {
    let mut hdr = Header::new_gnu();
    hdr.set_entry_type(EntryType::Regular);
    hdr.set_size(data.len() as u64);
    hdr.set_mode(0o600);
    hdr.set_cksum();
    builder
        .append_data(&mut hdr, rel, data)
        .map_err(|e| format!("tar append failed ({rel}): {e}"))
}

pub fn export_backup(paths: &SplitPaths, out_path: &Path) -> Result<usize, String> {
    let items = collect_backup_files(paths);
    let parent = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;

    let tmp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o600));
    }

    let file = tmp.reopen().map_err(|e| e.to_string())?;
    let encoder = zstd::stream::write::Encoder::new(file, ZSTD_LEVEL)
        .map_err(|e| format!("zstd encoder init failed: {e}"))?;
    let mut tar = Builder::new(encoder);

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let manifest = BackupManifest {
        format: BACKUP_FORMAT.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        created_unix: now,
        files: items.len(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    append_bytes(&mut tar, "manifest.json", &manifest_bytes)?;

    if items.len() > BACKUP_MAX_ENTRIES {
        return Err(format!("Backup exceeds max entry count ({BACKUP_MAX_ENTRIES})"));
    }
    let mut total_packed = manifest_bytes.len() as u64;
    for (rel, src) in &items {
        use std::os::unix::fs::OpenOptionsExt;
        let f = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
            .open(src)
        {
            Ok(f) => f,
            Err(e) if e.raw_os_error() == Some(nix::libc::ELOOP) => continue,
            Err(e) => return Err(format!("open {}: {e}", src.display())),
        };
        let meta = f.metadata().map_err(|e| e.to_string())?;
        if !meta.file_type().is_file() {
            continue;
        }
        if meta.len() > BACKUP_MAX_FILE_BYTES {
            return Err(format!(
                "Refusing to pack oversized config file ({} bytes): {}",
                meta.len(),
                src.display()
            ));
        }
        let mut data = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
        f.take(BACKUP_MAX_FILE_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|e| format!("read {}: {e}", src.display()))?;
        if data.len() as u64 > BACKUP_MAX_FILE_BYTES {
            return Err(format!("Config file grew beyond size cap: {}", src.display()));
        }
        total_packed = total_packed
            .checked_add(data.len() as u64)
            .ok_or_else(|| "Backup size overflow".to_string())?;
        if total_packed > BACKUP_MAX_TOTAL_BYTES {
            return Err("Backup exceeds total size cap (128 MiB)".to_string());
        }
        append_bytes(&mut tar, rel, &data)?;
    }

    let encoder = tar
        .into_inner()
        .map_err(|e| format!("tar finish failed: {e}"))?;
    let out_file = encoder
        .finish()
        .map_err(|e| format!("zstd finish failed: {e}"))?;
    out_file.sync_all().map_err(|e| e.to_string())?;
    tmp.persist(out_path)
        .map_err(|e| format!("persist {}: {}", out_path.display(), e.error))?;
    Ok(items.len())
}

fn open_zstd_decoder(archive_path: &Path) -> Result<zstd::stream::read::Decoder<'static, io::BufReader<File>>, String> {
    if !is_regular_non_symlink(archive_path) {
        return Err(format!("Backup file not found or symlink: {}", archive_path.display()));
    }
    let f = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut dec = zstd::stream::read::Decoder::new(f)
        .map_err(|e| format!("Invalid zstd backup archive: {e}"))?;
    dec.window_log_max(ZSTD_WINDOW_LOG_MAX)
        .map_err(|e| format!("Failed to set zstd window limit: {e}"))?;
    Ok(dec)
}

fn is_valid_backup_segment(seg: &str) -> bool {
    !seg.is_empty() && !seg.starts_with('.') && seg != ".." && !seg.contains(['/', '\\', '\0'])
}

fn is_allowed_split_rel(sub: &str) -> bool {
    if sub == "pad_order.json" {
        return true;
    }
    let parts: Vec<&str> = sub.split('/').collect();
    match parts.as_slice() {
        ["games", name] | ["handlers", name] => {
            name.strip_suffix(".json")
                .is_some_and(crate::validate::valid_slug)
        }
        ["profiles", pname, "steam", "settings", "configs.user.ini"]
        | ["profiles", pname, "windata", "AppData", "Roaming", "GSE Saves", "settings", "configs.user.ini"]
        | ["profiles", pname, "linuxdata", "home", ".local", "share", "GSE Saves", "settings", "configs.user.ini"] => {
            is_valid_backup_segment(pname)
        }
        _ => false,
    }
}

fn resolve_backup_dest(paths: &SplitPaths, rel_str: &str) -> Result<Option<PathBuf>, String> {
    let rel = validate_rel_path(rel_str)?;
    let norm = rel.to_string_lossy().replace('\\', "/");
    if norm == "manifest.json" {
        return Ok(None);
    }
    if norm == "config/split-gui/ui.json" {
        ensure_no_symlink_components(&paths.config_home, Path::new("split-gui/ui.json"))?;
        return Ok(Some(paths.ui_json()));
    }
    if let Some(sub) = norm.strip_prefix("split-screen/") {
        if !is_allowed_split_rel(sub) {
            return Err(format!("Disallowed path in backup archive: {norm:?}"));
        }
        ensure_no_symlink_components(&paths.split_root(), Path::new(sub))?;
        return Ok(Some(safe_join(&paths.split_root(), sub)?));
    }
    Err(format!("Disallowed path in backup archive: {norm:?}"))
}

fn read_entry_capped<R: Read>(entry: &mut R, total: &mut u64) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    entry
        .take(BACKUP_MAX_FILE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading archive entry: {e}"))?;
    if buf.len() as u64 > BACKUP_MAX_FILE_BYTES {
        return Err("Backup entry exceeds per-file size cap (16 MiB)".to_string());
    }
    *total = total
        .checked_add(buf.len() as u64)
        .ok_or_else(|| "Backup size overflow".to_string())?;
    if *total > BACKUP_MAX_TOTAL_BYTES {
        return Err("Backup exceeds total extracted size cap (128 MiB)".to_string());
    }
    Ok(buf)
}

pub fn list_backup(archive_path: &Path) -> Result<Vec<(String, u64)>, String> {
    let dec = open_zstd_decoder(archive_path)?;
    let mut tar = Archive::new(dec);
    let mut out = Vec::new();
    let entries = tar
        .entries()
        .map_err(|e| format!("Invalid tar stream: {e}"))?;
    for (idx, item) in entries.enumerate() {
        if idx >= BACKUP_MAX_ENTRIES {
            return Err("Backup exceeds max entry count (5000)".to_string());
        }
        let entry = item.map_err(|e| format!("Corrupt tar entry: {e}"))?;
        let etype = entry.header().entry_type();
        if etype.is_dir() {
            continue;
        }
        if !etype.is_file() {
            return Err(format!("Unsupported entry type in backup: {etype:?}"));
        }
        let path_raw = entry
            .path()
            .map_err(|e| format!("Invalid entry path: {e}"))?
            .to_string_lossy()
            .into_owned();
        let rel = validate_rel_path(&path_raw)?
            .to_string_lossy()
            .replace('\\', "/");
        let sz = entry.header().size().map_err(|e| e.to_string())?;
        out.push((rel, sz));
    }
    Ok(out)
}

pub fn import_backup(
    paths: &SplitPaths,
    archive_path: &Path,
    dry_run: bool,
    force: bool,
) -> Result<ImportReport, String> {
    let dec = open_zstd_decoder(archive_path)?;
    let mut tar = Archive::new(dec);
    let mut report = ImportReport::default();
    let mut total_bytes = 0u64;
    let mut seen_manifest = false;
    let mut seen_dests: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut pending: Vec<(PathBuf, Vec<u8>)> = Vec::new();

    let entries = tar
        .entries()
        .map_err(|e| format!("Invalid tar stream: {e}"))?;
    for (idx, item) in entries.enumerate() {
        if idx >= BACKUP_MAX_ENTRIES {
            return Err("Backup exceeds max entry count (5000)".to_string());
        }
        let mut entry = item.map_err(|e| format!("Corrupt tar entry: {e}"))?;
        let etype = entry.header().entry_type();
        let path_raw = entry
            .path()
            .map_err(|e| format!("Invalid entry path: {e}"))?
            .to_string_lossy()
            .into_owned();
        if etype.is_dir() {
            let _ = validate_rel_path(&path_raw)?;
            continue;
        }
        if !etype.is_file() {
            return Err(format!("Refusing non-regular entry in backup: {path_raw:?} ({etype:?})"));
        }
        let declared = entry.header().size().map_err(|e| e.to_string())?;
        if declared > BACKUP_MAX_FILE_BYTES {
            return Err(format!("Refusing oversized entry ({declared} bytes): {path_raw:?}"));
        }

        let Some(dst) = resolve_backup_dest(paths, &path_raw)? else {
            let mbytes = read_entry_capped(&mut entry, &mut total_bytes)?;
            let m: BackupManifest = serde_json::from_slice(&mbytes)
                .map_err(|e| format!("Invalid manifest.json: {e}"))?;
            if m.format != BACKUP_FORMAT {
                return Err(format!("Unsupported backup format: {:?}", m.format));
            }
            if seen_manifest {
                return Err("Duplicate manifest.json in backup archive".to_string());
            }
            seen_manifest = true;
            continue;
        };

        if !seen_dests.insert(dst.clone()) {
            return Err(format!("Duplicate entry in backup archive: {path_raw:?}"));
        }
        let data = read_entry_capped(&mut entry, &mut total_bytes)?;
        if fs::symlink_metadata(&dst).is_ok() && !force {
            report.skipped_existing += 1;
            continue;
        }
        report.written += 1;
        report.total_bytes = report.total_bytes.saturating_add(data.len() as u64);
        if !dry_run {
            pending.push((dst, data));
        }
    }

    if !seen_manifest {
        return Err("Backup archive missing manifest.json".to_string());
    }
    if !dry_run {
        for (dst, data) in pending {
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            write_atomic(&dst, &data, 0o600).map_err(|e| e.to_string())?;
        }
    }

    Ok(report)
}

fn print_usage() {
    println!(
        "Usage:\n  split-backup export <out.tar.zst>\n  split-backup list <in.tar.zst>\n  split-backup import <in.tar.zst> [--dry-run] [--force]"
    );
}

pub fn cli_main(args: &[String]) -> i32 {
    let Ok(paths) = SplitPaths::from_env() else {
        eprintln!("ERROR: Failed to resolve XDG paths.");
        return 1;
    };
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return 1;
    };

    match cmd {
        "-h" | "--help" | "help" => {
            print_usage();
            0
        }
        "export" => {
            let Some(out) = args.get(1) else {
                print_usage();
                return 1;
            };
            match export_backup(&paths, Path::new(out)) {
                Ok(n) => {
                    println!("[split-backup] Exported {n} file(s) -> {out}");
                    0
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "list" => {
            let Some(inp) = args.get(1) else {
                print_usage();
                return 1;
            };
            match list_backup(Path::new(inp)) {
                Ok(entries) => {
                    for (rel, sz) in entries {
                        println!("{sz:>10}  {rel}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "import" => {
            let Some(inp) = args.get(1) else {
                print_usage();
                return 1;
            };
            let dry_run = args[2..].iter().any(|a| a == "--dry-run");
            let force = args[2..].iter().any(|a| a == "--force");
            match import_backup(&paths, Path::new(inp), dry_run, force) {
                Ok(rep) => {
                    let verb = if dry_run { "Would restore" } else { "Restored" };
                    println!(
                        "[split-backup] {verb} {} file(s) ({} bytes), skipped {} existing.",
                        rep.written, rep.total_bytes, rep.skipped_existing
                    );
                    0
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        _ => {
            print_usage();
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tempfile::tempdir;

    fn mk_paths(root: &Path) -> SplitPaths {
        SplitPaths {
            home: root.to_path_buf(),
            data_home: root.join(".local/share"),
            config_home: root.join(".config"),
            runtime_dir: root.join("run"),
        }
    }

    #[test]
    fn backup_export_list_and_import_round_trip() {
        let src_td = tempdir().unwrap();
        let src_paths = mk_paths(src_td.path());
        fs::create_dir_all(src_paths.games_dir()).unwrap();
        fs::create_dir_all(src_paths.handlers_dir()).unwrap();
        fs::create_dir_all(src_paths.profiles_dir().join("Player1/steam/settings")).unwrap();
        fs::create_dir_all(src_paths.gui_config_dir()).unwrap();
        fs::write(src_paths.split_root().join("pad_order.json"), "[]\n").unwrap();
        fs::write(src_paths.games_dir().join("demo.json"), r#"{"name":"Demo"}"#).unwrap();
        fs::write(src_paths.handlers_dir().join("demo.json"), r#"{"patches":[]}"#).unwrap();
        fs::write(
            src_paths.profiles_dir().join("Player1/steam/settings/configs.user.ini"),
            "[user::general]\naccount_name=Player1\n",
        )
        .unwrap();
        fs::write(src_paths.ui_json(), r#"{"theme":"dark"}"#).unwrap();

        let archive = src_td.path().join("backup.tar.zst");
        let count = export_backup(&src_paths, &archive).expect("export");
        assert_eq!(count, 5);

        let listed = list_backup(&archive).expect("list");
        assert_eq!(listed.len(), 6); // 5 files + manifest.json

        let dst_td = tempdir().unwrap();
        let dst_paths = mk_paths(dst_td.path());
        let dry = import_backup(&dst_paths, &archive, true, false).expect("dry");
        assert_eq!(dry.written, 5);
        assert!(!dst_paths.games_dir().join("demo.json").exists());

        let rep = import_backup(&dst_paths, &archive, false, false).expect("import");
        assert_eq!(rep.written, 5);
        assert_eq!(
            fs::read_to_string(dst_paths.games_dir().join("demo.json")).unwrap(),
            r#"{"name":"Demo"}"#
        );

        let rep2 = import_backup(&dst_paths, &archive, false, false).expect("skip existing");
        assert_eq!(rep2.written, 0);
        assert_eq!(rep2.skipped_existing, 5);

        let rep3 = import_backup(&dst_paths, &archive, false, true).expect("force");
        assert_eq!(rep3.written, 5);
    }

    #[test]
    fn import_rejects_symlink_and_disallowed_paths() {
        let td = tempdir().unwrap();
        let paths = mk_paths(td.path());

        let bad_sym = td.path().join("sym.tar.zst");
        {
            let f = File::create(&bad_sym).unwrap();
            let enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let mut tar = Builder::new(enc);
            let mut hdr = Header::new_gnu();
            hdr.set_entry_type(EntryType::Symlink);
            hdr.set_size(0);
            hdr.set_mode(0o777);
            hdr.set_cksum();
            tar.append_link(&mut hdr, "split-screen/evil", "/etc/passwd")
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(import_backup(&paths, &bad_sym, false, true).is_err());

        let bad_path = td.path().join("path.tar.zst");
        {
            let f = File::create(&bad_path).unwrap();
            let enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let mut tar = Builder::new(enc);
            append_bytes(&mut tar, "unrelated/file.txt", b"x").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(import_backup(&paths, &bad_path, false, true).is_err());

        let no_manifest = td.path().join("nomanifest.tar.zst");
        {
            let f = File::create(&no_manifest).unwrap();
            let enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let mut tar = Builder::new(enc);
            append_bytes(&mut tar, "split-screen/pad_order.json", b"[]\n").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(import_backup(&paths, &no_manifest, false, true).is_err());
        assert!(!paths.split_root().join("pad_order.json").exists());

        let bad_split = td.path().join("badsplit.tar.zst");
        {
            let f = File::create(&bad_split).unwrap();
            let enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let mut tar = Builder::new(enc);
            append_bytes(&mut tar, "split-screen/evil.sh", b"id\n").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(import_backup(&paths, &bad_split, false, true).is_err());

        let bad_slug = td.path().join("badslug.tar.zst");
        {
            let f = File::create(&bad_slug).unwrap();
            let enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let mut tar = Builder::new(enc);
            append_bytes(&mut tar, "split-screen/games/-evil.json", b"{}").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(import_backup(&paths, &bad_slug, false, true).is_err());

        let dup_arc = td.path().join("dup.tar.zst");
        {
            let f = File::create(&dup_arc).unwrap();
            let enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let mut tar = Builder::new(enc);
            let m = serde_json::to_vec(&BackupManifest {
                format: BACKUP_FORMAT.to_string(),
                version: "1".to_string(),
                created_unix: 0,
                files: 1,
            }).unwrap();
            append_bytes(&mut tar, "manifest.json", &m).unwrap();
            append_bytes(&mut tar, "split-screen/pad_order.json", b"[]\n").unwrap();
            append_bytes(&mut tar, "split-screen/pad_order.json", b"[]\n").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(import_backup(&paths, &dup_arc, false, true).is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn list_and_import_never_panic_on_corrupt_bytes(
            data in prop::collection::vec(any::<u8>(), 0..512),
        ) {
            let td = tempdir().unwrap();
            let paths = mk_paths(td.path());
            let fp = td.path().join("corrupt.tar.zst");
            fs::write(&fp, &data).unwrap();
            let _ = list_backup(&fp);
            let _ = import_backup(&paths, &fp, true, false);
        }
    }
}
