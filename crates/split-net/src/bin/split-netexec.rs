use std::collections::BTreeMap;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::mem;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::ptr;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sched::{CloneFlags, setns};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SigHandler, SigSet, SigmaskHow, Signal, killpg, signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};
use nix::sys::wait::{WaitStatus, waitpid};
use nix::unistd::{
    Gid, Pid, Uid, execve, geteuid, getresgid, getresuid, initgroups, setgid, setuid,
};
use serde_json::Value;

const MIN_USER_UID: u32 = 1000;
const MAX_ENV_BYTES: u64 = 1024 * 1024; // 1 MiB
const SHUTDOWN_GRACE: Duration = Duration::from_secs(6);
const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

#[derive(Debug, Clone, PartialEq, Eq)]
struct PasswdEntry {
    name: String,
    uid: u32,
    gid: u32,
}

fn main() {
    let code = match run() {
        Ok(c) => c,
        Err((code, msg)) => {
            eprintln!("[split-netexec] {msg}");
            code
        }
    };
    exit(code);
}

fn run() -> Result<i32, (i32, String)> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.len() < 4 {
        return Err((
            1,
            "Usage: split-netexec <1|2|3|4> <env_fp> <cmd...>".to_owned(),
        ));
    }

    let slot = parse_slot(&args[1]).map_err(|m| (2, m))?;
    let env_fp = Path::new(&args[2]);
    if !env_fp.is_absolute() {
        return Err((1, "env_fp must be an absolute path".to_owned()));
    }
    if env_fp.as_os_str().as_bytes().contains(&0) {
        return Err((1, "env_fp must not contain NUL bytes".to_owned()));
    }
    if args[3].is_empty() || args[3].as_bytes().contains(&0) {
        return Err((1, "invalid command name".to_owned()));
    }

    if !geteuid().is_root() {
        return Err((2, "must be run as root".to_owned()));
    }

    let pw = validate_sudo_caller().map_err(|m| (2, m))?;

    // 1) Enter target network namespace while still root.
    enter_netns(slot).map_err(|m| (1, m))?;

    // 2) Critical privilege drop order: initgroups -> setgid -> setuid.
    drop_privileges(&pw).map_err(|m| (1, m))?;

    // 3) Read and immediately unlink caller-owned env_fp under dropped privileges.
    let (env_map, watch_pid) =
        read_env_json(env_fp, pw.uid).map_err(|m| (1, format!("Failed to read env ({}): {m}", env_fp.display())))?;

    if let Some(wpid) = watch_pid {
        verify_watch_pid_owner(wpid, pw.uid).map_err(|m| (1, m))?;
    }

    // Python os.execvp parity: if PATH is missing from env, use DEFAULT_PATH for lookup only.
    let path_val = env_map
        .get(&OsString::from("PATH"))
        .map(OsString::as_os_str)
        .unwrap_or_else(|| OsStr::new(DEFAULT_PATH));
    let resolved_cmd = resolve_in_path(&args[3], path_val).map_err(|m| (127, m))?;

    match watch_pid {
        None => exec_direct(&resolved_cmd, &args[3..], &env_map).map_err(|m| (1, m)),
        Some(wpid) => run_supervised(&resolved_cmd, &args[3..], &env_map, wpid).map_err(|m| (1, m)),
    }
}

fn parse_slot(raw: &OsStr) -> Result<u8, String> {
    match raw.as_bytes() {
        b"1" => Ok(1),
        b"2" => Ok(2),
        b"3" => Ok(3),
        b"4" => Ok(4),
        _ => Err("invalid slot (only 1, 2, 3, or 4 is accepted)".to_owned()),
    }
}

fn parse_strict_u32(s: &str) -> Result<u32, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid unsigned integer: {s:?}"));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(format!("leading zeroes rejected in integer: {s:?}"));
    }
    s.parse::<u32>()
        .map_err(|_| format!("integer out of range: {s:?}"))
}

