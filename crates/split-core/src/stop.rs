//! Two-phase session teardown and safe fuse-overlayfs cleanup (`split-stop`).

use crate::audio;
use crate::sysutil::{
    base_dir, ensure_dir_0700, is_mount, is_reaper_cmdline, list_proc_pids, path_basename,
    read_mounts, read_proc_cmdline, read_proc_comm, read_proc_environ, realpath_lenient,
    remove_dir_force, split_run_dir, valid_slug,
};
use nix::fcntl::{Flock, FlockArg};
use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, getpid, getppid, getuid};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const SKIP_COMM: &[&str] = &[
    "lutris",
    "fish",
    "zsh",
    "konsole",
    "kwin_wayland",
    "systemd",
    "fuse-overlayfs",
    "fusermount3",
];

const SKIP_SCRIPTS: &[&str] = &[
    "lutris",
    "split-run",
    "split-stop",
    "split-tile",
    "split-add",
    "split-register",
    "split-remove",
    "split-update",
    "split-upgrade",
    "split-gui",
    "split-gui-rs",
    "splitgames",
    "split-cli",
    "split-audio",
    "split-chord",
    "split-handler.py",
    "split-steam-shortcut",
    "split-stream",
    "split-backdrop",
    "split-tui",
    "split-deps",
    "split-modpack",
    "split-recipe",
    "split-emu-cfg",
    "split-remote",
    "split-doctor",
    "split-backup",
    "split-pad",
    "split-scan",
];

const PHASE1_SKIP: &[&str] = &[
    "wineserver",
    "split-netexec",
    "bwrap",
    "srt-bwrap",
    "pv-adverb",
    "gamescope",
    "gamescopereaper",
    "sudo",
    "game-performance",
    "systemd-inhibit",
    "powerprofilesctl",
    "tlpctl",
    "game-performanc",
    "powerprofilesct",
];

fn proc_starttime(pid: i32) -> Option<u64> {
    let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = raw.rsplit_once(')')?.1.trim_start();
    // Field 22 (starttime) is the 20th field after the comm parentheses.
    after.split_whitespace().nth(19)?.parse::<u64>().ok()
}

fn kill_sig(pid: i32, sig: Signal) {
    let _ = kill(Pid::from_raw(pid), sig);
}

enum PidfdOpenOutcome {
    Opened(crate::ns::pidfd::PidFD),
    Enosys,
    Unavailable,
}

fn try_pidfd_open(pid: i32) -> PidfdOpenOutcome {
    match crate::ns::pidfd::PidFD::open(pid as u32) {
        Ok(pfd) => PidfdOpenOutcome::Opened(pfd),
        Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => PidfdOpenOutcome::Enosys,
        Err(_) => PidfdOpenOutcome::Unavailable,
    }
}

fn rustix_signal(sig: Signal) -> Option<rustix::process::Signal> {
    match sig {
        Signal::SIGTERM => Some(rustix::process::Signal::TERM),
        Signal::SIGKILL => Some(rustix::process::Signal::KILL),
        _ => None,
    }
}

fn kill_sig_checked(pid: i32, expected_start: Option<u64>, sig: Signal) {
    // PID-reuse guard: only signal if the process still has the starttime
    // captured when it was matched. Without a starttime, fail closed
    // (no explicit force path) instead of signalling an unverified PID.
    let Some(expected) = expected_start else {
        return;
    };
    match try_pidfd_open(pid) {
        PidfdOpenOutcome::Opened(pfd) => {
            // Re-verify starttime while the pidfd pins the process
            // identity, then signal through the fd so a reused PID
            // cannot be signalled after the check.
            if proc_starttime(pid) != Some(expected) {
                return;
            }
            let Some(rsig) = rustix_signal(sig) else {
                return;
            };
            match pfd.send_signal(rsig) {
                Ok(()) => return,
                Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {}
                Err(_) => return,
            }
        }
        PidfdOpenOutcome::Enosys => {}
        PidfdOpenOutcome::Unavailable => return,
    }
    // Safe fallback (kernel without pidfd support): re-verify starttime
    // immediately before the plain kill().
    if proc_starttime(pid) == Some(expected) {
        kill_sig(pid, sig);
    }
}

