//! Session orchestrator and reaper (`split-run`).

use crate::audio;
use crate::binfmt::{is_native_bin, is_pe64};
use crate::sha256::sha256_hex;
use crate::stop;
use crate::sysutil::{
    base_dir, ensure_dir_0700, home_dir, is_executable_file, is_mount, is_reaper_cmdline,
    list_proc_pids, parse_kscreen_monitors, path_basename, posix_shlex_split, read_proc_cmdline,
    read_proc_comm, read_proc_environ, read_proc_stat_state_ppid, realpath_lenient,
    resolve_goldberg_root, resolve_tool, split_run_dir, valid_hex_color, valid_slug, which,
    win_cmdline_quote, write_atomic,
};
use crate::tile;
use crate::wrap;
use nix::fcntl::{Flock, FlockArg};
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, kill, sigaction};
use nix::unistd::{Pid, getpid, setsid};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static TERM_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_wait_sig(_: libc_int) {
    TERM_REQUESTED.store(true, Ordering::SeqCst);
}

#[allow(non_camel_case_types)]
type libc_int = std::ffi::c_int;

fn load_default_proton() -> String {
    let cfg_p = home_dir().join(".config/split-gui/ui.json");
    if cfg_p.is_file() {
        match fs::read_to_string(&cfg_p) {
            Ok(txt) => match serde_json::from_str::<Value>(&txt) {
                Ok(Value::Object(map)) => {
                    if let Some(v) = map.get("default_proton") {
                        return v.as_str().unwrap_or("").trim().to_string();
                    }
                    return "Proton-GE Latest".into();
                }
                Ok(_) => {
                    eprintln!(
                        "[split-run] WARN: {} root is not a JSON object; ignoring default_proton.",
                        cfg_p.display()
                    );
                }
                Err(e) => {
                    eprintln!(
                        "[split-run] WARN: Failed to parse {}: {e}; ignoring default_proton.",
                        cfg_p.display()
                    );
                }
            },
            Err(e) => {
                eprintln!(
                    "[split-run] WARN: Failed to read {}: {e}; ignoring default_proton.",
                    cfg_p.display()
                );
            }
        }
    }
    "Proton-GE Latest".into()
}

fn find_steam_roots() -> Vec<PathBuf> {
    let home = home_dir();
    let cands = [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".steam/root"),
    ];
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let add = |p: PathBuf, roots: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>| {
        if !p.is_dir() {
            return;
        }
        let rp = realpath_lenient(&p);
        if seen.insert(rp) {
            roots.push(p);
        }
    };
    for c in cands {
        add(c, &mut roots, &mut seen);
    }
    let path_re = Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
    let initial = roots.clone();
    for r in initial {
        let vdf = r.join("steamapps/libraryfolders.vdf");
        if let Ok(txt) = fs::read_to_string(&vdf) {
            for caps in path_re.captures_iter(&txt) {
                let mp = caps[1].replace("\\\\", "\\");
                add(PathBuf::from(mp), &mut roots, &mut seen);
            }
        }
    }
    roots
}

fn resolve_steam_runtime(
    mode: &str,
    gameroot: &str,
    arch: &str,
) -> (Vec<String>, Vec<String>, String) {
    let m = if mode.trim().is_empty() {
        "auto".to_string()
    } else {
        mode.trim().to_ascii_lowercase()
    };
    if m == "none" {
        return (vec![], vec![], "none".into());
    }
    let gr_low = gameroot.replace('\\', "/").to_ascii_lowercase();
    let order: Vec<&str> = if m == "auto" {
        if !gr_low.contains("/steamapps/common/") {
            return (vec![], vec![], "none".into());
        }
        if arch == "x86" {
            vec!["scout", "soldier", "sniper", "4"]
        } else {
            vec!["sniper", "soldier", "scout", "4"]
        }
    } else if matches!(m.as_str(), "scout" | "soldier" | "sniper" | "4") {
        vec![m.as_str()]
    } else {
        return (vec![], vec![], "none".into());
    };

    let roots = find_steam_roots();
    let find_entry = |folder: &str, script_nm: &str| -> Option<(String, String)> {
        for r in &roots {
            let d = r.join("steamapps/common").join(folder);
            let ep = d.join(script_nm);
            if is_executable_file(&ep) {
                return Some((
                    d.to_string_lossy().into_owned(),
                    ep.to_string_lossy().into_owned(),
                ));
            }
        }
        None
    };

    for kind in order {
        match kind {
            "scout" => {
                if let (Some((sol_d, sol_e)), Some((sct_d, sct_e))) = (
                    find_entry("SteamLinuxRuntime_soldier", "_v2-entry-point"),
                    find_entry("SteamLinuxRuntime", "scout-on-soldier-entry-point-v2"),
                ) {
                    return (
                        vec![sol_d, sct_d],
                        vec![sol_e, "--verb=run".into(), "--".into(), sct_e, "--".into()],
                        "scout".into(),
                    );
                }
            }
            "soldier" => {
                if let Some((d, ep)) = find_entry("SteamLinuxRuntime_soldier", "_v2-entry-point") {
                    return (
                        vec![d],
                        vec![ep, "--verb=run".into(), "--".into()],
                        "soldier".into(),
                    );
                }
            }
            "sniper" => {
                if let Some((d, ep)) = find_entry("SteamLinuxRuntime_sniper", "_v2-entry-point") {
                    return (
                        vec![d],
                        vec![ep, "--verb=run".into(), "--".into()],
                        "sniper".into(),
                    );
                }
            }
            "4" => {
                if let Some((d, ep)) = find_entry("SteamLinuxRuntime_4", "_v2-entry-point") {
                    return (
                        vec![d],
                        vec![ep, "--verb=run".into(), "--".into()],
                        "4".into(),
                    );
                }
            }
            _ => {}
        }
    }
    (vec![], vec![], "none".into())
}

fn warn_low_ram(players: usize, native: bool) {
    let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
        return;
    };
    let mut avail_kb = 0u64;
    for ln in meminfo.lines() {
        if let Some(rest) = ln.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            break;
        }
    }
    if avail_kb == 0 {
        return;
    }
    let avail_gb = avail_kb as f64 / (1024.0 * 1024.0);
    let need_gb = (if native { 1.5 } else { 3.0 }) * players as f64;
    if avail_gb < need_gb || (players >= 3 && avail_gb < 8.0) {
        println!(
            "  [WARN] Low free RAM ({avail_gb:.1} GiB). {players} players may hit OOM/swap."
        );
    }
}

fn safe_ovl_arg(p: &Path, link_dir: &Path, tag: &str) -> Result<String, String> {
    let ps = p.to_string_lossy();
    if !ps.contains(':') && !ps.contains(',') && !ps.contains('\\') {
        return Ok(ps.into_owned());
    }
    ensure_dir_0700(link_dir).map_err(|e| e.to_string())?;
    let lp = link_dir.join(tag);
    if fs::symlink_metadata(&lp).is_ok() {
        let _ = fs::remove_file(&lp);
    }
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    std::os::unix::fs::symlink(&abs, &lp).map_err(|e| e.to_string())?;
    Ok(lp.to_string_lossy().into_owned())
}

fn to_win_path(p: &Path) -> String {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    format!("Z:{}", abs.to_string_lossy().replace('/', "\\"))
}

pub fn stable_steamid(pname: &str) -> u64 {
    match pname {
        "Player1" => 76561197960287931,
        "Player2" => 76561197960287932,
        "Player3" => 76561197960287933,
        "Player4" => 76561197960287934,
        _ => {
            let hex = sha256_hex(format!("split-steamid:{pname}").as_bytes());
            let h = u64::from_str_radix(&hex[..8], 16).unwrap_or(0);
            76561197960288000 + (h % 1_000_000)
        }
    }
}

fn is_valid_sid64_str(cv: &str) -> bool {
    cv.len() == 17 && cv.starts_with("7656119") && cv.bytes().all(|b| b.is_ascii_digit())
}

fn read_existing_steamid(paths: &[PathBuf]) -> Option<u64> {
    for p in paths {
        if !p.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(p) else {
            continue;
        };
        let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let mut sec = String::new();
        for ln in text.lines() {
            let st = ln.trim();
            if st.starts_with('[') && st.ends_with(']') {
                sec = st.to_ascii_lowercase();
                continue;
            }
            if sec == "[user::general]"
                && !st.starts_with('#')
                && !st.starts_with(';')
                && let Some((k, v)) = st.split_once('=')
                && k.trim().eq_ignore_ascii_case("account_steamid")
            {
                let cv = v.trim();
                if is_valid_sid64_str(cv) {
                    return cv.parse::<u64>().ok();
                }
            }
        }
    }
    None
}

fn write_ini_atomic(path: &Path, text: &str) -> Result<(), String> {
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    let h = sha256_hex(path.to_string_lossy().as_bytes());
    let lk = sdir.join(format!("ini-{}.lock", &h[..12]));
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lk)
        .map_err(|e| e.to_string())?;
    let _guard = Flock::lock(file, FlockArg::LockExclusive).map_err(|(_, e)| e.to_string())?;
    write_atomic(path, text.as_bytes(), 0o644).map_err(|e| e.to_string())?;
    Ok(())
}

fn sync_user_ini(path: &Path, pname: &str, steamid: u64) -> Result<(), String> {
    if !path.is_file() {
        let body = format!(
            "[user::general]\naccount_name={pname}\naccount_steamid={steamid}\nlanguage=english\nip_country=US\n"
        );
        return write_ini_atomic(path, &body);
    }
    let raw = fs::read_to_string(path).unwrap_or_default();
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let mut out: Vec<String> = Vec::new();
    let mut sec = String::new();
    let mut saw_gen = false;
    let mut set_nm = false;
    let mut set_id = false;
    for ln in text.lines() {
        let st = ln.trim();
        if st.starts_with('[') && st.ends_with(']') {
            if sec == "[user::general]" {
                if !set_nm {
                    out.push(format!("account_name={pname}"));
                    set_nm = true;
                }
                if !set_id {
                    out.push(format!("account_steamid={steamid}"));
                    set_id = true;
                }
            }
            sec = st.to_ascii_lowercase();
            if sec == "[user::general]" {
                saw_gen = true;
            }
            out.push(ln.to_string());
            continue;
        }
        if sec == "[user::general]" {
            let low_c = st
                .trim_start_matches(['#', ';'])
                .trim()
                .to_ascii_lowercase()
                .replace(' ', "");
            if low_c.starts_with("account_name=") {
                if !set_nm {
                    out.push(format!("account_name={pname}"));
                    set_nm = true;
                }
                continue;
            }
            if low_c.starts_with("account_steamid=") {
                if !set_id {
                    let mut keep_id = String::new();
                    if !st.starts_with('#')
                        && !st.starts_with(';')
                        && let Some((_, v)) = st.split_once('=')
                    {
                        let cv = v.trim();
                        if is_valid_sid64_str(cv) {
                            keep_id = cv.to_string();
                        }
                    }
                    if keep_id.is_empty() {
                        out.push(format!("account_steamid={steamid}"));
                    } else {
                        out.push(format!("account_steamid={keep_id}"));
                    }
                    set_id = true;
                }
                continue;
            }
        }
        out.push(ln.to_string());
    }
    if sec == "[user::general]" {
        if !set_nm {
            out.push(format!("account_name={pname}"));
        }
        if !set_id {
            out.push(format!("account_steamid={steamid}"));
        }
    }
    if !saw_gen {
        let mut head = vec![
            "[user::general]".to_string(),
            format!("account_name={pname}"),
            format!("account_steamid={steamid}"),
            "language=english".to_string(),
            "ip_country=US".to_string(),
            String::new(),
        ];
        head.extend(out);
        out = head;
    }
    let mut final_txt = out.join("\n");
    final_txt.push('\n');
    write_ini_atomic(path, &final_txt)
}

