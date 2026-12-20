//! Multicall CLI binary (`splitgames`): dispatches by argv[0] basename or subcommand.

use split_core::{
    add, audio, backup, chord, deps, emu_cfg, handler, modpack, recipe, register, remote, remove, run, virtual_pad,
    steam_shortcut, stop, tile, upgrade, wrap,
};
use std::process::ExitCode;

fn print_usage() {
    println!(
        "SplitGames CLI (multicall binary) v{}\n\
         Usage:\n\
           splitgames <run|wrap|tile|stop|audio|chord|add|register|remove|upgrade|handler|steam-shortcut|emu-cfg|modpack|recipe|deps|stream|remote|backup|pad> [args...]\n\
         Or invoke via symlink named split-<tool>.",
        env!("CARGO_PKG_VERSION")
    );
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
        "split-handler" | "split-handler.py" => handler::cli_main(&rest),
        "split-steam-shortcut" => steam_shortcut::cli_main(&rest),
        "split-emu-cfg" => emu_cfg::cli_main(&rest),
        "split-modpack" => modpack::cli_main(&rest),
        "split-recipe" => recipe::cli_main(&rest),
        "split-deps" => deps::cli_main(&rest),
        "split-stream" => remote::stream_cli_main(&rest),
        "split-remote" => remote::remote_cli_main(&rest),
        "split-backup" => backup::cli_main(&rest),
        "split-pad" => virtual_pad::cli_main(&rest),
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
            Some("handler" | "split-handler" | "split-handler.py") => handler::cli_main(&rest[1..]),
            Some("steam-shortcut" | "split-steam-shortcut") => steam_shortcut::cli_main(&rest[1..]),
            Some("emu-cfg" | "split-emu-cfg") => emu_cfg::cli_main(&rest[1..]),
            Some("modpack" | "split-modpack") => modpack::cli_main(&rest[1..]),
            Some("recipe" | "split-recipe") => recipe::cli_main(&rest[1..]),
            Some("deps" | "split-deps") => deps::cli_main(&rest[1..]),
            Some("stream" | "split-stream") => remote::stream_cli_main(&rest[1..]),
            Some("remote" | "split-remote") => remote::remote_cli_main(&rest[1..]),
            Some("backup" | "split-backup") => backup::cli_main(&rest[1..]),
            Some("pad" | "split-pad") => virtual_pad::cli_main(&rest[1..]),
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

    ExitCode::from(code.clamp(0, 255) as u8)
}
