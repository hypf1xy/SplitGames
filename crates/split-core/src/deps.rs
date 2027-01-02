//! Runtime component checker and SHA256-verified HTTPS archive installer.

use crate::archive::safe_extract_archive;
use crate::recipe::fetch_https;
use crate::sha256::sha256_hex;
use crate::sysutil::{
    base_dir, copy_dir_recursive_symlinks, home_dir, resolve_goldberg_root, run_with_timeout, which,
};
use crate::upgrade::upgrade_goldberg_source;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use subtle::ConstantTimeEq;

const MAX_DEP_BYTES: usize = 512 * 1024 * 1024; // 512 MiB cap for Goldberg/BepInEx archives

fn check_evdev(gs_bin: &Path) -> bool {
    run_with_timeout(Command::new(gs_bin).arg("--help"), Duration::from_secs(2))
        .map(|o| {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            s.contains("--evdev")
        })
        .unwrap_or(false)
}

fn check_all() -> serde_json::Value {
    let home = home_dir();
    let base = base_dir();
    let tools_dir = base.join("tools");
    let bin_dir = home.join(".local/bin");
    let gb = resolve_goldberg_root();

    let kbm_gs = [bin_dir.join("gamescope-kbm"), PathBuf::from("/usr/local/bin/gamescope-kbm")]
        .into_iter()
        .find(|p| p.is_file());
    let std_gs = if Path::new("/usr/bin/gamescope").is_file() {
        Some(PathBuf::from("/usr/bin/gamescope"))
    } else {
        which("gamescope")
    };
    let evdev_ok = kbm_gs
        .as_deref()
        .or(std_gs.as_deref())
        .is_some_and(check_evdev);

    serde_json::json!({
        "goldberg_dir": gb.to_string_lossy(),
        "goldberg_win": gb.join("steamclient_experimental").is_dir(),
        "goldberg_linux": gb.join("releaselinux/regular/x64/libsteam_api.so").is_file(),
        "eos_store": gb.join("nucleus").is_dir(),
        "umu_run": home.join(".local/share/lutris/runtime/umu/umu-run").is_file() || which("umu-run").is_some(),
        "gamescope": std_gs.is_some(),
        "gamescope_kbm": kbm_gs.map(|p| p.to_string_lossy().into_owned()),
        "gamescope_evdev": evdev_ok,
        "bwrap": which("bwrap").is_some(),
        "fuse_overlayfs": which("fuse-overlayfs").is_some(),
        "pasta": which("pasta").is_some(),
        "pactl": which("pactl").is_some(),
        "ffmpeg": which("ffmpeg").is_some(),
        "hyprctl": which("hyprctl").is_some(),
        "niri": which("niri").is_some(),
        "sunshine": which("sunshine").is_some(),
        "apollo": which("apollo").is_some(),
        "bepinex_x64": tools_dir.join("bepinex_x64").is_dir(),
        "bepinex_x86": tools_dir.join("bepinex_x86").is_dir(),
    })
}

