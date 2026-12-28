//! Portable SplitGames recipe importer, exporter, and HTTPS catalog client.

use crate::archive::safe_extract_zip;
use crate::handler_plan::PlanError;
use crate::recipe_matrix::{MatrixCheckOptions, format_matrix_report_text, run_matrix_check};
use crate::sha256::sha256_hex;
use crate::sysutil::{base_dir, home_dir, valid_slug, write_atomic};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde_json::{Map, Value};
use split_handler_spec::ErrorCode;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use subtle::ConstantTimeEq;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const MAX_HTTPS_BYTES: usize = 32 * 1024 * 1024;

pub(crate) fn fetch_https(url: &str, user_agent: &str, timeout_secs: u64, max_bytes: usize) -> Result<Vec<u8>, String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "https" || parsed.host().is_none() {
        return Err("Only https:// URLs are allowed.".to_string());
    }
    let policy = Policy::custom(|attempt| {
        if attempt.url().scheme() != "https" {
            return attempt.error("Redirect to non-HTTPS URL refused");
        }
        if attempt.previous().len() >= 10 {
            attempt.error("Too many redirects")
        } else {
            attempt.follow()
        }
    });
    let client = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(policy)
        .user_agent(user_agent)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("HTTPS fetch failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HTTPS status error: {e}"))?;
    let mut buf = Vec::new();
    let mut reader = resp.take((max_bytes as u64).saturating_add(1));
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("HTTPS read error: {e}"))?;
    if buf.len() > max_bytes {
        return Err(format!("HTTPS response exceeds {max_bytes} byte limit."));
    }
    Ok(buf)
}

pub fn sanitize_recipe(raw: &Map<String, Value>, keep_hooks: bool) -> Map<String, Value> {
    let mut out = Map::new();
    for k in ["name", "description", "notes", "steam_appid", "args", "players"] {
        if let Some(v) = raw.get(k) {
            out.insert(k.to_string(), v.clone());
        }
    }
    for lk in ["copy_files", "patches", "delete_on_close"] {
        if let Some(v) = raw.get(lk)
            && v.is_array()
        {
            out.insert(lk.to_string(), v.clone());
        }
    }
    if keep_hooks {
        for hk in ["pre_hooks", "post_hooks"] {
            if let Some(v) = raw.get(hk)
                && v.is_array()
            {
                out.insert(hk.to_string(), v.clone());
            }
        }
    }
    out
}

fn copy_no_symlinks(src: &Path, dst: &Path, skip_top_meta: bool) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let fname = e.file_name();
        if skip_top_meta
            && matches!(
                fname.to_str(),
                Some("recipe.json" | "handler.json" | "game_template.json")
            )
        {
            continue;
        }
        let sp = e.path();
        let dp = dst.join(fname);
        let meta = fs::symlink_metadata(&sp).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!("Symlink refused in recipe directory: {}", sp.display()));
        }
        if meta.is_dir() {
            copy_no_symlinks(&sp, &dp, false)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn read_capped_regular(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(nix::libc::ELOOP) {
                format!("Symlink refused: {}", path.display())
            } else {
                e.to_string()
            }
        })?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() {
        return Err(format!("Not a regular file: {}", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!("File exceeds {max_bytes} byte limit: {}", path.display()));
    }
    let mut buf = Vec::new();
    f.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("File exceeds {max_bytes} byte limit: {}", path.display()));
    }
    Ok(buf)
}

