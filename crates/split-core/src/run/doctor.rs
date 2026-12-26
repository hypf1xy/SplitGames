//! Pre-flight diagnostics (`split-run` doctor). Non-blocking advisory checks.

use super::cfg_str;
use super::prefix::{read_existing_steamid, stable_steamid};
use crate::sysutil::{base_dir, run_with_timeout, split_run_dir, which};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const OVERLAYFS_SAFE_OPTS: &str = "userxattr,index=off,metacopy=off,nfs_export=off";
pub const MIN_SAFE_FUSE_OVERLAYFS: (u32, u32, u32) = (1, 18, 0);
pub const MIN_SAFE_BWRAP: (u32, u32, u32) = (0, 12, 0);
pub const DEFAULT_KNOWN_ISSUES_TOML: &str = include_str!("../../../../data/known-issues.toml");

const MSDOS_SUPER_MAGIC: i64 = 0x4d44;
const EXFAT_SUPER_MAGIC: i64 = 0x2011_bab0;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KnownIssueMatch {
    pub id: String,
    pub severity: String,
    pub message: String,
    pub suggested_action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownIssueRule {
    pub id: String,
    pub match_gamescope: Option<String>,
    pub severity: String,
    pub message: String,
    pub suggested_action: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SystemDoctorReport {
    pub kernel_version: String,
    pub userns: bool,
    pub pivot_root: bool,
    pub empty_mntns_supported: bool,
    pub bwrap_version: Option<String>,
    pub bwrap_is_setuid: Option<bool>,
    pub bwrap_has_openat2: bool,
    pub overlayfs_tmpfs_userxattr_probe: bool,
    pub overlayfs_safe_opts: String,
    pub fuse_overlayfs: bool,
    pub fuse_overlayfs_version: Option<String>,
    pub umu_version: Option<String>,
    pub landlock_abi: Option<u32>,
    pub reflink_supported: bool,
    pub uinput: bool,
    pub pasta_version: Option<String>,
    pub netns: bool,
    pub systemd_version: Option<u32>,
    pub cgroup_v2: bool,
    pub gamescope_version: Option<String>,
    pub libei_ok: bool,
    pub ntsync: bool,
    pub vram_total_mb: Option<u64>,
    pub vram_used_mb: Option<u64>,
    pub known_issues: Vec<KnownIssueMatch>,
    pub warnings: Vec<String>,
}

pub(crate) fn parse_semver_triplet(raw: &str) -> Option<(u32, u32, u32)> {
    for token in raw.split_whitespace() {
        let trimmed = token.trim_start_matches('v');
        let mut parts = trimmed.split('.');
        let Ok(maj) = parts.next()?.parse::<u32>() else {
            continue;
        };
        let Ok(min) = parts.next()?.parse::<u32>() else {
            continue;
        };
        let patch_str = parts.next().unwrap_or("0");
        let patch_digits: String = patch_str.chars().take_while(|c| c.is_ascii_digit()).collect();
        let patch = patch_digits.parse::<u32>().unwrap_or(0);
        return Some((maj, min, patch));
    }
    None
}

fn parse_version_token(raw: &str) -> Option<String> {
    parse_semver_triplet(raw).map(|(a, b, c)| format!("{a}.{b}.{c}"))
}

fn strip_toml_quotes(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        return Err(format!("unsupported escape sequence '\\{other}' in known-issues.toml"));
                    }
                    None => return Err("trailing backslash in known-issues.toml string".to_owned()),
                }
            } else {
                out.push(ch);
            }
        }
        return Ok(out);
    }
    if let Some(inner) = trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Ok(inner.to_owned());
    }
    Err(format!("expected quoted string in known-issues.toml, got: {trimmed}"))
}

/// Parses the flat `[[issue]]` table format used by `data/known-issues.toml`.
pub fn parse_known_issues_toml(raw: &str) -> Result<Vec<KnownIssueRule>, String> {
    let mut rules = Vec::new();
    let mut current: Option<BTreeMap<String, String>> = None;

    let flush = |cur: Option<BTreeMap<String, String>>, out: &mut Vec<KnownIssueRule>| -> Result<(), String> {
        let Some(map) = cur else {
            return Ok(());
        };
        let id = map
            .get("id")
            .cloned()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "known-issues.toml [[issue]] missing required field 'id'".to_owned())?;
        let severity = map
            .get("severity")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "warn".to_owned());
        let message = map
            .get("message")
            .cloned()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("known-issues.toml issue '{id}' missing required field 'message'"))?;
        let suggested_action = map.get("suggested_action").cloned().unwrap_or_default();
        let match_gamescope = map.get("match_gamescope").cloned().filter(|s| !s.is_empty());
        out.push(KnownIssueRule {
            id,
            match_gamescope,
            severity,
            message,
            suggested_action,
        });
        Ok(())
    };

    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "[[issue]]" {
            flush(current.take(), &mut rules)?;
            current = Some(BTreeMap::new());
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!("known-issues.toml line {}: expected key = value", idx + 1));
        };
        let key = k.trim();
        let val = strip_toml_quotes(v)
            .map_err(|e| format!("known-issues.toml line {}: {e}", idx + 1))?;
        if let Some(ref mut map) = current {
            if !matches!(
                key,
                "id" | "match_gamescope" | "severity" | "message" | "suggested_action"
            ) {
                return Err(format!(
                    "known-issues.toml line {}: unknown issue field '{key}'",
                    idx + 1
                ));
            }
            map.insert(key.to_owned(), val);
        } else if key != "schema" {
            return Err(format!(
                "known-issues.toml line {}: unexpected top-level key '{key}'",
                idx + 1
            ));
        }
    }
    flush(current.take(), &mut rules)?;
    Ok(rules)
}

