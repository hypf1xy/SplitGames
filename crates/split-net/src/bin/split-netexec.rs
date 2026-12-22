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
            "Kullanim: split-netexec <1|2|3|4> <env_fp> <cmd...>".to_owned(),
        ));
    }

    let slot = parse_slot(&args[1]).map_err(|m| (2, m))?;
    let env_fp = Path::new(&args[2]);
    if !env_fp.is_absolute() {
        return Err((1, "env_fp mutlak yol olmalidir".to_owned()));
    }
    if env_fp.as_os_str().as_bytes().contains(&0) {
        return Err((1, "env_fp NUL bayti iceremez".to_owned()));
    }
    if args[3].is_empty() || args[3].as_bytes().contains(&0) {
        return Err((1, "gecersiz komut adi".to_owned()));
    }

    if !geteuid().is_root() {
        return Err((2, "root olarak calistirilmalidir".to_owned()));
    }

    let pw = validate_sudo_caller().map_err(|m| (2, m))?;

    // 1) Root iken hedef network namespace'e gir.
    enter_netns(slot).map_err(|m| (1, m))?;

    // 2) Yetki dusurme sirasi kritik: initgroups -> setgid -> setuid.
    drop_privileges(&pw).map_err(|m| (1, m))?;

    // 3) env_fp'yi dusurulmus yetkiyle, O_NOFOLLOW + fstat + boyut siniriyle oku.
    let (env_map, watch_pid) =
        read_env_json(env_fp, pw.uid).map_err(|m| (1, format!("Failed to read env ({}): {m}", env_fp.display())))?;

    // Python os.execvp paritesi: PATH env icinde yoksa yalnizca arama icin DEFAULT_PATH kullan.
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
        _ => Err("gecersiz slot (yalnizca 1, 2, 3 veya 4 kabul edilir)".to_owned()),
    }
}

fn parse_strict_u32(s: &str) -> Result<u32, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("gecersiz tamsayi: {s:?}"));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(format!("basinda sifir olan tamsayi reddedildi: {s:?}"));
    }
    s.parse::<u32>()
        .map_err(|_| format!("tamsayi sinir disi: {s:?}"))
}

fn validate_sudo_caller() -> Result<PasswdEntry, String> {
    let sudo_user = std::env::var_os("SUDO_USER")
        .ok_or_else(|| "Valid SUDO_USER/SUDO_UID required (refusing root).".to_owned())?
        .into_string()
        .map_err(|_| "SUDO_USER gecerli UTF-8 degil.".to_owned())?;
    let sudo_uid_s = std::env::var_os("SUDO_UID")
        .ok_or_else(|| "Valid SUDO_USER/SUDO_UID required (refusing root).".to_owned())?
        .into_string()
        .map_err(|_| "SUDO_UID gecerli UTF-8 degil.".to_owned())?;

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
        return Err("passwd pw_name bos".to_owned());
    }
    let name = unsafe { CStr::from_ptr(pw.pw_name) }
        .to_str()
        .map_err(|_| "passwd kullanici adi UTF-8 degil".to_owned())?
        .to_owned();
    Ok(PasswdEntry {
        name,
        uid: pw.pw_uid,
        gid: pw.pw_gid,
    })
}

// nix#2885 nedeniyle getpwnam_r/getpwuid_r dogrudan donus koduyla cagirilir.
fn lookup_passwd_by_name(name: &str) -> Result<Option<PasswdEntry>, String> {
    let c_name = CString::new(name).map_err(|_| "kullanici adinda NUL bayti var".to_owned())?;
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
            "getpwnam_r hatasi: {}",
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
            "getpwuid_r hatasi: {}",
            io::Error::from_raw_os_error(rc)
        ));
    }
}

