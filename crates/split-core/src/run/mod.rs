//! Session orchestrator and reaper (`split-run`).

use crate::audio;
use crate::binfmt::{is_native_bin, is_pe64};
use crate::sha256::sha256_hex;
use crate::stop;
use crate::sysutil::{
    base_dir, ensure_dir_0700, home_dir, is_executable_file, is_mount, is_reaper_cmdline,
    list_proc_pids, path_basename, posix_shlex_split, read_proc_cmdline, read_proc_comm,
    read_proc_environ, read_proc_stat_state_ppid, realpath_lenient, resolve_goldberg_root,
    resolve_tool, split_run_dir, valid_hex_color, valid_slug, which, win_cmdline_quote,
    write_atomic,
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
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod args;
pub mod doctor;
pub mod env;
pub mod overlay;
pub mod prefix;
pub mod reaper;
pub mod scope;
pub mod session;

use self::args::{compute_inst_res, find_exe_case, fmt_args, self_subcmd};
use self::env::{resolve_proton, resolve_steam_runtime, sanitized_base_env, warn_low_ram};
use self::overlay::safe_ovl_arg;
use self::prefix::{check_emu_username_mismatch, read_existing_steamid, sync_user_ini, to_win_path};
use self::reaper::{TERM_REQUESTED, handle_wait_sig, run_reaper};
use self::session::{read_session_sid, session_counts};
pub use self::doctor::{SystemDoctorReport, collect_system_report, cli_main as doctor_cli_main};
pub use self::prefix::stable_steamid;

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

struct ShaderCacheCtx<'a> {
    cfg: &'a Map<String, Value>,
    base: &'a Path,
    slug: &'a str,
    slot: usize,
    native: bool,
}

fn configure_shader_cache(
    ctx: &ShaderCacheCtx<'_>,
    env_d: &mut Map<String, Value>,
    h_ro: &mut Vec<String>,
    h_rw: &mut Vec<String>,
) {
    if !cfg_bool(ctx.cfg, "shared_shader_cache", true) {
        return;
    }
    let cache_root = ctx.base.join("cache").join(ctx.slug);
    let mesa_dir = cache_root.join("mesa");
    let dxvk_dir = cache_root.join("dxvk");
    if fs::create_dir_all(&mesa_dir).is_err()
        || (!ctx.native && fs::create_dir_all(&dxvk_dir).is_err())
    {
        return;
    }
    let ro_secondary =
        cfg_str(ctx.cfg, "shader_cache_mode").eq_ignore_ascii_case("ro") && ctx.slot > 1;
    let mesa_s = mesa_dir.to_string_lossy().into_owned();
    if !env_d.contains_key("MESA_SHADER_CACHE_DIR") {
        env_d.insert("MESA_SHADER_CACHE_DIR".into(), Value::String(mesa_s.clone()));
    }
    let target_list = if ro_secondary { &mut *h_ro } else { &mut *h_rw };
    if !target_list.contains(&mesa_s) {
        target_list.push(mesa_s);
    }
    if ro_secondary {
        // Real Mesa RO fossilize cache variables (replaces nonexistent MESA_SHADER_CACHE_READ_ONLY_FOSSILIZE_DB).
        env_d
            .entry("MESA_DISK_CACHE_SINGLE_FILE")
            .or_insert_with(|| Value::String("1".into()));
        env_d
            .entry("MESA_DISK_CACHE_READ_ONLY_FOZ_DBS")
            .or_insert_with(|| Value::String("steamapp_pipeline_cache".into()));
    }
    if !ctx.native {
        let dxvk_s = dxvk_dir.to_string_lossy().into_owned();
        if !env_d.contains_key("DXVK_STATE_CACHE_PATH") {
            env_d.insert("DXVK_STATE_CACHE_PATH".into(), Value::String(dxvk_s.clone()));
        }
        let target_list = if ro_secondary { h_ro } else { h_rw };
        if !target_list.contains(&dxvk_s) {
            target_list.push(dxvk_s);
        }
    }
}

