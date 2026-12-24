//! Container-side namespace supervisor (`splitgames __ns-helper <rpc_fd> <cfg_fd>`).
//!
//! Runs inside a fresh executable (`exec`) rather than a post-`fork()` multithreaded
//! clone so allocator/stdio locks can never deadlock (`splitgames.md` §2.1 #2).
//! Sets `PR_SET_PDEATHSIG(SIGKILL)`, enters `CLONE_NEWUSER | CLONE_NEWNS`, configures
//! `setgroups=deny` + 1:1 UID/GID maps + v3 capabilities, applies `sandbox.rs` masking
//! parity via `fs_safe.rs` (`openat2` + `O_PATH`), runs `pivot_root(".", ".")`, optionally
//! enables Landlock ABI v6+ before child `exec`, and supervises `[child_pidfd, rpc_sock]`
//! for live `ApplyMount`, `BindDevice`, `UnbindDevice`, and graceful `Shutdown`.

use super::fs_safe::{ensure_mountpoint_in_root, open_dir_opath};
use super::landlock;
use super::mount::{CleanupAction, ReverseDropVec, mount_setattr_flags, mount_smart_overlay};
use super::pidfd::PidFD;
use super::proto::{MountOverlayType, MountSpec, RpcMessage, RpcSocket};
use super::NativeSandboxSpec;
use nix::unistd::{getgid, getuid};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use rustix::fs::{Mode, OFlags, openat};
use rustix::mount::{
    MountFlags, MountPropagationFlags, UnmountFlags, mount, mount_bind, mount_bind_recursive,
    mount_change, mount_remount, unmount,
};
use rustix::process::{Signal, pivot_root, set_parent_process_death_signal};
use rustix::thread::{UnshareFlags, unshare_unsafe};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CLOSE_RANGE_CLOEXEC: u32 = 1 << 2;
const LINUX_CAPABILITY_VERSION_3: u32 = 0x2008_0522;
const PR_CAP_AMBIENT: libc::c_int = 47;
const PR_CAP_AMBIENT_RAISE: libc::c_ulong = 2;
const PR_CAP_AMBIENT_CLEAR_ALL: libc::c_ulong = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CapUserHeader {
    version: u32,
    pid: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CapUserData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InnerLaunchConfig {
    pub slot_id: u8,
    pub runtime_dir: PathBuf,
    pub stage_root: PathBuf,
    #[serde(default)]
    pub stage_dir: Option<PathBuf>,
    pub unshare_ipc: bool,
    #[serde(default)]
    pub isolate_dev: bool,
    pub isolate_tmp: bool,
    #[serde(default)]
    pub isolate_runtime_dir: bool,
    #[serde(default)]
    pub runtime_dir_bind: Option<PathBuf>,
    pub x11_socket: Option<PathBuf>,
    pub allowed_runtime_sockets: Vec<PathBuf>,
    #[serde(default)]
    pub allowed_runtime_ro_binds: Vec<PathBuf>,
    pub masked_null_paths: Vec<PathBuf>,
    pub allowed_input_nodes: Vec<PathBuf>,
    pub allowed_hidraw_nodes: Vec<PathBuf>,
    pub input_whitelist: bool,
    pub extra_mounts: Vec<MountSpec>,
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
}

impl InnerLaunchConfig {
    #[must_use]
    pub fn from_native_spec(
        spec: &NativeSandboxSpec,
        stage_root: PathBuf,
        input_whitelist: bool,
        argv: Vec<String>,
        cwd: Option<PathBuf>,
    ) -> Self {
        Self {
            slot_id: spec.slot_id,
            runtime_dir: spec.runtime_dir.clone(),
            stage_root,
            stage_dir: None,
            unshare_ipc: spec.unshare_ipc,
            isolate_dev: false,
            isolate_tmp: spec.isolate_tmp,
            isolate_runtime_dir: true,
            runtime_dir_bind: None,
            x11_socket: spec.x11_socket.clone(),
            allowed_runtime_sockets: spec.allowed_runtime_sockets.clone(),
            allowed_runtime_ro_binds: Vec::new(),
            masked_null_paths: spec.masked_null_paths.clone(),
            allowed_input_nodes: spec.allowed_input_nodes.clone(),
            allowed_hidraw_nodes: spec.allowed_hidraw_nodes.clone(),
            input_whitelist,
            extra_mounts: Vec::new(),
            argv,
            cwd,
            env: spec.env.clone(),
            unset_env: spec.unset_env.clone(),
        }
    }
}

/// Sets `FD_CLOEXEC` on inherited descriptors `>= 3` excluding `keep_fds` (`SYS_close_range` + `/proc/self/fd` fallback).
pub fn close_range_cloexec_except(keep_fds: &[i32]) {
    if keep_fds.is_empty() {
        let rc = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3 as libc::c_uint,
                u32::MAX as libc::c_uint,
                CLOSE_RANGE_CLOEXEC,
            )
        };
        if rc == 0 {
            return;
        }
    }
    let Ok(rd) = fs::read_dir("/proc/self/fd") else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(fd) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        if fd < 3 || keep_fds.contains(&fd) {
            continue;
        }
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                let _ = libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

