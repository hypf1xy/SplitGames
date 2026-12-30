// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-probe teach` — offline two-round snapshot diff.
//! `split-probe solve` — offline budget-limited search over launch axes.
//! `split-probe trace` — offline static + captured-trace draft generation.
//! None of the subcommands launches a game.

use std::path::Path;

use serde::Serialize;

use crate::draft::{DraftOptions, render_draft_recipe};
use crate::render::render_config_fragment;
use crate::snapshot::load_snapshot;
use crate::solve::{
    SolveBudget, SolveOptions, render_candidate_toml, simulate_trial, solve,
};
use crate::static_inspect::{inspect_binary_file, scan_layout};
use crate::teach::{TeachOptions, teach, parse_root};
use crate::trace::{build_report, parse_fanotify_jsonl, parse_strace, parse_winedebug, merge_facts, TraceFacts};

pub fn print_usage() {
    println!(
        "Usage:\n  split-probe teach <baseline-dir> <round1-dir> <round2-dir> [--root game|windata|home|prefix] [--slug SLUG] [--out FRAGMENT.toml] [--json]\n  split-probe solve <recipe.toml> --simulate [--max-trials N] [--max-time-ms N] [--ladder] [--legacy-netns] [--ntsync|--no-ntsync] [--out CANDIDATE.toml] [--json]\n  split-probe trace <game-dir> [--exe REL_EXE] [--strace FILE] [--winedebug FILE] [--fanotify FILE.jsonl] [--slug SLUG] [--name NAME] [--umu-gameid ID] [--umu-store STORE] [--out DRAFT.toml] [--json]"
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
    if args[0] == "solve" {
        return cli_solve(&args[1..]);
    }
    if args[0] == "trace" {
        return cli_trace(&args[1..]);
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

fn cli_solve(args: &[String]) -> i32 {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        print_usage();
        return 0;
    }
    let mut simulate = false;
    let mut ladder = false;
    let mut legacy_netns = false;
    let mut ntsync_override: Option<bool> = None;
    let mut out: Option<String> = None;
    let mut json = false;
    let mut budget = SolveBudget {
        max_trials: 12,
        max_elapsed_ms: 120_000,
    };
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--simulate" => {
                simulate = true;
                i += 1;
            }
            "--ladder" => {
                ladder = true;
                i += 1;
            }
            "--legacy-netns" => {
                legacy_netns = true;
                i += 1;
            }
            "--ntsync" => {
                ntsync_override = Some(true);
                i += 1;
            }
            "--no-ntsync" => {
                ntsync_override = Some(false);
                i += 1;
            }
            "--json" => {
                json = true;
                i += 1;
            }
            "--out" if i + 1 < args.len() => {
                out = Some(args[i + 1].clone());
                i += 2;
            }
            "--max-trials" if i + 1 < args.len() => {
                match args[i + 1].parse::<usize>() {
                    Ok(n) => budget.max_trials = n,
                    Err(_) => {
                        eprintln!("ERROR: invalid --max-trials value: {}", args[i + 1]);
                        return 2;
                    }
                }
                i += 2;
            }
            "--max-time-ms" if i + 1 < args.len() => {
                match args[i + 1].parse::<u64>() {
                    Ok(n) => budget.max_elapsed_ms = n,
                    Err(_) => {
                        eprintln!("ERROR: invalid --max-time-ms value: {}", args[i + 1]);
                        return 2;
                    }
                }
                i += 2;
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
    if positional.len() != 1 {
        eprintln!("ERROR: solve requires exactly one recipe.toml path.");
        print_usage();
        return 2;
    }
    if !simulate {
        eprintln!(
            "ERROR: real launches are not supported by this offline build; use --simulate \
             (host-compatibility simulation only, no game is launched)."
        );
        return 2;
    }
    let text = match std::fs::read_to_string(&positional[0]) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("ERROR: cannot read {}: {e}", positional[0]);
            return 1;
        }
    };
    let recipe = match split_handler_spec::parse_recipe_toml(&text) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ERROR: invalid recipe {}: {e}", positional[0]);
            return 1;
        }
    };
    if let Err(e) = split_handler_spec::validate_recipe(&recipe) {
        eprintln!("ERROR: recipe failed validation: {e}");
        return 1;
    }
    let avail = split_core::provider::ProviderAvailability {
        legacy_netns_opt_in: legacy_netns,
        ..split_core::provider::ProviderAvailability::default()
    };
    let ntsync_available = ntsync_override.unwrap_or_else(|| Path::new("/dev/ntsync").exists());
    let mut evaluator = |candidate: &crate::solve::Candidate| {
        simulate_trial(candidate, &recipe, &avail, ntsync_available)
    };
    let result = match solve(
        &recipe,
        &avail,
        &SolveOptions {
            ladder,
            legacy_netns_opt_in: legacy_netns,
        },
        &budget,
        &mut evaluator,
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).unwrap_or_default()
        );
        if result.recommendation.is_none() {
            return 1;
        }
        return 0;
    }
    eprintln!("SIMULATION ONLY — no game was launched.");
    for (idx, trial) in result.trials.iter().enumerate() {
        eprintln!(
            "trial {}: {} diff={} cost={} -> {} ({})",
            idx + 1,
            trial.candidate.id,
            trial.candidate.diff_count,
            trial.candidate.cost,
            if trial.outcome.passed { "PASS" } else { "FAIL" },
            trial.outcome.elapsed_ms,
        );
        for check in &trial.outcome.checks {
            if !check.passed {
                eprintln!("  FAIL {}: {}", check.name, check.detail);
            }
        }
    }
    let Some(recommendation) = &result.recommendation else {
        eprintln!(
            "No passing candidate within budget ({} trials, exhausted={}).",
            result.trials.len(),
            result.exhausted
        );
        return 1;
    };
    eprintln!("Recommendation (smallest passing diff): {}", recommendation.id);
    if let Some(out_path) = &out {
        match render_candidate_toml(&recipe, recommendation) {
            Ok(toml_text) => {
                if let Err(e) = write_atomic(Path::new(out_path), &toml_text) {
                    eprintln!("ERROR: failed writing {out_path}: {e}");
                    return 1;
                }
                eprintln!("Wrote candidate recipe: {out_path}");
            }
            Err(e) => {
                eprintln!("ERROR: {e}");
                return 1;
            }
        }
    }
    0
}

