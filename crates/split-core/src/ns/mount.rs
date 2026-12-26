//! Safe mount lifecycle helpers (`ReverseDropVec`, `mount_setattr`, and smart OverlayFS).
//!
//! Security rules enforced here:
//! - Every path component passed to overlay options is sanitized with `safe_ovl_arg`.
//! - Kernel `overlayfs` ALWAYS sets `userxattr,index=off,metacopy=off,nfs_export=off`
//!   (`CVE-2026-143050`), never places `upperdir` on FUSE, probes real `user.splitgames_probe`
//!   xattr write capability before mounting, and keeps `fsopen`->`fsconfig`->`fsmount`->
//!   `move_mount` strictly inside the same user namespace (`CVE-2026-74619`).
//! - On unsupported kernels or failed probes, falls back cleanly to `fuse-overlayfs` with
//!   a warning log and tracks every mount/temp resource inside LIFO `ReverseDropVec`.

use crate::run::doctor::OVERLAYFS_SAFE_OPTS;
use crate::run::overlay::safe_ovl_arg;
use rustix::fs::{Mode, OFlags, XattrFlags, statfs};
use rustix::mount::{
    FsMountFlags, FsOpenFlags, MountAttrFlags, MountPropagationFlags, MoveMountFlags,
    UnmountFlags, fsconfig_create, fsconfig_set_flag, fsconfig_set_string, fsmount, fsopen,
    mount_bind, mount_change, move_mount, unmount,
};
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

const FUSE_SUPER_MAGIC: i64 = 0x6573_5546;

pub enum CleanupAction {
    Unmount(PathBuf),
    RemoveFile(PathBuf),
    RemoveDir(PathBuf),
    TerminateChild(Child),
    Custom(Box<dyn FnOnce() + Send>),
}

impl std::fmt::Debug for CleanupAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unmount(p) => f.debug_tuple("Unmount").field(p).finish(),
            Self::RemoveFile(p) => f.debug_tuple("RemoveFile").field(p).finish(),
            Self::RemoveDir(p) => f.debug_tuple("RemoveDir").field(p).finish(),
            Self::TerminateChild(c) => f.debug_tuple("TerminateChild").field(&c.id()).finish(),
            Self::Custom(_) => f.write_str("Custom(<closure>)"),
        }
    }
}

impl CleanupAction {
    fn execute(self) {
        match self {
            Self::Unmount(path) => {
                let _ = unmount(&path, UnmountFlags::DETACH | UnmountFlags::FORCE);
            }
            Self::RemoveFile(path) => {
                let _ = fs::remove_file(&path);
            }
            Self::RemoveDir(path) => {
                let _ = fs::remove_dir_all(&path);
            }
            Self::TerminateChild(mut child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            Self::Custom(f) => f(),
        }
    }
}

/// LIFO teardown guard executed deterministically when dropped (`ReverseDropVec`).
#[derive(Debug, Default)]
pub struct ReverseDropVec {
    actions: Vec<CleanupAction>,
}

impl ReverseDropVec {
    #[must_use]
    pub fn new() -> Self {
        Self {
            actions: Vec::new(),
        }
    }

    pub fn push(&mut self, action: CleanupAction) {
        self.actions.push(action);
    }

    pub fn push_unmount(&mut self, path: PathBuf) {
        self.actions.push(CleanupAction::Unmount(path));
    }