fn validate_sudo_caller() -> Result<PasswdEntry, String> {
    let sudo_user = std::env::var_os("SUDO_USER")
        .ok_or_else(|| "Valid SUDO_USER/SUDO_UID required (refusing root).".to_owned())?
        .into_string()
        .map_err(|_| "SUDO_USER is not valid UTF-8.".to_owned())?;
    let sudo_uid_s = std::env::var_os("SUDO_UID")
        .ok_or_else(|| "Valid SUDO_USER/SUDO_UID required (refusing root).".to_owned())?
        .into_string()
        .map_err(|_| "SUDO_UID is not valid UTF-8.".to_owned())?;

    let sudo_user = sudo_user.trim();
    let sudo_uid_s = sudo_uid_s.trim();
    if sudo_user.is_empty()
        || sudo_user == "root"
        || sudo_user.contains('\0')
        || sudo_user.contains(':')
    {
        return Err("Valid SUDO_USER/SUDO_UID required (refusing root).".to_owned());
    }

    let sudo_uid = parse_strict_u32(sudo_uid_s)
        .map_err(|_| "Valid SUDO_USER/SUDO_UID required (refusing root).".to_owned())?;
    if sudo_uid < MIN_USER_UID {
        return Err("SUDO_USER/SUDO_UID mismatch or system user.".to_owned());
    }

    let by_name = lookup_passwd_by_name(sudo_user)?
        .ok_or_else(|| "SUDO_USER/SUDO_UID mismatch or system user.".to_owned())?;
    let by_uid = lookup_passwd_by_uid(sudo_uid)?
        .ok_or_else(|| "SUDO_USER/SUDO_UID mismatch or system user.".to_owned())?;

    if by_name.name != sudo_user
        || by_name.uid != sudo_uid
        || by_uid.name != sudo_user
        || by_uid.uid != sudo_uid
        || by_name.gid != by_uid.gid
        || by_name.uid < MIN_USER_UID
        || by_name.gid == 0
    {
        return Err("SUDO_USER/SUDO_UID mismatch or system user.".to_owned());
    }

    Ok(by_name)
}

fn initial_pw_buf_len() -> usize {
    let raw = unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) };
    if raw <= 0 {
        4096
    } else {
        (raw as usize).clamp(1024, 16 * 1024)
    }
}

fn copy_passwd(pw: &libc::passwd) -> Result<PasswdEntry, String> {
    if pw.pw_name.is_null() {
        return Err("passwd pw_name is null".to_owned());
    }
    let name = unsafe { CStr::from_ptr(pw.pw_name) }
        .to_str()
        .map_err(|_| "passwd username is not valid UTF-8".to_owned())?
        .to_owned();
    Ok(PasswdEntry {
        name,
        uid: pw.pw_uid,
        gid: pw.pw_gid,
    })
}

// Direct getpwnam_r/getpwuid_r return-code handling due to nix#2885.
fn lookup_passwd_by_name(name: &str) -> Result<Option<PasswdEntry>, String> {
    let c_name = CString::new(name).map_err(|_| "username contains NUL byte".to_owned())?;
    let mut buf = vec![0u8; initial_pw_buf_len()];

    loop {
        let mut pwd: libc::passwd = unsafe { mem::zeroed() };
        let mut result: *mut libc::passwd = ptr::null_mut();
        let rc = unsafe {
            libc::getpwnam_r(
                c_name.as_ptr(),
                &mut pwd,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            )
        };
        if rc == 0 {
            if result.is_null() {
                return Ok(None);
            }
            return copy_passwd(unsafe { &*result }).map(Some);
        }
        if rc == libc::ERANGE && buf.len() < 1024 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        return Err(format!(
            "getpwnam_r failed: {}",
            io::Error::from_raw_os_error(rc)
        ));
    }
}

fn lookup_passwd_by_uid(uid: u32) -> Result<Option<PasswdEntry>, String> {
    let mut buf = vec![0u8; initial_pw_buf_len()];

    loop {
        let mut pwd: libc::passwd = unsafe { mem::zeroed() };
        let mut result: *mut libc::passwd = ptr::null_mut();
        let rc = unsafe {
            libc::getpwuid_r(
                uid,
                &mut pwd,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            )
        };
        if rc == 0 {
            if result.is_null() {
                return Ok(None);
            }
            return copy_passwd(unsafe { &*result }).map(Some);
        }
        if rc == libc::ERANGE && buf.len() < 1024 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        return Err(format!(
            "getpwuid_r failed: {}",
            io::Error::from_raw_os_error(rc)
        ));
    }
}

