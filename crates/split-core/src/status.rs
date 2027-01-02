use crate::atomic::atomic_write_bytes;
use crate::layout::MonitorRect;
use crate::paths::SplitPaths;
use crate::sysutil::resolve_tool;
use crate::validate::{valid_slug, valid_steamid64, validate_profiles};
use nix::unistd::{AccessFlags, access};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

pub const SKIP_COMM: &[&str] = &[
    "lutris",
    "fish",
    "zsh",
    "konsole",
    "kwin_wayland",
    "systemd",
    "fuse-overlayfs",
    "fusermount3",
    "game-performance",
    "game-performanc",
    "systemd-inhibit",
    "powerprofilesctl",
    "powerprofilesct",
    "tlpctl",
];

pub const SKIP_SCRIPTS: &[&str] = &[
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
];

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct SessionInfo {
    pub pids: u32,
    pub mounts: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ComponentStatus {
    pub goldberg_nucleus: bool,
    pub releaselinux: bool,
    pub umu_run: bool,
    pub gamescope: bool,
    pub fuse_overlayfs: bool,
    pub bwrap: bool,
    pub pactl: bool,
    pub uinput: bool,
    pub pasta: bool,
    pub gs_evdev: bool,
    pub userns_ok: bool,
    pub sunshine: bool,
    pub gptokeyb: bool,
    pub br_snooping: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemSnapshot {
    pub fp: Vec<String>,
    pub pads: Option<Vec<Value>>,
    pub sessions: BTreeMap<String, SessionInfo>,
    pub svcs: BTreeMap<String, String>,
    pub mem_avail_gib: f64,
    pub mem_total_gib: f64,
    pub comp: ComponentStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct LutrisGame {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub runner: String,
    pub configpath: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileInfo {
    pub name: String,
    pub steamid: String,
    pub saves: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogSource {
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioSink {
    pub name: String,
    pub desc: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct KbmDevice {
    pub event: String,
    pub kind: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HandlerEntry {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct LaunchArgs {
    pub slug: String,
    pub players: u8,
    pub vertical_2p: bool,
    pub force_split: bool,
    pub no_split: bool,
    pub use_gamescope: bool,
    pub netns_ovr: Option<bool>,
    pub iso_dbus_ovr: Option<bool>,
    pub exp_wl_ovr: Option<bool>,
    pub iso_dev_ovr: Option<bool>,
    pub wm_ovr: String,
    pub mon_ovr: Option<i32>,
    pub pads_override: Option<Vec<i32>>,
}

/// `core.py::clean_env()` eşleniği: lutris runtime `LD_LIBRARY_PATH` ve oyun/Qt override env'lerini temizler.
pub fn clean_env() -> BTreeMap<String, String> {
    const DROP_KEYS: &[&str] = &[
        "SPLIT_SESSION",
        "SPLIT_GAME",
        "SPLIT_SANDBOX_BACKEND",
        "SPLIT_LANDLOCK",
        "SPLIT_GAMESCOPE_BIN",
        "SPLIT_NS_HELPER",
        "MANGOHUD",
        "MANGOHUD_CONFIG",
        "MANGOHUD_CONFIGFILE",
        "MANGOHUD_DLSYM",
        "ENABLE_VKBASALT",
        "ENABLE_GAMESCOPE_WSI",
        "LD_PRELOAD",
        "LD_AUDIT",
        "BASH_ENV",
        "ENV",
        "GCONV_PATH",
        "QT_QPA_PLATFORM",
        "QT_STYLE_OVERRIDE",
        "QT_PLUGIN_PATH",
        "QT_QPA_PLATFORM_PLUGIN_PATH",
        "QML_IMPORT_PATH",
        "QML2_IMPORT_PATH",
    ];
    let mut map: BTreeMap<String, String> = env::vars().collect();
    if let Some(orig_lp) = map.remove("SPLIT_ORIG_LD_LIBRARY_PATH") {
        if orig_lp.is_empty() {
            map.remove("LD_LIBRARY_PATH");
        } else {
            map.insert("LD_LIBRARY_PATH".to_string(), orig_lp);
        }
    }
    if let Some(lp) = map.get("LD_LIBRARY_PATH").cloned() {
        let kept: Vec<&str> = lp
            .split(':')
            .filter(|x| !x.is_empty() && !x.contains("/lutris/runtime/"))
            .collect();
        if kept.is_empty() {
            map.remove("LD_LIBRARY_PATH");
        } else {
            map.insert("LD_LIBRARY_PATH".to_string(), kept.join(":"));
        }
    }
    for k in DROP_KEYS {
        map.remove(*k);
    }
    map
}

pub fn which(bin: &str) -> Option<PathBuf> {
    if bin.is_empty() {
        return None;
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if let Ok(meta) = fs::metadata(&cand)
            && meta.is_file()
            && (meta.permissions().mode() & 0o111 != 0)
        {
            return Some(cand);
        }
    }
    None
}

/// `core.py::get_input_fingerprint()`
pub fn get_input_fingerprint() -> Vec<String> {
    let Ok(rd) = fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("event").then_some(name)
        })
        .collect();
    out.sort();
    out
}

/// Yeniden kullanılan `Vec<u8>` buffer ile `/proc` taraması + `/proc/mounts` overlay kontrolü.
pub fn get_active_sessions(tmp_dir: &Path) -> BTreeMap<String, SessionInfo> {
    let mut res: BTreeMap<String, SessionInfo> = BTreeMap::new();
    let mut buf = Vec::with_capacity(4096);

    if let Ok(rd) = fs::read_dir("/proc") {
        for entry in rd.flatten() {
            let fname = entry.file_name();
            let Some(pid_s) = fname.to_str() else {
                continue;
            };
            if pid_s.is_empty() || !pid_s.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let pdir = entry.path();

            if !read_into(&pdir.join("stat"), &mut buf) {
                continue;
            }
            let stat_str = String::from_utf8_lossy(&buf);
            let Some(after) = stat_str.rsplit(") ").next() else {
                continue;
            };
            if after.starts_with('Z') {
                continue;
            }

            if !read_into(&pdir.join("comm"), &mut buf) {
                continue;
            }
            let comm = String::from_utf8_lossy(&buf).trim().to_ascii_lowercase();
            if SKIP_COMM.contains(&comm.as_str()) {
                continue;
            }

            if !read_into(&pdir.join("cmdline"), &mut buf) {
                continue;
            }
            let skip_script = buf
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .take(4)
                .any(|part| {
                    let s = String::from_utf8_lossy(part);
                    let base = Path::new(s.as_ref())
                        .file_name()
                        .map(|n| n.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    SKIP_SCRIPTS.contains(&base.as_str())
                });
            if skip_script {
                continue;
            }

            if !read_into(&pdir.join("environ"), &mut buf) {
                continue;
            }
            let mut is_split = false;
            let mut slug = String::new();
            for kv in buf.split(|&b| b == 0) {
                if kv == b"SPLIT_SESSION=1" {
                    is_split = true;
                } else if let Some(rest) = kv.strip_prefix(b"SPLIT_GAME=") {
                    slug = String::from_utf8_lossy(rest).into_owned();
                }
            }
            if is_split && !slug.is_empty() {
                res.entry(slug).or_default().pids += 1;
            }
        }
    }

    let tmp_real = fs::canonicalize(tmp_dir).unwrap_or_else(|_| tmp_dir.to_path_buf());
    let mut tmp_pref = tmp_real.to_string_lossy().into_owned();
    if !tmp_pref.ends_with('/') {
        tmp_pref.push('/');
    }

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut parts = line.split_whitespace();
            let _dev = parts.next();
            let Some(mp_raw) = parts.next() else {
                continue;
            };
            let Some(fstype) = parts.next() else {
                continue;
            };
            if fstype != "fuse.fuse-overlayfs" {
                continue;
            }
            let mp = mp_raw.replace("\\040", " ");
            if let Some(rel) = mp.strip_prefix(&tmp_pref)
                && let Some(slug) = rel.split('/').next()
                && !slug.is_empty()
            {
                res.entry(slug.to_string()).or_default().mounts += 1;
            }
        }
    }

    res
}

fn read_into(path: &Path, buf: &mut Vec<u8>) -> bool {
    const MAX_PROC_BYTES: u64 = 1024 * 1024;
    buf.clear();
    let Ok(f) = File::open(path) else {
        return false;
    };
    f.take(MAX_PROC_BYTES).read_to_end(buf).is_ok()
}

fn read_capped_regular_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, std::io::Error> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)?;
    let meta = f.metadata()?;
    if !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Not a regular file: {}", path.display()),
        ));
    }
    if meta.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("File exceeds {max_bytes} byte limit: {}", path.display()),
        ));
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    f.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("File exceeds {max_bytes} byte limit: {}", path.display()),
        ));
    }
    Ok(buf)
}

