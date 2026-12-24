use std::os::unix::fs::FileTypeExt;
use crate::bridge::qobject;
use cxx_qt::CxxQtThread;
use split_core::paths::SplitPaths;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

fn current_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { nix::libc::geteuid() }
}

fn peer_uid_matches(stream: &UnixStream, expected_uid: u32) -> bool {
    use std::os::unix::io::AsRawFd;
    let mut cred = nix::libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<nix::libc::ucred>() as nix::libc::socklen_t;
    // SAFETY: cred points to a valid writable ucred struct matching len.
    let rc = unsafe {
        nix::libc::getsockopt(
            stream.as_raw_fd(),
            nix::libc::SOL_SOCKET,
            nix::libc::SO_PEERCRED,
            std::ptr::from_mut(&mut cred).cast(),
            &mut len,
        )
    };
    rc == 0 && len as usize == std::mem::size_of::<nix::libc::ucred>() && cred.uid == expected_uid
}

pub fn socket_path(paths: &SplitPaths) -> PathBuf {
    if paths.runtime_dir != Path::new("/tmp") && paths.runtime_dir.is_dir() {
        return paths.gui_ipc_socket();
    }
    let uid = current_uid();
    let run_user = PathBuf::from(format!("/run/user/{uid}"));
    if let Ok(meta) = fs::symlink_metadata(&run_user)
        && meta.is_dir()
        && !meta.file_type().is_symlink()
        && meta.uid() == uid
    {
        return run_user.join("split-gui.sock");
    }
    PathBuf::from(format!("/tmp/split-gui-{uid}/split-gui.sock"))
}

pub fn try_notify_existing(sock: &Path) -> bool {
    let my_uid = current_uid();
    let Ok(meta) = fs::symlink_metadata(sock) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_socket() || meta.uid() != my_uid {
        return false;
    }
    let Ok(mut stream) = UnixStream::connect(sock) else {
        return false;
    };
    if !peer_uid_matches(&stream, my_uid) {
        return false;
    }
    let _ = stream.write_all(b"show");
    let _ = stream.flush();
    true
}

pub struct IpcGuard {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for IpcGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

pub fn spawn_server(sock: PathBuf, qt_thread: CxxQtThread<qobject::SplitApp>) -> Option<IpcGuard> {
    use std::os::unix::fs::DirBuilderExt;
    let my_uid = current_uid();
    if let Some(parent) = sock.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .ok()?;
        let pmeta = fs::symlink_metadata(parent).ok()?;
        if pmeta.file_type().is_symlink()
            || !pmeta.file_type().is_dir()
            || pmeta.uid() != my_uid
            || (pmeta.mode() & 0o1000) != 0
        {
            return None;
        }
        if (pmeta.mode() & 0o777) != 0o700 {
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).ok()?;
        }
    }
    if let Ok(meta) = fs::symlink_metadata(&sock) {
        if meta.file_type().is_symlink()
            || !meta.file_type().is_socket()
            || meta.uid() != my_uid
        {
            return None;
        }
        let _ = fs::remove_file(&sock);
    }
    let listener = UnixListener::bind(&sock).ok()?;
    if fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).is_err() {
        let _ = fs::remove_file(&sock);
        return None;
    }
    listener.set_nonblocking(true).ok()?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        use std::os::unix::io::AsRawFd;
        while !stop_bg.load(Ordering::Acquire) {
            let mut pfd = nix::libc::pollfd {
                fd: listener.as_raw_fd(),
                events: nix::libc::POLLIN,
                revents: 0,
            };
            // SAFETY: valid single pollfd on live listener socket.
            let prc = unsafe { nix::libc::poll(&mut pfd, 1, 150) };
            if prc < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if prc == 0 {
                continue;
            }
            if stop_bg.load(Ordering::Acquire) {
                break;
            }
            match listener.accept() {
                Ok((mut s, _)) => {
                    if !peer_uid_matches(&s, my_uid) {
                        continue;
                    }
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(200)));
                    let mut buf = [0u8; 32];
                    let _ = s.read(&mut buf);
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = qt_thread.queue(|mut q| {
                        q.as_mut().ipc_show_requested();
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(_) => break,
            }
        }
    });

    Some(IpcGuard {
        path: sock,
        stop,
        handle: Some(handle),
    })
}