fn install_target(archive: &Path, dest_kind: &str, expected_sha: &str) -> Result<(), String> {
    let sha_want = expected_sha.trim().to_ascii_lowercase();
    if !sha_want.is_empty() {
        if sha_want.len() != 64 || !sha_want.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid --sha256 value: expected 64 hex characters.".into());
        }
        let meta = fs::metadata(archive).map_err(|e| e.to_string())?;
        if meta.len() > MAX_DEP_BYTES as u64 {
            return Err(format!("Archive exceeds {MAX_DEP_BYTES} byte limit."));
        }
        let mut bytes = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
        fs::File::open(archive)
            .map_err(|e| e.to_string())?
            .take((MAX_DEP_BYTES as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > MAX_DEP_BYTES {
            return Err(format!("Archive exceeds {MAX_DEP_BYTES} byte limit."));
        }
        let got = sha256_hex(&bytes);
        if !bool::from(got.as_bytes().ct_eq(sha_want.as_bytes())) {
            return Err("SHA256 mismatch.".into());
        }
    }
    if dest_kind == "goldberg" {
        let gb_root = resolve_goldberg_root();
        return upgrade_goldberg_source(&gb_root, archive);
    }
    if !matches!(dest_kind, "bepinex_x64" | "bepinex_x86" | "tools") {
        return Err(format!("Unsupported dest: {dest_kind}"));
    }
    let tools_dir = base_dir().join("tools");
    fs::create_dir_all(&tools_dir).map_err(|e| e.to_string())?;
    let target = if dest_kind == "tools" {
        tools_dir.clone()
    } else {
        tools_dir.join(dest_kind)
    };
    let stage = tempfile::Builder::new()
        .prefix("sg_dep_")
        .tempdir_in(&tools_dir)
        .map_err(|e| e.to_string())?;
    safe_extract_archive(archive, stage.path())?;
    if target == tools_dir {
        copy_dir_recursive_symlinks(stage.path(), &target).map_err(|e| e.to_string())?;
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o755));
        }
        let mut had_old = false;
        let bak_td = tempfile::Builder::new()
            .prefix(".sg_dep_bak_")
            .tempdir_in(&tools_dir)
            .map_err(|e| e.to_string())?;
        let bak_dir = bak_td.path().join("prev");
        if target.exists() {
            fs::rename(&target, &bak_dir).map_err(|e| e.to_string())?;
            had_old = true;
        }
        let stage_path = stage.path().to_path_buf();
        if let Err(e) = fs::rename(&stage_path, &target) {
            if had_old && bak_dir.exists() && !target.exists() {
                let _ = fs::rename(&bak_dir, &target);
            }
            return Err(e.to_string());
        }
        let _ = stage.keep();
    }
    println!("[split-deps] Installed {dest_kind} -> {}", target.display());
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

fn parse_dep_opts(args: &[String], allow_pos_file: bool) -> Result<BTreeMap<String, String>, String> {
    let mut opts = BTreeMap::new();
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        if let Some(rest) = a.strip_prefix("--") {
            if rest == "insecure" {
                if opts.contains_key("insecure") {
                    return Err("Duplicate flag: --insecure".into());
                }
                opts.insert("insecure".to_string(), "1".to_string());
                i += 1;
                continue;
            }
            let (k, v) = if let Some((kk, vv)) = rest.split_once('=') {
                i += 1;
                (kk, vv.to_string())
            } else {
                let Some(val) = args.get(i + 1) else {
                    return Err(format!("Missing value after --{rest}"));
                };
                if val.starts_with("--") {
                    return Err(format!("Missing value after --{rest}"));
                }
                i += 2;
                (rest, val.clone())
            };
            if k == "insecure" {
                if opts.contains_key(k) {
                    return Err(format!("Duplicate flag: --{k}"));
                }
                opts.insert(k.to_string(), "1".to_string());
                i += 1;
                continue;
            }
            if !matches!(k, "url" | "dest" | "sha256" | "file" | "repo") {
                return Err(format!("Unknown flag: --{k}"));
            }
            if opts.contains_key(k) {
                return Err(format!("Duplicate flag: --{k}"));
            }
            if v.trim().is_empty() {
                return Err(format!("Empty value for --{k}"));
            }
            opts.insert(k.to_string(), v);
        } else if allow_pos_file && i == 1 && !opts.contains_key("file") {
            opts.insert("file".to_string(), a.to_string());
            i += 1;
        } else {
            return Err(format!("Unexpected argument: {a}"));
        }
    }
    Ok(opts)
}

fn archive_suffix_from_url(url: &str) -> &'static str {
    let path_part = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    for ext in [
        ".tar.zst", ".tzst", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar",
        ".zip", ".7z",
    ] {
        if path_part.ends_with(ext) {
            return ext;
        }
    }
    ".tar.gz"
}