fn write_proc_self_file(path: &str, data: &[u8]) -> Result<(), String> {
    fs::write(path, data).map_err(|e| format!("write({path}) failed: {e}"))
}

fn setup_userns_maps_and_caps(uid: u32, gid: u32) -> Result<(), String> {
    // Failure on old kernels without setgroups is harmless; otherwise ignore only ENOENT.
    if let Err(e) = fs::write("/proc/self/setgroups", b"deny\n")
        && e.raw_os_error() != Some(libc::ENOENT)
    {
        return Err(format!("write(/proc/self/setgroups) failed: {e}"));
    }
    write_proc_self_file("/proc/self/uid_map", format!("{uid} {uid} 1\n").as_bytes())?;
    write_proc_self_file("/proc/self/gid_map", format!("{gid} {gid} 1\n").as_bytes())?;

    let mut hdr = CapUserHeader {
        version: LINUX_CAPABILITY_VERSION_3,
        pid: 0,
    };
    let mut data = [CapUserData::default(); 2];
    if unsafe { libc::syscall(libc::SYS_capget, &mut hdr, data.as_mut_ptr()) } == 0 {
        data[0].inheritable = data[0].permitted;
        data[1].inheritable = data[1].permitted;
        let _ = unsafe { libc::syscall(libc::SYS_capset, &hdr, data.as_ptr()) };
        for (word_idx, word) in data.iter().enumerate() {
            let mask = word.inheritable;
            for bit in 0..32u32 {
                if (mask & (1u32 << bit)) != 0 {
                    let cap_num = (word_idx as u32) * 32 + bit;
                    let _ = unsafe {
                        libc::prctl(
                            PR_CAP_AMBIENT,
                            PR_CAP_AMBIENT_RAISE,
                            cap_num as libc::c_ulong,
                            0,
                            0,
                        )
                    };
                }
            }
        }
    }
    Ok(())
}

fn apply_mount_spec(
    newroot_fd: BorrowedFd<'_>,
    newroot_path: &Path,
    stage_root: &Path,
    spec: &MountSpec,
    cleanup: &mut ReverseDropVec,
    dev_fd_override: Option<BorrowedFd<'_>>,
) -> Result<(), String> {
    match spec {
        MountSpec::Dir { dst, mode } => {
            ensure_mountpoint_in_root(newroot_fd, dst, true)
                .map_err(|e| format!("dir {}: {e}", dst.display()))?;
            let target = resolve_container_mount_target(newroot_path, dst)?;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(*mode));
            Ok(())
        }
        MountSpec::Tmpfs { dst, mode } => {
            ensure_mountpoint_in_root(newroot_fd, dst, true)
                .map_err(|e| format!("tmpfs dir {}: {e}", dst.display()))?;
            let target = resolve_container_mount_target(newroot_path, dst)?;
            let opts = std::ffi::CString::new(format!("mode={mode:o}"))
                .map_err(|e| format!("invalid tmpfs mode: {e}"))?;
            mount(
                "tmpfs",
                &target,
                "tmpfs",
                MountFlags::NOSUID | MountFlags::NODEV,
                Some(opts.as_c_str()),
            )
            .map_err(|e| format!("mount tmpfs({}): {e}", target.display()))?;
            cleanup.push_unmount(target);
            Ok(())
        }
        MountSpec::Bind {
            src,
            dst,
            read_only,
        } => {
            let is_dir = dev_fd_override.is_none() && src.is_dir();
            ensure_mountpoint_in_root(newroot_fd, dst, is_dir)
                .map_err(|e| format!("bind target {}: {e}", dst.display()))?;
            let target = resolve_container_mount_target(newroot_path, dst)?;
            let src_actual = if let Some(fd) = dev_fd_override {
                PathBuf::from(format!("/proc/self/fd/{}", fd.as_raw_fd()))
            } else {
                src.clone()
            };
            if dev_fd_override.is_some() {
                mount_bind(&src_actual, &target)
            } else {
                mount_bind_recursive(&src_actual, &target)
            }
            .map_err(|e| format!("mount_bind({} -> {}): {e}", src_actual.display(), target.display()))?;
            if *read_only {
                mount_setattr_flags(
                    &target,
                    0x0000_0001 | 0x0000_0002 | 0x0000_0004, // MOUNT_ATTR_RDONLY | MOUNT_ATTR_NOSUID | MOUNT_ATTR_NODEV
                    0,
                    dev_fd_override.is_none(),
                )
                .or_else(|_| {
                    mount_remount(
                        &target,
                        MountFlags::RDONLY | MountFlags::BIND | MountFlags::NOSUID | MountFlags::NODEV,
                        "",
                    )
                    .map_err(std::io::Error::from)
                })
                .map_err(|e| format!("remount read-only({}): {e}", target.display()))?;
            }
            cleanup.push_unmount(target);
            Ok(())
        }
        MountSpec::DevBind { src, dst } => {
            let is_dir = dev_fd_override.is_none() && src.is_dir();
            ensure_mountpoint_in_root(newroot_fd, dst, is_dir)
                .map_err(|e| format!("dev_bind target {}: {e}", dst.display()))?;
            let target = resolve_container_mount_target(newroot_path, dst)?;
            let src_actual = if let Some(fd) = dev_fd_override {
                PathBuf::from(format!("/proc/self/fd/{}", fd.as_raw_fd()))
            } else {
                src.clone()
            };
            if dev_fd_override.is_some() {
                mount_bind(&src_actual, &target)
            } else {
                mount_bind_recursive(&src_actual, &target)
            }
            .map_err(|e| {
                format!(
                    "dev mount_bind({} -> {}): {e}",
                    src_actual.display(),
                    target.display()
                )
            })?;
            cleanup.push_unmount(target);
            Ok(())
        }
        MountSpec::Overlay {
            lowers,
            overlay_type,
            dst,
        } => {
            ensure_mountpoint_in_root(newroot_fd, dst, true)
                .map_err(|e| format!("overlay target {}: {e}", dst.display()))?;
            let target = resolve_container_mount_target(newroot_path, dst)?;
            match overlay_type {
                MountOverlayType::Temp => {
                    let _ = mount_smart_overlay(lowers, None, None, &target, stage_root, cleanup)?;
                }
                MountOverlayType::Host(upper) | MountOverlayType::Container(upper) => {
                    // OverlayFS requires workdir on the same filesystem as upperdir to avoid EXDEV.
                    let work_parent = upper
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(stage_root);
                    let work_tmp = tempfile::Builder::new()
                        .prefix(".sg-ovl-work-")
                        .tempdir_in(work_parent)
                        .map_err(|e| format!("create overlay workdir in {}: {e}", work_parent.display()))?;
                    let work = work_tmp.keep();
                    let _ = fs::set_permissions(&work, fs::Permissions::from_mode(0o700));
                    cleanup.push(super::mount::CleanupAction::RemoveDir(work.clone()));
                    let _ = mount_smart_overlay(
                        lowers,
                        Some(upper.as_path()),
                        Some(work.as_path()),
                        &target,
                        stage_root,
                        cleanup,
                    )?;
                }
            }
            Ok(())
        }
    }
}

