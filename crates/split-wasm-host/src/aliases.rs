// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Alias-root resolution for `host-fs-and-patch`. Pure (no wasmtime):
//! `..`, absolute paths, empty paths and symlink components are rejected
//! before any file is touched. The host layer maps these to
//! `host-error::policy-denied` / `invalid-argument`.

use std::fs;
use std::path::{Component, Path, PathBuf};

pub const KNOWN_ALIASES: &[&str] = &["gamedir", "saves", "windata", "config", "mod_overlay", "tmp"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AliasError {
    UnknownAlias(String),
    PolicyDenied(String),
    InvalidArgument(String),
    NotFound(String),
    Io(String),
}

impl AliasError {
    pub fn is_policy_denied(&self) -> bool {
        matches!(self, Self::PolicyDenied(_) | Self::UnknownAlias(_))
    }
}

/// Resolve `rel_path` under the root mapped for `alias`, rejecting any
/// escape. `roots` is the host-supplied (trusted) alias table; guests
/// never see host paths.
pub fn resolve_alias(
    alias: &str,
    rel_path: &str,
    roots: &std::collections::BTreeMap<String, PathBuf>,
) -> Result<PathBuf, AliasError> {
    if !KNOWN_ALIASES.contains(&alias) {
        return Err(AliasError::UnknownAlias(alias.to_string()));
    }
    let Some(root) = roots.get(alias) else {
        return Err(AliasError::PolicyDenied(format!("alias {alias} has no root configured")));
    };
    if rel_path.is_empty() || rel_path.contains('\0') {
        return Err(AliasError::InvalidArgument("rel-path must be non-empty and NUL-free".into()));
    }
    let rel = Path::new(rel_path);
    if rel.is_absolute() {
        return Err(AliasError::PolicyDenied("absolute rel-path rejected".into()));
    }
    let mut out = root.clone();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => {
                // Reject symlink components as they are walked.
                let candidate = out.join(part);
                if fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(AliasError::PolicyDenied(format!(
                        "symlink component rejected: {}",
                        candidate.display()
                    )));
                }
                out.push(part);
            }
            Component::ParentDir => {
                return Err(AliasError::PolicyDenied("`..` in rel-path rejected".into()));
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => {
                return Err(AliasError::PolicyDenied("absolute rel-path rejected".into()));
            }
        }
    }
    // Final component must not itself be a symlink.
    if fs::symlink_metadata(&out).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(AliasError::PolicyDenied(format!(
            "symlink target rejected: {}",
            out.display()
        )));
    }
    Ok(out)
}

/// Reject a symlink file before reading/writing it.
pub fn reject_symlink(path: &Path) -> Result<(), AliasError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(AliasError::PolicyDenied(format!(
                "symlink target rejected: {}",
                path.display()
            )))
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AliasError::Io(format!("lstat {}: {e}", path.display()))),
    }
}
