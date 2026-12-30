// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-import <input> [--out DIR] [--force] [--json]` — static draft
//! conversion; never executes JavaScript and never launches a game.

use std::path::Path;

use serde::Serialize;

use crate::import_path;

pub fn print_usage() {
    println!(
        "Usage:\n  split-import <handler.js|handler.nc|handler.pd2|handler.json|dir> [--out DIR] [--force] [--json]\n  Writes <slug>.recipe.toml and <slug>.MIGRATION_NOTES.md into DIR (default: input parent, or <dir>.imported for a directory)."
    );
}

#[derive(Debug, Serialize)]
struct ImportReport {
    imported: Vec<FileReport>,
}

#[derive(Debug, Serialize)]
struct FileReport {
    source: String,
    slug: String,
    recipe: String,
    notes: String,
    source_kind: String,
    warnings: Vec<String>,
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        print_usage();
        return 0;
    }
    let mut input: Option<String> = None;
    let mut out: Option<String> = None;
    let mut force = false;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--force" => {
                force = true;
                i += 1;
            }
            "--json" => {
                json = true;
                i += 1;
            }
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("ERROR: Missing path after --out");
                    return 2;
                };
                out = Some(val.clone());
                i += 2;
            }
            flag if flag.starts_with('-') => {
                eprintln!("ERROR: Unknown flag: {flag}");
                print_usage();
                return 2;
            }
            pos => {
                if input.is_none() {
                    input = Some(pos.to_string());
                } else {
                    eprintln!("ERROR: Unexpected argument: {pos}");
                    print_usage();
                    return 2;
                }
                i += 1;
            }
        }
    }
    let Some(in_path) = input else {
        print_usage();
        return 2;
    };
    match import_path(Path::new(&in_path), out.as_deref().map(Path::new), force) {
        Ok(results) => {
            if json {
                let report = ImportReport {
                    imported: results
                        .iter()
                        .map(|r| FileReport {
                            source: r.source.display().to_string(),
                            slug: r.slug.clone(),
                            recipe: r.recipe_path.display().to_string(),
                            notes: r.notes_path.display().to_string(),
                            source_kind: source_kind_label(r.source_kind).to_string(),
                            warnings: r.warnings.clone(),
                        })
                        .collect(),
                };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
            } else {
                for r in &results {
                    println!(
                        "[split-import] {} -> {} (kind: {})",
                        r.source.display(),
                        r.recipe_path.display(),
                        source_kind_label(r.source_kind)
                    );
                    for w in &r.warnings {
                        eprintln!("[split-import] WARN ({}): {w}", r.slug);
                    }
                }
            }
            0
        }
        Err(e) => {
            eprintln!("ERROR: {e}");
            1
        }
    }
}

fn source_kind_label(kind: crate::SourceKind) -> &'static str {
    match kind {
        crate::SourceKind::PartyDeck => "partydeck",
        crate::SourceKind::Nucleus => "nucleus",
        crate::SourceKind::Janus => "janus",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cli_imports_partydeck_json_file() {
        let td = tempfile::tempdir().unwrap();
        let src = td.path().join("handler.json");
        fs::write(
            &src,
            r#"{"name":"Demo Game","exec":"demo.exe","spec_ver":3,"use_goldberg":true,"steam_appid":12345}"#,
        )
        .unwrap();
        let out_dir = td.path().join("out");
        let code = cli_main(&[
            src.to_string_lossy().to_string(),
            "--out".to_string(),
            out_dir.to_string_lossy().to_string(),
        ]);
        assert_eq!(code, 0);
        assert!(out_dir.join("demo-game.recipe.toml").is_file());
        assert!(out_dir.join("demo-game.MIGRATION_NOTES.md").is_file());
        // Refuse overwrite without --force.
        let code2 = cli_main(&[
            src.to_string_lossy().to_string(),
            "--out".to_string(),
            out_dir.to_string_lossy().to_string(),
        ]);
        assert_eq!(code2, 1);
    }
}
