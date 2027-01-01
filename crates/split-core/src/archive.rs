//! Safe archive extraction (Zip-Slip, symlink/hardlink, SUID/SGID, header consistency & DoS guards).

use crate::sysutil::{realpath_lenient, run_with_timeout, which};
use flate2::read::MultiGzDecoder;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use zip::ZipArchive;

const MAX_ARCHIVE_ENTRIES: usize = 50_000;
const MAX_EXTRACT_BYTES: u64 = 4 * 1024 * 1024 * 1024; // 4 GiB total cap
const MAX_SINGLE_FILE_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB single-file cap

/// Validates a relative archive/handler path against NUL, absolute paths, Windows drives, and `..`.
pub fn validate_rel_path(raw: &str) -> Result<PathBuf, String> {
    if raw.contains('\0') {
        return Err(format!("NUL byte in path rejected: {raw:?}"));
    }
    let norm = raw.replace('\\', "/");
    let trimmed = norm.trim();
    if trimmed.is_empty() {
        return Ok(PathBuf::new());
    }
    if trimmed.starts_with('/') {
        return Err(format!("Absolute path rejected: {raw:?}"));
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Windows drive path rejected: {raw:?}"));
    }
    let mut out = PathBuf::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("Path traversal ('..') rejected: {raw:?}"));
        }
        out.push(seg);
    }
    Ok(out)
}

/// Joins a relative path strictly inside `root`, rejecting escapes and symlinks.
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.is_empty() || rel.contains('\0') {
        return Err(format!("Invalid relative path: {rel:?}"));
    }
    let norm = rel.replace('\\', "/");
    if norm.starts_with('/') {
        return Err(format!("Invalid relative path: {rel:?}"));
    }
    let clean = validate_rel_path(&norm)?;
    if clean.as_os_str().is_empty() {
        return Err(format!("Path resolves to root: {rel:?}"));
    }
    fs::create_dir_all(root).ok();
    let root_r = realpath_lenient(root);
    ensure_no_symlink_components(&root_r, &clean)?;
    let cand = realpath_lenient(&root_r.join(&clean));
    if !cand.starts_with(&root_r) || cand == root_r {
        return Err(format!("Path escapes root: {rel:?}"));
    }
    Ok(cand)
}

pub(crate) fn ensure_no_symlink_components(base_real: &Path, rel: &Path) -> Result<(), String> {
    let mut cur = base_real.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(name) = comp else {
            return Err(format!("Unexpected path component in {}", rel.display()));
        };
        cur.push(name);
        if let Ok(meta) = fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return Err(format!("Symlink component rejected: {}", cur.display()));
        }
    }
    Ok(())
}

fn open_new_no_follow(path: &Path) -> Result<File, String> {
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(nix::libc::ELOOP) {
                format!("Refusing to overwrite symlink: {}", path.display())
            } else {
                e.to_string()
            }
        })
}

fn copy_capped<R: Read>(src: &mut R, dst: &mut File, total: &mut u64) -> Result<(), String> {
    let remaining = MAX_EXTRACT_BYTES.saturating_sub(*total);
    let limit = remaining.min(MAX_SINGLE_FILE_BYTES);
    let mut limited = src.take(limit.saturating_add(1));
    let written = io::copy(&mut limited, dst).map_err(|e| format!("Write failed: {e}"))?;
    if written > limit {
        return Err("Archive extraction size limit exceeded".to_string());
    }
    *total = total.saturating_add(written);
    Ok(())
}