fn resolve_container_mount_target(newroot_path: &Path, dst: &Path) -> Result<PathBuf, String> {
    let rel = super::fs_safe::to_root_relative(dst)
        .map_err(|e| format!("unsafe mount target {}: {e}", dst.display()))?;
    if rel == Path::new(".") {
        Ok(newroot_path.to_path_buf())
    } else {
        Ok(newroot_path.join(rel))
    }
}

fn setup_container_rootfs(
    cfg: &InnerLaunchConfig,
    newroot_dir: &Path,
    cleanup: &mut ReverseDropVec,
) -> Result<(), String> {
    mount_change(
        "/",
        MountPropagationFlags::REC | MountPropagationFlags::SILENT | MountPropagationFlags::DOWNSTREAM,
    )
    .map_err(|e| format!("make / slave failed: {e}"))?;

    mount(
        "tmpfs",
        newroot_dir,
        "tmpfs",
        MountFlags::empty(),
        Some(c"mode=0755"),
    )
    .map_err(|e| format!("tmpfs on {}: {e}", newroot_dir.display()))?;
    cleanup.push_unmount(newroot_dir.to_path_buf());

    let newroot_inner = newroot_dir.join("root");
    let oldroot_inner = newroot_dir.join("oldroot");
    fs::create_dir_all(&newroot_inner)
        .map_err(|e| format!("create newroot/root failed: {e}"))?;
    fs::create_dir_all(&oldroot_inner)
        .map_err(|e| format!("create newroot/oldroot failed: {e}"))?;

    mount_bind_recursive("/", &newroot_inner)
        .map_err(|e| format!("rbind / -> {} failed: {e}", newroot_inner.display()))?;
    cleanup.push_unmount(newroot_inner.clone());

    let nr_fd = open_dir_opath(&newroot_inner)
        .map_err(|e| format!("open_dir_opath(newroot) failed: {e}"))?;

    if cfg.isolate_dev {
        apply_mount_spec(
            nr_fd.as_fd(),
            &newroot_inner,
            &cfg.stage_root,
            &MountSpec::Tmpfs {
                dst: PathBuf::from("/dev"),
                mode: 0o755,
            },
            cleanup,
            None,
        )?;
        let dev_root = resolve_container_mount_target(&newroot_inner, Path::new("/dev"))?;
        for base_dev in ["null", "zero", "full", "random", "urandom", "tty"] {
            let src = PathBuf::from("/dev").join(base_dev);
            if src.exists() {
                apply_mount_spec(
                    nr_fd.as_fd(),
                    &newroot_inner,
                    &cfg.stage_root,
                    &MountSpec::DevBind {
                        src: src.clone(),
                        dst: src,
                    },
                    cleanup,
                    None,
                )?;
            }
        }
        // Mount a fresh devpts instance rather than exposing host PTYs.
        let dev_pts_target = dev_root.join("pts");
        fs::create_dir_all(&dev_pts_target)
            .map_err(|e| format!("create /dev/pts failed: {e}"))?;
        let devpts_opts = std::ffi::CString::new("newinstance,ptmxmode=0666,mode=0620")
            .map_err(|e| format!("devpts opts: {e}"))?;
        if let Err(e) = mount(
            "devpts",
            &dev_pts_target,
            "devpts",
            MountFlags::NOSUID | MountFlags::NOEXEC,
            Some(devpts_opts.as_c_str()),
        ) {
            return Err(format!("mount fresh devpts failed: {e}"));
        }
        cleanup.push_unmount(dev_pts_target);
        let ptmx_link = dev_root.join("ptmx");
        let _ = fs::remove_file(&ptmx_link);
        std::os::unix::fs::symlink("pts/ptmx", &ptmx_link)
            .map_err(|e| format!("symlink /dev/ptmx -> pts/ptmx failed: {e}"))?;
        let _ = fs::create_dir_all(dev_root.join("shm"));
        for (link_name, target) in [
            ("fd", "/proc/self/fd"),
            ("stdin", "/proc/self/fd/0"),
            ("stdout", "/proc/self/fd/1"),
            ("stderr", "/proc/self/fd/2"),
        ] {
            let lp = dev_root.join(link_name);
            if !lp.exists() {
                let _ = std::os::unix::fs::symlink(target, &lp);
            }
        }
    }

    if cfg.isolate_tmp {
        apply_mount_spec(
            nr_fd.as_fd(),
            &newroot_inner,
            &cfg.stage_root,
            &MountSpec::Tmpfs {
                dst: PathBuf::from("/tmp"),
                mode: 0o1777,
            },
            cleanup,
            None,
        )?;
        if let Some(ref xsock) = cfg.x11_socket
            && xsock.exists()
        {
            let _ = apply_mount_spec(
                nr_fd.as_fd(),
                &newroot_inner,
                &cfg.stage_root,
                &MountSpec::Bind {
                    src: xsock.clone(),
                    dst: xsock.clone(),
                    read_only: true,
                },
                cleanup,
                None,
            );
        }
    }

    // Isolate XDG_RUNTIME_DIR only when requested (matches `bwrap` parity; otherwise
    // XAUTHORITY, pipewire-0, pulse/native, wayland-*, gamescope-*, and MangoHud vanish).
    if cfg.isolate_runtime_dir {
        if let Some(ref rt_bind_src) = cfg.runtime_dir_bind {
            apply_mount_spec(
                nr_fd.as_fd(),
                &newroot_inner,
                &cfg.stage_root,
                &MountSpec::Bind {
                    src: rt_bind_src.clone(),
                    dst: cfg.runtime_dir.clone(),
                    read_only: false,
                },
                cleanup,
                None,
            )?;
        } else {
            apply_mount_spec(
                nr_fd.as_fd(),
                &newroot_inner,
                &cfg.stage_root,
                &MountSpec::Tmpfs {
                    dst: cfg.runtime_dir.clone(),
                    mode: 0o700,
                },
                cleanup,
                None,
            )?;
        }
        for sock in &cfg.allowed_runtime_sockets {
            if sock.exists() {
                apply_mount_spec(
                    nr_fd.as_fd(),
                    &newroot_inner,
                    &cfg.stage_root,
                    &MountSpec::Bind {
                        src: sock.clone(),
                        dst: sock.clone(),
                        read_only: false,
                    },
                    cleanup,
                    None,
                )?;
            }
        }
        for ro_item in &cfg.allowed_runtime_ro_binds {
            if ro_item.exists() {
                apply_mount_spec(
                    nr_fd.as_fd(),
                    &newroot_inner,
                    &cfg.stage_root,
                    &MountSpec::Bind {
                        src: ro_item.clone(),
                        dst: ro_item.clone(),
                        read_only: true,
                    },
                    cleanup,
                    None,
                )?;
            }
        }
    }

    if cfg.input_whitelist || cfg.isolate_dev {
        apply_mount_spec(
            nr_fd.as_fd(),
            &newroot_inner,
            &cfg.stage_root,
            &MountSpec::Tmpfs {
                dst: PathBuf::from("/dev/input"),
                mode: 0o755,
            },
            cleanup,
            None,
        )?;
        for node in &cfg.allowed_input_nodes {
            if node.exists() {
                apply_mount_spec(
                    nr_fd.as_fd(),
                    &newroot_inner,
                    &cfg.stage_root,
                    &MountSpec::DevBind {
                        src: node.clone(),
                        dst: node.clone(),
                    },
                    cleanup,
                    None,
                )?;
            }
        }
    }

    for node in &cfg.allowed_hidraw_nodes {
        if node.exists() {
            let _ = apply_mount_spec(
                nr_fd.as_fd(),
                &newroot_inner,
                &cfg.stage_root,
                &MountSpec::DevBind {
                    src: node.clone(),
                    dst: node.clone(),
                },
                cleanup,
                None,
            );
        }
    }

    for mask_p in &cfg.masked_null_paths {
        if mask_p.exists() || mask_p.starts_with(&cfg.runtime_dir) || mask_p.starts_with("/run/") {
            let res = apply_mount_spec(
                nr_fd.as_fd(),
                &newroot_inner,
                &cfg.stage_root,
                &MountSpec::Bind {
                    src: PathBuf::from("/dev/null"),
                    dst: mask_p.clone(),
                    read_only: true,
                },
                cleanup,
                None,
            );
            if let Err(e) = res
                && mask_p.exists()
            {
                return Err(format!("mandatory mask failed for {}: {e}", mask_p.display()));
            }
        }
    }

    for spec in &cfg.extra_mounts {
        apply_mount_spec(
            nr_fd.as_fd(),
            &newroot_inner,
            &cfg.stage_root,
            spec,
            cleanup,
            None,
        )?;
    }

    // Pivot root safely (CVE-2026-87766 / bwrap cleanup_enter_roots pattern)
    let _ = mount_remount(&newroot_inner, MountFlags::BIND | MountFlags::SILENT, "");
    let old_root_fd = openat(
        rustix::fs::CWD,
        "/",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| format!("open / failed: {e}"))?;

    std::env::set_current_dir(&newroot_inner)
        .map_err(|e| format!("chdir({}) failed: {e}", newroot_inner.display()))?;
    pivot_root(".", ".").map_err(|e| format!("pivot_root(., .) failed: {e}"))?;
    rustix::process::fchdir(&old_root_fd)
        .map_err(|e| format!("fchdir(old_root) after pivot_root failed: {e}"))?;
    let _ = mount_change(
        ".",
        MountPropagationFlags::REC
            | MountPropagationFlags::DOWNSTREAM
            | MountPropagationFlags::SILENT,
    );
    unmount(".", UnmountFlags::DETACH).map_err(|e| format!("umount2(., MNT_DETACH) failed: {e}"))?;
    std::env::set_current_dir("/").map_err(|e| format!("chdir(/) failed: {e}"))?;
    drop(old_root_fd);
    unsafe { libc::umask(0o022) };
    Ok(())
}