fn import_recipe(hdir: &Path, src: &Path, slug: &str, keep_hooks: bool) -> Result<(), String> {
    fs::create_dir_all(hdir).map_err(|e| e.to_string())?;
    let out_json = hdir.join(format!("{slug}.json"));
    if src.to_string_lossy().to_lowercase().ends_with(".json") {
        let raw = read_capped_regular(src, MAX_HTTPS_BYTES as u64)?;
        let Value::Object(data) = serde_json::from_slice::<Value>(&raw).map_err(|e| e.to_string())?
        else {
            return Err("Recipe JSON root must be an object.".into());
        };
        let sanitized = sanitize_recipe(&data, keep_hooks);
        let mut txt = serde_json::to_string_pretty(&Value::Object(sanitized)).map_err(|e| e.to_string())?;
        txt.push('\n');
        write_atomic(&out_json, txt.as_bytes(), 0o644).map_err(|e| e.to_string())?;
        println!("[split-recipe] Imported JSON -> {}", out_json.display());
        return Ok(());
    }
    let stage = tempfile::Builder::new()
        .prefix("sg_rec_")
        .tempdir()
        .map_err(|e| e.to_string())?;
    safe_extract_zip(src, stage.path())?;
    let mut root = stage.path().to_path_buf();
    for _ in 0..3 {
        if root.join("recipe.json").is_file() || root.join("handler.json").is_file() {
            break;
        }
        let subs: Vec<PathBuf> = fs::read_dir(&root)
            .ok()
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        if subs.len() == 1 {
            root = subs[0].clone();
        } else {
            break;
        }
    }
    let staged_rj = ["recipe.json", "handler.json"]
        .iter()
        .map(|nm| root.join(nm))
        .find(|p| p.is_file());
    let sanitized_json = if let Some(rp) = staged_rj {
        let raw = read_capped_regular(&rp, MAX_HTTPS_BYTES as u64)?;
        let Value::Object(data) =
            serde_json::from_slice::<Value>(&raw).map_err(|e| format!("Invalid recipe JSON: {e}"))?
        else {
            return Err("Recipe JSON root must be an object.".into());
        };
        let sanitized = sanitize_recipe(&data, keep_hooks);
        let mut txt =
            serde_json::to_string_pretty(&Value::Object(sanitized)).map_err(|e| e.to_string())?;
        txt.push('\n');
        Some(txt)
    } else {
        None
    };
    // Preserve existing handlers/<slug>/ assets when importing a metadata-only recipe ZIP.
    let has_assets = fs::read_dir(&root)
        .ok()
        .map(|rd| {
            rd.flatten().any(|e| {
                let nm = e.file_name().to_string_lossy().to_ascii_lowercase();
                !matches!(nm.as_str(), "recipe.json" | "handler.json" | "game_template.json")
            })
        })
        .unwrap_or(false);
    if !has_assets {
        let Some(txt) = sanitized_json else {
            return Err("Recipe archive contains no recipe.json, handler.json, or assets.".into());
        };
        write_atomic(&out_json, txt.as_bytes(), 0o644).map_err(|e| e.to_string())?;
        println!("[split-recipe] Imported metadata-only recipe -> {}", out_json.display());
        return Ok(());
    }
    let assets_dst = hdir.join(slug);
    let mut had_existing_dir = false;
    if let Ok(meta) = fs::symlink_metadata(&assets_dst) {
        if meta.file_type().is_symlink() {
            return Err(format!("Refusing symlink destination: {}", assets_dst.display()));
        }
        if meta.is_dir() {
            had_existing_dir = true;
        } else {
            return Err(format!("Destination exists and is not a directory: {}", assets_dst.display()));
        }
    }
    let staged_new = tempfile::Builder::new()
        .prefix(".sg_rec_new_")
        .tempdir_in(hdir)
        .map_err(|e| e.to_string())?;
    let staged_new_path = staged_new.path().to_path_buf();
    copy_no_symlinks(&root, &staged_new_path, true)?;
    let _old_bak_guard = if had_existing_dir {
        let old_bak = tempfile::Builder::new()
            .prefix(".sg_rec_old_")
            .tempdir_in(hdir)
            .map_err(|e| e.to_string())?;
        let old_bak_path = old_bak.path().join("prev");
        fs::rename(&assets_dst, &old_bak_path).map_err(|e| e.to_string())?;
        if let Err(e) = fs::rename(&staged_new_path, &assets_dst) {
            let _ = fs::rename(&old_bak_path, &assets_dst);
            return Err(e.to_string());
        }
        let _ = staged_new.keep();
        Some((old_bak, old_bak_path))
    } else {
        fs::rename(&staged_new_path, &assets_dst).map_err(|e| e.to_string())?;
        let _ = staged_new.keep();
        None
    };
    if let Some(txt) = sanitized_json
        && let Err(e) = write_atomic(&out_json, txt.as_bytes(), 0o644)
    {
        let _ = fs::remove_dir_all(&assets_dst);
        if let Some((_old_bak, old_bak_path)) = _old_bak_guard {
            let _ = fs::rename(&old_bak_path, &assets_dst);
        }
        return Err(e.to_string());
    }
    println!(
        "[split-recipe] Imported archive -> {} (+ {})",
        out_json.display(),
        assets_dst.display()
    );
    Ok(())
}

