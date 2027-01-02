// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-wasm-host <plugin.wasm> --hook <name> [--recipe <recipe.toml>]
//! [--recipe-lock <recipe.lock>] [--alias name=path]
//! [--allow-read alias] [--allow-write alias] [--allow-patch-ast]
//! [--allow-patch-aob] [--allow-ui-prompt] [--seat N] [--fuel N] [--json]`
//! `--allow-unsigned` is deliberately not accepted by the release CLI
//! (test-only bypass via `HostOptions` in unit tests only).
//! Runs one hook in a fuel/memory-limited component host. Never launches a game.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::error::WasmHostError;
use crate::host::{HostOptions, SeatContext, TileRect, run_hook};
use crate::limits::HookKind;
use crate::policy::Policy;

pub fn print_usage() {
    println!(
        "Usage:\n  split-wasm-host <plugin.wasm> --hook <before-launch|on-ready|on-seat-resized|on-teardown> [--recipe <recipe.toml>] [--recipe-lock <recipe.lock>] [--alias name=path] [--allow-read alias] [--allow-write alias] [--allow-patch-ast] [--allow-patch-aob] [--allow-ui-prompt] [--seat N] [--fuel N] [--json]\n  Default: signed-only (recipe.lock SHA-256) and capabilities.allow_wasm_plugin must be true. --allow-unsigned is rejected (test-only bypass)."
    );
}

#[derive(Serialize)]
struct Report {
    hook: String,
    launch_patch: Option<serde_json::Value>,
    resize_action: Option<String>,
    audit: Vec<String>,
}