pub(super) fn validate_live_dev_path(p: &Path) -> Result<(), String> {
    let s = p.to_string_lossy();
    if s.is_empty()
        || s.contains('\0')
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!("invalid device path: {s}"));
    }
    let ok = if let Some(rest) = s.strip_prefix("/dev/input/event") {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else if let Some(rest) = s.strip_prefix("/dev/input/js") {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else if let Some(rest) = s.strip_prefix("/dev/hidraw") {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    };
    if !ok {
        return Err(format!("forbidden live device path: {s}"));
    }
    Ok(())
}

fn resolve_child_cwd<'a>(explicit: Option<&'a Path>, caller: Option<&'a Path>) -> Option<&'a Path> {
    explicit.or(caller).filter(|p| p.is_dir())
}

fn spawn_inner_child(
    cfg: &InnerLaunchConfig,
    caller_cwd: Option<&Path>,
) -> Result<std::process::Child, String> {
    if cfg.argv.is_empty() {
        return Err("empty command argv".to_owned());
    }
    let mut cmd = Command::new(&cfg.argv[0]);
    cmd.args(&cfg.argv[1..]);
    if let Some(cwd) = resolve_child_cwd(cfg.cwd.as_deref(), caller_cwd) {
        cmd.current_dir(cwd);
    }
    let final_env = build_child_env(std::env::vars().collect(), &cfg.env, &cfg.unset_env);
    cmd.env_clear();
    cmd.envs(&final_env);
    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::setsid();
            let _ = set_parent_process_death_signal(Some(Signal::KILL));
            // Drop ambient and inheritable caps before exec'ing untrusted game code.
            let _ = libc::prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
            let mut hdr = CapUserHeader {
                version: LINUX_CAPABILITY_VERSION_3,
                pid: 0,
            };
            let mut data = [CapUserData::default(); 2];
            if libc::syscall(libc::SYS_capget, &mut hdr, data.as_mut_ptr()) == 0 {
                data[0].inheritable = 0;
                data[1].inheritable = 0;
                let _ = libc::syscall(libc::SYS_capset, &hdr, data.as_ptr());
            }
            let _ = landlock::apply_best_effort();
            Ok(())
        });
    }

    cmd.spawn()
        .map_err(|e| format!("spawn {} failed: {e}", cfg.argv[0]))
}

