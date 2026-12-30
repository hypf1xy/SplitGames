// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("symlink refused: {0}")]
    Symlink(PathBuf),
    #[error("input exceeds {max} bytes: {path}")]
    TooLarge { path: PathBuf, max: u64 },
    #[error("unsupported input extension: {0}")]
    UnsupportedExtension(String),
    #[error("unsupported PartyDeck spec_ver: {0} (expected 3)")]
    UnsupportedSpecVersion(u16),
    #[error("missing required field: {0}")]
    MissingField(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("draft failed validation: {0}")]
    Validation(String),
    #[error("output already exists: {0} (pass --force)")]
    OutputExists(PathBuf),
    #[error("unknown handler format: {0}")]
    UnknownFormat(String),
}

impl From<std::io::Error> for ImportError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            path: PathBuf::new(),
            source,
        }
    }
}
