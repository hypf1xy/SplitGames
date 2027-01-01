// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fail-closed error type for the MCP layer. Backend failures are never
//! silently converted into success results.

use std::path::PathBuf;

/// Maximum JSON-RPC message size on the stdio transport (1 MiB, §6.9).
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// Maximum size of a single recipe / log file read by MCP handlers.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("io error for {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error("oversized input: {0}")]
    Oversize(String),
    #[error("recipe/spec error: {0}")]
    Spec(String),
    #[error("probe error: {0}")]
    Probe(String),
}

impl From<McpError> for rmcp::ErrorData {
    fn from(error: McpError) -> Self {
        match error {
            McpError::InvalidInput(message) => Self::invalid_params(message, None),
            McpError::BackendUnavailable(message) => Self::internal_error(message, None),
            McpError::Oversize(message) => Self::invalid_params(message, None),
            McpError::Io { path, source } => {
                Self::internal_error(format!("io error for {}: {source}", path.display()), None)
            }
            McpError::Spec(message) | McpError::Probe(message) => Self::internal_error(message, None),
        }
    }
}

/// Reads a regular, non-symlink file with a size cap, mirroring the
/// capped/symlink-safe reads used by `split-probe` and `handler_plan`.
/// The file is opened once with `O_NOFOLLOW`, type-checked on the open
/// descriptor, then read with a `take(max + 1)` bound — no TOCTOU between
/// a metadata check and the read, and FIFOs/devices are rejected.
pub fn read_capped_file(path: &PathBuf, max_bytes: u64) -> Result<Vec<u8>, McpError> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    // O_NONBLOCK: opening a FIFO must not block before the fd type check.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|source| McpError::Io {
            path: path.clone(),
            source,
        })?;
    let meta = file.metadata().map_err(|source| McpError::Io {
        path: path.clone(),
        source,
    })?;
    if !meta.is_file() {
        return Err(McpError::InvalidInput(format!(
            "{} is not a regular file; refusing to read it",
            path.display()
        )));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| McpError::Io {
            path: path.clone(),
            source,
        })?;
    if bytes.len() as u64 > max_bytes {
        return Err(McpError::Oversize(format!(
            "{} exceeds {max_bytes} bytes",
            path.display()
        )));
    }
    Ok(bytes)
}