fn find_pids(
    slug: Option<&str>,
    mnt_prefixes: &[String],
    include_wineserver: bool,
) -> Vec<(i32, Option<u64>)> {
    let mypid = getpid().as_raw();
    let ppid = getppid().as_raw();
    let ev_pat = match slug {
        Some(s) => Regex::new(&format!(r"^env-{}-[0-9]+\.json$", regex::escape(s))).ok(),
        None => Regex::new(r"^env-.+-[0-9]+\.json$").ok(),
    };

    let mut targets = Vec::new();
    for pid in list_proc_pids() {
        if pid == mypid || pid == ppid {
            continue;
        }
        let comm = read_proc_comm(pid);
        if SKIP_COMM.contains(&comm.as_str()) {
            continue;
        }
        let Some(parts) = read_proc_cmdline(pid) else {
            continue;
        };
        if let Some(p0) = parts.first() {
            let b0 = path_basename(p0).to_ascii_lowercase();
            if b0 == "fuse-overlayfs" || b0 == "fusermount3" {
                continue;
            }
        }
        // Track native backend `__ns-helper` processes via userns-{slug}-{slot}.json below,
        // otherwise skip general splitgames helper scripts.
        let is_split_bin = parts
            .iter()
            .take(4)
            .any(|a| matches!(path_basename(a).to_ascii_lowercase().as_str(), "splitgames" | "split-wrap"));
        let is_ns_helper = is_split_bin
            && parts
                .iter()
                .take(3)
                .any(|a| a == "__ns-helper" || a == "--ns-helper");
        if !is_ns_helper
            && parts
                .iter()
                .take(4)
                .any(|a| SKIP_SCRIPTS.contains(&path_basename(a).to_ascii_lowercase().as_str()))
        {
            continue;
        }
        if is_ns_helper
            && let Some(uid) = crate::run::session::pid_userns_id(pid)
            && crate::run::session::tracked_userns_ids_for(&split_run_dir(), slug).contains(&uid)
        {
            targets.push((pid, proc_starttime(pid)));
            continue;
        }
        if !include_wineserver
            && (PHASE1_SKIP.contains(&comm.as_str())
                || parts.iter().take(3).any(|a| {
                    PHASE1_SKIP.contains(&path_basename(a).to_ascii_lowercase().as_str())
                }))
        {
            continue;
        }
        let env_map = read_proc_environ(pid).unwrap_or_default();
        let split_sess = env_map.get("SPLIT_SESSION").map(String::as_str);
        if matches!(comm.as_str(), "bash" | "sh") && split_sess != Some("1") {
            continue;
        }
        if split_sess == Some("1") {
            let g = env_map.get("SPLIT_GAME").map(String::as_str);
            if slug.is_none() || g == slug {
                targets.push((pid, proc_starttime(pid)));
                continue;
            }
        }
        // Path-only cmdline matches are not enough (an editor opening a
        // file under the tmp prefix would be killed); require session env.
        let joined = parts.join(" ");
        if split_sess == Some("1") && mnt_prefixes.iter().any(|pref| joined.contains(pref.as_str())) {
            targets.push((pid, proc_starttime(pid)));
            continue;
        }
        let is_netexec = parts
            .iter()
            .take(3)
            .any(|a| path_basename(a).eq_ignore_ascii_case("split-netexec"));
        if is_netexec
            && let Some(ref re) = ev_pat
            && parts
                .iter()
                .skip(1)
                .take(5)
                .any(|a| re.is_match(path_basename(a)))
        {
            targets.push((pid, proc_starttime(pid)));
        }
    }
    targets.sort_unstable();
    targets.dedup();
    targets
}

fn find_fuse_pids(mnt_prefixes: &[String]) -> Vec<i32> {
    let mut out = Vec::new();
    for pid in list_proc_pids() {
        let Some(parts) = read_proc_cmdline(pid) else {
            continue;
        };
        let Some(p0) = parts.first() else { continue };
        if !path_basename(p0).eq_ignore_ascii_case("fuse-overlayfs") {
            continue;
        }
        let joined = parts.join(" ");
        if mnt_prefixes.iter().any(|pref| joined.contains(pref.as_str())) {
            out.push(pid);
        }
    }
    out
}