pub fn get_mem_info() -> (f64, f64) {
    let mut total_kib = 0u64;
    let mut avail_kib = 0u64;
    if let Ok(txt) = fs::read_to_string("/proc/meminfo") {
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kib = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kib = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            }
        }
    }
    let denom = 1024.0 * 1024.0;
    (avail_kib as f64 / denom, total_kib as f64 / denom)
}

pub fn get_service_states() -> BTreeMap<String, String> {
    let units = ["split-net.service", "split-lan-relay.service"];
    let mut out: BTreeMap<String, String> = units
        .iter()
        .map(|u| ((*u).to_string(), "unknown".to_string()))
        .collect();
    if let Ok(r) = Command::new("systemctl")
        .arg("is-active")
        .args(units)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        let stdout = String::from_utf8_lossy(&r.stdout);
        for (unit, line) in units.iter().zip(stdout.lines()) {
            out.insert((*unit).to_string(), line.trim().to_string());
        }
    }
    out
}

pub fn get_monitors() -> Vec<MonitorRect> {
    let mut mons = Vec::new();
    if let Ok(r) = Command::new("kscreen-doctor")
        .arg("-o")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        && r.status.success()
    {
        let raw = String::from_utf8_lossy(&r.stdout);
        mons = parse_kscreen_monitors(&raw);
    }
    if mons.is_empty() {
        mons.push(MonitorRect::default());
    }
    mons.sort_by_key(|m| (m.x, m.y));
    mons
}

pub fn parse_kscreen_monitors(raw: &str) -> Vec<MonitorRect> {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    static GEOM_RE: OnceLock<Regex> = OnceLock::new();
    let ansi = ANSI_RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;]*m").expect("ansi regex"));
    let geom = GEOM_RE.get_or_init(|| {
        Regex::new(r"Geometry:\s*(-?[0-9]+),(-?[0-9]+)\s+([0-9]+)x([0-9]+)").expect("geom regex")
    });

    let clean = ansi.replace_all(raw, "");
    let mut enabled = false;
    let mut mons = Vec::new();
    for line in clean.lines() {
        if line.starts_with("Output:") {
            enabled = false;
        } else if line.trim() == "enabled" {
            enabled = true;
        } else if enabled
            && line.contains("Geometry:")
            && let Some(caps) = geom.captures(line)
            && let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                caps[1].parse(),
                caps[2].parse(),
                caps[3].parse(),
                caps[4].parse(),
            )
        {
            mons.push(MonitorRect { x, y, w, h });
        }
    }
    mons
}