fn open_nofollow_readonly(path: &Path, extra_flags: libc::c_int) -> Result<OwnedFd, String> {
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| format!("path contains NUL byte: {}", path.display()))?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | extra_flags,
        )
    };
    if fd < 0 {
        return Err(format!(
            "failed to open ({}): {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn fstat_fd(fd: &OwnedFd) -> Result<libc::stat, String> {
    let mut st: libc::stat = unsafe { mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Err(format!("fstat failed: {}", io::Error::last_os_error()));
    }
    Ok(st)
}

fn enter_netns(slot: u8) -> Result<(), String> {
    let ns_path = PathBuf::from(format!("/run/netns/split-p{slot}"));
    let ns_fd = open_nofollow_readonly(&ns_path, 0)?;
    let st = fstat_fd(&ns_fd)?;
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(format!("netns is not a regular file: {}", ns_path.display()));
    }
    if st.st_uid != 0 {
        return Err(format!("netns is not owned by root: {}", ns_path.display()));
    }
    setns(ns_fd.as_fd(), CloneFlags::CLONE_NEWNET)
        .map_err(|e| format!("setns(CLONE_NEWNET) failed ({}): {e}", ns_path.display()))?;
    Ok(())
}

fn drop_privileges(pw: &PasswdEntry) -> Result<(), String> {
    let user_cstr = CString::new(pw.name.as_str())
        .map_err(|_| "username contains NUL byte".to_owned())?;
    let uid = Uid::from_raw(pw.uid);
    let gid = Gid::from_raw(pw.gid);

    initgroups(&user_cstr, gid).map_err(|e| format!("initgroups failed: {e}"))?;
    setgid(gid).map_err(|e| format!("setgid failed: {e}"))?;
    setuid(uid).map_err(|e| format!("setuid failed: {e}"))?;

    let rg = getresgid().map_err(|e| format!("getresgid failed: {e}"))?;
    let ru = getresuid().map_err(|e| format!("getresuid failed: {e}"))?;
    if rg.real != gid || rg.effective != gid || rg.saved != gid {
        return Err("GID drop verification failed".to_owned());
    }
    if ru.real != uid || ru.effective != uid || ru.saved != uid {
        return Err("UID drop verification failed".to_owned());
    }
    Ok(())
}

fn read_env_json(
    path: &Path,
    expected_uid: u32,
) -> Result<(BTreeMap<OsString, OsString>, Option<i32>), String> {
    let fd = open_nofollow_readonly(path, libc::O_NONBLOCK)?;
    let st = fstat_fd(&fd)?;
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG
        || st.st_uid != expected_uid
        || (st.st_mode & 0o022) != 0
    {
        return Err("env file must be a regular file owned by caller and not group/world-writable".to_owned());
    }
    if st.st_size < 0 || (st.st_size as u64) > MAX_ENV_BYTES {
        let _ = std::fs::remove_file(path);
        return Err(format!("env file exceeds size limit: {} bytes", st.st_size));
    }

    let file = File::from(fd);
    let mut buf = Vec::with_capacity(st.st_size as usize);
    let read_res = file.take(MAX_ENV_BYTES + 1).read_to_end(&mut buf);
    // Remove caller-owned 0600 temp env file immediately after reading (whether parse succeeds or fails).
    let _ = std::fs::remove_file(path);
    read_res.map_err(|e| e.to_string())?;
    if (buf.len() as u64) > MAX_ENV_BYTES {
        return Err("env file exceeded size limit while reading".to_owned());
    }

    parse_env_object(&buf)
}

fn parse_proc_status_uids(status: &str) -> Option<(u32, u32)> {
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let mut cols = rest.split_ascii_whitespace();
            let ruid = cols.next()?.parse::<u32>().ok()?;
            let euid = cols.next()?.parse::<u32>().ok()?;
            return Some((ruid, euid));
        }
    }
    None
}

fn verify_watch_pid_owner(watch_pid: i32, expected_uid: u32) -> Result<(), String> {
    let status_path = format!("/proc/{watch_pid}/status");
    let raw = std::fs::read_to_string(&status_path)
        .map_err(|e| format!("failed to inspect SPLIT_WATCH_PID={watch_pid}: {e}"))?;
    let (ruid, euid) = parse_proc_status_uids(&raw)
        .ok_or_else(|| format!("missing Uid in /proc/{watch_pid}/status"))?;
    if ruid != expected_uid || euid != expected_uid {
        return Err(format!(
            "SPLIT_WATCH_PID={watch_pid} owner mismatch (ruid={ruid}, euid={euid}, expected={expected_uid})"
        ));
    }
    Ok(())
}