/// Safely extracts a ZIP archive using `zip >= 9.0.5` without calling `ZipArchive::extract`.
pub fn safe_extract_zip(zip_path: &Path, dst_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dst_dir).map_err(|e| e.to_string())?;
    let dst_real = fs::canonicalize(dst_dir).map_err(|e| e.to_string())?;
    let file = File::open(zip_path).map_err(|e| format!("Cannot open {}: {e}", zip_path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Invalid ZIP {}: {e}", zip_path.display()))?;

    let count = archive.len();
    if count > MAX_ARCHIVE_ENTRIES {
        return Err(format!("ZIP has too many entries: {count}"));
    }

    archive
        .validate_header_consistency()
        .map_err(|e| format!("ZIP header consistency check failed: {e}"))?;
    if archive.has_duplicate_names() {
        return Err("ZIP contains duplicate entry names".to_string());
    }
    if archive
        .has_overlapping_entries()
        .map_err(|e| format!("ZIP overlap check failed: {e}"))?
    {
        return Err("ZIP contains overlapping entries (possible zip bomb)".to_string());
    }

    let mut total_written: u64 = 0;
    for idx in 0..count {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("ZIP entry {idx} error: {e}"))?;
        let raw_name = entry.name().map_err(|e| format!("Invalid ZIP entry name: {e}"))?.into_owned();
        if entry.is_symlink() {
            return Err(format!("Symlink refused in ZIP archive: {raw_name:?}"));
        }
        if let Some(umode) = entry.unix_mode() {
            let ftype = umode & 0o170000;
            if ftype == 0o120000 {
                return Err(format!("Symlink mode refused in ZIP archive: {raw_name:?}"));
            }
            if ftype != 0 && ftype != 0o100000 && ftype != 0o040000 {
                return Err(format!("Special file mode refused in ZIP archive: {raw_name:?}"));
            }
        }
        if entry.enclosed_name().is_none() {
            return Err(format!("Unsafe ZIP entry rejected: {raw_name:?}"));
        }
        let rel = validate_rel_path(&raw_name)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        ensure_no_symlink_components(&dst_real, &rel)?;
        let out_path = dst_real.join(&rel);
        let out_check = realpath_lenient(&out_path);
        if !out_check.starts_with(&dst_real) {
            return Err(format!("Entry escapes destination: {raw_name:?}"));
        }

        if entry.is_dir() {
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
                if meta.file_type().is_symlink() {
                    return Err(format!("Refusing symlink directory: {}", out_path.display()));
                }
                if !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to replace non-directory with directory: {}",
                        out_path.display()
                    ));
                }
            }
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            if let Some(umode) = entry.unix_mode() {
                let safe_mode = (umode & 0o777) | 0o700;
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(safe_mode));
            }
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                if !fs::canonicalize(parent)
                    .map_err(|e| e.to_string())?
                    .starts_with(&dst_real)
                {
                    return Err(format!("Parent escapes destination: {raw_name:?}"));
                }
            }
            if let Ok(meta) = fs::symlink_metadata(&out_path)
                && meta.file_type().is_symlink()
            {
                return Err(format!("Refusing to overwrite symlink: {}", out_path.display()));
            }
            let mut out_file = open_new_no_follow(&out_path)?;
            let copy_res = copy_capped(&mut entry, &mut out_file, &mut total_written);
            if let Err(err) = copy_res {
                let _ = fs::remove_file(&out_path);
                return Err(err);
            }
            let safe_mode = match entry.unix_mode() {
                Some(m) if (m & 0o777) != 0 => m & 0o777, // strips SUID/SGID/sticky
                _ => 0o644,
            };
            let _ = out_file.set_permissions(fs::Permissions::from_mode(safe_mode));
        }
    }
    verify_no_escaping_symlinks(&dst_real)
}

