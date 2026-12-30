// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("not a directory: {0}")]
    NotADirectory(PathBuf),
    #[error("symlink refused in snapshot: {0}")]
    Symlink(PathBuf),
    #[error("snapshot file exceeds {max} bytes: {path}")]
    TooLarge { path: PathBuf, max: u64 },
    #[error("invalid config root: {0}")]
    InvalidRoot(String),
    #[error("invalid slug: {0}")]
    InvalidSlug(String),
    #[error("unsafe relative path in snapshot: {0}")]
    UnsafeRelPath(String),
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("config parse error for {file} ({format}): {message}")]
    Parse {
        file: String,
        format: String,
        message: String,
    },
    #[error("invalid solve budget: {0}")]
    InvalidBudget(String),
    #[error("recipe parse error: {0}")]
    RecipeParse(String),
    #[error("trace parse error: {0}")]
    TraceParse(String),
    #[error("generated draft failed validation: {0}")]
    DraftInvalid(String),
}

impl From<std::io::Error> for ProbeError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            path: PathBuf::new(),
            source,
        }
    }
}
