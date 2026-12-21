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

pub fn socket_path(paths: &SplitPaths) -> PathBuf {
    if paths.runtime_dir != Path::new("/tmp") && paths.runtime_dir.is_dir() {
        paths.gui_ipc_socket()
    } else {
        let uid = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(1000);
        PathBuf::from(format!("/tmp/split-gui-{uid}.sock"))
    }
}

pub fn try_notify_existing(sock: &Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(sock) else {
        return false;
    };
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
        let _ = UnixStream::connect(&self.path);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

pub fn spawn_server(sock: PathBuf, qt_thread: CxxQtThread<qobject::SplitApp>) -> Option<IpcGuard> {
    if let Some(parent) = sock.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).ok()?;
        let pmeta = fs::symlink_metadata(parent).ok()?;
        if pmeta.file_type().is_symlink() || !pmeta.file_type().is_dir() {
            return None;
        }
        use std::os::unix::fs::MetadataExt;
        let my_uid = unsafe { nix::libc::geteuid() };
        let is_sticky = (pmeta.mode() & 0o1000) != 0;
        if pmeta.uid() == my_uid && !is_sticky {
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    if let Ok(meta) = fs::symlink_metadata(&sock) {
        if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
            return None;
        }
        let _ = fs::remove_file(&sock);
    }
    let listener = UnixListener::bind(&sock).ok()?;
    let _ = fs::set_permissions(&sock, fs::Permissions::from_mode(0o600));

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        for conn in listener.incoming() {
            if stop_bg.load(Ordering::Acquire) {
                break;
            }
            if let Ok(mut s) = conn {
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
        }
    });

    Some(IpcGuard {
        path: sock,
        stop,
        handle: Some(handle),
    })
}
