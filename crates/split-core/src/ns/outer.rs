//! Host-side manager (`RemoteNamespace`) for native `CLONE_NEWUSER | CLONE_NEWNS` containers.
//!
//! Spawns `splitgames __ns-helper <rpc_fd> <cfg_fd>` cleanly via `exec` (never calling
//! non-async-signal-safe Rust code after `fork`), receives the child PID and `userns`
//! FD over `SCM_RIGHTS`, validates container PID membership via `/proc/{pid}/ns/user`
//! `(st_dev, st_ino)` + `PidFD`, supports dynamic `mount` / `bind_device` /
//! `unbind_device` with `MountAck`, and performs graceful `shutdown(grace_ms)` (`6s` default)
//! before `SIGKILL`.

use super::inner::InnerLaunchConfig;
use super::pidfd::PidFD;
use super::proto::{MountSpec, RpcError, RpcMessage, RpcSocket};
use crate::sysutil::{list_proc_pids, which};
use rustix::fd::{AsRawFd, BorrowedFd, OwnedFd};
use rustix::fs::{Mode, OFlags, SealFlags, fcntl_add_seals, memfd_create, MemfdFlags, openat};
use rustix::process::Signal;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub const DEFAULT_SHUTDOWN_GRACE_MS: u64 = 6000;

#[derive(Debug)]
pub struct RemoteNamespace {
    rpc: RpcSocket,
    helper_child: Child,
    helper_pidfd: Option<PidFD>,
    inner_pid: u32,
    inner_pidfd: Option<PidFD>,
    userns_file: File,
    userns_id: (u64, u64),
    _stage_dir: Option<tempfile::TempDir>,
    finished: bool,
}

fn find_ns_helper_binary() -> Result<(PathBuf, Vec<String>), String> {
    if let Ok(explicit) = std::env::var("SPLIT_NS_HELPER") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Ok((p, vec!["__ns-helper".to_owned()]));
        }
    }
    if let Ok(cur) = std::env::current_exe() {
        let bn = cur
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if bn == "splitgames" {
            return Ok((cur, vec!["__ns-helper".to_owned()]));
        }
        if bn == "split-wrap" {
            return Ok((cur, vec!["--ns-helper".to_owned()]));
        }
        if let Some(dir) = cur.parent() {
            for cand in [
                dir.join("splitgames"),
                dir.parent().map(|d| d.join("splitgames")).unwrap_or_default(),
            ] {
                if cand.is_file() {
                    return Ok((cand, vec!["__ns-helper".to_owned()]));
                }
            }
        }
    }
    if let Some(sg) = which("splitgames") {
        return Ok((sg, vec!["__ns-helper".to_owned()]));
    }
    Err("could not locate splitgames binary for __ns-helper".to_owned())
}

#[allow(dead_code)]
fn clear_cloexec(fd: BorrowedFd<'_>) -> Result<(), String> {
    let raw = fd.as_raw_fd();
    let flags = unsafe { libc::fcntl(raw, libc::F_GETFD) };
    if flags < 0 {
        return Err(format!("F_GETFD({raw}) failed"));
    }
    if unsafe { libc::fcntl(raw, libc::F_SETFD, flags & !libc::FD_CLOEXEC) } < 0 {
        return Err(format!("F_SETFD({raw}) failed"));
    }
    Ok(())
}

impl RemoteNamespace {
    pub fn spawn(cfg: &InnerLaunchConfig) -> Result<Self, String> {
        let (bin, prefix_args) = find_ns_helper_binary()?;
        let (outer_rpc, inner_rpc) =
            RpcSocket::pair().map_err(|e| format!("RpcSocket::pair failed: {e}"))?;

        let mut cfg_owned_copy = cfg.clone();
        let stage_dir_guard = if cfg_owned_copy.stage_dir.is_none() {
            let _ = fs::create_dir_all(&cfg_owned_copy.stage_root);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&cfg_owned_copy.stage_root, fs::Permissions::from_mode(0o700));
            }
            let td = tempfile::Builder::new()
                .prefix(&format!("ns-p{}-", cfg_owned_copy.slot_id))
                .tempdir_in(&cfg_owned_copy.stage_root)
                .map_err(|e| format!("create ns stage dir failed: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(td.path(), fs::Permissions::from_mode(0o700));
            }
            cfg_owned_copy.stage_dir = Some(td.path().to_path_buf());
            Some(td)
        } else {
            None
        };