fn version_constraint_matches(ver: (u32, u32, u32), expr: &str) -> bool {
    let clauses = expr.split(',').map(str::trim).filter(|s| !s.is_empty());
    let mut saw_any = false;
    for clause in clauses {
        saw_any = true;
        let (op, rest) = if let Some(r) = clause.strip_prefix(">=") {
            (">=", r)
        } else if let Some(r) = clause.strip_prefix("<=") {
            ("<=", r)
        } else if let Some(r) = clause.strip_prefix("==") {
            ("=", r)
        } else if let Some(r) = clause.strip_prefix('=') {
            ("=", r)
        } else if let Some(r) = clause.strip_prefix('>') {
            (">", r)
        } else if let Some(r) = clause.strip_prefix('<') {
            ("<", r)
        } else {
            ("=", clause)
        };
        let Some(target) = parse_semver_triplet(rest.trim()) else {
            return false;
        };
        let ok = match op {
            "=" => ver == target,
            ">" => ver > target,
            ">=" => ver >= target,
            "<" => ver < target,
            "<=" => ver <= target,
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    saw_any
}

#[must_use]
pub fn match_known_issues(
    gamescope_version: Option<&str>,
    rules: &[KnownIssueRule],
) -> Vec<KnownIssueMatch> {
    let Some(gs_ver) = gamescope_version.and_then(parse_semver_triplet) else {
        return Vec::new();
    };
    rules
        .iter()
        .filter(|r| {
            r.match_gamescope
                .as_deref()
                .is_some_and(|expr| version_constraint_matches(gs_ver, expr))
        })
        .map(|r| KnownIssueMatch {
            id: r.id.clone(),
            severity: r.severity.clone(),
            message: r.message.clone(),
            suggested_action: r.suggested_action.clone(),
        })
        .collect()
}

fn load_known_issues_rules(base: Option<&Path>) -> Vec<KnownIssueRule> {
    let mut rules = parse_known_issues_toml(DEFAULT_KNOWN_ISSUES_TOML).unwrap_or_default();
    if let Some(b) = base {
        let user_fp = b.join("known-issues.toml");
        if let Some(raw) = read_small_regular_file(&user_fp)
            && let Ok(extra) = parse_known_issues_toml(&raw)
        {
            rules.extend(extra);
        }
    }
    rules
}

#[must_use]
pub fn collect_version_warnings(
    fuse_overlayfs_version: Option<&str>,
    bwrap_version: Option<&str>,
    bwrap_is_setuid: Option<bool>,
    known_issues: &[KnownIssueMatch],
) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(ver) = fuse_overlayfs_version.and_then(parse_semver_triplet)
        && ver < MIN_SAFE_FUSE_OVERLAYFS
    {
        warnings.push(format!(
            "fuse-overlayfs {}.{}.{} < 1.18.0 (vulnerable to CVE-2026-52791 and CVE-2026-77478); upgrade to fuse-overlayfs >= 1.18.",
            ver.0, ver.1, ver.2
        ));
    }
    if let Some(ver) = bwrap_version.and_then(parse_semver_triplet)
        && ver < MIN_SAFE_BWRAP
    {
        warnings.push(format!(
            "bwrap {}.{}.{} < 0.12.0 (vulnerable to CVE-2026-87766, CVSS 8.8); upgrade to bwrap >= 0.12.0 (0.13.1+ recommended).",
            ver.0, ver.1, ver.2
        ));
    }
    if bwrap_is_setuid == Some(true) {
        warnings.push(
            "bwrap is setuid-root (CVE-2026-41163 risk on older 0.11.x); prefer unprivileged userns / native backend."
                .to_owned(),
        );
    }
    for issue in known_issues {
        if issue.suggested_action.is_empty() {
            warnings.push(format!("[{}] {}", issue.id, issue.message));
        } else {
            warnings.push(format!(
                "[{}] {} {}",
                issue.id, issue.message, issue.suggested_action
            ));
        }
    }
    warnings
}

fn valid_proton_dir_check(d: &Path) -> bool {
    d.is_dir()
        && (d.join("proton").is_file()
            || d.join("bin/wine").is_file()
            || d.join("files/bin/wine").is_file())
}

/// Validates mandatory `umu-launcher 1.4.4+` launch inputs before invoking `umu-run`.
pub fn validate_umu_launch_env(
    game_id: &str,
    store: &str,
    proton_path: &Path,
) -> Result<(), String> {
    let gid = game_id.trim();
    if gid.is_empty() {
        return Err("Refusing to invoke umu-run: GAMEID is empty.".to_owned());
    }
    if gid.eq_ignore_ascii_case("umu-default") {
        return Err(
            "Refusing to invoke umu-run: GAMEID='umu-default' is forbidden; configure 'umu_gameid' or 'steam_appid'."
                .to_owned(),
        );
    }
    let st = store.trim();
    if st.is_empty() {
        return Err("Refusing to invoke umu-run: STORE is empty; configure 'umu_store'.".to_owned());
    }
    if st.eq_ignore_ascii_case("none") {
        return Err(
            "Refusing to invoke umu-run: STORE='none' is forbidden; configure a valid 'umu_store' (e.g. 'steam', 'gog', 'egs')."
                .to_owned(),
        );
    }
    if proton_path.as_os_str().is_empty() || !valid_proton_dir_check(proton_path) {
        return Err(format!(
            "Refusing to invoke umu-run: invalid PROTONPATH '{}'.",
            proton_path.display()
        ));
    }
    Ok(())
}

/// Resolves `(GAMEID, STORE)` from game config and env map without falling back to `umu-default` / `"none"`.
pub fn resolve_umu_gameid_and_store(
    cfg: &Map<String, Value>,
    env_d: &Map<String, Value>,
) -> Result<(String, String), String> {
    let env_gid = env_d
        .get("GAMEID")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let cfg_gid = cfg_str(cfg, "umu_gameid");
    let appid = cfg.get("steam_appid").and_then(|v| match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    });
    let (gid, from_steam_appid) = if !env_gid.is_empty() {
        (env_gid.to_owned(), false)
    } else if !cfg_gid.trim().is_empty() {
        (cfg_gid.trim().to_owned(), false)
    } else if let Some(aid) = appid {
        (format!("umu-{aid}"), true)
    } else {
        (String::new(), false)
    };

    let env_store = env_d
        .get("STORE")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let cfg_store = cfg_str(cfg, "umu_store");
    let store = if !env_store.is_empty() {
        env_store.to_owned()
    } else if !cfg_store.trim().is_empty() {
        cfg_store.trim().to_owned()
    } else if from_steam_appid {
        "steam".to_owned()
    } else {
        String::new()
    };

    Ok((gid, store))
}

#[must_use]
pub fn is_unsupported_fs_magic(magic: i64) -> bool {
    magic == MSDOS_SUPER_MAGIC || magic == EXFAT_SUPER_MAGIC
}

