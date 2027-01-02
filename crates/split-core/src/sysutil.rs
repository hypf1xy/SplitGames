//! Shared low-level Unix, path, procfs, parsing and process helpers for Phase 2 CLI modules.

use nix::unistd::getuid;
use regex::Regex;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

pub(crate) fn valid_slug(s: &str) -> bool {
    crate::validate::valid_slug(s)
}

pub(crate) fn valid_evdev_path(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix("/dev/input/event") {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    }
}

pub(crate) fn valid_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub(crate) fn base_dir() -> PathBuf {
    crate::paths::SplitPaths::from_env()
        .map(|p| p.split_root())
        .unwrap_or_else(|_| home_dir().join(".local/share/split-screen"))
}

fn is_safe_runtime_dir(p: &Path, uid: u32) -> bool {
    if !p.is_absolute() {
        return false;
    }
    match fs::symlink_metadata(p) {
        Ok(meta) => meta.is_dir() && !meta.file_type().is_symlink() && meta.uid() == uid,
        Err(_) => false,
    }
}

pub(crate) fn runtime_root() -> PathBuf {
    let uid = getuid().as_raw();
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| is_safe_runtime_dir(p, uid))
    {
        return rt;
    }
    PathBuf::from(format!("/run/user/{uid}"))
}

pub(crate) fn runtime_root_or_tmp() -> PathBuf {
    let uid = getuid().as_raw();
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| is_safe_runtime_dir(p, uid))
    {
        return rt;
    }
    let run_user = PathBuf::from(format!("/run/user/{uid}"));
    if is_safe_runtime_dir(&run_user, uid) {
        return run_user;
    }
    PathBuf::from(format!("/tmp/split-user-{uid}"))
}

pub(crate) fn split_run_dir() -> PathBuf {
    runtime_root_or_tmp().join("split-run")
}

pub(crate) fn ensure_dir_0700(dir: &Path) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(dir)
        && (meta.file_type().is_symlink() || !meta.is_dir())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Refusing non-directory or symlink path: {}", dir.display()),
        ));
    }
    fs::create_dir_all(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Refusing non-directory or symlink path: {}", dir.display()),
        ));
    }
    if meta.uid() != getuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Directory not owned by current user: {}", dir.display()),
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.as_file_mut().write_all(content)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode & 0o777))?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub(crate) fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return if is_executable_file(&p) { Some(p) } else { None };
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(name);
        if is_executable_file(&cand) {
            return Some(cand);
        }
    }
    None
}

pub(crate) fn is_executable_file(p: &Path) -> bool {
    fs::metadata(p)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

/// Lookup order: `$SPLIT_BIN_DIR`, sibling of `current_exe()`, `~/.local/bin`, then `PATH`.
pub fn resolve_tool(name: &str) -> PathBuf {
    if let Some(bd) = std::env::var_os("SPLIT_BIN_DIR").filter(|s| !s.is_empty()) {
        let cand = PathBuf::from(bd).join(name);
        if is_executable_file(&cand) {
            return cand;
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let cand = dir.join(name);
        if is_executable_file(&cand) {
            return cand;
        }
    }
    let local = home_dir().join(".local/bin").join(name);
    if is_executable_file(&local) {
        return local;
    }
    which(name).unwrap_or_else(|| PathBuf::from(name))
}

/// Persistent-record variant: never write a transient AppImage mount
/// (`/tmp/.mount_*`) path into Lutris/Steam/.desktop records (the
/// `$APPIMAGE --cli` route is for runtime invocation, not records).
/// If `~/.local/bin/<name>` is an executable, record that stable path;
/// otherwise return the bare `name`, which the launcher resolves via
/// `PATH` at runtime instead of recording a nonexistent
/// `~/.local/bin` path that would break persistent records.
pub fn resolve_persistent_tool(name: &str) -> PathBuf {
    persistent_tool_fallback(name, &home_dir(), &resolve_tool(name))
}

fn persistent_tool_fallback(name: &str, home: &Path, resolved: &Path) -> PathBuf {
    if resolved
        .ancestors()
        .any(|a| a.as_os_str().to_string_lossy().starts_with("/tmp/.mount"))
    {
        let local = home.join(".local/bin").join(name);
        if is_executable_file(&local) {
            return local;
        }
        return PathBuf::from(name);
    }
    resolved.to_path_buf()
}

pub(crate) fn realpath_lenient(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    const MAX_SYMLINK_HOPS: usize = 16;
    let mut existing = abs.clone();
    let mut tail: Vec<OsString> = Vec::new();
    let mut hops = 0usize;
    while !existing.exists() {
        if hops < MAX_SYMLINK_HOPS
            && let Ok(meta) = fs::symlink_metadata(&existing)
            && meta.file_type().is_symlink()
            && let Ok(target) = fs::read_link(&existing)
        {
            let mut next = if target.is_absolute() {
                target
            } else {
                existing
                    .parent()
                    .unwrap_or_else(|| Path::new("/"))
                    .join(target)
            };
            for comp in tail.drain(..).rev() {
                next.push(comp);
            }
            existing = normalize_lexical(&next);
            hops += 1;
            continue;
        }
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
        }
        if !existing.pop() {
            break;
        }
    }
    let mut resolved = fs::canonicalize(&existing).unwrap_or(existing);
    for comp in tail.into_iter().rev() {
        if comp == ".." {
            resolved.pop();
        } else if comp != "." {
            resolved.push(comp);
        }
    }
    normalize_lexical(&resolved)
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        out
    }
}

