//! `split-upgrade` implementation: safe Goldberg/AppImage upgrades with rollback,
//! SHA256 DLL/SO sync, EOS/Galaxy/Goldberg config sync, steamuser symlink fix, backup pruning.

use crate::add::{detect_binary, files_match_sha256, find_nucleus_eos_dll, is_real_dir, is_valid_eos_bin, should_copy_sha256, update_configs_main_file};
use crate::archive::safe_extract_archive;
use crate::atomic::unix_timestamp;
use crate::emu_cfg::walk_find_ci;
use crate::register::register_game;
use crate::sha256::sha256_hex;
use crate::sysutil::{
    active_mounts_under, base_dir, copy_dir_recursive_symlinks, home_dir, list_proc_pids,
    normalize_lexical, read_proc_environ, resolve_goldberg_root, run_with_timeout, valid_slug,
    write_atomic,
};
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const BAD_SEGS: &[&str] = &[
    "server",
    "redist",
    "tools",
    "sdk",
    "_commonredist",
    "__installer",
];

fn is_running_or_mounted(base: &Path, slug: &str) -> bool {
    if !active_mounts_under(&base.join("tmp").join(slug)).is_empty() {
        return true;
    }
    for pid in list_proc_pids() {
        if let Some(env) = read_proc_environ(pid)
            && env.get("SPLIT_SESSION").map(String::as_str) == Some("1")
            && env.get("SPLIT_GAME").map(String::as_str) == Some(slug)
        {
            return true;
        }
    }
    false
}

fn find_files_pred(root: &Path, pred: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn rec(dir: &Path, depth: usize, pred: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) {
        if depth > 10 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            let ft = meta.file_type();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                rec(&p, depth + 1, pred, out);
            } else if ft.is_file()
                && let Some(nm) = p.file_name().and_then(|n| n.to_str())
                && pred(&nm.to_lowercase())
            {
                out.push(p);
            }
        }
    }
    if is_real_dir(root) {
        rec(root, 0, pred, &mut out);
    }
    out.sort();
    out
}

fn find_gameroot_eos(root: &Path, is_native: bool) -> Vec<PathBuf> {
    let mut hits = Vec::new();
    fn rec(root: &Path, cur: &Path, is_native: bool, hits: &mut Vec<PathBuf>) {
        let depth = cur.strip_prefix(root).map(|p| p.components().count()).unwrap_or(0);
        if depth >= 9 {
            return;
        }
        if let Ok(rel) = cur.strip_prefix(root)
            && rel.components().any(|c| {
                BAD_SEGS.contains(&c.as_os_str().to_string_lossy().to_lowercase().as_str())
            })
        {
            return;
        }
        let Ok(rd) = fs::read_dir(cur) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            let ft = meta.file_type();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                rec(root, &p, is_native, hits);
            } else if ft.is_file()
                && let Some(nm) = p.file_name().and_then(|n| n.to_str()) {
                let low = nm.to_lowercase();
                let matched = if is_native {
                    low.starts_with("libeossdk-linux") && low.ends_with("-shipping.so")
                } else {
                    low.starts_with("eossdk-win") && low.ends_with("-shipping.dll")
                };
                if matched
                    && let Ok(rel) = p.strip_prefix(root)
                {
                    hits.push(rel.to_path_buf());
                }
            }
        }
    }
    if root.is_dir() {
        rec(root, root, is_native, &mut hits);
    }
    hits
}

fn resolve_appimage_target_dir(home: &Path, base: &Path, slug: &str, cur_gr_raw: &str) -> PathBuf {
    let cur_gr = if cur_gr_raw.is_empty() {
        PathBuf::new()
    } else {
        normalize_lexical(Path::new(cur_gr_raw))
    };
    let home_norm = normalize_lexical(home);
    let base_norm = normalize_lexical(base);
    let unsafe_exact = [
        normalize_lexical(&home.join("Applications")),
        home_norm.clone(),
        normalize_lexical(&home.join(".local")),
        normalize_lexical(&home.join(".local/bin")),
        base_norm.clone(),
        PathBuf::from("/"),
        PathBuf::from("/opt"),
    ];
    let unsafe_prefixes = [
        "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/run", "/sbin",
        "/srv", "/sys", "/tmp", "/usr", "/var",
    ];
    let is_unsafe_prefix = (!cur_gr.starts_with(&home_norm)
        && !cur_gr.starts_with(&base_norm)
        && unsafe_prefixes.iter().any(|p| cur_gr.starts_with(p)))
        || cur_gr.starts_with(base_norm.join("games"))
        || cur_gr.starts_with(base_norm.join("profiles"))
        || cur_gr.starts_with(base_norm.join("handlers"))
        || cur_gr.starts_with(base_norm.join("tools"))
        || cur_gr.starts_with(base_norm.join("tmp"));

    if cur_gr.as_os_str().is_empty()
        || unsafe_exact.contains(&cur_gr)
        || is_unsafe_prefix
        || !cur_gr.parent().is_some_and(Path::is_dir)
    {
        base.join("apps").join(slug)
    } else {
        cur_gr
    }
}