#[must_use]
pub fn detect_gpu_vram_mb() -> (Option<u64>, Option<u64>) {
    let Ok(rd) = fs::read_dir("/sys/class/drm") else {
        return (None, None);
    };
    let mut best: Option<(u64, Option<u64>)> = None;
    for entry in rd.flatten() {
        let name = entry.file_name();
        let ns = name.to_string_lossy();
        if !ns.starts_with("card") || ns.contains('-') {
            continue;
        }
        let dev = entry.path().join("device");
        let total_b = fs::read_to_string(dev.join("mem_info_vram_total"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok());
        let Some(total_b) = total_b else {
            continue;
        };
        let total_mb = total_b / (1024 * 1024);
        let used_mb = fs::read_to_string(dev.join("mem_info_vram_used"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| b / (1024 * 1024));
        if best.is_none_or(|(bt, _)| total_mb > bt) {
            best = Some((total_mb, used_mb));
        }
    }
    match best {
        Some((t, u)) => (Some(t), u),
        None => (None, None),
    }
}

#[must_use]
pub fn estimate_vram_warning(
    min_vram_mb: u64,
    players: usize,
    vram_total_mb: Option<u64>,
    vram_used_mb: Option<u64>,
) -> Option<String> {
    if min_vram_mb == 0 || players == 0 {
        return None;
    }
    let total_mb = vram_total_mb?;
    let need_mb = min_vram_mb.saturating_mul(players as u64);
    let avail_mb = vram_used_mb.map(|u| total_mb.saturating_sub(u)).unwrap_or(total_mb);
    if need_mb > avail_mb {
        Some(format!(
            "Estimated VRAM need {need_mb} MiB ({min_vram_mb} MiB x {players} players) exceeds available VRAM {avail_mb} MiB (total {total_mb} MiB)."
        ))
    } else {
        None
    }
}

fn run_version_cmd(bin: &Path, args: &[&str]) -> Option<String> {
    let out = run_with_timeout(Command::new(bin).args(args), Duration::from_secs(2))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&out.stderr).into_owned();
    }
    let first_line = text.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        None
    } else {
        Some(first_line.to_owned())
    }
}

fn probe_landlock_abi() -> Option<u32> {
    const LANDLOCK_CREATE_RULESET_VERSION: libc::c_uint = 1;
    let ver = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<libc::c_void>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    if ver > 0 {
        u32::try_from(ver).ok()
    } else {
        None
    }
}

fn probe_openat2_supported() -> bool {
    !matches!(
        rustix::fs::openat2(
            rustix::fs::CWD,
            ".",
            rustix::fs::OFlags::PATH | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
            rustix::fs::ResolveFlags::NO_MAGICLINKS,
        ),
        Err(rustix::io::Errno::NOSYS)
    )
}

fn run_ephemeral_ns_probe<F: FnOnce() -> i32>(f: F) -> bool {
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return false;
    }
    if pid == 0 {
        let code = f();
        unsafe { libc::_exit(code) };
    }
    let mut status: libc::c_int = 0;
    loop {
        let rc = unsafe { libc::waitpid(pid, &mut status, 0) };
        if rc == pid {
            return libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
        }
        if rc < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return false;
    }
}

fn write_all_raw(path_c: &CStr, data: &[u8]) -> bool {
    use std::os::fd::FromRawFd;
    let raw = unsafe { libc::open(path_c.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) };
    if raw < 0 {
        return false;
    }
    let _fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
    let mut off = 0usize;
    while off < data.len() {
        let n = unsafe {
            libc::write(
                raw,
                data[off..].as_ptr().cast::<libc::c_void>(),
                data.len() - off,
            )
        };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return false;
        }
        if n == 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

pub(crate) fn probe_userns() -> bool {
    if fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
        .map(|s| s.trim() == "0")
        .unwrap_or(false)
    {
        return false;
    }
    run_ephemeral_ns_probe(|| {
        let rc = unsafe { libc::unshare(libc::CLONE_NEWUSER) };
        if rc == 0 { 0 } else { 1 }
    })
}

fn probe_empty_mntns() -> bool {
    const UNSHARE_EMPTY_MNTNS: libc::c_int = 0x0010_0000;
    run_ephemeral_ns_probe(|| {
        if unsafe { libc::unshare(libc::CLONE_NEWUSER) } != 0 {
            return 1;
        }
        if unsafe { libc::unshare(UNSHARE_EMPTY_MNTNS) } == 0 {
            0
        } else {
            1
        }
    })
}

pub(crate) fn probe_pivot_root() -> bool {
    let Ok(tmp) = tempfile::Builder::new().prefix("sg_piv_").tempdir() else {
        return false;
    };
    let root_path = tmp.path().join("newroot");
    let old_path = root_path.join("oldroot");
    if fs::create_dir_all(&old_path).is_err() {
        return false;
    }
    let uid = rustix::process::getuid().as_raw();
    let gid = rustix::process::getgid().as_raw();
    let uid_map = format!("{uid} {uid} 1\n");
    let gid_map = format!("{gid} {gid} 1\n");
    let Ok(root_c) = CString::new(root_path.as_os_str().as_bytes()) else {
        return false;
    };
    let Ok(old_c) = CString::new(old_path.as_os_str().as_bytes()) else {
        return false;
    };
    let setgroups_c = c"/proc/self/setgroups";
    let uid_map_c = c"/proc/self/uid_map";
    let gid_map_c = c"/proc/self/gid_map";
    let tmpfs_c = c"tmpfs";
    let slash_c = c"/";
    let dot_c = c".";
    let old_rel_c = c"oldroot";

    run_ephemeral_ns_probe(move || {
        if unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) } != 0 {
            return 1;
        }
        let _ = write_all_raw(setgroups_c, b"deny\n");
        if !write_all_raw(uid_map_c, uid_map.as_bytes()) {
            return 1;
        }
        if !write_all_raw(gid_map_c, gid_map.as_bytes()) {
            return 1;
        }
        if unsafe {
            libc::mount(
                std::ptr::null(),
                slash_c.as_ptr(),
                std::ptr::null(),
                libc::MS_REC | libc::MS_SLAVE,
                std::ptr::null(),
            )
        } != 0
        {
            return 1;
        }
        if unsafe {
            libc::mount(
                tmpfs_c.as_ptr(),
                root_c.as_ptr(),
                tmpfs_c.as_ptr(),
                0,
                std::ptr::null(),
            )
        } != 0
        {
            return 1;
        }
        let _ = unsafe { libc::mkdir(old_c.as_ptr(), 0o700) };
        if unsafe { libc::chdir(root_c.as_ptr()) } != 0 {
            return 1;
        }
        if unsafe { libc::syscall(libc::SYS_pivot_root, dot_c.as_ptr(), old_rel_c.as_ptr()) } == 0
        {
            0
        } else {
            1
        }
    })
}

