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

/// Pure containment check used when `SPLIT_MCP_ALLOWED_ROOTS` is set.
/// An empty root list means "no restriction configured" (preserve existing
/// behaviour). Otherwise the canonicalized path must live under one of the
/// canonicalized roots; symlinked escapes fail because canonicalization
/// resolves them before the prefix test.
pub fn check_path_under_roots(path: &std::path::Path, roots: &[PathBuf]) -> Result<(), McpError> {
    if roots.is_empty() {
        return Ok(());
    }
    let canon = std::fs::canonicalize(path).map_err(|_| {
        McpError::InvalidInput(format!("{} is not under any allowed root", path.display()))
    })?;
    for root in roots {
        if let Ok(canon_root) = std::fs::canonicalize(root)
            && canon.starts_with(&canon_root)
        {
            return Ok(());
        }
    }
    Err(McpError::InvalidInput(format!(
        "{} is not under any allowed root",
        path.display()
    )))
}

/// Reads a regular, non-symlink file with a size cap, mirroring the
/// capped/symlink-safe reads used by `split-probe` and `handler_plan`.
/// The file is opened once with `O_NOFOLLOW`, type-checked on the open
/// descriptor, then read with a `take(max + 1)` bound — no TOCTOU between
/// a metadata check and the read, and FIFOs/devices are rejected.
pub fn read_capped_file(path: &PathBuf, max_bytes: u64) -> Result<Vec<u8>, McpError> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    // Optional allowlist: SPLIT_MCP_ALLOWED_ROOTS=colon-separated roots.
    if let Ok(raw) = std::env::var("SPLIT_MCP_ALLOWED_ROOTS") {
        let roots: Vec<PathBuf> = raw
            .split(':')
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .collect();
        check_path_under_roots(path, &roots)?;
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_path_under_roots_accepts_inside_and_rejects_outside_and_empty_allows() {
        let base = std::env::temp_dir();
        let inside = base.join("mcp-allowed-test").join("file.txt");
        std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
        std::fs::write(&inside, b"x").unwrap();
        assert!(check_path_under_roots(&inside, std::slice::from_ref(&base)).is_ok());
        assert!(check_path_under_roots(&inside, &[]).is_ok());
        let outside = std::path::Path::new("/etc/passwd");
        assert!(check_path_under_roots(outside, &[base]).is_err());
    }

    #[test]
    fn read_capped_file_rejects_symlink_and_oversize() {
        let dir = std::env::temp_dir().join(format!("mcp-readcap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.txt");
        std::fs::write(&target, b"hello").unwrap();
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(read_capped_file(&link, 100).is_err());
        assert_eq!(read_capped_file(&target, 100).unwrap(), b"hello".to_vec());
        assert!(read_capped_file(&target, 2).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