pub fn run_helper_from_fds(rpc_fd: OwnedFd, cfg_fd: OwnedFd) -> i32 {
    let rpc = match RpcSocket::from_owned_fd(rpc_fd) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[split-ns-inner] failed to init RPC socket: {e}");
            return 1;
        }
    };
    const MAX_INNER_CFG_BYTES: u64 = 1024 * 1024;
    let mut cfg_file = File::from(cfg_fd);
    let mut cfg_buf = Vec::new();
    if let Err(e) = cfg_file.by_ref().take(MAX_INNER_CFG_BYTES + 1).read_to_end(&mut cfg_buf) {
        let _ = rpc.send(
            &RpcMessage::LaunchFailed {
                code: 1,
                message: format!("failed to read inner launch config: {e}"),
            },
            &[],
        );
        return 1;
    }
    if cfg_buf.len() as u64 > MAX_INNER_CFG_BYTES {
        let _ = rpc.send(
            &RpcMessage::LaunchFailed {
                code: 1,
                message: "inner launch config exceeded 1 MiB limit".to_owned(),
            },
            &[],
        );
        return 1;
    }
    drop(cfg_file);

    let cfg: InnerLaunchConfig = match serde_json::from_slice(&cfg_buf) {
        Ok(c) => c,
        Err(e) => {
            let _ = rpc.send(
                &RpcMessage::LaunchFailed {
                    code: 1,
                    message: format!("invalid inner launch config JSON: {e}"),
                },
                &[],
            );
            return 1;
        }
    };

    let _ = set_parent_process_death_signal(Some(Signal::KILL));

    let host_uid = getuid().as_raw();
    let host_gid = getgid().as_raw();
    let mut ns_flags = UnshareFlags::NEWUSER | UnshareFlags::NEWNS;
    if cfg.unshare_ipc {
        ns_flags |= UnshareFlags::NEWIPC;
    }
    if let Err(e) = unsafe { unshare_unsafe(ns_flags) } {
        let code = e.raw_os_error();
        let _ = rpc.send(
            &RpcMessage::LaunchFailed {
                code,
                message: format!("unshare({ns_flags:?}) failed: {e}"),
            },
            &[],
        );
        return 1;
    }
    if let Err(e) = setup_userns_maps_and_caps(host_uid, host_gid) {
        let _ = rpc.send(
            &RpcMessage::LaunchFailed {
                code: 1,
                message: e,
            },
            &[],
        );
        return 1;
    }

    let mut cleanup = ReverseDropVec::new();
    let root_stage = if let Some(ref pre_stage) = cfg.stage_dir {
        pre_stage.clone()
    } else {
        let _ = fs::create_dir_all(&cfg.stage_root);
        let _ = fs::set_permissions(&cfg.stage_root, fs::Permissions::from_mode(0o700));
        match tempfile::Builder::new()
            .prefix(&format!("ns-p{}-", cfg.slot_id))
            .tempdir_in(&cfg.stage_root)
        {
            Ok(d) => {
                let p = d.keep();
                cleanup.push(CleanupAction::RemoveDir(p.clone()));
                p
            }
            Err(e) => {
                let _ = rpc.send(
                    &RpcMessage::LaunchFailed {
                        code: 1,
                        message: format!("stage dir create failed: {e}"),
                    },
                    &[],
                );
                return 1;
            }
        }
    };
    let _ = fs::set_permissions(&root_stage, fs::Permissions::from_mode(0o700));

    // Capture caller cwd before setup_container_rootfs chdirs into newroot and "/".
    // Matches bwrap semantics: inherit parent cwd when --chdir is not specified.
    let caller_cwd = std::env::current_dir().ok();

    if let Err(e) = setup_container_rootfs(&cfg, &root_stage, &mut cleanup) {
        let _ = rpc.send(
            &RpcMessage::LaunchFailed {
                code: 1,
                message: e,
            },
            &[],
        );
        return 1;
    }

    let userns_fd = match openat(
        rustix::fs::CWD,
        "/proc/self/ns/user",
        OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(f) => f,
        Err(e) => {
            let _ = rpc.send(
                &RpcMessage::LaunchFailed {
                    code: 1,
                    message: format!("open /proc/self/ns/user failed: {e}"),
                },
                &[],
            );
            return 1;
        }
    };

    let mut child = match spawn_inner_child(&cfg, caller_cwd.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            let _ = rpc.send(
                &RpcMessage::LaunchFailed {
                    code: 127,
                    message: e,
                },
                &[],
            );
            return 127;
        }
    };
    let child_pid = child.id();
    let child_pidfd = match PidFD::open(child_pid) {
        Ok(p) => p,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = rpc.send(
                &RpcMessage::LaunchFailed {
                    code: 1,
                    message: format!("pidfd_open({child_pid}) failed: {e}"),
                },
                &[],
            );
            return 1;
        }
    };

    if let Err(e) = rpc.send(
        &RpcMessage::Started {
            pid: child_pid,
            stdin_fd: None,
            stdout_fd: None,
            stderr_fd: None,
            userns_fd: 0,
        },
        &[userns_fd.as_fd()],
    ) {
        eprintln!("[split-ns-inner] failed to send Started RPC: {e}");
        let _ = child.kill();
        let _ = child.wait();
        return 1;
    }
    drop(userns_fd);

    let root_path = Path::new("/");
    let root_fd = match open_dir_opath(root_path) {
        Ok(fd) => fd,
        Err(e) => {
            eprintln!("[split-ns-inner] failed to open / O_PATH: {e}");
            let _ = child.kill();
            let _ = child.wait();
            return 1;
        }
    };

    let mut exit_code: i32 = 0;
    let mut rpc_open = true;
    loop {
        if let Ok(Some(st)) = child.try_wait() {
            exit_code = st.code().unwrap_or(1);
            break;
        }
        let mut pfds = Vec::with_capacity(2);
        let pfd_child = child_pidfd.as_fd();
        let pfd_rpc = rpc.as_fd();
        pfds.push(PollFd::new(&pfd_child, PollFlags::IN));
        if rpc_open {
            pfds.push(PollFd::new(&pfd_rpc, PollFlags::IN));
        }
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: 500_000_000,
        };
        match poll(&mut pfds, Some(&timeout)) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
        }
        if pfds[0].revents().contains(PollFlags::IN) {
            if let Ok(Some(code)) = child_pidfd.try_exit_code() {
                exit_code = code;
            } else if let Ok(st) = child.wait() {
                exit_code = st.code().unwrap_or(1);
            }
            break;
        }
        if rpc_open
            && pfds.get(1).is_some_and(|p| {
                p.revents()
                    .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
            })
        {
            if pfds[1].revents().intersects(PollFlags::ERR | PollFlags::NVAL) {
                rpc_open = false;
                continue;
            }
            match rpc.recv() {
                Ok((RpcMessage::Ping, _)) => {
                    let _ = rpc.send(&RpcMessage::Pong, &[]);
                }
                Ok((RpcMessage::ApplyMount(spec), _)) => {
                    let res = apply_mount_spec(
                        root_fd.as_fd(),
                        root_path,
                        &cfg.stage_root,
                        &spec,
                        &mut cleanup,
                        None,
                    );
                    let ack = match res {
                        Ok(()) => RpcMessage::MountAck {
                            ok: true,
                            error: None,
                        },
                        Err(err) => RpcMessage::MountAck {
                            ok: false,
                            error: Some(err),
                        },
                    };
                    let _ = rpc.send(&ack, &[]);
                }
                Ok((RpcMessage::BindDevice { dev_path }, fds)) => {
                    let res = validate_live_dev_path(&dev_path).and_then(|()| {
                        let Some(fd) = fds.first() else {
                            return Err("BindDevice requires an SCM_RIGHTS device fd".to_owned());
                        };
                        let st = rustix::fs::fstat(fd.as_fd())
                            .map_err(|e| format!("fstat device fd failed: {e}"))?;
                        if (st.st_mode & libc::S_IFMT) != libc::S_IFCHR {
                            return Err(format!(
                                "refusing non-char device fd for {}",
                                dev_path.display()
                            ));
                        }
                        apply_mount_spec(
                            root_fd.as_fd(),
                            root_path,
                            &cfg.stage_root,
                            &MountSpec::DevBind {
                                src: dev_path.clone(),
                                dst: dev_path,
                            },
                            &mut cleanup,
                            Some(fd.as_fd()),
                        )
                    });
                    let ack = match res {
                        Ok(()) => RpcMessage::MountAck {
                            ok: true,
                            error: None,
                        },
                        Err(err) => RpcMessage::MountAck {
                            ok: false,
                            error: Some(err),
                        },
                    };
                    let _ = rpc.send(&ack, &[]);
                }
                Ok((RpcMessage::UnbindDevice { dev_path }, _)) => {
                    let res = validate_live_dev_path(&dev_path).and_then(|()| {
                        if let Err(e) = unmount(&dev_path, UnmountFlags::DETACH)
                            && e != rustix::io::Errno::INVAL
                            && e != rustix::io::Errno::NOENT
                        {
                            return Err(format!("unmount {} failed: {e}", dev_path.display()));
                        }
                        if cfg.input_whitelist && dev_path.starts_with("/dev/input/") {
                            if let Err(e) = fs::remove_file(&dev_path)
                                && e.kind() != std::io::ErrorKind::NotFound
                            {
                                return Err(format!("remove {} failed: {e}", dev_path.display()));
                            }
                            Ok(())
                        } else {
                            apply_mount_spec(
                                root_fd.as_fd(),
                                root_path,
                                &cfg.stage_root,
                                &MountSpec::Bind {
                                    src: PathBuf::from("/dev/null"),
                                    dst: dev_path,
                                    read_only: true,
                                },
                                &mut cleanup,
                                None,
                            )
                        }
                    });
                    let ack = match res {
                        Ok(()) => RpcMessage::MountAck {
                            ok: true,
                            error: None,
                        },
                        Err(err) => RpcMessage::MountAck {
                            ok: false,
                            error: Some(err),
                        },
                    };
                    let _ = rpc.send(&ack, &[]);
                }
                Ok((RpcMessage::Shutdown { grace_ms }, _)) => {
                    let grace = Duration::from_millis(grace_ms.clamp(200, 15_000));
                    let pgid = -(child.id() as libc::pid_t);
                    unsafe { libc::kill(pgid, libc::SIGTERM) };
                    let _ = child_pidfd.send_signal(Signal::TERM);
                    let dl = Instant::now() + grace;
                    let mut dead = false;
                    while Instant::now() < dl {
                        if matches!(child_pidfd.poll_exit(100), Ok(true)) {
                            dead = true;
                            break;
                        }
                    }
                    if !dead {
                        unsafe { libc::kill(pgid, libc::SIGKILL) };
                        let _ = child_pidfd.send_signal(Signal::KILL);
                        let _ = child_pidfd.poll_exit(500);
                    }
                    if let Ok(Some(code)) = child_pidfd.try_exit_code() {
                        exit_code = code;
                    } else if let Ok(st) = child.wait() {
                        exit_code = st.code().unwrap_or(1);
                    }
                    let _ = rpc.send(
                        &RpcMessage::MountAck {
                            ok: true,
                            error: None,
                        },
                        &[],
                    );
                    break;
                }
                Ok((_, _)) => {
                    let _ = rpc.send(
                        &RpcMessage::MountAck {
                            ok: false,
                            error: Some("unexpected RPC message".to_owned()),
                        },
                        &[],
                    );
                }
                Err(_) => {
                    rpc_open = false;
                }
            }
        }
    }

    let _ = child.wait();
    drop(cleanup);
    exit_code
}