fn check_gs_evdev() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let gs = if Path::new("/usr/bin/gamescope").is_file() {
            Some(PathBuf::from("/usr/bin/gamescope"))
        } else {
            which("gamescope")
        };
        let Some(gs_bin) = gs else {
            return false;
        };
        Command::new(gs_bin)
            .arg("--help")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .is_ok_and(|o| {
                let txt = format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                );
                txt.contains("--evdev")
            })
    })
}

fn check_userns_ok() -> bool {
    let p = Path::new("/proc/sys/kernel/apparmor_restrict_unprivileged_userns");
    if !p.is_file() {
        return true;
    }
    fs::read_to_string(p).map_or(true, |s| s.trim() != "1")
}

pub fn get_component_status(paths: &SplitPaths) -> ComponentStatus {
    let gb = paths.resolve_goldberg_root();
    let ms_p = Path::new("/sys/class/net/br-split/bridge/multicast_snooping");
    let br_snooping = if ms_p.is_file() {
        fs::read_to_string(ms_p)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "?".to_string())
    } else {
        "none".to_string()
    };

    ComponentStatus {
        goldberg_nucleus: gb.join("nucleus").is_dir(),
        releaselinux: gb
            .join("releaselinux/regular/x64/libsteam_api.so")
            .is_file(),
        umu_run: paths.lutris_dir().join("runtime/umu/umu-run").is_file()
            || which("umu-run").is_some(),
        gamescope: Path::new("/usr/bin/gamescope").is_file(),
        fuse_overlayfs: which("fuse-overlayfs").is_some(),
        bwrap: which("bwrap").is_some(),
        pactl: which("pactl").is_some(),
        uinput: access(Path::new("/dev/uinput"), AccessFlags::W_OK).is_ok(),
        pasta: which("pasta").is_some(),
        gs_evdev: check_gs_evdev(),
        userns_ok: check_userns_ok(),
        sunshine: which("sunshine").is_some() || which("apollo").is_some(),
        gptokeyb: which("gptokeyb").is_some(),
        br_snooping,
    }
}

pub fn get_pads(paths: &SplitPaths) -> Vec<Value> {
    let _ = paths;
    let wb = resolve_tool("split-wrap");
    if !wb.is_file() {
        return Vec::new();
    }
    let Ok(r) = Command::new(wb)
        .arg("--list")
        .env_clear()
        .envs(clean_env())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !r.status.success() {
        return Vec::new();
    }
    serde_json::from_slice::<Value>(&r.stdout)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

pub fn collect_system_snapshot(paths: &SplitPaths, prev_fp: &[String]) -> SystemSnapshot {
    let fp = get_input_fingerprint();
    let pads = if fp != prev_fp {
        Some(get_pads(paths))
    } else {
        None
    };
    let (mem_avail_gib, mem_total_gib) = get_mem_info();
    SystemSnapshot {
        fp,
        pads,
        sessions: get_active_sessions(&paths.tmp_dir()),
        svcs: get_service_states(),
        mem_avail_gib,
        mem_total_gib,
        comp: get_component_status(paths),
    }
}

pub const RELAY_STATUS_SOCK: &str = "/run/split-lan-relay/status.sock";

pub fn read_relay_stats_from_sock(sock_path: &Path) -> Option<String> {
    let stream = UnixStream::connect(sock_path).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    let mut raw = String::new();
    stream.take(8192).read_to_string(&mut raw).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && let Some(c) = v.get("counters").and_then(Value::as_str)
    {
        return Some(c.trim().to_string());
    }
    Some(trimmed.to_string())
}

pub fn get_relay_stats() -> String {
    let sock_path = env::var_os("SPLIT_RELAY_STATUS_SOCK")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(RELAY_STATUS_SOCK));
    if let Some(stats) = read_relay_stats_from_sock(&sock_path) {
        return stats;
    }

    match Command::new("journalctl")
        .args(["-u", "split-lan-relay.service", "-n", "30", "--no-pager", "-o", "cat"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        Ok(r) => {
            let stdout = String::from_utf8_lossy(&r.stdout);
            if let Some(last) = stdout.lines().rfind(|l| l.contains("Sayaclar:")) {
                return last.trim().to_string();
            }
            if !r.status.success() {
                return "No journal read permission (Terminal: sudo systemctl kill -s SIGUSR1 split-lan-relay && journalctl -u split-lan-relay -n 5)".to_string();
            }
            "No stats logged yet (written after a session or on SIGUSR1).".to_string()
        }
        Err(e) => format!("Failed to read: {e}"),
    }
}

pub fn list_lutris_games(paths: &SplitPaths) -> Vec<LutrisGame> {
    let db = paths.lutris_db();
    if !db.is_file() {
        return Vec::new();
    }
    let uri = format!("{}?mode=ro", path_to_file_url(&db.to_string_lossy()));
    let conn = Connection::open_with_flags(&uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
        .or_else(|_| Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY));
    let Ok(con) = conn else {
        return Vec::new();
    };
    let Ok(mut stmt) = con.prepare(
        "SELECT id, name, slug, runner, configpath, installed FROM games ORDER BY name COLLATE NOCASE",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let name: Option<String> = row.get(1)?;
        let slug: Option<String> = row.get(2)?;
        let runner: Option<String> = row.get(3)?;
        let configpath: Option<String> = row.get(4)?;
        let installed: i64 = row.get::<_, Option<i64>>(5)?.unwrap_or(0);
        let sg = slug.unwrap_or_default();
        Ok(LutrisGame {
            id,
            name: name.unwrap_or_else(|| sg.clone()),
            slug: sg,
            runner: runner.unwrap_or_default(),
            configpath: configpath.unwrap_or_default(),
            installed: installed != 0,
        })
    }) else {
        return Vec::new();
    };
    rows.flatten()
        .filter(|g| !g.slug.contains("-split-screen"))
        .collect()
}