fn compute_smt_aware_cpulist(players: usize, slot_idx: usize, ncpu: usize) -> Option<String> {
    if players == 0 || slot_idx >= players || ncpu < players * 2 {
        return None;
    }
    // Group logical CPUs by (L3 cache id, canonical sibling group) so SMT siblings stay together
    // and different players get distinct physical cores whenever topology is readable.
    let mut groups: std::collections::BTreeMap<(usize, Vec<usize>), Vec<usize>> =
        std::collections::BTreeMap::new();
    let mut seen_any_topo = false;
    for cpu in 0..ncpu {
        let sib_path = format!("/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list");
        let l3_path = format!("/sys/devices/system/cpu/cpu{cpu}/cache/index3/id");
        let siblings = fs::read_to_string(&sib_path)
            .ok()
            .map(|s| parse_cpu_list(s.trim()))
            .filter(|v| !v.is_empty());
        let l3 = fs::read_to_string(&l3_path)
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if let Some(mut sibs) = siblings {
            seen_any_topo = true;
            sibs.sort_unstable();
            sibs.dedup();
            groups.entry((l3, sibs)).or_default().push(cpu);
        } else {
            groups.entry((0, vec![cpu])).or_default().push(cpu);
        }
    }
    if !seen_any_topo || groups.len() < players {
        let chunk = ncpu / players;
        let c0 = slot_idx * chunk;
        let c1 = if slot_idx == players - 1 {
            ncpu - 1
        } else {
            c0 + chunk - 1
        };
        return Some(format!("{c0}-{c1}"));
    }
    let core_groups: Vec<Vec<usize>> = groups.into_values().collect();
    let gcount = core_groups.len();
    let chunk = gcount / players;
    let g0 = slot_idx * chunk;
    let g1 = if slot_idx == players - 1 {
        gcount
    } else {
        g0 + chunk
    };
    let mut cpus: Vec<usize> = core_groups[g0..g1]
        .iter()
        .flat_map(|g| g.iter().copied())
        .collect();
    cpus.sort_unstable();
    cpus.dedup();
    if cpus.is_empty() {
        None
    } else {
        Some(
            cpus.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(","),
        )
    }
}

fn parse_cpu_list(raw: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>())
                && lo <= hi
            {
                out.extend(lo..=hi);
            }
        } else if let Ok(v) = p.parse::<usize>() {
            out.push(v);
        }
    }
    out
}

