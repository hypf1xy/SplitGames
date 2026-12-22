//! Non-destructive overlay mod loader, BepInEx plugin manager, and EOSLAN env preset helper.

use crate::add::add_dll_override;
use crate::archive::{safe_extract_zip, safe_join};
use crate::sysutil::{base_dir, copy_dir_recursive_symlinks, home_dir, realpath_lenient, valid_slug, write_atomic};
use regex::Regex;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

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

fn load_game(base: &Path, slug: &str) -> Result<(PathBuf, Map<String, Value>), String> {
    let p = base.join("games").join(format!("{slug}.json"));
    if !p.is_file() {
        return Err(format!("Game config not found: {}", p.display()));
    }
    let raw = fs::read(&p).map_err(|e| e.to_string())?;
    let Value::Object(m) = serde_json::from_slice::<Value>(&raw).map_err(|e| e.to_string())? else {
        return Err("Invalid game JSON root.".into());
    };
    Ok((p, m))
}

fn save_game(p: &Path, m: &Map<String, Value>) -> Result<(), String> {
    let mut txt = serde_json::to_string_pretty(&Value::Object(m.clone())).map_err(|e| e.to_string())?;
    txt.push('\n');
    write_atomic(p, txt.as_bytes(), 0o644).map_err(|e| e.to_string())
}

fn exe_overlay_dir(base: &Path, slug: &str, cfg: &Map<String, Value>) -> Result<PathBuf, String> {
    let exe = cfg.get("exe").and_then(Value::as_str).unwrap_or("").replace('\\', "/");
    let exe_dir = exe
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or("");
    let ovl = base.join("games").join(slug).join("overlay");
    if exe_dir.is_empty() || exe_dir == "." {
        return Ok(ovl);
    }
    let clean = crate::archive::validate_rel_path(exe_dir)?;
    if clean.as_os_str().is_empty() {
        return Ok(ovl);
    }
    safe_join(&ovl, exe_dir)
}