pub fn probe_tmpfs_userxattr() -> bool {
    let kernel_has_overlay = fs::read_to_string("/proc/filesystems")
        .map(|s| s.lines().any(|l| l.split_ascii_whitespace().last() == Some("overlay")))
        .unwrap_or(false);
    if !kernel_has_overlay {
        return false;
    }
    let candidate_parent = split_run_dir();
    let probe_dir = if candidate_parent.is_dir() {
        tempfile::Builder::new().prefix("sg_xattr_").tempdir_in(&candidate_parent)
    } else {
        tempfile::Builder::new().prefix("sg_xattr_").tempdir_in("/tmp")
    };
    let Ok(dir) = probe_dir else {
        return false;
    };
    let probe_file = dir.path().join("probe");
    if fs::write(&probe_file, b"1").is_err() {
        return false;
    }
    rustix::fs::setxattr(
        &probe_file,
        "user.splitgames_probe",
        b"1",
        rustix::fs::XattrFlags::empty(),
    )
    .is_ok()
}

fn probe_reflink_supported() -> bool {
    const FICLONE: libc::c_ulong = 0x4004_9409;
    let base = base_dir();
    let dir = if base.is_dir() {
        tempfile::Builder::new().prefix("sg_reflink_").tempdir_in(&base)
    } else {
        tempfile::Builder::new().prefix("sg_reflink_").tempdir_in("/tmp")
    };
    let Ok(dir) = dir else {
        return false;
    };
    let src_p = dir.path().join("src");
    let dst_p = dir.path().join("dst");
    if fs::write(&src_p, b"splitgames-reflink-probe").is_err() {
        return false;
    }
    let Ok(src) = fs::File::open(&src_p) else {
        return false;
    };
    let Ok(dst) = fs::File::create(&dst_p) else {
        return false;
    };
    use std::os::fd::AsRawFd;
    unsafe { libc::ioctl(dst.as_raw_fd(), FICLONE as _, src.as_raw_fd()) == 0 }
}

fn probe_libei_ok(gamescope_bin: Option<&Path>) -> bool {
    let common_libs = [
        "/usr/lib/libei.so.1",
        "/usr/lib/libei.so",
        "/usr/lib64/libei.so.1",
        "/usr/lib/x86_64-linux-gnu/libei.so.1",
        "/usr/lib/x86_64-linux-gnu/libei.so",
    ];
    if common_libs.iter().any(|p| Path::new(p).exists()) {
        return true;
    }
    let Some(bin) = gamescope_bin else {
        return false;
    };
    // Parse ELF DT_NEEDED directly via goblin instead of spawning `ldd`.
    let Ok(bytes) = fs::read(bin) else {
        return false;
    };
    match goblin::elf::Elf::parse(&bytes) {
        Ok(elf) => elf.libraries.iter().any(|lib| lib.contains("libei")),
        Err(_) => false,
    }
}

#[must_use]
pub fn collect_system_report() -> SystemDoctorReport {
    let kernel_version = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let bwrap_bin = which("bwrap");
    let bwrap_raw = bwrap_bin.as_deref().and_then(|b| run_version_cmd(b, &["--version"]));
    let bwrap_version = bwrap_raw.as_deref().and_then(parse_version_token);
    let bwrap_is_setuid = bwrap_bin
        .as_deref()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| (m.mode() & 0o4000) != 0);
    let openat2_ok = probe_openat2_supported();
    let bwrap_has_openat2 = openat2_ok
        && bwrap_version
            .as_deref()
            .and_then(parse_semver_triplet)
            .is_some_and(|v| v >= (0, 13, 1));

    let pasta_version = which("pasta")
        .as_deref()
        .and_then(|b| run_version_cmd(b, &["--version"]))
        .and_then(|raw| parse_version_token(&raw).or(Some(raw)));

    let systemd_version = which("systemctl")
        .as_deref()
        .and_then(|b| run_version_cmd(b, &["--version"]))
        .and_then(|line| {
            line.split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<u32>().ok())
        });

    let gs_bin = if Path::new("/usr/bin/gamescope").is_file() {
        Some(PathBuf::from("/usr/bin/gamescope"))
    } else {
        which("gamescope")
    };
    let gamescope_version = gs_bin
        .as_deref()
        .and_then(|b| run_version_cmd(b, &["--version"]))
        .and_then(|raw| parse_version_token(&raw).or(Some(raw)));
    let libei_ok = probe_libei_ok(gs_bin.as_deref());

    let fuse_bin = which("fuse-overlayfs");
    let fuse_overlayfs_version = fuse_bin
        .as_deref()
        .and_then(|b| run_version_cmd(b, &["--version"]))
        .and_then(|raw| parse_version_token(&raw).or(Some(raw)));

    let lutris_umu = crate::sysutil::home_dir().join(".local/share/lutris/runtime/umu/umu-run");
    let umu_bin = if lutris_umu.is_file() {
        Some(lutris_umu)
    } else {
        which("umu-run")
    };
    let umu_version = umu_bin
        .as_deref()
        .and_then(|b| run_version_cmd(b, &["--version"]))
        .and_then(|raw| parse_version_token(&raw).or(Some(raw)));

    let uinput = Path::new("/dev/uinput").exists()
        && fs::OpenOptions::new().write(true).open("/dev/uinput").is_ok();
    let netns = (1..=4).all(|slot| Path::new(&format!("/run/netns/split-p{slot}")).exists());
    let (vram_total_mb, vram_used_mb) = detect_gpu_vram_mb();
    let rules = load_known_issues_rules(Some(&base_dir()));
    let known_issues = match_known_issues(gamescope_version.as_deref(), &rules);
    let warnings = collect_version_warnings(
        fuse_overlayfs_version.as_deref(),
        bwrap_version.as_deref(),
        bwrap_is_setuid,
        &known_issues,
    );

    SystemDoctorReport {
        kernel_version,
        userns: probe_userns(),
        pivot_root: probe_pivot_root(),
        empty_mntns_supported: probe_empty_mntns(),
        bwrap_version,
        bwrap_is_setuid,
        bwrap_has_openat2,
        overlayfs_tmpfs_userxattr_probe: probe_tmpfs_userxattr(),
        overlayfs_safe_opts: OVERLAYFS_SAFE_OPTS.to_owned(),
        fuse_overlayfs: fuse_bin.is_some(),
        fuse_overlayfs_version,
        umu_version,
        landlock_abi: probe_landlock_abi(),
        reflink_supported: probe_reflink_supported(),
        uinput,
        pasta_version,
        netns,
        systemd_version,
        cgroup_v2: Path::new("/sys/fs/cgroup/cgroup.controllers").exists(),
        gamescope_version,
        libei_ok,
        ntsync: Path::new("/dev/ntsync").exists(),
        vram_total_mb,
        vram_used_mb,
        known_issues,
        warnings,
    }
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!("Usage: splitgames doctor [--json]");
        return 0;
    }
    let json_mode = args.iter().any(|a| a == "--json");
    let report = collect_system_report();
    if json_mode {
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("[split-doctor] JSON serialization error: {e}");
                return 1;
            }
        }
    } else {
        println!("kernel_version: {}", report.kernel_version);
        println!("userns: {}", report.userns);
        println!("pivot_root: {}", report.pivot_root);
        println!("empty_mntns_supported: {}", report.empty_mntns_supported);
        println!(
            "bwrap: {} (setuid={:?}, openat2={})",
            report.bwrap_version.as_deref().unwrap_or("missing"),
            report.bwrap_is_setuid,
            report.bwrap_has_openat2
        );
        println!(
            "overlayfs_tmpfs_userxattr_probe: {} ({})",
            report.overlayfs_tmpfs_userxattr_probe, report.overlayfs_safe_opts
        );
        println!(
            "fuse_overlayfs: {} ({})",
            report.fuse_overlayfs,
            report.fuse_overlayfs_version.as_deref().unwrap_or("missing")
        );
        println!(
            "umu: {}",
            report.umu_version.as_deref().unwrap_or("missing")
        );
        println!("landlock_abi: {:?}", report.landlock_abi);
        println!("reflink_supported: {}", report.reflink_supported);
        println!("uinput: {}", report.uinput);
        println!(
            "pasta: {} | netns: {}",
            report.pasta_version.as_deref().unwrap_or("missing"),
            report.netns
        );
        println!(
            "systemd: {:?} | cgroup_v2: {}",
            report.systemd_version, report.cgroup_v2
        );
        println!(
            "gamescope: {} | libei_ok: {} | ntsync: {}",
            report.gamescope_version.as_deref().unwrap_or("missing"),
            report.libei_ok,
            report.ntsync
        );
        if let Some(total) = report.vram_total_mb {
            let used = report.vram_used_mb.unwrap_or(0);
            println!("vram: {used}/{total} MiB used");
        }
        for w in &report.warnings {
            println!("WARN: {w}");
        }
    }
    0
}

