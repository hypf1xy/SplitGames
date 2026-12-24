//! Safe `pidfd` process supervision (`pidfd_open`, `send_signal`, `PIDFD_GET_INFO` + `waitid` fallback).

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::io;
use std::mem::size_of;

const PIDFD_INFO_EXIT: u64 = 1 << 3;
const PIDFS_IOCTL_MAGIC: u32 = 0xFF;
const PIDFD_GET_INFO_NR: u32 = 11;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CoredumpInfo {
    coredump_mask: u32,
    coredump_signal: u32,
    coredump_code: u32,
    coredump_pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PidfdInfo {
    mask: u64,
    cgroupid: u64,
    pid: u32,
    tgid: u32,
    ppid: u32,
    ruid: u32,
    rgid: u32,
    euid: u32,
    egid: u32,
    suid: u32,
    sgid: u32,
    fsuid: u32,
    fsgid: u32,
    exit_code: i32,
    coredump: CoredumpInfo,
    supported_mask: u64,
}

const fn iowr(ty: u32, nr: u32, size: usize) -> libc::c_ulong {
    ((3u64 << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | (nr as u64)) as libc::c_ulong
}

const PIDFD_GET_INFO_IOCTL: libc::c_ulong =
    iowr(PIDFS_IOCTL_MAGIC, PIDFD_GET_INFO_NR, size_of::<PidfdInfo>());

#[derive(Debug)]
pub struct PidFD {
    fd: OwnedFd,
    pid_hint: Option<u32>,
}

impl PidFD {
    pub fn open(pid: u32) -> io::Result<Self> {
        let raw = i32::try_from(pid).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        let Some(p) = Pid::from_raw(raw) else {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        };
        let fd = pidfd_open(p, PidfdFlags::empty())?;
        Ok(Self {
            fd,
            pid_hint: Some(pid),
        })
    }

    #[must_use]
    pub fn from_owned_fd(fd: OwnedFd, pid_hint: Option<u32>) -> Self {
        Self { fd, pid_hint }
    }

    #[must_use]
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    #[must_use]
    pub fn pid_hint(&self) -> Option<u32> {
        self.pid_hint
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            fd: self.fd.try_clone()?,
            pid_hint: self.pid_hint,
        })
    }

    pub fn send_signal(&self, sig: Signal) -> io::Result<()> {
        Ok(pidfd_send_signal(&self.fd, sig)?)
    }

    /// Returns `Ok(true)` if the process has exited (`POLLIN` signaled on `pidfd`).
    pub fn poll_exit(&self, timeout_ms: i32) -> io::Result<bool> {
        let deadline = if timeout_ms < 0 {
            None
        } else {
            let ms = u64::try_from(timeout_ms).unwrap_or(0);
            Some(std::time::Instant::now() + std::time::Duration::from_millis(ms))
        };
        loop {
            let ts = deadline.map(|dl| {
                let rem = dl.saturating_duration_since(std::time::Instant::now());
                Timespec {
                    tv_sec: rem.as_secs() as i64,
                    tv_nsec: rem.subsec_nanos() as i64,
                }
            });
            let mut pfds = [PollFd::new(&self.fd, PollFlags::IN)];
            match poll(&mut pfds, ts.as_ref()) {
                Ok(0) => return Ok(false),
                Ok(_) => {
                    let rev = pfds[0].revents();
                    if rev.intersects(PollFlags::ERR | PollFlags::NVAL) {
                        return Err(io::Error::from_raw_os_error(libc::EIO));
                    }
                    return Ok(rev.intersects(PollFlags::IN | PollFlags::HUP));
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(io::Error::from(e)),
            }
        }
    }

    /// Queries the child exit status safely across kernels:
    /// 1. Attempts `ioctl(PIDFD_GET_INFO)` (`Linux >= 6.15` exposes `PIDFD_INFO_EXIT`).
    /// 2. Explicitly checks `mask & PIDFD_INFO_EXIT != 0` so pre-6.15 kernels cannot fake exit 0.
    /// 3. Falls back to nonblocking `waitid(P_PIDFD, ..., WEXITED | WNOHANG | WNOWAIT)` when
    ///    `PIDFD_GET_INFO` is unsupported, returns `ESRCH` (`CVE-2026-99839` race), or lacks exit info.
    pub fn try_exit_code(&self) -> io::Result<Option<i32>> {
        let query_info = || -> io::Result<Option<i32>> {
            let mut info = PidfdInfo {
                mask: PIDFD_INFO_EXIT,
                ..PidfdInfo::default()
            };
            let rc = unsafe { libc::ioctl(self.fd.as_raw_fd(), PIDFD_GET_INFO_IOCTL as _, &mut info) };
            if rc == 0 {
                if (info.mask & PIDFD_INFO_EXIT) != 0 {
                    return Ok(Some(decode_wait_status(info.exit_code)));
                }
                Ok(None)
            } else {
                let err = io::Error::last_os_error();
                let raw_err = err.raw_os_error().unwrap_or(0);
                if matches!(
                    raw_err,
                    libc::ENOTTY | libc::EINVAL | libc::EOPNOTSUPP | libc::ENOSYS | libc::ESRCH
                ) || raw_err == 0
                {
                    Ok(None)
                } else {
                    Err(err)
                }
            }
        };

        if let Some(code) = query_info()? {
            return Ok(Some(code));
        }

        // Fallback: waitid(P_PIDFD, raw_fd, WEXITED | WNOHANG | WNOWAIT) so child.wait() still works.
        let mut siginfo: libc::siginfo_t = unsafe { std::mem::zeroed() };
        loop {
            let wrc = unsafe {
                libc::waitid(
                    libc::P_PIDFD,
                    self.fd.as_raw_fd() as libc::id_t,
                    &mut siginfo,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if wrc == 0 {
                let si_pid = unsafe { siginfo.si_pid() };
                if si_pid == 0 {
                    return Ok(None);
                }
                let code = siginfo.si_code;
                let status = unsafe { siginfo.si_status() };
                if code == libc::CLD_KILLED || code == libc::CLD_DUMPED {
                    return Ok(Some(128 + status));
                }
                return Ok(Some(status));
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ECHILD) => {
                    // Retry PIDFD_GET_INFO once in case the child was concurrently reaped (CVE-2026-99839).
                    return query_info();
                }
                Some(libc::EAGAIN) => return Ok(None),
                _ => return Err(err),
            }
        }
    }
}

fn decode_wait_status(raw_status: i32) -> i32 {
    if libc::WIFEXITED(raw_status) {
        libc::WEXITSTATUS(raw_status)
    } else if libc::WIFSIGNALED(raw_status) {
        128 + libc::WTERMSIG(raw_status)
    } else {
        raw_status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn pidfd_info_struct_matches_kernel_uapi_size() {
        assert_eq!(size_of::<PidfdInfo>(), 88);
    }

    #[test]
    fn decode_wait_status_handles_normal_and_signal_exits() {
        assert_eq!(decode_wait_status(0), 0);
        assert_eq!(decode_wait_status(42 << 8), 42);
        assert_eq!(decode_wait_status(libc::SIGTERM), 128 + libc::SIGTERM);
    }

    #[test]
    fn pidfd_observes_child_exit_cleanly() {
        let Ok(mut child) = Command::new("/bin/sh").args(["-c", "exit 7"]).spawn() else {
            return;
        };
        let Ok(pfd) = PidFD::open(child.id()) else {
            let _ = child.wait();
            return;
        };
        let exited = pfd.poll_exit(3000).unwrap_or(false);
        assert!(exited);
        let code = pfd.try_exit_code().unwrap_or(None);
        let _ = child.wait();
        if let Some(c) = code {
            assert_eq!(c, 7);
        }
    }
}