fn upgrade_appimage_game(home: &Path, base: &Path, slug: &str, src_ai: &Path) -> Result<(), String> {
    if !src_ai.is_file() {
        return Err(format!("ERROR: AppImage not found: {}", src_ai.display()));
    }
    let cfg_p = base.join("games").join(format!("{slug}.json"));
    if !cfg_p.is_file() {
        return Err(format!("ERROR: {} not found.", cfg_p.display()));
    }
    if is_running_or_mounted(base, slug) {
        return Err(format!("ERROR: {slug} is currently running/mounted. Run split-stop {slug} first."));
    }
    let raw = fs::read(&cfg_p).map_err(|e| e.to_string())?;
    let mut cfg: Map<String, Value> = match serde_json::from_slice::<Value>(&raw).map_err(|e| e.to_string())? {
        Value::Object(m) => m,
        _ => return Err("ERROR: Invalid game config JSON.".into()),
    };
    if !cfg.get("native").and_then(Value::as_bool).unwrap_or(false) {
        return Err("ERROR: --appimage is only supported for native Linux games.".into());
    }
    let cur_gr_raw = cfg.get("gameroot").and_then(Value::as_str).unwrap_or("");
    let target_dir = resolve_appimage_target_dir(home, base, slug, cur_gr_raw);
    let parent_dir = target_dir
        .parent()
        .ok_or_else(|| "Invalid target directory".to_string())?;
    fs::create_dir_all(parent_dir).map_err(|e| e.to_string())?;

    let ts = unix_timestamp();
    let stage_guard = tempfile::Builder::new()
        .prefix(".ai_stage_")
        .tempdir_in(parent_dir)
        .map_err(|e| e.to_string())?;
    let stage = stage_guard.path().to_path_buf();
    let bak = parent_dir.join(format!(
        "{}.bak.{ts}.{}",
        target_dir.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));

    let res = (|| -> Result<(), String> {
        let mut ai_exec = normalize_lexical(&std::env::current_dir().unwrap_or_default().join(src_ai));
        if fs::metadata(&ai_exec).is_ok_and(|m| m.permissions().mode() & 0o111 == 0) {
            ai_exec = stage.join("input.AppImage");
            fs::copy(src_ai, &ai_exec).map_err(|e| e.to_string())?;
            let mode = fs::metadata(&ai_exec).map_err(|e| e.to_string())?.permissions().mode() | 0o700;
            fs::set_permissions(&ai_exec, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
        }
        let mut ex_cmd = Command::new(&ai_exec);
        ex_cmd
            .arg("--appimage-extract")
            .current_dir(&stage)
            .env_clear()
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        if let Some(path_v) = std::env::var_os("PATH") {
            ex_cmd.env("PATH", path_v);
        }
        if let Some(home_v) = std::env::var_os("HOME") {
            ex_cmd.env("HOME", home_v);
        }
        let ex = run_with_timeout(&mut ex_cmd, std::time::Duration::from_secs(180))
            .ok_or_else(|| "ERROR: Failed to extract AppImage (timed out or spawn error)".to_string())?;
        let sq = stage.join("squashfs-root");
        if !ex.status.success() || !sq.join("AppRun").is_file() {
            return Err(format!(
                "ERROR: Failed to extract AppImage: {}",
                String::from_utf8_lossy(&ex.stderr).trim()
            ));
        }
        if target_dir.join("usr/bin/.installed").is_file() {
            let marker = sq.join("usr/bin/.installed");
            if let Some(p) = marker.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&marker)
                .map_err(|e| e.to_string())?;
            println!("[split-upgrade] Added usr/bin/.installed marker.");
        }
        let had_old = target_dir.is_dir();
        if had_old {
            fs::rename(&target_dir, &bak).map_err(|e| e.to_string())?;
        }
        if let Err(err) = fs::rename(&sq, &target_dir) {
            if had_old && bak.is_dir() && !target_dir.exists() {
                let _ = fs::rename(&bak, &target_dir);
            }
            return Err(format!("ERROR: Failed to swap AppImage directory: {err}"));
        }
        if had_old && bak.is_dir() {
            println!("[split-upgrade] Backed up previous version: {}", bak.display());
        }
        cfg.insert("gameroot".into(), Value::String(target_dir.to_string_lossy().into_owned()));
        cfg.insert("exe".into(), Value::String("AppRun".to_string()));
        cfg.insert("no_overlay".into(), Value::Bool(true));
        let mut txt = serde_json::to_string_pretty(&Value::Object(cfg)).map_err(|e| e.to_string())?;
        txt.push('\n');
        write_atomic(&cfg_p, txt.as_bytes(), 0o644).map_err(|e| e.to_string())?;
        println!("[split-upgrade] AppImage updated -> {}/AppRun", target_dir.display());
        Ok(())
    })();
    drop(stage_guard);
    res
}