pub(crate) fn path_basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

pub(crate) fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let out_pipe = child.stdout.take()?;
    let err_pipe = child.stderr.take()?;
    const MAX_CMD_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;
    // Reader threads report via channels; the caller never joins them
    // unboundedly. A grandchild holding the pipe open must not hang us:
    // on timeout we kill and return without waiting for the pipes.
    let (out_tx, out_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (err_tx, err_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out_pipe.take(MAX_CMD_OUTPUT_BYTES + 1).read_to_end(&mut v);
        let _ = out_tx.send(v);
    });
    thread::spawn(move || {
        let mut v = Vec::new();
        let _ = err_pipe.take(MAX_CMD_OUTPUT_BYTES + 1).read_to_end(&mut v);
        let _ = err_tx.send(v);
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let stdout = out_rx.recv_timeout(Duration::from_secs(2)).ok()?;
    let stderr = err_rx.recv_timeout(Duration::from_secs(2)).ok()?;
    if stdout.len() as u64 > MAX_CMD_OUTPUT_BYTES || stderr.len() as u64 > MAX_CMD_OUTPUT_BYTES {
        return None;
    }
    Some(Output {
        status,
        stdout,
        stderr,
    })
}

pub(crate) fn read_trimmed(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub(crate) fn read_trimmed_lower(path: &Path) -> String {
    read_trimmed(path).to_lowercase()
}

pub(crate) fn read_proc_cmdline(pid: i32) -> Option<Vec<String>> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let parts: Vec<String> = raw
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    Some(parts)
}

pub(crate) fn read_proc_environ(pid: i32) -> Option<HashMap<String, String>> {
    let raw = fs::read(format!("/proc/{pid}/environ")).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let mut map = HashMap::new();
    for kv in text.split('\0') {
        if let Some((k, v)) = kv.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    Some(map)
}

pub(crate) fn read_proc_comm(pid: i32) -> String {
    read_trimmed_lower(Path::new(&format!("/proc/{pid}/comm")))
}

pub(crate) fn read_proc_stat_state_ppid(pid: i32) -> Option<(char, i32)> {
    let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = raw.rsplit_once(") ")?;
    let mut it = rest.split_whitespace();
    let state = it.next()?.chars().next()?;
    let ppid = it.next()?.parse::<i32>().ok()?;
    Some((state, ppid))
}

pub(crate) fn list_proc_pids() -> Vec<i32> {
    let Ok(rd) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in rd.flatten() {
        if let Some(name) = entry.file_name().to_str()
            && !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_digit())
            && let Ok(pid) = name.parse::<i32>()
        {
            pids.push(pid);
        }
    }
    pids
}

fn unescape_proc_mount_path(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && (b'0'..=b'7').contains(&b[i + 1])
            && (b'0'..=b'7').contains(&b[i + 2])
            && (b'0'..=b'7').contains(&b[i + 3])
        {
            let val = ((b[i + 1] - b'0') << 6) | ((b[i + 2] - b'0') << 3) | (b[i + 3] - b'0');
            out.push(val);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn read_mounts() -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let _src = it.next();
        let Some(mp) = it.next() else { continue };
        let Some(fstype) = it.next() else { continue };
        out.push((unescape_proc_mount_path(mp), fstype.to_string()));
    }
    out
}

pub(crate) fn active_mounts_under(target: &Path) -> Vec<String> {
    let lex = normalize_lexical(target).to_string_lossy().into_owned();
    let real = realpath_lenient(target).to_string_lossy().into_owned();
    let mut roots = vec![lex.trim_end_matches('/').to_string()];
    let real_t = real.trim_end_matches('/').to_string();
    if real_t != roots[0] {
        roots.push(real_t);
    }
    read_mounts()
        .into_iter()
        .map(|(mp, _)| mp)
        .filter(|mp| {
            let mp_t = mp.trim_end_matches('/');
            let mp_real = realpath_lenient(Path::new(mp)).to_string_lossy().into_owned();
            let mp_rt = mp_real.trim_end_matches('/');
            roots.iter().any(|r| {
                if r.is_empty() {
                    return mp_t.is_empty();
                }
                let pref = format!("{r}/");
                mp_t == r || mp_t.starts_with(&pref) || mp_rt == r || mp_rt.starts_with(&pref)
            })
        })
        .collect()
}

pub(crate) fn is_mount(path: &Path) -> bool {
    let target = path.to_string_lossy();
    let target_trim = target.trim_end_matches('/');
    read_mounts().iter().any(|(mp, _)| {
        let m = mp.trim_end_matches('/');
        m == target_trim || (m.is_empty() && target_trim.is_empty())
    })
}

pub(crate) fn parse_kscreen_monitors() -> Vec<(i32, i32, i32, i32)> {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    static GEO_RE: OnceLock<Regex> = OnceLock::new();
    let ansi = ANSI_RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;]*m").unwrap());
    let geo = GEO_RE
        .get_or_init(|| Regex::new(r"Geometry:\s*(-?[0-9]+),(-?[0-9]+)\s+([0-9]+)x([0-9]+)").unwrap());

    let mut mons = Vec::new();
    if let Some(out) = run_with_timeout(Command::new("kscreen-doctor").arg("-o"), Duration::from_secs(4))
        && out.status.success()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        let clean = ansi.replace_all(&raw, "");
        let mut enabled = false;
        for line in clean.lines() {
            if line.starts_with("Output:") {
                enabled = false;
            } else if line.trim() == "enabled" {
                enabled = true;
            } else if enabled
                && line.contains("Geometry:")
                && let Some(caps) = geo.captures(line)
                && let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                    caps[1].parse::<i32>(),
                    caps[2].parse::<i32>(),
                    caps[3].parse::<i32>(),
                    caps[4].parse::<i32>(),
                )
            {
                mons.push((x, y, w, h));
            }
        }
    }
    if mons.is_empty() {
        mons.push((0, 0, 1920, 1080));
    }
    mons.sort_by_key(|g| (g.0, g.1));
    mons
}