fn parse_alias(value: &str) -> Result<(String, String), WasmHostError> {
    let Some((name, path)) = value.split_once('=') else {
        return Err(WasmHostError::Usage(format!("--alias expects name=path: {value}")));
    };
    if name.is_empty() || path.is_empty() {
        return Err(WasmHostError::Usage("--alias name and path must be non-empty".into()));
    }
    Ok((name.to_string(), path.to_string()))
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        print_usage();
        return 0;
    }
    let mut plugin: Option<String> = None;
    let mut hook: Option<HookKind> = None;
    let mut recipe: Option<String> = None;
    let mut recipe_lock: Option<String> = None;
    let mut alias_roots: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut extra_read: Vec<String> = Vec::new();
    let mut extra_write: Vec<String> = Vec::new();
    let mut allow_patch_ast = false;
    let mut allow_patch_aob = false;
    let mut allow_ui_prompt = false;
    let mut seat: u8 = 1;
    let mut fuel: Option<u64> = None;
    let mut json = false;
    // Release default: OS sandbox is mandatory (fail-closed on prep failure).
    let mut self_sandbox = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--hook" => {
                let Some(v) = args.get(i + 1) else { return 2 };
                match HookKind::parse(v) {
                    Some(h) => hook = Some(h),
                    None => {
                        eprintln!("ERROR: unknown hook {v}");
                        return 2;
                    }
                }
                i += 2;
            }
            "--recipe" => { let Some(v) = args.get(i + 1) else { return 2 }; recipe = Some(v.clone()); i += 2; }
            "--recipe-lock" => { let Some(v) = args.get(i + 1) else { return 2 }; recipe_lock = Some(v.clone()); i += 2; }
            "--allow-unsigned" => {
                eprintln!("ERROR: --allow-unsigned is not supported by the release CLI (signed-only)");
                return 2;
            }
            "--allow-patch-ast" => { allow_patch_ast = true; i += 1; }
            "--allow-patch-aob" => { allow_patch_aob = true; i += 1; }
            "--allow-ui-prompt" => { allow_ui_prompt = true; i += 1; }
            "--json" => { json = true; i += 1; }
            "--self-sandbox" => { self_sandbox = true; i += 1; }
            "--seat" => {
                let Some(v) = args.get(i + 1) else { return 2 };
                match v.parse::<u8>() {
                    Ok(n) => seat = n,
                    Err(_) => {
                        eprintln!("ERROR: --seat expects u8");
                        return 2;
                    }
                }
                i += 2;
            }
            "--fuel" => {
                let Some(v) = args.get(i + 1) else { return 2 };
                match v.parse::<u64>() {
                    Ok(n) => fuel = Some(n),
                    Err(_) => {
                        eprintln!("ERROR: --fuel expects u64");
                        return 2;
                    }
                }
                i += 2;
            }
            "--alias" => {
                let Some(v) = args.get(i + 1) else { return 2 };
                match parse_alias(v) {
                    Ok((name, path)) => alias_roots.insert(name, PathBuf::from(path)),
                    Err(e) => { eprintln!("ERROR: {e}"); return e.exit_code(); }
                };
                i += 2;
            }
            "--allow-read" => { let Some(v) = args.get(i + 1) else { return 2 }; extra_read.push(v.clone()); i += 2; }
            "--allow-write" => { let Some(v) = args.get(i + 1) else { return 2 }; extra_write.push(v.clone()); i += 2; }
            _ if !args[i].starts_with('-') && plugin.is_none() => { plugin = Some(args[i].clone()); i += 1; }
            _ => { eprintln!("ERROR: unknown argument {}", args[i]); return 2; }
        }
    }
    let Some(plugin) = plugin else { print_usage(); return 2 };
    let Some(hook) = hook else { eprintln!("ERROR: --hook is required"); return 2 };
    if seat == 0 || seat > 4 {
        eprintln!("ERROR: --seat must be 1..=4");
        return 2;
    }
    let mut policy = match &recipe {
        Some(path) => {
            let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
                eprintln!("ERROR: read recipe: {e}");
                std::process::exit(1);
            });
            let parsed = split_handler_spec::parse_recipe_toml(&text).unwrap_or_else(|e| {
                eprintln!("ERROR: parse recipe: {e}");
                std::process::exit(1);
            });
            if !parsed.capabilities.allow_wasm_plugin {
                eprintln!("ERROR: capabilities.allow_wasm_plugin is false");
                return WasmHostError::CapabilityDisabled.exit_code();
            }
            Policy::from_recipe(&parsed)
        }
        None => Policy::default(),
    };
    policy = policy.with_extra_read(&extra_read).with_extra_write(&extra_write);
    policy.allow_patch_ast = allow_patch_ast;
    policy.allow_patch_aob = allow_patch_aob;
    policy.allow_ui_prompt = allow_ui_prompt;

    let ctx = SeatContext {
        session_id: "split-wasm-host".into(),
        seat,
        total_seats: seat,
        player_name: String::new(),
        steam_id: 0,
        virtual_ip: None,
        hostname: String::new(),
        tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
        is_remote: false,
        build_id: None,
        options: vec![],
    };
    if self_sandbox {
        let plugin_dir = PathBuf::from(&plugin).parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let ro: Vec<PathBuf> = alias_roots.values().cloned().chain([plugin_dir]).collect();
        let rw: Vec<PathBuf> = alias_roots
            .iter()
            .filter(|(k, _)| policy.allow_write(k))
            .map(|(_, v)| v.clone())
            .collect();
        // Fail-closed: HardRequirement landlock + mandatory seccomp.
        // Any preparation failure aborts before the hook runs.
        let profile = split_sandbox::LandlockProfile::for_slot(
            split_sandbox::LandlockStrategy::HardRequirement,
            ro,
            rw,
            [],
        );
        if let Err(e) = split_sandbox::apply_landlock_profile(&profile) {
            eprintln!("ERROR: landlock: {e}");
            return 1;
        }
        let arch = match split_sandbox::current_target_arch() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("ERROR: seccomp arch: {e}");
                return 1;
            }
        };
        let program = match split_sandbox::build_seccomp_filter(
            split_sandbox::SeccompProfileKind::StrictWorker,
            arch,
            &[],
        ) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("ERROR: seccomp build: {e}");
                return 1;
            }
        };
        if let Err(e) = split_sandbox::apply_seccomp_filter_all_threads(&program) {
            eprintln!("ERROR: seccomp: {e}");
            return 1;
        }
    }
    let result = run_hook(HostOptions {
        plugin: PathBuf::from(plugin),
        hook,
        ctx,
        tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
        policy,
        alias_roots,
        peer_ips: vec![],
        recipe_lock: recipe_lock.map(PathBuf::from),
        allow_unsigned: false,
        fuel_override: fuel,
    });
    match result {
        Ok(r) => {
            if json {
                let report = Report {
                    hook: r.hook.as_str().into(),
                    launch_patch: r.launch_patch.as_ref().map(|p| serde_json::json!({
                        "extra_args": p.extra_args,
                        "extra_env": p.extra_env,
                    })),
                    resize_action: r.resize_action.map(|a| match a {
                        crate::host::ResizeAction::None => "none".into(),
                        crate::host::ResizeAction::RelaunchSeat => "relaunch-seat".into(),
                        crate::host::ResizeAction::IpcNotified => "ipc-notified".into(),
                    }),
                    audit: r.audit,
                };
                println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            } else {
                println!("OK hook={}", r.hook.as_str());
                for line in &r.audit {
                    println!("audit: {line}");
                }
            }
            0
        }
        Err(e) => {
            eprintln!("ERROR: {e}");
            e.exit_code()
        }
    }
}