/// Async-signal-safe CLOEXEC enforcement on inherited FDs >= 3 before exec.
unsafe fn close_inherited_fds_cloexec() {
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
    let rc = unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC) };
    if rc == 0 {
        return;
    }
    let dir_c = c"/proc/self/fd";
    let dir = unsafe { libc::opendir(dir_c.as_ptr()) };
    if dir.is_null() {
        return;
    }
    let dir_fd = unsafe { libc::dirfd(dir) };
    loop {
        let ent = unsafe { libc::readdir(dir) };
        if ent.is_null() {
            break;
        }
        let name_ptr = unsafe { (*ent).d_name.as_ptr() };
        let name_bytes = unsafe { CStr::from_ptr(name_ptr) }.to_bytes();
        let mut fd_num: i32 = 0;
        let mut valid = !name_bytes.is_empty();
        for &b in name_bytes {
            if !b.is_ascii_digit() {
                valid = false;
                break;
            }
            fd_num = fd_num.saturating_mul(10).saturating_add((b - b'0') as i32);
        }
        if valid && fd_num >= 3 && fd_num != dir_fd {
            let flags = unsafe { libc::fcntl(fd_num, libc::F_GETFD) };
            if flags >= 0 {
                let _ = unsafe { libc::fcntl(fd_num, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
            }
        }
    }
    unsafe { libc::closedir(dir) };
}

fn parse_watch_pid_value(val: &Value) -> Result<Option<i32>, String> {
    let pid_u32 = match val {
        Value::Null => return Ok(None),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return Ok(None);
            }
            parse_strict_u32(t)?
        }
        Value::Number(n) => {
            let raw = n
                .as_u64()
                .ok_or_else(|| "SPLIT_WATCH_PID must be a non-negative integer".to_owned())?;
            u32::try_from(raw).map_err(|_| "SPLIT_WATCH_PID out of u32 range".to_owned())?
        }
        _ => return Err("SPLIT_WATCH_PID must be a string or integer".to_owned()),
    };
    if pid_u32 == 0 {
        return Ok(None);
    }
    let pid_i32 =
        i32::try_from(pid_u32).map_err(|_| "SPLIT_WATCH_PID out of i32 range".to_owned())?;
    if pid_i32 <= 1 {
        return Err(format!("invalid SPLIT_WATCH_PID: {pid_i32}"));
    }
    Ok(Some(pid_i32))
}

fn parse_env_object(bytes: &[u8]) -> Result<(BTreeMap<OsString, OsString>, Option<i32>), String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let obj = value
        .as_object()
        .ok_or_else(|| "env JSON must be a dict".to_owned())?;

    let mut env = BTreeMap::new();
    let mut watch_pid = None;
    for (k, v) in obj {
        if k.is_empty() || k.contains('=') || k.contains('\0') {
            return Err(format!("invalid env key: {k:?}"));
        }
        if k == "SPLIT_WATCH_PID" {
            watch_pid = parse_watch_pid_value(v)?;
            continue;
        }
        let s = v
            .as_str()
            .ok_or_else(|| format!("env value must be string: {k}"))?;
        if s.contains('\0') {
            return Err(format!("env value contains NUL byte: {k}"));
        }
        env.insert(OsString::from(k), OsString::from(s));
    }
    Ok((env, watch_pid))
}

fn resolve_in_path(cmd: &OsStr, path_env: &OsStr) -> Result<PathBuf, String> {
    let cmd_bytes = cmd.as_bytes();
    if cmd_bytes.is_empty() || cmd_bytes.contains(&0) {
        return Err("invalid command".to_owned());
    }
    if cmd_bytes.contains(&b'/') {
        return Ok(PathBuf::from(cmd));
    }

    for dir in path_env.as_bytes().split(|&b| b == b':') {
        // Skip empty PATH entry ('.') for security.
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(OsStr::from_bytes(dir)).join(cmd);
        let Ok(c_cand) = CString::new(candidate.as_os_str().as_bytes()) else {
            continue;
        };
        if candidate.is_file() && unsafe { libc::access(c_cand.as_ptr(), libc::X_OK) } == 0 {
            return Ok(candidate);
        }
    }
    Err(format!(
        "command not found in PATH: {}",
        cmd.to_string_lossy()
    ))
}

