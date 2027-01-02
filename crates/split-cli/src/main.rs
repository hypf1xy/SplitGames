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
           splitgames <run|wrap|tile|stop|audio|chord|add|register|remove|upgrade|handler|steam-shortcut|emu-cfg|modpack|recipe|deps|doctor|stream|remote|backup|pad|scan|probe|import|verify-registry> [args...]\n\
         verify-registry <index.json> <slug> <version> <file.sgh> --trust-policy <trust-policy.json> [--trusted-root <trusted-root.json>] [--json]\n\
         Or invoke via symlink named split-<tool>.",
        env!("CARGO_PKG_VERSION")
    );
}

/// Plain-string early-exit helper: in `--json` mode every failure emits a
/// `splitgames.cli-error/v1` envelope instead of `eprintln!`.
fn cli_error_json(json_mode: bool, code: i32, msg: &str) -> i32 {
    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "schema": "splitgames.cli-error/v1",
                "code": code,
                "message": msg,
            })
        );
    } else {
        eprintln!("ERROR: {msg}");
    }
    code
}

/// Reports a `split_trust::TrustError` using §6.11 exit codes (10/30/31)
/// and, in `--json` mode, a single `splitgames.cli-error/v1` envelope on stdout.
fn verify_registry_fail(e: split_trust::TrustError, json_mode: bool, stage: &str) -> i32 {
    let code = e.exit_code() as i32;
    if json_mode {
        match serde_json::to_string(&e.to_cli_envelope(stage)) {
            Ok(s) => println!("{s}"),
            Err(e2) => {
                eprintln!("ERROR: failed to serialize error envelope: {e2}");
                return 1;
            }
        }
    } else {
        eprintln!("ERROR: {e}");
    }
    code
}