pub fn list_proton_runners(paths: &SplitPaths) -> Vec<String> {
    let dir = paths.lutris_dir().join("runners/wine");
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort_by_key(|x| {
        let xl = x.to_lowercase();
        let rank = if xl.contains("proton-ge") {
            0
        } else if xl.contains("proton-cachyos") {
            1
        } else if xl.contains("proton") {
            2
        } else {
            3
        };
        (rank, xl)
    });
    dirs
}

pub fn dir_size(path: &Path) -> u64 {
    dir_size_bounded(path, 0)
}

fn dir_size_bounded(path: &Path, depth: usize) -> u64 {
    const MAX_DIR_DEPTH: usize = 64;
    if depth > MAX_DIR_DEPTH {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    for entry in rd.flatten() {
        total = total.saturating_add(dir_size_bounded(&entry.path(), depth + 1));
    }
    total
}

pub fn fmt_size(bytes: u64) -> String {
    const GIB: f64 = (1024u64 * 1024 * 1024) as f64;
    const MIB: f64 = (1024u64 * 1024) as f64;
    const KIB: f64 = 1024.0;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", bytes as f64 / GIB)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn get_game_disk_usage(paths: &SplitPaths, slug: &str) -> (u64, u64) {
    if !valid_slug(slug) {
        return (0, 0);
    }
    let app_b = dir_size(&paths.game_json(slug))
        + dir_size(&paths.games_dir().join(slug))
        + dir_size(&paths.prefixes_dir().join(slug));
    let mut save_b = 0u64;
    if let Ok(rd) = fs::read_dir(paths.profiles_dir()) {
        for entry in rd.flatten() {
            save_b = save_b.saturating_add(dir_size(&entry.path().join("gamesaves").join(slug)));
        }
    }
    (app_b, save_b)
}

pub fn find_artwork(
    paths: &SplitPaths,
    slug: &str,
    lutris_slug: &str,
    steam_appid: Option<u64>,
) -> (String, String) {
    let mut cands = Vec::with_capacity(2);
    if valid_slug(slug) {
        cands.push(slug);
    }
    if !lutris_slug.is_empty() && lutris_slug != slug && valid_slug(lutris_slug) {
        cands.push(lutris_slug);
    }
    if cands.is_empty() {
        return (String::new(), String::new());
    }
    let exts = [".jpg", ".jpeg", ".png", ".webp"];
    let cover_dir = paths.lutris_dir().join("coverart");
    for sg in &cands {
        for ext in exts {
            let p = cover_dir.join(format!("{sg}{ext}"));
            if p.is_file() {
                return (p.to_string_lossy().into_owned(), "cover".to_string());
            }
        }
    }
    if let Some(aid) = steam_appid {
        let steam_roots = [
            paths.data_home.join("Steam"),
            paths.home.join(".steam/steam"),
            paths.home.join(".steam/root"),
        ];
        let rels = [
            (format!("appcache/librarycache/{aid}_library_600x900.jpg"), "cover"),
            (format!("appcache/librarycache/{aid}/library_600x900.jpg"), "cover"),
            (format!("appcache/librarycache/{aid}_header.jpg"), "banner"),
            (format!("appcache/librarycache/{aid}/header.jpg"), "banner"),
            (format!("appcache/librarycache/{aid}_icon.jpg"), "icon"),
        ];
        for sr in &steam_roots {
            for (rel, kind) in &rels {
                let p = sr.join(rel);
                if p.is_file() {
                    return (p.to_string_lossy().into_owned(), (*kind).to_string());
                }
            }
        }
    }
    let banner_dir = paths.lutris_dir().join("banners");
    for sg in &cands {
        for ext in exts {
            let p = banner_dir.join(format!("{sg}{ext}"));
            if p.is_file() {
                return (p.to_string_lossy().into_owned(), "banner".to_string());
            }
        }
    }
    let hicolor = paths.data_home.join("icons/hicolor");
    let lutris_icons = paths.lutris_dir().join("icons");
    for sg in &cands {
        let target_stem = format!("lutris_{sg}.");
        let mut hits = Vec::new();
        if let Ok(rd) = fs::read_dir(&hicolor) {
            for sz in rd.flatten() {
                let apps = sz.path().join("apps");
                if let Ok(ard) = fs::read_dir(apps) {
                    for f in ard.flatten() {
                        let nm = f.file_name().to_string_lossy().into_owned();
                        if nm.starts_with(&target_stem) && f.path().is_file() {
                            hits.push(f.path());
                        }
                    }
                }
            }
        }
        if !hits.is_empty() {
            hits.sort();
            if let Some(last) = hits.pop() {
                return (last.to_string_lossy().into_owned(), "icon".to_string());
            }
        }
        let icon_prefix = format!("{sg}.");
        if let Ok(rd) = fs::read_dir(&lutris_icons) {
            let mut ihits: Vec<PathBuf> = rd
                .flatten()
                .filter(|f| {
                    f.file_name().to_string_lossy().starts_with(&icon_prefix) && f.path().is_file()
                })
                .map(|f| f.path())
                .collect();
            if !ihits.is_empty() {
                ihits.sort();
                if let Some(last) = ihits.pop() {
                    return (last.to_string_lossy().into_owned(), "icon".to_string());
                }
            }
        }
    }
    (String::new(), String::new())
}


/// `file://` URL'sini (UTF-8 / `%C4%B0ndirilenler` / `%20`) yerel Linux yoluna çevirir.
pub fn file_url_to_local_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let body = trimmed
        .strip_prefix("file://localhost")
        .or_else(|| trimmed.strip_prefix("file://"))
        .unwrap_or(trimmed);
    let body = body.split(['?', '#']).next().unwrap_or(body);
    let bytes = body.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    if out.contains(&0) {
        return String::new();
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `split-stop.desktop` içindeki `X-KDE-Shortcuts=` satırını atomik günceller.
pub fn update_desktop_shortcut(desktop_path: &Path, shortcut: &str) -> Result<(), String> {
    static SC_RE: OnceLock<Regex> = OnceLock::new();
    let re = SC_RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9+_-]+$").expect("sc regex"));
    let sc = shortcut.trim();
    if sc.is_empty() || !re.is_match(sc) {
        return Err("Invalid shortcut. Use e.g. Meta+Shift+Escape.".to_string());
    }
    if !fs::symlink_metadata(desktop_path).is_ok_and(|m| m.file_type().is_file()) {
        return Err(format!("{} not found.", desktop_path.display()));
    }
    let raw_bytes =
        read_capped_regular_file(desktop_path, 256 * 1024).map_err(|e| e.to_string())?;
    let raw = String::from_utf8(raw_bytes)
        .map_err(|e| format!("Refusing non-UTF-8 {}: {e}", desktop_path.display()))?;
    let mut out: Vec<String> = Vec::new();
    let mut updated = false;
    let mut insert_at: Option<usize> = None;
    let mut in_desktop_entry = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_desktop_entry && insert_at.is_none() {
                insert_at = Some(out.len());
            }
            in_desktop_entry = trimmed == "[Desktop Entry]";
        }
        if line.starts_with("X-KDE-Shortcuts=") {
            out.push(format!("X-KDE-Shortcuts={sc}"));
            updated = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !updated {
        let line = format!("X-KDE-Shortcuts={sc}");
        if let Some(pos) = insert_at {
            out.insert(pos, line);
        } else {
            out.push(line);
        }
    }
    let mut payload = out.join("\n");
    payload.push('\n');
    atomic_write_bytes(desktop_path, payload.as_bytes(), 0o644).map_err(|e| e.to_string())
}

/// UTF-8 / boşluk / `#` / `%` karakterlerini güvenle percent-encode ederek `file://` URL üretir.
pub fn path_to_file_url(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(path.len() + 16);
    out.push_str("file://");
    for b in path.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push('%');
            let hi = b >> 4;
            let lo = b & 0x0f;
            out.push(hex_digit(hi));
            out.push(hex_digit(lo));
        }
    }
    out
}

