// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Key-level diff between a baseline snapshot and a post-run snapshot.
//!
//! Known config formats are parsed with `split_core::config_patch`
//! (`ParsedConfigDoc::entries`); unknown or unparseable files are reported
//! as file-level changes only and never produce `[[config]]` entries.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use split_core::config_patch::ParsedConfigDoc;
use split_handler_spec::ConfigFormat;

use crate::snapshot::Snapshot;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KeyChange {
    pub key: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileDiff {
    pub rel: String,
    pub format: Option<ConfigFormat>,
    pub changes: Vec<KeyChange>,
    pub file_changed_only: bool,
    pub parse_error: Option<String>,
}

pub fn infer_format(rel: &str) -> Option<ConfigFormat> {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".user.reg") || lower == "user.reg" {
        return Some(ConfigFormat::Registry);
    }
    match lower.rsplit('.').next() {
        Some("ini") => Some(ConfigFormat::Ini),
        Some("json") => Some(ConfigFormat::Json),
        Some("toml") => Some(ConfigFormat::Toml),
        Some("yaml") | Some("yml") => Some(ConfigFormat::Yaml),
        Some("vdf") => Some(ConfigFormat::Vdf),
        Some("cfg") => Some(ConfigFormat::Cfg),
        Some("xml") => Some(ConfigFormat::Xml),
        _ => None,
    }
}

fn entries_of(bytes: Option<&[u8]>, format: ConfigFormat) -> Result<BTreeMap<String, Value>, String> {
    let Some(bytes) = bytes else {
        return Ok(BTreeMap::new());
    };
    ParsedConfigDoc::parse(format, bytes)?.entries()
}

pub fn diff_snapshot(baseline: &Snapshot, after: &Snapshot) -> Vec<FileDiff> {
    let mut rels: Vec<String> = baseline
        .files
        .keys()
        .chain(after.files.keys())
        .map(Clone::clone)
        .collect();
    rels.sort();
    rels.dedup();

    let mut out = Vec::new();
    for rel in rels {
        let base = baseline.files.get(&rel);
        let next = after.files.get(&rel);
        if base.is_some_and(|b| next.is_some_and(|n| b.bytes == n.bytes)) {
            continue;
        }
        let Some(format) = infer_format(&rel) else {
            out.push(FileDiff {
                rel,
                format: None,
                changes: Vec::new(),
                file_changed_only: true,
                parse_error: None,
            });
            continue;
        };
        let base_entries = entries_of(base.map(|f| f.bytes.as_slice()), format);
        let after_entries = entries_of(next.map(|f| f.bytes.as_slice()), format);
        let (base_entries, after_entries) = match (base_entries, after_entries) {
            (Ok(b), Ok(a)) => (b, a),
            (Err(e), _) | (_, Err(e)) => {
                out.push(FileDiff {
                    rel,
                    format: Some(format),
                    changes: Vec::new(),
                    file_changed_only: true,
                    parse_error: Some(e),
                });
                continue;
            }
        };
        let mut keys: Vec<String> = base_entries
            .keys()
            .chain(after_entries.keys())
            .map(Clone::clone)
            .collect();
        keys.sort();
        keys.dedup();
        let mut changes = Vec::new();
        for key in keys {
            let before = base_entries.get(&key).cloned();
            let after_v = after_entries.get(&key).cloned();
            if before != after_v {
                changes.push(KeyChange {
                    key,
                    before,
                    after: after_v,
                });
            }
        }
        out.push(FileDiff {
            rel,
            format: Some(format),
            changes,
            file_changed_only: false,
            parse_error: None,
        });
    }
    out
}