fn has_other_live_split(slug: &str) -> bool {
    for pid in list_proc_pids() {
        let comm = read_proc_comm(pid);
        if SKIP_COMM.contains(&comm.as_str()) {
            continue;
        }
        let Some(parts) = read_proc_cmdline(pid) else {
            continue;
        };
        if parts
            .iter()
            .take(4)
            .any(|a| SKIP_SCRIPTS.contains(&path_basename(a).to_ascii_lowercase().as_str()))
        {
            continue;
        }
        let Some(env_map) = read_proc_environ(pid) else {
            continue;
        };
        if env_map.get("SPLIT_SESSION").map(String::as_str) == Some("1")
            && env_map
                .get("SPLIT_GAME")
                .is_some_and(|g| g.as_str() != slug)
        {
            return true;
        }
    }
    false
}

fn get_target_mounts(mnt_prefixes: &[String], only_fuse: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (mp, fstype) in read_mounts() {
        if only_fuse && fstype != "fuse.fuse-overlayfs" {
            continue;
        }
        if mnt_prefixes.iter().any(|pref| {
            let trimmed = pref.trim_end_matches('/');
            mp.starts_with(pref.as_str()) || mp == trimmed
        }) {
            out.push(mp);
        }
    }
    out
}

fn has_mount_at_or_under(dp: &Path, active_mounts: &HashSet<String>) -> bool {
    let s = dp.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    if is_mount(dp) || active_mounts.contains(trimmed) || active_mounts.contains(s.as_ref()) {
        return true;
    }
    let pref = format!("{trimmed}/");
    active_mounts.iter().any(|m| m.starts_with(&pref))
}

fn safe_prune_tmp_dir(dir: &Path, active_mounts: &HashSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut subdirs = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() && !ft.is_symlink() {
            subdirs.push(p);
        }
    }
    // If a game-N mount directly underneath is still active, leave the whole level intact.
    if has_mount_at_or_under(dir, active_mounts)
        && subdirs.iter().any(|p| {
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            name.starts_with("game-")
                && (is_mount(p) || active_mounts.contains(p.to_string_lossy().as_ref()))
        })
    {
        return;
    }
    for dp in subdirs {
        // Re-read mounts immediately before removal: the snapshot may be
        // stale if a new mount appeared since it was taken (SG-33).
        let fresh: HashSet<String> = read_mounts().into_iter().map(|(p, _)| p).collect();
        if fresh.contains(dp.to_string_lossy().as_ref())
            || fresh.iter().any(|m| m.starts_with(&format!("{}/", dp.to_string_lossy())))
        {
            continue;
        }
        if is_mount(&dp) || active_mounts.contains(dp.to_string_lossy().as_ref()) {
            continue;
        }
        if has_mount_at_or_under(&dp, active_mounts) {
            safe_prune_tmp_dir(&dp, active_mounts);
        } else if let Err(e) = fs::remove_dir_all(&dp) {
            eprintln!("[split-stop] WARN: failed to prune {}: {e}", dp.display());
        }
    }
}

fn read_bounded_no_symlink(fp: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(fp).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > max_bytes {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((nix::fcntl::OFlag::O_NOFOLLOW | nix::fcntl::OFlag::O_NONBLOCK).bits())
        .open(fp)
        .ok()?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > max_bytes {
        return None;
    }
    Some(buf)
}

fn belongs_to_slug(fp: &Path, target_slug: &str) -> bool {
    let Some(raw) = read_bounded_no_symlink(fp, 1024 * 1024) else {
        return false;
    };
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&raw) else {
        return false;
    };
    if map.get("SPLIT_GAME").and_then(Value::as_str) == Some(target_slug) {
        return true;
    }
    map.get("env")
        .and_then(Value::as_object)
        .and_then(|e| e.get("SPLIT_GAME"))
        .and_then(Value::as_str)
        == Some(target_slug)
}

struct StopLockGuards {
    _all: Option<Flock<std::fs::File>>,
    _slug: Option<Flock<std::fs::File>>,
}

