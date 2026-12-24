//! Symlink-safe path resolution under a root directory FD (`CVE-2026-87766` & `bwrap #806`).
//!
//! Uses `openat2(RESOLVE_IN_ROOT | RESOLVE_NO_MAGICLINKS)` with `O_PATH` parent handles
//! so `0711` directories (`pam_tmpdir`, encrypted homes) do not yield `EACCES`, and falls
//! back cleanly to component-by-component `openat(..., O_NOFOLLOW | O_DIRECTORY | O_PATH)`
//! when `openat2(2)` returns `ENOSYS`.

use rustix::fs::{Mode, OFlags, ResolveFlags, mkdirat, mknodat, openat, openat2};
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use std::io;
use std::path::{Component, Path, PathBuf};

fn sanitize_relative_components(rel: &Path) -> io::Result<Vec<String>> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL))?;
                if s.is_empty() || s.contains('\0') || s.contains('/') {
                    return Err(io::Error::from_raw_os_error(libc::EINVAL));
                }
                parts.push(s.to_owned());
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(io::Error::from_raw_os_error(libc::EINVAL));
            }
        }
    }
    Ok(parts)
}

/// Converts a container path (either `/foo/bar` or `foo/bar`) into a strictly relative subpath
/// suitable for `openat2(..., RESOLVE_IN_ROOT)`. Rejects `..` and NUL bytes.
pub fn to_root_relative(path: &Path) -> io::Result<PathBuf> {
    let stripped = path.strip_prefix("/").unwrap_or(path);
    let parts = sanitize_relative_components(stripped)?;
    let mut out = PathBuf::new();
    for p in parts {
        out.push(p);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    Ok(out)
}

/// Opens an existing directory strictly using `O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`
/// (`bubblewrap 0.13.1 #806` lesson: works even when parent directories have mode `0711`).
pub fn open_dir_opath(path: &Path) -> io::Result<OwnedFd> {
    Ok(openat(
        rustix::fs::CWD,
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

/// Safely resolves an existing relative path strictly inside `root_fd`.
pub fn resolve_in_root(
    root_fd: BorrowedFd<'_>,
    rel: &Path,
    flags: OFlags,
    mode: Mode,
) -> io::Result<OwnedFd> {
    let rel_clean = to_root_relative(rel)?;
    match openat2(
        root_fd,
        &rel_clean,
        flags | OFlags::CLOEXEC,
        mode,
        ResolveFlags::IN_ROOT | ResolveFlags::NO_MAGICLINKS,
    ) {
        Ok(fd) => return Ok(fd),
        Err(rustix::io::Errno::NOSYS) => {}
        Err(e) => return Err(io::Error::from(e)),
    }

    // Fallback for kernels/seccomp blocking openat2: walk component-by-component with O_NOFOLLOW | O_PATH.
    let comps = sanitize_relative_components(&rel_clean)?;
    if comps.is_empty() {
        return Ok(openat(
            root_fd,
            ".",
            flags | OFlags::CLOEXEC,
            mode,
        )?);
    }
    let mut cur = openat(
        root_fd,
        ".",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    for (idx, comp) in comps.iter().enumerate() {
        let is_last = idx + 1 == comps.len();
        if is_last {
            return Ok(openat(
                cur.as_fd(),
                comp.as_str(),
                flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                mode,
            )?);
        }
        cur = openat(
            cur.as_fd(),
            comp.as_str(),
            OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
    }
    unreachable!("non-empty comps returns on final iteration");
}

/// Safely creates nested directories relative to `root_fd` without traversing symlinks,
/// returning an `O_PATH | O_DIRECTORY` descriptor to the final directory.
pub fn mkdir_p_in_root(
    root_fd: BorrowedFd<'_>,
    rel: &Path,
    mode: Mode,
) -> io::Result<OwnedFd> {
    let rel_clean = to_root_relative(rel)?;
    let comps = sanitize_relative_components(&rel_clean)?;
    let mut cur = openat(
        root_fd,
        ".",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    for comp in comps {
        match mkdirat(cur.as_fd(), comp.as_str(), mode) {
            Ok(()) | Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(io::Error::from(e)),
        }
        cur = openat(
            cur.as_fd(),
            comp.as_str(),
            OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
    }
    Ok(cur)
}

/// Creates a regular empty mountpoint target file or directory strictly inside `root_fd`,
/// refusing symlinks (`CVE-2026-87766`).
pub fn ensure_mountpoint_in_root(
    root_fd: BorrowedFd<'_>,
    container_path: &Path,
    is_dir: bool,
) -> io::Result<()> {
    let rel = to_root_relative(container_path)?;
    if rel == Path::new(".") {
        return Ok(());
    }
    let parent_rel = rel.parent().unwrap_or_else(|| Path::new("."));
    let file_name = rel
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL))?;
    let parent_fd = mkdir_p_in_root(root_fd, parent_rel, Mode::from_bits_truncate(0o755))?;
    if is_dir {
        match mkdirat(
            parent_fd.as_fd(),
            file_name,
            Mode::from_bits_truncate(0o755),
        ) {
            Ok(()) => Ok(()),
            Err(rustix::io::Errno::EXIST) => {
                // Verify target is actually a real directory, not a symlink.
                let _ = openat(
                    parent_fd.as_fd(),
                    file_name,
                    OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?;
                Ok(())
            }
            Err(e) => Err(io::Error::from(e)),
        }
    } else {
        match openat(
            parent_fd.as_fd(),
            file_name,
            OFlags::CREATE
                | OFlags::EXCL
                | OFlags::WRONLY
                | OFlags::NONBLOCK
                | OFlags::NOFOLLOW
                | OFlags::CLOEXEC,
            Mode::from_bits_truncate(0o600),
        ) {
            Ok(_) => Ok(()),
            Err(rustix::io::Errno::EXIST) => {
                let fd = openat(
                    parent_fd.as_fd(),
                    file_name,
                    OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?;
                let st = rustix::fs::fstat(fd.as_fd()).map_err(io::Error::from)?;
                if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
                    return Err(io::Error::from_raw_os_error(libc::EINVAL));
                }
                Ok(())
            }
            Err(e) => Err(io::Error::from(e)),
        }
    }
}

/// Creates a character device node (`mknodat`) strictly inside `root_fd` if permitted.
pub fn mknod_char_in_root(
    root_fd: BorrowedFd<'_>,
    container_path: &Path,
    mode: Mode,
    dev: u64,
) -> io::Result<()> {
    let rel = to_root_relative(container_path)?;
    let parent_rel = rel.parent().unwrap_or_else(|| Path::new("."));
    let file_name = rel
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL))?;
    let parent_fd = mkdir_p_in_root(root_fd, parent_rel, Mode::from_bits_truncate(0o755))?;
    mknodat(
        parent_fd.as_fd(),
        file_name,
        rustix::fs::FileType::CharacterDevice,
        mode,
        dev,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::tempdir;

    #[test]
    fn mkdir_p_in_root_blocks_symlink_traversal_cve_2026_87766() {
        let dir = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let escape_link = dir.path().join("escape");
        symlink(outside.path(), &escape_link).unwrap();

        let root_fd = open_dir_opath(dir.path()).unwrap();
        assert!(
            mkdir_p_in_root(root_fd.as_fd(), Path::new("escape/pwn"), Mode::from_bits_truncate(0o755))
                .is_err()
        );
        assert!(!outside.path().join("pwn").exists());

        assert!(
            mkdir_p_in_root(root_fd.as_fd(), Path::new("../outside"), Mode::from_bits_truncate(0o755))
                .is_err()
        );
    }

    #[test]
    fn ensure_mountpoint_in_root_creates_regular_files_and_dirs_safely() {
        let dir = tempdir().unwrap();
        let root_fd = open_dir_opath(dir.path()).unwrap();
        ensure_mountpoint_in_root(root_fd.as_fd(), Path::new("/run/dbus/system_bus_socket"), false)
            .unwrap();
        assert!(dir.path().join("run/dbus/system_bus_socket").is_file());

        ensure_mountpoint_in_root(root_fd.as_fd(), Path::new("/tmp/.X11-unix"), true).unwrap();
        assert!(dir.path().join("tmp/.X11-unix").is_dir());
    }
}
