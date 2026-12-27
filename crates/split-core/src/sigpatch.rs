// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe wildcard AOB (Array of Bytes) `.sigpatch` matcher and atomic applier.
//!
//! Guarantees:
//! - Optional `target_sha256` is verified BEFORE scanning or modifying any file.
//! - `expected_matches` defaults to 1 and must match exactly (0 or >N triggers mismatch).
//! - All bounds checks (`match_pos + replace_at + replace_bytes.len()`) are overflow-safe.
//! - On mismatch with `on_mismatch = abort`, returns `ErrorCode::AobMismatch` (exit 13)
//!   without modifying the target file.
//! - Multi-patch batches operate on an in-memory buffer and write atomically only when
//!   every patch succeeds.

use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use split_handler_spec::{ErrorCode, PatchMismatchPolicy, PatchOp, PatchPlanStatus, PlannedPatch};

use crate::sha256::sha256_hex;
use crate::sysutil::write_atomic;

pub const MAX_SIGPATCH_TARGET_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PATTERN_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AobByte {
    pub value: u8,
    pub mask: u8, // 0xFF exact, 0x00 full wildcard, 0xF0 / 0x0F nibble wildcard
}

impl AobByte {
    #[inline]
    pub fn matches(self, byte: u8) -> bool {
        (byte & self.mask) == (self.value & self.mask)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AobPattern {
    bytes: Vec<AobByte>,
}

impl AobPattern {
    pub fn parse(raw: &str) -> Result<Self, AobError> {
        let mut bytes = Vec::new();
        let mut has_concrete = false;
        for tok in raw.split_whitespace() {
            if bytes.len() >= MAX_PATTERN_BYTES {
                return Err(AobError::InvalidPattern(format!(
                    "pattern exceeds {MAX_PATTERN_BYTES} bytes"
                )));
            }
            if tok == "?" || tok == "??" || tok == "*" || tok == "**" {
                bytes.push(AobByte { value: 0, mask: 0 });
                continue;
            }
            if tok.len() != 2 {
                return Err(AobError::InvalidPattern(format!(
                    "invalid token {tok:?} (expected 2 hex digits or wildcard)"
                )));
            }
            let b = tok.as_bytes();
            let (hi_val, hi_mask) = parse_nibble(b[0])?;
            let (lo_val, lo_mask) = parse_nibble(b[1])?;
            let mask = (hi_mask << 4) | lo_mask;
            if mask != 0 {
                has_concrete = true;
            }
            bytes.push(AobByte {
                value: (hi_val << 4) | lo_val,
                mask,
            });
        }
        if bytes.is_empty() {
            return Err(AobError::InvalidPattern("pattern must not be empty".to_string()));
        }
        if !has_concrete {
            return Err(AobError::InvalidPattern(
                "pattern must contain at least one concrete byte or nibble".to_string(),
            ));
        }
        Ok(Self { bytes })
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Scans `haystack` for all overlapping matches of this pattern.
    pub fn find_all(&self, haystack: &[u8]) -> Vec<usize> {
        let pat_len = self.bytes.len();
        if pat_len == 0 || pat_len > haystack.len() {
            return Vec::new();
        }
        let mut matches = Vec::new();
        let last_start = haystack.len() - pat_len;
        let first = self.bytes[0];
        for i in 0..=last_start {
            if !first.matches(haystack[i]) {
                continue;
            }
            if self.bytes[1..]
                .iter()
                .zip(&haystack[i + 1..i + pat_len])
                .all(|(p, b)| p.matches(*b))
            {
                matches.push(i);
            }
        }
        matches
    }
}

fn parse_nibble(b: u8) -> Result<(u8, u8), AobError> {
    match b {
        b'?' => Ok((0, 0x00)),
        b'0'..=b'9' => Ok((b - b'0', 0x0F)),
        b'a'..=b'f' => Ok((b - b'a' + 10, 0x0F)),
        b'A'..=b'F' => Ok((b - b'A' + 10, 0x0F)),
        _ => Err(AobError::InvalidPattern(format!(
            "invalid hex nibble {:?}",
            b as char
        ))),
    }
}

/// Parses concrete hex bytes (no wildcards allowed) with optional whitespace.
pub fn parse_hex_bytes(raw: &str) -> Result<Vec<u8>, AobError> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() || !compact.len().is_multiple_of(2) {
        return Err(AobError::InvalidReplaceBytes(
            "replace_bytes must contain a non-empty even number of hex digits".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(compact.len() / 2);
    let bs = compact.as_bytes();
    for pair in bs.as_chunks::<2>().0 {
        let hi = hex_digit(pair[0])?;
        let lo = hex_digit(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_digit(b: u8) -> Result<u8, AobError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(AobError::InvalidReplaceBytes(format!(
            "invalid hex digit {:?}",
            b as char
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AobError {
    #[error("E_AOB_MISMATCH: invalid AOB pattern: {0}")]
    InvalidPattern(String),
    #[error("E_AOB_MISMATCH: invalid replacement bytes: {0}")]
    InvalidReplaceBytes(String),
    #[error("E_AOB_MISMATCH: target SHA-256 mismatch for {file} (expected {expected}, got {actual})")]
    Sha256Mismatch {
        file: String,
        expected: String,
        actual: String,
    },
    #[error("E_AOB_MISMATCH: pattern in {file} matched {actual} time(s), expected {expected}")]
    MatchCountMismatch {
        file: String,
        expected: u32,
        actual: usize,
    },
    #[error("E_AOB_MISMATCH: replacement range out of bounds in {file} at offset {offset}")]
    OutOfBounds { file: String, offset: usize },
    #[error("E_AOB_MISMATCH: I/O error on {file}: {message}")]
    Io { file: String, message: String },
}

impl AobError {
    pub const fn code(&self) -> ErrorCode {
        ErrorCode::AobMismatch
    }
}

/// Evaluates a single `PatchOp` against target bytes without modifying them.
pub fn plan_aob_patch(data: &[u8], op: &PatchOp) -> Result<(PlannedPatch, Option<String>), AobError> {
    let actual_sha = sha256_hex(data);
    if let Some(expected_sha) = &op.target_sha256
        && !actual_sha.eq_ignore_ascii_case(expected_sha)
    {
        let msg = format!(
            "target SHA-256 mismatch for {} (expected {expected_sha}, got {actual_sha})",
            op.file
        );
        return match op.on_mismatch {
            PatchMismatchPolicy::Abort => Err(AobError::Sha256Mismatch {
                file: op.file.clone(),
                expected: expected_sha.clone(),
                actual: actual_sha,
            }),
            PatchMismatchPolicy::Warn | PatchMismatchPolicy::Skip => Ok((
                PlannedPatch {
                    file: op.file.clone(),
                    pattern: op.pattern.clone(),
                    replace_at: op.replace_at,
                    replace_bytes: op.replace_bytes.clone(),
                    expected_matches: op.expected_matches,
                    target_sha256: op.target_sha256.clone(),
                    actual_sha256: Some(actual_sha),
                    on_mismatch: op.on_mismatch,
                    status: PatchPlanStatus::Mismatch,
                    match_offsets: Vec::new(),
                },
                Some(format!("AOB patch skipped ({:?}): {msg}", op.on_mismatch)),
            )),
        };
    }

    let pat = AobPattern::parse(&op.pattern)?;
    let repl = parse_hex_bytes(&op.replace_bytes)?;
    let matches = pat.find_all(data);

    if matches.len() != op.expected_matches as usize {
        // Check if replacement bytes are already present at an otherwise expected position only when
        // target_sha256 was not pinning pre-patch bytes.
        let msg = format!(
            "pattern in {} matched {} time(s), expected {}",
            op.file,
            matches.len(),
            op.expected_matches
        );
        return match op.on_mismatch {
            PatchMismatchPolicy::Abort => Err(AobError::MatchCountMismatch {
                file: op.file.clone(),
                expected: op.expected_matches,
                actual: matches.len(),
            }),
            PatchMismatchPolicy::Warn | PatchMismatchPolicy::Skip => Ok((
                PlannedPatch {
                    file: op.file.clone(),
                    pattern: op.pattern.clone(),
                    replace_at: op.replace_at,
                    replace_bytes: op.replace_bytes.clone(),
                    expected_matches: op.expected_matches,
                    target_sha256: op.target_sha256.clone(),
                    actual_sha256: Some(actual_sha),
                    on_mismatch: op.on_mismatch,
                    status: PatchPlanStatus::Skipped,
                    match_offsets: matches,
                },
                Some(format!("AOB patch skipped ({:?}): {msg}", op.on_mismatch)),
            )),
        };
    }

    for &off in &matches {
        let start = off
            .checked_add(op.replace_at)
            .ok_or_else(|| AobError::OutOfBounds {
                file: op.file.clone(),
                offset: off,
            })?;
        let end = start
            .checked_add(repl.len())
            .ok_or_else(|| AobError::OutOfBounds {
                file: op.file.clone(),
                offset: start,
            })?;
        if end > data.len() {
            return match op.on_mismatch {
                PatchMismatchPolicy::Abort => Err(AobError::OutOfBounds {
                    file: op.file.clone(),
                    offset: start,
                }),
                PatchMismatchPolicy::Warn | PatchMismatchPolicy::Skip => Ok((
                    PlannedPatch {
                        file: op.file.clone(),
                        pattern: op.pattern.clone(),
                        replace_at: op.replace_at,
                        replace_bytes: op.replace_bytes.clone(),
                        expected_matches: op.expected_matches,
                        target_sha256: op.target_sha256.clone(),
                        actual_sha256: Some(actual_sha),
                        on_mismatch: op.on_mismatch,
                        status: PatchPlanStatus::Skipped,
                        match_offsets: matches,
                    },
                    Some(format!(
                        "AOB patch skipped ({:?}): replacement out of bounds in {} at {start}",
                        op.on_mismatch, op.file
                    )),
                )),
            };
        }
    }

    let already = matches.iter().all(|&off| {
        let start = off + op.replace_at;
        &data[start..start + repl.len()] == repl.as_slice()
    });
    let status = if already {
        PatchPlanStatus::AlreadyPatched
    } else {
        PatchPlanStatus::Ready
    };
    Ok((
        PlannedPatch {
            file: op.file.clone(),
            pattern: op.pattern.clone(),
            replace_at: op.replace_at,
            replace_bytes: op.replace_bytes.clone(),
            expected_matches: op.expected_matches,
            target_sha256: op.target_sha256.clone(),
            actual_sha256: Some(actual_sha),
            on_mismatch: op.on_mismatch,
            status,
            match_offsets: matches,
        },
        None,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AobBatchOutcome {
    pub bytes: Vec<u8>,
    pub changed: bool,
    pub applied: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

/// Applies one or more `PatchOp`s to an in-memory buffer atomically.
///
/// The original `data` slice is never mutated; if any `on_mismatch = abort` patch fails,
/// `Err(AobError)` is returned before any replacement is persisted.
pub fn apply_aob_patches_to_bytes(data: &[u8], ops: &[PatchOp]) -> Result<AobBatchOutcome, AobError> {
    // Verify target_sha256 across all patches BEFORE applying any mutation.
    let initial_sha = sha256_hex(data);
    let mut warnings = Vec::new();
    let mut applied = 0usize;
    let mut skipped = 0usize;
    let mut changed = false;

    // Collect concrete edits first so multi-patch failure never produces partial output.
    let mut edits: Vec<(usize, Vec<u8>)> = Vec::new();
    for op in ops {
        if let Some(expected_sha) = &op.target_sha256
            && !initial_sha.eq_ignore_ascii_case(expected_sha)
        {
            match op.on_mismatch {
                PatchMismatchPolicy::Abort => {
                    return Err(AobError::Sha256Mismatch {
                        file: op.file.clone(),
                        expected: expected_sha.clone(),
                        actual: initial_sha,
                    });
                }
                PatchMismatchPolicy::Warn | PatchMismatchPolicy::Skip => {
                    skipped += 1;
                    warnings.push(format!(
                        "AOB patch skipped ({:?}): target SHA-256 mismatch for {} (expected {expected_sha}, got {initial_sha})",
                        op.on_mismatch, op.file
                    ));
                    continue;
                }
            }
        }
        let pat = AobPattern::parse(&op.pattern)?;
        let repl = parse_hex_bytes(&op.replace_bytes)?;
        let matches = pat.find_all(data);
        if matches.len() != op.expected_matches as usize {
            match op.on_mismatch {
                PatchMismatchPolicy::Abort => {
                    return Err(AobError::MatchCountMismatch {
                        file: op.file.clone(),
                        expected: op.expected_matches,
                        actual: matches.len(),
                    });
                }
                PatchMismatchPolicy::Warn | PatchMismatchPolicy::Skip => {
                    skipped += 1;
                    warnings.push(format!(
                        "AOB patch skipped ({:?}): pattern in {} matched {} time(s), expected {}",
                        op.on_mismatch,
                        op.file,
                        matches.len(),
                        op.expected_matches
                    ));
                    continue;
                }
            }
        }
        let mut op_valid = true;
        let mut op_edits = Vec::with_capacity(matches.len());
        for off in matches {
            let start = off
                .checked_add(op.replace_at)
                .ok_or_else(|| AobError::OutOfBounds {
                    file: op.file.clone(),
                    offset: off,
                })?;
            let end = start
                .checked_add(repl.len())
                .ok_or_else(|| AobError::OutOfBounds {
                    file: op.file.clone(),
                    offset: start,
                })?;
            if end > data.len() {
                match op.on_mismatch {
                    PatchMismatchPolicy::Abort => {
                        return Err(AobError::OutOfBounds {
                            file: op.file.clone(),
                            offset: start,
                        });
                    }
                    PatchMismatchPolicy::Warn | PatchMismatchPolicy::Skip => {
                        skipped += 1;
                        warnings.push(format!(
                            "AOB patch skipped ({:?}): replacement out of bounds in {} at {start}",
                            op.on_mismatch, op.file
                        ));
                        op_valid = false;
                        break;
                    }
                }
            }
            op_edits.push((start, repl.clone()));
        }
        if op_valid {
            applied += 1;
            edits.extend(op_edits);
        }
    }

    let mut out = data.to_vec();
    for (start, repl) in edits {
        if &out[start..start + repl.len()] != repl.as_slice() {
            out[start..start + repl.len()].copy_from_slice(&repl);
            changed = true;
        }
    }

    Ok(AobBatchOutcome {
        bytes: out,
        changed,
        applied,
        skipped,
        warnings,
    })
}

/// Reads a regular, non-symlink file capped to `MAX_SIGPATCH_TARGET_BYTES`.
pub fn read_target_regular(path: &Path) -> Result<Vec<u8>, AobError> {
    let meta = fs::symlink_metadata(path).map_err(|e| AobError::Io {
        file: path.display().to_string(),
        message: e.to_string(),
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(AobError::Io {
            file: path.display().to_string(),
            message: "refusing non-regular target file".to_string(),
        });
    }
    if meta.len() > MAX_SIGPATCH_TARGET_BYTES {
        return Err(AobError::Io {
            file: path.display().to_string(),
            message: format!("target exceeds {MAX_SIGPATCH_TARGET_BYTES} byte limit"),
        });
    }
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| AobError::Io {
            file: path.display().to_string(),
            message: e.to_string(),
        })?;
    let mut buf = Vec::new();
    f.take(MAX_SIGPATCH_TARGET_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| AobError::Io {
            file: path.display().to_string(),
            message: e.to_string(),
        })?;
    if buf.len() as u64 > MAX_SIGPATCH_TARGET_BYTES {
        return Err(AobError::Io {
            file: path.display().to_string(),
            message: "target grew past size limit while reading".to_string(),
        });
    }
    Ok(buf)
}

/// Applies AOB patches atomically to `dst`, reading from `src` (which may be read-only `$GAMEDIR`).
/// On any mismatch with `on_mismatch = abort`, `dst` is never created or modified.
pub fn apply_aob_patches_to_file(
    src: &Path,
    dst: &Path,
    ops: &[PatchOp],
) -> Result<AobBatchOutcome, AobError> {
    let data = read_target_regular(src)?;
    let outcome = apply_aob_patches_to_bytes(&data, ops)?;
    if outcome.changed || src != dst {
        write_atomic(dst, &outcome.bytes, 0o644).map_err(|e| AobError::Io {
            file: dst.display().to_string(),
            message: e.to_string(),
        })?;
    }
    Ok(outcome)
}

/// Parses a `.sigpatch` TOML document containing `[[patches]]` entries (`PatchOp`).
pub fn parse_sigpatch_toml(text: &str) -> Result<Vec<PatchOp>, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| format!("Invalid .sigpatch TOML: {e}"))?;
    let mut allowed_top = false;
    for (k, _) in doc.as_table().iter() {
        if k == "patches" {
            allowed_top = true;
        } else {
            return Err(format!("Unknown top-level field '{k}' in .sigpatch"));
        }
    }
    if !allowed_top {
        return Err("Missing required [[patches]] array in .sigpatch".to_string());
    }
    let arr = doc
        .get("patches")
        .and_then(|i| i.as_array_of_tables())
        .ok_or_else(|| "[[patches]] must be an array of tables".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, tbl) in arr.iter().enumerate() {
        for (k, _) in tbl.iter() {
            if !matches!(
                k,
                "kind"
                    | "file"
                    | "pattern"
                    | "replace_at"
                    | "replace_bytes"
                    | "expected_matches"
                    | "target_sha256"
                    | "on_mismatch"
            ) {
                return Err(format!("Unknown field '{k}' in patches[{idx}]"));
            }
        }
        let kind_str = tbl
            .get("kind")
            .and_then(|i| i.as_str())
            .ok_or_else(|| format!("patches[{idx}].kind must be a string"))?;
        if kind_str != "aob" {
            return Err(format!("patches[{idx}].kind must be \"aob\", got {kind_str:?}"));
        }
        let file = tbl
            .get("file")
            .and_then(|i| i.as_str())
            .ok_or_else(|| format!("patches[{idx}].file must be a string"))?
            .to_string();
        let pattern = tbl
            .get("pattern")
            .and_then(|i| i.as_str())
            .ok_or_else(|| format!("patches[{idx}].pattern must be a string"))?
            .to_string();
        let replace_at_i64 = tbl
            .get("replace_at")
            .and_then(|i| i.as_integer())
            .ok_or_else(|| format!("patches[{idx}].replace_at must be an integer"))?;
        let replace_at = usize::try_from(replace_at_i64)
            .map_err(|_| format!("patches[{idx}].replace_at must be >= 0"))?;
        let replace_bytes = tbl
            .get("replace_bytes")
            .and_then(|i| i.as_str())
            .ok_or_else(|| format!("patches[{idx}].replace_bytes must be a string"))?
            .to_string();
        let expected_matches = match tbl.get("expected_matches") {
            Some(v) => {
                let n = v
                    .as_integer()
                    .ok_or_else(|| format!("patches[{idx}].expected_matches must be an integer"))?;
                u32::try_from(n)
                    .ok()
                    .filter(|&x| x >= 1)
                    .ok_or_else(|| format!("patches[{idx}].expected_matches must be >= 1"))?
            }
            None => 1,
        };
        let target_sha256 = match tbl.get("target_sha256") {
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| format!("patches[{idx}].target_sha256 must be a string"))?
                    .to_string(),
            ),
            None => None,
        };
        let on_mismatch = match tbl.get("on_mismatch").and_then(|i| i.as_str()) {
            None | Some("abort") => PatchMismatchPolicy::Abort,
            Some("warn") => PatchMismatchPolicy::Warn,
            Some("skip") => PatchMismatchPolicy::Skip,
            Some(other) => {
                return Err(format!(
                    "patches[{idx}].on_mismatch invalid value {other:?} (expected warn|skip|abort)"
                ));
            }
        };
        // Validate pattern and replacement syntax up front.
        let _ = AobPattern::parse(&pattern).map_err(|e| e.to_string())?;
        let _ = parse_hex_bytes(&replace_bytes).map_err(|e| e.to_string())?;
        split_handler_spec::validate_safe_rel_path("patches[].file", &file)
            .map_err(|e| e.to_string())?;
        out.push(PatchOp {
            kind: split_handler_spec::PatchKind::Aob,
            file,
            pattern,
            replace_at,
            replace_bytes,
            expected_matches,
            target_sha256,
            on_mismatch,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use split_handler_spec::PatchKind;
    use tempfile::tempdir;

    fn mk_op(pattern: &str, replace_at: usize, replace_bytes: &str) -> PatchOp {
        PatchOp {
            kind: PatchKind::Aob,
            file: "game.bin".to_string(),
            pattern: pattern.to_string(),
            replace_at,
            replace_bytes: replace_bytes.to_string(),
            expected_matches: 1,
            target_sha256: None,
            on_mismatch: PatchMismatchPolicy::Abort,
        }
    }

    #[test]
    fn wildcard_and_nibble_pattern_match_and_apply() {
        let data = vec![0x90, 0x48, 0x8B, 0x45, 0x05, 0x74, 0x10, 0x90];
        let mut op = mk_op("48 8B 4? ?? 74 10", 4, "EB");
        op.target_sha256 = Some(sha256_hex(&data));

        let (planned, warn) = plan_aob_patch(&data, &op).unwrap();
        assert!(warn.is_none());
        assert_eq!(planned.status, PatchPlanStatus::Ready);
        assert_eq!(planned.match_offsets, vec![1]);

        let out = apply_aob_patches_to_bytes(&data, &[op]).unwrap();
        assert!(out.changed);
        assert_eq!(out.applied, 1);
        assert_eq!(out.bytes[5], 0xEB);
    }

    #[test]
    fn target_sha256_mismatch_returns_code_13_without_touching_file() {
        let td = tempdir().unwrap();
        let fp = td.path().join("game.bin");
        let original = vec![0x48, 0x8B, 0x05, 0x74, 0x08];
        fs::write(&fp, &original).unwrap();

        let mut op = mk_op("48 8B ?? 74", 3, "EB");
        op.target_sha256 = Some("0".repeat(64));

        let err = apply_aob_patches_to_file(&fp, &fp, &[op]).unwrap_err();
        assert_eq!(err.code(), ErrorCode::AobMismatch);
        assert_eq!(err.code().exit_code(), 13);
        assert_eq!(fs::read(&fp).unwrap(), original, "file must remain untouched");
    }

    #[test]
    fn expected_matches_zero_or_multiple_aborts_with_code_13() {
        let data = vec![0xAA, 0xBB, 0x00, 0xAA, 0xBB];
        let op_multi = mk_op("AA BB", 0, "CC DD");
        let err_multi = apply_aob_patches_to_bytes(&data, &[op_multi]).unwrap_err();
        assert_eq!(err_multi.code().exit_code(), 13);

        let op_zero = mk_op("DE AD BE EF", 0, "90");
        let err_zero = apply_aob_patches_to_bytes(&data, &[op_zero]).unwrap_err();
        assert_eq!(err_zero.code().exit_code(), 13);

        let mut op_expect_two = mk_op("AA BB", 0, "CC DD");
        op_expect_two.expected_matches = 2;
        let out = apply_aob_patches_to_bytes(&data, &[op_expect_two]).unwrap();
        assert_eq!(out.bytes, vec![0xCC, 0xDD, 0x00, 0xCC, 0xDD]);
    }

    #[test]
    fn skip_and_warn_policies_leave_bytes_unchanged() {
        let data = vec![0x01, 0x02, 0x03];
        let mut op_skip = mk_op("FF EE", 0, "90");
        op_skip.on_mismatch = PatchMismatchPolicy::Skip;
        let out = apply_aob_patches_to_bytes(&data, &[op_skip]).unwrap();
        assert!(!out.changed);
        assert_eq!(out.skipped, 1);
        assert_eq!(out.bytes, data);
        assert_eq!(out.warnings.len(), 1);
    }

    #[test]
    fn multi_patch_is_atomic_and_rejects_bad_bounds_or_patterns() {
        let data = vec![0x11, 0x22, 0x33, 0x44];
        let ok = mk_op("11 22", 0, "AA");
        let bad_oob = mk_op("33 44", 1, "BB CC");
        let err = apply_aob_patches_to_bytes(&data, &[ok, bad_oob]).unwrap_err();
        assert_eq!(err.code().exit_code(), 13);

        assert!(AobPattern::parse("?? ?? **").is_err(), "all-wildcard rejected");
        assert!(AobPattern::parse("ZZ").is_err(), "invalid hex rejected");
        assert!(parse_hex_bytes("4?").is_err(), "wildcard in replace rejected");
        assert!(parse_hex_bytes("ABC").is_err(), "odd hex length rejected");
    }

    #[test]
    fn parse_sigpatch_toml_works() {
        let raw = r#"
[[patches]]
kind = "aob"
file = "game.exe"
pattern = "48 8B ?? 74 08"
replace_at = 3
replace_bytes = "EB"
expected_matches = 1
on_mismatch = "abort"
"#;
        let ops = parse_sigpatch_toml(raw).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].file, "game.exe");
    }
}