fn hex_digit(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
}

pub fn get_profiles_info(paths: &SplitPaths) -> Vec<ProfileInfo> {
    let dir = paths.profiles_dir();
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    names.sort();

    let mut out = Vec::with_capacity(names.len());
    for pd in names {
        let Some(nm) = pd.file_name().map(|s| s.to_string_lossy().into_owned()) else {
            continue;
        };
        let mut steamid = "-".to_string();
        let ini = pd.join("steam/settings/configs.user.ini");
        if let Ok(bytes) = read_capped_regular_file(&ini, 256 * 1024) {
            let text = String::from_utf8_lossy(&bytes);
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            for line in text.lines() {
                let st = line.trim();
                if let Some((k, v)) = st.split_once('=')
                    && k.trim().eq_ignore_ascii_case("account_steamid")
                {
                    steamid = v.trim().to_string();
                    break;
                }
            }
        }
        let mut saves = Vec::new();
        let gs_dir = pd.join("gamesaves");
        if let Ok(srd) = fs::read_dir(gs_dir) {
            for e in srd.flatten() {
                if e.path().is_dir() {
                    saves.push(e.file_name().to_string_lossy().into_owned());
                }
            }
            saves.sort();
        }
        out.push(ProfileInfo {
            name: nm,
            steamid,
            saves,
            path: pd.to_string_lossy().into_owned(),
        });
    }
    out
}