fn find_exe_case(root: &Path, rel_exe: &str) -> String {
    let norm = rel_exe.replace('\\', "/");
    if root.join(&norm).exists() {
        return norm;
    }
    let mut cur = root.to_path_buf();
    let mut out = Vec::new();
    for part in norm.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if !cur.is_dir() {
            return norm;
        }
        let hit = fs::read_dir(&cur).ok().and_then(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .find(|nm| nm.eq_ignore_ascii_case(part))
        });
        let Some(hit) = hit else {
            return norm;
        };
        cur.push(&hit);
        out.push(hit);
    }
    if out.is_empty() {
        norm
    } else {
        out.join("/")
    }
}

#[allow(clippy::too_many_arguments)]
fn fmt_args(
    raw: Option<&Value>,
    iw: i32,
    ih: i32,
    ow: i32,
    oh: i32,
    slot: usize,
    profile: &str,
    players: usize,
) -> Vec<String> {
    let toks: Vec<String> = match raw {
        Some(Value::String(s)) => posix_shlex_split(s),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let prof = if profile.is_empty() {
        format!("Player{slot}")
    } else {
        profile.to_string()
    };
    toks.into_iter()
        .map(|tk| {
            tk.replace("{iw}", &iw.to_string())
                .replace("{ih}", &ih.to_string())
                .replace("{ow}", &ow.to_string())
                .replace("{oh}", &oh.to_string())
                .replace("{slot}", &slot.to_string())
                .replace("{profile}", &prof)
                .replace("{players}", &players.to_string())
        })
        .collect()
}

fn session_counts(slug: &str, exe_name: &str) -> (usize, usize, usize, usize, usize) {
    const SKIP_WRAP: &[&str] = &[
        "umu-run",
        "bwrap",
        "gamescope",
        "gamescopereaper",
        "srt-bwrap",
        "pv-adverb",
        "python3",
        "bash",
        "sh",
        "wineserver",
    ];
    const NON_APP: &[&str] = &[
        "gamescope",
        "gamescopereaper",
        "bwrap",
        "srt-bwrap",
        "pv-adverb",
        "wineserver",
        "sudo",
        "split-netexec",
        "split-wrap",
        "fusermount",
        "fusermount3",
        "umu-run",
        "game-performance",
        "systemd-inhibit",
        "powerprofilesctl",
        "tlpctl",
        "dbus-run-session",
        "dbus-daemon",
        "game-performanc",
        "powerprofilesct",
    ];
    const SKIP_SCRIPTS: &[&str] = &[
        "lutris",
        "split-run",
        "split-stop",
        "split-tile",
        "splitgames",
        "split-cli",
        "split-gui-rs",
    ];

    let target = exe_name.to_ascii_lowercase();
    let stem15: String = target.chars().take(15).collect();
    let (mut g_cnt, mut umu_cnt, mut gs_cnt, mut w_cnt, mut app_cnt) = (0, 0, 0, 0, 0);

    for pid in list_proc_pids() {
        let Some((state, _)) = read_proc_stat_state_ppid(pid) else {
            continue;
        };
        if state == 'Z' {
            continue;
        }
        let Some(raw_parts) = read_proc_cmdline(pid) else {
            continue;
        };
        if raw_parts.is_empty() {
            continue;
        }
        let parts: Vec<String> = raw_parts.into_iter().map(|s| s.to_lowercase()).collect();
        if parts
            .iter()
            .take(4)
            .any(|a| SKIP_SCRIPTS.contains(&path_basename(a)))
        {
            continue;
        }
        let Some(env_map) = read_proc_environ(pid) else {
            continue;
        };
        if env_map.get("SPLIT_SESSION").map(String::as_str) != Some("1")
            || env_map.get("SPLIT_GAME").map(String::as_str) != Some(slug)
        {
            continue;
        }
        let comm = read_proc_comm(pid);
        if comm != "wineserver" {
            w_cnt += 1;
        }
        if comm == "umu-run" || parts.iter().take(3).any(|a| path_basename(a) == "umu-run") {
            umu_cnt += 1;
        }
        if comm == "gamescope" {
            gs_cnt += 1;
        }
        if !NON_APP.contains(&comm.as_str())
            && !parts
                .iter()
                .take(3)
                .any(|a| NON_APP.contains(&path_basename(a)))
        {
            app_cnt += 1;
        }
        if SKIP_WRAP.contains(&comm.as_str()) {
            if let Some(p1) = parts.get(1) {
                let b1 = path_basename(&p1.replace('\\', "/")).to_string();
                if b1 == target {
                    g_cnt += 1;
                }
            }
            continue;
        }
        let p0 = parts[0].replace('\\', "/");
        let arg0 = path_basename(&p0);
        let tok_hit = p0.split_whitespace().any(|tk| path_basename(tk) == target);
        let exe_bn = fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if arg0 == target
            || tok_hit
            || exe_bn == target
            || ((comm == "main thread" || comm == stem15)
                && parts.iter().any(|a| a.contains(&target)))
        {
            g_cnt += 1;
        }
    }
    (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt)
}

fn read_session_sid(sess_file: &Path) -> Option<String> {
    fs::read_to_string(sess_file)
        .ok()
        .map(|s| s.trim().to_string())
}

fn run_reaper(
    slug: &str,
    exe_name: &str,
    sid: &str,
    use_gs: bool,
    native: bool,
    exp_players: usize,
    mut init_gs: usize,
) {
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    let sess_file = sdir.join(format!("{slug}.session"));
    let rpid_file = sdir.join(format!("{slug}.reaper.pid"));
    let mypid_s = getpid().as_raw().to_string();
    let _ = fs::write(&rpid_file, &mypid_s);

    let mut late_done = !use_gs || exp_players == 0 || init_gs >= exp_players;
    let late_dl = Instant::now() + Duration::from_secs(60);

    let mut try_sync_late = || {
        if late_done {
            return;
        }
        let mut cur = Vec::new();
        for sl_i in 1..=exp_players {
            let gf = sdir.join(format!("gspid-{slug}-{sl_i}"));
            if let Ok(txt) = fs::read_to_string(&gf) {
                let v = txt.trim();
                if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                    cur.push(v.to_string());
                }
            }
        }
        if cur.len() > init_gs && (cur.len() >= exp_players || Instant::now() >= late_dl) {
            let mut vert = true;
            let mut fspl = false;
            let mut lm_l = "auto".to_string();
            let mut dv_l = 0i64;
            let mut pm_l: Vec<i64> = Vec::new();
            let mut hp_l = false;
            let mut wm_l = "auto".to_string();

            let st_p = sdir.join("tile_state.json");
            if let Ok(raw) = fs::read_to_string(&st_p)
                && let Ok(st) = serde_json::from_str::<Value>(&raw)
            {
                vert = st.get("vertical").and_then(Value::as_bool).unwrap_or(true);
                fspl = st
                    .get("force_split")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                lm_l = st
                    .get("layout_mode")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
                dv_l = st.get("divider_px").and_then(Value::as_i64).unwrap_or(0);
                if let Some(arr) = st.get("player_monitors").and_then(Value::as_array) {
                    pm_l = arr.iter().filter_map(Value::as_i64).collect();
                }
                hp_l = st
                    .get("hide_panels")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                wm_l = st
                    .get("wm_backend")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
            } else if let Ok(raw) =
                fs::read_to_string(base_dir().join("games").join(format!("{slug}.json")))
                && let Ok(cg) = serde_json::from_str::<Value>(&raw)
            {
                vert = cg
                    .get("vertical_2p")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                fspl = cg
                    .get("single_monitor_split")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                lm_l = cg
                    .get("layout_mode")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
                dv_l = cg.get("divider_px").and_then(Value::as_i64).unwrap_or(0);
                if let Some(arr) = cg.get("player_monitors").and_then(Value::as_array) {
                    pm_l = arr.iter().filter_map(Value::as_i64).collect();
                }
                hp_l = cg
                    .get("hide_panels")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                wm_l = cg
                    .get("wm_backend")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
            }

            let mut targs = vec![
                "--players".into(),
                exp_players.to_string(),
                if vert { "--vertical" } else { "--horizontal" }.into(),
                "--pids".into(),
                cur.join(","),
            ];
            if fspl {
                targs.push("--split".into());
            }
            if matches!(lm_l.as_str(), "3x1" | "1x3") {
                targs.extend(["--layout-mode".into(), lm_l]);
            }
            if dv_l > 0 {
                targs.extend(["--divider".into(), dv_l.min(16).to_string()]);
            }
            if !pm_l.is_empty() {
                targs.extend([
                    "--player-monitors".into(),
                    pm_l.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                ]);
            }
            if hp_l {
                targs.push("--hide-panels".into());
            }
            if matches!(wm_l.as_str(), "kwin" | "hyprland" | "niri") {
                targs.extend(["--wm".into(), wm_l]);
            }
            let _ = tile::cli_main(&targs);
            init_gs = cur.len();
            if cur.len() >= exp_players || Instant::now() >= late_dl {
                late_done = true;
            }
        }
    };

    let mut seen = false;
    let mut seen_gs = false;
    for idx in 0..150 {
        if TERM_REQUESTED.load(Ordering::SeqCst) {
            break;
        }
        if read_session_sid(&sess_file).as_deref() != Some(sid) {
            cleanup_rpid(&rpid_file, &mypid_s);
            return;
        }
        let (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt) = session_counts(slug, exe_name);
        if gs_cnt > 0 {
            seen_gs = true;
        }
        try_sync_late();
        if g_cnt > 0 || (native && app_cnt > 0) || (idx >= 5 && umu_cnt > 0) {
            seen = true;
            break;
        }
        if idx >= (if native { 6 } else { 12 }) && w_cnt == 0 {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }

    while !TERM_REQUESTED.load(Ordering::SeqCst) {
        if read_session_sid(&sess_file).as_deref() != Some(sid) {
            cleanup_rpid(&rpid_file, &mypid_s);
            return;
        }
        let (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt) = session_counts(slug, exe_name);
        if gs_cnt > 0 {
            seen_gs = true;
        }
        try_sync_late();
        if seen {
            if native {
                if g_cnt == 0 && app_cnt == 0 {
                    break;
                }
            } else if g_cnt == 0 && umu_cnt == 0 {
                break;
            }
            if use_gs && seen_gs && gs_cnt == 0 {
                break;
            }
        } else {
            if g_cnt > 0 || if native { app_cnt > 0 } else { umu_cnt > 0 } {
                seen = true;
                continue;
            }
            if w_cnt == 0 {
                break;
            }
        }
        thread::sleep(Duration::from_secs(2));
    }

    if TERM_REQUESTED.load(Ordering::SeqCst) {
        if read_session_sid(&sess_file).as_deref() == Some(sid) {
            let _ = stop::stop_game(Some(slug), true);
        }
        cleanup_rpid(&rpid_file, &mypid_s);
        return;
    }

    thread::sleep(Duration::from_secs(3));
    if read_session_sid(&sess_file).as_deref() == Some(sid) {
        let (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt) = session_counts(slug, exe_name);
        let live_cnt = if native {
            g_cnt + app_cnt
        } else {
            g_cnt + umu_cnt
        };
        if live_cnt == 0 || (!seen && w_cnt == 0) || (use_gs && seen_gs && gs_cnt == 0) {
            let _ = stop::stop_game(Some(slug), true);
        }
    }
    cleanup_rpid(&rpid_file, &mypid_s);
}

fn cleanup_rpid(rpid_file: &Path, mypid_s: &str) {
    if fs::read_to_string(rpid_file)
        .map(|s| s.trim() == mypid_s)
        .unwrap_or(false)
    {
        let _ = fs::remove_file(rpid_file);
    }
}

fn valid_proton_dir(d: &Path) -> bool {
    d.is_dir()
        && (d.join("proton").is_file()
            || d.join("bin/wine").is_file()
            || d.join("files/bin/wine").is_file())
}

fn resolve_proton(cfg: &Map<String, Value>) -> Option<PathBuf> {
    let wine_root = home_dir().join(".local/share/lutris/runners/wine");
    let mut proton_name = cfg
        .get("proton")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(load_default_proton);

    if proton_name.is_empty() {
        let re = Regex::new(
            r#"(?m)^wine:\s*\n(?:[ \t]+.*\n)*?[ \t]+version:\s*['"]?([^'"\n#]+)['"]?"#,
        )
        .unwrap();
        for wy in [
            home_dir().join(".config/lutris/runners/wine.yml"),
            home_dir().join(".local/share/lutris/runners/wine.yml"),
        ] {
            if let Ok(txt) = fs::read_to_string(&wy)
                && let Some(caps) = re.captures(&txt)
            {
                proton_name = caps[1].trim().to_string();
                break;
            }
        }
    }
    let proton_exp = if let Some(rest) = proton_name.strip_prefix("~/") {
        home_dir().join(rest)
    } else if !proton_name.is_empty() {
        PathBuf::from(&proton_name)
    } else {
        PathBuf::new()
    };
    let candidate = if !proton_exp.as_os_str().is_empty() && proton_exp.is_absolute() {
        proton_exp
    } else if !proton_name.is_empty() {
        wine_root.join(&proton_name)
    } else {
        PathBuf::new()
    };
    if valid_proton_dir(&candidate) {
        return Some(candidate);
    }
    if !proton_name.is_empty() {
        println!(
            "  [WARN] Configured Proton '{proton_name}' not found; searching fallback runners..."
        );
    }
    let mut cands = vec![
        wine_root.join("Proton-GE Latest"),
        wine_root.join("Proton-CachyOS Latest-x86_64_v3"),
        wine_root.join("GDK-Proton11-17"),
    ];
    if let Ok(rd) = fs::read_dir(&wine_root) {
        let mut extras: Vec<PathBuf> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.to_ascii_lowercase().contains("proton") {
                    Some(e.path())
                } else {
                    None
                }
            })
            .collect();
        extras.sort();
        cands.extend(extras);
    }
    cands.into_iter().find(|d| valid_proton_dir(d))
}