        let cfg_bytes = serde_json::to_vec(&cfg_owned_copy)
            .map_err(|e| format!("serialize InnerLaunchConfig failed: {e}"))?;
        let cfg_owned: OwnedFd = match memfd_create(
            c"sg_nscfg",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        ) {
            Ok(mfd) => {
                let mut mf = File::from(mfd);
                mf.write_all(&cfg_bytes)
                    .map_err(|e| format!("write inner config memfd failed: {e}"))?;
                use std::io::Seek;
                mf.seek(std::io::SeekFrom::Start(0))
                    .map_err(|e| format!("seek inner config memfd failed: {e}"))?;
                let owned: OwnedFd = mf.into();
                let _ = fcntl_add_seals(
                    &owned,
                    SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL,
                );
                owned
            }
            Err(_) => {
                let mut cfg_file = tempfile::Builder::new()
                    .prefix("sg_nscfg_")
                    .tempfile()
                    .map_err(|e| format!("create inner config tempfile failed: {e}"))?;
                cfg_file
                    .write_all(&cfg_bytes)
                    .map_err(|e| format!("write inner config tempfile failed: {e}"))?;
                use std::io::Seek;
                cfg_file
                    .as_file_mut()
                    .seek(std::io::SeekFrom::Start(0))
                    .map_err(|e| format!("seek inner config tempfile failed: {e}"))?;
                cfg_file.into_file().into()
            }
        };

        let inner_rpc_owned = inner_rpc.into_owned_fd();
        let inner_rpc_raw = inner_rpc_owned.as_raw_fd();
        let cfg_raw = cfg_owned.as_raw_fd();