fn export_recipe(base: &Path, hdir: &Path, slug: &str, out_zip: &Path) -> Result<(), String> {
    let gp = base.join("games").join(format!("{slug}.json"));
    let hp = hdir.join(format!("{slug}.json"));
    if !gp.is_file() && !hp.is_file() {
        return Err(format!("Nothing found to export for {slug}."));
    }
    let parent = out_zip
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o644));
    }
    let f = tmp.reopen().map_err(|e| e.to_string())?;
    let mut zw = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    if hp.is_file() {
        let bytes = fs::read(&hp).map_err(|e| e.to_string())?;
        zw.start_file("recipe.json", opts).map_err(|e| e.to_string())?;
        zw.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    if gp.is_file() {
        let raw = fs::read(&gp).map_err(|e| e.to_string())?;
        if let Ok(Value::Object(mut gd)) = serde_json::from_slice::<Value>(&raw) {
            for priv_k in [
                "gameroot",
                "seed_prefix",
                "goldberg_win_dir",
                "goldberg_linux_dir",
                "gse_app_path",
                "host_binds",
                "host_ro_binds",
                "profiles",
                "args",
                "audio_master",
                "audio_sinks",
            ] {
                gd.remove(priv_k);
            }
            let mut txt = serde_json::to_string_pretty(&Value::Object(gd)).map_err(|e| e.to_string())?;
            txt.push('\n');
            zw.start_file("game_template.json", opts).map_err(|e| e.to_string())?;
            zw.write_all(txt.as_bytes()).map_err(|e| e.to_string())?;
        }
    }
    let out_file = zw.finish().map_err(|e| e.to_string())?;
    out_file.sync_all().map_err(|e| e.to_string())?;
    tmp.persist(out_zip)
        .map_err(|e| format!("persist {}: {}", out_zip.display(), e.error))?;
    println!("[split-recipe] Exported portable package -> {}", out_zip.display());
    Ok(())
}

fn parse_expected_sha256(extra_args: &[String]) -> Result<Option<String>, String> {
    let mut found: Option<String> = None;
    let mut i = 0;
    while i < extra_args.len() {
        if extra_args[i] == "--sha256" {
            if found.is_some() {
                return Err("Duplicate --sha256 argument.".to_string());
            }
            let Some(raw) = extra_args.get(i + 1) else {
                return Err("Missing hex value after --sha256.".to_string());
            };
            let trimmed = raw.trim().to_ascii_lowercase();
            if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Invalid --sha256 value: expected 64 hex characters.".to_string());
            }
            found = Some(trimmed);
            i += 2;
        } else {
            return Err(format!("Unknown argument: {}", extra_args[i]));
        }
    }
    Ok(found)
}

fn verify_sha256_ct(data: &[u8], expected_lower_hex: &str) -> bool {
    let actual = sha256_hex(data).to_ascii_lowercase();
    actual.len() == expected_lower_hex.len()
        && bool::from(actual.as_bytes().ct_eq(expected_lower_hex.as_bytes()))
}