const RELAY_HOST_IP: &str = "10.200.1.1";
const PLUTONIUM_MIN_SAFE_REV: u64 = 5202; // r5202 (2026-01-05) derives LAN GUID from username hash
const MAX_SCAN_FILE_BYTES: u64 = 256 * 1024;
const MAX_TOP_LEVEL_FILES: usize = 64;
const MAX_OVERLAY_ENTRIES: usize = 1024;
const MAX_JSON_DEPTH: usize = 8;

pub(super) struct DoctorCtx<'a> {
    pub cfg: &'a Map<String, Value>,
    pub base: &'a Path,
    pub game_dir: &'a Path,
    pub slug: &'a str,
    pub players: usize,
    pub prof_names: &'a [String],
    pub native: bool,
    pub use_netns: bool,
}

pub(super) fn run_preflight_warnings(ctx: &DoctorCtx<'_>) {
    for msg in collect_warnings(ctx) {
        println!("  [WARN] [doctor] {msg}");
    }
}

pub(super) fn collect_warnings(ctx: &DoctorCtx<'_>) -> Vec<String> {
    collect_warnings_inner(ctx, None)
}

fn collect_warnings_inner(ctx: &DoctorCtx<'_>, overlay_userxattr_ok: Option<bool>) -> Vec<String> {
    let mut warnings = Vec::new();
    check_relay_ip_hooks(ctx, &mut warnings);
    check_plutonium_revision(ctx, &mut warnings);
    check_duplicate_ids(ctx, &mut warnings);
    check_filesystem_and_overlay(ctx, overlay_userxattr_ok, &mut warnings);
    let min_vram_mb = ctx
        .cfg
        .get("min_vram_mb")
        .and_then(|v| match v {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim().parse::<u64>().ok(),
            _ => None,
        })
        .unwrap_or(0);
    if min_vram_mb > 0 {
        let (total_mb, used_mb) = detect_gpu_vram_mb();
        if let Some(w) = estimate_vram_warning(min_vram_mb, ctx.players, total_mb, used_mb) {
            warnings.push(w);
        }
    }
    warnings
}

fn check_filesystem_and_overlay(
    ctx: &DoctorCtx<'_>,
    overlay_userxattr_ok: Option<bool>,
    warnings: &mut Vec<String>,
) {
    let mut checked = BTreeSet::new();
    for path in [ctx.game_dir, ctx.base] {
        if !path.exists() || !checked.insert(path.to_path_buf()) {
            continue;
        }
        if let Ok(st) = rustix::fs::statfs(path)
            && is_unsupported_fs_magic(st.f_type)
        {
            warnings.push(format!(
                "Path '{}' resides on a FAT32/exFAT filesystem (no POSIX xattr/symlink/hardlink support); overlayfs and Wine prefixes may fail.",
                path.display()
            ));
        }
    }
    let no_ovl = ctx
        .cfg
        .get("no_overlay")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ovl_ok = overlay_userxattr_ok.unwrap_or_else(probe_tmpfs_userxattr);
    if !no_ovl && !ovl_ok {
        warnings.push(
            "Unprivileged kernel overlayfs probe failed; falling back to fuse-overlayfs (>= 1.18 recommended)."
                .to_owned(),
        );
    }
}

fn contains_relay_ip(text: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = RELAY_HOST_IP.as_bytes();
    let mut start = 0;
    while let Some(rel) = text[start..].find(RELAY_HOST_IP) {
        let pos = start + rel;
        let before_ok = pos == 0 || !bytes[pos - 1].is_ascii_digit() && bytes[pos - 1] != b'.';
        let after = pos + needle.len();
        let after_ok =
            after >= bytes.len() || !bytes[after].is_ascii_digit() && bytes[after] != b'.';
        if before_ok && after_ok {
            return true;
        }
        start = pos + needle.len();
    }
    false
}

fn read_small_regular_file(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_SCAN_FILE_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn is_script_or_cfg_ext(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("py" | "sh" | "json" | "cfg" | "ini")
    )
}

fn is_hook_script_str(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.ends_with(".py") || low.ends_with(".sh")
}

fn push_resolved_hook(out: &mut BTreeSet<PathBuf>, raw: &str, bases: &[&Path]) {
    let p = Path::new(raw);
    if p.is_absolute() {
        out.insert(p.to_path_buf());
        return;
    }
    for b in bases {
        let cand = b.join(p);
        if cand.exists() {
            out.insert(cand);
        }
    }
}

