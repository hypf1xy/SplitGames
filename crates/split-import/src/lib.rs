// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-import` (P2-03): static, zero-JS-execution conversion of
//! PartyDeck `.pd2` / `handler.json` v3, Nucleus `.js` / `.nc` and
//! Janus `.js` handlers into validated `recipe.toml` drafts plus
//! `MIGRATION_NOTES.md`. Source files are never modified or copied;
//! Nucleus handler content is only ever read from the user's local file.

pub mod cli;
pub mod draft;
pub mod error;
pub mod io;
pub mod janus;
pub mod js_ast;
pub mod nucleus;
pub mod partydeck;
pub mod render;

use std::fs;
use std::path::{Path, PathBuf};

pub use cli::cli_main;
pub use draft::{ImportedDraft, SourceKind};
pub use error::ImportError;

use io::{check_output_not_exists, read_text_regular_capped, read_zip_root_entry, write_atomic};
use js_ast::{JsExtract, parse_js};
use nucleus::convert_nucleus_js;
use partydeck::convert_partydeck_json;

#[derive(Debug, Clone)]
pub struct FileResult {
    pub source: PathBuf,
    pub slug: String,
    pub recipe_path: PathBuf,
    pub notes_path: PathBuf,
    pub source_kind: SourceKind,
    pub warnings: Vec<String>,
}

fn detect_kind(extract: &JsExtract) -> Result<SourceKind, ImportError> {
    const JANUS_KEYS: &[&str] = &[
        "Game.minimumJanusVersion",
        "Game.goldbergInvites",
        "Game.goldberg",
        "Game.unityUiScale",
        "Game.resizeGame",
        "Game.exeName",
        "Game.appid",
        "Game.isolation",
        "Game.launchMessage",
        "Game.mirrorCopyInstead",
        "Game.staggerSeconds",
        "Game.hostPlayer",
        "Game.launcherStartsGame",
    ];
    const NUCLEUS_KEYS: &[&str] = &[
        "Game.ExecutableName",
        "Game.ExecutableNames",
        "Game.GUID",
        "Game.SteamID",
    ];
    if JANUS_KEYS.iter().any(|k| extract.assignments.contains_key(*k)) {
        Ok(SourceKind::Janus)
    } else if NUCLEUS_KEYS.iter().any(|k| extract.assignments.contains_key(*k)) {
        Ok(SourceKind::Nucleus)
    } else {
        Err(ImportError::UnknownFormat(
            "no recognizable Game.* handler fields".to_string(),
        ))
    }
}

fn convert_js_file(source: &Path, text: &str) -> Result<ImportedDraft, ImportError> {
    let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or("imported");
    let extract = parse_js(text, source.to_string_lossy().as_ref())?;
    match detect_kind(&extract)? {
        SourceKind::Janus => {
            janus::convert_janus_js(&extract, &source.display().to_string(), stem)
        }
        SourceKind::Nucleus => convert_nucleus_js(&extract, &source.display().to_string(), stem),
        SourceKind::PartyDeck => Err(ImportError::UnknownFormat(
            "JavaScript input cannot be a PartyDeck handler".to_string(),
        )),
    }
}

fn convert_single(input: &Path) -> Result<ImportedDraft, ImportError> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("pd2") => {
            let raw = read_zip_root_entry(input, "handler.json")?;
            let text = String::from_utf8(raw).map_err(|e| ImportError::Parse(format!(
                "{} is not valid UTF-8: {e}",
                input.display()
            )))?;
            convert_partydeck_json(&text, &input.display().to_string())
        }
        Some("nc") | Some("zip") => {
            let raw = read_zip_root_entry(input, "handler.js")?;
            let text = String::from_utf8(raw).map_err(|e| ImportError::Parse(format!(
                "{} is not valid UTF-8: {e}",
                input.display()
            )))?;
            convert_js_file(input, &text)
        }
        Some("js") => {
            let text = read_text_regular_capped(input)?;
            convert_js_file(input, &text)
        }
        Some("json") => {
            let text = read_text_regular_capped(input)?;
            convert_partydeck_json(&text, &input.display().to_string())
        }
        Some(other) => Err(ImportError::UnsupportedExtension(other.to_string())),
        None => Err(ImportError::UnsupportedExtension(
            "missing extension".to_string(),
        )),
    }
}

fn default_out_dir(input: &Path) -> PathBuf {
    if input.is_dir() {
        PathBuf::from(format!("{}.imported", input.display()))
    } else {
        input
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
    }
}

/// Imports one handler file or every supported handler file in a directory.
/// Writes `<slug>.recipe.toml` and `<slug>.MIGRATION_NOTES.md` into `out_dir`.
pub fn import_path(input: &Path, out_dir: Option<&Path>, force: bool) -> Result<Vec<FileResult>, ImportError> {
    let meta = fs::symlink_metadata(input).map_err(|e| ImportError::Io {
        path: input.to_path_buf(),
        source: e,
    })?;
    if meta.file_type().is_symlink() {
        return Err(ImportError::Symlink(input.to_path_buf()));
    }
    let out_dir = out_dir.map_or_else(|| default_out_dir(input), PathBuf::from);
    let inputs: Vec<PathBuf> = if meta.is_dir() {
        let mut files = Vec::new();
        for entry in fs::read_dir(input).map_err(|e| ImportError::Io {
            path: input.to_path_buf(),
            source: e,
        })? {
            let p = entry.map_err(|e| ImportError::Io {
                path: input.to_path_buf(),
                source: e,
            })?.path();
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            if matches!(ext.as_deref(), Some("js" | "nc" | "pd2" | "json" | "zip"))
                && fs::symlink_metadata(&p)
                    .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
            {
                files.push(p);
            }
        }
        files.sort();
        if files.is_empty() {
            return Err(ImportError::Parse(format!(
                "No handler files (*.js, *.nc, *.zip, *.pd2, *.json) found in {}",
                input.display()
            )));
        }
        files
    } else if meta.is_file() {
        vec![input.to_path_buf()]
    } else {
        return Err(ImportError::Parse(format!(
            "Input must be a handler file or directory: {}",
            input.display()
        )));
    };

    let mut results = Vec::with_capacity(inputs.len());
    for input_file in &inputs {
        let draft = convert_single(input_file)?;
        let recipe_path = out_dir.join(format!("{}.recipe.toml", draft.slug));
        let notes_path = out_dir.join(format!("{}.MIGRATION_NOTES.md", draft.slug));
        check_output_not_exists(&recipe_path, force)?;
        check_output_not_exists(&notes_path, force)?;
        write_atomic(&recipe_path, draft.toml.as_bytes())?;
        write_atomic(&notes_path, draft.notes.as_bytes())?;
        results.push(FileResult {
            source: input_file.clone(),
            slug: draft.slug,
            recipe_path,
            notes_path,
            source_kind: draft.source_kind,
            warnings: draft.warnings,
        });
    }
    Ok(results)
}
