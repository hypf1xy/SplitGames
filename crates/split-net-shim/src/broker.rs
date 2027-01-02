//! Minimal rootless `UserspaceRelay` Unix-socket broker.
//!
//! Uses a dedicated per-slot `Arc<Mutex<UnixStream>>` writer so concurrent broadcasts
//! never interleave partial frames on a recipient socket. Dead peers are pruned cleanly.

use crate::protocol::{FrameIoError, FrameReader, MsgType, ReadStatus, RelayFrame, write_frame};
use rustix::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, chmodat, fchmod, fstat, openat, statat, unlinkat};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const MAX_SLOTS: u8 = 16;
pub const DEFAULT_REGISTER_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_PARTIAL_FRAME_TIMEOUT: Duration = Duration::from_secs(5);
pub const MAX_CONSECUTIVE_SEND_TIMEOUTS: usize = 3;

#[derive(Debug, Clone, Copy)]
struct BrokerConfig {
    register_timeout: Duration,
    partial_frame_timeout: Duration,
}

impl Default for BrokerConfig {
    fn default() -> Self {
        Self {
            register_timeout: DEFAULT_REGISTER_TIMEOUT,
            partial_frame_timeout: DEFAULT_PARTIAL_FRAME_TIMEOUT,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BrokerError {
    #[error("Geçersiz socket yolu: {0}")]
    InvalidSocketPath(String),
    #[error("Mevcut yol bir Unix soketi değil: {0}")]
    NotASocket(PathBuf),
    #[error("G/Ç hatası: {0}")]
    Io(#[from] io::Error),
}

struct PeerEntry {
    virtual_ip: [u8; 4],
    writer: Arc<Mutex<UnixStream>>,
    closed: Arc<AtomicBool>,
    consecutive_timeouts: Arc<AtomicUsize>,
}

type PeerMap = Arc<Mutex<HashMap<u8, PeerEntry>>>;

fn default_virtual_ip(slot_id: u8) -> [u8; 4] {
    [10, 200, 1, slot_id]
}

fn mark_peer_dropped(
    peers: &PeerMap,
    target_slot: u8,
    expected_writer: &Arc<Mutex<UnixStream>>,
    closed: &AtomicBool,
) {
    closed.store(true, Ordering::Release);
    if let Ok(stream) = expected_writer.lock() {
        let _ = stream.shutdown(Shutdown::Both);
    }
    if let Ok(mut guard) = peers.lock()
        && guard
            .get(&target_slot)
            .is_some_and(|p| Arc::ptr_eq(&p.writer, expected_writer))
    {
        guard.remove(&target_slot);
    }
}

fn send_to_peer(peers: &PeerMap, target_slot: u8, frame: &RelayFrame) {
    let entry = {
        let Ok(guard) = peers.lock() else {
            eprintln!("[split-net-shim] peers mutex poisoned in send_to_peer");
            return;
        };
        guard.get(&target_slot).map(|p| {
            (
                Arc::clone(&p.writer),
                Arc::clone(&p.closed),
                Arc::clone(&p.consecutive_timeouts),
            )
        })
    };
    let Some((w, closed, consec_timeouts)) = entry else {
        return;
    };
    if closed.load(Ordering::Acquire) {
        return;
    }

    let write_res = match w.lock() {
        Ok(mut stream) => write_frame(&mut *stream, frame),
        Err(_) => {
            eprintln!("[split-net-shim] writer mutex poisoned for slot {target_slot}");
            mark_peer_dropped(peers, target_slot, &w, &closed);
            return;
        }
    };

    match write_res {
        Ok(()) => {
            consec_timeouts.store(0, Ordering::Relaxed);
        }
        Err(FrameIoError::Io(ref e))
            if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
        {
            let prev = consec_timeouts.fetch_add(1, Ordering::Relaxed);
            if prev + 1 >= MAX_CONSECUTIVE_SEND_TIMEOUTS {
                mark_peer_dropped(peers, target_slot, &w, &closed);
            }
        }
        Err(_) => {
            mark_peer_dropped(peers, target_slot, &w, &closed);
        }
    }
}

fn route_frame(peers: &PeerMap, sender_slot: u8, frame: &RelayFrame) {
    match frame.msg_type {
        MsgType::UdpBroadcast => {
            let targets: Vec<u8> = match peers.lock() {
                Ok(guard) => guard
                    .keys()
                    .copied()
                    .filter(|&id| id != sender_slot)
                    .collect(),
                Err(_) => {
                    eprintln!("[split-net-shim] peers mutex poisoned in broadcast");
                    return;
                }
            };
            for target_id in targets {
                send_to_peer(peers, target_id, frame);
            }
        }
        MsgType::UdpUnicast => {
            let target = match peers.lock() {
                Ok(guard) => guard
                    .iter()
                    .find(|(id, p)| **id != sender_slot && p.virtual_ip == frame.dst_ipv4)
                    .map(|(id, _)| *id),
                Err(_) => {
                    eprintln!("[split-net-shim] peers mutex poisoned in unicast");
                    return;
                }
            };
            if let Some(target_id) = target {
                send_to_peer(peers, target_id, frame);
            }
        }
        MsgType::Heartbeat => {
            send_to_peer(peers, sender_slot, frame);
        }
        MsgType::RegisterSlot => {}
    }
}

fn handle_client(
    mut stream: UnixStream,
    _peer_pidfd: Option<OwnedFd>,
    peers: PeerMap,
    stop: Arc<AtomicBool>,
    cfg: BrokerConfig,
    unregistered: Arc<AtomicUsize>,
) {
    // Count this worker as unregistered until it registers a slot, so the
    // accept loop can cap unregistered connections separately.
    unregistered.fetch_add(1, Ordering::Relaxed);
    let mut counted_unregistered = true;
    if let Err(e) = stream.set_read_timeout(Some(Duration::from_millis(80))) {
        eprintln!("[split-net-shim] set_read_timeout failed: {e}");
        return;
    }
    if let Err(e) = stream.set_write_timeout(Some(Duration::from_millis(200))) {
        eprintln!("[split-net-shim] set_write_timeout failed: {e}");
        return;
    }
    let mut registered: Option<(u8, Arc<Mutex<UnixStream>>, Arc<AtomicBool>)> = None;
    let mut reader = FrameReader::default();
    let connected_at = Instant::now();
    let mut partial_since: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        if let Some((_, _, ref closed)) = registered
            && closed.load(Ordering::Acquire)
        {
            break;
        }
        if registered.is_none() && connected_at.elapsed() >= cfg.register_timeout {
            break;
        }
        if partial_since.is_some_and(|t| t.elapsed() >= cfg.partial_frame_timeout) {
            break;
        }

        match reader.poll_frame(&mut stream) {
            Ok(ReadStatus::Frame(frame)) => {
                partial_since = None;
                match frame.msg_type {
                    MsgType::RegisterSlot => {
                        if frame.slot_id == 0 || frame.slot_id > MAX_SLOTS {
                            break;
                        }
                        let vip = if frame.dst_ipv4 == [0, 0, 0, 0] {
                            default_virtual_ip(frame.slot_id)
                        } else if frame.dst_ipv4 == default_virtual_ip(frame.slot_id) {
                            frame.dst_ipv4
                        } else {
                            break;
                        };
                        let Ok(cloned) = stream.try_clone() else {
                            break;
                        };
                        let writer = Arc::new(Mutex::new(cloned));
                        let closed = Arc::new(AtomicBool::new(false));
                        let consecutive_timeouts = Arc::new(AtomicUsize::new(0));
                        let mut conflict = false;
                        if let Ok(mut guard) = peers.lock() {
                            if let Some(existing) = guard.get(&frame.slot_id)
                                && registered
                                    .as_ref()
                                    .is_none_or(|(id, w, _)| {
                                        *id != frame.slot_id || !Arc::ptr_eq(&existing.writer, w)
                                    })
                            {
                                conflict = true;
                            } else {
                                guard.insert(
                                    frame.slot_id,
                                    PeerEntry {
                                        virtual_ip: vip,
                                        writer: Arc::clone(&writer),
                                        closed: Arc::clone(&closed),
                                        consecutive_timeouts,
                                    },
                                );
                            }
                        } else {
                            eprintln!("[split-net-shim] peers mutex poisoned during register");
                            break;
                        }
                        if conflict {
                            break;
                        }
                        unregistered.fetch_sub(1, Ordering::Relaxed);
                        counted_unregistered = false;
                        // Always close the previous registration (even for the
                        // same slot_id) so two writers never share one fd.
                        if let Some((old_id, old_writer, old_closed)) =
                            registered.replace((frame.slot_id, writer, closed))
                        {
                            old_closed.store(true, Ordering::Release);
                            if let Ok(mut guard) = peers.lock()
                                && guard
                                    .get(&old_id)
                                    .is_some_and(|p| Arc::ptr_eq(&p.writer, &old_writer))
                            {
                                guard.remove(&old_id);
                            }
                        }
                    }
                    MsgType::UdpBroadcast | MsgType::UdpUnicast | MsgType::Heartbeat => {
                        if let Some((slot_id, _, _)) = &registered {
                            let routed = RelayFrame {
                                slot_id: *slot_id,
                                ..frame
                            };
                            route_frame(&peers, *slot_id, &routed);
                        }
                    }
                }
            }
            Ok(ReadStatus::WouldBlock) => {
                if reader.has_partial_frame() {
                    if partial_since.is_none() {
                        partial_since = Some(Instant::now());
                    }
                } else {
                    partial_since = None;
                }
            }
            Ok(ReadStatus::Eof) | Err(_) => break,
        }
    }

    if counted_unregistered {
        unregistered.fetch_sub(1, Ordering::Relaxed);
    }
    if let Some((slot_id, my_writer, my_closed)) = registered {
        my_closed.store(true, Ordering::Release);
        if let Ok(mut guard) = peers.lock()
            && guard
                .get(&slot_id)
                .is_some_and(|p| Arc::ptr_eq(&p.writer, &my_writer))
        {
            guard.remove(&slot_id);
        }
    }
}

fn current_euid() -> u32 {
    rustix::process::geteuid().as_raw()
}

fn verify_peer_ucred(stream: &UnixStream, expected_uid: u32) -> bool {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast::<libc::c_void>(),
            &mut len,
        )
    };
    if rc != 0 || len as usize != std::mem::size_of::<libc::ucred>() {
        return false;
    }
    cred.uid == expected_uid
}

#[derive(Debug, PartialEq, Eq)]
enum PeerPidfdOutcome {
    Acquired(i32),
    Unsupported,
    TransientExhausted(i32),
}

fn parse_peer_pidfd_getsockopt(rc: i32, raw_fd: i32, errno: i32) -> PeerPidfdOutcome {
    if rc == 0 && raw_fd >= 0 {
        return PeerPidfdOutcome::Acquired(raw_fd);
    }
    match errno {
        libc::ENOPROTOOPT | libc::EOPNOTSUPP | libc::EINVAL => PeerPidfdOutcome::Unsupported,
        _ => PeerPidfdOutcome::TransientExhausted(errno),
    }
}

fn acquire_peer_pidfd(stream: &UnixStream) -> Result<Option<OwnedFd>, io::Error> {
    let mut raw_fd: libc::c_int = -1;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERPIDFD,
            (&mut raw_fd as *mut libc::c_int).cast::<libc::c_void>(),
            &mut len,
        )
    };
    let errno = if rc == 0 {
        0
    } else {
        io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL)
    };
    match parse_peer_pidfd_getsockopt(rc, raw_fd, errno) {
        PeerPidfdOutcome::Acquired(fd) => {
            if len as usize != std::mem::size_of::<libc::c_int>() {
                unsafe { libc::close(fd) };
                return Err(io::Error::from_raw_os_error(libc::EINVAL));
            }
            // SAFETY: getsockopt(SO_PEERPIDFD) returned a newly allocated CLOEXEC fd.
            Ok(Some(unsafe { OwnedFd::from_raw_fd(fd) }))
        }
        PeerPidfdOutcome::Unsupported => Ok(None),
        PeerPidfdOutcome::TransientExhausted(err) => Err(io::Error::from_raw_os_error(err)),
    }
}

