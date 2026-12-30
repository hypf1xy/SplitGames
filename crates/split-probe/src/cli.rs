// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-probe teach <baseline> <round1> <round2>` — offline two-round
//! snapshot diff. Never launches a game; the user captures snapshots of the
//! clean overlay before/after each teach round.

use std::path::Path;

use serde::Serialize;

use crate::render::render_config_fragment;
use crate::snapshot::load_snapshot;
use crate::teach::{TeachOptions, teach, parse_root};

pub fn print_usage() {
    println!(
        "Usage:\n  split-probe teach <baseline-dir> <round1-dir> <round2-dir> [--root game|windata|home|prefix] [--slug SLUG] [--out FRAGMENT.toml] [--json]"
    );
}

#[derive(Debug, Serialize)]
struct TeachReport {
    accepted: Vec<split_handler_spec::ConfigOp>,
    rejected: Vec<crate::teach::RejectedChange>,
    files_considered: usize,
    fragment: String,
}

fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let tmp = parent.join(format!(".{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("fragment")));
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        print_usage();
        return 0;
    }
    if args[0] != "teach" {
        eprintln!("ERROR: unknown subcommand: {}", args[0]);
        print_usage();
        return 2;
    }
    let mut positional: Vec<String> = Vec::new();
    let mut root: Option<String> = None;
    let mut out: Option<String> = None;
    let mut slug: Option<String> = None;
    let mut json = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = Some(args[i + 1].clone());
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out = Some(args[i + 1].clone());
                i += 2;
            }
            "--slug" if i + 1 < args.len() => {
                slug = Some(args[i + 1].clone());
                i += 2;
            }
            "--json" => {
                json = true;
                i += 1;
            }
            "-h" | "--help" => {
                print_usage();
                return 0;
            }
            _ if !args[i].starts_with('-') => {
                positional.push(args[i].clone());
                i += 1;
            }
            _ => {
                eprintln!("ERROR: unknown argument: {}", args[i]);
                print_usage();
                return 2;
            }
        }
    }
    if positional.len() != 3 {
        eprintln!("ERROR: teach requires exactly three snapshot directories (baseline, round1, round2).");
        print_usage();
        return 2;
    }
    let root = match parse_root(root.as_deref().unwrap_or("game")) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let baseline = match load_snapshot(Path::new(&positional[0])) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let round1 = match load_snapshot(Path::new(&positional[1])) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let round2 = match load_snapshot(Path::new(&positional[2])) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let result = match teach(
        &baseline,
        &round1,
        &round2,
        &TeachOptions {
            root,
            slug: slug.clone(),
        },
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let fragment = render_config_fragment(&result.accepted);
    if result.accepted.is_empty() {
        eprintln!("NOTE: no stable two-round changes detected; no [[config]] blocks generated.");
    }
    if json {
        let report = TeachReport {
            accepted: result.accepted,
            rejected: result.rejected,
            files_considered: result.files_considered,
            fragment,
        };
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        return 0;
    }
    if let Some(out_path) = out {
        if let Err(e) = write_atomic(Path::new(&out_path), &fragment) {
            eprintln!("ERROR: failed writing {out_path}: {e}");
            return 1;
        }
        eprintln!("Wrote {}", out_path);
        return 0;
    }
    print!("{fragment}");
    0
}