/// P3-04: verify a local `.sgh` against a static registry `index.json` entry
/// and a `trust-policy.json` (offline Sigstore Bundle v0.3, fail-closed).
/// Downloads and installs nothing; `--trust-policy` is mandatory.
fn verify_registry_cli(args: &[String]) -> i32 {
    let json_pre = args.iter().any(|a| a == "--json");
    if args.len() < 4 {
        return cli_error_json(json_pre, 1, "Usage: splitgames verify-registry <index.json> <slug> <version> <file.sgh> --trust-policy <trust-policy.json> [--trusted-root <trusted-root.json>] [--json]");
    }
    let mut trust_policy_path: Option<String> = None;
    let mut trusted_root_path: Option<String> = None;
    let mut json_mode = false;
    let mut seen_flags: Vec<&str> = Vec::new();
    let mut i = 4;
    while i < args.len() {
        if seen_flags.contains(&args[i].as_str()) {
            return cli_error_json(json_mode, 1, &format!("Duplicate flag: {}", args[i]));
        }
        seen_flags.push(args[i].as_str());
        match args[i].as_str() {
            "--trust-policy" if i + 1 < args.len() && !args[i + 1].starts_with("--") => {
                trust_policy_path = Some(args[i + 1].clone());
                i += 2;
            }
            "--trusted-root" if i + 1 < args.len() && !args[i + 1].starts_with("--") => {
                trusted_root_path = Some(args[i + 1].clone());
                i += 2;
            }
            "--json" => {
                json_mode = true;
                i += 1;
            }
            _ => {
                return cli_error_json(json_mode, 1, &format!("Unknown argument: {}", args[i]));
            }
        }
    }
    let Some(trust_policy_path) = trust_policy_path else {
        return cli_error_json(json_mode, 1, "--trust-policy <trust-policy.json> is required (fail-closed).");
    };
    let read_file = |path: &str| -> Option<Vec<u8>> {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        // Single O_NOFOLLOW open + fd type check + bounded read (no TOCTOU).
        let file = match std::fs::OpenOptions::new()
            .read(true)
            // O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK (no libc dep in split-cli).
            .custom_flags(0o400_000 | 0o2_000_000 | 0o4_000)
            .open(path)
        {
            Ok(f) => f,
            Err(e) => {
                cli_error_json(json_mode, 1, &format!("read {path}: {e}"));
                return None;
            }
        };
        let meta = match file.metadata() {
            Ok(m) => m,
            Err(e) => {
                cli_error_json(json_mode, 1, &format!("read {path}: {e}"));
                return None;
            }
        };
        if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
            cli_error_json(json_mode, 1, &format!("{path} is not a regular file under 64 MiB"));
            return None;
        }
        let mut bytes = Vec::new();
        if file
            .take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            cli_error_json(json_mode, 1, &format!("read {path}"));
            return None;
        }
        if bytes.len() > 64 * 1024 * 1024 {
            cli_error_json(json_mode, 1, &format!("{path} exceeds 64 MiB"));
            return None;
        }
        Some(bytes)
    };
    let Some(index_bytes) = read_file(&args[0]) else { return 1 };
    let Some(policy_bytes) = read_file(&trust_policy_path) else { return 1 };
    let Some(archive_bytes) = read_file(&args[3]) else { return 1 };
    let trusted_root_bytes = match trusted_root_path.as_ref() {
        Some(path) => match read_file(path) {
            Some(bytes) => Some(bytes),
            None => return 1,
        },
        None => None,
    };
    let index = match split_trust::parse_registry_index(&index_bytes) {
        Ok(v) => v,
        Err(e) => return verify_registry_fail(e, json_mode, "parse_index"),
    };
    let Some(entry) = index.lookup(&args[1], &args[2]) else {
        return cli_error_json(json_mode, 1, &format!("no registry entry for {}@{}", args[1], args[2]));
    };
    let policy = match split_trust::parse_trust_policy(&policy_bytes) {
        Ok(v) => v,
        Err(e) => return verify_registry_fail(e, json_mode, "parse_trust_policy"),
    };
    match split_trust::verify_registry_entry(
        &archive_bytes,
        entry,
        &policy,
        trusted_root_bytes.as_deref(),
    ) {
        Ok(report) => {
            let out = serde_json::json!({
                "schema": "splitgames.registry-verification/v1",
                "slug": entry.slug,
                "version": entry.version,
                "identity": report.identity,
                "issuer": report.issuer,
                "payload_sha256": report.payload_sha256,
                "certificate_verified": report.certificate_verified,
                "sct_verified": report.sct_verified,
                "tlog_verified": report.tlog_verified,
            });
            if json_mode {
                match serde_json::to_string(&out) {
                    Ok(s) => println!("{s}"),
                    Err(e) => { eprintln!("ERROR: serialize output: {e}"); return 1; }
                }
            } else {
                match serde_json::to_string_pretty(&out) {
                    Ok(s) => println!("{s}"),
                    Err(e) => { eprintln!("ERROR: serialize output: {e}"); return 1; }
                }
            }
            0
        }
        Err(e) => verify_registry_fail(e, json_mode, "verify_registry_entry"),
    }
}

