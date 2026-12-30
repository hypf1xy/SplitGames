// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe input/output helpers mirroring `split-core::handler_migrate`:
//! `O_NOFOLLOW` regular-file reads with a size cap, and atomic writes.
//! Source handler files are never modified or copied.

use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::error::ImportError;

pub const MAX_INPUT_BYTES: u64 = 4 * 1024 * 1024;

pub fn read_regular_capped(path: &Path) -> Result<Vec<u8>, ImportError> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(libc::ELOOP) {
                ImportError::Symlink(path.to_path_buf())
            } else {
                ImportError::Io {
                    path: path.to_path_buf(),
                    source: e,
                }
            }
        })?;
    let meta = f.metadata().map_err(|e| ImportError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    if !meta.file_type().is_file() {
        return Err(ImportError::Parse(format!(
            "Not a regular file: {}",
            path.display()
        )));
    }
    if meta.len() > MAX_INPUT_BYTES {
        return Err(ImportError::TooLarge {
            path: path.to_path_buf(),
            max: MAX_INPUT_BYTES,
        });
    }
    let mut buf = Vec::new();
    f.take(MAX_INPUT_BYTES + 1).read_to_end(&mut buf).map_err(|e| ImportError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    if buf.len() as u64 > MAX_INPUT_BYTES {
        return Err(ImportError::TooLarge {
            path: path.to_path_buf(),
            max: MAX_INPUT_BYTES,
        });
    }
    Ok(buf)
}

pub fn read_text_regular_capped(path: &Path) -> Result<String, ImportError> {
    let raw = read_regular_capped(path)?;
    String::from_utf8(raw).map_err(|e| ImportError::Parse(format!(
        "{} is not valid UTF-8: {e}",
        path.display()
    )))
}

/// Reads a single root-level entry (`handler.json` / `handler.js`) from a zip
/// archive. Rejects traversal names, nested paths, directories and oversized
/// entries; never extracts to disk.
pub fn read_zip_root_entry(path: &Path, entry_name: &str) -> Result<Vec<u8>, ImportError> {
    let file = fs::File::open(path).map_err(|e| ImportError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| ImportError::Parse(format!(
        "{path} is not a valid zip archive: {e}",
        path = path.display()
    )))?;
    for idx in 0..archive.len() {
        let candidate = archive.by_index(idx).map_err(|e| ImportError::Parse(format!(
            "cannot read zip entry {idx} in {path}: {e}",
            path = path.display()
        )))?;
        let name = candidate.name().map_err(|e| ImportError::Parse(format!(
            "cannot read zip entry name {idx} in {path}: {e}",
            path = path.display()
        )))?;
        if name != entry_name {
            continue;
        }
        if candidate.is_dir() {
            return Err(ImportError::Parse(format!(
                "{entry_name} is a directory in {path}",
                path = path.display()
            )));
        }
        if candidate.size() > MAX_INPUT_BYTES {
            return Err(ImportError::TooLarge {
                path: path.to_path_buf(),
                max: MAX_INPUT_BYTES,
            });
        }
        let mut buf = Vec::new();
        candidate
            .take(MAX_INPUT_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| ImportError::Io {
                path: path.to_path_buf(),
                source: e,
            })?;
        if buf.len() as u64 > MAX_INPUT_BYTES {
            return Err(ImportError::TooLarge {
                path: path.to_path_buf(),
                max: MAX_INPUT_BYTES,
            });
        }
        return Ok(buf);
    }
    Err(ImportError::Parse(format!(
        "{entry_name} not found at archive root of {path}",
        path = path.display()
    )))
}

pub fn write_atomic(path: &Path, content: &[u8]) -> Result<(), ImportError> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| ImportError::Io {
        path: parent.to_path_buf(),
        source: e,
    })?;
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(ImportError::Symlink(path.to_path_buf()));
    }
    let tmp = parent.join(format!(
        ".{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("import")
    ));
    fs::write(&tmp, content).map_err(|e| ImportError::Io {
        path: tmp.to_path_buf(),
        source: e,
    })?;
    fs::rename(&tmp, path).map_err(|e| ImportError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    Ok(())
}

pub fn check_output_not_exists(path: &Path, force: bool) -> Result<(), ImportError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ImportError::Symlink(path.to_path_buf()));
            }
            if !force {
                return Err(ImportError::OutputExists(path.to_path_buf()));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(ImportError::Io {
                path: path.to_path_buf(),
                source: e,
            });
        }
    }
    Ok(())
}

/// Normalizes a display name / GUID into a `splitgames.recipe/v2` slug
/// (`^[a-z0-9][a-z0-9-]{1,62}$`).
pub fn normalize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 62 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() < 2 {
        "imported-game".to_string()
    } else {
        out
    }
}

/// Splits a handler `args` string with simple shell quoting (mirrors
/// `handler_migrate::split_shlex_simple`).
pub fn split_shlex_simple(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) if c == '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Sanitizes a relative executable / file path: backslashes become `/`,
/// leading `/`, `.` and `..` segments are dropped.
pub fn sanitize_rel_exe(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let cleaned = replaced.trim_start_matches('/');
    let parts: Vec<&str> = cleaned
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.is_empty() {
        "game.exe".to_string()
    } else {
        parts.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_slug_and_shlex() {
        assert_eq!(normalize_slug("Borderlands 3"), "borderlands-3");
        assert_eq!(normalize_slug("x"), "imported-game");
        assert_eq!(
            split_shlex_simple("-screen-width \"{tile.w}\" 0"),
            vec!["-screen-width", "{tile.w}", "0"]
        );
    }

    #[test]
    fn read_regular_capped_refuses_symlink() {
        let td = tempfile::tempdir().unwrap();
        let real = td.path().join("real.js");
        fs::write(&real, "Game.ExecutableName = \"x.exe\";").unwrap();
        let link = td.path().join("link.js");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(matches!(
            read_regular_capped(&link),
            Err(ImportError::Symlink(_))
        ));
    }
}