fn safe_extract_tar_reader<R: Read>(reader: R, dst_real: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(reader);
    archive.set_preserve_permissions(false);
    archive.set_preserve_ownerships(false);
    archive.set_unpack_xattrs(false);

    let mut count = 0usize;
    let mut total_written = 0u64;
    let entries = archive
        .entries()
        .map_err(|e| format!("Failed to read tar entries: {e}"))?;
    for ent_res in entries {
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(format!("TAR has too many entries: {count}"));
        }
        let mut entry = ent_res.map_err(|e| format!("Invalid tar entry: {e}"))?;
        let etype = entry.header().entry_type();
        if matches!(
            etype,
            tar::EntryType::Symlink
                | tar::EntryType::Link
                | tar::EntryType::Char
                | tar::EntryType::Block
                | tar::EntryType::Fifo
        ) {
            return Err(format!(
                "Unsafe tar entry type ({etype:?}) refused: {}",
                entry.path().map(|p| p.display().to_string()).unwrap_or_default()
            ));
        }
        if !matches!(etype, tar::EntryType::Regular | tar::EntryType::Directory) {
            continue;
        }
        let raw_path = entry
            .path()
            .map_err(|e| format!("Invalid tar path: {e}"))?
            .to_string_lossy()
            .into_owned();
        let rel = validate_rel_path(&raw_path)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        ensure_no_symlink_components(dst_real, &rel)?;
        let out_path = dst_real.join(&rel);
        if !realpath_lenient(&out_path).starts_with(dst_real) {
            return Err(format!("Tar entry escapes destination: {raw_path:?}"));
        }
        let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
        if etype == tar::EntryType::Directory {
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
                if meta.file_type().is_symlink() {
                    return Err(format!("Refusing symlink directory: {}", out_path.display()));
                }
                if !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to replace non-directory with directory: {}",
                        out_path.display()
                    ));
                }
            }
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode | 0o700));
        } else {
            let declared = entry
                .header()
                .size()
                .map_err(|e| format!("Invalid tar entry size: {e}"))?;
            if declared > MAX_SINGLE_FILE_BYTES
                || total_written.saturating_add(declared) > MAX_EXTRACT_BYTES
            {
                return Err("Archive extraction size limit exceeded".to_string());
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                if !fs::canonicalize(parent)
                    .map_err(|e| e.to_string())?
                    .starts_with(dst_real)
                {
                    return Err(format!("Parent escapes destination: {raw_path:?}"));
                }
            }
            let mut out_file = open_new_no_follow(&out_path)?;
            let copy_res = copy_capped(&mut entry, &mut out_file, &mut total_written);
            if let Err(err) = copy_res {
                let _ = fs::remove_file(&out_path);
                return Err(err);
            }
            let safe_mode = if mode == 0 { 0o644 } else { mode };
            let _ = out_file.set_permissions(fs::Permissions::from_mode(safe_mode));
        }
    }
    verify_no_escaping_symlinks(dst_real)
}