fn open_and_secure_parent_dirfd(parent: &Path, my_uid: u32) -> Result<OwnedFd, BrokerError> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;

    let dir_fd = openat(
        CWD,
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| BrokerError::Io(io::Error::from(e)))?;

    let st = fstat(&dir_fd).map_err(|e| BrokerError::Io(io::Error::from(e)))?;
    let is_dir = (st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
    if !is_dir || st.st_uid != my_uid || (st.st_mode & 0o1000) != 0 {
        return Err(BrokerError::InvalidSocketPath(parent.display().to_string()));
    }
    if (st.st_mode & 0o777) != 0o700 {
        fchmod(&dir_fd, Mode::from_raw_mode(0o700))
            .map_err(|e| BrokerError::Io(io::Error::from(e)))?;
        let recheck = fstat(&dir_fd).map_err(|e| BrokerError::Io(io::Error::from(e)))?;
        if (recheck.st_mode & 0o777) != 0o700 {
            return Err(BrokerError::InvalidSocketPath(parent.display().to_string()));
        }
    }
    Ok(dir_fd)
}

fn bind_unix_socket_via_dirfd(dir_fd: &OwnedFd, file_name: &Path) -> io::Result<UnixListener> {
    // Bind directly through `/proc/self/fd/<dir_fd>/<file_name>` so parent path components
    // cannot be swapped after `open_and_secure_parent_dirfd` verified the directory inode.
    let proc_target = PathBuf::from(format!("/proc/self/fd/{}", dir_fd.as_raw_fd())).join(file_name);
    if proc_target.as_os_str().len() < 104
        && let Ok(listener) = UnixListener::bind(&proc_target)
    {
        return Ok(listener);
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "procfs dirfd bind unavailable",
    ))
}