#[cfg(test)]
fn is_zip_url(url: &str) -> bool {
    archive_suffix_from_url(url) == ".zip"
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-deps --check | --install-archive --url https://... --dest goldberg|bepinex_x64|bepinex_x86|tools --sha256 HEX [--insecure] | --install-file <path> --dest <kind> [--sha256 HEX] | --build-input-compositor --repo https://..."
        );
        return 0;
    }
    let cmd = args[0].as_str();
    if cmd == "--check" {
        println!("{}", serde_json::to_string_pretty(&check_all()).unwrap_or_default());
        return 0;
    }
    let opts = match parse_dep_opts(args, cmd == "--install-file") {
        Ok(o) => o,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    match cmd {
        "--install-archive" => {
            let url = opts.get("url").map(String::as_str).unwrap_or("");
            let dest = opts.get("dest").map(String::as_str).unwrap_or("");
            if !url.to_lowercase().starts_with("https://") || dest.is_empty() {
                eprintln!("ERROR: https:// --url and --dest required.");
                return 1;
            }
            if opts.get("sha256").map(String::as_str).unwrap_or("").trim().is_empty()
                && opts.get("insecure").map(String::as_str).unwrap_or("") != "1"
            {
                eprintln!("ERROR: --install-archive requires --sha256 (or explicit --insecure).");
                return 1;
            }
            let bytes = match fetch_https(url, "SplitGames-Deps/1.0", 60, MAX_DEP_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            };
            let suf = archive_suffix_from_url(url);
            let Ok(mut tf) = tempfile::Builder::new()
                .prefix("sg_dl_")
                .suffix(suf)
                .tempfile()
            else {
                return 1;
            };
            if tf.write_all(&bytes).is_err() || tf.flush().is_err() {
                return 1;
            }
            let sha = opts.get("sha256").map(String::as_str).unwrap_or("");
            match install_target(tf.path(), dest, sha) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "--install-file" => {
            let raw_fp = opts.get("file").cloned().unwrap_or_default();
            let fp = expand_user(&raw_fp);
            let Some(dest) = opts.get("dest") else {
                return 1;
            };
            if raw_fp.is_empty() || !fp.is_file() {
                return 1;
            }
            let sha = opts.get("sha256").map(String::as_str).unwrap_or("");
            match install_target(&fp, dest, sha) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "--build-input-compositor" => {
            let repo = opts.get("repo").map(String::as_str).unwrap_or("");
            if !repo.to_lowercase().starts_with("https://") {
                eprintln!("ERROR: Pass --repo https://<git-url>");
                return 1;
            }
            let bd = base_dir().join("tools/gamescope-kbm-src");
            let dst = home_dir().join(".local/bin/gamescope-kbm");
            println!(
                "git clone --recursive {repo} {}\ncd {} && meson setup build -Dpipewire=enabled && ninja -C build\ninstall -m 755 build/src/gamescope {}",
                bd.display(),
                bd.display(),
                dst.display()
            );
            0
        }
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dep_opts_reject_missing_sha256_and_zip_query_is_detected() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(parse_dep_opts(&s(&["--install-archive", "--url", "https://x/a.zip", "--dest", "tools", "--sha256"]), false).is_err());
        assert!(parse_dep_opts(&s(&["--install-archive", "--url", "https://x/a.zip", "--sha256", "--dest", "tools"]), false).is_err());
        assert!(parse_dep_opts(&s(&["--install-archive", "--bogus", "1"]), false).is_err());
        assert!(parse_dep_opts(&s(&["--install-file", "/tmp/a.zip", "--dest", "bepinex_x64"]), true).is_ok());
        assert!(parse_dep_opts(&s(&["--install-archive", "--url", "https://x/a.zip", "--dest", "tools", "--insecure"]), false).is_ok());
        assert!(parse_dep_opts(&s(&["--install-archive", "--url", "https://x/a.zip", "--dest", "tools", "--insecure", "--insecure"]), false).is_err());
        assert!(is_zip_url("https://example.com/BepInEx.zip?download=1#top"));
        assert!(!is_zip_url("https://example.com/archive.tar.gz?file=a.zip"));
    }
}