pub fn upgrade_goldberg_source(gb_root: &Path, src: &Path) -> Result<(), String> {
    if !src.exists() {
        return Err(format!("ERROR: Goldberg source not found: {}", src.display()));
    }
    if src.is_dir()
        && fs::canonicalize(src).ok() == fs::canonicalize(gb_root).ok()
    {
        println!("[split-upgrade] Source is already the target directory.");
        return Ok(());
    }
    let parent_dir = gb_root
        .parent()
        .ok_or_else(|| "Invalid goldberg directory".to_string())?;
    fs::create_dir_all(parent_dir).map_err(|e| e.to_string())?;
    let stage_guard = tempfile::Builder::new()
        .prefix(".gb_stage_")
        .tempdir_in(parent_dir)
        .map_err(|e| e.to_string())?;
    let new_tmp_guard = tempfile::Builder::new()
        .prefix(".gb_new_")
        .tempdir_in(parent_dir)
        .map_err(|e| e.to_string())?;
    let stage = stage_guard.path().to_path_buf();
    let new_tmp = new_tmp_guard.path().to_path_buf();

    let res = (|| -> Result<(), String> {
        let mut root = if src.is_dir() {
            src.to_path_buf()
        } else {
            safe_extract_archive(src, &stage)?;
            stage.clone()
        };
        let markers = [
            "experimental",
            "regular",
            "steamclient_experimental",
            "releaselinux",
            "nucleus",
        ];
        for _ in 0..4 {
            if markers.iter().any(|k| root.join(k).is_dir()) {
                break;
            }
            let dsubs: Vec<PathBuf> = fs::read_dir(&root)
                .ok()
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.is_dir()
                                && !p
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .is_some_and(|n| n.starts_with('.'))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if dsubs.len() == 1 {
                root = dsubs[0].clone();
            } else {
                break;
            }
        }
        if !markers.iter().any(|k| root.join(k).is_dir()) {
            return Err("ERROR: Invalid Goldberg archive/directory.".into());
        }
        let has_win = root.join("steamclient_experimental").is_dir()
            || !find_files_pred(&root.join("experimental"), &|n| n.ends_with(".dll")).is_empty();
        let has_lin_top =
            !find_files_pred(&root.join("experimental"), &|n| n.ends_with(".so")).is_empty()
                || !find_files_pred(&root.join("regular"), &|n| n.ends_with(".so")).is_empty();

        if has_lin_top && !has_win {
            let rl_dst = new_tmp.join("releaselinux");
            fs::create_dir_all(&rl_dst).map_err(|e| e.to_string())?;
            for e in fs::read_dir(&root).map_err(|e| e.to_string())?.flatten() {
                let sp = e.path();
                let dp = rl_dst.join(e.file_name());
                if sp.is_dir() {
                    copy_dir_recursive_symlinks(&sp, &dp).map_err(|e| e.to_string())?;
                } else {
                    fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
                }
            }
            println!("[split-upgrade] Placed Linux Goldberg package under releaselinux/.");
        } else {
            copy_dir_recursive_symlinks(&root, &new_tmp).map_err(|e| e.to_string())?;
        }

        if gb_root.is_dir() {
            let keep_list: &[&str] = if has_win {
                &["nucleus", "tools", "releaselinux"]
            } else {
                &[
                    "nucleus",
                    "tools",
                    "releaselinux",
                    "experimental",
                    "regular",
                    "steamclient_experimental",
                ]
            };
            for keep_d in keep_list {
                let sk = gb_root.join(keep_d);
                let dk = new_tmp.join(keep_d);
                if sk.is_dir() && !dk.exists() {
                    copy_dir_recursive_symlinks(&sk, &dk).map_err(|e| e.to_string())?;
                    println!("[split-upgrade] Preserved existing component: {keep_d}/");
                }
            }
            for e in fs::read_dir(gb_root).map_err(|e| e.to_string())?.flatten() {
                let kf = e.file_name().to_string_lossy().into_owned();
                let kl = kf.to_lowercase();
                let sp_f = e.path();
                let dp_f = new_tmp.join(&kf);
                if sp_f.is_file()
                    && !dp_f.exists()
                    && (kl.starts_with("libeossdk-") || kl.starts_with("eossdk-"))
                    && is_valid_eos_bin(&sp_f, kl.ends_with(".so"))
                {
                    fs::copy(&sp_f, &dp_f).map_err(|e| e.to_string())?;
                    println!("[split-upgrade] Preserved existing EOS binary: {kf}");
                }
            }
            let old_rl = gb_root.join("releaselinux");
            let new_rl = new_tmp.join("releaselinux");
            if old_rl.is_dir() && new_rl.is_dir() {
                for e in fs::read_dir(&old_rl).map_err(|e| e.to_string())?.flatten() {
                    let sr_k = e.path();
                    let sub = e.file_name().to_string_lossy().into_owned();
                    let dr_k = new_rl.join(&sub);
                    if sr_k.is_dir() && !dr_k.exists() {
                        copy_dir_recursive_symlinks(&sr_k, &dr_k).map_err(|e| e.to_string())?;
                        println!("[split-upgrade] Preserved existing releaselinux/{sub}.");
                    }
                }
            }
        }

        let has_bins =
            !find_files_pred(&new_tmp, &|n| n.ends_with(".dll") || n.ends_with(".so")).is_empty();
        if !has_bins {
            return Err("No valid .dll/.so found in new Goldberg package; aborted.".into());
        }

        let bak = parent_dir.join(format!(
            "{}.bak.{}.{}",
            gb_root.file_name().unwrap_or_default().to_string_lossy(),
            unix_timestamp(),
            std::process::id()
        ));
        let mut moved_bak = false;
        if gb_root.is_dir() {
            fs::rename(gb_root, &bak).map_err(|e| e.to_string())?;
            moved_bak = true;
            println!("[split-upgrade] Backed up previous Goldberg: {}", bak.display());
        }
        if let Err(err) = fs::rename(&new_tmp, gb_root) {
            if moved_bak && bak.is_dir() && !gb_root.exists() {
                let _ = fs::rename(&bak, gb_root);
                println!("[split-upgrade] Restored previous Goldberg after error.");
            }
            return Err(format!("ERROR: Failed to move new Goldberg: {err}"));
        }
        println!("[split-upgrade] Goldberg updated: {}", gb_root.display());
        let baks = list_dir_backups(gb_root);
        if baks.len() > 2 {
            println!(
                "[split-upgrade] Note: {} Goldberg backups present. Run: split-upgrade --prune-backups 2",
                baks.len()
            );
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir_all(&new_tmp);
    res
}

fn list_dir_backups(target: &Path) -> Vec<PathBuf> {
    let Some(parent) = target.parent() else {
        return Vec::new();
    };
    let Some(base_nm) = target.file_name().and_then(|n| n.to_str()) else {
        return Vec::new();
    };
    let Ok(pat) = Regex::new(&format!(r"^{}\.bak\.[0-9]+$", regex::escape(base_nm))) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(parent) {
        for e in rd.flatten() {
            let p = e.path();
            let nm = e.file_name().to_string_lossy().into_owned();
            if pat.is_match(&nm)
                && fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn next_hex_id(base_id: &str, slot: usize, used: &BTreeSet<String>, salt: &str) -> String {
    let b = base_id.trim().to_lowercase();
    if b.len() == 32 && b.bytes().all(|c| c.is_ascii_hexdigit()) {
        let cand = format!("{}{:x}", &b[..31], slot);
        if !used.contains(&cand) {
            return cand;
        }
    }
    let pref = if b.starts_with("0002") { "0002" } else { "" };
    let mut h = sha256_hex(format!("{salt}:{slot}").as_bytes());
    let mut cand = format!("{pref}{h}")[..32].to_string();
    while used.contains(&cand) {
        h = sha256_hex(format!("{cand}x").as_bytes());
        cand = format!("{pref}{h}")[..32].to_string();
    }
    cand
}

fn upgrade_local_user_ini(path: &Path) -> bool {
    let Ok(raw) = fs::read(path) else { return false };
    let txt = String::from_utf8_lossy(&raw);
    let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
    let mut out = Vec::new();
    let mut changed = false;
    for ln in txt.lines() {
        let st = ln.trim();
        if !st.is_empty()
            && !st.starts_with('#')
            && !st.starts_with(';')
            && let Some((k, _)) = st.split_once('=')
            && matches!(k.trim().to_lowercase().as_str(), "language" | "ip_country")
        {
            out.push(format!("#{st}"));
            changed = true;
            continue;
        }
        out.push(ln.to_string());
    }
    if changed {
        let mut s = out.join("\n");
        s.push('\n');
        let _ = write_atomic(path, s.as_bytes(), 0o644);
    }
    changed
}

fn ensure_obj<'a>(m: &'a mut Map<String, Value>, k: &str) -> &'a mut Map<String, Value> {
    if !m.get(k).is_some_and(Value::is_object) {
        m.insert(k.to_string(), Value::Object(Map::new()));
    }
    match m.get_mut(k) {
        Some(Value::Object(obj)) => obj,
        _ => unreachable!("inserted Value::Object above"),
    }
}

fn upgrade_game(
    home: &Path,
    base: &Path,
    gb_root: &Path,
    slug: &str,
    force: bool,
    gb_src_present: bool,
    explicit: bool,
) -> bool {
    let cfg_p = base.join("games").join(format!("{slug}.json"));
    if !cfg_p.is_file() {
        println!("WARN: {slug}.json not found.");
        return false;
    }
    if is_running_or_mounted(base, slug) {
        println!("ERROR: {slug} is currently running/mounted. Run split-stop {slug} first.");
        return false;
    }
    let Ok(raw) = fs::read(&cfg_p) else {
        return false;
    };
    let Ok(Value::Object(mut cfg)) = serde_json::from_slice::<Value>(&raw) else {
        return false;
    };
    let gdir = base.join("games").join(slug);
    let ovl = gdir.join("overlay");
    let gameroot = cfg
        .get("gameroot")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let gr_path = Path::new(&gameroot);
    let mut changes = Vec::new();

    let gw_want = gb_root.join("steamclient_experimental").to_string_lossy().into_owned();
    let gw_cur = cfg.get("goldberg_win_dir").and_then(Value::as_str).unwrap_or("");
    if (!cfg.contains_key("goldberg_win_dir") || gb_src_present || !Path::new(gw_cur).is_dir())
        && gw_cur != gw_want
    {
        cfg.insert("goldberg_win_dir".into(), Value::String(gw_want));
        changes.push("goldberg_win_dir".to_string());
    }
    let gb_var = cfg
        .get("goldberg_variant")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("regular")
        .to_string();
    let gl_want_p = gb_root.join("releaselinux").join(&gb_var);
    let gl_want = gl_want_p.to_string_lossy().into_owned();
    let gl_cur = cfg.get("goldberg_linux_dir").and_then(Value::as_str).unwrap_or("");
    if gl_want_p.is_dir() && (gb_src_present || !Path::new(gl_cur).is_dir()) && gl_cur != gl_want {
        cfg.insert("goldberg_linux_dir".into(), Value::String(gl_want.clone()));
        changes.push("goldberg_linux_dir".to_string());
    }

    let ov_str = cfg
        .get("env")
        .and_then(Value::as_object)
        .and_then(|e| e.get("WINEDLLOVERRIDES"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let has_eos_ovl = (1..=4)
        .any(|sl| !walk_find_ci(&gdir.join(format!("overlay_p{sl}")), "nemirtingasepicemu.json").is_empty());
    if !cfg.contains_key("eos_mode") {
        let em_val = if ov_str.contains("eossdk") || has_eos_ovl {
            "dll"
        } else {
            "none"
        };
        cfg.insert("eos_mode".into(), Value::String(em_val.to_string()));
        changes.push(format!("+eos_mode={em_val}"));
    }

    let is_native = cfg.get("native").and_then(Value::as_bool).unwrap_or(false);
    let gb_ld = cfg
        .get("goldberg_linux_dir")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or(gl_want_p);
    let gb_mode = cfg.get("goldberg_mode").and_then(Value::as_str).unwrap_or("none");

    if gb_mode == "dll" {
        if is_native {
            for sop in find_files_pred(&ovl, &|n| n.starts_with("libsteam_api") && n.ends_with(".so"))
            {
                let dn = sop.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let (_, sa) = detect_binary(&sop);
                let src_so = gb_ld.join(sa).join("libsteam_api.so");
                if src_so.is_file() && should_copy_sha256(&src_so, &sop) {
                    match fs::copy(&src_so, &sop) {
                        Ok(_) => changes.push(format!("SO:{dn}")),
                        Err(e) => eprintln!("[split-upgrade] ERROR copying {dn}: {e}"),
                    }
                }
            }
        } else {
            let wv = if gb_var == "regular" && gb_root.join("regular").is_dir() {
                "regular"
            } else {
                "experimental"
            };
            for dllp in find_files_pred(&ovl, &|n| n.starts_with("steam_api") && n.ends_with(".dll"))
            {
                let dn = dllp.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let is64 = dn.contains("64");
                let src_dll = gb_root
                    .join(wv)
                    .join(if is64 { "x64" } else { "x86" })
                    .join(&dn);
                if src_dll.is_file() && should_copy_sha256(&src_dll, &dllp) {
                    match fs::copy(&src_dll, &dllp) {
                        Ok(_) => changes.push(format!("DLL:{dn}")),
                        Err(e) => eprintln!("[split-upgrade] ERROR copying {dn}: {e}"),
                    }
                }
            }
        }
        for mp in find_files_pred(&ovl, &|n| n == "configs.main.ini") {
            if mp.parent().and_then(Path::file_name).and_then(|n| n.to_str()) == Some("steam_settings")
                && update_configs_main_file(Some(&mp), &mp).unwrap_or(false)
            {
                changes.push("configs.main.ini".to_string());
            }
        }
        if force {
            for up in find_files_pred(&ovl, &|n| n == "configs.user.ini") {
                if up.parent().and_then(Path::file_name).and_then(|n| n.to_str()) == Some("steam_settings")
                    && upgrade_local_user_ini(&up)
                {
                    changes.push("configs.user.ini".to_string());
                }
            }
        }
    } else if gb_mode == "steamclient" {
        let gm = gdir.join("goldberg_data/steam_settings/configs.main.ini");
        if gm.is_file() && update_configs_main_file(Some(&gm), &gm).unwrap_or(false) {
            changes.push("configs.main.ini".to_string());
        }
        if force && upgrade_local_user_ini(&gdir.join("goldberg_data/steam_settings/configs.user.ini"))
        {
            changes.push("configs.user.ini".to_string());
        }
        if is_native {
            for scp in find_files_pred(&gdir.join("goldberg_steamclient"), &|n| n == "steamclient.so")
            {
                if let Some(sa) = scp.parent().and_then(Path::file_name).and_then(|n| n.to_str()) {
                    let src_sc = gb_ld.join(sa).join("steamclient.so");
                    if src_sc.is_file() && should_copy_sha256(&src_sc, &scp) {
                        match fs::copy(&src_sc, &scp) {
                            Ok(_) => changes.push(format!("SC:{sa}")),
                            Err(e) => eprintln!("[split-upgrade] ERROR copying steamclient.so ({sa}): {e}"),
                        }
                    }
                }
            }
        }
    }

    let profs: Vec<String> = cfg
        .get("profiles")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(|| {
            vec![
                "Player1".into(),
                "Player2".into(),
                "Player3".into(),
                "Player4".into(),
            ]
        });

    if cfg.get("eos_mode").and_then(Value::as_str) == Some("dll") {
        let mut eos_rels: Vec<PathBuf> = find_files_pred(&ovl, &|n| {
            if is_native {
                n.starts_with("libeossdk-linux") && n.ends_with("-shipping.so")
            } else {
                n.starts_with("eossdk-win") && n.ends_with("-shipping.dll")
            }
        })
        .into_iter()
        .filter_map(|p| p.strip_prefix(&ovl).ok().map(Path::to_path_buf))
        .collect();
        if (force || gb_src_present || ovl.is_dir()) && !gameroot.is_empty() && gr_path.is_dir() {
            for rel_e in find_gameroot_eos(gr_path, is_native) {
                if !eos_rels.contains(&rel_e) {
                    eos_rels.push(rel_e);
                }
            }
        }
        let arch = cfg.get("arch").and_then(Value::as_str).unwrap_or("x64");
        for rel_e in eos_rels {
            let edll = ovl.join(&rel_e);
            let dn = rel_e.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if let Some(src_e) = find_nucleus_eos_dll(gb_root, &dn, arch, "split-upgrade") {
                let orig_e = if gameroot.is_empty() {
                    PathBuf::new()
                } else {
                    gr_path.join(&rel_e)
                };
                if orig_e.is_file() && files_match_sha256(&orig_e, &src_e) {
                    if edll.is_file() {
                        let _ = fs::remove_file(&edll);
                        changes.push(format!("EOS-dedup:{dn}"));
                    }
                } else if !edll.is_file() || should_copy_sha256(&src_e, &edll) {
                    if let Some(p) = edll.parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    let _ = fs::copy(&src_e, &edll);
                    changes.push(format!("EOS:{dn}"));
                }
            }
        }

        let mut slot_files: std::collections::BTreeMap<usize, Vec<(PathBuf, PathBuf)>> =
            std::collections::BTreeMap::new();
        for sl in 1..=4usize {
            let pdir = gdir.join(format!("overlay_p{sl}"));
            for nf in walk_find_ci(&pdir, "nemirtingasepicemu.json") {
                if let Ok(rel) = nf.strip_prefix(&pdir) {
                    slot_files
                        .entry(sl)
                        .or_default()
                        .push((rel.to_path_buf(), nf));
                }
            }
        }
        if let Some(&ref_sl) = slot_files.contains_key(&1).then_some(&1).or_else(|| slot_files.keys().next()) {
            let ref_fp = &slot_files[&ref_sl][0].1;
            if let Ok(raw_ref) = fs::read(ref_fp)
                && let Ok(Value::Object(ref_cfg)) = serde_json::from_slice::<Value>(&raw_ref)
            {
                let mut used_ep = BTreeSet::new();
                let mut used_pu = BTreeSet::new();
                let mut name_sync = false;
                for (&sl, items) in &slot_files {
                    let pname_s = profs.get(sl - 1).cloned().unwrap_or_else(|| format!("Player{sl}"));
                    for (_, fp) in items {
                        if let Ok(r) = fs::read(fp)
                            && let Ok(Value::Object(mut nc)) = serde_json::from_slice::<Value>(&r)
                        {
                            let mut need_w = false;
                            let usr = ensure_obj(ensure_obj(&mut nc, "EOSEmu"), "User");
                            if let Some(ep) = usr.get("EpicId").and_then(Value::as_str)
                                && !ep.is_empty()
                            {
                                used_ep.insert(ep.to_lowercase());
                            }
                            if let Some(pu) = usr.get("ProductUserId").and_then(Value::as_str)
                                && !pu.is_empty()
                            {
                                used_pu.insert(pu.to_lowercase());
                            }
                            if usr.get("UserName").and_then(Value::as_str) != Some(pname_s.as_str()) {
                                usr.insert("UserName".into(), Value::String(pname_s.clone()));
                                need_w = true;
                                name_sync = true;
                            }
                            if force {
                                let app_e = ensure_obj(ensure_obj(&mut nc, "EOSEmu"), "Application");
                                app_e.insert("LogLevel".into(), Value::String("off".to_string()));
                                app_e.insert("DisableOnlineNetworking".into(), Value::Bool(false));
                                let net = ensure_obj(&mut nc, "Network");
                                net.insert("IceServers".into(), Value::Array(Vec::new()));
                                let nplg = ensure_obj(net, "Plugins");
                                ensure_obj(nplg, "Broadcast").insert("Enabled".into(), Value::Bool(true));
                                ensure_obj(nplg, "WebSocket").insert("SignalingServers".into(), Value::Array(Vec::new()));
                                need_w = true;
                            }
                            if need_w
                                && let Ok(mut s) = serde_json::to_string_pretty(&Value::Object(nc))
                            {
                                s.push('\n');
                                let _ = write_atomic(fp, s.as_bytes(), 0o644);
                            }
                        }
                    }
                }
                if name_sync {
                    changes.push("EOS-name-sync".to_string());
                }
                if force {
                    changes.push("EOS-net-sync".to_string());
                }
                let ref_ep = ref_cfg
                    .get("EOSEmu")
                    .and_then(Value::as_object)
                    .and_then(|e| e.get("User"))
                    .and_then(Value::as_object)
                    .and_then(|u| u.get("EpicId"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let ref_pu = ref_cfg
                    .get("EOSEmu")
                    .and_then(Value::as_object)
                    .and_then(|e| e.get("User"))
                    .and_then(Value::as_object)
                    .and_then(|u| u.get("ProductUserId"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let ref_rels: Vec<PathBuf> = slot_files[&ref_sl].iter().map(|(r, _)| r.clone()).collect();
                for sl in 1..=4usize {
                    if slot_files.contains_key(&sl) {
                        continue;
                    }
                    let pname = profs.get(sl - 1).cloned().unwrap_or_else(|| format!("Player{sl}"));
                    let ep_id = next_hex_id(ref_ep, sl, &used_ep, &format!("{slug}-epic"));
                    used_ep.insert(ep_id.clone());
                    let pu_id = next_hex_id(ref_pu, sl, &used_pu, &format!("{slug}-puid"));
                    used_pu.insert(pu_id.clone());
                    for rel_f in &ref_rels {
                        let mut nc = ref_cfg.clone();
                        let app_e = ensure_obj(ensure_obj(&mut nc, "EOSEmu"), "Application");
                        app_e.insert("LogLevel".into(), Value::String("off".to_string()));
                        app_e.insert("DisableOnlineNetworking".into(), Value::Bool(false));
                        let usr = ensure_obj(ensure_obj(&mut nc, "EOSEmu"), "User");
                        usr.insert("UserName".into(), Value::String(pname.clone()));
                        usr.insert("EpicId".into(), Value::String(ep_id.clone()));
                        usr.insert("ProductUserId".into(), Value::String(pu_id.clone()));
                        let net = ensure_obj(&mut nc, "Network");
                        net.insert("IceServers".into(), Value::Array(Vec::new()));
                        let nplg = ensure_obj(net, "Plugins");
                        ensure_obj(nplg, "Broadcast").insert("Enabled".into(), Value::Bool(true));
                        ensure_obj(nplg, "WebSocket").insert("SignalingServers".into(), Value::Array(Vec::new()));
                        let dst = gdir.join(format!("overlay_p{sl}")).join(rel_f);
                        if let Ok(mut s) = serde_json::to_string_pretty(&Value::Object(nc)) {
                            s.push('\n');
                            let _ = write_atomic(&dst, s.as_bytes(), 0o644);
                        }
                    }
                    changes.push(format!("+overlay_p{sl}({pname})"));
                }
            }
        }
    }

    if cfg.get("galaxy_mode").and_then(Value::as_str) == Some("dll") {
        for gsl in 1..=4usize {
            let gpname = profs.get(gsl - 1).cloned().unwrap_or_else(|| format!("Player{gsl}"));
            for gnf in walk_find_ci(&gdir.join(format!("overlay_p{gsl}")), "nemirtingasgalaxyemu.json")
            {
                if let Ok(r) = fs::read(&gnf)
                    && let Ok(Value::Object(mut gd)) = serde_json::from_slice::<Value>(&r)
                    && gd.get("username").and_then(Value::as_str) != Some(gpname.as_str())
                {
                    gd.insert("username".into(), Value::String(gpname.clone()));
                    if let Ok(mut s) = serde_json::to_string_pretty(&Value::Object(gd)) {
                        s.push('\n');
                        let _ = write_atomic(&gnf, s.as_bytes(), 0o644);
                        changes.push("Galaxy-name-sync".to_string());
                    }
                }
            }
        }
    }

    if !is_native
        && let Ok(rd) = fs::read_dir(base.join("prefixes").join(slug))
    {
        let mut pfxs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        pfxs.sort();
        for pfx in pfxs {
            let bn = pfx.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if !bn.starts_with('p') || !pfx.is_dir() {
                continue;
            }
            let u_root = pfx.join("drive_c/users");
            let su = u_root.join("steamuser");
            if fs::symlink_metadata(&su).is_ok_and(|m| m.file_type().is_symlink()) {
                let _ = fs::remove_file(&su);
                changes.push(format!("-symlink({bn})"));
            }
            if u_root.is_dir() && !su.is_dir() {
                let _ = fs::create_dir_all(&su);
                changes.push(format!("+steamuser({bn})"));
            }
            let lk = pfx.join("pfx.lock");
            if lk.is_file() {
                let _ = fs::remove_file(&lk);
                changes.push("-pfx.lock".to_string());
            }
        }
    }

    if let Ok(mut txt) = serde_json::to_string_pretty(&Value::Object(cfg.clone())) {
        txt.push('\n');
        let _ = write_atomic(&cfg_p, txt.as_bytes(), 0o644);
    }
    let desk_ok = home
        .join(".local/share/applications")
        .join(format!("split-{slug}.desktop"))
        .is_file();
    let no_reg = cfg.get("no_register").and_then(Value::as_bool).unwrap_or(false);
    let rn = if !no_reg && (desk_ok || force || explicit) {
        if let Err(e) = register_game(slug, false) {
            eprintln!("[split-register ERROR] {slug}: {e}");
        }
        "shortcuts refreshed"
    } else {
        "shortcuts skipped (--no-register)"
    };
    if changes.is_empty() {
        println!("[split-upgrade] {slug}: up to date ({rn})");
    } else {
        println!("[split-upgrade] {slug}: {}", changes.join(", "));
    }
    true
}

fn list_game_slugs(base: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(base.join("games")) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("json")
                && let Some(stem) = p.file_stem().and_then(|x| x.to_str())
                && valid_slug(stem)
            {
                out.push(stem.to_string());
            }
        }
    }
    out.sort();
    out
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Usage: split-upgrade [game-slug | --all] [--force] [--net] [--goldberg <dir_or_archive>] [--appimage <file>] [--prune-backups [N]] [--no-context]"
        );
        return 0;
    }

    let home = home_dir();
    let base = base_dir();
    let gb_root = resolve_goldberg_root();
    let expand = |s: &str| -> PathBuf {
        if let Some(rest) = s.strip_prefix("~/") {
            home.join(rest)
        } else if s == "~" {
            home.clone()
        } else {
            PathBuf::from(s)
        }
    };

    let mut force = false;
    let mut restart_net = false;
    let mut no_ctx = false;
    let mut prune_keep: Option<usize> = None;
    let mut gb_src: Option<PathBuf> = None;
    let mut appimage_src: Option<PathBuf> = None;
    let mut targets = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--goldberg" && i + 1 < args.len() {
            gb_src = Some(expand(&args[i + 1]));
            i += 2;
        } else if let Some(v) = a.strip_prefix("--goldberg=") {
            gb_src = Some(expand(v));
            i += 1;
        } else if a == "--appimage" && i + 1 < args.len() {
            appimage_src = Some(expand(&args[i + 1]));
            i += 2;
        } else if let Some(v) = a.strip_prefix("--appimage=") {
            appimage_src = Some(expand(v));
            i += 1;
        } else if a == "--prune-backups" {
            if i + 1 < args.len() && args[i + 1].bytes().all(|b| b.is_ascii_digit()) {
                prune_keep = args[i + 1].parse::<usize>().ok();
                i += 2;
            } else {
                prune_keep = Some(2);
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--prune-backups=") {
            prune_keep = Some(v.parse::<usize>().unwrap_or(2));
            i += 1;
        } else if a == "--force" {
            force = true;
            i += 1;
        } else if a == "--net" {
            restart_net = true;
            i += 1;
        } else if a == "--no-context" {
            no_ctx = true;
            i += 1;
        } else if a == "--all" {
            i += 1;
        } else if !a.starts_with('-') {
            let mut sg = a.to_string();
            if let Some(st) = sg.strip_suffix("-split-screen")
                && valid_slug(st)
                && !base.join("games").join(format!("{sg}.json")).exists()
            {
                sg = st.to_string();
            }
            if !valid_slug(&sg) {
                println!("ERROR: Invalid game slug: {a}");
                return 1;
            }
            targets.push(sg);
            i += 1;
        } else {
            i += 1;
        }
    }

    if let Some(ref ai) = appimage_src {
        if targets.len() != 1 {
            println!("ERROR: Specify a single game slug with --appimage (e.g. split-upgrade my-game --appimage game.appimage).");
            return 1;
        }
        if let Err(e) = upgrade_appimage_game(&home, &base, &targets[0], ai) {
            println!("{e}");
            return 1;
        }
    }

    if let Some(keep) = prune_keep {
        let mut baks = list_dir_backups(&gb_root);
        baks.reverse();
        for ob in baks.into_iter().skip(keep) {
            let _ = fs::remove_dir_all(&ob);
            println!("[split-upgrade] Removed old backup: {}", ob.display());
        }
        let mut seen_gr = BTreeSet::new();
        for sg in list_game_slugs(&base) {
            let Ok(raw) = fs::read(base.join("games").join(format!("{sg}.json"))) else {
                continue;
            };
            let Ok(d) = serde_json::from_slice::<Value>(&raw) else {
                continue;
            };
            if !d.get("native").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let Some(gr_raw) = d.get("gameroot").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            let gr = normalize_lexical(Path::new(gr_raw));
            if seen_gr.insert(gr.clone())
                && !matches!(
                    gr.to_str(),
                    Some("/" | "/usr" | "/opt")
                )
                && gr != normalize_lexical(&home)
            {
                let mut abaks = list_dir_backups(&gr);
                abaks.reverse();
                for ob in abaks.into_iter().skip(keep) {
                    let _ = fs::remove_dir_all(&ob);
                    println!("[split-upgrade] Removed old app backup: {}", ob.display());
                }
            }
        }
        if gb_src.is_none() && appimage_src.is_none() && !restart_net && targets.is_empty() {
            return 0;
        }
    }

    let gb_src_present = gb_src.is_some();
    if let Some(ref gs) = gb_src {
        let live: Vec<String> = list_game_slugs(&base)
            .into_iter()
            .filter(|sg| is_running_or_mounted(&base, sg))
            .collect();
        if !live.is_empty() && !force {
            println!("ERROR: Active game detected ({live:?}); Goldberg not updated. Run split-stop first.");
            return 1;
        }
        if let Err(e) = upgrade_goldberg_source(&gb_root, gs) {
            println!("{e}");
            return 1;
        }
    }

    if restart_net {
        let live: Vec<String> = list_game_slugs(&base)
            .into_iter()
            .filter(|sg| is_running_or_mounted(&base, sg))
            .collect();
        if !live.is_empty() && !force {
            println!("ERROR: Active game detected ({live:?}); network not restarted. Run split-stop first.");
            return 1;
        }
        println!("[split-upgrade] NOTE: split-cli does not execute sudo directly.");
        println!("[split-upgrade] Run manually: ./install.sh --with-net && sudo systemctl restart split-net.service split-lan-relay.service");
    }

    let explicit = !targets.is_empty();
    if !explicit {
        targets = list_game_slugs(&base);
    }
    let mut ok_cnt = 0usize;
    let mut fail_cnt = 0usize;
    for sg in &targets {
        if upgrade_game(&home, &base, &gb_root, sg, force, gb_src_present, explicit) {
            ok_cnt += 1;
        } else {
            fail_cnt += 1;
        }
    }
    if explicit && fail_cnt > 0 {
        return 1;
    }

    if !no_ctx && (ok_cnt > 0 || gb_src_present || appimage_src.is_some() || restart_net || !explicit)
    {
        let upd = home.join(".local/bin/split-update");
        if upd.is_file() {
            let _ = Command::new(upd).arg("--quiet").status();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_hex_id_uniqueness() {
        let mut used = BTreeSet::new();
        let id1 = "0002aaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        used.insert(id1.to_string());
        let id2 = next_hex_id(id1, 2, &used, "demo-puid");
        assert_eq!(id2.len(), 32);
        assert_ne!(id2, id1);
        assert!(id2.starts_with("0002"));
    }

    #[test]
    fn appimage_target_dir_rejects_system_subdirs() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let base = tmp.path().join("base");
        fs::create_dir_all(home.join("Applications/Demo")).unwrap();
        let expected_fallback = base.join("apps/demo");

        for bad in ["/usr/bin", "/etc/demo", "/var/tmp/demo", "/opt", &home.to_string_lossy()] {
            assert_eq!(
                resolve_appimage_target_dir(&home, &base, "demo", bad),
                expected_fallback,
                "should reject {bad}"
            );
        }
        let custom = home.join("Applications/Demo");
        assert_eq!(
            resolve_appimage_target_dir(&home, &base, "demo", &custom.to_string_lossy()),
            custom
        );
    }
}