    pub fn cleanup_now(&mut self) {
        while let Some(act) = self.actions.pop() {
            act.execute();
        }
    }
}

impl Drop for ReverseDropVec {
    fn drop(&mut self) {
        self.cleanup_now();
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct LinuxMountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

/// Thin `mount_setattr(2)` wrapper (Linux 5.12+, `bwrap 0.13.0` attribute update pattern).
pub fn mount_setattr_flags(target: &Path, attr_set: u64, attr_clr: u64, recursive: bool) -> io::Result<()> {
    let target_c = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let attr = LinuxMountAttr {
        attr_set,
        attr_clr,
        propagation: 0,
        userns_fd: 0,
    };
    let flags: libc::c_uint = if recursive {
        libc::AT_RECURSIVE as libc::c_uint | libc::AT_SYMLINK_NOFOLLOW as libc::c_uint
    } else {
        libc::AT_SYMLINK_NOFOLLOW as libc::c_uint
    };
    let rc = unsafe {
        libc::syscall(
            libc::SYS_mount_setattr,
            libc::AT_FDCWD,
            target_c.as_ptr(),
            flags,
            &attr,
            std::mem::size_of::<LinuxMountAttr>(),
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayDriver {
    KernelOverlay,
    FuseOverlayfs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayMountOutcome {
    pub driver: OverlayDriver,
    pub mount_opts: String,
}

/// Validates and constructs mandatory hardened `overlayfs` mount options (`CVE-2026-143050`).
pub fn build_kernel_overlay_opts(
    lowers: &[String],
    upper: &str,
    work: &str,
) -> Result<String, String> {
    if lowers.is_empty() {
        return Err("at least one lowerdir is required".to_owned());
    }
    if upper.is_empty() || work.is_empty() {
        return Err("upperdir and workdir must be non-empty".to_owned());
    }
    Ok(format!(
        "lowerdir={},upperdir={},workdir={},{}",
        lowers.join(":"),
        upper,
        work,
        OVERLAYFS_SAFE_OPTS
    ))
}

/// Verifies `dir` is NOT backed by FUSE and supports `user.*` extended attributes (`CVE-2026-143050`).
pub fn probe_dir_supports_kernel_overlay(dir: &Path) -> Result<bool, String> {
    let st = statfs(dir).map_err(|e| format!("statfs({}) failed: {e}", dir.display()))?;
    if st.f_type == FUSE_SUPER_MAGIC {
        return Ok(false);
    }
    let tmp = tempfile::Builder::new()
        .prefix(".sg_ovl_probe_")
        .tempfile_in(dir)
        .map_err(|e| format!("probe file create failed: {e}"))?;
    let probe_res = rustix::fs::setxattr(
        tmp.path(),
        "user.splitgames_probe",
        b"1",
        XattrFlags::empty(),
    );
    Ok(probe_res.is_ok())
}

fn ensure_0700_dir(path: &Path) -> Result<(), String> {
    if fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(format!("Refusing symlink overlay dir: {}", path.display()));
    }
    fs::create_dir_all(path).map_err(|e| format!("create_dir_all({}): {e}", path.display()))?;
    let dir_fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| format!("open({}): {e}", path.display()))?;
    let st = rustix::fs::fstat(&dir_fd).map_err(|e| format!("fstat({}): {e}", path.display()))?;
    let uid = unsafe { libc::getuid() };
    if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR || st.st_uid != uid {
        return Err(format!(
            "Refusing non-owned or non-dir overlay path: {}",
            path.display()
        ));
    }
    rustix::fs::fchmod(&dir_fd, Mode::from_raw_mode(0o700))
        .map_err(|e| format!("fchmod 0700({}): {e}", path.display()))?;
    Ok(())
}

fn try_kernel_fsopen_overlay(
    lowers: &[String],
    upper: &str,
    work: &str,
    mount_point: &Path,
) -> io::Result<()> {
    // IMPORTANT (`CVE-2026-74619`): `fsopen` -> `fsconfig` -> `fsmount` -> `move_mount`
    // MUST stay strictly inside the exact same user namespace.
    let fs_fd = fsopen("overlay", FsOpenFlags::FSOPEN_CLOEXEC).map_err(io::Error::from)?;
    fsconfig_set_string(&fs_fd, "lowerdir", lowers.join(":")).map_err(io::Error::from)?;
    fsconfig_set_string(&fs_fd, "upperdir", upper).map_err(io::Error::from)?;
    fsconfig_set_string(&fs_fd, "workdir", work).map_err(io::Error::from)?;
    fsconfig_set_flag(&fs_fd, "userxattr").map_err(io::Error::from)?;
    fsconfig_set_string(&fs_fd, "index", "off").map_err(io::Error::from)?;
    fsconfig_set_string(&fs_fd, "metacopy", "off").map_err(io::Error::from)?;
    fsconfig_set_string(&fs_fd, "nfs_export", "off").map_err(io::Error::from)?;
    fsconfig_create(&fs_fd).map_err(io::Error::from)?;

    let mnt_fd = fsmount(
        &fs_fd,
        FsMountFlags::FSMOUNT_CLOEXEC,
        MountAttrFlags::MOUNT_ATTR_NODEV | MountAttrFlags::MOUNT_ATTR_NOSUID,
    )
    .map_err(io::Error::from)?;

    let empty_rel = rustix::fs::openat(
        rustix::fs::CWD,
        mount_point,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io::Error::from)?;

    move_mount(
        &mnt_fd,
        "",
        &empty_rel,
        "",
        MoveMountFlags::MOVE_MOUNT_F_EMPTY_PATH | MoveMountFlags::MOVE_MOUNT_T_EMPTY_PATH,
    )
    .map_err(io::Error::from)?;
    Ok(())
}

/// Mounts an overlay onto `target` inside the current namespace using:
/// 1. Safe symlink args via `safe_ovl_arg`
/// 2. Probe check (`!FUSE` + `setxattr`) & hardened kernel `overlayfs` (`fsopen` inside same userns)
/// 3. Automatic `fuse-overlayfs` fallback with warning log
/// 4. LIFO cleanup registration into `ReverseDropVec` + final bind onto `target`.
pub fn mount_smart_overlay(
    lowers: &[PathBuf],
    upper_rw: Option<&Path>,
    work_dir: Option<&Path>,
    target: &Path,
    stage_root: &Path,
    cleanup: &mut ReverseDropVec,
) -> Result<OverlayMountOutcome, String> {
    ensure_0700_dir(stage_root)?;
    let slot_tmp = tempfile::Builder::new()
        .prefix("ovl-")
        .tempdir_in(stage_root)
        .map_err(|e| format!("tempdir_in({}): {e}", stage_root.display()))?;
    let slot_path = slot_tmp.keep();
    let _ = fs::set_permissions(&slot_path, fs::Permissions::from_mode(0o700));
    let slot_guard = std::mem::DropGuard::new(slot_path.clone(), |p| {
        let _ = fs::remove_dir_all(&p);
    });

    let link_dir = slot_path.join("links");
    let intermediate = slot_path.join("merged");
    ensure_0700_dir(&link_dir)?;
    ensure_0700_dir(&intermediate)?;

    let upper_path = match upper_rw {
        Some(p) => p.to_path_buf(),
        None => {
            let u = slot_path.join("upper");
            ensure_0700_dir(&u)?;
            u
        }
    };
    let work_path = match work_dir {
        Some(p) => p.to_path_buf(),
        None => {
            let w = slot_path.join("work");
            ensure_0700_dir(&w)?;
            w
        }
    };

    let mut lower_args = Vec::with_capacity(lowers.len());
    for (idx, lower) in lowers.iter().enumerate() {
        lower_args.push(safe_ovl_arg(lower, &link_dir, &format!("L{idx}"))?);
    }
    let up_arg = safe_ovl_arg(&upper_path, &link_dir, "U")?;
    let wk_arg = safe_ovl_arg(&work_path, &link_dir, "W")?;
    let opts_str = build_kernel_overlay_opts(&lower_args, &up_arg, &wk_arg)?;

    let kernel_probe_ok = matches!(probe_dir_supports_kernel_overlay(&upper_path), Ok(true))
        && matches!(probe_dir_supports_kernel_overlay(&work_path), Ok(true));

    if kernel_probe_ok {
        match try_kernel_fsopen_overlay(&lower_args, &up_arg, &wk_arg, &intermediate) {
            Ok(()) => {
                let inter_guard = std::mem::DropGuard::new(intermediate.clone(), |p| {
                    let _ = unmount(&p, UnmountFlags::DETACH | UnmountFlags::FORCE);
                });
                mount_bind(&intermediate, target)
                    .map_err(|e| format!("bind intermediate->{} failed: {e}", target.display()))?;
                let _ = mount_change(
                    target,
                    MountPropagationFlags::SILENT | MountPropagationFlags::PRIVATE,
                );
                let _ = std::mem::DropGuard::dismiss(slot_guard);
                let _ = std::mem::DropGuard::dismiss(inter_guard);
                cleanup.push(CleanupAction::RemoveDir(slot_path));
                cleanup.push_unmount(intermediate);
                cleanup.push_unmount(target.to_path_buf());
                return Ok(OverlayMountOutcome {
                    driver: OverlayDriver::KernelOverlay,
                    mount_opts: opts_str,
                });
            }
            Err(e) => {
                eprintln!(
                    "[split-ns] WARN: Kernel overlayfs mount failed ({e}); falling back to fuse-overlayfs."
                );
            }
        }
    } else {
        eprintln!(
            "[split-ns] WARN: userxattr or non-FUSE check failed on {}; falling back to fuse-overlayfs.",
            upper_path.display()
        );
    }

    let fuse_child = Command::new("fuse-overlayfs")
        .args([
            "-f",
            "-o",
            &format!("lowerdir={}", lower_args.join(":")),
            "-o",
            &format!("upperdir={up_arg}"),
            "-o",
            &format!("workdir={wk_arg}"),
            "-o",
            "nosuid,nodev",
        ])
        .arg(&intermediate)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn fuse-overlayfs failed: {e}"))?;
    let mut fuse_guard = std::mem::DropGuard::new(fuse_child, |mut c| {
        let _ = c.kill();
        let _ = c.wait();
    });

    // Wait briefly for FUSE mountpoint st_dev change and verify FUSE_SUPER_MAGIC.
    use std::os::unix::fs::MetadataExt;
    let before_dev = fs::metadata(&intermediate).map(|m| m.dev()).ok();
    let mut mounted = false;
    for _ in 0..40 {
        if let Ok(Some(st)) = fuse_guard.try_wait() {
            let mut err_txt = String::new();
            if let Some(mut se) = fuse_guard.stderr.take() {
                use std::io::Read;
                let _ = se.read_to_string(&mut err_txt);
            }
            return Err(format!(
                "fuse-overlayfs exited early ({st}): {}",
                err_txt.trim()
            ));
        }
        if let Ok(m) = fs::metadata(&intermediate)
            && Some(m.dev()) != before_dev
            && let Ok(sfs) = statfs(&intermediate)
            && sfs.f_type == FUSE_SUPER_MAGIC
        {
            mounted = true;
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    if !mounted {
        let mut err_txt = String::new();
        if let Some(mut se) = fuse_guard.stderr.take() {
            use std::io::Read;
            let _ = se.read_to_string(&mut err_txt);
        }
        return Err(format!(
            "fuse-overlayfs did not mount onto {} in time: {}",
            intermediate.display(),
            err_txt.trim()
        ));
    }

    let inter_guard = std::mem::DropGuard::new(intermediate.clone(), |p| {
        let _ = unmount(&p, UnmountFlags::DETACH | UnmountFlags::FORCE);
    });
    mount_bind(&intermediate, target)
        .map_err(|e| format!("bind fuse-overlayfs->{} failed: {e}", target.display()))?;
    let _ = mount_change(
        target,
        MountPropagationFlags::SILENT | MountPropagationFlags::PRIVATE,
    );
    let fuse_child = std::mem::DropGuard::dismiss(fuse_guard);
    let _ = std::mem::DropGuard::dismiss(inter_guard);
    let _ = std::mem::DropGuard::dismiss(slot_guard);
    cleanup.push(CleanupAction::RemoveDir(slot_path));
    cleanup.push(CleanupAction::TerminateChild(fuse_child));
    cleanup.push_unmount(intermediate);
    cleanup.push_unmount(target.to_path_buf());
    Ok(OverlayMountOutcome {
        driver: OverlayDriver::FuseOverlayfs,
        mount_opts: format!("lowerdir={},upperdir={up_arg},workdir={wk_arg},nosuid,nodev", lower_args.join(":")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn reverse_drop_vec_executes_in_strict_lifo_order() {
        let log: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
        {
            let mut rv = ReverseDropVec::new();
            for i in 1..=4 {
                let l = Arc::clone(&log);
                rv.push(CleanupAction::Custom(Box::new(move || {
                    if let Ok(mut g) = l.lock() {
                        g.push(i);
                    }
                })));
            }
        }
        let got = log.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(got, vec![4, 3, 2, 1]);
    }

    #[test]
    fn kernel_overlay_options_always_enforce_hardened_flags() {
        let opts = build_kernel_overlay_opts(
            &["/opt/p1".into(), "/opt/base".into()],
            "/var/upper",
            "/var/work",
        )
        .expect("opts");
        assert!(opts.contains("lowerdir=/opt/p1:/opt/base"));
        assert!(opts.contains("userxattr"));
        assert!(opts.contains("index=off"));
        assert!(opts.contains("metacopy=off"));
        assert!(opts.contains("nfs_export=off"));
    }

    #[test]
    fn safe_ovl_arg_blocks_traversal_and_rewrites_colons() {
        let stage = tempfile::tempdir().unwrap();
        let ldir = stage.path().join("links");
        assert!(safe_ovl_arg(Path::new("/tmp/a:b"), &ldir, "../bad").is_err());
        assert!(safe_ovl_arg(Path::new("/tmp/a:b"), &ldir, "bad/tag").is_err());
        assert!(safe_ovl_arg(Path::new("/tmp/a:b"), &ldir, "bad\\tag").is_err());
        let rewritten = safe_ovl_arg(Path::new("/tmp/dir:with:colon"), &ldir, "L0").unwrap();
        assert!(!rewritten.contains(':'));
    }

    #[test]
    fn drop_guard_rolls_back_temp_dir_on_drop_and_keeps_on_dismiss() {
        let root = tempfile::tempdir().unwrap();
        let rolled_back = root.path().join("rollback");
        fs::create_dir_all(&rolled_back).unwrap();
        {
            let _g = std::mem::DropGuard::new(rolled_back.clone(), |p| {
                let _ = fs::remove_dir_all(&p);
            });
        }
        assert!(!rolled_back.exists());

        let committed = root.path().join("committed");
        fs::create_dir_all(&committed).unwrap();
        {
            let g = std::mem::DropGuard::new(committed.clone(), |p| {
                let _ = fs::remove_dir_all(&p);
            });
            let _ = std::mem::DropGuard::dismiss(g);
        }
        assert!(committed.exists());
    }
}