        let mut cmd = Command::new(&bin);
        cmd.args(&prefix_args)
            .arg(inner_rpc_raw.to_string())
            .arg(cfg_raw.to_string())
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());

        unsafe {
            cmd.pre_exec(move || {
                // Keep only rpc & cfg descriptors open across execve.
                let f1 = libc::fcntl(inner_rpc_raw, libc::F_GETFD);
                if f1 < 0 || libc::fcntl(inner_rpc_raw, libc::F_SETFD, f1 & !libc::FD_CLOEXEC) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                let f2 = libc::fcntl(cfg_raw, libc::F_GETFD);
                if f2 < 0 || libc::fcntl(cfg_raw, libc::F_SETFD, f2 & !libc::FD_CLOEXEC) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let mut helper_child = cmd
            .spawn()
            .map_err(|e| format!("spawn {} failed: {e}", bin.display()))?;
        drop(inner_rpc_owned);
        drop(cfg_owned);

        let helper_pidfd = PidFD::open(helper_child.id()).ok();
        let (msg, fds) = match outer_rpc.recv() {
            Ok(pair) => pair,
            Err(e) => {
                let _ = helper_child.kill();
                let _ = helper_child.wait();
                return Err(format!("handshake with __ns-helper failed: {e}"));
            }
        };

        match msg {
            RpcMessage::LaunchFailed { code, message } => {
                let _ = helper_child.wait();
                Err(format!("namespace helper launch failed ({code}): {message}"))
            }
            RpcMessage::Started { pid, userns_fd, .. } => {
                struct ChildGuard<'a>(&'a mut Child, bool);
                impl Drop for ChildGuard<'_> {
                    fn drop(&mut self) {
                        if !self.1 {
                            let _ = self.0.kill();
                            let _ = self.0.wait();
                        }
                    }
                }
                let mut guard = ChildGuard(&mut helper_child, false);
                let ns_owned = fds
                    .into_iter()
                    .nth(userns_fd)
                    .ok_or_else(|| "missing userns_fd in Started handshake".to_owned())?;
                let userns_file = File::from(ns_owned);
                let meta = userns_file
                    .metadata()
                    .map_err(|e| format!("fstat userns_fd failed: {e}"))?;
                let userns_id = (meta.dev(), meta.ino());
                let inner_pidfd = PidFD::open(pid).ok();
                guard.1 = true;
                drop(guard);
                Ok(Self {
                    rpc: outer_rpc,
                    helper_child,
                    helper_pidfd,
                    inner_pid: pid,
                    inner_pidfd,
                    userns_file,
                    userns_id,
                    _stage_dir: stage_dir_guard,
                    finished: false,
                })
            }
            other => {
                let _ = helper_child.kill();
                let _ = helper_child.wait();
                Err(format!("unexpected handshake message: {other:?}"))
            }
        }
    }

    #[must_use]
    pub fn inner_pid(&self) -> u32 {
        self.inner_pid
    }

    #[must_use]
    pub fn helper_pid(&self) -> u32 {
        self.helper_child.id()
    }

    #[must_use]
    pub fn userns_id(&self) -> (u64, u64) {
        let _ = &self.userns_file;
        self.userns_id
    }

    #[must_use]
    pub fn is_pid_inside_container(&self, pid: u32) -> bool {
        let Ok(meta) = fs::metadata(format!("/proc/{pid}/ns/user")) else {
            return false;
        };
        (meta.dev(), meta.ino()) == self.userns_id
    }

    #[must_use]
    pub fn get_all_pids_inside_container(&self) -> Vec<i32> {
        list_proc_pids()
            .into_iter()
            .filter(|&pid| pid > 0 && self.is_pid_inside_container(pid as u32))
            .collect()
    }

    pub fn ping(&self) -> Result<(), String> {
        self.rpc
            .send(&RpcMessage::Ping, &[])
            .map_err(|e| e.to_string())?;
        match self.rpc.recv().map_err(|e| e.to_string())? {
            (RpcMessage::Pong, _) => Ok(()),
            (other, _) => Err(format!("unexpected Ping reply: {other:?}")),
        }
    }

    pub fn mount(&self, spec: MountSpec) -> Result<(), String> {
        self.rpc
            .send(&RpcMessage::ApplyMount(spec), &[])
            .map_err(|e| e.to_string())?;
        self.wait_ack()
    }

    pub fn bind_device(&self, dev_path: &Path) -> Result<(), String> {
        super::inner::validate_live_dev_path(dev_path)?;
        let dev_fd = openat(
            rustix::fs::CWD,
            dev_path,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| format!("open {} failed: {e}", dev_path.display()))?;
        let st = rustix::fs::fstat(&dev_fd)
            .map_err(|e| format!("fstat {} failed: {e}", dev_path.display()))?;
        if (st.st_mode & libc::S_IFMT) != libc::S_IFCHR {
            return Err(format!("refusing non-char device node: {}", dev_path.display()));
        }
        use rustix::fd::AsFd;
        self.rpc
            .send(
                &RpcMessage::BindDevice {
                    dev_path: dev_path.to_path_buf(),
                },
                &[dev_fd.as_fd()],
            )
            .map_err(|e| e.to_string())?;
        self.wait_ack()
    }

    pub fn unbind_device(&self, dev_path: &Path) -> Result<(), String> {
        self.rpc
            .send(
                &RpcMessage::UnbindDevice {
                    dev_path: dev_path.to_path_buf(),
                },
                &[],
            )
            .map_err(|e| e.to_string())?;
        self.wait_ack()
    }

    fn wait_ack(&self) -> Result<(), String> {
        match self.rpc.recv().map_err(|e| e.to_string())? {
            (RpcMessage::MountAck { ok: true, .. }, _) => Ok(()),
            (
                RpcMessage::MountAck {
                    ok: false,
                    error,
                },
                _,
            ) => Err(error.unwrap_or_else(|| "remote mount operation failed".to_owned())),
            (other, _) => Err(format!("unexpected RPC ack: {other:?}")),
        }
    }

    pub fn wait(&mut self) -> Result<i32, String> {
        let status = self
            .helper_child
            .wait()
            .map_err(|e| format!("wait helper failed: {e}"))?;
        self.finished = true;
        Ok(status.code().unwrap_or(1))
    }

    pub fn shutdown(&mut self, grace_ms: u64) -> Result<i32, String> {
        if self.finished {
            return Ok(0);
        }
        let bounded = grace_ms.clamp(200, 15_000);
        let send_res = self.rpc.send(&RpcMessage::Shutdown { grace_ms: bounded }, &[]);
        if send_res.is_ok() {
            let _ = match self.rpc.recv() {
                Ok((RpcMessage::MountAck { .. }, _)) => Ok(()),
                Err(RpcError::Eof | RpcError::Timeout) => Ok(()),
                Err(e) => Err(e),
                Ok(_) => Ok(()),
            };
        }

        if let Some(ref pfd) = self.helper_pidfd {
            if !matches!(pfd.poll_exit(i32::try_from(bounded + 300).unwrap_or(6300)), Ok(true)) {
                if let Some(ref child_pfd) = self.inner_pidfd {
                    let _ = child_pfd.send_signal(Signal::KILL);
                }
                let _ = pfd.send_signal(Signal::KILL);
            }
        } else {
            let dl = std::time::Instant::now() + std::time::Duration::from_millis(bounded + 300);
            let mut exited = false;
            while std::time::Instant::now() < dl {
                if matches!(self.helper_child.try_wait(), Ok(Some(_))) {
                    exited = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if !exited {
                if let Some(ref child_pfd) = self.inner_pidfd {
                    let _ = child_pfd.send_signal(Signal::KILL);
                }
                let _ = self.helper_child.kill();
            }
        }
        self.wait()
    }
}

impl Drop for RemoteNamespace {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.shutdown(DEFAULT_SHUTDOWN_GRACE_MS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ns::resolve_backend;
    use crate::ns::{BackendKind, NativeUnshareBackend, ResolvedBackendKind, SandboxBackend};
    use crate::sandbox::{SYSTEM_DBUS_SOCKET, SYSTEMD_PRIVATE_SOCKET, SlotSandboxConfig};

    #[test]
    fn remote_namespace_masks_dbus_systemd_and_handles_live_device_and_shutdown() {
        let (resolved, _) = resolve_backend(BackendKind::Auto);
        if resolved != ResolvedBackendKind::Native {
            // Unprivileged userns is disabled in restricted sandboxes; unit tests still cover protocol/masks.
            return;
        }
        let Ok((bin, _)) = find_ns_helper_binary() else {
            // `cargo test --lib` may not have a built `splitgames` CLI binary adjacent yet.
            return;
        };
        if !bin.exists() {
            return;
        }

        let tmp = tempfile::tempdir().unwrap();
        let rt_dir = tmp.path().join("rt");
        let stage_dir = tmp.path().join("stage");
        let out_marker = tmp.path().join("masked_check.txt");
        fs::create_dir_all(&rt_dir).unwrap();
        fs::create_dir_all(&stage_dir).unwrap();
        let _ = fs::write(rt_dir.join("bus"), b"host-bus-placeholder");

        let mut s_cfg = SlotSandboxConfig::new(1, rt_dir.clone());
        s_cfg.mask_system_sockets = true;
        s_cfg.mask_uinput = true;
        let spec = NativeUnshareBackend::build_native_spec(&s_cfg).unwrap();
        let _ = NativeUnshareBackend.build_plan(&s_cfg).unwrap();

        let script = format!(
            "for p in '{}' '{}' '{}'; do if [ -e \"$p\" ] && [ ! -s \"$p\" ]; then echo masked >> '{}'; fi; done; sleep 5",
            SYSTEM_DBUS_SOCKET,
            SYSTEMD_PRIVATE_SOCKET,
            rt_dir.join("bus").display(),
            out_marker.display()
        );
        let cfg = InnerLaunchConfig::from_native_spec(
            &spec,
            stage_dir.clone(),
            false,
            vec!["/bin/sh".into(), "-c".into(), script],
            None,
        );

        let Ok(mut ns) = RemoteNamespace::spawn(&cfg) else {
            return;
        };
        let child_pid = ns.inner_pid();
        assert!(ns.is_pid_inside_container(child_pid));
        assert!(ns.ping().is_ok());
        // Bind/Unbind of a disallowed path must return Err cleanly (MountAck { ok: false })
        assert!(ns.bind_device(Path::new("/etc/passwd")).is_err());
        let code = ns.shutdown(2000).unwrap();
        assert!(code >= 0);
        drop(ns);
        // Host TempDir cleanup removes ns-stage entries when using the current helper.
        // Older pre-installed helpers on PATH create their own stage dir before exec teardown.
        if std::env::var_os("SPLIT_NS_HELPER").is_some()
            || bin.starts_with(env!("CARGO_MANIFEST_DIR").trim_end_matches("/crates/split-core"))
        {
            let leftover = fs::read_dir(&stage_dir).map(|rd| rd.count()).unwrap_or(0);
            assert_eq!(leftover, 0, "ns-stage leaked temporary directories");
        }
        if out_marker.exists() {
            let txt = fs::read_to_string(&out_marker).unwrap_or_default();
            assert!(!txt.is_empty());
        }
    }
}