fn plugin_root(target_dir: &Path) -> PathBuf {
    target_dir.join("BepInEx/plugins")
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-modpack --list <slug> | --enable-bepinex <slug> [--archive zip] | --install-plugin <slug> <zip|dll> | --toggle-plugin <slug> <name> <on|off> | --remove-plugin <slug> <name> | --set-eoslan-env <slug> <on|off>"
        );
        return 0;
    }
    let cmd = args[0].as_str();
    if args.len() < 2 || !valid_slug(&args[1]) {
        eprintln!("ERROR: Invalid slug.");
        return 1;
    }
    let slug = &args[1];
    let base = base_dir();
    let tools_dir = base.join("tools");
    let (gp, mut cfg) = match load_game(&base, slug) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let target_dir = match exe_overlay_dir(&base, slug, &cfg) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let pr = plugin_root(&target_dir);

    match cmd {
        "--list" => {
            let mut items = Vec::new();
            fn walk(root: &Path, cur: &Path, items: &mut Vec<Value>) {
                let Ok(rd) = fs::read_dir(cur) else { return };
                let mut entries: Vec<_> = rd.flatten().collect();
                entries.sort_by_key(|e| e.file_name());
                for e in entries {
                    let p = e.path();
                    if p.is_dir() {
                        walk(root, &p, items);
                    } else if let Some(nm) = p.file_name().and_then(|n| n.to_str()) {
                        let low = nm.to_lowercase();
                        if low.ends_with(".dll") || low.ends_with(".dll.disabled") {
                            let rel = p
                                .strip_prefix(root)
                                .unwrap_or(&p)
                                .to_string_lossy()
                                .into_owned();
                            items.push(serde_json::json!({
                                "name": rel,
                                "enabled": low.ends_with(".dll"),
                            }));
                        }
                    }
                }
            }
            if pr.is_dir() {
                walk(&pr, &pr, &mut items);
            }
            let out = serde_json::json!({
                "bepinex": target_dir.join("BepInEx").is_dir(),
                "plugins": items,
            });
            println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            0
        }
        "--enable-bepinex" => {
            let arch = if cfg
                .get("arch")
                .and_then(Value::as_str)
                .is_some_and(|a| a.eq_ignore_ascii_case("x86"))
            {
                "x86"
            } else {
                "x64"
            };
            let arc_opt = args
                .iter()
                .position(|a| a == "--archive")
                .and_then(|i| args.get(i + 1));
            if let Some(arc) = arc_opt {
                if let Err(e) = safe_extract_zip(&expand_user(arc), &target_dir) {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            } else {
                let src_d = tools_dir.join(format!("bepinex_{arch}"));
                if !src_d.is_dir() {
                    eprintln!(
                        "ERROR: {} missing. Install via split-deps or pass --archive.",
                        src_d.display()
                    );
                    return 1;
                }
                if let Err(e) = copy_dir_recursive_symlinks(&src_d, &target_dir) {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            }
            let _ = fs::create_dir_all(&pr);
            if !cfg.get("native").and_then(Value::as_bool).unwrap_or(false) {
                if !cfg.get("env").is_some_and(Value::is_object) {
                    cfg.insert("env".into(), Value::Object(Map::new()));
                }
                if let Some(env) = cfg.get_mut("env").and_then(Value::as_object_mut) {
                    let cur = env
                        .get("WINEDLLOVERRIDES")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    env.insert(
                        "WINEDLLOVERRIDES".into(),
                        Value::String(add_dll_override(&cur, "winhttp", "n,b")),
                    );
                }
            }
            if let Err(e) = save_game(&gp, &cfg) {
                eprintln!("ERROR: {e}");
                return 1;
            }
            println!("[split-modpack] Enabled BepInEx overlay for {slug}.");
            0
        }
        "--install-plugin" if args.len() >= 3 => {
            let src = expand_user(&args[2]);
            if !src.is_file() {
                eprintln!("ERROR: Plugin not found: {}", src.display());
                return 1;
            }
            let raw_stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("plugin");
            let re = Regex::new(r"[^A-Za-z0-9._-]+").unwrap();
            let clean = re
                .replace_all(raw_stem, "_")
                .trim_matches(|c| c == '.' || c == '_')
                .to_string();
            let stem = if clean.is_empty() {
                "plugin".to_string()
            } else {
                clean
            };
            let dst = pr.join(&stem);
            if let Err(e) = fs::create_dir_all(&dst) {
                eprintln!("ERROR: {e}");
                return 1;
            }
            let low = src.to_string_lossy().to_lowercase();
            if low.ends_with(".zip") {
                if let Err(e) = safe_extract_zip(&src, &dst) {
                    eprintln!("ERROR: {e}");
                    return 1;
                }
            } else if let Some(bn) = src.file_name()
                && let Err(e) = fs::copy(&src, dst.join(bn))
            {
                eprintln!("ERROR: {e}");
                return 1;
            }
            println!("[split-modpack] Installed plugin -> {}", dst.display());
            0
        }
        "--toggle-plugin" if args.len() >= 4 => {
            let Ok(cand) = safe_join(&pr, &args[2]) else {
                return 1;
            };
            let want_on = args[3].eq_ignore_ascii_case("on");
            let cs = cand.to_string_lossy();
            let clow = cs.to_lowercase();
            if want_on && clow.ends_with(".dll.disabled") && cand.is_file() {
                let target = PathBuf::from(&cs[..cs.len() - 9]);
                let _ = fs::rename(&cand, target);
            } else if !want_on && clow.ends_with(".dll") && cand.is_file() {
                let target = PathBuf::from(format!("{cs}.disabled"));
                let _ = fs::rename(&cand, target);
            }
            println!(
                "[split-modpack] Toggled {} -> {}",
                args[2],
                if want_on { "on" } else { "off" }
            );
            0
        }
        "--remove-plugin" if args.len() >= 3 => {
            let raw_p = pr.join(&args[2]);
            if fs::symlink_metadata(&raw_p).is_ok_and(|m| m.file_type().is_symlink()) {
                eprintln!("ERROR: Invalid plugin path.");
                return 1;
            }
            let Ok(cand) = safe_join(&pr, &args[2]) else {
                eprintln!("ERROR: Invalid plugin path.");
                return 1;
            };
            let pr_r = realpath_lenient(&pr);
            if !cand.starts_with(&pr_r) || cand == pr_r {
                eprintln!("ERROR: Invalid plugin path.");
                return 1;
            }
            if cand.is_dir() {
                let _ = fs::remove_dir_all(&cand);
            } else if cand.is_file() {
                let _ = fs::remove_file(&cand);
            }
            println!("[split-modpack] Removed {}", args[2]);
            0
        }
        "--set-eoslan-env" if args.len() >= 3 => {
            if !cfg.get("env").is_some_and(Value::is_object) {
                cfg.insert("env".into(), Value::Object(Map::new()));
            }
            if let Some(env) = cfg.get_mut("env").and_then(Value::as_object_mut) {
                if args[2].eq_ignore_ascii_case("on") {
                    env.insert("EOSLAN_BROADCAST".into(), Value::String("1".into()));
                    env.insert("EOSLAN_PORT".into(), Value::String("7777".into()));
                    env.insert("EOSLAN_LOG".into(), Value::String("0".into()));
                } else {
                    for k in ["EOSLAN_BROADCAST", "EOSLAN_PORT", "EOSLAN_LOG"] {
                        env.remove(k);
                    }
                }
            }
            if let Err(e) = save_game(&gp, &cfg) {
                eprintln!("ERROR: {e}");
                return 1;
            }
            println!("[split-modpack] EOSLAN env -> {}", args[2]);
            0
        }
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_overlay_dir_rejects_traversal_and_absolute_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = Map::new();
        cfg.insert("exe".into(), Value::String("bin/game.exe".into()));
        let ok_dir = exe_overlay_dir(tmp.path(), "demo", &cfg).unwrap();
        assert!(ok_dir.ends_with("games/demo/overlay/bin"));

        for bad in ["../outside/game.exe", "/usr/bin/game.exe", "a/../../etc/game.exe"] {
            cfg.insert("exe".into(), Value::String(bad.into()));
            assert!(exe_overlay_dir(tmp.path(), "demo", &cfg).is_err(), "should reject {bad}");
        }
    }
}