fn open_nofollow_readonly(path: &Path, extra_flags: libc::c_int) -> Result<OwnedFd, String> {
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| format!("yolda NUL bayti var: {}", path.display()))?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | extra_flags,
        )
    };
    if fd < 0 {
        return Err(format!(
            "acilamadi ({}): {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn fstat_fd(fd: &OwnedFd) -> Result<libc::stat, String> {
    let mut st: libc::stat = unsafe { mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Err(format!("fstat hatasi: {}", io::Error::last_os_error()));
    }
    Ok(st)
}

fn enter_netns(slot: u8) -> Result<(), String> {
    let ns_path = PathBuf::from(format!("/run/netns/split-p{slot}"));
    let ns_fd = open_nofollow_readonly(&ns_path, 0)?;
    let st = fstat_fd(&ns_fd)?;
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(format!("netns regular file degil: {}", ns_path.display()));
    }
    if st.st_uid != 0 {
        return Err(format!("netns root sahibi degil: {}", ns_path.display()));
    }
    setns(ns_fd.as_fd(), CloneFlags::CLONE_NEWNET)
        .map_err(|e| format!("setns(CLONE_NEWNET) hatasi ({}): {e}", ns_path.display()))?;
    Ok(())
}

fn drop_privileges(pw: &PasswdEntry) -> Result<(), String> {
    let user_cstr = CString::new(pw.name.as_str())
        .map_err(|_| "kullanici adinda NUL bayti var".to_owned())?;
    let uid = Uid::from_raw(pw.uid);
    let gid = Gid::from_raw(pw.gid);

    initgroups(&user_cstr, gid).map_err(|e| format!("initgroups hatasi: {e}"))?;
    setgid(gid).map_err(|e| format!("setgid hatasi: {e}"))?;
    setuid(uid).map_err(|e| format!("setuid hatasi: {e}"))?;

    let rg = getresgid().map_err(|e| format!("getresgid hatasi: {e}"))?;
    let ru = getresuid().map_err(|e| format!("getresuid hatasi: {e}"))?;
    if rg.real != gid || rg.effective != gid || rg.saved != gid {
        return Err("GID dusurme dogrulanamadi".to_owned());
    }
    if ru.real != uid || ru.effective != uid || ru.saved != uid {
        return Err("UID dusurme dogrulanamadi".to_owned());
    }
    Ok(())
}

fn read_env_json(
    path: &Path,
    expected_uid: u32,
) -> Result<(BTreeMap<OsString, OsString>, Option<i32>), String> {
    let fd = open_nofollow_readonly(path, libc::O_NONBLOCK)?;
    let st = fstat_fd(&fd)?;
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG || st.st_uid != expected_uid {
        return Err("env file must be a regular file owned by caller".to_owned());
    }
    if st.st_size < 0 || (st.st_size as u64) > MAX_ENV_BYTES {
        return Err(format!("env file exceeds size limit: {} bytes", st.st_size));
    }

    let file = File::from(fd);
    let mut buf = Vec::with_capacity(st.st_size as usize);
    file.take(MAX_ENV_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if (buf.len() as u64) > MAX_ENV_BYTES {
        return Err("env file exceeded size limit while reading".to_owned());
    }

    parse_env_object(&buf)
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
                .ok_or_else(|| "SPLIT_WATCH_PID negatif veya tam sayi degil".to_owned())?;
            u32::try_from(raw).map_err(|_| "SPLIT_WATCH_PID sinir disi".to_owned())?
        }
        _ => return Err("SPLIT_WATCH_PID string veya tamsayi olmalidir".to_owned()),
    };
    if pid_u32 == 0 {
        return Ok(None);
    }
    let pid_i32 =
        i32::try_from(pid_u32).map_err(|_| "SPLIT_WATCH_PID i32 sinir disi".to_owned())?;
    if pid_i32 <= 1 {
        return Err(format!("gecersiz SPLIT_WATCH_PID: {pid_i32}"));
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
            return Err(format!("gecersiz env anahtari: {k:?}"));
        }
        if k == "SPLIT_WATCH_PID" {
            watch_pid = parse_watch_pid_value(v)?;
            continue;
        }
        let s = v
            .as_str()
            .ok_or_else(|| format!("env degeri string olmalidir: {k}"))?;
        if s.contains('\0') {
            return Err(format!("env degeri NUL bayti iceriyor: {k}"));
        }
        env.insert(OsString::from(k), OsString::from(s));
    }
    Ok((env, watch_pid))
}

fn resolve_in_path(cmd: &OsStr, path_env: &OsStr) -> Result<PathBuf, String> {
    let cmd_bytes = cmd.as_bytes();
    if cmd_bytes.is_empty() || cmd_bytes.contains(&0) {
        return Err("gecersiz komut".to_owned());
    }
    if cmd_bytes.contains(&b'/') {
        return Ok(PathBuf::from(cmd));
    }

    for dir in path_env.as_bytes().split(|&b| b == b':') {
        // Bos PATH bilesenini ('.') guvenlik nedeniyle atla.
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
        "komut PATH icinde bulunamadi: {}",
        cmd.to_string_lossy()
    ))
}