fn lock_one(sdir: &Path, name: &str, arg: FlockArg, quiet: bool) -> Option<Flock<std::fs::File>> {
    let lock_fp = sdir.join(format!("{name}.lock"));
    let Ok(mut cur_file) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
        .mode(0o600)
        .open(&lock_fp)
    else {
        if !quiet {
            println!("ERROR: Cannot open lock file {}", lock_fp.display());
        }
        return None;
    };
    for attempt in 0..20 {
        match Flock::lock(cur_file, arg) {
            Ok(g) => return Some(g),
            Err((f, _)) => {
                if attempt == 19 {
                    if !quiet {
                        println!("ERROR: A launch/stop operation is already running for {name}.");
                    }
                    return None;
                }
                cur_file = f;
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    None
}

/// Reader/writer hierarchy: global stop takes `all.lock` exclusively;
/// per-slug stop takes `all.lock` shared + `<slug>.lock` exclusive, so a
/// global and a per-slug stop cannot run concurrently.
fn acquire_stop_lock(slug: Option<&str>, quiet: bool) -> Option<StopLockGuards> {
    let sdir = split_run_dir();
    if let Err(e) = ensure_dir_0700(&sdir) {
        if !quiet {
            println!("ERROR: Cannot prepare runtime directory {}: {e}", sdir.display());
        }
        return None;
    }
    match slug {
        Some(s) => {
            let all = lock_one(&sdir, "all", FlockArg::LockSharedNonblock, quiet)?;
            let slug_lock = lock_one(&sdir, s, FlockArg::LockExclusiveNonblock, quiet)?;
            Some(StopLockGuards { _all: Some(all), _slug: Some(slug_lock) })
        }
        None => Some(StopLockGuards {
            _all: Some(lock_one(&sdir, "all", FlockArg::LockExclusiveNonblock, quiet)?),
            _slug: None,
        }),
    }
}

pub fn stop_game(slug: Option<&str>, quiet: bool) -> i32 {
    if let Some(s) = slug
        && !valid_slug(s)
    {
        if !quiet {
            println!("ERROR: Invalid game slug: {s}");
        }
        return 1;
    }
    let Some(_lock_guard) = acquire_stop_lock(slug, quiet) else {
        return 1;
    };
    stop_game_locked(slug, quiet)
}

/// Like `stop_game`, but re-verifies the session SID *after* acquiring the
/// lock, so a stale reaper cannot stop a newer session (SG-34).
pub fn stop_game_checked(slug: &str, quiet: bool, expected_sid: &str) -> i32 {
    if !valid_slug(slug) {
        if !quiet {
            println!("ERROR: Invalid game slug: {slug}");
        }
        return 1;
    }
    let Some(_lock_guard) = acquire_stop_lock(Some(slug), quiet) else {
        return 1;
    };
    let sess = split_run_dir().join(format!("{slug}.session"));
    let current = fs::read_to_string(&sess).ok().map(|s| s.trim().to_string());
    if current.as_deref() != Some(expected_sid) {
        return 1;
    }
    stop_game_locked(Some(slug), quiet)
}

pub(crate) fn stop_game_locked(slug: Option<&str>, quiet: bool) -> i32 {
    if let Some(s) = slug
        && !valid_slug(s)
    {
        if !quiet {
            println!("ERROR: Invalid game slug: {s}");
        }
        return 1;
    }

    let sdir = split_run_dir();
    let base = base_dir();
    let tmp_base = base.join("tmp");
    let _ = fs::create_dir_all(&tmp_base);
    let tmp_real = realpath_lenient(&tmp_base);

    let (target_tmp, target_real): (PathBuf, PathBuf) = match slug {
        Some(s) => {
            let tt = tmp_base.join(s);
            let tr = realpath_lenient(&tt);
            if !tr.starts_with(&tmp_real) || tr == tmp_real {
                if !quiet {
                    println!(
                        "ERROR: Cleanup path outside allowed directory: {}",
                        tr.display()
                    );
                }
                return 1;
            }
            (tt, tr)
        }
        None => (tmp_base.clone(), tmp_real.clone()),
    };

    let mut mnt_prefixes = vec![format!("{}/", target_tmp.to_string_lossy().trim_end_matches('/'))];
    let real_pref = format!("{}/", target_real.to_string_lossy().trim_end_matches('/'));
    if !mnt_prefixes.contains(&real_pref) {
        mnt_prefixes.push(real_pref);
    }

    let debug = std::env::var("SPLIT_DEBUG").as_deref() == Ok("1");

    // 1. Stop reapers and remove .session markers
    if sdir.is_dir() {
        let mypid = getpid().as_raw();
        let ppid = getppid().as_raw();
        if let Ok(rd) = fs::read_dir(&sdir) {
            for entry in rd.flatten() {
                let fnm = entry.file_name().to_string_lossy().into_owned();
                let is_rpid = match slug {
                    Some(s) => fnm == format!("{s}.reaper.pid"),
                    None => fnm.ends_with(".reaper.pid"),
                };
                if is_rpid {
                    let rpf = entry.path();
                    let r_slug = fnm.strip_suffix(".reaper.pid").or(slug);
                    if let Some(raw_rpf) = read_bounded_no_symlink(&rpf, 4096)
                        && let Ok(txt) = std::str::from_utf8(&raw_rpf)
                        && let Ok(rp) = txt.trim().parse::<i32>()
                        && rp != mypid
                        && rp != ppid
                        && let Some(parts) = read_proc_cmdline(rp)
                        && is_reaper_cmdline(&parts, r_slug)
                    {
                        kill_sig(rp, Signal::SIGTERM);
                    } else if debug {
                        eprintln!("[split-stop debug] skipped reaper {fnm}");
                    }
                    let _ = fs::remove_file(&rpf);
                }
                let is_sess = match slug {
                    Some(s) => fnm == format!("{s}.session"),
                    None => fnm.ends_with(".session"),
                };
                if is_sess {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    // 2. Phase 1: game apps first (excluding wineserver/bwrap/gamescope/netexec/sudo)
    let p1 = find_pids(slug, &mnt_prefixes, false);
    if !p1.is_empty() {
        if !quiet {
            println!("[split-stop] Stopping processes: {p1:?}");
        }
        for &(pid, start) in &p1 {
            kill_sig_checked(pid, start, Signal::SIGTERM);
        }
        for _ in 0..30 {
            thread::sleep(Duration::from_millis(200));
            if find_pids(slug, &mnt_prefixes, false).is_empty() {
                break;
            }
        }
        for (pid, start) in find_pids(slug, &mnt_prefixes, false) {
            kill_sig_checked(pid, start, Signal::SIGKILL);
        }
    }

    // 3. Phase 2: remaining wrappers and wineserver
    let mut ws_pids = find_pids(slug, &mnt_prefixes, true);
    if !ws_pids.is_empty() {
        for _ in 0..15 {
            thread::sleep(Duration::from_millis(200));
            ws_pids = find_pids(slug, &mnt_prefixes, true);
            if ws_pids.is_empty() {
                break;
            }
        }
    }
    if !ws_pids.is_empty() {
        for &(pid, start) in &ws_pids {
            kill_sig_checked(pid, start, Signal::SIGTERM);
        }
        for _ in 0..15 {
            thread::sleep(Duration::from_millis(200));
            if find_pids(slug, &mnt_prefixes, true).is_empty() {
                break;
            }
        }
        for (pid, start) in find_pids(slug, &mnt_prefixes, true) {
            kill_sig_checked(pid, start, Signal::SIGKILL);
        }
    }

    // 3b. Stop any remaining systemd --user transient scopes for this session cleanly
    if sdir.is_dir()
        && let Ok(rd) = fs::read_dir(&sdir)
    {
        let scope_re = slug.and_then(|s| Regex::new(&format!(r"^scope-{}-[0-9]+$", regex::escape(s))).ok());
        for entry in rd.flatten() {
            let fnm = entry.file_name().to_string_lossy().into_owned();
            let matched = match &scope_re {
                Some(re) => re.is_match(&fnm),
                None => fnm.starts_with("scope-"),
            };
            if matched
                && let Some(raw) = read_bounded_no_symlink(&entry.path(), 512)
                && let Ok(unit) = std::str::from_utf8(&raw)
            {
                let _ = crate::run::scope::stop_transient_scope(unit.trim());
            }
        }
    }

    // 4. Restore panels and unload KWin script if no other split session is live
    let other_live = slug.map(has_other_live_split).unwrap_or(false);
    if slug.is_none() || !other_live {
        crate::tile::restore_panels();
        crate::tile::unload_kwin_and_cleanup();
    }

    // 5. Unmount fuse-overlayfs cleanly (lazy unmount sets safety guard)
    let mut fuse_mps = get_target_mounts(&mnt_prefixes, true);
    fuse_mps.sort();
    fuse_mps.reverse();
    let mut used_lazy = false;
    for mp in fuse_mps {
        if !mp.starts_with('/') {
            continue;
        }
        let mut unmounted = false;
        for _ in 0..5 {
            let ok = Command::new("fusermount3")
                .args(["-u", &mp])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                unmounted = true;
                break;
            }
            thread::sleep(Duration::from_millis(150));
        }
        if !unmounted {
            let ok_uz = Command::new("fusermount3")
                .args(["-uz", &mp])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok_uz {
                used_lazy = true;
            } else {
                let ok_um = Command::new("umount")
                    .args(["-l", &mp])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok_um {
                    used_lazy = true;
                }
            }
        }
    }
    for _ in 0..20 {
        if find_fuse_pids(&mnt_prefixes).is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    let rem_mounts = get_target_mounts(&mnt_prefixes, false);
    let rem_fuse = find_fuse_pids(&mnt_prefixes);
    let active_mounts: HashSet<String> = rem_mounts.iter().cloned().collect();
    let mounts_clear = !used_lazy && rem_fuse.is_empty() && rem_mounts.is_empty();

    if !mounts_clear {
        if !quiet {
            println!(
                "[split-stop] WARN: Skipping tmp/ removal and post-hooks while mounts or fuse-overlayfs remain active."
            );
        }
    } else if target_tmp.is_dir() && realpath_lenient(&target_tmp).starts_with(&tmp_real) {
        safe_prune_tmp_dir(&target_tmp, &active_mounts);
        if slug.is_some()
            && !has_mount_at_or_under(&target_tmp, &active_mounts)
            && fs::read_dir(&target_tmp)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false)
        {
            let _ = fs::remove_dir(&target_tmp);
        }
    }

    // 6. Handler post hook (in-process via split-core::handler) — only after mounts are gone
    if mounts_clear
        && sdir.is_dir()
        && let Ok(hre) = Regex::new(r"^handler-ctx-(.+)-([1-4])\.json$")
    {
        let mut hfnames: Vec<String> = fs::read_dir(&sdir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("handler-ctx-") && n.ends_with(".json"))
            .collect();
        hfnames.sort();
        for hfn in hfnames {
            let Some(caps) = hre.captures(&hfn) else {
                continue;
            };
            let hslug = &caps[1];
            if !valid_slug(hslug) || slug.is_some_and(|s| s != hslug) {
                continue;
            }
            let h_fix = base.join("handlers").join(format!("{hslug}.fix.json"));
            let hp = base.join("handlers").join(format!("{hslug}.json"));
            let gjp = base.join("games").join(format!("{hslug}.json"));
            let hctx_p = sdir.join(&hfn);
            let h_files: Vec<PathBuf> = [h_fix, hp].into_iter().filter(|p| p.is_file()).collect();
            let h_refs: Vec<&Path> = h_files.iter().map(PathBuf::as_path).collect();
            if !h_refs.is_empty()
                && gjp.is_file()
                && let Ok(raw) = fs::read_to_string(&gjp)
                && let Ok(gd) = serde_json::from_str::<Value>(&raw)
            {
                let gameroot = gd.get("gameroot").and_then(Value::as_str).unwrap_or("");
                let allow_h = gd
                    .get("allow_handler_hooks")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if let Some(ctx_raw) = read_bounded_no_symlink(&hctx_p, 1024 * 1024)
                    && let Ok(Value::Object(ctx_map)) = serde_json::from_slice::<Value>(&ctx_raw)
                    && let Err(e) = crate::handler::apply_handler_layered(
                        &h_refs,
                        Path::new(gameroot),
                        &ctx_map,
                        "post",
                        allow_h,
                    )
                {
                    eprintln!("[split-stop] WARN: handler post failed for {hslug}: {e}");
                }
            }
        }
    }

    // 7. ovl-links cleanup (only when no lazy unmount / live fuse)
    let ovl_lroot = sdir.join("ovl-links");
    if mounts_clear && ovl_lroot.is_dir() {
        let ol_re = slug.and_then(|s| Regex::new(&format!(r"^{}-[0-9]+$", regex::escape(s))).ok());
        if let Ok(rd) = fs::read_dir(&ovl_lroot) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let matches = ol_re.as_ref().is_none_or(|re| re.is_match(&name));
                if matches {
                    let p = e.path();
                    if let Ok(m) = fs::symlink_metadata(&p)
                        && m.is_dir()
                        && !m.file_type().is_symlink()
                    {
                        remove_dir_force(&p);
                    }
                }
            }
        }
    }

    // 8. Audio sink cleanup directly in-process
    audio::cleanup_sinks(slug);

    // 9. Runtime dir cleanup (preserving *.log)
    if sdir.is_dir() {
        let inst_re = slug.and_then(|s| Regex::new(&format!(r"^(inst|env|userns)-{}-[0-9]+\.json$", regex::escape(s))).ok());
        let sess_re = slug.and_then(|s| Regex::new(&format!(r"^{}\.(session|reaper\.pid)$", regex::escape(s))).ok());
        let cold_re = slug.and_then(|s| Regex::new(&format!(r"^coldclient-{}-[0-9]+\.ini$", regex::escape(s))).ok());
        let gspid_re = slug.and_then(|s| Regex::new(&format!(r"^gspid-{}-[0-9]+$", regex::escape(s))).ok());
        let ct_re = slug.and_then(|s| Regex::new(&format!(r"^(cc|tmp|rt|mh)-{}-[0-9]+$", regex::escape(s))).ok());
        let scope_re = slug.and_then(|s| Regex::new(&format!(r"^scope-{}-[0-9]+$", regex::escape(s))).ok());

        if let Ok(rd) = fs::read_dir(&sdir) {
            for e in rd.flatten() {
                let fnm = e.file_name().to_string_lossy().into_owned();
                let fp = e.path();
                let Ok(meta) = fs::symlink_metadata(&fp) else {
                    continue;
                };
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    if !mounts_clear {
                        continue;
                    }
                    let rm_dir = match &ct_re {
                        None => {
                            fnm.starts_with("cc-")
                                || fnm.starts_with("tmp-")
                                || fnm.starts_with("rt-")
                                || fnm.starts_with("mh-")
                                || fnm == "ns-stage"
                        }
                        Some(re) => re.is_match(&fnm) || (fnm == "ns-stage" && !other_live),
                    };
                    if rm_dir {
                        remove_dir_force(&fp);
                    }
                    continue;
                }
                if fnm.ends_with(".log") {
                    continue;
                }
                if !mounts_clear && fnm.starts_with("handler-ctx-") {
                    continue;
                }
                let rm = match slug {
                    None => {
                        fnm == "tile.js"
                            || fnm == "tile_state.json"
                            || fnm.starts_with("inst-")
                            || fnm.starts_with("env-")
                            || fnm.starts_with("userns-")
                            || fnm.starts_with("scope-")
                            || fnm.starts_with("coldclient-")
                            || fnm.starts_with("gspid-")
                            || fnm.starts_with("handler-ctx-")
                            || fnm.ends_with(".session")
                            || fnm.ends_with(".reaper.pid")
                    }
                    Some(s) => {
                        let direct = sess_re.as_ref().is_some_and(|r| r.is_match(&fnm))
                            || inst_re.as_ref().is_some_and(|r| r.is_match(&fnm))
                            || cold_re.as_ref().is_some_and(|r| r.is_match(&fnm))
                            || gspid_re.as_ref().is_some_and(|r| r.is_match(&fnm))
                            || scope_re.as_ref().is_some_and(|r| r.is_match(&fnm))
                            || fnm.strip_prefix(&format!("handler-ctx-{s}-")).and_then(|r| r.strip_suffix(".json")).is_some_and(|slot| matches!(slot, "1" | "2" | "3" | "4"));
                        if direct
                            || ((fnm == "tile.js" || fnm == "tile_state.json") && !other_live)
                        {
                            true
                        } else if (fnm.starts_with("inst-") || fnm.starts_with("env-"))
                            && fnm.ends_with(".json")
                        {
                            belongs_to_slug(&fp, s)
                        } else {
                            false
                        }
                    }
                };
                if rm {
                    let _ = fs::remove_file(&fp);
                }
            }
        }
    }

    // 10. Legacy /tmp/split-{tmp,rt,cc}-<uid>-... cleanup
    let uid = getuid().as_raw();
    let legacy_re = match slug {
        Some(s) => Regex::new(&format!(
            r"^split-(tmp|rt|cc)-{uid}-{}-[0-9]+$",
            regex::escape(s)
        ))
        .ok(),
        None => Regex::new(&format!(r"^split-(tmp|rt|cc)-{uid}-")).ok(),
    };
    if let Some(re) = legacy_re
        && let Ok(rd) = fs::read_dir("/tmp")
    {
        for e in rd.flatten() {
            let fnm = e.file_name().to_string_lossy().into_owned();
            if re.is_match(&fnm) {
                let p = e.path();
                if let Ok(m) = fs::symlink_metadata(&p)
                    && m.is_dir()
                    && !m.file_type().is_symlink()
                    && m.uid() == uid
                {
                    remove_dir_force(&p);
                }
            }
        }
    }

    if !rem_mounts.is_empty() || !rem_fuse.is_empty() {
        if !quiet {
            println!(
                "[split-stop] ERROR: Leftover mount/fuse detected: mounts={rem_mounts:?} fuse={rem_fuse:?}"
            );
        }
        return 1;
    }
    if !quiet {
        if used_lazy {
            println!("[split-stop] WARN: Used lazy unmount; background teardown may still be finishing.");
        } else {
            println!("[split-stop] Cleanup complete.");
        }
    }
    0
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: split-stop [game-slug]");
        return 0;
    }
    if args.iter().any(|a| a.starts_with('-')) || args.len() > 1 {
        println!("ERROR: Invalid argument. Usage: split-stop [game-slug]");
        return 1;
    }
    stop_game(args.first().map(String::as_str), false)
}

#[cfg(test)]
mod stop_hardening_tests {
    use super::*;

    #[test]
    fn read_bounded_no_symlink_rejects_symlinks_and_oversized_files() {
        let dir = std::env::temp_dir().join(format!("split-stop-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let small = dir.join("small.json");
        let big = dir.join("big.json");
        let link = dir.join("link.json");
        fs::write(&small, b"{}").expect("write small");
        fs::write(&big, vec![b'a'; 64]).expect("write big");
        std::os::unix::fs::symlink(&small, &link).expect("symlink");

        assert_eq!(read_bounded_no_symlink(&small, 16).as_deref(), Some(&b"{}"[..]));
        assert!(read_bounded_no_symlink(&big, 16).is_none());
        assert!(read_bounded_no_symlink(&link, 16).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kill_sig_checked_rejects_wrong_expected_start() {
        let mut child = std::process::Command::new("sleep")
            .arg("10")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id() as i32;
        let start = proc_starttime(pid).expect("child starttime");
        // Wrong expected_start must not signal the live child.
        kill_sig_checked(pid, Some(start + 1), Signal::SIGTERM);
        assert!(
            child.try_wait().expect("try_wait").is_none(),
            "child must survive a mismatched starttime check"
        );
        // Correct starttime signals through pidfd (or fallback) and the
        // child exits.
        kill_sig_checked(pid, Some(start), Signal::SIGTERM);
        let status = child.wait().expect("wait");
        assert!(!status.success(), "child should exit after SIGTERM");
    }

    #[test]
    fn tracked_userns_ids_for_handles_slug_and_slugless() {
        let dir = tempfile::tempdir().expect("td");
        fs::write(
            dir.path().join("userns-demo-game-1.json"),
            r#"{"userns_dev": 4, "userns_ino": 12345}"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("userns-other-2.json"),
            r#"{"userns_dev": 4, "userns_ino": 99999}"#,
        )
        .unwrap();

        assert_eq!(
            crate::run::session::tracked_userns_ids_for(dir.path(), Some("demo-game")),
            vec![(4, 12345)]
        );
        let all = crate::run::session::tracked_userns_ids_for(dir.path(), None);
        assert!(all.contains(&(4, 12345)));
        assert!(all.contains(&(4, 99999)));
    }
}