fn exec_direct(
    resolved: &Path,
    args: &[OsString],
    env: &BTreeMap<OsString, OsString>,
) -> Result<i32, String> {
    let c_prog = CString::new(resolved.as_os_str().as_bytes())
        .map_err(|_| "command path contains NUL byte".to_owned())?;
    let mut c_args = Vec::with_capacity(args.len());
    for a in args {
        c_args.push(
            CString::new(a.as_bytes()).map_err(|_| "command argument contains NUL byte".to_owned())?,
        );
    }
    let mut c_env = Vec::with_capacity(env.len());
    for (k, v) in env {
        let mut entry = Vec::with_capacity(k.len() + 1 + v.len());
        entry.extend_from_slice(k.as_bytes());
        entry.push(b'=');
        entry.extend_from_slice(v.as_bytes());
        c_env.push(CString::new(entry).map_err(|_| "env entry contains NUL byte".to_owned())?);
    }

    // Restore SIG_DFL for SIGPIPE/SIGCHLD and mark extra FDs CLOEXEC before exec.
    unsafe {
        let _ = signal(Signal::SIGPIPE, SigHandler::SigDfl);
        let _ = signal(Signal::SIGCHLD, SigHandler::SigDfl);
        close_inherited_fds_cloexec();
    }

    let err = execve(&c_prog, &c_args, &c_env).unwrap_err();
    Err(format!("execve failed ({}): {err}", resolved.display()))
}

fn pidfd_open(pid: i32) -> Result<OwnedFd, Errno> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0u32) };
    if fd < 0 {
        return Err(Errno::last());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

fn status_to_exit_code(status: WaitStatus) -> i32 {
    match status {
        WaitStatus::Exited(_, code) => code,
        WaitStatus::Signaled(_, sig, _) => 128 + (sig as i32),
        _ => 1,
    }
}

fn waitpid_retry(pid: Pid) -> Result<WaitStatus, Errno> {
    loop {
        match waitpid(pid, None) {
            Ok(status) => return Ok(status),
            Err(Errno::EINTR) => continue,
            Err(e) => return Err(e),
        }
    }
}

fn pgrp_alive(pgid: i32) -> bool {
    if pgid <= 1 {
        return false;
    }
    let rc = unsafe { libc::kill(-pgid, 0) };
    rc == 0 || Errno::last() == Errno::EPERM
}

fn parse_proc_stat_state_pgrp(stat: &str) -> Option<(char, i32)> {
    let (_, after_comm) = stat.rsplit_once(')')?;
    let mut fields = after_comm.split_ascii_whitespace();
    let state = fields.next()?.chars().next()?;
    let _ppid = fields.next()?;
    let pgrp = fields.next()?.parse::<i32>().ok()?;
    Some((state, pgrp))
}

fn pgrp_has_live_member(pgid: i32) -> bool {
    if pgid <= 1 {
        return false;
    }
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return pgrp_alive(pgid);
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let bytes = name.as_bytes();
        if bytes.is_empty() || !bytes.iter().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(raw) = std::fs::read(entry.path().join("stat")) else {
            continue;
        };
        let stat = String::from_utf8_lossy(&raw);
        if let Some((state, pgrp)) = parse_proc_stat_state_pgrp(&stat)
            && pgrp == pgid
            && !matches!(state, 'Z' | 'X' | 'x')
        {
            return true;
        }
    }
    false
}

fn terminate_pgrp_and_reap(child_pid: i32, child_pidfd: &OwnedFd) -> Result<(), String> {
    if child_pid <= 1 {
        return Err(format!("invalid child pid: {child_pid}"));
    }
    let pgrp = Pid::from_raw(child_pid);

    if let Err(e) = killpg(pgrp, Signal::SIGTERM)
        && e != Errno::ESRCH
    {
        return Err(format!("killpg(SIGTERM) failed: {e}"));
    }

    let deadline = Instant::now() + SHUTDOWN_GRACE;
    let mut child_exited = false;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ms = u16::try_from(remaining.as_millis().min(u16::MAX as u128)).unwrap_or(u16::MAX);
        let mut fds = [PollFd::new(child_pidfd.as_fd(), PollFlags::POLLIN)];
        match poll(&mut fds, PollTimeout::from(ms)) {
            Ok(0) => break,
            Ok(_) => {
                let rev = fds[0].revents().unwrap_or(PollFlags::empty());
                if rev.intersects(PollFlags::POLLIN | PollFlags::POLLHUP | PollFlags::POLLERR) {
                    child_exited = true;
                    break;
                }
            }
            Err(Errno::EINTR) => continue,
            Err(e) => return Err(format!("shutdown poll failed: {e}")),
        }
    }

    if child_exited {
        while pgrp_has_live_member(child_pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if pgrp_has_live_member(child_pid) {
            let _ = killpg(pgrp, Signal::SIGKILL);
        }
    } else {
        let _ = killpg(pgrp, Signal::SIGKILL);
    }

    let _ = waitpid_retry(pgrp).map_err(|e| format!("waitpid failed: {e}"))?;
    // Drain any remaining children belonging to the process group.
    let neg_pgrp = Pid::from_raw(-child_pid);
    loop {
        match waitpid(neg_pgrp, Some(nix::sys::wait::WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) | Err(Errno::ECHILD) => break,
            Err(Errno::EINTR) => continue,
            Err(_) => break,
            Ok(_) => continue,
        }
    }
    Ok(())
}