pub fn safe_extract_archive(archive_path: &Path, dst_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dst_dir).map_err(|e| e.to_string())?;
    let dst_real = fs::canonicalize(dst_dir).map_err(|e| e.to_string())?;
    let low = archive_path.to_string_lossy().to_lowercase();

    if low.ends_with(".zip") {
        return safe_extract_zip(archive_path, &dst_real);
    }
    if low.ends_with(".tar") {
        let f = File::open(archive_path).map_err(|e| e.to_string())?;
        return safe_extract_tar_reader(f, &dst_real);
    }
    if low.ends_with(".tar.gz") || low.ends_with(".tgz") {
        let f = File::open(archive_path).map_err(|e| e.to_string())?;
        return safe_extract_tar_reader(MultiGzDecoder::new(f), &dst_real);
    }
    if low.ends_with(".tar.zst") || low.ends_with(".tzst") {
        let f = File::open(archive_path).map_err(|e| e.to_string())?;
        let mut dec = zstd::stream::read::Decoder::new(f)
            .map_err(|e| format!("zstd init failed: {e}"))?;
        dec.window_log_max(27)
            .map_err(|e| format!("zstd window_log_max failed: {e}"))?;
        return safe_extract_tar_reader(dec, &dst_real);
    }

    const ARCHIVE_MAX_ENTRIES: usize = 50_000;
    // Align fallback caps with the known 1 GiB / 4 GiB limits.
    const ARCHIVE_MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
    const ARCHIVE_MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;

    let is_tar_ext = low.ends_with(".tar.bz2")
        || low.ends_with(".tbz2")
        || low.ends_with(".tar.xz")
        || low.ends_with(".txz");

    let check_names = |names: &[String]| -> Result<(), String> {
        if names.len() > ARCHIVE_MAX_ENTRIES {
            return Err("Archive exceeds maximum entry count".to_string());
        }
        for nm in names {
            validate_rel_path(nm)?;
        }
        Ok(())
    };

    let arc_abs = fs::canonicalize(archive_path)
        .map_err(|e| format!("Cannot resolve archive path {}: {e}", archive_path.display()))?;
    let check_tar_tvf = |tool: &Path| -> Result<(), String> {
        let mut cmd = Command::new(tool);
        cmd.arg("-tvf");
        if tool.file_name().and_then(|n| n.to_str()) == Some("tar") {
            cmd.arg("--force-local");
        }
        cmd.arg(&arc_abs);
        let tv = run_with_timeout(&mut cmd, Duration::from_secs(60))
            .ok_or_else(|| format!("{} -tvf failed or timed out", tool.display()))?;
        if !tv.status.success() {
            return Err(format!(
                "{} verbose listing failed: {}",
                tool.display(),
                String::from_utf8_lossy(&tv.stderr).trim()
            ));
        }
        let txt = String::from_utf8_lossy(&tv.stdout);
        let mut count = 0usize;
        let mut total = 0u64;
        for line in txt.lines() {
            let Some(first) = line.chars().next() else { continue };
            if first != '-' && first != 'd' {
                return Err(format!("Unsafe archive entry mode refused: {line}"));
            }
            if line.contains(" -> ") || line.contains(" link to ") {
                return Err(format!("Archive link entry refused: {line}"));
            }
            count += 1;
            if count > ARCHIVE_MAX_ENTRIES {
                return Err("Archive exceeds maximum entry count".to_string());
            }
            let toks: Vec<&str> = line.split_whitespace().collect();
            let parsed_sz = if toks.get(1).is_some_and(|t| t.contains('/')) {
                // GNU tar: perms owner/group SIZE date time name
                toks.get(2).and_then(|s| s.parse::<u64>().ok())
            } else {
                // bsdtar: perms nlinks user group SIZE ...
                toks.get(4).and_then(|s| s.parse::<u64>().ok())
            };
            let sz = match parsed_sz {
                Some(v) => v,
                None if first == '-' => {
                    return Err(format!("Cannot parse archive entry size: {line}"));
                }
                None => 0,
            };
            if sz > ARCHIVE_MAX_FILE_BYTES {
                return Err(format!("Archive entry too large: {sz} bytes"));
            }
            total = total
                .checked_add(sz)
                .ok_or_else(|| "Archive total size overflow".to_string())?;
            if total > ARCHIVE_MAX_TOTAL_BYTES {
                return Err("Archive exceeds maximum total size".to_string());
            }
        }
        Ok(())
    };

    let extract_with_tar_tool = |tool: &Path| -> Result<(), String> {
        let mut lcmd = Command::new(tool);
        lcmd.arg("-tf");
        if tool.file_name().and_then(|n| n.to_str()) == Some("tar") {
            lcmd.arg("--force-local");
        }
        lcmd.arg(&arc_abs);
        let ls = run_with_timeout(&mut lcmd, Duration::from_secs(60))
            .ok_or_else(|| format!("{} -tf failed or timed out", tool.display()))?;
        if !ls.status.success() {
            return Err(format!(
                "{} listing failed: {}",
                tool.display(),
                String::from_utf8_lossy(&ls.stderr).trim()
            ));
        }
        let names: Vec<String> = String::from_utf8_lossy(&ls.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        check_names(&names)?;
        check_tar_tvf(tool)?;

        let mut ecmd = Command::new(tool);
        ecmd.arg("-xf");
        if tool.file_name().and_then(|n| n.to_str()) == Some("tar") {
            ecmd.arg("--force-local");
        }
        ecmd.arg(&arc_abs)
            .arg("-C")
            .arg(&dst_real)
            .args(["--no-same-permissions", "--no-same-owner"]);
        let ex = run_with_timeout(&mut ecmd, Duration::from_secs(180))
            .ok_or_else(|| format!("{} -xf failed or timed out", tool.display()))?;
        if !ex.status.success() {
            return Err(format!(
                "{} extraction failed: {}",
                tool.display(),
                String::from_utf8_lossy(&ex.stderr).trim()
            ));
        }
        Ok(())
    };

    if is_tar_ext && let Some(tool) = which("bsdtar").or_else(|| which("tar")) {
        extract_with_tar_tool(&tool)?;
    } else if !is_tar_ext && let Some(z7) = which("7z") {
        let ls = run_with_timeout(
            Command::new(&z7)
                .args(["l", "-slt", "-ba", "-p", "--"])
                .arg(&arc_abs)
                .stdin(std::process::Stdio::null()),
            Duration::from_secs(60),
        )
        .ok_or_else(|| "7z listing timed out".to_string())?;
        if !ls.status.success() {
            return Err(format!(
                "7z listing failed: {}",
                String::from_utf8_lossy(&ls.stderr).trim()
            ));
        }
        let txt = String::from_utf8_lossy(&ls.stdout);
        let mut count = 0usize;
        let mut total = 0u64;
        let norm_txt = txt.replace("\r\n", "\n");
        for block in norm_txt.split("\n\n") {
            let block = block.trim();
            if block.is_empty() {
                continue;
            }
            let mut seen_path = false;
            let mut path_val = "";
            let mut sz_val = 0u64;
            for raw_ln in block.lines() {
                let ln = raw_ln.trim_end_matches('\r');
                let Some((k, v)) = ln.split_once(" = ") else {
                    return Err(format!("Unexpected 7z -slt line refused: {ln}"));
                };
                match k {
                    "Path" => {
                        if seen_path {
                            return Err("Duplicate Path = field in 7z listing".to_string());
                        }
                        seen_path = true;
                        path_val = v;
                    }
                    "Size" => {
                        sz_val = if v.is_empty() {
                            0
                        } else {
                            v.parse::<u64>().map_err(|_| "Invalid 7z entry Size".to_string())?
                        };
                    }
                    "Symbolic Link" if !v.is_empty() => {
                        return Err(format!("7z symlink refused: {path_val}"));
                    }
                    "Hard Link" if !v.is_empty() => {
                        return Err(format!("7z hardlink refused: {path_val}"));
                    }
                    "Attributes" if v.contains('l') || v.contains('L') => {
                        return Err(format!("7z link/reparse attribute refused: {path_val}"));
                    }
                    "Mode" if v.starts_with(['l', 'c', 'b', 'p']) => {
                        return Err(format!("7z special entry mode refused: {path_val}"));
                    }
                    _ => {}
                }
            }
            if !seen_path {
                return Err("7z listing block missing Path = field".to_string());
            }
            validate_rel_path(path_val)?;
            count += 1;
            if count > ARCHIVE_MAX_ENTRIES {
                return Err("7z archive exceeds maximum entry count".to_string());
            }
            if sz_val > ARCHIVE_MAX_FILE_BYTES {
                return Err(format!("7z entry too large: {sz_val} bytes"));
            }
            total = total
                .checked_add(sz_val)
                .ok_or_else(|| "7z total size overflow".to_string())?;
            if total > ARCHIVE_MAX_TOTAL_BYTES {
                return Err("7z archive exceeds maximum total size".to_string());
            }
        }
        let out_arg = format!("-o{}", dst_real.display());
        let ex = run_with_timeout(
            Command::new(&z7)
                .args(["x", "-y", "-p"])
                .arg(out_arg)
                .arg("--")
                .arg(&arc_abs)
                .stdin(std::process::Stdio::null()),
            Duration::from_secs(180),
        )
        .ok_or_else(|| "7z extraction timed out".to_string())?;
        if !ex.status.success() {
            return Err(format!(
                "7z extraction failed: {}",
                String::from_utf8_lossy(&ex.stderr).trim()
            ));
        }
    } else if let Some(bsdtar) = which("bsdtar") {
        extract_with_tar_tool(&bsdtar)?;
    } else {
        return Err(format!(
            "No safe archive extractor available for: {}",
            archive_path.display()
        ));
    }

    strip_special_modes_and_check(&dst_real)
}

