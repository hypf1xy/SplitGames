// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! "Bana Öğret" (P2-01): intersect two teach rounds to filter noise.
//!
//! A key is accepted only when it changes in *both* rounds from the same
//! baseline *to the same final value*. Keys seen in only one round
//! (timestamps, counters, random IDs) and keys whose final value differs
//! between rounds (volatile fields) are rejected, never emitted.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use split_handler_spec::{ConfigMergeMode, ConfigOp, ConfigPatchEntry, ConfigRoot, validate_safe_rel_path};

use crate::diff::{FileDiff, diff_snapshot};
use crate::error::ProbeError;
use crate::snapshot::Snapshot;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectionReason {
    SingleRound,
    ValueMismatch,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RejectedChange {
    pub rel: String,
    pub key: String,
    pub reason: RejectionReason,
    pub round1_after: Option<Value>,
    pub round2_after: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TeachResult {
    pub accepted: Vec<ConfigOp>,
    pub rejected: Vec<RejectedChange>,
    pub files_considered: usize,
}

pub struct TeachOptions {
    pub root: ConfigRoot,
    pub slug: Option<String>,
}

pub fn parse_root(raw: &str) -> Result<ConfigRoot, ProbeError> {
    match raw {
        "game" => Ok(ConfigRoot::Game),
        "windata" => Ok(ConfigRoot::Windata),
        "home" => Ok(ConfigRoot::Home),
        "prefix" => Ok(ConfigRoot::Prefix),
        _ => Err(ProbeError::InvalidRoot(raw.to_string())),
    }
}

pub fn teach(
    baseline: &Snapshot,
    round1: &Snapshot,
    round2: &Snapshot,
    opts: &TeachOptions,
) -> Result<TeachResult, ProbeError> {
    if let Some(slug) = &opts.slug
        && !split_core::valid_slug(slug)
    {
        return Err(ProbeError::InvalidSlug(slug.clone()));
    }
    for rel in baseline
        .files
        .keys()
        .chain(round1.files.keys())
        .chain(round2.files.keys())
    {
        validate_safe_rel_path("snapshot", rel).map_err(|_| ProbeError::UnsafeRelPath(rel.clone()))?;
    }

    let diff1 = diff_snapshot(baseline, round1);
    let diff2 = diff_snapshot(baseline, round2);
    let by_rel1: BTreeMap<&str, &FileDiff> = diff1.iter().map(|d| (d.rel.as_str(), d)).collect();
    let by_rel2: BTreeMap<&str, &FileDiff> = diff2.iter().map(|d| (d.rel.as_str(), d)).collect();

    let mut rels: Vec<&str> = by_rel1
        .keys()
        .chain(by_rel2.keys())
        .copied()
        .collect();
    rels.sort();
    rels.dedup();

    let files_considered = rels.len();
    let mut accepted: Vec<ConfigOp> = Vec::new();
    let mut rejected: Vec<RejectedChange> = Vec::new();

    for rel in rels {
        let (Some(d1), Some(d2)) = (by_rel1.get(rel), by_rel2.get(rel)) else {
            // File changed in only one round: every change is noise by definition.
            let only = by_rel1.get(rel).or(by_rel2.get(rel)).copied();
            if let Some(diff) = only {
                for change in &diff.changes {
                    rejected.push(RejectedChange {
                        rel: rel.to_string(),
                        key: change.key.clone(),
                        reason: RejectionReason::SingleRound,
                        round1_after: by_rel1.get(rel).and_then(|d| {
                            d.changes
                                .iter()
                                .find(|c| c.key == change.key)
                                .and_then(|c| c.after.clone())
                        }),
                        round2_after: by_rel2.get(rel).and_then(|d| {
                            d.changes
                                .iter()
                                .find(|c| c.key == change.key)
                                .and_then(|c| c.after.clone())
                        }),
                    });
                }
            }
            continue;
        };
        if d1.file_changed_only || d2.file_changed_only {
            // Unparseable / unknown format: no key-level evidence, skip.
            continue;
        }
        let mut sets: BTreeMap<String, Value> = BTreeMap::new();
        let mut removals: Vec<ConfigPatchEntry> = Vec::new();
        let mut keys: Vec<&str> = d1
            .changes
            .iter()
            .chain(d2.changes.iter())
            .map(|c| c.key.as_str())
            .collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let c1 = d1.changes.iter().find(|c| c.key == key);
            let c2 = d2.changes.iter().find(|c| c.key == key);
            match (c1, c2) {
                (Some(a), Some(b)) if a.after == b.after && a.before == b.before => {
                    match &a.after {
                        Some(v) => {
                            sets.insert(key.to_string(), v.clone());
                        }
                        None => {
                            removals.push(ConfigPatchEntry {
                                path: key.to_string(),
                                value: None,
                                remove: true,
                            });
                        }
                    }
                }
                (Some(a), Some(b)) => {
                    rejected.push(RejectedChange {
                        rel: rel.to_string(),
                        key: key.to_string(),
                        reason: RejectionReason::ValueMismatch,
                        round1_after: a.after.clone(),
                        round2_after: b.after.clone(),
                    });
                }
                (Some(_), None) | (None, Some(_)) | (None, None) => {
                    rejected.push(RejectedChange {
                        rel: rel.to_string(),
                        key: key.to_string(),
                        reason: RejectionReason::SingleRound,
                        round1_after: c1.and_then(|c| c.after.clone()),
                        round2_after: c2.and_then(|c| c.after.clone()),
                    });
                }
            }
        }
        if !sets.is_empty() || !removals.is_empty() {
            let Some(format) = d1.format else {
                continue;
            };
            accepted.push(ConfigOp {
                root: opts.root,
                file: rel.to_string(),
                format,
                merge: ConfigMergeMode::OwnedKeys3way,
                set: sets,
                ops: removals,
            });
        }
    }

    Ok(TeachResult {
        files_considered,
        accepted,
        rejected,
    })
}