pub(crate) fn posix_shlex_split(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            '\'' => {
                in_token = true;
                for sc in chars.by_ref() {
                    if sc == '\'' {
                        break;
                    }
                    cur.push(sc);
                }
            }
            '"' => {
                in_token = true;
                while let Some(dc) = chars.next() {
                    if dc == '"' {
                        break;
                    }
                    if dc == '\\' {
                        match chars.peek().copied() {
                            Some(n @ ('"' | '\\' | '$' | '`')) => {
                                chars.next();
                                cur.push(n);
                            }
                            Some('\n') => {
                                chars.next();
                            }
                            _ => cur.push('\\'),
                        }
                    } else {
                        cur.push(dc);
                    }
                }
            }
            '\\' => {
                in_token = true;
                if let Some(nc) = chars.next()
                    && nc != '\n'
                {
                    cur.push(nc);
                }
            }
            other => {
                in_token = true;
                cur.push(other);
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

/// Exact port of Python `subprocess.list2cmdline` for ColdClientLoader.ini.
pub(crate) fn win_cmdline_quote(args: &[String]) -> String {
    let mut result = String::new();
    for arg in args {
        if !result.is_empty() {
            result.push(' ');
        }
        let needquote = arg.is_empty() || arg.contains(' ') || arg.contains('\t');
        if needquote {
            result.push('"');
        }
        let mut bs_count = 0usize;
        for c in arg.chars() {
            if c == '\\' {
                bs_count += 1;
            } else if c == '"' {
                for _ in 0..(bs_count * 2 + 1) {
                    result.push('\\');
                }
                result.push('"');
                bs_count = 0;
            } else {
                for _ in 0..bs_count {
                    result.push('\\');
                }
                result.push(c);
                bs_count = 0;
            }
        }
        if needquote {
            for _ in 0..(bs_count * 2) {
                result.push('\\');
            }
            result.push('"');
        } else {
            for _ in 0..bs_count {
                result.push('\\');
            }
        }
    }
    result
}

pub(crate) fn resolve_goldberg_root() -> PathBuf {
    if let Some(eg) = std::env::var_os("SPLIT_GOLDBERG_DIR") {
        let s = eg.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                return p;
            }
        }
    }
    base_dir().join("goldberg")
}