fn scan_json_value(
    v: &Value,
    depth: usize,
    bases: &[&Path],
    script_refs: &mut BTreeSet<PathBuf>,
    found_ip: &mut bool,
) {
    if depth > MAX_JSON_DEPTH {
        return;
    }
    match v {
        Value::String(s) => {
            if contains_relay_ip(s) {
                *found_ip = true;
            }
            if is_hook_script_str(s) {
                push_resolved_hook(script_refs, s.trim(), bases);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                scan_json_value(item, depth + 1, bases, script_refs, found_ip);
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                scan_json_value(val, depth + 1, bases, script_refs, found_ip);
            }
        }
        _ => {}
    }
}

fn check_relay_ip_hooks(ctx: &DoctorCtx<'_>, warnings: &mut Vec<String>) {
    if ctx.use_netns {
        return;
    }

    let mut cfg_hits = Vec::new();
    let mut candidate_files = BTreeSet::new();
    let handlers_dir = ctx.base.join("handlers");
    let base_dirs = [ctx.game_dir, handlers_dir.as_path()];

    for key in ["args", "env"] {
        if let Some(val) = ctx.cfg.get(key) {
            let mut found_ip = false;
            scan_json_value(val, 0, &base_dirs, &mut candidate_files, &mut found_ip);
            if found_ip {
                cfg_hits.push(key.to_string());
            }
        }
    }
    for (k, val) in ctx.cfg {
        if matches!(
            k.as_str(),
            "args" | "env" | "name" | "exe" | "cwd" | "dir" | "game_dir" | "steam_runtime"
        ) {
            continue;
        }
        if matches!(k.as_str(), "handler" | "handler_file" | "pre_hook" | "post_hook" | "hook" | "hooks")
            && let Some(s) = val.as_str()
        {
            push_resolved_hook(&mut candidate_files, s.trim(), &base_dirs);
        }
        let mut found_ip = false;
        scan_json_value(val, 0, &base_dirs, &mut candidate_files, &mut found_ip);
        if found_ip {
            cfg_hits.push(k.clone());
        }
    }

    if !cfg_hits.is_empty() {
        cfg_hits.sort();
        cfg_hits.dedup();
        warnings.push(format!(
            "Game config ({}) references {RELAY_HOST_IP} while netns=false. Enable netns or update the config.",
            cfg_hits.join(", ")
        ));
    }

    let h_cfg = cfg_str(ctx.cfg, "handler");
    if !h_cfg.is_empty() {
        push_resolved_hook(&mut candidate_files, &h_cfg, &base_dirs);
    }
    for extra in [
        ctx.game_dir.join("handler.json"),
        handlers_dir.join(format!("{}.json", ctx.slug)),
        handlers_dir.join(format!("{}.py", ctx.slug)),
        handlers_dir.join(format!("{}.sh", ctx.slug)),
    ] {
        if extra.exists() {
            candidate_files.insert(extra);
        }
    }

    if let Ok(rd) = fs::read_dir(ctx.game_dir) {
        let mut count = 0usize;
        for entry in rd.flatten() {
            if count >= MAX_TOP_LEVEL_FILES {
                break;
            }
            let p = entry.path();
            if let Ok(ft) = entry.file_type()
                && !ft.is_symlink()
                && ft.is_file()
                && is_script_or_cfg_ext(&p)
            {
                candidate_files.insert(p);
                count += 1;
            }
        }
    }

    let mut visited = BTreeSet::new();
    let mut queue: Vec<PathBuf> = candidate_files.into_iter().collect();
    while let Some(path) = queue.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let Some(content) = read_small_regular_file(&path) else {
            continue;
        };
        if contains_relay_ip(&content) {
            warnings.push(format!(
                "Hook/config file '{}' references {RELAY_HOST_IP} while netns=false. Enable netns or update the hook.",
                path.display()
            ));
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && let Ok(val) = serde_json::from_str::<Value>(&content)
        {
            let parent = path.parent().unwrap_or(ctx.game_dir);
            let nested_bases = [parent, ctx.game_dir, handlers_dir.as_path()];
            let mut nested_refs = BTreeSet::new();
            let mut ignored_ip = false;
            scan_json_value(&val, 0, &nested_bases, &mut nested_refs, &mut ignored_ip);
            for np in nested_refs {
                if !visited.contains(&np) {
                    queue.push(np);
                }
            }
        }
    }
}

