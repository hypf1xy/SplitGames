//! Multicall CLI binary (`splitgames`): dispatches by argv[0] basename or subcommand.

use split_core::{
    add, audio, backup, chord, deps, emu_cfg, handler, modpack, ns, recipe, register, remote,
    remove, run, steam_shortcut, stop, tile, upgrade, virtual_pad, wrap,
};
use std::process::ExitCode;

fn print_usage() {
    println!(
        "SplitGames CLI (multicall binary) v{}\n\
         Usage:\n\
           splitgames <run|wrap|tile|stop|audio|chord|add|register|remove|upgrade|handler|steam-shortcut|emu-cfg|modpack|recipe|deps|doctor|stream|remote|backup|pad|scan|probe|import> [args...]\n\
         Or invoke via symlink named split-<tool>.",
        env!("CARGO_PKG_VERSION")
    );
}

fn scan_cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("Usage: splitgames scan <game_dir> [--max-depth N]");
        return 0;
    }
    let dir_str = &args[0];
    let mut max_depth = 5usize;
    let mut i = 1usize;
    while i < args.len() {
        if args[i] == "--max-depth" && i + 1 < args.len() {
            match args[i + 1].parse::<usize>() {
                Ok(n) if n <= 16 => max_depth = n,
                _ => {
                    eprintln!("ERROR: --max-depth must be an integer in 0..=16.");
                    return 1;
                }
            }
            i += 2;
        } else {
            eprintln!("ERROR: Unknown argument: {}", args[i]);
            return 1;
        }
    }

    let path = std::path::Path::new(dir_str);
    if !path.is_dir() {
        eprintln!("ERROR: Directory not found: {dir_str}");
        return 1;
    }

    use split_scan::{DefaultScanner, DefaultValidator, DirectoryScanner, ManifestValidator};
    match DefaultScanner.scan(path, max_depth) {
        Ok(detected) => {
            let validation_warnings = DefaultValidator
                .validate(&detected.draft)
                .unwrap_or_else(|e| vec![e.to_string()]);
            let out = serde_json::json!({
                "profile": detected,
                "validation_warnings": validation_warnings,
            });
            println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("ERROR: {e}");
            1
        }
    }
}

const LEGACY_HANDLER_PY_DEPRECATION: &str = "[split-handler.py] DEPRECATED: `split-handler.py` is deprecated and kept only as a compatibility shim; migrate to `split-handler` / `split-recipe` (`recipe.toml` v2).";

fn dispatch_handler_invocation(bn: &str, args: &[String]) -> i32 {
    if bn == "split-handler.py" {
        eprintln!("{LEGACY_HANDLER_PY_DEPRECATION}");
    }
    handler::cli_main(args)
}

fn main() -> ExitCode {
    let mut raw_args = std::env::args();
    let argv0 = raw_args.next().unwrap_or_default();
    let rest: Vec<String> = raw_args.collect();
    let bn = argv0.rsplit('/').next().unwrap_or(argv0.as_str());

    let code = match bn {
        "split-run" => run::cli_main(&rest),
        "split-wrap" => wrap::cli_main(&rest),
        "split-tile" => tile::cli_main(&rest),
        "split-stop" => stop::cli_main(&rest),
        "split-audio" => audio::cli_main(&rest),
        "split-chord" => chord::cli_main(&rest),
        "split-add" => add::cli_main(&rest),
        "split-register" => register::cli_main(&rest),
        "split-remove" => remove::cli_main(&rest),
        "split-upgrade" => upgrade::cli_main(&rest),
        "split-handler" | "split-handler.py" => dispatch_handler_invocation(bn, &rest),
        "split-steam-shortcut" => steam_shortcut::cli_main(&rest),
        "split-emu-cfg" => emu_cfg::cli_main(&rest),
        "split-modpack" => modpack::cli_main(&rest),
        "split-recipe" => recipe::cli_main(&rest),
        "split-deps" => deps::cli_main(&rest),
        "split-doctor" => run::doctor_cli_main(&rest),
        "split-stream" => remote::stream_cli_main(&rest),
        "split-remote" => remote::remote_cli_main(&rest),
        "split-backup" => backup::cli_main(&rest),
        "split-pad" => virtual_pad::cli_main(&rest),
        "split-scan" => scan_cli_main(&rest),
        "split-probe" => split_probe::cli_main(&rest),
        "split-import" => split_import::cli_main(&rest),
        _ => match rest.first().map(String::as_str) {
            Some("run" | "split-run") => run::cli_main(&rest[1..]),
            Some("wrap" | "split-wrap") => wrap::cli_main(&rest[1..]),
            Some("tile" | "split-tile") => tile::cli_main(&rest[1..]),
            Some("stop" | "split-stop") => stop::cli_main(&rest[1..]),
            Some("audio" | "split-audio") => audio::cli_main(&rest[1..]),
            Some("chord" | "split-chord") => chord::cli_main(&rest[1..]),
            Some("add" | "split-add") => add::cli_main(&rest[1..]),
            Some("register" | "split-register") => register::cli_main(&rest[1..]),
            Some("remove" | "split-remove") => remove::cli_main(&rest[1..]),
            Some("upgrade" | "split-upgrade") => upgrade::cli_main(&rest[1..]),
            Some(sub @ ("handler" | "split-handler" | "split-handler.py")) => {
                dispatch_handler_invocation(sub, &rest[1..])
            }
            Some("steam-shortcut" | "split-steam-shortcut") => steam_shortcut::cli_main(&rest[1..]),
            Some("emu-cfg" | "split-emu-cfg") => emu_cfg::cli_main(&rest[1..]),
            Some("modpack" | "split-modpack") => modpack::cli_main(&rest[1..]),
            Some("recipe" | "split-recipe") => recipe::cli_main(&rest[1..]),
            Some("deps" | "split-deps") => deps::cli_main(&rest[1..]),
            Some("doctor" | "split-doctor") => run::doctor_cli_main(&rest[1..]),
            Some("stream" | "split-stream") => remote::stream_cli_main(&rest[1..]),
            Some("remote" | "split-remote") => remote::remote_cli_main(&rest[1..]),
            Some("backup" | "split-backup") => backup::cli_main(&rest[1..]),
            Some("pad" | "split-pad") => virtual_pad::cli_main(&rest[1..]),
            Some("scan" | "split-scan") => scan_cli_main(&rest[1..]),
            Some("probe" | "split-probe") => split_probe::cli_main(&rest[1..]),
            Some("import" | "split-import") => split_import::cli_main(&rest[1..]),
            Some("__ns-helper") => ns::inner::cli_main(&rest[1..]),
            Some("-h" | "--help" | "help") => {
                print_usage();
                0
            }
            Some("-V" | "--version") => {
                println!("splitgames {}", env!("CARGO_PKG_VERSION"));
                0
            }
            _ => {
                print_usage();
                1
            }
        },
    };

    let exit = if code < 0 { 1 } else { code.min(255) as u8 };
    ExitCode::from(exit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_handler_py_deprecation_warning_is_explicit_and_dispatches() {
        assert!(LEGACY_HANDLER_PY_DEPRECATION.contains("DEPRECATED"));
        assert!(LEGACY_HANDLER_PY_DEPRECATION.contains("split-handler.py"));
        let help = vec!["--help".to_string()];
        assert_eq!(dispatch_handler_invocation("split-handler.py", &help), 0);
        assert_eq!(dispatch_handler_invocation("split-handler", &help), 0);
    }
}