pub(crate) fn remove_dir_force(path: &Path) {
    if !path.exists() {
        return;
    }
    let _ = make_writable_recursive(path);
    let _ = fs::remove_dir_all(path);
}

fn make_writable_recursive(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let _ = make_writable_recursive(&entry.path());
        }
    } else {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub(crate) fn copy_dir_recursive_symlinks(src: &Path, dst: &Path) -> io::Result<()> {
    if let Ok(dmeta) = fs::symlink_metadata(dst)
        && dmeta.file_type().is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Refusing symlink destination dir: {}", dst.display()),
        ));
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&sp)?;
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&sp)?;
            let _ = fs::remove_file(&dp);
            std::os::unix::fs::symlink(target, &dp)?;
        } else if meta.is_dir() {
            copy_dir_recursive_symlinks(&sp, &dp)?;
        } else {
            if fs::symlink_metadata(&dp)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                let _ = fs::remove_file(&dp);
            }
            fs::copy(&sp, &dp)?;
            let _ = fs::set_permissions(&dp, meta.permissions());
        }
    }
    Ok(())
}

pub(crate) fn is_reaper_cmdline(parts: &[String], target_slug: Option<&str>) -> bool {
    let Some(reaper_pos) = parts.iter().position(|p| p == "--reaper") else {
        return false;
    };
    let is_bin = parts.iter().take(reaper_pos.min(3)).any(|a| {
        let bn = path_basename(a);
        bn == "split-run" || bn == "splitgames" || bn == "split-cli"
    });
    if !is_bin {
        return false;
    }
    match target_slug {
        Some(slug) => parts.get(reaper_pos + 1).map(String::as_str) == Some(slug),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_validation_rules() {
        assert!(valid_slug("cod-bo2-mp"));
        assert!(valid_slug("dead_island.2"));
        assert!(!valid_slug(""));
        assert!(!valid_slug(".hidden"));
        assert!(!valid_slug("-flag"));
        assert!(!valid_slug("a..b"));
        assert!(!valid_slug("a/b"));
        assert!(!valid_slug("a b"));
    }

    #[test]
    fn persistent_tool_fallback_never_records_transient_mount() {
        let home = Path::new("/home/tester");
        let mount = Path::new("/tmp/.mount_splitgames123/split-run");
        // No executable in ~/.local/bin: bare name (PATH-resolved), not
        // a nonexistent ~/.local/bin path.
        assert_eq!(
            persistent_tool_fallback("split-run", home, mount),
            PathBuf::from("split-run")
        );
        // Non-AppImage resolution is returned unchanged.
        assert_eq!(
            persistent_tool_fallback("split-run", home, Path::new("/usr/local/bin/split-run")),
            PathBuf::from("/usr/local/bin/split-run")
        );
    }

    #[test]
    fn shlex_and_win_quote() {
        assert_eq!(
            posix_shlex_split("-w \"1920\" 'foo bar' a\\ b"),
            vec!["-w", "1920", "foo bar", "a b"]
        );
        assert_eq!(
            win_cmdline_quote(&["--name".into(), "Player 1".into(), "a\\b\"".into()]),
            "--name \"Player 1\" a\\b\\\""
        );
    }
}

#[cfg(test)]
mod sysutil_hardening_tests {
    use super::*;

    #[test]
    fn ensure_dir_0700_refuses_symlinks_and_realpath_resolves_broken_links() {
        let root = std::env::temp_dir().join(format!("split-sysutil-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("mkdir");
        let real_d = root.join("real");
        ensure_dir_0700(&real_d).expect("ensure real");
        let sym_d = root.join("sym");
        std::os::unix::fs::symlink(&real_d, &sym_d).expect("sym");
        assert!(ensure_dir_0700(&sym_d).is_err());

        let broken = root.join("broken");
        let missing = root.join("target-missing");
        std::os::unix::fs::symlink(&missing, &broken).expect("broken link");
        assert_eq!(realpath_lenient(&broken), realpath_lenient(&missing));

        let loop_a = root.join("loop_a");
        let loop_b = root.join("loop_b");
        std::os::unix::fs::symlink(&loop_b, &loop_a).expect("loop a");
        std::os::unix::fs::symlink(&loop_a, &loop_b).expect("loop b");
        let _ = realpath_lenient(&loop_a); // Must terminate without hanging

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_dir_recursive_preserves_src_symlinks_and_unlinks_dst_symlink() {
        let root = std::env::temp_dir().join(format!("split-copy-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        let outside = root.join("outside.txt");
        fs::create_dir_all(src.join("dosdevices")).expect("mkdir src");
        fs::create_dir_all(&dst).expect("mkdir dst");
        fs::write(&outside, b"ORIGINAL").expect("write outside");
        fs::write(src.join("file.txt"), b"NEW").expect("write file");
        std::os::unix::fs::symlink("../drive_c", src.join("dosdevices/c:")).expect("c:");
        std::os::unix::fs::symlink(&outside, dst.join("file.txt")).expect("planted");

        copy_dir_recursive_symlinks(&src, &dst).expect("copy");
        assert_eq!(fs::read(&outside).expect("outside"), b"ORIGINAL");
        assert_eq!(fs::read(dst.join("file.txt")).expect("copied"), b"NEW");
        assert_eq!(
            fs::read_link(dst.join("dosdevices/c:")).expect("link"),
            PathBuf::from("../drive_c")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unescapes_proc_mounts_octal_sequences() {
        assert_eq!(unescape_proc_mount_path("/tmp/my\\040dir\\012line\\134slash\\011tab"), "/tmp/my dir\nline\\slash\ttab");
        assert_eq!(unescape_proc_mount_path("/tmp/\\134040keep"), "/tmp/\\040keep");
    }

    #[test]
    fn run_with_timeout_returns_none_quickly_for_sleeping_child() {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("sleep 10");
        let out = run_with_timeout(&mut cmd, Duration::from_millis(150));
        assert!(out.is_none());
        assert!(start.elapsed() < Duration::from_secs(3), "timeout must be bounded");
    }

    #[test]
    fn reaper_cmdline_matches_exact_slug_after_reaper_flag() {
        let a = ["split-run", "--reaper", "demo", "demo.exe", "123"]
            .map(str::to_string);
        assert!(is_reaper_cmdline(&a, Some("demo")));
        assert!(is_reaper_cmdline(&a, None));

        let other = ["split-run", "--reaper", "other-game", "demo", "123"]
            .map(str::to_string);
        assert!(!is_reaper_cmdline(&other, Some("demo")));
    }
}