pub fn set_profile_steamid(
    paths: &SplitPaths,
    prof_name: &str,
    steamid: &str,
) -> Result<PathBuf, String> {
    let cleaned = validate_profiles(&[prof_name.to_string()]).map_err(|e| e.to_string())?;
    let sid = steamid.trim();
    if !valid_steamid64(sid) {
        return Err("SteamID64 must be 17 digits starting with 7656119.".to_string());
    }
    let prof = &cleaned[0];
    let ini = paths
        .profiles_dir()
        .join(prof)
        .join("steam/settings/configs.user.ini");
    let lines: Vec<String> = match read_capped_regular_file(&ini, 256 * 1024) {
        Ok(b) => {
            let t = String::from_utf8(b)
                .map_err(|e| format!("Refusing to overwrite non-UTF-8 {}: {e}", ini.display()))?;
            t.strip_prefix('\u{feff}')
                .unwrap_or(&t)
                .lines()
                .map(str::to_string)
                .collect()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) if e.raw_os_error() == Some(nix::libc::ELOOP) => {
            return Err(format!("Refusing symlink {}", ini.display()));
        }
        Err(e) => return Err(format!("Cannot read {}: {e}", ini.display())),
    };

    let mut out = Vec::with_capacity(lines.len() + 4);
    let mut sec = String::new();
    let mut saw_gen = false;
    let mut set_id = false;

    for ln in lines {
        let st = ln.trim();
        if st.starts_with('[') && st.ends_with(']') {
            if sec == "[user::general]" && !set_id {
                out.push(format!("account_steamid={sid}"));
                set_id = true;
            }
            sec = st.to_lowercase();
            if sec == "[user::general]" {
                saw_gen = true;
            }
            out.push(ln);
            continue;
        }
        if sec == "[user::general]"
            && !st.starts_with('#')
            && !st.starts_with(';')
            && let Some((k, _)) = st.split_once('=')
            && k.trim().eq_ignore_ascii_case("account_steamid")
        {
            if !set_id {
                out.push(format!("account_steamid={sid}"));
                set_id = true;
            }
            continue;
        }
        out.push(ln);
    }
    if sec == "[user::general]" && !set_id {
        out.push(format!("account_steamid={sid}"));
    }
    if !saw_gen {
        let mut head = vec![
            "[user::general]".to_string(),
            format!("account_name={prof}"),
            format!("account_steamid={sid}"),
            String::new(),
        ];
        head.append(&mut out);
        out = head;
    }

    let mut payload = out.join("\n");
    payload.push('\n');
    atomic_write_bytes(&ini, payload.as_bytes(), 0o644).map_err(|e| e.to_string())?;
    Ok(ini)
}

pub fn get_log_files(paths: &SplitPaths, slug: &str) -> Vec<LogSource> {
    let mut out = Vec::new();
    let run_dir = paths.run_dir();
    if !valid_slug(slug) || !run_dir.is_dir() {
        return out;
    }
    for i in 1..=4 {
        let p = run_dir.join(format!("{slug}.p{i}.log"));
        if p.is_file() {
            out.push(LogSource {
                label: format!("P{i} · {slug}"),
                path: p.to_string_lossy().into_owned(),
            });
        }
    }
    let rp = run_dir.join(format!("{slug}.reaper.log"));
    if rp.is_file() {
        out.push(LogSource {
            label: format!("Reaper · {slug}"),
            path: rp.to_string_lossy().into_owned(),
        });
    }
    out
}

pub fn read_log_tail(path: &Path, max_bytes: u64) -> String {
    let mut f = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(nix::libc::ELOOP) => {
            return "[Refused symlink log file]".to_string();
        }
        Err(e) => return format!("[Failed to read log: {e}]"),
    };
    let meta = match f.metadata() {
        Ok(m) => m,
        Err(e) => return format!("[Failed to stat log: {e}]"),
    };
    if !meta.file_type().is_file() {
        return "[Refused non-regular log file]".to_string();
    }
    let size = meta.len();
    let truncated = size > max_bytes;
    if truncated && f.seek(SeekFrom::Start(size - max_bytes)).is_err() {
        return "[Failed to seek log]".to_string();
    }
    let mut buf = Vec::new();
    if let Err(e) = f.take(max_bytes).read_to_end(&mut buf) {
        return format!("[Failed to read log: {e}]");
    }
    let text = String::from_utf8_lossy(&buf);
    if truncated {
        format!("... (last {} KiB) ...\n{text}", max_bytes / 1024)
    } else {
        text.into_owned()
    }
}

pub fn build_launch_cmd(paths: &SplitPaths, args: &LaunchArgs) -> Vec<String> {
    let _ = paths;
    let mut cmd = vec![
        resolve_tool("split-run").to_string_lossy().into_owned(),
        args.slug.clone(),
        "--players".to_string(),
        args.players.to_string(),
        if args.vertical_2p {
            "--vertical".to_string()
        } else {
            "--horizontal".to_string()
        },
    ];
    if args.force_split {
        cmd.push("--split".to_string());
    } else if args.no_split {
        cmd.push("--no-split".to_string());
    }
    if !args.use_gamescope {
        cmd.push("--no-gamescope".to_string());
    }
    match args.netns_ovr {
        Some(true) => cmd.push("--netns".to_string()),
        Some(false) => cmd.push("--no-netns".to_string()),
        None => {}
    }
    match args.iso_dbus_ovr {
        Some(true) => cmd.push("--isolate-dbus".to_string()),
        Some(false) => cmd.push("--no-isolate-dbus".to_string()),
        None => {}
    }
    match args.exp_wl_ovr {
        Some(true) => cmd.push("--expose-wayland".to_string()),
        Some(false) => cmd.push("--no-expose-wayland".to_string()),
        None => {}
    }
    match args.iso_dev_ovr {
        Some(true) => cmd.push("--isolate-dev".to_string()),
        Some(false) => cmd.push("--no-isolate-dev".to_string()),
        None => {}
    }
    if matches!(args.wm_ovr.as_str(), "kwin" | "hyprland" | "niri") {
        cmd.push("--wm".to_string());
        cmd.push(args.wm_ovr.clone());
    }
    if let Some(m) = args.mon_ovr
        && m >= 0
    {
        cmd.push("--monitor".to_string());
        cmd.push(m.to_string());
    }
    if let Some(pads) = &args.pads_override
        && !pads.is_empty()
    {
        let joined = pads
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        cmd.push("--pads".to_string());
        cmd.push(joined);
    }
    cmd
}