fn exec_direct(
    resolved: &Path,
    args: &[OsString],
    env: &BTreeMap<OsString, OsString>,
) -> Result<i32, String> {
    let c_prog = CString::new(resolved.as_os_str().as_bytes())
        .map_err(|_| "komut yolunda NUL bayti var".to_owned())?;
    let mut c_args = Vec::with_capacity(args.len());
    for a in args {
        c_args.push(
            CString::new(a.as_bytes()).map_err(|_| "komut argumaninda NUL bayti var".to_owned())?,
        );
    }
    let mut c_env = Vec::with_capacity(env.len());
    for (k, v) in env {
        let mut entry = Vec::with_capacity(k.len() + 1 + v.len());
        entry.extend_from_slice(k.as_bytes());
        entry.push(b'=');
        entry.extend_from_slice(v.as_bytes());
        c_env.push(CString::new(entry).map_err(|_| "env girdisinde NUL bayti var".to_owned())?);
    }

    // Rust std baslangicta SIGPIPE'i SIG_IGN yapar; exec edilen programa SIG_DFL devret.
    unsafe {
        let _ = signal(Signal::SIGPIPE, SigHandler::SigDfl);
        let _ = signal(Signal::SIGCHLD, SigHandler::SigDfl);
    }

    let err = execve(&c_prog, &c_args, &c_env).unwrap_err();
    Err(format!("execve hatasi ({}): {err}", resolved.display()))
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
        return Err(format!("gecersiz child pid: {child_pid}"));
    }
    let pgrp = Pid::from_raw(child_pid);

    if let Err(e) = killpg(pgrp, Signal::SIGTERM)
        && e != Errno::ESRCH
    {
        return Err(format!("killpg(SIGTERM) hatasi: {e}"));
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
            Err(e) => return Err(format!("shutdown poll hatasi: {e}")),
        }
    }

    // Zombi henuz reap edilmedigi icin PGID bu noktada geri donusturulemez.
    if child_exited {
        // kill(-pgid, 0) zombi lideri canli sayar; yalnizca zombi olmayan uyeleri bekle.
        while pgrp_has_live_member(child_pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if pgrp_has_live_member(child_pid) {
            let _ = killpg(pgrp, Signal::SIGKILL);
        }
    } else {
        let _ = killpg(pgrp, Signal::SIGKILL);
    }

    let _ = waitpid_retry(pgrp).map_err(|e| format!("waitpid hatasi: {e}"))?;
    Ok(())
}

fn run_supervised(
    resolved: &Path,
    args: &[OsString],
    env: &BTreeMap<OsString, OsString>,
    watch_pid: i32,
) -> Result<i32, String> {
    // pidfd_open zombi garantisi icin SIGCHLD varsayilan davranista kalmalidir.
    unsafe {
        signal(Signal::SIGCHLD, SigHandler::SigDfl)
            .map_err(|e| format!("SIGCHLD sifirlama hatasi: {e}"))?;
    }

    // Cocugu baslatmadan once watch_pidfd ac: izlenen surec zaten oluyse baslatma.
    let watch_pidfd = match pidfd_open(watch_pid) {
        Ok(fd) => fd,
        Err(Errno::ESRCH) => return Err(format!("SPLIT_WATCH_PID={watch_pid} zaten sonlanmis")),
        Err(e) => return Err(format!("pidfd_open({watch_pid}) hatasi: {e}")),
    };

    let mut mask = SigSet::empty();
    mask.add(Signal::SIGTERM);
    mask.add(Signal::SIGINT);
    let orig_mask = mask
        .thread_swap_mask(SigmaskHow::SIG_BLOCK)
        .map_err(|e| format!("sigprocmask hatasi: {e}"))?;
    let orig_raw: libc::sigset_t = *orig_mask.as_ref();

    let sig_fd = SignalFd::with_flags(&mask, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)
        .map_err(|e| format!("signalfd hatasi: {e}"))?;

    let mut cmd = Command::new(resolved);
    cmd.arg0(&args[0]);
    if args.len() > 1 {
        cmd.args(&args[1..]);
    }
    cmd.env_clear();
    cmd.envs(env.iter());

    // SAFETY: Closure icinde yalnizca async-signal-safe sigprocmask, signal ve setsid cagrilir.
    unsafe {
        cmd.pre_exec(move || {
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
        .map_err(|e| format!("komut baslatilamadi ({}): {e}", resolved.display()))?;
    let child_pid =
        i32::try_from(child.id()).map_err(|_| "child pid i32 sinir disi".to_owned())?;
    if child_pid <= 1 {
        return Err(format!("gecersiz child pid: {child_pid}"));
    }

    let child_pidfd = match pidfd_open(child_pid) {
        Ok(fd) => fd,
        Err(e) => {
            let _ = killpg(Pid::from_raw(child_pid), Signal::SIGKILL);
            let _ = waitpid_retry(Pid::from_raw(child_pid));
            return Err(format!("child pidfd_open({child_pid}) hatasi: {e}"));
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
                return Err(format!("poll hatasi: {e}"));
            }
        }

        let child_rev = fds[0].revents().unwrap_or(PollFlags::empty());
        let watch_rev = fds[1].revents().unwrap_or(PollFlags::empty());
        let sig_rev = fds[2].revents().unwrap_or(PollFlags::empty());

        if child_rev.intersects(PollFlags::POLLIN | PollFlags::POLLHUP | PollFlags::POLLERR) {
            let status = waitpid_retry(Pid::from_raw(child_pid))
                .map_err(|e| format!("waitpid hatasi: {e}"))?;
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
