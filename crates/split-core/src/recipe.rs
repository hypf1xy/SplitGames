//! Portable SplitGames recipe importer, exporter, and HTTPS catalog client.

use crate::archive::safe_extract_zip;
use crate::sha256::sha256_hex;
use crate::sysutil::{base_dir, home_dir, valid_slug, write_atomic};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const MAX_HTTPS_BYTES: usize = 32 * 1024 * 1024;

pub(crate) fn fetch_https(url: &str, user_agent: &str, timeout_secs: u64, max_bytes: usize) -> Result<Vec<u8>, String> {
    if !url.to_lowercase().starts_with("https://") {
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

fn copy_no_symlinks(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let sp = e.path();
        let dp = dst.join(e.file_name());
        let meta = fs::symlink_metadata(&sp).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!("Symlink refused in recipe directory: {}", sp.display()));
        }
        if meta.is_dir() {
            copy_no_symlinks(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn import_recipe(hdir: &Path, src: &Path, slug: &str, keep_hooks: bool) -> Result<(), String> {
    fs::create_dir_all(hdir).map_err(|e| e.to_string())?;
    let out_json = hdir.join(format!("{slug}.json"));
    if src.to_string_lossy().to_lowercase().ends_with(".json") {
        let raw = fs::read(src).map_err(|e| e.to_string())?;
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
    let assets_dst = hdir.join(slug);
    if assets_dst.is_dir() {
        let _ = fs::remove_dir_all(&assets_dst);
    }
    copy_no_symlinks(&root, &assets_dst)?;
    let rj = ["recipe.json", "handler.json"]
        .iter()
        .map(|nm| assets_dst.join(nm))
        .find(|p| p.is_file());
    if let Some(rp) = rj
        && let Ok(raw) = fs::read(&rp)
        && let Ok(Value::Object(data)) = serde_json::from_slice::<Value>(&raw)
    {
        let sanitized = sanitize_recipe(&data, keep_hooks);
        let mut txt = serde_json::to_string_pretty(&Value::Object(sanitized)).map_err(|e| e.to_string())?;
        txt.push('\n');
        write_atomic(&out_json, txt.as_bytes(), 0o644).map_err(|e| e.to_string())?;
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
    let f = File::create(out_zip).map_err(|e| e.to_string())?;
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
            ] {
                gd.remove(priv_k);
            }
            let mut txt = serde_json::to_string_pretty(&Value::Object(gd)).map_err(|e| e.to_string())?;
            txt.push('\n');
            zw.start_file("game_template.json", opts).map_err(|e| e.to_string())?;
            zw.write_all(txt.as_bytes()).map_err(|e| e.to_string())?;
        }
    }
    zw.finish().map_err(|e| e.to_string())?;
    println!("[split-recipe] Exported portable package -> {}", out_zip.display());
    Ok(())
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
            "Usage: split-recipe --list | --import <json|zip> <slug> [--keep-hooks] | --export <slug> <out.zip> | --fetch-index <https://...> | --install-remote <https://...> <slug> [--sha256 HEX]"
        );
        return 0;
    }
    let base = base_dir();
    let hdir = base.join("handlers");
    let cmd = args[0].as_str();
    match cmd {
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
            let raw = match fetch_https(&args[1], "SplitGames-Recipe/1.0", 30, MAX_HTTPS_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            };
            if let Some(idx) = args.iter().position(|a| a == "--sha256")
                && let Some(want) = args.get(idx + 1)
                && !sha256_hex(&raw).eq_ignore_ascii_case(want.trim())
            {
                eprintln!("ERROR: SHA256 mismatch.");
                return 1;
            }
            let suf = if args[1].to_lowercase().ends_with(".zip") {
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
}