pub fn list_audio_sinks(paths: &SplitPaths) -> Vec<AudioSink> {
    let _ = paths;
    let ab = resolve_tool("split-audio");
    if !ab.is_file() {
        return Vec::new();
    }
    let Ok(r) = Command::new(ab)
        .arg("--list")
        .env_clear()
        .envs(clean_env())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&r.stdout) else {
        return Vec::new();
    };
    arr.into_iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            let name = obj.get("name")?.as_str()?.to_string();
            let desc = obj
                .get("desc")
                .and_then(Value::as_str)
                .unwrap_or(&name)
                .to_string();
            Some(AudioSink { name, desc })
        })
        .collect()
}

pub fn list_kbm_devices() -> Vec<KbmDevice> {
    let Ok(rd) = fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    let mut entries: Vec<(u32, String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let base = e.file_name().to_string_lossy().into_owned();
            let num = base.strip_prefix("event")?.parse::<u32>().ok()?;
            Some((num, base, e.path()))
        })
        .collect();
    entries.sort_by_key(|(n, _, _)| *n);

    let mut out = Vec::new();
    for (_, base, ep) in entries {
        let ev = format!("/dev/input/{base}");
        if !Path::new(&ev).exists() {
            continue;
        }
        let Ok(mm) = fs::read_to_string(ep.join("dev")) else {
            continue;
        };
        let mm_s = mm.trim();
        if !mm_s.contains(':') || !mm_s.bytes().all(|b| b.is_ascii_digit() || b == b':') {
            continue;
        }
        let udev_path = format!("/run/udev/data/c{mm_s}");
        let Ok(ut_raw) = fs::read_to_string(udev_path) else {
            continue;
        };
        let ut = ut_raw.to_lowercase();
        if ut.contains("e:id_input_joystick=1") || ut.contains("e:id_input_touchpad=1") {
            continue;
        }
        let ik = ut.contains("e:id_input_keyboard=1");
        let im = ut.contains("e:id_input_mouse=1");
        if !(ik || im) {
            continue;
        }
        let name = fs::read_to_string(ep.join("device/name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| base.clone());
        let kind = if ik && im {
            "kbm"
        } else if ik {
            "kbd"
        } else {
            "mouse"
        };
        out.push(KbmDevice {
            event: ev,
            kind: kind.to_string(),
            name,
        });
    }
    out
}

pub fn list_handlers(paths: &SplitPaths) -> Vec<HandlerEntry> {
    let dir = paths.handlers_dir();
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::new();
    for (name, path) in items {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() && name.to_lowercase().ends_with(".json") {
            out.push(HandlerEntry {
                name,
                size: dir_size(&path),
                path: path.to_string_lossy().into_owned(),
                kind: "json".to_string(),
            });
        } else if meta.is_dir() {
            out.push(HandlerEntry {
                name,
                size: dir_size(&path),
                path: path.to_string_lossy().into_owned(),
                kind: "dir".to_string(),
            });
        }
    }
    out
}

pub fn list_overlay_plugins(paths: &SplitPaths, slug: &str) -> Vec<Value> {
    let _ = paths;
    let mp = resolve_tool("split-modpack");
    if !valid_slug(slug) || !mp.is_file() {
        return Vec::new();
    }
    let Ok(r) = Command::new(mp)
        .args(["--list", slug])
        .env_clear()
        .envs(clean_env())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !r.status.success() {
        return Vec::new();
    }
    serde_json::from_slice::<Value>(&r.stdout)
        .ok()
        .and_then(|v| v.get("plugins").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kscreen_doctor_output_with_ansi() {
        let sample = "\x1b[32mOutput:\x1b[0m 1 DP-1\n\tenabled\n\tGeometry: 1920,0 2560x1440\nOutput: 2 HDMI-1\n\tdisabled\n\tGeometry: 0,0 1920x1080\n";
        let mons = parse_kscreen_monitors(sample);
        assert_eq!(mons, vec![MonitorRect { x: 1920, y: 0, w: 2560, h: 1440 }]);
    }

    #[test]
    fn file_url_encodes_turkish_and_spaces() {
        let u = path_to_file_url("/home/user/İndirilenler/My Game #1.jpg");
        assert!(u.starts_with("file:///home/user/"));
        assert!(u.contains("%20"));
        assert!(u.contains("%23"));
        assert!(u.contains("%C4%B0"));
    }

    #[test]
    fn set_profile_steamid_round_trips_and_validates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = SplitPaths::from_roots(dir.path(), dir.path(), dir.path(), dir.path());
        assert!(set_profile_steamid(&paths, "Player1", "123").is_err());
        assert!(set_profile_steamid(&paths, "../bad", "76561198000000001").is_err());

        let ini = set_profile_steamid(&paths, "Player1", "76561198000000001").expect("set");
        let txt = fs::read_to_string(&ini).expect("read");
        assert!(txt.contains("account_steamid=76561198000000001"));

        set_profile_steamid(&paths, "Player1", "76561198000000002").expect("update");
        let txt2 = fs::read_to_string(&ini).expect("read2");
        assert!(!txt2.contains("76561198000000001"));
        assert!(txt2.contains("account_steamid=76561198000000002"));
    }

    #[test]
    fn url_decode_handles_turkish_and_spaces() {
        let p = file_url_to_local_path("file:///home/user/%C4%B0ndirilenler/My%20Game.exe");
        assert_eq!(p, "/home/user/İndirilenler/My Game.exe");
        assert_eq!(file_url_to_local_path("/tmp/plain.zip"), "/tmp/plain.zip");
    }

    #[test]
    fn update_desktop_shortcut_atomic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dp = dir.path().join("split-stop.desktop");
        fs::write(&dp, "[Desktop Entry]\nName=Stop\n").expect("write");
        assert!(update_desktop_shortcut(&dp, "Bad Shortcut!").is_err());
        update_desktop_shortcut(&dp, "Meta+Shift+Escape").expect("set");
        assert!(fs::read_to_string(&dp).expect("r").contains("X-KDE-Shortcuts=Meta+Shift+Escape"));
        update_desktop_shortcut(&dp, "Ctrl+Alt+K").expect("upd");
        let txt = fs::read_to_string(&dp).expect("r2");
        assert!(!txt.contains("Meta+Shift+Escape"));
        assert!(txt.contains("X-KDE-Shortcuts=Ctrl+Alt+K"));
    }

    #[test]
    fn formats_sizes_and_builds_launch_cmd() {
        assert_eq!(fmt_size(500), "500 B");
        assert_eq!(fmt_size(2048), "2.0 KiB");
        assert_eq!(fmt_size(5 * 1024 * 1024), "5.0 MiB");
        let paths = SplitPaths::from_roots("/h", "/h/.local/share", "/h/.config", "/run/user/1000");
        let cmd = build_launch_cmd(
            &paths,
            &LaunchArgs {
                slug: "dead-island-2".into(),
                players: 2,
                vertical_2p: false,
                force_split: true,
                no_split: false,
                use_gamescope: true,
                netns_ovr: Some(true),
                iso_dbus_ovr: Some(false),
                exp_wl_ovr: None,
                iso_dev_ovr: Some(true),
                wm_ovr: "kwin".into(),
                mon_ovr: Some(1),
                pads_override: Some(vec![1, 0]),
            },
        );
        assert!(cmd.contains(&"--horizontal".to_string()));
        assert!(cmd.contains(&"--split".to_string()));
        assert!(cmd.contains(&"--netns".to_string()));
        assert!(cmd.contains(&"--no-isolate-dbus".to_string()));
        assert!(cmd.contains(&"--isolate-dev".to_string()));
        assert!(cmd.contains(&"--wm".to_string()));
        assert!(cmd.contains(&"1,0".to_string()));
    }

    #[test]
    fn rejects_traversal_slugs_in_disk_usage_artwork_and_logs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = SplitPaths::from_roots(dir.path(), dir.path(), dir.path(), dir.path());
        assert_eq!(get_game_disk_usage(&paths, "../etc"), (0, 0));
        assert_eq!(get_game_disk_usage(&paths, "--bad"), (0, 0));
        assert_eq!(find_artwork(&paths, "../x", "../y", None), (String::new(), String::new()));
        assert!(get_log_files(&paths, "../secret").is_empty());
        assert!(list_overlay_plugins(&paths, "--flag").is_empty());
    }

    #[test]
    fn read_log_tail_refuses_symlink_and_caps_output() {
        let dir = tempfile::tempdir().expect("tempdir");
        let real = dir.path().join("real.log");
        fs::write(&real, "0123456789abcdef").expect("write");
        let sym = dir.path().join("sym.log");
        std::os::unix::fs::symlink(&real, &sym).expect("sym");
        assert!(read_log_tail(&sym, 16).contains("Refused symlink"));
        let tail = read_log_tail(&real, 6);
        assert!(tail.ends_with("abcdef"));
        assert!(tail.contains("... (last"));
    }

    #[test]
    fn file_url_to_local_path_rejects_nul_byte() {
        assert_eq!(
            file_url_to_local_path("file:///tmp/evil%00.exe"),
            String::new()
        );
    }

    #[test]
    fn update_desktop_shortcut_inserts_into_desktop_entry_section() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dp = dir.path().join("split-stop.desktop");
        fs::write(
            &dp,
            "[Desktop Entry]\nType=Application\nName=Stop\n\n[Desktop Action P1]\nName=Action\n",
        )
        .unwrap();
        update_desktop_shortcut(&dp, "Meta+Shift+Escape").unwrap();
        let after = fs::read_to_string(&dp).unwrap();
        let sc_pos = after.find("X-KDE-Shortcuts=Meta+Shift+Escape").unwrap();
        let action_pos = after.find("[Desktop Action P1]").unwrap();
        assert!(sc_pos < action_pos, "shortcut placed outside [Desktop Entry]: {after}");
    }

    #[test]
    fn read_relay_stats_from_unix_socket_extracts_counters() {
        use std::io::Write;
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("status.sock");
        let listener = UnixListener::bind(&sock).expect("bind");
        let srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(
                    br#"{"slots":{"1":{"rx":7}},"counters":"[split-lan-relay] Sayaclar: p1:rx=7,eos_bc=0,eos_p=0,gb=0,err=0"}"#,
                );
            }
        });
        let got = read_relay_stats_from_sock(&sock).expect("stats");
        assert_eq!(got, "[split-lan-relay] Sayaclar: p1:rx=7,eos_bc=0,eos_p=0,gb=0,err=0");
        let _ = srv.join();
    }
}