fn strip_special_modes_and_check(root_real: &Path) -> Result<(), String> {
    fn walk(cur: &Path, root_real: &Path) -> Result<(), String> {
        let rd = fs::read_dir(cur)
            .map_err(|e| format!("Failed reading extracted dir {}: {e}", cur.display()))?;
        for entry_res in rd {
            let entry =
                entry_res.map_err(|e| format!("Dir entry error in {}: {e}", cur.display()))?;
            let p = entry.path();
            let meta = fs::symlink_metadata(&p)
                .map_err(|e| format!("Stat error on {}: {e}", p.display()))?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                let target = fs::read_link(&p).map_err(|e| e.to_string())?;
                let resolved = if target.is_absolute() {
                    realpath_lenient(&target)
                } else {
                    realpath_lenient(&cur.join(&target))
                };
                if !resolved.starts_with(root_real) {
                    return Err(format!("Escaping symlink in archive rejected: {}", p.display()));
                }
            } else if ft.is_dir() {
                let mode = meta.permissions().mode();
                if (mode & 0o7000) != 0 {
                    fs::set_permissions(&p, fs::Permissions::from_mode((mode & 0o777) | 0o700))
                        .map_err(|e| e.to_string())?;
                }
                walk(&p, root_real)?;
            } else if ft.is_file() {
                let mode = meta.permissions().mode();
                if (mode & 0o7000) != 0 {
                    let safe = if (mode & 0o777) == 0 { 0o644 } else { mode & 0o777 };
                    fs::set_permissions(&p, fs::Permissions::from_mode(safe))
                        .map_err(|e| e.to_string())?;
                }
            } else {
                return Err(format!("Special file rejected in extracted archive: {}", p.display()));
            }
        }
        Ok(())
    }
    walk(root_real, root_real)
}