fn run_supervised(
    resolved: &Path,
    args: &[OsString],
    env: &BTreeMap<OsString, OsString>,
    watch_pid: i32,
) -> Result<i32, String> {
    // SIGCHLD must stay SIG_DFL for pidfd_open exit readiness.
    unsafe {
        signal(Signal::SIGCHLD, SigHandler::SigDfl)
            .map_err(|e| format!("SIGCHLD reset failed: {e}"))?;
    }

    let watch_pidfd = match pidfd_open(watch_pid) {
        Ok(fd) => fd,
        Err(Errno::ESRCH) => return Err(format!("SPLIT_WATCH_PID={watch_pid} already exited")),
        Err(e) => return Err(format!("pidfd_open({watch_pid}) failed: {e}")),
    };

    let mut mask = SigSet::empty();
    mask.add(Signal::SIGTERM);
    mask.add(Signal::SIGINT);
    let orig_mask = mask
        .thread_swap_mask(SigmaskHow::SIG_BLOCK)
        .map_err(|e| format!("sigprocmask failed: {e}"))?;
    let orig_raw: libc::sigset_t = *orig_mask.as_ref();

    let sig_fd = SignalFd::with_flags(&mask, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)
        .map_err(|e| format!("signalfd failed: {e}"))?;

    let mut cmd = Command::new(resolved);
    cmd.arg0(&args[0]);
    if args.len() > 1 {
        cmd.args(&args[1..]);
    }
    cmd.env_clear();
    cmd.envs(env.iter());

    // SAFETY: Only async-signal-safe syscalls are invoked in pre_exec.
    unsafe {
        cmd.pre_exec(move || {
            close_inherited_fds_cloexec();
            if libc::sigprocmask(libc::SIG_SETMASK, &orig_raw, ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::signal(libc::SIGPIPE, libc::SIG_DFL) == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
            if libc::signal(libc::SIGCHLD, libc::SIG_DFL) == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn ({}): {e}", resolved.display()))?;
    let child_pid =
        i32::try_from(child.id()).map_err(|_| "child pid out of i32 range".to_owned())?;
    if child_pid <= 1 {
        return Err(format!("invalid child pid: {child_pid}"));
    }

    let child_pidfd = match pidfd_open(child_pid) {
        Ok(fd) => fd,
        Err(e) => {
            let _ = killpg(Pid::from_raw(child_pid), Signal::SIGKILL);
            let _ = waitpid_retry(Pid::from_raw(child_pid));
            return Err(format!("child pidfd_open({child_pid}) failed: {e}"));
        }
    };

    let trigger_signal: Option<i32>;
    loop {
        let mut fds = [
            PollFd::new(child_pidfd.as_fd(), PollFlags::POLLIN),
            PollFd::new(watch_pidfd.as_fd(), PollFlags::POLLIN),
            PollFd::new(sig_fd.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut fds, PollTimeout::NONE) {
            Ok(_) => {}
            Err(Errno::EINTR) => continue,
            Err(e) => {
                let _ = terminate_pgrp_and_reap(child_pid, &child_pidfd);
                return Err(format!("poll failed: {e}"));
            }
        }

        let child_rev = fds[0].revents().unwrap_or(PollFlags::empty());
        let watch_rev = fds[1].revents().unwrap_or(PollFlags::empty());
        let sig_rev = fds[2].revents().unwrap_or(PollFlags::empty());

        if child_rev.intersects(PollFlags::POLLIN | PollFlags::POLLHUP | PollFlags::POLLERR) {
            let status = waitpid_retry(Pid::from_raw(child_pid))
                .map_err(|e| format!("waitpid failed: {e}"))?;
            return Ok(status_to_exit_code(status));
        }

        if sig_rev.intersects(PollFlags::POLLIN) {
            let mut got_sig = None;
            while let Ok(Some(info)) = sig_fd.read_signal() {
                if got_sig.is_none() {
                    got_sig = Some(info.ssi_signo as i32);
                }
            }
            if got_sig.is_some() {
                trigger_signal = got_sig;
                break;
            }
        }

        if watch_rev.intersects(PollFlags::POLLIN | PollFlags::POLLHUP | PollFlags::POLLERR) {
            trigger_signal = None;
            break;
        }
    }

    terminate_pgrp_and_reap(child_pid, &child_pidfd)?;
    Ok(trigger_signal.map_or(1, |sig| 128 + sig))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_validation() {
        for s in ["1", "2", "3", "4"] {
            assert!(parse_slot(OsStr::new(s)).is_ok());
        }
        for bad in ["", "0", "5", "01", "1 ", "../1", "p1"] {
            assert!(parse_slot(OsStr::new(bad)).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn strict_u32_validation() {
        assert_eq!(parse_strict_u32("0").unwrap(), 0);
        assert_eq!(parse_strict_u32("1000").unwrap(), 1000);
        for bad in ["", "01", "+1000", "-1", "1000 ", "abc"] {
            assert!(parse_strict_u32(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn env_json_and_watch_pid_parsing() {
        let ok = br#"{"FOO":"bar","SPLIT_WATCH_PID":"1234"}"#;
        let (map, wp) = parse_env_object(ok).unwrap();
        assert_eq!(map.get(&OsString::from("FOO")), Some(&OsString::from("bar")));
        assert!(!map.contains_key(&OsString::from("SPLIT_WATCH_PID")));
        assert_eq!(wp, Some(1234));

        let (_, wp_num) = parse_env_object(br#"{"SPLIT_WATCH_PID":4321}"#).unwrap();
        assert_eq!(wp_num, Some(4321));

        let (_, wp_zero) = parse_env_object(br#"{"SPLIT_WATCH_PID":"0"}"#).unwrap();
        assert_eq!(wp_zero, None);

        assert!(parse_env_object(br#"["not-object"]"#).is_err());
        assert!(parse_env_object(br#"{"BAD=KEY":"1"}"#).is_err());
        assert!(parse_env_object(br#"{"NONSTR":123}"#).is_err());
        assert!(parse_env_object(br#"{"SPLIT_WATCH_PID":"1"}"#).is_err());
        assert!(parse_env_object(br#"{"SPLIT_WATCH_PID":"0123"}"#).is_err());
    }

    #[test]
    fn parses_proc_status_uid_line() {
        let sample = "Name:\tgamescope\nUmask:\t0022\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(parse_proc_status_uids(sample), Some((1000, 1000)));
        assert_eq!(parse_proc_status_uids("Name:\tinit\n"), None);
    }

    #[test]
    fn parses_proc_stat_with_spaces_and_parens_in_comm() {
        let zombie = "4242 (my (weird) game) Z 100 4242 4242 0 -1 4194304 0 0 0 0 0 0 0 0 20 0 1 0 1 0 0";
        assert_eq!(parse_proc_stat_state_pgrp(zombie), Some(('Z', 4242)));
        let live = "4243 (child proc) S 4242 4242 4242 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 1 0 0";
        assert_eq!(parse_proc_stat_state_pgrp(live), Some(('S', 4242)));
        assert_eq!(parse_proc_stat_state_pgrp("broken"), None);
    }

    // terminate_pgrp_and_reap cocugu waitpid_retry ile reap eder; child.wait() ECHILD doner.
    #[allow(clippy::zombie_processes)]
    #[test]
    fn terminate_pgrp_does_not_stall_on_zombie_leader() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "exec sleep 30"]);
        // SAFETY: closure icinde yalnizca async-signal-safe setsid cagrilir.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn().expect("spawn sleep");
        let child_pid = i32::try_from(child.id()).expect("pid i32");
        let child_pidfd = pidfd_open(child_pid).expect("pidfd_open");

        let start = Instant::now();
        terminate_pgrp_and_reap(child_pid, &child_pidfd).expect("terminate_pgrp_and_reap");
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "temiz kapanis zombi lider yuzunden takildi: {:?}",
            start.elapsed()
        );
    }
}