fn spawn_detached(cmd: &mut Command) -> std::io::Result<Child> {
    // SAFETY: setsid() is async-signal-safe per POSIX.1-2008.
    unsafe {
        cmd.pre_exec(|| {
            if setsid().is_err() {
                return Err(std::io::Error::last_os_error());
            }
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

fn rollback_fuse_mount(mnt: &Path, ovl_ldir: &Path) {
    if !mnt.as_os_str().is_empty() && mnt.starts_with("/") {
        let ok = Command::new("fusermount3")
            .args(["-u"])
            .arg(mnt)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            let ok_uz = Command::new("fusermount3")
                .args(["-uz"])
                .arg(mnt)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok_uz {
                let _ = Command::new("umount")
                    .args(["-l"])
                    .arg(mnt)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
    // Symlink-safe removal (never follow a swapped symlink).
    remove_non_symlink_dir(ovl_ldir);
}

fn remove_non_symlink_dir(path: &Path) {
    if fs::symlink_metadata(path)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false)
    {
        let _ = fs::remove_dir_all(path);
    }
}

fn resolve_players_count(cfg: &Map<String, Value>, cli_override: Option<usize>) -> Result<usize, String> {
    if let Some(n) = cli_override {
        return if (1..=4).contains(&n) {
            Ok(n)
        } else {
            Err(format!("--players must be 1..4: {n}"))
        };
    }
    let raw = cfg_i64(cfg, "players", 2);
    if (1..=4).contains(&raw) {
        Ok(raw as usize)
    } else {
        Err(format!("Invalid players count in game config: {raw} (expected 1..4)"))
    }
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
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-run <game-slug> [--players N] [--vertical] [--horizontal] [--split] [--no-gamescope] [--swap-pads] [--pads 0,1] [--stop]"
        );
        return if args.is_empty() { 1 } else { 0 };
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

    let mut players_ovr: Option<usize> = None;
    let mut vertical_2p = cfg_bool(&cfg, "vertical_2p", true);
    let mut force_split = cfg_bool(&cfg, "single_monitor_split", false);
    let use_gs = !opts.iter().any(|a| a == "--no-gamescope");
    let wait_mode = opts.iter().any(|a| a == "--wait");
    let swap_pads = opts.iter().any(|a| a == "--swap-pads");
    let mut netns_ovr: Option<bool> = None;
    let mut iso_dbus_ovr: Option<bool> = None;
    let mut exp_wl_ovr: Option<bool> = None;
    let mut iso_dev_ovr: Option<bool> = None;
    let mut ignore_handler_ovr = opts.iter().any(|a| a == "--ignore-handler");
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
                    players_ovr = Some(n);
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
                    players_ovr = Some(n);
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
        } else if a == "--ignore-handler" {
            ignore_handler_ovr = true;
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

    let players = match resolve_players_count(&cfg, players_ovr) {
        Ok(n) => n,
        Err(e) => {
            println!("ERROR: {e}");
            return 1;
        }
    };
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
        if ps.is_empty()
            || ps == "."
            || ps == ".."
            || ps.contains('/')
            || ps.contains('\\')
            || ps.starts_with('-')
            || ps.chars().any(char::is_control)
        {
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
        .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
        .mode(0o600)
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
    let _ = write_atomic(&sess_file, sid.as_bytes(), 0o600);

    let rpid_file = sdir.join(format!("{slug}.reaper.pid"));
    if let Ok(txt) = fs::read_to_string(&rpid_file)
        && let Ok(rpid) = txt.trim().parse::<i32>()
        && rpid > 0
        && rpid != getpid().as_raw()
        && let Some(parts) = read_proc_cmdline(rpid)
        && is_reaper_cmdline(&parts, Some(slug))
    {
        let _ = kill(Pid::from_raw(rpid), Signal::SIGTERM);
        let mut exited = false;
        for _ in 0..25 {
            if kill(Pid::from_raw(rpid), None).is_err() {
                exited = true;
                break;
            }
            thread::sleep(Duration::from_millis(160));
        }
        if !exited {
            let _ = kill(Pid::from_raw(rpid), Signal::SIGKILL);
            eprintln!("  [WARN] Previous reaper (pid {rpid}) did not exit after 4s; sent SIGKILL.");
        }
    }

    let _ = stop::stop_game_locked(Some(slug), true);
    let _ = write_atomic(&sess_file, sid.as_bytes(), 0o600);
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

    let wm_early_req = if !wm_ovr.is_empty() {
        wm_ovr.clone()
    } else {
        cfg_str(&cfg, "wm_backend").to_ascii_lowercase()
    };
    let wm_early = tile::detect_wm(&wm_early_req);
    let mut mons = tile::get_monitors(&wm_early);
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
    doctor::run_preflight_warnings(&doctor::DoctorCtx {
        cfg: &cfg,
        base: &base,
        game_dir: &game_dir_cfg,
        slug,
        players,
        prof_names: &prof_names,
        native,
        use_netns,
    });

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

        let rt_re = Regex::new(r#"require_tool_appid"[ \t]+"([0-9]+)"#)
            .map_err(|e| format!("regex error: {e}"))?;
        for i in 0..players {
            let slot = i + 1;
            let _ = fs::remove_file(sdir.join(format!("gspid-{slug}-{slot}")));
            let _ = fs::remove_file(sdir.join(format!("userns-{slug}-{slot}.json")));
            let _ = fs::remove_file(sdir.join(format!("scope-{slug}-{slot}")));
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
                    let pfx_guard = std::mem::DropGuard::new(pfx.clone(), |p| {
                        remove_non_symlink_dir(&p);
                    });
                    if !seed_pfx.is_empty() && Path::new(&seed_pfx).is_dir() {
                        println!("  P{slot} cloning prefix ({seed_pfx})...");
                        let st = Command::new("cp")
                            .args(["-a", "--reflink=auto", "--", &seed_pfx])
                            .arg(&pfx)
                            .status()
                            .map_err(|e| e.to_string())?;
                        if !st.success() {
                            return Err(format!("cp -a failed for P{slot}"));
                        }
                        let _ = fs::remove_file(pfx.join("pfx.lock"));
                    } else {
                        println!("  P{slot} creating fresh prefix...");
                        let empty_env = Map::new();
                        let cfg_env = cfg
                            .get("env")
                            .and_then(Value::as_object)
                            .unwrap_or(&empty_env);
                        let (init_gid, init_store) =
                            doctor::resolve_umu_gameid_and_store(&cfg, cfg_env, slug)?;
                        doctor::validate_umu_launch_env(&init_gid, &init_store, &proton_path)?;
                        let mut e_init = base_env.clone();
                        e_init.insert("WINEPREFIX".into(), pfx.to_string_lossy().into_owned());
                        e_init.insert(
                            "PROTONPATH".into(),
                            proton_path.to_string_lossy().into_owned(),
                        );
                        e_init.insert("PROTON_VERB".into(), "run".into());
                        e_init.insert("GAMEID".into(), init_gid);
                        e_init.insert("STORE".into(), init_store);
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
                    let _ = std::mem::DropGuard::dismiss(pfx_guard);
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
                            let empty_env = Map::new();
                            let cfg_env = cfg
                                .get("env")
                                .and_then(Value::as_object)
                                .unwrap_or(&empty_env);
                            let (rt_gid, rt_store) =
                                doctor::resolve_umu_gameid_and_store(&cfg, cfg_env, slug)?;
                            doctor::validate_umu_launch_env(&rt_gid, &rt_store, &proton_path)?;
                            let mut e_rt = base_env.clone();
                            e_rt.insert("WINEPREFIX".into(), pfx.to_string_lossy().into_owned());
                            e_rt.insert(
                                "PROTONPATH".into(),
                                proton_path.to_string_lossy().into_owned(),
                            );
                            e_rt.insert("PROTON_VERB".into(), "run".into());
                            e_rt.insert("GAMEID".into(), rt_gid);
                            e_rt.insert("STORE".into(), rt_store);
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
            let ignore_handler = ignore_handler_ovr || cfg_bool(&cfg, "ignore_handler", false);
            let (iw, ih, ow, oh, stretch) =
                compute_inst_res(&cfg, &mons, i, players, vertical_2p, force_split);

            let h_fix_path = base.join("handlers").join(format!("{slug}.fix.json"));
            let h_user_path = base.join("handlers").join(format!("{slug}.json"));
            let handler_files: Vec<PathBuf> = [h_fix_path, h_user_path]
                .into_iter()
                .filter(|p| p.is_file())
                .collect();
            let handler_refs: Vec<&Path> = handler_files.iter().map(PathBuf::as_path).collect();
            if let Some(warn) = crate::handler::check_no_overlay_handler_conflict(
                slug,
                &handler_refs,
                no_ovl,
                ignore_handler,
            )? {
                eprintln!("[split-run] WARN: {warn}");
            }

            let mut gen_dir_opt: Option<PathBuf> = None;
            if !no_ovl && !handler_refs.is_empty() {
                let gen_dir = base.join("tmp").join(slug).join(format!("gen-{i}"));
                if fs::symlink_metadata(&gen_dir)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                {
                    return Err(format!("Refusing symlink handler gen path: {}", gen_dir.display()));
                }
                if gen_dir.is_dir() {
                    let _ = fs::remove_dir_all(&gen_dir);
                }
                fs::create_dir_all(&gen_dir).map_err(|e| e.to_string())?;
                let gen_guard = std::mem::DropGuard::new(gen_dir.clone(), |p| {
                    remove_non_symlink_dir(&p);
                });
                let hctx = json!({
                    "slug": slug,
                    "slot": slot,
                    "players": players,
                    "player": pname,
                    "steamid": steamid,
                    "iw": iw,
                    "ih": ih,
                    "ow": ow,
                    "oh": oh,
                    "upperdir": upperdir.to_string_lossy(),
                    "generated_dir": gen_dir.to_string_lossy(),
                    "windata": windata.to_string_lossy(),
                    "linux_home": linux_home.to_string_lossy(),
                    "home": linux_home.to_string_lossy(),
                    "prefix": pfx.to_string_lossy(),
                });
                let hctx_fp = sdir.join(format!("handler-ctx-{slug}-{slot}.json"));
                write_atomic(&hctx_fp, hctx.to_string().as_bytes(), 0o600)
                    .map_err(|e| e.to_string())?;
                if let Some(hctx_map) = hctx.as_object() {
                    let written = crate::handler::apply_handler_layered(
                        &handler_refs,
                        Path::new(&gameroot),
                        hctx_map,
                        "pre",
                        cfg_bool(&cfg, "allow_handler_hooks", false),
                    )
                    .map_err(|e| format!("split-handler pre failed for P{slot}: {e}"))?;
                    let state_fp = base
                        .join("state")
                        .join(format!("handler-{slug}-{slot}.json"));
                    let _ = crate::handler::prune_stale_upper_copies(
                        &upperdir,
                        &gen_dir,
                        &state_fp,
                        &written,
                    );
                }
                let _ = std::mem::DropGuard::dismiss(gen_guard);
                gen_dir_opt = Some(gen_dir);
            }

            let (mnt, exe_mnt, cwd_mnt, ovl_guard) = if no_ovl {
                let cwd = if native && is_sys_dir {
                    linux_home.clone()
                } else {
                    gameroot.clone()
                };
                (PathBuf::new(), exe_orig.clone(), cwd, None)
            } else {
                let mnt = base.join("tmp").join(slug).join(format!("game-{i}"));
                let wrk = base.join("tmp").join(slug).join(format!("work-{i}"));
                if is_mount(&mnt) {
                    return Err(format!("{} is already mounted! Run split-stop first.", mnt.display()));
                }
                for ovl_dir in [&mnt, &wrk] {
                    if fs::symlink_metadata(ovl_dir)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false)
                    {
                        return Err(format!("Refusing symlink overlay path: {}", ovl_dir.display()));
                    }
                }
                fs::create_dir_all(&mnt).map_err(|e| e.to_string())?;
                fs::create_dir_all(&wrk).map_err(|e| e.to_string())?;
                let mut lower_cands: Vec<PathBuf> = Vec::new();
                if let Some(ref gd) = gen_dir_opt {
                    lower_cands.push(gd.clone());
                }
                lower_cands.extend([p_ovl.clone(), shared_overlay.clone(), gameroot.clone()]);
                let lowers: Vec<PathBuf> = lower_cands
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
                if !mnt.is_absolute() {
                    return Err(format!("Overlay mount path must be absolute: {}", mnt.display()));
                }
                let ovl_links_guard = std::mem::DropGuard::new(ovl_ldir.clone(), |ld| {
                    remove_non_symlink_dir(&ld);
                });
                let ovl_out = Command::new("fuse-overlayfs")
                    .args([
                        "-o",
                        &format!("lowerdir={}", lower_args.join(":")),
                        "-o",
                        &format!("upperdir={up_arg}"),
                        "-o",
                        &format!("workdir={wk_arg}"),
                        "-o",
                        "nosuid,nodev",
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
                let _ = std::mem::DropGuard::dismiss(ovl_links_guard);
                let mnt_guard = std::mem::DropGuard::new(
                    (mnt.clone(), ovl_ldir),
                    |(m, ld)| rollback_fuse_mount(&m, &ld),
                );
                let em = mnt.join(&rel_exe);
                let cm = em.parent().unwrap_or(&mnt).to_path_buf();
                (mnt, em, cm, Some(mnt_guard))
            };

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
                let (gid, store) = doctor::resolve_umu_gameid_and_store(&cfg, &env_d, slug)?;
                doctor::validate_umu_launch_env(&gid, &store, &proton_path)?;
                env_d.insert("GAMEID".into(), Value::String(gid));
                env_d.insert("STORE".into(), Value::String(store));
                if use_netns || slot > 1 {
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

            configure_shader_cache(
                &ShaderCacheCtx {
                    cfg: &cfg,
                    base: &base,
                    slug,
                    slot,
                    native,
                },
                &mut env_d,
                &mut h_ro,
                &mut h_rw,
            );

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
            inst_map.insert("gamescope_wsi".into(), Value::from(cfg_bool(&cfg, "gamescope_wsi", false)));
            inst_map.insert("gamescope_backend".into(), Value::from(cfg_str(&cfg, "gamescope_backend")));
            inst_map.insert("sandbox_backend".into(), Value::from(cfg_str(&cfg, "sandbox_backend")));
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
            inst_map.insert("unshare_ipc".into(), Value::from(cfg_bool(&cfg, "unshare_ipc", false)));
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
            inst_map.insert(
                "input_whitelist".into(),
                Value::from(cfg_bool(&cfg, "input_whitelist", false)),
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
                && let Some(cpulist) = compute_smt_aware_cpulist(players, i, ncpu)
            {
                res_pref.extend(["taskset".into(), "-c".into(), cpulist]);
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
            if let Some(guard) = ovl_guard {
                let _ = std::mem::DropGuard::dismiss(guard);
            }
        }
        Ok((cmds, assigned_evs))
    })();

    let (cmds_to_launch, assigned_pad_evs) = match setup_res {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("ERROR: {e}");
            let _ = stop::stop_game_locked(Some(slug), true);
            return 1;
        }
    };

    let pause_raw = cfg
        .get("pause_between_starts")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    let pause_sec = if pause_raw.is_finite() {
        pause_raw.clamp(0.0, 30.0)
    } else {
        1.0
    };
    let seq_default = if cfg_bool(&cfg, "sequential_launch", true) && players > 1 && use_gs {
        10
    } else {
        0
    };
    let wfw = if cfg.contains_key("wait_for_window_sec") {
        cfg_i64(&cfg, "wait_for_window_sec", 0)
    } else {
        seq_default
    }
    .clamp(0, 60) as u64;

    let enable_scope = cfg_bool(&cfg, "systemd_scope", true);
    let scope_limits = scope::ScopeLimits {
        cpu_weight: cfg
            .get("scope_cpu_weight")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))),
        memory_high_mb: cfg
            .get("scope_memory_high_mb")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))),
    };

    let wm_eff = if !wm_ovr.is_empty() {
        wm_ovr
    } else {
        cfg_str(&cfg, "wm_backend").to_ascii_lowercase()
    };
    let build_tile_args = |pids: &[String]| -> Vec<String> {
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
        if matches!(wm_eff.as_str(), "kwin" | "hyprland" | "niri") {
            targs.extend(["--wm".into(), wm_eff.clone()]);
        }
        if let Some(m) = mon_ovr {
            targs.extend(["--monitor".into(), m.to_string()]);
        }
        if use_gs && !pids.is_empty() {
            targs.extend(["--pids".into(), pids.join(",")]);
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
        targs
    };

    let mut launched: Vec<(usize, Child)> = Vec::new();
    let mut early_tiled_count = 0usize;
    for (idx, spec) in cmds_to_launch.iter().enumerate() {
        let log_fp = sdir.join(format!("{slug}.p{}.log", spec.slot));
        let Ok(logf) = File::create(&log_fp) else {
            eprintln!("ERROR: Cannot create log {}", log_fp.display());
            let _ = stop::stop_game_locked(Some(slug), true);
            return 1;
        };
        let Ok(logf_err) = logf.try_clone() else {
            let _ = stop::stop_game_locked(Some(slug), true);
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
            let _ = stop::stop_game_locked(Some(slug), true);
            return 1;
        };
        if enable_scope
            && let Ok(unit) = scope::start_transient_slot_scope(slug, spec.slot, child.id(), &scope_limits)
        {
            let _ = write_atomic(
                &sdir.join(format!("scope-{slug}-{}", spec.slot)),
                unit.as_bytes(),
                0o600,
            );
        }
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
                    thread::sleep(Duration::from_millis(100));
                }
            }
            // Apply tiling immediately once P1's gamescope PID exists so it never flashes fullscreen while P2 spawns.
            if use_gs {
                let mut cur_early = Vec::new();
                for (slot, _) in &launched {
                    let gf = sdir.join(format!("gspid-{slug}-{slot}"));
                    if let Ok(txt) = fs::read_to_string(&gf) {
                        let v = txt.trim();
                        if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                            cur_early.push(v.to_string());
                        }
                    }
                }
                if cur_early.len() > early_tiled_count {
                    let _ = tile::cli_main(&build_tile_args(&cur_early));
                    early_tiled_count = cur_early.len();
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
    } else if !use_gs || gs_pids.len() != early_tiled_count || early_tiled_count == 0 {
        let _ = tile::cli_main(&build_tile_args(&gs_pids));
    }

    let b_div = cfg_i64(&cfg, "divider_px", 0);
    if (cfg_bool(&cfg, "black_backdrop", false) || b_div > 0) && use_gs && backdrop_bin.is_file() {
        use std::os::fd::AsRawFd;
        let ready_pipe = nix::unistd::pipe2(nix::fcntl::OFlag::O_CLOEXEC).ok();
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
        if let Some((_, ref w_fd)) = ready_pipe {
            let w_raw = w_fd.as_raw_fd();
            bcmd.args(["--ready-fd", &w_raw.to_string()]);
            // SAFETY: setsid + clearing FD_CLOEXEC only on the dedicated readiness pipe FD.
            unsafe {
                bcmd.pre_exec(move || {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::fcntl(w_raw, libc::F_SETFD, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            bcmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let spawned = bcmd.spawn().is_ok();
            if let Some((r_fd, w_fd)) = ready_pipe {
                drop(w_fd);
                if spawned {
                    use std::os::fd::AsFd;
                    let mut pfd = [nix::poll::PollFd::new(r_fd.as_fd(), nix::poll::PollFlags::POLLIN)];
                    let _ = nix::poll::poll(&mut pfd, nix::poll::PollTimeout::from(800u16));
                }
            }
        } else {
            bcmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Err(e) = spawn_detached(&mut bcmd) {
                eprintln!("  [WARN] Failed to spawn backdrop: {e}");
            }
        }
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
        if let Err(e) = spawn_detached(&mut gcmd) {
            eprintln!("  [WARN] Failed to spawn gptokeyb: {e}");
        }
    }

    if cfg_bool(&cfg, "exit_chord", true) && !assigned_pad_evs.is_empty() {
        let cs = cfg
            .get("exit_chord_sec")
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            })
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(2.0);
        let mut ch_cmd = Command::new(&chord_prefix[0]);
        ch_cmd
            .args(&chord_prefix[1..])
            .args([slug.as_str(), &sid, &cs.to_string()])
            .args(&assigned_pad_evs)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Err(e) = spawn_detached(&mut ch_cmd) {
            eprintln!("  [WARN] Failed to spawn exit-chord helper: {e}");
        }
    }

    if wait_mode {
        drop(flock_guard);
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
        if let Ok(rf) = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
            .mode(0o600)
            .open(&rlog_fp)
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
            if let Err(e) = spawn_detached(&mut rcmd) {
                eprintln!("  [WARN] Failed to spawn detached reaper: {e}");
            }
        } else {
            eprintln!(
                "  [WARN] Cannot open reaper log {}; --reaper was NOT started.",
                rlog_fp.display()
            );
        }
        drop(flock_guard);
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

    #[test]
    fn players_count_rejects_negative_and_overflow() {
        let mut cfg = Map::new();
        cfg.insert("players".into(), json!(-1));
        assert!(resolve_players_count(&cfg, None).is_err());
        assert_eq!(resolve_players_count(&cfg, Some(2)).unwrap(), 2);
        cfg.insert("players".into(), json!(0));
        assert!(resolve_players_count(&cfg, None).is_err());
        cfg.insert("players".into(), json!(5));
        assert!(resolve_players_count(&cfg, None).is_err());
        cfg.insert("players".into(), json!(4));
        assert_eq!(resolve_players_count(&cfg, None).unwrap(), 4);
    }

    #[test]
    fn shader_cache_coordination_supports_shared_rw_and_ro_secondary_slots() {
        let dir = tempdir().unwrap();
        let cfg = Map::new();
        let mut env1 = Map::new();
        let mut h_ro1 = Vec::new();
        let mut h_rw1 = Vec::new();
        configure_shader_cache(
            &ShaderCacheCtx {
                cfg: &cfg,
                base: dir.path(),
                slug: "demo",
                slot: 1,
                native: false,
            },
            &mut env1,
            &mut h_ro1,
            &mut h_rw1,
        );
        assert!(env1.contains_key("MESA_SHADER_CACHE_DIR"));
        assert!(env1.contains_key("DXVK_STATE_CACHE_PATH"));
        assert_eq!(h_rw1.len(), 2);
        assert!(h_ro1.is_empty());

        let mut ro_cfg = Map::new();
        ro_cfg.insert("shader_cache_mode".into(), json!("ro"));
        let mut env2 = Map::new();
        let mut h_ro2 = Vec::new();
        let mut h_rw2 = Vec::new();
        configure_shader_cache(
            &ShaderCacheCtx {
                cfg: &ro_cfg,
                base: dir.path(),
                slug: "demo",
                slot: 2,
                native: false,
            },
            &mut env2,
            &mut h_ro2,
            &mut h_rw2,
        );
        assert_eq!(h_ro2.len(), 2);
        assert!(h_rw2.is_empty());
        assert_eq!(
            env2.get("MESA_DISK_CACHE_SINGLE_FILE")
                .and_then(Value::as_str),
            Some("1")
        );
        assert_eq!(
            env2.get("MESA_DISK_CACHE_READ_ONLY_FOZ_DBS")
                .and_then(Value::as_str),
            Some("steamapp_pipeline_cache")
        );

        let mut dis_cfg = Map::new();
        dis_cfg.insert("shared_shader_cache".into(), json!(false));
        let mut env3 = Map::new();
        let mut h_ro3 = Vec::new();
        let mut h_rw3 = Vec::new();
        configure_shader_cache(
            &ShaderCacheCtx {
                cfg: &dis_cfg,
                base: dir.path(),
                slug: "demo",
                slot: 1,
                native: true,
            },
            &mut env3,
            &mut h_ro3,
            &mut h_rw3,
        );
        assert!(env3.is_empty());
    }

    #[test]
    fn drop_guard_removes_temp_dir_refuses_symlink_and_respects_dismiss() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("target");
        let link = root.path().join("link");
        fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        {
            let _g = std::mem::DropGuard::new(link.clone(), |p| remove_non_symlink_dir(&p));
        }
        assert!(target.exists(), "symlink target must not be deleted");
        assert!(link.is_symlink(), "symlink itself must not be traversed");

        let real_tmp = root.path().join("gen-0");
        fs::create_dir_all(&real_tmp).unwrap();
        fs::write(real_tmp.join("file.ini"), b"k=v\n").unwrap();
        {
            let _g = std::mem::DropGuard::new(real_tmp.clone(), |p| remove_non_symlink_dir(&p));
        }
        assert!(!real_tmp.exists());

        let kept = root.path().join("gen-1");
        fs::create_dir_all(&kept).unwrap();
        {
            let g = std::mem::DropGuard::new(kept.clone(), |p| remove_non_symlink_dir(&p));
            let _ = std::mem::DropGuard::dismiss(g);
        }
        assert!(kept.exists());
    }
}