fn self_subcmd(tool_name: &str, subcmd: &str) -> Vec<String> {
    if let Some(bd) = std::env::var_os("SPLIT_BIN_DIR").filter(|s| !s.is_empty()) {
        let cand = PathBuf::from(bd).join(tool_name);
        if cand.is_file() {
            return vec![cand.to_string_lossy().into_owned()];
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let bn = exe
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if matches!(bn.as_str(), "splitgames" | "split-cli") {
            return vec![exe.to_string_lossy().into_owned(), subcmd.into()];
        }
    }
    vec![resolve_tool(tool_name).to_string_lossy().into_owned()]
}

fn sanitized_base_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    if let Some(lp) = env.get("LD_LIBRARY_PATH").cloned() {
        let kept: Vec<&str> = lp
            .split(':')
            .filter(|x| !x.is_empty() && !x.contains("/lutris/runtime/"))
            .collect();
        if kept.is_empty() {
            env.remove("LD_LIBRARY_PATH");
        } else {
            env.insert("LD_LIBRARY_PATH".into(), kept.join(":"));
        }
    }
    for k in [
        "STEAM_RUNTIME",
        "PRESSURE_VESSEL_RUNTIME",
        "LD_PRELOAD",
        "MANGOHUD",
        "MANGOHUD_CONFIG",
        "MANGOHUD_DLSYM",
        "ENABLE_VKBASALT",
        "ENABLE_GAMESCOPE_WSI",
        "MESA_LOADER_DRIVER_OVERRIDE",
        "GALLIUM_DRIVER",
        "GAMEID",
    ] {
        env.remove(k);
    }
    env
}