pub fn verify_no_escaping_symlinks(root_real: &Path) -> Result<(), String> {
    fn walk(cur: &Path, root_real: &Path) -> Result<(), String> {
        let rd = fs::read_dir(cur)
            .map_err(|e| format!("Failed reading directory {}: {e}", cur.display()))?;
        for entry_res in rd {
            let entry =
                entry_res.map_err(|e| format!("Dir entry error in {}: {e}", cur.display()))?;
            let p = entry.path();
            let meta = fs::symlink_metadata(&p)
                .map_err(|e| format!("Stat error on {}: {e}", p.display()))?;
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&p).map_err(|e| e.to_string())?;
                let resolved = if target.is_absolute() {
                    realpath_lenient(&target)
                } else {
                    realpath_lenient(&cur.join(&target))
                };
                if !resolved.starts_with(root_real) {
                    return Err(format!("Escaping symlink in archive rejected: {}", p.display()));
                }
            } else if meta.is_dir() {
                walk(&p, root_real)?;
            }
        }
        Ok(())
    }
    walk(root_real, root_real)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn make_zip(path: &Path, entries: &[(&str, &[u8], Option<u32>)]) {
        let f = File::create(path).expect("create zip");
        let mut zw = ZipWriter::new(f);
        for (name, data, mode) in entries {
            let mut opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            if let Some(m) = mode {
                opts = opts.external_attributes(*m << 16);
            }
            zw.start_file(*name, opts).expect("start_file");
            zw.write_all(data).expect("write");
        }
        zw.finish().expect("finish");
    }

    #[test]
    fn rejects_zip_slip_absolute_windows_nul() {
        for bad in [
            "../evil.txt",
            "a/../../evil.txt",
            "/etc/passwd",
            "C:\\Windows\\evil.dll",
            "sub\\..\\..\\x",
            "a\0b.txt",
        ] {
            assert!(validate_rel_path(bad).is_err(), "should reject {bad:?}");
        }
        let dir = tempfile::tempdir().expect("td");
        let zp = dir.path().join("slip.zip");
        make_zip(&zp, &[("../escape.txt", b"boom", None)]);
        let dst = dir.path().join("out");
        assert!(safe_extract_zip(&zp, &dst).is_err());
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn rejects_zip_symlink_and_strips_suid_sgid() {
        let dir = tempfile::tempdir().expect("td");
        let zsym = dir.path().join("sym.zip");
        make_zip(&zsym, &[("evil_link", b"/etc/passwd", Some(0o120777))]);
        assert!(safe_extract_zip(&zsym, &dir.path().join("o1")).is_err());

        let zsuid = dir.path().join("suid.zip");
        make_zip(&zsuid, &[("bin/tool", b"ok", Some(0o106755))]);
        let dst = dir.path().join("o2");
        safe_extract_zip(&zsuid, &dst).expect("extract ok");
        let mode = fs::metadata(dst.join("bin/tool"))
            .expect("meta")
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode, 0o0755);
    }

    #[test]
    fn safe_extract_targz_and_refuses_symlinks() {
        let dir = tempfile::tempdir().expect("td");
        let good_tgz = dir.path().join("good.tar.gz");
        {
            let f = File::create(&good_tgz).expect("create");
            let gz = GzEncoder::new(f, Compression::default());
            let mut tb = tar::Builder::new(gz);
            let payload = b"hello world";
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(payload.len() as u64);
            hdr.set_mode(0o4755);
            hdr.set_cksum();
            tb.append_data(&mut hdr, "dir/hello.txt", &payload[..])
                .expect("append");
            tb.finish().expect("finish");
        }
        let dst = dir.path().join("tar_out");
        safe_extract_archive(&good_tgz, &dst).expect("extract good tar.gz");
        assert_eq!(fs::read_to_string(dst.join("dir/hello.txt")).unwrap(), "hello world");
        let mode = fs::metadata(dst.join("dir/hello.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode, 0o0755);

        let bad_tgz = dir.path().join("bad.tar.gz");
        {
            let f = File::create(&bad_tgz).expect("create");
            let gz = GzEncoder::new(f, Compression::default());
            let mut tb = tar::Builder::new(gz);
            let mut hdr = tar::Header::new_gnu();
            hdr.set_entry_type(tar::EntryType::Symlink);
            hdr.set_size(0);
            hdr.set_mode(0o777);
            hdr.set_cksum();
            tb.append_link(&mut hdr, "lnk", "/etc/passwd").expect("link");
            tb.finish().expect("finish");
        }
        assert!(safe_extract_archive(&bad_tgz, &dir.path().join("bad_out")).is_err());
    }

    #[test]
    fn safe_join_blocks_traversal_and_interior_symlinks() {
        let dir = tempfile::tempdir().expect("td");
        assert!(safe_join(dir.path(), "../secret").is_err());
        assert!(safe_join(dir.path(), "/etc/passwd").is_err());
        assert!(safe_join(dir.path(), "sub/file.ini").is_ok());
        let inside = dir.path().join("inside");
        std::fs::create_dir_all(&inside).unwrap();
        let sym = dir.path().join("sym");
        std::os::unix::fs::symlink(&inside, &sym).unwrap();
        assert!(safe_join(dir.path(), "sym/file.ini").is_err());
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Cursor;
    use std::path::Component;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn validate_rel_path_blocks_traversal_and_absolute(
            raw in "[a-zA-Z0-9._/\\\\:-]{0,64}",
        ) {
            if let Ok(rel) = validate_rel_path(&raw) {
                for comp in rel.components() {
                    prop_assert!(!matches!(
                        comp,
                        Component::Prefix(_) | Component::RootDir | Component::ParentDir
                    ));
                }
            }
        }

        #[test]
        fn safe_join_never_escapes_root(
            raw in "(\\.\\./|/|\\\\|[a-zA-Z]:\\\\)?[a-zA-Z0-9._/\\\\-]{0,48}",
        ) {
            let td = tempfile::tempdir().unwrap();
            let root = td.path().canonicalize().unwrap_or_else(|_| td.path().to_path_buf());
            if let Ok(joined) = safe_join(&root, &raw) {
                prop_assert!(joined.starts_with(&root));
            }
        }

        #[test]
        fn safe_join_rejects_nul_bytes(
            prefix in "[a-zA-Z0-9_]{0,12}",
            suffix in "[a-zA-Z0-9_]{0,12}",
        ) {
            let td = tempfile::tempdir().unwrap();
            let bad = format!("{prefix}\0{suffix}");
            prop_assert!(safe_join(td.path(), &bad).is_err());
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn safe_extract_zip_never_panics_on_arbitrary_bytes(
            data in prop::collection::vec(any::<u8>(), 0..512),
        ) {
            let td = tempfile::tempdir().unwrap();
            let zpath = td.path().join("fuzz.zip");
            let dst = td.path().join("out");
            std::fs::create_dir_all(&dst).unwrap();
            std::fs::write(&zpath, &data).unwrap();
            let _ = safe_extract_zip(&zpath, &dst);
        }
    }

    #[test]
    fn copy_capped_rejects_overflow_above_extract_and_single_caps() {
        let td = tempfile::tempdir().unwrap();
        let fp = td.path().join("cap.bin");
        let mut f = File::create(&fp).unwrap();
        let mut total = MAX_EXTRACT_BYTES;
        assert!(copy_capped(&mut Cursor::new(b"ab"), &mut f, &mut total).is_err());

        let fp2 = td.path().join("cap2.bin");
        let mut f2 = File::create(&fp2).unwrap();
        let mut total2 = MAX_SINGLE_FILE_BYTES;
        assert!(copy_capped(&mut Cursor::new(b"a"), &mut f2, &mut total2).is_ok());
    }
}