pub struct UserspaceRelayBroker {
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl UserspaceRelayBroker {
    /// Binds a `0o600` Unix listener and starts relaying registered slot frames.
    pub fn spawn(socket_path: &Path) -> Result<Self, BrokerError> {
        Self::spawn_with_config(socket_path, BrokerConfig::default())
    }

    fn spawn_with_config(socket_path: &Path, cfg: BrokerConfig) -> Result<Self, BrokerError> {
        if socket_path.as_os_str().is_empty()
            || !socket_path.is_absolute()
            || socket_path.as_os_str().len() > crate::MAX_SUN_PATH
        {
            return Err(BrokerError::InvalidSocketPath(
                socket_path.display().to_string(),
            ));
        }
        let Some(file_name) = socket_path.file_name() else {
            return Err(BrokerError::InvalidSocketPath(
                socket_path.display().to_string(),
            ));
        };
        let parent = socket_path.parent().filter(|p| !p.as_os_str().is_empty());
        let my_uid = current_euid();

        let parent_dirfd = if let Some(parent_path) = parent {
            Some(open_and_secure_parent_dirfd(parent_path, my_uid)?)
        } else {
            None
        };

        if let Some(ref dir_fd) = parent_dirfd {
            match statat(dir_fd.as_fd(), file_name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(st) if (st.st_mode & libc::S_IFMT) == libc::S_IFSOCK => {
                    if st.st_uid != my_uid {
                        return Err(BrokerError::InvalidSocketPath(
                            socket_path.display().to_string(),
                        ));
                    }
                    unlinkat(dir_fd.as_fd(), file_name, AtFlags::empty())
                        .map_err(|e| BrokerError::Io(io::Error::from(e)))?;
                }
                Ok(_) => return Err(BrokerError::NotASocket(socket_path.to_path_buf())),
                Err(e) if e == rustix::io::Errno::NOENT => {}
                Err(e) => return Err(BrokerError::Io(io::Error::from(e))),
            }
        }

        let listener = match parent_dirfd.as_ref() {
            // Fail closed on dirfd bind error instead of silently falling
            // back to a path-based bind (parent-swap TOCTOU).
            Some(dir_fd) => bind_unix_socket_via_dirfd(dir_fd, Path::new(file_name))?,
            None => UnixListener::bind(socket_path)?,
        };

        if let Some(ref dir_fd) = parent_dirfd {
            let st = statat(dir_fd.as_fd(), file_name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|e| BrokerError::Io(io::Error::from(e)))?;
            if (st.st_mode & libc::S_IFMT) != libc::S_IFSOCK || st.st_uid != my_uid {
                return Err(BrokerError::InvalidSocketPath(
                    socket_path.display().to_string(),
                ));
            }
            // Pin chmod to the validated parent dirfd (avoids O_PATH fchmod EBADF and parent TOCTOU).
            chmodat(
                dir_fd.as_fd(),
                file_name,
                Mode::from_raw_mode(0o600),
                AtFlags::empty(),
            )
            .map_err(|e| BrokerError::Io(io::Error::from(e)))?;
        } else {
            fs::set_permissions(
                socket_path,
                std::os::unix::fs::PermissionsExt::from_mode(0o600),
            )?;
        }
        listener.set_nonblocking(true)?;

        let peers: PeerMap = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let unregistered = Arc::new(AtomicUsize::new(0));
        let unregistered_bg = Arc::clone(&unregistered);

        let accept_thread = thread::spawn(move || {
            let mut workers: Vec<JoinHandle<()>> = Vec::new();
            while !stop_bg.load(Ordering::Relaxed) {
                workers.retain(|h| !h.is_finished());
                match listener.accept() {
                    Ok((stream, _)) => {
                        // Verify peer credentials before the worker cap so
                        // unverified connections cannot starve registered peers.
                        if !verify_peer_ucred(&stream, my_uid) {
                            drop(stream);
                            continue;
                        }
                        if workers.len() >= 32 {
                            eprintln!("[split-net-shim] worker cap (32) reached, dropping verified connection");
                            drop(stream);
                            continue;
                        }
                        // Reserve capacity for registered slots: at most 8
                        // concurrently unregistered workers.
                        if unregistered_bg.load(Ordering::Relaxed) >= 8 {
                            eprintln!("[split-net-shim] unregistered cap (8) reached, dropping connection");
                            drop(stream);
                            continue;
                        }
                        let peer_pidfd = match acquire_peer_pidfd(&stream) {
                            Ok(fd) => fd,
                            Err(e) => {
                                eprintln!(
                                    "[split-net-shim] SO_PEERPIDFD failed, dropping connection: {e}"
                                );
                                drop(stream);
                                continue;
                            }
                        };
                        let p = Arc::clone(&peers);
                        let s = Arc::clone(&stop_bg);
                        let u = Arc::clone(&unregistered_bg);
                        workers.push(thread::spawn(move || {
                            handle_client(stream, peer_pidfd, p, s, cfg, u)
                        }));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            for worker in workers {
                let _ = worker.join();
            }
        });

        Ok(Self {
            socket_path: socket_path.to_path_buf(),
            stop,
            accept_thread: Some(accept_thread),
        })
    }

    #[must_use]
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for UserspaceRelayBroker {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FrameIoError, read_frame};

    fn connect_and_register(sock: &Path, slot_id: u8) -> UnixStream {
        let mut s = UnixStream::connect(sock).expect("connect");
        s.set_read_timeout(Some(Duration::from_millis(300)))
            .expect("timeout");
        let reg = RelayFrame {
            msg_type: MsgType::RegisterSlot,
            slot_id,
            dst_ipv4: [0, 0, 0, 0],
            dst_port: 0,
            src_port: 0,
            payload: Vec::new(),
        };
        write_frame(&mut s, &reg).expect("register");
        s
    }

    #[test]
    fn broadcasts_to_other_slots_without_self_echo_and_routes_unicast() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let sock = tmp.path().join("lan.sock");
        let broker = UserspaceRelayBroker::spawn(&sock).expect("spawn");

        let mut c1 = connect_and_register(&sock, 1);
        let mut c2 = connect_and_register(&sock, 2);
        let mut c3 = connect_and_register(&sock, 3);
        thread::sleep(Duration::from_millis(60));

        let bc = RelayFrame {
            msg_type: MsgType::UdpBroadcast,
            slot_id: 1,
            dst_ipv4: [255, 255, 255, 255],
            dst_port: 47584,
            src_port: 47584,
            payload: b"discover".to_vec(),
        };
        write_frame(&mut c1, &bc).expect("send bc");

        let r2 = read_frame(&mut c2).expect("read2").expect("frame2");
        let r3 = read_frame(&mut c3).expect("read3").expect("frame3");
        assert_eq!(r2.payload, b"discover");
        assert_eq!(r3.payload, b"discover");
        assert_eq!(r2.slot_id, 1);

        // Sender must never receive its own broadcast back.
        c1.set_read_timeout(Some(Duration::from_millis(120)))
            .expect("short timeout");
        let echo = read_frame(&mut c1);
        assert!(matches!(
            echo,
            Err(FrameIoError::Io(ref e))
                if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
        ));

        // Drop slot 3 and verify unicast to slot 2 still works cleanly.
        drop(c3);
        thread::sleep(Duration::from_millis(30));

        let uc = RelayFrame {
            msg_type: MsgType::UdpUnicast,
            slot_id: 1,
            dst_ipv4: [10, 200, 1, 2],
            dst_port: 47585,
            src_port: 47586,
            payload: b"direct".to_vec(),
        };
        write_frame(&mut c1, &uc).expect("send uc");
        let u2 = read_frame(&mut c2).expect("read uc").expect("uc frame");
        assert_eq!(u2.msg_type, MsgType::UdpUnicast);
        assert_eq!(u2.payload, b"direct");

        broker.shutdown();
        assert!(!sock.exists());
    }

    #[test]
    fn refuses_relative_or_non_socket_path() {
        assert!(matches!(
            UserspaceRelayBroker::spawn(Path::new("rel/lan.sock")),
            Err(BrokerError::InvalidSocketPath(_))
        ));

        let tmp = tempfile::tempdir().expect("tempdir");
        let regular = tmp.path().join("not-a-sock");
        fs::write(&regular, b"x").expect("write");
        assert!(matches!(
            UserspaceRelayBroker::spawn(&regular),
            Err(BrokerError::NotASocket(_))
        ));

        let _ = fs::remove_file("/tmp/split-broker-world.sock");
        assert!(matches!(
            UserspaceRelayBroker::spawn(Path::new("/tmp/split-broker-world.sock")),
            Err(BrokerError::InvalidSocketPath(_))
        ));
    }

    #[test]
    fn refuses_slot_hijack_and_foreign_virtual_ip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let sock = tmp.path().join("lan.sock");
        let broker = UserspaceRelayBroker::spawn(&sock).expect("spawn");

        let mut c1 = connect_and_register(&sock, 1);
        thread::sleep(Duration::from_millis(40));

        // Attacker attempts to take over occupied slot 1
        let hijack = connect_and_register(&sock, 1);
        thread::sleep(Duration::from_millis(40));
        let mut c2 = connect_and_register(&sock, 2);
        thread::sleep(Duration::from_millis(40));

        let bc = RelayFrame {
            msg_type: MsgType::UdpBroadcast,
            slot_id: 1,
            dst_ipv4: [255, 255, 255, 255],
            dst_port: 47584,
            src_port: 47584,
            payload: b"legit".to_vec(),
        };
        write_frame(&mut c1, &bc).expect("legit c1 still owns slot 1");
        let got = read_frame(&mut c2).expect("read2").expect("frame2");
        assert_eq!(got.payload, b"legit");
        drop(hijack);

        // Spoofed virtual IP outside 10.200.1.<slot_id> must be rejected
        let mut spoof = UnixStream::connect(&sock).expect("connect");
        write_frame(
            &mut spoof,
            &RelayFrame {
                msg_type: MsgType::RegisterSlot,
                slot_id: 3,
                dst_ipv4: [10, 200, 1, 2],
                dst_port: 0,
                src_port: 0,
                payload: Vec::new(),
            },
        )
        .expect("send spoof reg");
        thread::sleep(Duration::from_millis(40));
        write_frame(
            &mut c1,
            &RelayFrame {
                msg_type: MsgType::UdpUnicast,
                slot_id: 1,
                dst_ipv4: [10, 200, 1, 2],
                dst_port: 47585,
                src_port: 47586,
                payload: b"only-c2".to_vec(),
            },
        )
        .expect("send uc");
        let u2 = read_frame(&mut c2).expect("c2 intact").expect("frame");
        assert_eq!(u2.payload, b"only-c2");

        broker.shutdown();
    }

    #[test]
    fn disconnects_unregistered_client_after_timeout() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let sock = tmp.path().join("lan.sock");
        let cfg = BrokerConfig {
            register_timeout: Duration::from_millis(120),
            partial_frame_timeout: Duration::from_millis(120),
        };
        let broker = UserspaceRelayBroker::spawn_with_config(&sock, cfg).expect("spawn");

        let mut idle = UnixStream::connect(&sock).expect("connect");
        idle.set_read_timeout(Some(Duration::from_millis(500)))
            .expect("timeout");
        thread::sleep(Duration::from_millis(240));
        assert!(matches!(read_frame(&mut idle), Ok(None)));

        broker.shutdown();
    }

    #[test]
    fn poisoned_peers_mutex_and_emfile_pidfd_are_non_fatal() {
        assert_eq!(
            parse_peer_pidfd_getsockopt(-1, -1, libc::EMFILE),
            PeerPidfdOutcome::TransientExhausted(libc::EMFILE)
        );
        assert_eq!(
            parse_peer_pidfd_getsockopt(-1, -1, libc::ENFILE),
            PeerPidfdOutcome::TransientExhausted(libc::ENFILE)
        );
        assert_eq!(
            parse_peer_pidfd_getsockopt(-1, -1, libc::ENOPROTOOPT),
            PeerPidfdOutcome::Unsupported
        );

        let (s1, _s2) = UnixStream::pair().expect("pair");
        assert!(verify_peer_ucred(&s1, current_euid()));

        let peers: PeerMap = Arc::new(Mutex::new(HashMap::new()));
        let peers_clone = Arc::clone(&peers);
        let _ = thread::spawn(move || {
            let _guard = peers_clone.lock().unwrap();
            panic!("poison test");
        })
        .join();
        let frame = RelayFrame {
            msg_type: MsgType::UdpBroadcast,
            slot_id: 1,
            dst_ipv4: [255, 255, 255, 255],
            dst_port: 47584,
            src_port: 47584,
            payload: b"ok".to_vec(),
        };
        route_frame(&peers, 1, &frame);
        send_to_peer(&peers, 2, &frame);
    }
}