fn cfg_bool(cfg: &Map<String, Value>, key: &str, default: bool) -> bool {
    cfg.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn cfg_str(cfg: &Map<String, Value>, key: &str) -> String {
    cfg.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn cfg_i64(cfg: &Map<String, Value>, key: &str, default: i64) -> i64 {
    match cfg.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(default),
        _ => default,
    }
}

fn check_emu_username_mismatch(p_ovl: &Path, pname: &str, slot: usize, slug: &str) {
    if !p_ovl.is_dir() {
        return;
    }
    let mut stack = vec![p_ovl.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            let fnm = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if fnm == "nemirtingasepicemu.json" {
                if let Ok(raw) = fs::read_to_string(&p)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                    && let Some(eu) = v
                        .get("EOSEmu")
                        .and_then(|x| x.get("User"))
                        .and_then(|x| x.get("UserName"))
                        .and_then(Value::as_str)
                    && !eu.is_empty()
                    && eu != pname
                {
                    println!("  [WARN] P{slot} EOS username ({eu}) != {pname}. Run: split-upgrade {slug}");
                }
                break;
            }
            if fnm == "nemirtingasgalaxyemu.json" {
                if let Ok(raw) = fs::read_to_string(&p)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                    && let Some(gu) = v.get("username").and_then(Value::as_str)
                    && !gu.is_empty()
                    && gu != pname
                {
                    println!("  [WARN] P{slot} Galaxy username ({gu}) != {pname}. Run: split-upgrade {slug}");
                }
                break;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_inst_res(
    cfg: &Map<String, Value>,
    mons: &[(i32, i32, i32, i32)],
    idx: usize,
    players: usize,
    vertical_2p: bool,
    force_split: bool,
) -> (i32, i32, i32, i32, bool) {
    let (mw, mh) = (mons[0].2, mons[0].3);
    let (hw, hh) = (mw / 2, mh / 2);
    let pmons: Vec<usize> = cfg
        .get("player_monitors")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().map(|u| u as usize))
                .collect()
        })
        .unwrap_or_default();
    let lmode = cfg_str(cfg, "layout_mode").to_ascii_lowercase();
    let div = cfg_i64(cfg, "divider_px", 0).clamp(0, 16) as i32;

    let (mut ow, mut oh) = if let Some(&pm) = pmons.get(idx)
        && pm < mons.len()
    {
        (mons[pm].2, mons[pm].3)
    } else if players == 1 {
        (mw, mh)
    } else if players == 2 && mons.len() >= 2 && !force_split {
        (mons[idx].2, mons[idx].3)
    } else if players == 2 && vertical_2p {
        (if idx == 0 { hw } else { mw - hw }, mh)
    } else if players == 2 {
        (mw, if idx == 0 { hh } else { mh - hh })
    } else if players == 3 && lmode == "3x1" {
        let tw = mw / 3;
        (if idx < 2 { tw } else { mw - tw * 2 }, mh)
    } else if players == 3 && lmode == "1x3" {
        let th = mh / 3;
        (mw, if idx < 2 { th } else { mh - th * 2 })
    } else if players == 3 && idx == 2 {
        (mw, hh)
    } else if players == 3 {
        (if idx == 0 { hw } else { mw - hw }, mh - hh)
    } else {
        (
            if idx.is_multiple_of(2) { hw } else { mw - hw },
            if idx < 2 { hh } else { mh - hh },
        )
    };

    if div > 0 && players > 1 && !(players == 2 && mons.len() >= 2 && !force_split) {
        ow = (ow - div).max(320);
        oh = (oh - div).max(240);
    }
    let (mut iw, mut ih, mut stretch) = (ow, oh, false);
    let wide = ow * 10 >= oh * 25;
    if cfg_bool(cfg, "stretch_wide", false) && wide {
        iw = (ow / 2).max(1);
        ih = oh;
        stretch = true;
    }
    if cfg_bool(cfg, "lowres_600p", false) && oh < 600 {
        ih = 600;
        iw = if cfg_bool(cfg, "stretch_wide", false) && wide {
            (600.0 * (ow as f64 / 2.0) / oh as f64).round() as i32
        } else {
            let raw = (600.0 * ow as f64 / oh as f64).round() as i32;
            if ow >= 1280 { ow.min(raw) } else { raw }
        };
        stretch = true;
    }
    if players > 1
        && cfg_bool(cfg, "force_16_9", false)
        && !(players == 2 && mons.len() >= 2 && !force_split)
    {
        iw = cfg_i64(cfg, "render_w", 1280) as i32;
        ih = cfg_i64(cfg, "render_h", 720) as i32;
        stretch = true;
    }
    (iw, ih, ow, oh, stretch)
}

fn spawn_detached(cmd: &mut Command) -> std::io::Result<Child> {
    // SAFETY: setsid() is async-signal-safe per POSIX.1-2008.
    unsafe {
        cmd.pre_exec(|| {
            let _ = setsid();
            Ok(())
        });
    }
    cmd.spawn()
}

struct LaunchSpec {
    slot: usize,
    cwd: PathBuf,
    env: HashMap<String, String>,
    cmd: Vec<String>,
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.len() >= 4 && args[0] == "--reaper" {
        let ep = args
            .get(6)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let ig = args
            .get(7)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let use_gs = args.get(4).map(String::as_str) != Some("0");
        let native = args.get(5).map(String::as_str) == Some("1");
        run_reaper(&args[1], &args[2], &args[3], use_gs, native, ep, ig);
        return 0;
    }
    if args.is_empty() {
        println!(
            "Usage: split-run <game-slug> [--players N] [--vertical] [--horizontal] [--split] [--no-gamescope] [--swap-pads] [--pads 0,1] [--stop]"
        );
        return 1;
    }

    let slug = &args[0];
    if !valid_slug(slug) {
        println!("ERROR: Invalid game slug: {slug}");
        return 1;
    }
    let opts = &args[1..];
    if opts.iter().any(|a| a == "--stop") {
        return stop::stop_game(Some(slug), false);
    }

    let base = base_dir();
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    let base_env = sanitized_base_env();

    let cfg_path = base.join("games").join(format!("{slug}.json"));
    if !cfg_path.is_file() {
        println!("ERROR: {} not found.", cfg_path.display());
        return 1;
    }
    let cfg: Map<String, Value> = match fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    {
        Some(Value::Object(m)) => m,
        _ => {
            println!("ERROR: Invalid JSON in {}", cfg_path.display());
            return 1;
        }
    };

    let gameroot_s = cfg_str(&cfg, "gameroot");
    let gameroot = PathBuf::from(&gameroot_s);
    let rel_exe = find_exe_case(&gameroot, &cfg_str(&cfg, "exe"));
    let exe_name = path_basename(&rel_exe).to_string();
    let exe_orig = gameroot.join(&rel_exe);
    let game_dir_cfg = base.join("games").join(slug);
    let exe_check = [
        exe_orig.clone(),
        game_dir_cfg.join("overlay").join(&rel_exe),
        game_dir_cfg.join("overlay_p1").join(&rel_exe),
    ]
    .into_iter()
    .find(|p| p.is_file());
    let Some(exe_check) = exe_check else {
        println!("ERROR: Game executable not found: {}", exe_orig.display());
        println!(
            "Note: If the game moved or updated, check Lutris and rerun: split-add {slug}"
        );
        return 1;
    };

    let mut players = cfg_i64(&cfg, "players", 2) as usize;
    let mut vertical_2p = cfg_bool(&cfg, "vertical_2p", true);
    let mut force_split = cfg_bool(&cfg, "single_monitor_split", false);
    let use_gs = !opts.iter().any(|a| a == "--no-gamescope");
    let wait_mode = opts.iter().any(|a| a == "--wait");
    let swap_pads = opts.iter().any(|a| a == "--swap-pads");
    let mut netns_ovr: Option<bool> = None;
    let mut iso_dbus_ovr: Option<bool> = None;
    let mut exp_wl_ovr: Option<bool> = None;
    let mut iso_dev_ovr: Option<bool> = None;
    let mut mon_ovr: Option<usize> = None;
    let mut wm_ovr = String::new();
    let mut border_col_ovr = String::new();
    let mut pads_arg: Option<String> = None;

    let mut i = 0;
    while i < opts.len() {
        let a = opts[i].as_str();
        if a == "--players" && i + 1 < opts.len() {
            let pv = &opts[i + 1];
            match pv.parse::<usize>() {
                Ok(n) if (1..=4).contains(&n) && pv.bytes().all(|b| b.is_ascii_digit()) => {
                    players = n;
                    i += 2;
                }
                _ => {
                    println!("ERROR: --players must be 1..4: {pv}");
                    return 1;
                }
            }
        } else if let Some(pv) = a.strip_prefix("--players=") {
            match pv.parse::<usize>() {
                Ok(n) if (1..=4).contains(&n) && pv.bytes().all(|b| b.is_ascii_digit()) => {
                    players = n;
                    i += 1;
                }
                _ => {
                    println!("ERROR: --players must be 1..4: {pv}");
                    return 1;
                }
            }
        } else if a == "--vertical" {
            vertical_2p = true;
            i += 1;
        } else if a == "--horizontal" {
            vertical_2p = false;
            i += 1;
        } else if a == "--split" {
            force_split = true;
            i += 1;
        } else if a == "--no-split" {
            force_split = false;
            i += 1;
        } else if a == "--monitor"
            && i + 1 < opts.len()
            && let Ok(m) = opts[i + 1].parse::<usize>()
        {
            mon_ovr = Some(m);
            i += 2;
        } else if a == "--wm" && i + 1 < opts.len() {
            wm_ovr = opts[i + 1].trim().to_ascii_lowercase();
            i += 2;
        } else if a == "--border-color" && i + 1 < opts.len() {
            border_col_ovr = opts[i + 1].trim().to_string();
            i += 2;
        } else if a == "--netns" {
            netns_ovr = Some(true);
            i += 1;
        } else if a == "--no-netns" {
            netns_ovr = Some(false);
            i += 1;
        } else if a == "--isolate-dbus" {
            iso_dbus_ovr = Some(true);
            i += 1;
        } else if a == "--no-isolate-dbus" {
            iso_dbus_ovr = Some(false);
            i += 1;
        } else if a == "--expose-wayland" {
            exp_wl_ovr = Some(true);
            i += 1;
        } else if a == "--no-expose-wayland" {
            exp_wl_ovr = Some(false);
            i += 1;
        } else if a == "--isolate-dev" {
            iso_dev_ovr = Some(true);
            i += 1;
        } else if a == "--no-isolate-dev" {
            iso_dev_ovr = Some(false);
            i += 1;
        } else if a == "--pads" && i + 1 < opts.len() {
            pads_arg = Some(opts[i + 1].clone());
            i += 2;
        } else if let Some(pa) = a.strip_prefix("--pads=") {
            pads_arg = Some(pa.to_string());
            i += 1;
        } else {
            i += 1;
        }
    }

    if let Some(ref pa) = pads_arg {
        for tok in pa.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if tok.parse::<i32>().is_err() {
                println!("ERROR: Invalid --pads value: {pa}");
                return 1;
            }
        }
    }
    let prof_names: Vec<String> = cfg
        .get("profiles")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|v| v.as_str().map(ToOwned::to_owned).unwrap_or_else(|| v.to_string()))
                .collect()
        })
        .unwrap_or_else(|| {
            ["Player1", "Player2", "Player3", "Player4"]
                .into_iter()
                .map(ToOwned::to_owned)
                .collect()
        });
    for ps in &prof_names {
        if ps.is_empty() || ps == "." || ps == ".." || ps.contains('/') || ps.contains('\\') {
            println!("ERROR: Invalid profile name: {ps}");
            return 1;
        }
    }

    let lock_fp = sdir.join(format!("{slug}.lock"));
    let Ok(lock_file) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_fp)
    else {
        println!("ERROR: Cannot open lock file {}", lock_fp.display());
        return 1;
    };
    let flock_guard = match Flock::lock(lock_file, FlockArg::LockExclusiveNonblock) {
        Ok(g) => g,
        Err(_) => {
            println!("ERROR: A launch/stop operation is already running for {slug}.");
            return 1;
        }
    };

    let sid = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_else(|_| "0".into());
    let sess_file = sdir.join(format!("{slug}.session"));
    let _ = fs::write(&sess_file, &sid);

    let rpid_file = sdir.join(format!("{slug}.reaper.pid"));
    if let Ok(txt) = fs::read_to_string(&rpid_file)
        && let Ok(rpid) = txt.trim().parse::<i32>()
        && rpid != getpid().as_raw()
        && let Some(parts) = read_proc_cmdline(rpid)
        && is_reaper_cmdline(&parts, Some(slug))
    {
        let _ = kill(Pid::from_raw(rpid), Signal::SIGTERM);
        for _ in 0..25 {
            if kill(Pid::from_raw(rpid), None).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(160));
        }
    }

    let _ = stop::stop_game(Some(slug), true);
    let _ = fs::write(&sess_file, &sid);
    for old_s in (players + 1)..=4 {
        let old_log = sdir.join(format!("{slug}.p{old_s}.log"));
        if old_log.is_file() {
            let _ = fs::remove_file(old_log);
        }
    }

    let native = cfg
        .get("native")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| is_native_bin(&exe_check));
    let arch_lbl = {
        let a = cfg_str(&cfg, "arch");
        if a.is_empty() { "x64".into() } else { a }
    };
    let exe_is_64 = if native {
        arch_lbl == "x64"
    } else {
        is_pe64(&exe_check)
    };

    let mut mons = parse_kscreen_monitors();
    if let Some(m) = mon_ovr
        && m < mons.len()
    {
        mons = vec![mons[m]];
    }

    let pads = wrap::get_pads(false, true);
    if pads_arg.is_none()
        && let Some(cp) = cfg.get("pads")
    {
        match cp {
            Value::Array(arr) if !arr.is_empty() => {
                pads_arg = Some(
                    arr.iter()
                        .map(|v| v.to_string().trim_matches('"').to_string())
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
            Value::String(s) if !s.is_empty() => pads_arg = Some(s.clone()),
            _ => {}
        }
    }
    let pad_sel: Vec<i32> = if let Some(ref pa) = pads_arg {
        let mut raw_sel: Vec<i32> = Vec::new();
        for tok in pa.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let Ok(v) = tok.parse::<i32>() else {
                println!("ERROR: Invalid --pads value: {pa}");
                return 1;
            };
            raw_sel.push(v);
        }
        if swap_pads && raw_sel.len() >= 2 {
            raw_sel.swap(0, 1);
        }
        let mut used: HashSet<i32> = raw_sel.iter().copied().filter(|&x| x >= 0).collect();
        let mut sel = Vec::with_capacity(players);
        for idx in 0..players {
            if let Some(&v) = raw_sel.get(idx) {
                sel.push(v);
            } else {
                let nxt = (0..pads.len() as i32).find(|k| !used.contains(k)).unwrap_or(-1);
                sel.push(nxt);
                if nxt >= 0 {
                    used.insert(nxt);
                }
            }
        }
        sel
    } else if swap_pads && players >= 2 {
        let mut v = vec![1, 0];
        v.extend((2..players).map(|x| x as i32));
        v
    } else {
        (0..players).map(|x| x as i32).collect()
    };

    let nn_p: Vec<i32> = pad_sel.iter().copied().take(players).filter(|&x| x >= 0).collect();
    let nn_set: HashSet<i32> = nn_p.iter().copied().collect();
    if nn_set.len() < nn_p.len() {
        println!(
            "  [WARN] Same controller assigned to multiple players: {:?}",
            &pad_sel[..players]
        );
    }
    if nn_p.iter().any(|&x| x as usize >= pads.len()) {
        println!(
            "  [WARN] Disconnected controller index selected: {:?}",
            &pad_sel[..players]
        );
    }

    let proton_path = if native {
        PathBuf::new()
    } else if let Some(p) = resolve_proton(&cfg) {
        p
    } else {
        println!(
            "ERROR: No valid Proton/Wine runner found. Configure one in Game Settings or Global Settings."
        );
        return 1;
    };

    let nb_cfg = {
        let s = cfg_str(&cfg, "net_backend").to_ascii_lowercase();
        if s.is_empty() { "auto".into() } else { s }
    };
    let (use_netns, net_backend) = if let Some(ovr) = netns_ovr {
        (ovr, if ovr { "netns" } else { "none" })
    } else if nb_cfg == "pasta" {
        if which("pasta").is_some() {
            (false, "pasta")
        } else {
            println!("  [WARN] net_backend=pasta requested but 'pasta' is not installed; falling back to netns flag.");
            let u = cfg_bool(&cfg, "netns", false);
            (u, if u { "netns" } else { "none" })
        }
    } else if nb_cfg == "none" {
        (false, "none")
    } else if nb_cfg == "netns" {
        (true, "netns")
    } else {
        let u = cfg_bool(&cfg, "netns", false);
        (u, if u { "netns" } else { "none" })
    };

    let g_disp = {
        let s = cfg_str(&cfg, "name");
        if s.is_empty() { slug.clone() } else { s }
    };
    let (srt_dirs, srt_prefix, srt_lbl) = if native {
        let sm = {
            let s = cfg_str(&cfg, "steam_runtime");
            if s.is_empty() { "auto".into() } else { s }
        };
        resolve_steam_runtime(&sm, &gameroot_s, &arch_lbl)
    } else {
        (vec![], vec![], "none".into())
    };
    let mode_lbl = if native {
        if srt_lbl != "none" {
            format!("Native ({arch_lbl}, SteamRT: {srt_lbl})")
        } else {
            format!("Native ({arch_lbl})")
        }
    } else {
        format!(
            "Proton: {}",
            proton_path
                .file_name()
                .map(|s| s.to_string_lossy())
                .unwrap_or_default()
        )
    };
    println!(
        "[split-run] {g_disp} | {players} player(s) | {mode_lbl} | Controllers: {}",
        pads.len()
    );
    warn_low_ram(players, native);

    let umu_bin = {
        let lutris_umu = home_dir().join(".local/share/lutris/runtime/umu/umu-run");
        if lutris_umu.exists() {
            lutris_umu.to_string_lossy().into_owned()
        } else {
            which("umu-run")
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "umu-run".into())
        }
    };
    let backdrop_bin = resolve_tool("split-backdrop");
    let wrap_prefix = self_subcmd("split-wrap", "wrap");
    let chord_prefix = self_subcmd("split-chord", "chord");

    let seed_pfx = cfg_str(&cfg, "seed_prefix");
    let shared_overlay = game_dir_cfg.join("overlay");
    let appid_val = cfg.get("steam_appid").and_then(|v| match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    });
    let gb_mode = {
        let s = cfg_str(&cfg, "goldberg_mode");
        if s.is_empty() { "none".into() } else { s }
    };

    let setup_res: Result<(Vec<LaunchSpec>, Vec<String>), String> = (|| {
        let mut cmds = Vec::new();
        let mut assigned_evs: Vec<String> = Vec::new();

        let rt_re = Regex::new(r#"require_tool_appid"[ \t]+"([0-9]+)"#).unwrap();
        for i in 0..players {
            let slot = i + 1;
            let _ = fs::remove_file(sdir.join(format!("gspid-{slug}-{slot}")));
            let pname = prof_names
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("Player{slot}"));
            let mut steamid = stable_steamid(&pname);
            let pad_i = pad_sel.get(i).copied().unwrap_or(i as i32);
            let (mut pad_sig, mut pad_ev) = (String::new(), String::new());
            if pad_i >= 0 && (pad_i as usize) < pads.len() {
                let pd = &pads[pad_i as usize];
                pad_sig = pd.sig.clone();
                pad_ev = pd.event.clone();
                if !pad_ev.is_empty() && !assigned_evs.contains(&pad_ev) {
                    assigned_evs.push(pad_ev.clone());
                }
                println!("  P{slot} ({pname}) <- {} / {:?} ({})", pd.event, pd.js, pd.name);
            } else {
                println!("  P{slot} ({pname}) <- unassigned");
            }

            let prof_dir = base.join("profiles").join(&pname);
            let windata = prof_dir.join("windata");
            let linux_home = prof_dir.join("linuxdata/home");
            let gse_dir = prof_dir.join("steam");
            let upperdir = prof_dir.join("gamesaves").join(slug);
            fs::create_dir_all(gse_dir.join("settings")).map_err(|e| e.to_string())?;
            fs::create_dir_all(&upperdir).map_err(|e| e.to_string())?;

            let gse_ini = gse_dir.join("settings/configs.user.ini");
            let lin_ini = linux_home.join(".local/share/GSE Saves/settings/configs.user.ini");
            let win_ini = windata.join("AppData/Roaming/GSE Saves/settings/configs.user.ini");
            if let Some(ex) = read_existing_steamid(&[gse_ini.clone(), win_ini.clone(), lin_ini.clone()])
            {
                steamid = ex;
            }
            sync_user_ini(&gse_ini, &pname, steamid)?;

            let p_ovl = game_dir_cfg.join(format!("overlay_p{slot}"));
            check_emu_username_mismatch(&p_ovl, &pname, slot, slug);

            let mut pfx = PathBuf::new();
            if native {
                for sub in [
                    ".local/share/GSE Saves/settings",
                    ".local/state",
                    ".config",
                    ".cache",
                    ".steam/sdk32",
                    ".steam/sdk64",
                ] {
                    fs::create_dir_all(linux_home.join(sub)).map_err(|e| e.to_string())?;
                }
                sync_user_ini(&lin_ini, &pname, steamid)?;
            } else {
                for sub in [
                    "AppData/Local/Temp",
                    "AppData/LocalLow",
                    "AppData/Roaming/GSE Saves/settings",
                    "Documents",
                    "Saved Games",
                    "Desktop",
                ] {
                    fs::create_dir_all(windata.join(sub)).map_err(|e| e.to_string())?;
                }
                sync_user_ini(&win_ini, &pname, steamid)?;
                pfx = base.join("prefixes").join(slug).join(format!("p{slot}"));
                if !pfx.is_dir() {
                    if let Some(par) = pfx.parent() {
                        fs::create_dir_all(par).map_err(|e| e.to_string())?;
                    }
                    let create_res: Result<(), String> = (|| {
                        if !seed_pfx.is_empty() && Path::new(&seed_pfx).is_dir() {
                            println!("  P{slot} cloning prefix ({seed_pfx})...");
                            let st = Command::new("cp")
                                .args(["-a", "--reflink=auto", &seed_pfx])
                                .arg(&pfx)
                                .status()
                                .map_err(|e| e.to_string())?;
                            if !st.success() {
                                return Err(format!("cp -a failed for P{slot}"));
                            }
                            let _ = fs::remove_file(pfx.join("pfx.lock"));
                        } else {
                            println!("  P{slot} creating fresh prefix...");
                            let mut e_init = base_env.clone();
                            e_init.insert("WINEPREFIX".into(), pfx.to_string_lossy().into_owned());
                            e_init.insert(
                                "PROTONPATH".into(),
                                proton_path.to_string_lossy().into_owned(),
                            );
                            e_init.insert("PROTON_VERB".into(), "run".into());
                            e_init.insert("GAMEID".into(), "umu-default".into());
                            if cfg_bool(&cfg, "wow64", true) {
                                e_init.insert("PROTON_USE_WOW64".into(), "1".into());
                            }
                            let wb = Command::new(&umu_bin)
                                .args(["wineboot", "-u"])
                                .env_clear()
                                .envs(&e_init)
                                .stdout(Stdio::null())
                                .stderr(Stdio::piped())
                                .output()
                                .map_err(|e| e.to_string())?;
                            if !wb.status.success() {
                                eprintln!(
                                    "  [WARN] P{slot} wineboot exit={:?}: {}",
                                    wb.status.code(),
                                    String::from_utf8_lossy(&wb.stderr).trim()
                                );
                                if !pfx.join("drive_c").is_dir() {
                                    return Err(format!("P{slot} prefix drive_c was not created"));
                                }
                            }
                        }
                        Ok(())
                    })();
                    if let Err(e) = create_res {
                        let _ = fs::remove_dir_all(&pfx);
                        return Err(e);
                    }
                }
                let su_dir = pfx.join("drive_c/users/steamuser");
                if fs::symlink_metadata(&su_dir)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                {
                    let _ = fs::remove_file(&su_dir);
                }
                if pfx.join("drive_c/users").is_dir() && !su_dir.is_dir() {
                    fs::create_dir_all(&su_dir).map_err(|e| e.to_string())?;
                }
                let tm_path = proton_path.join("toolmanifest.vdf");
                if i == 0
                    && use_netns
                    && tm_path.is_file()
                    && let Ok(tm_txt) = fs::read_to_string(&tm_path)
                    && let Some(caps) = rt_re.captures(&tm_txt)
                {
                    let rt_dir = match &caps[1] {
                        "1391110" => Some("steamrt2"),
                        "1628350" => Some("steamrt3"),
                        "4183110" => Some("steamrt4"),
                        _ => None,
                    };
                    if let Some(rtd) = rt_dir {
                        let rt_root = home_dir().join(".local/share/umu").join(rtd);
                        let rt_ok = rt_root.join("mtree.txt.gz").is_file()
                            && (rtd != "steamrt4"
                                || fs::read_dir(&rt_root)
                                    .map(|mut rd| {
                                        rd.any(|e| {
                                            e.ok().is_some_and(|en| {
                                                en.file_name()
                                                    .to_string_lossy()
                                                    .starts_with("steamrt4_platform_")
                                            })
                                        })
                                    })
                                    .unwrap_or(false));
                        if !rt_ok {
                            println!("  [split-run] {rtd} runtime missing, initializing before netns...");
                            let mut e_rt = base_env.clone();
                            e_rt.insert("WINEPREFIX".into(), pfx.to_string_lossy().into_owned());
                            e_rt.insert(
                                "PROTONPATH".into(),
                                proton_path.to_string_lossy().into_owned(),
                            );
                            e_rt.insert("PROTON_VERB".into(), "run".into());
                            e_rt.insert("GAMEID".into(), "umu-default".into());
                            if cfg_bool(&cfg, "wow64", true) {
                                e_rt.insert("PROTON_USE_WOW64".into(), "1".into());
                            }
                            let _ = Command::new(&umu_bin)
                                .args(["wineboot", "-u"])
                                .env_clear()
                                .envs(&e_rt)
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                        }
                    }
                }
            }

            let abs_gr = realpath_lenient(&gameroot);
            let is_sys_dir = matches!(
                abs_gr.to_string_lossy().as_ref(),
                "/" | "/bin" | "/sbin" | "/usr" | "/usr/bin" | "/usr/sbin" | "/usr/local/bin" | "/opt"
            );
            let no_ovl = cfg_bool(&cfg, "no_overlay", false) || is_sys_dir;
            let (mnt, exe_mnt, cwd_mnt) = if no_ovl {
                let cwd = if native && is_sys_dir {
                    linux_home.clone()
                } else {
                    gameroot.clone()
                };
                (PathBuf::new(), exe_orig.clone(), cwd)
            } else {
                let mnt = base.join("tmp").join(slug).join(format!("game-{i}"));
                let wrk = base.join("tmp").join(slug).join(format!("work-{i}"));
                if is_mount(&mnt) {
                    return Err(format!("{} is already mounted! Run split-stop first.", mnt.display()));
                }
                fs::create_dir_all(&mnt).map_err(|e| e.to_string())?;
                fs::create_dir_all(&wrk).map_err(|e| e.to_string())?;
                let lowers: Vec<PathBuf> = [p_ovl.clone(), shared_overlay.clone(), gameroot.clone()]
                    .into_iter()
                    .filter(|d| d.is_dir())
                    .collect();
                let ovl_ldir = sdir.join("ovl-links").join(format!("{slug}-{i}"));
                let mut lower_args = Vec::new();
                for (k, d) in lowers.iter().enumerate() {
                    lower_args.push(safe_ovl_arg(d, &ovl_ldir, &format!("L{k}"))?);
                }
                let up_arg = safe_ovl_arg(&upperdir, &ovl_ldir, "U")?;
                let wk_arg = safe_ovl_arg(&wrk, &ovl_ldir, "W")?;
                let ovl_out = Command::new("fuse-overlayfs")
                    .args([
                        "-o",
                        &format!("lowerdir={}", lower_args.join(":")),
                        "-o",
                        &format!("upperdir={up_arg}"),
                        "-o",
                        &format!("workdir={wk_arg}"),
                    ])
                    .arg(&mnt)
                    .output()
                    .map_err(|e| e.to_string())?;
                if !ovl_out.status.success() {
                    let stderr_s = String::from_utf8_lossy(&ovl_out.stderr).trim().to_string();
                    let has_colon = lowers
                        .iter()
                        .chain([&upperdir, &wrk])
                        .any(|d| realpath_lenient(d).to_string_lossy().contains(':'));
                    if has_colon {
                        return Err(format!(
                            "fuse-overlayfs failed on a path containing ':' (older fuse-overlayfs splits realpath on ':'). Upgrade fuse-overlayfs (>= 1.18 recommended), rename the directory, or set no_overlay=true. stderr: {stderr_s}"
                        ));
                    }
                    return Err(format!(
                        "fuse-overlayfs mount failed (rc={:?}): {stderr_s}",
                        ovl_out.status.code()
                    ));
                }
                let em = mnt.join(&rel_exe);
                let cm = em.parent().unwrap_or(&mnt).to_path_buf();
                (mnt, em, cm)
            };

            let (iw, ih, ow, oh, stretch) =
                compute_inst_res(&cfg, &mons, i, players, vertical_2p, force_split);
            let extra_args = fmt_args(cfg.get("args"), iw, ih, ow, oh, slot, &pname, players);

            let mut env_d: Map<String, Value> = cfg
                .get("env")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            env_d.insert("SPLIT_SESSION".into(), Value::String("1".into()));
            env_d.insert("SPLIT_GAME".into(), Value::String(slug.clone()));
            if !native {
                env_d.insert("WINEPREFIX".into(), Value::String(pfx.to_string_lossy().into_owned()));
                env_d.insert(
                    "PROTONPATH".into(),
                    Value::String(proton_path.to_string_lossy().into_owned()),
                );
                let verb = {
                    let s = cfg_str(&cfg, "proton_verb");
                    if s.is_empty() {
                        "waitforexitandrun".into()
                    } else {
                        s
                    }
                };
                env_d.insert("PROTON_VERB".into(), Value::String(verb));
                if !env_d.contains_key("GAMEID") {
                    let gid = {
                        let u = cfg_str(&cfg, "umu_gameid");
                        if !u.is_empty() {
                            u
                        } else if let Some(aid) = appid_val {
                            format!("umu-{aid}")
                        } else {
                            "umu-default".into()
                        }
                    };
                    env_d.insert("GAMEID".into(), Value::String(gid));
                }
                if use_netns {
                    env_d.insert("UMU_RUNTIME_UPDATE".into(), Value::String("0".into()));
                    env_d
                        .entry("UMU_HTTP_TIMEOUT")
                        .or_insert_with(|| Value::String("1".into()));
                    env_d
                        .entry("UMU_HTTP_RETRIES")
                        .or_insert_with(|| Value::String("0".into()));
                }
                if cfg_bool(&cfg, "wow64", true) {
                    env_d.insert("PROTON_USE_WOW64".into(), Value::String("1".into()));
                }
            }

            let gb_root = resolve_goldberg_root();
            let mut gb_win = {
                let s = cfg_str(&cfg, "goldberg_win_dir");
                if !s.is_empty() {
                    PathBuf::from(s)
                } else {
                    gb_root.join("steamclient_experimental")
                }
            };
            if !gb_win.is_dir() {
                gb_win = gb_root.join("steamclient_experimental");
            }
            let mut gb_lin = {
                let s = cfg_str(&cfg, "goldberg_linux_dir");
                if !s.is_empty() {
                    PathBuf::from(s)
                } else {
                    gb_root.join("releaselinux/regular")
                }
            };
            if !gb_lin.is_dir() {
                gb_lin = gb_root.join("releaselinux/regular");
            }

            let mut gse_app = PathBuf::new();
            let mut sc_ld_dir = PathBuf::new();
            let mut coldclient_fp = String::new();
            let mut launch_exe = exe_mnt.clone();
            let mut launch_args = extra_args.clone();

            if matches!(gb_mode.as_str(), "dll" | "steamclient") {
                env_d.insert(
                    "GseSavePath".into(),
                    Value::String(if native {
                        gse_dir.to_string_lossy().into_owned()
                    } else {
                        to_win_path(&gse_dir)
                    }),
                );
                env_d.insert("SteamAppUser".into(), Value::String(pname.clone()));
                env_d.insert("SteamUser".into(), Value::String(pname.clone()));
                if let Some(aid) = appid_val {
                    let s = aid.to_string();
                    env_d.insert("SteamAppId".into(), Value::String(s.clone()));
                    env_d.insert("SteamGameId".into(), Value::String(s.clone()));
                    env_d.insert("SteamOverlayGameId".into(), Value::String(s));
                }
                if gb_mode == "steamclient" {
                    gse_app = {
                        let s = cfg_str(&cfg, "gse_app_path");
                        if !s.is_empty() {
                            PathBuf::from(s)
                        } else {
                            game_dir_cfg.join("goldberg_data")
                        }
                    };
                    if native {
                        if gse_app.is_dir() {
                            let ga = gse_app.to_string_lossy().into_owned();
                            env_d.insert("GseAppPath".into(), Value::String(ga.clone()));
                            env_d.insert("SteamPath".into(), Value::String(ga));
                        }
                        env_d.insert("SteamClientLaunch".into(), Value::String("1".into()));
                        env_d.insert("SteamEnv".into(), Value::String("1".into()));
                        sc_ld_dir = game_dir_cfg.join("goldberg_steamclient").join(&arch_lbl);
                    } else {
                        env_d.insert("PROTON_DISABLE_LSTEAMCLIENT".into(), Value::String("1".into()));
                        for sk in ["UMU_USE_STEAM", "SteamClientLaunch", "SteamEnv"] {
                            env_d.remove(sk);
                        }
                        if gse_app.is_dir() {
                            env_d.insert("GseAppPath".into(), Value::String(to_win_path(&gse_app)));
                        }
                        let loader_cands: &[&str] = if exe_is_64 {
                            &["steamclient_loader_x64.exe"]
                        } else {
                            &["steamclient_loader_x32.exe", "steamclient_loader_x86.exe"]
                        };
                        if let Some(loader_nm) =
                            loader_cands.iter().copied().find(|nm| gb_win.join(nm).is_file())
                        {
                            let cc_fp = sdir.join(format!("coldclient-{slug}-{slot}.ini"));
                            let ov_stub = if cfg_bool(&cfg, "coldclient_overlay_stub", false) {
                                "1"
                            } else {
                                "0"
                            };
                            let cc_lines = [
                                "[SteamClient]".to_string(),
                                format!("Exe={}", to_win_path(&exe_mnt)),
                                format!("ExeRunDir={}", to_win_path(&cwd_mnt)),
                                format!("ExeCommandLine={}", win_cmdline_quote(&extra_args)),
                                format!("AppId={}", appid_val.unwrap_or(480)),
                                "SteamClientDll=C:\\Program Files (x86)\\Steam\\steamclient.dll".into(),
                                "SteamClient64Dll=C:\\Program Files (x86)\\Steam\\steamclient64.dll".into(),
                                "[Injection]".into(),
                                "ForceInjectSteamClient=0".into(),
                                format!("ForceInjectGameOverlayRenderer={ov_stub}"),
                                "IgnoreInjectionError=1".into(),
                                "IgnoreLoaderArchDifference=0".into(),
                                "[Persistence]".into(),
                                "Mode=0".into(),
                            ];
                            let mut txt = cc_lines.join("\n");
                            txt.push('\n');
                            write_atomic(&cc_fp, txt.as_bytes(), 0o600)
                                .map_err(|e| e.to_string())?;
                            coldclient_fp = cc_fp.to_string_lossy().into_owned();
                            launch_exe = pfx
                                .join("drive_c/Program Files (x86)/Steam")
                                .join(loader_nm);
                            launch_args = Vec::new();
                        }
                    }
                }
            }

            let mut h_ro: Vec<String> = cfg
                .get("host_ro_binds")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let mut h_rw: Vec<String> = cfg
                .get("host_binds")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default();

            let is_appimage = launch_exe
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".appimage");
            if native {
                let real_h = realpath_lenient(&home_dir());
                let exe_abs = realpath_lenient(&exe_orig);
                if no_ovl && exe_abs.starts_with(&real_h) && abs_gr != real_h {
                    if cfg_bool(&cfg, "rw_gameroot", false) {
                        if !h_rw.contains(&gameroot_s) {
                            h_rw.push(gameroot_s.clone());
                        }
                    } else if !h_ro.contains(&gameroot_s) {
                        h_ro.push(gameroot_s.clone());
                    }
                }
                if !sc_ld_dir.as_os_str().is_empty() && sc_ld_dir.is_dir() {
                    let s = sc_ld_dir.to_string_lossy().into_owned();
                    if !h_ro.contains(&s) {
                        h_ro.push(s);
                    }
                }
                if !srt_prefix.is_empty() && !is_appimage {
                    for sd in &srt_dirs {
                        if !h_rw.contains(sd) {
                            h_rw.push(sd.clone());
                        }
                    }
                    let mut pv_rw = Vec::new();
                    let mut rw_cands = Vec::new();
                    if !mnt.as_os_str().is_empty() {
                        rw_cands.push(mnt.to_string_lossy().into_owned());
                    }
                    if gb_mode != "none" {
                        rw_cands.push(gse_dir.to_string_lossy().into_owned());
                    }
                    for x in &h_rw {
                        if !srt_dirs.contains(x) {
                            rw_cands.push(x.clone());
                        }
                    }
                    for cp in rw_cands {
                        if !cp.is_empty() && Path::new(&cp).is_dir() {
                            if cp.contains(':') {
                                eprintln!(
                                    "[split-run] WARN: Skipping path containing ':' from PRESSURE_VESSEL_FILESYSTEMS_RW: {cp}"
                                );
                            } else {
                                pv_rw.push(cp);
                            }
                        }
                    }
                    if !pv_rw.is_empty() {
                        let mut prev: Vec<String> = env_d
                            .get("PRESSURE_VESSEL_FILESYSTEMS_RW")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .split(':')
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned)
                            .collect();
                        for p in pv_rw {
                            if !prev.contains(&p) {
                                prev.push(p);
                            }
                        }
                        env_d.insert(
                            "PRESSURE_VESSEL_FILESYSTEMS_RW".into(),
                            Value::String(prev.join(":")),
                        );
                    }
                    let mut pv_ro = Vec::new();
                    for cp in &h_ro {
                        if !cp.is_empty() && !srt_dirs.contains(cp) && Path::new(cp).exists() {
                            if cp.contains(':') {
                                eprintln!(
                                    "[split-run] WARN: Skipping path containing ':' from PRESSURE_VESSEL_FILESYSTEMS_RO: {cp}"
                                );
                            } else {
                                pv_ro.push(cp.clone());
                            }
                        }
                    }
                    if !pv_ro.is_empty() {
                        let mut prev: Vec<String> = env_d
                            .get("PRESSURE_VESSEL_FILESYSTEMS_RO")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .split(':')
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned)
                            .collect();
                        for p in pv_ro {
                            if !prev.contains(&p) {
                                prev.push(p);
                            }
                        }
                        env_d.insert(
                            "PRESSURE_VESSEL_FILESYSTEMS_RO".into(),
                            Value::String(prev.join(":")),
                        );
                    }
                }
            }

            if let Some(sinks) = cfg.get("audio_sinks").and_then(Value::as_array)
                && let Some(spec) = sinks.get(i).and_then(Value::as_str)
            {
                let spec = spec.trim();
                if !spec.is_empty() {
                    let master = cfg_str(&cfg, "audio_master");
                    if let Ok(snk) = audio::create_split_sink(slug, slot as u32, spec, master.trim())
                        && !snk.is_empty()
                    {
                        env_d.insert("PULSE_SINK".into(), Value::String(snk.clone()));
                        env_d.insert("PIPEWIRE_NODE".into(), Value::String(snk.clone()));
                        println!("  P{slot} audio -> {snk}");
                    }
                }
            }

            let hpath = base.join("handlers").join(format!("{slug}.json"));
            if !no_ovl && hpath.is_file() {
                let hctx = json!({
                    "slug": slug,
                    "slot": slot,
                    "player": pname,
                    "steamid": steamid,
                    "iw": iw,
                    "ih": ih,
                    "ow": ow,
                    "oh": oh,
                    "upperdir": upperdir.to_string_lossy(),
                    "windata": windata.to_string_lossy(),
                    "linux_home": linux_home.to_string_lossy(),
                });
                let hctx_fp = sdir.join(format!("handler-ctx-{slug}-{slot}.json"));
                write_atomic(&hctx_fp, hctx.to_string().as_bytes(), 0o600)
                    .map_err(|e| e.to_string())?;
                if let Some(hctx_map) = hctx.as_object() {
                    crate::handler::apply_handler(
                        &hpath,
                        Path::new(&gameroot),
                        hctx_map,
                        "pre",
                        cfg_bool(&cfg, "allow_handler_hooks", false),
                    )
                    .map_err(|e| format!("split-handler pre failed for P{slot}: {e}"))?;
                }
            }

            let slot_kbd = cfg
                .get("player_kbd_events")
                .and_then(Value::as_array)
                .and_then(|a| a.get(i))
                .and_then(Value::as_array)
                .or_else(|| cfg.get("kbd_events").and_then(Value::as_array))
                .map(|a| {
                    a.iter()
                        .filter_map(|v| match v {
                            Value::String(s) => Some(s.clone()),
                            Value::Null => None,
                            other => Some(other.to_string()),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let slot_mou = cfg
                .get("player_mouse_events")
                .and_then(Value::as_array)
                .and_then(|a| a.get(i))
                .and_then(Value::as_array)
                .or_else(|| cfg.get("mouse_events").and_then(Value::as_array))
                .map(|a| {
                    a.iter()
                        .filter_map(|v| match v {
                            Value::String(s) => Some(s.clone()),
                            Value::Null => None,
                            other => Some(other.to_string()),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            let mut inst_map = Map::new();
            inst_map.insert("slot".into(), Value::from(slot));
            inst_map.insert("pad_idx".into(), Value::from(pad_i));
            inst_map.insert("pad_sig".into(), Value::from(pad_sig));
            inst_map.insert("pad_event".into(), Value::from(pad_ev));
            inst_map.insert("use_gamescope".into(), Value::from(use_gs));
            inst_map.insert("native".into(), Value::from(native));
            inst_map.insert("arch".into(), Value::from(arch_lbl.as_str()));
            inst_map.insert("iw".into(), Value::from(iw));
            inst_map.insert("ih".into(), Value::from(ih));
            inst_map.insert("ow".into(), Value::from(ow));
            inst_map.insert("oh".into(), Value::from(oh));
            inst_map.insert("stretch".into(), Value::from(stretch));
            inst_map.insert("scaler".into(), Value::from(cfg_str(&cfg, "scaler")));
            inst_map.insert("grab_cursor".into(), Value::from(cfg_bool(&cfg, "grab_cursor", false)));
            inst_map.insert("sony_xinput".into(), Value::from(cfg_bool(&cfg, "sony_xinput", true)));
            inst_map.insert(
                "hidraw".into(),
                cfg.get("hidraw")
                    .cloned()
                    .unwrap_or_else(|| Value::String("auto".into())),
            );
            inst_map.insert(
                "allow_steam_input".into(),
                Value::from(cfg_bool(&cfg, "allow_steam_input", false)),
            );
            inst_map.insert("isolate_tmp".into(), Value::from(cfg_bool(&cfg, "isolate_tmp", false)));
            inst_map.insert(
                "isolate_dbus".into(),
                Value::from(iso_dbus_ovr.unwrap_or_else(|| cfg_bool(&cfg, "isolate_dbus", false))),
            );
            inst_map.insert(
                "expose_wayland".into(),
                Value::from(exp_wl_ovr.unwrap_or_else(|| cfg_bool(&cfg, "expose_wayland", false))),
            );
            inst_map.insert(
                "isolate_dev".into(),
                Value::from(iso_dev_ovr.unwrap_or_else(|| cfg_bool(&cfg, "isolate_dev", false))),
            );
            inst_map.insert("fps_limit".into(), Value::from(cfg_i64(&cfg, "fps_limit", 60)));
            inst_map.insert("vkbasalt".into(), Value::from(cfg_bool(&cfg, "vkbasalt", true)));
            inst_map.insert("mangohud_af".into(), Value::from(cfg_i64(&cfg, "mangohud_af", 16)));
            inst_map.insert("prefix".into(), Value::from(pfx.to_string_lossy().into_owned()));
            inst_map.insert("windata".into(), Value::from(windata.to_string_lossy().into_owned()));
            inst_map.insert("linux_home".into(), Value::from(linux_home.to_string_lossy().into_owned()));
            inst_map.insert("mount_dir".into(), Value::from(mnt.to_string_lossy().into_owned()));
            inst_map.insert("cwd".into(), Value::from(cwd_mnt.to_string_lossy().into_owned()));
            inst_map.insert("gse_dir".into(), Value::from(gse_dir.to_string_lossy().into_owned()));
            inst_map.insert(
                "gse_app".into(),
                Value::from(if gb_mode == "steamclient" && gse_app.is_dir() {
                    gse_app.to_string_lossy().into_owned()
                } else {
                    String::new()
                }),
            );
            inst_map.insert(
                "steamclient_ld_dir".into(),
                Value::from(sc_ld_dir.to_string_lossy().into_owned()),
            );
            inst_map.insert("host_ro_binds".into(), Value::from(h_ro));
            inst_map.insert("host_binds".into(), Value::from(h_rw));
            inst_map.insert("goldberg_mode".into(), Value::from(gb_mode.as_str()));
            inst_map.insert("netns".into(), Value::from(use_netns));
            inst_map.insert("net_backend".into(), Value::from(net_backend));
            inst_map.insert("kbd_events".into(), Value::from(slot_kbd));
            inst_map.insert("mouse_events".into(), Value::from(slot_mou));
            inst_map.insert(
                "goldberg_win_dir".into(),
                Value::from(gb_win.to_string_lossy().into_owned()),
            );
            inst_map.insert(
                "goldberg_linux_dir".into(),
                Value::from(gb_lin.to_string_lossy().into_owned()),
            );
            inst_map.insert("coldclient_ini".into(), Value::from(coldclient_fp));
            inst_map.insert("env".into(), Value::Object(env_d));
            let inst_cfg = Value::Object(inst_map);
            write_atomic(
                &sdir.join(format!("inst-{slug}-{slot}.json")),
                inst_cfg.to_string().as_bytes(),
                0o600,
            )
            .map_err(|e| e.to_string())?;

            let mut child_env = base_env.clone();
            child_env.insert("SPLIT_GAME".into(), slug.clone());
            let mut base_cmd: Vec<String> = wrap_prefix.clone();
            base_cmd.push(slot.to_string());
            if native {
                if !srt_prefix.is_empty() && !is_appimage {
                    base_cmd.extend(srt_prefix.iter().cloned());
                }
            } else {
                base_cmd.push(umu_bin.clone());
            }
            base_cmd.push(launch_exe.to_string_lossy().into_owned());
            base_cmd.extend(launch_args);

            let mut res_pref = Vec::new();
            let ncpu = thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(0);
            if cfg_str(&cfg, "cpu_affinity") == "auto"
                && ncpu >= players * 2
                && which("taskset").is_some()
            {
                let chunk = ncpu / players;
                let c0 = i * chunk;
                let c1 = if i == players - 1 {
                    ncpu - 1
                } else {
                    c0 + chunk - 1
                };
                res_pref.extend(["taskset".into(), "-c".into(), format!("{c0}-{c1}")]);
            }
            if let Some(nice_v) = cfg.get("nice").and_then(Value::as_i64)
                && (1..=19).contains(&nice_v)
                && which("nice").is_some()
            {
                res_pref.extend(["nice".into(), "-n".into(), nice_v.to_string()]);
            }
            res_pref.extend(base_cmd);

            cmds.push(LaunchSpec {
                slot,
                cwd: cwd_mnt,
                env: child_env,
                cmd: res_pref,
            });
        }
        Ok((cmds, assigned_evs))
    })();

    let (cmds_to_launch, assigned_pad_evs) = match setup_res {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("ERROR: {e}");
            let _ = stop::stop_game(Some(slug), true);
            return 1;
        }
    };

    let pause_sec = cfg
        .get("pause_between_starts")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0)
        .max(0.0);
    let wfw = cfg_i64(&cfg, "wait_for_window_sec", 0).clamp(0, 60) as u64;

    let mut launched: Vec<(usize, Child)> = Vec::new();
    for (idx, spec) in cmds_to_launch.iter().enumerate() {
        let log_fp = sdir.join(format!("{slug}.p{}.log", spec.slot));
        let Ok(logf) = File::create(&log_fp) else {
            eprintln!("ERROR: Cannot create log {}", log_fp.display());
            let _ = stop::stop_game(Some(slug), true);
            return 1;
        };
        let Ok(logf_err) = logf.try_clone() else {
            let _ = stop::stop_game(Some(slug), true);
            return 1;
        };
        let mut cmd = Command::new(&spec.cmd[0]);
        cmd.args(&spec.cmd[1..])
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(&spec.env)
            .stdin(Stdio::null())
            .stdout(Stdio::from(logf))
            .stderr(Stdio::from(logf_err));
        let Ok(child) = spawn_detached(&mut cmd) else {
            eprintln!("ERROR: Failed to spawn {}", spec.cmd[0]);
            let _ = stop::stop_game(Some(slug), true);
            return 1;
        };
        launched.push((spec.slot, child));
        if idx + 1 < cmds_to_launch.len() {
            if use_gs && wfw > 0 {
                let gf_w = sdir.join(format!("gspid-{slug}-{}", spec.slot));
                let dl = Instant::now() + Duration::from_secs(wfw);
                while Instant::now() < dl && !gf_w.is_file() {
                    if let Some((_, ch)) = launched.last_mut()
                        && ch.try_wait().ok().flatten().is_some()
                    {
                        break;
                    }
                    thread::sleep(Duration::from_millis(150));
                }
            }
            if pause_sec > 0.0 {
                thread::sleep(Duration::from_secs_f64(pause_sec));
            }
        }
    }

    let mut gs_pids: Vec<String> = Vec::new();
    if use_gs {
        let dl = Instant::now() + Duration::from_secs(25);
        while Instant::now() < dl {
            let mut cur_pids = Vec::new();
            for (slot, _) in &launched {
                let gf = sdir.join(format!("gspid-{slug}-{slot}"));
                if let Ok(txt) = fs::read_to_string(&gf) {
                    let v = txt.trim();
                    if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                        cur_pids.push(v.to_string());
                    }
                }
            }
            if !cur_pids.is_empty() {
                gs_pids = cur_pids;
            }
            if gs_pids.len() == launched.len() {
                break;
            }
            if launched
                .iter_mut()
                .any(|(_, ch)| ch.try_wait().ok().flatten().is_some())
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    if use_gs && gs_pids.is_empty() {
        println!(
            "  [WARN] Could not detect gamescope PID; skipped split-tile to avoid affecting other windows."
        );
    } else {
        let mut targs = vec![
            "--players".to_string(),
            players.to_string(),
            if vertical_2p {
                "--vertical"
            } else {
                "--horizontal"
            }
            .into(),
        ];
        if force_split {
            targs.push("--split".into());
        }
        let lm = cfg_str(&cfg, "layout_mode").to_ascii_lowercase();
        if matches!(lm.as_str(), "3x1" | "1x3") {
            targs.extend(["--layout-mode".into(), lm]);
        }
        let t_div = cfg_i64(&cfg, "divider_px", 0);
        if t_div > 0 {
            targs.extend(["--divider".into(), t_div.min(16).to_string()]);
        }
        if let Some(pms) = cfg.get("player_monitors").and_then(Value::as_array) {
            let nums: Vec<String> = pms
                .iter()
                .filter_map(Value::as_i64)
                .map(|v| v.to_string())
                .collect();
            if !nums.is_empty() {
                targs.extend(["--player-monitors".into(), nums.join(",")]);
            }
        }
        if cfg_bool(&cfg, "hide_panels", false) {
            targs.push("--hide-panels".into());
        }
        let wm_eff = if !wm_ovr.is_empty() {
            wm_ovr
        } else {
            cfg_str(&cfg, "wm_backend").to_ascii_lowercase()
        };
        if matches!(wm_eff.as_str(), "kwin" | "hyprland" | "niri") {
            targs.extend(["--wm".into(), wm_eff]);
        }
        if let Some(m) = mon_ovr {
            targs.extend(["--monitor".into(), m.to_string()]);
        }
        if use_gs && !gs_pids.is_empty() {
            targs.extend(["--pids".into(), gs_pids.join(",")]);
        }
        if !use_gs {
            let stem = Path::new(&exe_name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !stem.is_empty() {
                targs.extend(["--match".into(), stem.clone()]);
            }
            let exe_low = exe_name.to_ascii_lowercase();
            if exe_low != stem {
                targs.extend(["--match".into(), exe_low]);
            }
        }
        let _ = tile::cli_main(&targs);
    }

    drop(flock_guard);

    let b_div = cfg_i64(&cfg, "divider_px", 0);
    if (cfg_bool(&cfg, "black_backdrop", false) || b_div > 0) && use_gs && backdrop_bin.is_file() {
        let mut bcmd = Command::new(&backdrop_bin);
        bcmd.args([
            slug.as_str(),
            &sid,
            "--players",
            &players.to_string(),
            if vertical_2p {
                "--vertical"
            } else {
                "--horizontal"
            },
        ]);
        if b_div > 0 {
            bcmd.args(["--divider", &b_div.min(16).to_string()]);
        }
        let bc = if !border_col_ovr.is_empty() {
            border_col_ovr
        } else {
            let s = cfg_str(&cfg, "border_color");
            if s.is_empty() { "#000000".into() } else { s }
        };
        if valid_hex_color(&bc) {
            bcmd.args(["--color", &bc]);
        }
        let blm = cfg_str(&cfg, "layout_mode").to_ascii_lowercase();
        if matches!(blm.as_str(), "3x1" | "1x3") {
            bcmd.args(["--layout-mode", &blm]);
        }
        bcmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = spawn_detached(&mut bcmd);
    }

    let gptk_raw = cfg_str(&cfg, "gptokeyb_profile");
    let gptk_p = if let Some(rest) = gptk_raw.trim().strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(gptk_raw.trim())
    };
    if !gptk_raw.trim().is_empty() && gptk_p.is_file() && which("gptokeyb").is_some() {
        let mut g_env = base_env.clone();
        g_env.insert("SPLIT_SESSION".into(), "1".into());
        g_env.insert("SPLIT_GAME".into(), slug.clone());
        let mut gcmd = Command::new("gptokeyb");
        gcmd.arg("-c")
            .arg(&gptk_p)
            .env_clear()
            .envs(&g_env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = spawn_detached(&mut gcmd);
    }

    if cfg_bool(&cfg, "exit_chord", true) && !assigned_pad_evs.is_empty() {
        let cs = cfg
            .get("exit_chord_sec")
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            })
            .unwrap_or(2.0);
        let mut ch_cmd = Command::new(&chord_prefix[0]);
        ch_cmd
            .args(&chord_prefix[1..])
            .args([slug.as_str(), &sid, &cs.to_string()])
            .args(&assigned_pad_evs)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = spawn_detached(&mut ch_cmd);
    }

    if wait_mode {
        TERM_REQUESTED.store(false, Ordering::SeqCst);
        let sa = SigAction::new(
            SigHandler::Handler(handle_wait_sig),
            SaFlags::empty(),
            SigSet::empty(),
        );
        // SAFETY: handle_wait_sig only performs an atomic store (async-signal-safe).
        unsafe {
            let _ = sigaction(Signal::SIGTERM, &sa);
            let _ = sigaction(Signal::SIGINT, &sa);
        }
        println!(
            "[split-run] Running (wait mode). (Logs: {}/{slug}.*.log)",
            sdir.display()
        );
        run_reaper(slug, &exe_name, &sid, use_gs, native, players, gs_pids.len());
    } else {
        let run_prefix = self_subcmd("split-run", "run");
        let rlog_fp = sdir.join(format!("{slug}.reaper.log"));
        if let Ok(rf) = File::create(&rlog_fp)
            && let Ok(rf_err) = rf.try_clone()
        {
            let mut rcmd = Command::new(&run_prefix[0]);
            rcmd.args(&run_prefix[1..])
                .args([
                    "--reaper",
                    slug.as_str(),
                    &exe_name,
                    &sid,
                    if use_gs { "1" } else { "0" },
                    if native { "1" } else { "0" },
                    &players.to_string(),
                    &gs_pids.len().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::from(rf))
                .stderr(Stdio::from(rf_err));
            let _ = spawn_detached(&mut rcmd);
        }
        println!(
            "[split-run] Ready! KWin, mounts, and processes will clean up automatically on exit. (Logs: {}/{slug}.*.log)",
            sdir.display()
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn steamid_and_ini_sync_preserve_existing() {
        assert_eq!(stable_steamid("Player1"), 76561197960287931);
        assert_eq!(stable_steamid("Player4"), 76561197960287934);
        assert!(stable_steamid("Alice") >= 76561197960288000);

        let dir = tempdir().unwrap();
        let ini = dir.path().join("configs.user.ini");
        sync_user_ini(&ini, "Player1", 76561197960287931).unwrap();
        let txt1 = fs::read_to_string(&ini).unwrap();
        assert!(txt1.contains("account_name=Player1"));
        assert!(txt1.contains("account_steamid=76561197960287931"));

        // Overwrite with custom valid steamid, verify sync keeps it when name changes
        fs::write(
            &ini,
            "[user::general]\naccount_name=Old\naccount_steamid=76561198123456789\n",
        )
        .unwrap();
        sync_user_ini(&ini, "NewName", 76561197960287931).unwrap();
        let txt2 = fs::read_to_string(&ini).unwrap();
        assert!(txt2.contains("account_name=NewName"));
        assert!(txt2.contains("account_steamid=76561198123456789"));
    }

    #[test]
    fn inst_res_calculations() {
        let mut cfg = Map::new();
        cfg.insert("layout_mode".into(), json!("3x1"));
        cfg.insert("divider_px".into(), json!(4));
        let mons = vec![(0, 0, 1920, 1080)];
        let (iw, ih, ow, oh, stretch) = compute_inst_res(&cfg, &mons, 0, 3, true, false);
        assert_eq!((iw, ih, ow, oh, stretch), (636, 1076, 636, 1076, false));
    }
}
