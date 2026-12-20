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
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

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
    if !expected_sha.trim().is_empty() {
        let bytes = fs::read(archive).map_err(|e| e.to_string())?;
        if !sha256_hex(&bytes).eq_ignore_ascii_case(expected_sha.trim()) {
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
    if target != tools_dir && target.is_dir() {
        let _ = fs::remove_dir_all(&target);
    }
    copy_dir_recursive_symlinks(stage.path(), &target).map_err(|e| e.to_string())?;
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

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-deps --check | --install-archive --url https://... --dest goldberg|bepinex_x64|bepinex_x86|tools [--sha256 HEX] | --install-file <path> --dest <kind> [--sha256 HEX] | --build-input-compositor --repo https://..."
        );
        return 0;
    }
    let cmd = args[0].as_str();
    if cmd == "--check" {
        println!("{}", serde_json::to_string_pretty(&check_all()).unwrap_or_default());
        return 0;
    }
    let mut opts = BTreeMap::new();
    let mut i = 1;
    while i < args.len() {
        if let Some(k) = args[i].strip_prefix("--")
            && i + 1 < args.len()
        {
            opts.insert(k.to_string(), args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    match cmd {
        "--install-archive" => {
            let url = opts.get("url").map(String::as_str).unwrap_or("");
            let dest = opts.get("dest").map(String::as_str).unwrap_or("");
            if !url.to_lowercase().starts_with("https://") || dest.is_empty() {
                eprintln!("ERROR: https:// --url and --dest required.");
                return 1;
            }
            let bytes = match fetch_https(url, "SplitGames-Deps/1.0", 60, MAX_DEP_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            };
            let suf = if url.to_lowercase().ends_with(".zip") {
                ".zip"
            } else {
                ".tar.gz"
            };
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
            let raw_fp = opts
                .get("file")
                .cloned()
                .or_else(|| {
                    args.get(1)
                        .filter(|a| !a.starts_with("--"))
                        .cloned()
                })
                .unwrap_or_default();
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