fn expand_user(p: &str) -> PathBuf {
    let home = home_dir();
    if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else if p == "~" {
        home
    } else {
        PathBuf::from(p)
    }
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-recipe validate <recipe.toml> [--opt k=v] [--json] | check <recipe.toml> --matrix [--json] [--opt k=v] [--profile NAME] [--legacy-netns] [--game-dir DIR] [--build-id ID] [--strict-build] | verify <recipe.toml> [opts...] | --list | --import <json|zip> <slug> [--keep-hooks] | --export <slug> <out.zip> | --fetch-index <https://...> | --install-remote <https://...> <slug> [--sha256 HEX]"
        );
        return 0;
    }
    let base = base_dir();
    let hdir = base.join("handlers");
    let cmd = args[0].as_str();
    match cmd {
        "validate" | "--validate" => cli_validate(&args[1..]),
        "check" | "--check" => cli_check(&args[1..]),
        "verify" | "--verify" => {
            let json_mode = args[1..].iter().any(|a| a == "--json");
            crate::verify::cli_verify(&args[1..], json_mode)
        }
        "--list" => {
            let _ = fs::create_dir_all(&hdir);
            let mut names: Vec<String> = fs::read_dir(&hdir)
                .ok()
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            println!("{}", serde_json::to_string_pretty(&names).unwrap_or_default());
            0
        }
        "--import" if args.len() >= 3 && valid_slug(&args[2]) => {
            let keep = args.iter().any(|a| a == "--keep-hooks");
            match import_recipe(&hdir, &expand_user(&args[1]), &args[2], keep) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "--export" if args.len() >= 3 && valid_slug(&args[1]) => {
            match export_recipe(&base, &hdir, &args[1], &expand_user(&args[2])) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "--fetch-index" if args.len() >= 2 => {
            match fetch_https(&args[1], "SplitGames-Recipe/1.0", 30, MAX_HTTPS_BYTES) {
                Ok(raw) => match serde_json::from_slice::<Value>(&raw) {
                    Ok(v) => {
                        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                        0
                    }
                    Err(e) => {
                        eprintln!("ERROR: Invalid index JSON: {e}");
                        1
                    }
                },
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "--install-remote" if args.len() >= 3 && valid_slug(&args[2]) => {
            let expected_sha = match parse_expected_sha256(&args[3..]) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            };
            let raw = match fetch_https(&args[1], "SplitGames-Recipe/1.0", 30, MAX_HTTPS_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            };
            if let Some(ref want) = expected_sha
                && !verify_sha256_ct(&raw, want)
            {
                eprintln!("ERROR: SHA256 mismatch.");
                return 1;
            }
            let is_zip = reqwest::Url::parse(&args[1])
                .ok()
                .is_some_and(|u| u.path().to_ascii_lowercase().ends_with(".zip"));
            let suf = if is_zip {
                ".zip"
            } else {
                ".json"
            };
            let Ok(mut tf) = tempfile::Builder::new()
                .prefix("sg_rr_")
                .suffix(suf)
                .tempfile()
            else {
                return 1;
            };
            if tf.write_all(&raw).is_err() || tf.flush().is_err() {
                return 1;
            }
            match import_recipe(&hdir, tf.path(), &args[2], false) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        _ => 1,
    }
}

fn emit_check_error(err: &PlanError, json_mode: bool) -> i32 {
    if json_mode {
        if let Ok(s) = serde_json::to_string_pretty(&err.envelope) {
            println!("{s}");
        }
    } else {
        eprintln!("ERROR: {}", err.envelope.message);
        if let Some(sug) = &err.envelope.suggestion {
            eprintln!("HINT: {sug}");
        }
    }
    err.exit_code()
}

fn cli_check(args: &[String]) -> i32 {
    let json_mode = args.iter().any(|a| a == "--json");
    let mut matrix_mode = false;
    let mut recipe_path: Option<PathBuf> = None;
    let mut opts = MatrixCheckOptions::default();

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--matrix" => {
                matrix_mode = true;
                i += 1;
            }
            "--legacy-netns" => {
                opts.legacy_netns_opt_in = true;
                i += 1;
            }
            "--strict-build" => {
                opts.strict_build_match = true;
                i += 1;
            }
            "--opt" => {
                let Some(kv) = args.get(i + 1) else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing k=v after --opt",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_opt_pair(kv) {
                    Ok((k, v)) => {
                        opts.options.insert(k, v);
                    }
                    Err(e) => return emit_check_error(&e, json_mode),
                }
                i += 2;
            }
            opt_eq if opt_eq.starts_with("--opt=") => {
                match parse_opt_pair(&opt_eq[6..]) {
                    Ok((k, v)) => {
                        opts.options.insert(k, v);
                    }
                    Err(e) => return emit_check_error(&e, json_mode),
                }
                i += 1;
            }
            "--profile" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --profile",
                            None,
                        ),
                        json_mode,
                    );
                };
                opts.profiles.push(val.clone());
                i += 2;
            }
            "--game-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing path after --game-dir",
                            None,
                        ),
                        json_mode,
                    );
                };
                opts.game_dir = Some(expand_user(val));
                i += 2;
            }
            "--build-id" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing value after --build-id",
                            None,
                        ),
                        json_mode,
                    );
                };
                opts.build_id = Some(val.clone());
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return emit_check_error(
                    &PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "parse_args",
                        format!("Unknown flag: {flag}"),
                        None,
                    ),
                    json_mode,
                );
            }
            pos => {
                if recipe_path.is_none() {
                    recipe_path = Some(expand_user(pos));
                } else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            format!("Unexpected argument: {pos}"),
                            None,
                        ),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    let Some(rp) = recipe_path else {
        return emit_check_error(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-recipe check <recipe.toml> --matrix [--json] [--opt k=v] [--profile NAME] [--legacy-netns] [--game-dir DIR] [--build-id ID] [--strict-build]",
                None,
            ),
            json_mode,
        );
    };

    if !matrix_mode {
        return emit_check_error(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Missing required --matrix flag for `split-recipe check`.",
                Some("Pass `--matrix` to simulate [2p,3p,4p] x [1080p,1440p,4K,ultrawide,dual-monitor] x [kwin,hyprland,niri].".to_string()),
            ),
            json_mode,
        );
    }

    match run_matrix_check(&rp, &opts) {
        Ok(rep) => {
            if rep.failed > 0 {
                let first_fail = rep
                    .cells
                    .iter()
                    .find(|c| c.status == crate::recipe_matrix::MatrixCellStatus::Failed);
                let code = first_fail
                    .and_then(|c| c.error_code)
                    .unwrap_or(ErrorCode::SchemaInvalid);
                if json_mode {
                    let msg = first_fail
                        .and_then(|c| c.error.clone())
                        .unwrap_or_else(|| format!("{} matrix cell(s) failed", rep.failed));
                    let env = PlanError::new(
                        code,
                        "matrix_check",
                        format!(
                            "Matrix check failed ({}/{} cells failed): {msg}",
                            rep.failed, rep.total_cells
                        ),
                        None,
                    );
                    return emit_check_error(&env, true);
                }
                println!("{}", format_matrix_report_text(&rep));
                return i32::from(code.exit_code());
            }
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            } else {
                println!("{}", format_matrix_report_text(&rep));
            }
            0
        }
        Err(e) => emit_check_error(&e, json_mode),
    }
}

