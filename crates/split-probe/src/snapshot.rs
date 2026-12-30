// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe snapshot capture of a (clean-overlay) directory tree.
//!
//! Symlinks are refused, regular files are read with `O_NOFOLLOW`, and a
//! per-file size cap keeps accidental binary/save dumps out of the diff.

use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::io::FromRawFd;
use std::path::{Path, PathBuf};

use crate::error::ProbeError;

pub const MAX_SNAPSHOT_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotFile {
    pub rel: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub files: BTreeMap<String, SnapshotFile>,
}

pub fn load_snapshot(root: &Path) -> Result<Snapshot, ProbeError> {
    let meta = std::fs::symlink_metadata(root).map_err(|source| ProbeError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if meta.file_type().is_symlink() {
        return Err(ProbeError::Symlink(root.to_path_buf()));
    }
    if !meta.is_dir() {
        return Err(ProbeError::NotADirectory(root.to_path_buf()));
    }
    let mut files = BTreeMap::new();
    walk(root, "", &mut files)?;
    Ok(Snapshot { files })
}

fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, SnapshotFile>) -> Result<(), ProbeError> {
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|source| ProbeError::Io {
        path: dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| ProbeError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((name, entry.path()));
    }
    entries.sort();
    for (name, path) in entries {
        let meta = std::fs::symlink_metadata(&path).map_err(|source| ProbeError::Io {
            path: path.clone(),
            source,
        })?;
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if meta.file_type().is_symlink() {
            return Err(ProbeError::Symlink(path));
        }
        if meta.is_dir() {
            walk(&path, &rel, out)?;
        } else if meta.is_file() {
            if meta.len() > MAX_SNAPSHOT_FILE_BYTES {
                return Err(ProbeError::TooLarge {
                    path: path.clone(),
                    max: MAX_SNAPSHOT_FILE_BYTES,
                });
            }
            let bytes = read_nofollow(&path)?;
            out.insert(rel.clone(), SnapshotFile { rel, bytes });
        }
        // Other file types (sockets, devices) are ignored by design.
    }
    Ok(())
}

fn read_nofollow(path: &Path) -> Result<Vec<u8>, ProbeError> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| ProbeError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::from(std::io::ErrorKind::InvalidInput),
    })?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(ProbeError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::last_os_error(),
        });
    }
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|source| ProbeError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(bytes)
}