fn build_child_env(
    inherited: BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
    unset_env: &[String],
) -> BTreeMap<String, String> {
    let mut out = inherited;
    for (k, v) in overrides {
        out.insert(k.clone(), v.clone());
    }
    for k in unset_env {
        out.remove(k);
    }
    out
}

/// Entrypoint for `splitgames __ns-helper <rpc_fd> <cfg_fd>`.
pub fn cli_main(args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("Usage: splitgames __ns-helper <rpc_fd> <cfg_fd>");
        return 1;
    }
    let Ok(rpc_raw) = args[0].parse::<i32>() else {
        eprintln!("[split-ns-inner] invalid rpc_fd");
        return 1;
    };
    let Ok(cfg_raw) = args[1].parse::<i32>() else {
        eprintln!("[split-ns-inner] invalid cfg_fd");
        return 1;
    };
    if rpc_raw < 3 || cfg_raw < 3 || rpc_raw == cfg_raw {
        eprintln!("[split-ns-inner] invalid inherited fd arguments");
        return 1;
    }
    close_range_cloexec_except(&[rpc_raw, cfg_raw]);
    let rpc_fd = unsafe { OwnedFd::from_raw_fd(rpc_raw) };
    let cfg_fd = unsafe { OwnedFd::from_raw_fd(cfg_raw) };
    run_helper_from_fds(rpc_fd, cfg_fd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_env_wins_over_cfg_env_overrides() {
        let mut inherited = BTreeMap::new();
        inherited.insert("DISPLAY".into(), ":2".into());
        inherited.insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/run/user/1000/bus".into());
        let mut overrides = BTreeMap::new();
        overrides.insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/run/user/1000/bus".into());
        overrides.insert("SPLIT_GAME".into(), "demo".into());
        let unset = vec!["DBUS_SESSION_BUS_ADDRESS".to_owned()];

        let out = build_child_env(inherited, &overrides, &unset);
        assert!(!out.contains_key("DBUS_SESSION_BUS_ADDRESS"));
        assert_eq!(out.get("DISPLAY").map(String::as_str), Some(":2"));
        assert_eq!(out.get("SPLIT_GAME").map(String::as_str), Some("demo"));
    }

    #[test]
    fn resolve_child_cwd_inherits_caller_when_explicit_absent() {
        let dir_a = tempfile::tempdir().expect("dir_a");
        let dir_b = tempfile::tempdir().expect("dir_b");
        let missing = dir_a.path().join("does-not-exist");

        assert_eq!(
            resolve_child_cwd(None, Some(dir_a.path())),
            Some(dir_a.path())
        );
        assert_eq!(
            resolve_child_cwd(Some(dir_b.path()), Some(dir_a.path())),
            Some(dir_b.path())
        );
        assert_eq!(resolve_child_cwd(Some(&missing), Some(dir_a.path())), None);
        assert_eq!(resolve_child_cwd(None, Some(&missing)), None);
    }
}