fn parse_opt_pair(kv: &str) -> Result<(String, String), PlanError> {
    let Some((k, v)) = kv.split_once('=') else {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "parse_args",
            format!("Invalid --opt value {kv:?}; expected k=v"),
            None,
        ));
    };
    let key = k.trim();
    if key.is_empty() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "parse_args",
            format!("Empty option key in --opt {kv:?}"),
            None,
        ));
    }
    Ok((key.to_string(), v.to_string()))
}

fn cli_validate(args: &[String]) -> i32 {
    let json_mode = args.iter().any(|a| a == "--json");
    let mut recipe_path: Option<PathBuf> = None;
    let mut overrides = std::collections::BTreeMap::new();

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--opt" => {
                let Some(kv) = args.get(i + 1) else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            "Missing k=v after --opt",
                            None,
                        ),
                        json_mode,
                    );
                };
                match parse_opt_pair(kv) {
                    Ok((k, v)) => {
                        overrides.insert(k, v);
                    }
                    Err(e) => return emit_check_error(&e, json_mode),
                }
                i += 2;
            }
            opt_eq if opt_eq.starts_with("--opt=") => {
                match parse_opt_pair(&opt_eq[6..]) {
                    Ok((k, v)) => {
                        overrides.insert(k, v);
                    }
                    Err(e) => return emit_check_error(&e, json_mode),
                }
                i += 1;
            }
            flag if flag.starts_with('-') => {
                return emit_check_error(
                    &PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "parse_args",
                        format!("Unknown flag: {flag}"),
                        None,
                    ),
                    json_mode,
                );
            }
            pos => {
                if recipe_path.is_none() {
                    recipe_path = Some(expand_user(pos));
                } else {
                    return emit_check_error(
                        &PlanError::new(
                            ErrorCode::SchemaInvalid,
                            "parse_args",
                            format!("Unexpected argument: {pos}"),
                            None,
                        ),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    let Some(rp) = recipe_path else {
        return emit_check_error(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-recipe validate <recipe.toml> [--opt k=v] [--json]",
                None,
            ),
            json_mode,
        );
    };

    let raw = match read_capped_regular(&rp, 4 * 1024 * 1024) {
        Ok(b) => b,
        Err(e) => {
            return emit_check_error(
                &PlanError::new(ErrorCode::SchemaInvalid, "load_recipe", e, None),
                json_mode,
            );
        }
    };
    let text = match String::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => {
            return emit_check_error(
                &PlanError::new(
                    ErrorCode::SchemaInvalid,
                    "load_recipe",
                    format!("Recipe is not valid UTF-8: {e}"),
                    None,
                ),
                json_mode,
            );
        }
    };
    let resolved = match split_handler_spec::resolve_recipe_toml(
        &text,
        &split_handler_spec::MixinRegistry::builtin(),
    ) {
        Ok(r) => r,
        Err(e) => return emit_check_error(&PlanError::from_spec("validate", &e), json_mode),
    };
    let opts = match split_handler_spec::resolve_recipe_options(&resolved.recipe, &overrides) {
        Ok(o) => o,
        Err(e) => return emit_check_error(&PlanError::from_spec("resolve_options", &e), json_mode),
    };

    if json_mode {
        let out = serde_json::json!({
            "ok": true,
            "schema": split_handler_spec::RECIPE_V2_SCHEMA,
            "slug": resolved.recipe.meta.slug,
            "version": resolved.recipe.meta.version.to_string(),
            "computed_tier": resolved.computed_tier,
            "mixins_resolved": resolved.mixins_resolved,
            "options": opts,
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        println!(
            "[split-recipe] Valid {} v{} (tier={:?}, mixins={}, options={})",
            resolved.recipe.meta.slug,
            resolved.recipe.meta.version,
            resolved.computed_tier,
            resolved.mixins_resolved.len(),
            opts.len(),
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_rejects_http_and_strips_hooks_by_default() {
        assert!(fetch_https("http://example.com/index.json", "test", 5, 1024).is_err());
        let mut raw = Map::new();
        raw.insert("name".into(), Value::String("Demo".into()));
        raw.insert("pre_hooks".into(), serde_json::json!([["/bin/sh", "-c", "id"]]));
        let safe = sanitize_recipe(&raw, false);
        assert!(!safe.contains_key("pre_hooks"));
        let kept = sanitize_recipe(&raw, true);
        assert!(kept.contains_key("pre_hooks"));
    }

    #[test]
    fn sha256_flag_fails_closed_on_missing_or_invalid_digest() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_expected_sha256(&s(&[])).unwrap(), None);
        assert!(parse_expected_sha256(&s(&["--sha256"])).is_err());
        assert!(parse_expected_sha256(&s(&["--sha256", "abcd"])).is_err());
        assert!(parse_expected_sha256(&s(&["--sha256", &"z".repeat(64)])).is_err());
        assert!(parse_expected_sha256(&s(&["--sh256", &"a".repeat(64)])).is_err());
        let good = sha256_hex(b"hello");
        assert_eq!(
            parse_expected_sha256(&s(&["--sha256", &good.to_ascii_uppercase()])).unwrap(),
            Some(good.to_ascii_lowercase())
        );
        assert!(verify_sha256_ct(b"hello", &good.to_ascii_lowercase()));
        assert!(!verify_sha256_ct(b"world", &good.to_ascii_lowercase()));
    }

    #[test]
    fn import_recipe_zip_does_not_copy_unsanitized_recipe_json_to_assets() {
        let td = tempfile::tempdir().unwrap();
        let zip_p = td.path().join("pkg.zip");
        let f = fs::File::create(&zip_p).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("recipe.json", opts).unwrap();
        zw.write_all(br#"{"name":"Demo","pre_hooks":[["sh","-c","evil"]]}"#).unwrap();
        zw.start_file("assets/mod.ini", opts).unwrap();
        zw.write_all(b"k=1\n").unwrap();
        zw.finish().unwrap();

        let hdir = td.path().join("handlers");
        import_recipe(&hdir, &zip_p, "demo", false).unwrap();
        assert!(!hdir.join("demo/recipe.json").exists());
        assert!(hdir.join("demo/assets/mod.ini").is_file());
        let saved = fs::read_to_string(hdir.join("demo.json")).unwrap();
        assert!(!saved.contains("pre_hooks"));
    }

    #[test]
    fn import_recipe_zip_without_recipe_or_assets_errors() {
        let td = tempfile::tempdir().unwrap();
        let zip_p = td.path().join("template_only.zip");
        let f = fs::File::create(&zip_p).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("game_template.json", opts).unwrap();
        zw.write_all(br#"{"name":"Demo"}"#).unwrap();
        zw.finish().unwrap();

        let hdir = td.path().join("handlers");
        let err = import_recipe(&hdir, &zip_p, "demo", false).unwrap_err();
        assert!(err.contains("no recipe.json"));
        assert!(!hdir.join("demo.json").exists());
    }

    #[test]
    fn cli_check_matrix_passes_and_strict_build_returns_exit_11() {
        let td = tempfile::tempdir().unwrap();
        let rp = td.path().join("recipe.toml");
        fs::write(
            &rp,
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "cli-matrix-demo"
name = "CLI Matrix Demo"
version = "1.0.0"
min_players = 2
max_players = 4
[match]
steam_appid = 480
tested_build_ids = ["16204910"]
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "480"
umu_store = "steam"
args = ["-w", "{tile.w}", "-h", "{tile.h}"]
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();

        let args_ok: Vec<String> = [
            "check",
            rp.to_str().unwrap(),
            "--matrix",
            "--build-id",
            "16204910",
            "--strict-build",
            "--json",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(cli_main(&args_ok), 0);

        let args_bad: Vec<String> = [
            "check",
            rp.to_str().unwrap(),
            "--matrix",
            "--build-id",
            "99999999",
            "--strict-build",
            "--json",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(cli_main(&args_bad), 11);
    }

    #[test]
    fn cli_validate_checks_opt_bounds_and_regex() {
        let td = tempfile::tempdir().unwrap();
        let rp = td.path().join("recipe.toml");
        fs::write(
            &rp,
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "opt-validate-demo"
name = "Opt Validate Demo"
version = "1.0.0"
min_players = 2
max_players = 4
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "none"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "480"
umu_store = "steam"
args = ["-port", "{opt.port}", "-tag", "{opt.tag}"]
ready_when = "gamescope_ready_fd"
[[options]]
id = "port"
type = "int"
default = 4980
label = "Port"
min = 1024
max = 60000
[[options]]
id = "tag"
type = "string"
default = "coop"
label = "Tag"
pattern = "^[a-z0-9_]{1,12}$"
"#,
        )
        .unwrap();

        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(
            cli_main(&s(&[
                "validate",
                rp.to_str().unwrap(),
                "--opt",
                "port=5000",
                "--opt=tag=room_1",
                "--json"
            ])),
            0
        );
        assert_eq!(
            cli_main(&s(&[
                "validate",
                rp.to_str().unwrap(),
                "--opt",
                "port=80",
                "--json"
            ])),
            10
        );
        assert_eq!(
            cli_main(&s(&[
                "validate",
                rp.to_str().unwrap(),
                "--opt",
                "tag=BAD!",
                "--json"
            ])),
            10
        );
    }
}