fn parse_revision(val: &Value) -> Option<u64> {
    match val {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn check_plutonium_revision(ctx: &DoctorCtx<'_>, warnings: &mut Vec<String>) {
    if ctx.use_netns {
        return;
    }

    let mut checked = BTreeSet::new();
    for i in 0..ctx.players {
        let slot = i + 1;
        let pname = ctx
            .prof_names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Player{slot}"));
        let p_ovl = ctx.game_dir.join(format!("overlay_p{slot}"));
        let mut candidates = vec![
            ctx.base
                .join("profiles")
                .join(&pname)
                .join("windata/AppData/Local/Plutonium/info.json"),
            p_ovl.join("Plutonium/info.json"),
            p_ovl.join("plutonium/info.json"),
            ctx.game_dir.join("overlay/Plutonium/info.json"),
            ctx.game_dir.join("overlay/plutonium/info.json"),
            ctx.game_dir.join("Plutonium/info.json"),
            ctx.game_dir.join("plutonium/info.json"),
        ];
        if !ctx.native {
            candidates.insert(
                0,
                ctx.base
                    .join("prefixes")
                    .join(ctx.slug)
                    .join(format!("p{slot}"))
                    .join("drive_c/users/steamuser/AppData/Local/Plutonium/info.json"),
            );
        }

        for path in candidates {
            if !checked.insert(path.clone()) {
                continue;
            }
            let Some(raw) = read_small_regular_file(&path) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if let Some(rev) = v.get("revision").and_then(parse_revision)
                && rev < PLUTONIUM_MIN_SAFE_REV
            {
                warnings.push(format!(
                    "P{slot} ({pname}) Plutonium revision {rev} < {PLUTONIUM_MIN_SAFE_REV} with netns=false (random LAN GUID can cause 'You are already connected to the server.'). Update Plutonium to r{PLUTONIUM_MIN_SAFE_REV}+ or enable netns."
                ));
            }
        }
    }
}

fn read_eos_ids(raw: &str) -> (Option<String>, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return (None, None);
    };
    let user = v
        .get("EOSEmu")
        .and_then(|e| e.get("User"))
        .and_then(Value::as_object);
    let epic = user
        .and_then(|u| u.get("EpicId"))
        .or_else(|| v.get("epicid"))
        .or_else(|| v.get("EpicId"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let puid = user
        .and_then(|u| u.get("ProductUserId"))
        .or_else(|| v.get("productuserid"))
        .or_else(|| v.get("ProductUserId"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    (epic, puid)
}

fn collect_slot_eos_ids(p_ovl: &Path) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut epics = BTreeSet::new();
    let mut puids = BTreeSet::new();
    if !p_ovl.is_dir() {
        return (epics, puids);
    }

    let mut stack = vec![p_ovl.to_path_buf()];
    let mut seen_entries = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            seen_entries += 1;
            if seen_entries > MAX_OVERLAY_ENTRIES {
                return (epics, puids);
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            let fnm = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if fnm == "nemirtingasepicemu.json"
                && let Some(raw) = read_small_regular_file(&p)
            {
                let (ep, pu) = read_eos_ids(&raw);
                if let Some(ep) = ep {
                    epics.insert(ep);
                }
                if let Some(pu) = pu {
                    puids.insert(pu);
                }
            }
        }
    }
    (epics, puids)
}

fn format_slots(slots: &[(usize, String)]) -> String {
    slots
        .iter()
        .map(|(slot, pname)| format!("P{slot} ({pname})"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn check_duplicate_ids(ctx: &DoctorCtx<'_>, warnings: &mut Vec<String>) {
    let mut steam_map: BTreeMap<u64, Vec<(usize, String)>> = BTreeMap::new();
    let mut epic_map: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    let mut puid_map: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();

    for i in 0..ctx.players {
        let slot = i + 1;
        let pname = ctx
            .prof_names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Player{slot}"));
        let prof_dir = ctx.base.join("profiles").join(&pname);
        let gse_ini = prof_dir.join("steam/settings/configs.user.ini");
        let win_ini = prof_dir.join("windata/AppData/Roaming/GSE Saves/settings/configs.user.ini");
        let lin_ini = prof_dir.join("linuxdata/home/.local/share/GSE Saves/settings/configs.user.ini");
        let sid = read_existing_steamid(&[gse_ini, win_ini, lin_ini])
            .unwrap_or_else(|| stable_steamid(&pname));
        steam_map.entry(sid).or_default().push((slot, pname.clone()));

        let p_ovl = ctx.game_dir.join(format!("overlay_p{slot}"));
        let (epics, puids) = collect_slot_eos_ids(&p_ovl);
        for ep in epics {
            epic_map.entry(ep).or_default().push((slot, pname.clone()));
        }
        for pu in puids {
            puid_map.entry(pu).or_default().push((slot, pname.clone()));
        }
    }

    for (sid, owners) in steam_map {
        if owners.len() > 1 {
            warnings.push(format!(
                "Duplicate SteamID {sid} across active players: {}. Give each profile a unique account_steamid in configs.user.ini.",
                format_slots(&owners)
            ));
        }
    }
    for (ep, owners) in epic_map {
        if owners.len() > 1 {
            warnings.push(format!(
                "Duplicate EOS EpicId '{ep}' across active players: {}. Run: split-upgrade {}",
                format_slots(&owners),
                ctx.slug
            ));
        }
    }
    for (pu, owners) in puid_map {
        if owners.len() > 1 {
            warnings.push(format!(
                "Duplicate EOS ProductUserId '{pu}' across active players: {}. Run: split-upgrade {}",
                format_slots(&owners),
                ctx.slug
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn mk_ctx<'a>(
        cfg: &'a Map<String, Value>,
        base: &'a Path,
        game_dir: &'a Path,
        prof_names: &'a [String],
        use_netns: bool,
    ) -> DoctorCtx<'a> {
        DoctorCtx {
            cfg,
            base,
            game_dir,
            slug: "test-game",
            players: prof_names.len(),
            prof_names,
            native: false,
            use_netns,
        }
    }

    #[test]
    fn warns_on_hook_referencing_relay_ip_without_netns() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("bo2_res_hook.py"), "SERVER = '10.200.1.1'\n").unwrap();
        fs::write(game_dir.join("other.py"), "OTHER = '10.200.1.10'\n").unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string(), "Player2".to_string()];

        let w_off = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, false), Some(true));
        assert_eq!(w_off.len(), 1);
        assert!(w_off[0].contains("bo2_res_hook.py"));
        assert!(w_off[0].contains("10.200.1.1"));

        let w_on = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, true), Some(true));
        assert!(w_on.is_empty());
    }

    #[test]
    fn warns_on_old_plutonium_revision_without_netns() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        let p1_info = base.join("prefixes/test-game/p1/drive_c/users/steamuser/AppData/Local/Plutonium/info.json");
        let p2_info = base.join("prefixes/test-game/p2/drive_c/users/steamuser/AppData/Local/Plutonium/info.json");
        fs::create_dir_all(p1_info.parent().unwrap()).unwrap();
        fs::create_dir_all(p2_info.parent().unwrap()).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(&p1_info, r#"{"revision": 5201}"#).unwrap();
        fs::write(&p2_info, r#"{"revision": 5202}"#).unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string(), "Player2".to_string()];

        let w_off = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, false), Some(true));
        assert_eq!(w_off.len(), 1);
        assert!(w_off[0].contains("5201"));

        let w_on = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, true), Some(true));
        assert!(w_on.is_empty());
    }

    #[test]
    fn warns_on_duplicate_steamid_and_eos_ids_across_slots() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        for p in ["Player1", "Player2"] {
            let ini = base.join("profiles").join(p).join("steam/settings/configs.user.ini");
            fs::create_dir_all(ini.parent().unwrap()).unwrap();
            fs::write(
                &ini,
                "[user::general]\naccount_name=X\naccount_steamid=76561198123456789\n",
            )
            .unwrap();
        }
        let ov1_a = game_dir.join("overlay_p1/a/NemirtingasEpicEmu.json");
        let ov1_b = game_dir.join("overlay_p1/b/NemirtingasEpicEmu.json");
        let ov2 = game_dir.join("overlay_p2/a/NemirtingasEpicEmu.json");
        for p in [&ov1_a, &ov1_b, &ov2] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        let eos_new = json!({"EOSEmu": {"User": {"EpicId": "AAA1", "ProductUserId": "BBB1"}}}).to_string();
        let eos_old = json!({"epicid": "aaa1", "productuserid": "ccc2"}).to_string();
        fs::write(&ov1_a, &eos_new).unwrap();
        fs::write(&ov1_b, &eos_new).unwrap(); // same-slot copy must not false-positive
        fs::write(&ov2, &eos_old).unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string(), "Player2".to_string()];
        let warnings = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, true), Some(true));
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().any(|w| w.contains("Duplicate SteamID 76561198123456789")));
        assert!(warnings.iter().any(|w| w.contains("Duplicate EOS EpicId 'aaa1'")));
    }

    #[test]
    fn skips_symlink_hook_files() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        let secret = dir.path().join("outside.py");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(&secret, "HOST = '10.200.1.1'\n").unwrap();
        std::os::unix::fs::symlink(&secret, game_dir.join("link_hook.py")).unwrap();

        let cfg = Map::new();
        let profs = vec!["Player1".to_string()];
        let warnings = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, false), Some(true));
        assert!(warnings.is_empty());
    }

    #[test]
    fn system_doctor_report_serializes_all_required_fields() {
        let report = collect_system_report();
        let val = serde_json::to_value(&report).expect("serialize report");
        let obj = val.as_object().expect("json object");
        for key in [
            "kernel_version",
            "userns",
            "pivot_root",
            "empty_mntns_supported",
            "bwrap_version",
            "bwrap_is_setuid",
            "bwrap_has_openat2",
            "overlayfs_tmpfs_userxattr_probe",
            "overlayfs_safe_opts",
            "fuse_overlayfs",
            "fuse_overlayfs_version",
            "umu_version",
            "landlock_abi",
            "reflink_supported",
            "uinput",
            "pasta_version",
            "netns",
            "systemd_version",
            "cgroup_v2",
            "gamescope_version",
            "libei_ok",
            "ntsync",
            "vram_total_mb",
            "vram_used_mb",
            "known_issues",
            "warnings",
        ] {
            assert!(obj.contains_key(key), "missing key {key} in doctor json");
        }
        assert_eq!(report.overlayfs_safe_opts, OVERLAYFS_SAFE_OPTS);
    }

    #[test]
    fn warns_on_vulnerable_fuse_overlayfs_and_bwrap_versions() {
        let old_w = collect_version_warnings(Some("1.17.1"), Some("0.11.0"), Some(false), &[]);
        assert!(old_w.iter().any(|w| w.contains("CVE-2026-52791") && w.contains("CVE-2026-77478")));
        assert!(old_w.iter().any(|w| w.contains("CVE-2026-87766") && w.contains("8.8")));

        let ok_w = collect_version_warnings(Some("1.18.0"), Some("0.12.0"), Some(false), &[]);
        assert!(ok_w.is_empty());
    }

    #[test]
    fn known_issues_toml_matches_gamescope_regressions() {
        let rules = parse_known_issues_toml(DEFAULT_KNOWN_ISSUES_TOML).expect("parse known-issues");
        let m_316 = match_known_issues(Some("3.16.30"), &rules);
        assert_eq!(m_316.len(), 1);
        assert!(m_316[0].message.contains("#2439"));
        assert!(m_316[0].suggested_action.contains("3.17.2/3.17.4+"));

        let m_317 = match_known_issues(Some("3.17.0"), &rules);
        assert_eq!(m_317.len(), 2);
        assert!(m_317.iter().any(|m| m.message.contains("#2540")));
        assert!(m_317.iter().any(|m| m.message.contains("#2610") && m.message.contains("#2611")));

        assert!(match_known_issues(Some("3.17.2"), &rules).is_empty());
        assert!(match_known_issues(Some("3.17.4"), &rules).is_empty());
    }

    #[test]
    fn umu_launch_validation_blocks_default_none_and_bad_proton() {
        let dir = tempdir().unwrap();
        let valid_proton = dir.path().join("GE-Proton");
        fs::create_dir_all(&valid_proton).unwrap();
        fs::write(valid_proton.join("proton"), "#!/bin/sh\n").unwrap();

        assert!(validate_umu_launch_env("umu-default", "steam", &valid_proton).is_err());
        assert!(validate_umu_launch_env("", "steam", &valid_proton).is_err());
        assert!(validate_umu_launch_env("umu-1966720", "none", &valid_proton).is_err());
        assert!(validate_umu_launch_env("umu-1966720", "", &valid_proton).is_err());
        assert!(validate_umu_launch_env("umu-1966720", "steam", &dir.path().join("missing")).is_err());
        assert!(validate_umu_launch_env("umu-1966720", "steam", &valid_proton).is_ok());

        let mut cfg = Map::new();
        let env_d = Map::new();
        let (gid, st) = resolve_umu_gameid_and_store(&cfg, &env_d).unwrap();
        assert!(validate_umu_launch_env(&gid, &st, &valid_proton).is_err());

        cfg.insert("steam_appid".into(), json!(480));
        let (gid2, st2) = resolve_umu_gameid_and_store(&cfg, &env_d).unwrap();
        assert_eq!(gid2, "umu-480");
        assert_eq!(st2, "steam");
        assert!(validate_umu_launch_env(&gid2, &st2, &valid_proton).is_ok());

        cfg.insert("umu_store".into(), json!("none"));
        let (gid3, st3) = resolve_umu_gameid_and_store(&cfg, &env_d).unwrap();
        assert!(validate_umu_launch_env(&gid3, &st3, &valid_proton).is_err());

        let mut cfg_nonsteam = Map::new();
        cfg_nonsteam.insert("umu_gameid".into(), json!("umu-custom-123"));
        let (gid4, st4) = resolve_umu_gameid_and_store(&cfg_nonsteam, &env_d).unwrap();
        assert_eq!(gid4, "umu-custom-123");
        assert_eq!(st4, "");
        assert!(validate_umu_launch_env(&gid4, &st4, &valid_proton).is_err());
    }

    #[test]
    fn filesystem_magic_and_vram_budget_checks() {
        assert!(is_unsupported_fs_magic(MSDOS_SUPER_MAGIC));
        assert!(is_unsupported_fs_magic(EXFAT_SUPER_MAGIC));
        assert!(!is_unsupported_fs_magic(0xef53)); // ext4
        assert!(!is_unsupported_fs_magic(0x0102_1994)); // tmpfs

        assert!(estimate_vram_warning(4096, 2, Some(8192), Some(2048)).is_some());
        assert!(estimate_vram_warning(2048, 2, Some(8192), Some(2048)).is_none());
        assert!(estimate_vram_warning(4096, 2, None, None).is_none());
        assert!(estimate_vram_warning(0, 4, Some(1024), Some(1024)).is_none());

        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let game_dir = dir.path().join("game");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        let cfg = Map::new();
        let profs = vec!["Player1".to_string()];
        let ovl_fail = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, true), Some(false));
        assert!(ovl_fail.iter().any(|w| w.contains("Unprivileged kernel overlayfs probe failed")));
        let ovl_ok = collect_warnings_inner(&mk_ctx(&cfg, &base, &game_dir, &profs, true), Some(true));
        assert!(ovl_ok.iter().all(|w| !w.contains("overlayfs")));
    }
}