#[derive(Debug, Serialize)]
struct TraceReportJson {
    report: crate::trace::TraceReport,
    draft: String,
}

fn derive_slug(game_root: &Path) -> String {
    let raw = game_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "game".to_owned());
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '_' || lower == '.' {
            slug.push(lower);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.contains("..") {
        slug = slug.replace("..", ".");
    }
    let cleaned = slug.trim_matches(['-', '.']).to_owned();
    if cleaned.is_empty() {
        "game".to_owned()
    } else {
        cleaned
    }
}

fn cli_trace(args: &[String]) -> i32 {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        print_usage();
        return 0;
    }
    let mut positional: Vec<String> = Vec::new();
    let mut exe_rel: Option<String> = None;
    let mut strace: Option<String> = None;
    let mut winedebug: Option<String> = None;
    let mut fanotify: Option<String> = None;
    let mut slug: Option<String> = None;
    let mut name: Option<String> = None;
    let mut umu_gameid: Option<String> = None;
    let mut umu_store: Option<String> = None;
    let mut out: Option<String> = None;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--exe" | "--strace" | "--winedebug" | "--fanotify" | "--slug" | "--name"
            | "--umu-gameid" | "--umu-store" | "--out" if i + 1 < args.len() => {
                let value = args[i + 1].clone();
                match args[i].as_str() {
                    "--exe" => exe_rel = Some(value),
                    "--strace" => strace = Some(value),
                    "--winedebug" => winedebug = Some(value),
                    "--fanotify" => fanotify = Some(value),
                    "--slug" => slug = Some(value),
                    "--name" => name = Some(value),
                    "--umu-gameid" => umu_gameid = Some(value),
                    "--umu-store" => umu_store = Some(value),
                    "--out" => out = Some(value),
                    _ => unreachable!(),
                }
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
    if positional.len() != 1 {
        eprintln!("ERROR: trace requires exactly one game directory.");
        print_usage();
        return 2;
    }
    let game_root = Path::new(&positional[0]);
    let exe_rel = match exe_rel {
        Some(e) => e,
        None => match scan_layout(game_root, 4) {
            Ok(profile) => match profile.draft.executable.strip_prefix(game_root) {
                Ok(rel) => rel.to_string_lossy().into_owned(),
                Err(_) => {
                    eprintln!("ERROR: scanned executable is outside the game directory.");
                    return 1;
                }
            },
            Err(e) => {
                eprintln!("ERROR: {e}");
                return 1;
            }
        },
    };
    let static_inspect = match inspect_binary_file(&game_root.join(&exe_rel)) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("WARNING: static inspection failed for {exe_rel}: {e}");
            None
        }
    };
    let mut facts = TraceFacts::default();
    if let Some(path) = &strace {
        match std::fs::read_to_string(path) {
            Ok(text) => facts = merge_facts(facts, parse_strace(&text, game_root)),
            Err(e) => {
                eprintln!("ERROR: cannot read strace file {path}: {e}");
                return 1;
            }
        }
    }
    if let Some(path) = &winedebug {
        match std::fs::read_to_string(path) {
            Ok(text) => facts = merge_facts(facts, parse_winedebug(&text, game_root)),
            Err(e) => {
                eprintln!("ERROR: cannot read WINEDEBUG file {path}: {e}");
                return 1;
            }
        }
    }
    if let Some(path) = &fanotify {
        match std::fs::read_to_string(path) {
            Ok(text) => match parse_fanotify_jsonl(&text, game_root) {
                Ok(f) => facts = merge_facts(facts, f),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            },
            Err(e) => {
                eprintln!("ERROR: cannot read fanotify file {path}: {e}");
                return 1;
            }
        }
    }
    let report = build_report(static_inspect, facts);
    let slug = slug.unwrap_or_else(|| derive_slug(game_root));
    let name = name.unwrap_or_else(|| {
        game_root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Unnamed Game".to_owned())
    });
    let draft = match render_draft_recipe(
        &report,
        &DraftOptions {
            slug,
            name,
            exe_rel,
            umu_gameid,
            umu_store,
        },
    ) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&TraceReportJson { report, draft }).unwrap_or_default()
        );
        return 0;
    }
    if let Some(out_path) = &out {
        if let Err(e) = write_atomic(Path::new(out_path), &draft) {
            eprintln!("ERROR: failed writing {out_path}: {e}");
            return 1;
        }
        eprintln!("Wrote draft recipe: {out_path}");
        return 0;
    }
    print!("{draft}");
    0
}