fn scan_cli_main(args: &[String]) -> i32 {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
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
            match serde_json::to_string_pretty(&out) {
                Ok(s) => println!("{s}"),
                Err(e) => { eprintln!("ERROR: serialize output: {e}"); return 1; }
            }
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
            Some("verify-registry") => verify_registry_cli(&rest[1..]),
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
    fn verify_registry_requires_args_and_trust_policy() {
        assert_eq!(verify_registry_cli(&[]), 1);
        assert_eq!(
            verify_registry_cli(&[
                "index.json".to_string(),
                "sample-game".to_string(),
                "1.0.0".to_string(),
                "sample-game-1.0.0.sgh".to_string(),
            ]),
            1
        );
        assert_eq!(
            verify_registry_cli(&[
                "index.json".to_string(),
                "sample-game".to_string(),
                "1.0.0".to_string(),
                "sample-game-1.0.0.sgh".to_string(),
                "--bogus".to_string(),
            ]),
            1
        );
    }

    #[test]
    fn verify_registry_maps_schema_errors_to_exit_10() {
        let dir = std::env::temp_dir().join(format!("splitgames-verify-registry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let index = dir.join("index.json");
        let policy = dir.join("trust-policy.json");
        let archive = dir.join("sample.sgh");
        std::fs::write(&index, b"{not json").expect("write bad index");
        std::fs::write(&policy, b"{}").expect("write policy");
        std::fs::write(&archive, b"").expect("write archive");
        assert_eq!(
            verify_registry_cli(&[
                index.to_string_lossy().into_owned(),
                "sample-game".to_string(),
                "1.0.0".to_string(),
                archive.to_string_lossy().into_owned(),
                "--trust-policy".to_string(),
                policy.to_string_lossy().into_owned(),
            ]),
            10
        );
        std::fs::write(&index, b"{\"schema\": \"splitgames.registry/v1\", \"generated_at\": \"2026-12-31T12:00:00Z\", \"entries\": []}").expect("write empty index");
        assert_eq!(
            verify_registry_cli(&[
                index.to_string_lossy().into_owned(),
                "sample-game".to_string(),
                "1.0.0".to_string(),
                archive.to_string_lossy().into_owned(),
                "--trust-policy".to_string(),
                policy.to_string_lossy().into_owned(),
            ]),
            10
        );
    }

    #[test]
    fn verify_registry_fail_maps_signature_and_forbidden_to_30_and_31() {
        assert_eq!(
            verify_registry_fail(
                split_trust::TrustError::SignatureInvalid("digest mismatch".to_string()),
                false,
                "verify_registry_entry"
            ),
            30
        );
        assert_eq!(
            verify_registry_fail(
                split_trust::TrustError::ForbiddenBinary {
                    path: "bin/game.exe".to_string(),
                    reason: "forbidden extension .exe".to_string(),
                },
                false,
                "verify_registry_entry"
            ),
            31
        );
        assert_eq!(
            verify_registry_fail(
                split_trust::TrustError::Schema("bad schema".to_string()),
                false,
                "parse_index"
            ),
            10
        );
    }

    #[test]
    fn verify_registry_maps_archive_digest_mismatch_to_exit_30() {
        let dir = std::env::temp_dir().join(format!("splitgames-verify-registry-30-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let index = dir.join("index.json");
        let policy = dir.join("trust-policy.json");
        let archive = dir.join("sample.sgh");
        std::fs::write(
            &index,
            br#"{"schema": "splitgames.registry/v1", "generated_at": "2026-12-31T12:00:00Z", "entries": [{"slug": "sample-game", "version": "1.0.0", "url": "https://example.com/sample-game-1.0.0.sgh", "archive_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef", "payload_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210", "bundle_sha256": "1111111111111111111111111111111111111111111111111111111111111111"}]}"#,
        )
        .expect("write valid index");
        std::fs::write(
            &policy,
            br#"{"schema": "splitgames.trust-policy/v1", "oidc_issuer": "https://token.actions.githubusercontent.com", "san_regex": "^https://github.com/hypf1xy/SplitGames-Handlers/.github/workflows/.*@refs/tags/v[0-9]+\\.[0-9]+\\.[0-9]+$", "instance": "public-good", "require_transparency_log": true, "require_sct": true}"#,
        )
        .expect("write valid policy");
        std::fs::write(&archive, b"not the pinned archive").expect("write archive");
        assert_eq!(
            verify_registry_cli(&[
                index.to_string_lossy().into_owned(),
                "sample-game".to_string(),
                "1.0.0".to_string(),
                archive.to_string_lossy().into_owned(),
                "--trust-policy".to_string(),
                policy.to_string_lossy().into_owned(),
            ]),
            30
        );
    }

    #[test]
    fn legacy_handler_py_deprecation_warning_is_explicit_and_dispatches() {
        assert!(LEGACY_HANDLER_PY_DEPRECATION.contains("DEPRECATED"));
        assert!(LEGACY_HANDLER_PY_DEPRECATION.contains("split-handler.py"));
        let help = vec!["--help".to_string()];
        assert_eq!(dispatch_handler_invocation("split-handler.py", &help), 0);
        assert_eq!(dispatch_handler_invocation("split-handler", &help), 0);
    }
}
