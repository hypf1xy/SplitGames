//! Minimal rootless `UserspaceRelay` Unix-socket broker.
//!
//! Uses a dedicated per-slot `Arc<Mutex<UnixStream>>` writer so concurrent broadcasts
//! never interleave partial frames on a recipient socket. Dead peers are pruned cleanly.

use crate::protocol::{FrameReader, MsgType, ReadStatus, RelayFrame, write_frame};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const MAX_SLOTS: u8 = 16;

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
}

type PeerMap = Arc<Mutex<HashMap<u8, PeerEntry>>>;

fn default_virtual_ip(slot_id: u8) -> [u8; 4] {
    [10, 200, 1, slot_id]
}

fn send_to_peer(peers: &PeerMap, target_slot: u8, frame: &RelayFrame) {
    let writer = {
        let Ok(guard) = peers.lock() else {
            return;
        };
        guard.get(&target_slot).map(|p| Arc::clone(&p.writer))
    };
    let Some(w) = writer else {
        return;
    };
    let failed = match w.lock() {
        Ok(mut stream) => write_frame(&mut *stream, frame).is_err(),
        Err(_) => true,
    };
    if failed
        && let Ok(mut guard) = peers.lock()
        && guard
            .get(&target_slot)
            .is_some_and(|p| Arc::ptr_eq(&p.writer, &w))
    {
        guard.remove(&target_slot);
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
                Err(_) => return,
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
                Err(_) => return,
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

fn handle_client(mut stream: UnixStream, peers: PeerMap, stop: Arc<AtomicBool>) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let mut registered: Option<(u8, Arc<Mutex<UnixStream>>)> = None;
    let mut reader = FrameReader::default();

    while !stop.load(Ordering::Relaxed) {
        match reader.poll_frame(&mut stream) {
            Ok(ReadStatus::Frame(frame)) => match frame.msg_type {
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
                    let mut conflict = false;
                    if let Ok(mut guard) = peers.lock() {
                        if let Some(existing) = guard.get(&frame.slot_id)
                            && registered
                                .as_ref()
                                .is_none_or(|(id, w)| *id != frame.slot_id || !Arc::ptr_eq(&existing.writer, w))
                        {
                            conflict = true;
                        } else {
                            guard.insert(
                                frame.slot_id,
                                PeerEntry {
                                    virtual_ip: vip,
                                    writer: Arc::clone(&writer),
                                },
                            );
                        }
                    }
                    if conflict {
                        break;
                    }
                    if let Some((old_id, old_writer)) =
                        registered.replace((frame.slot_id, writer))
                        && old_id != frame.slot_id
                        && let Ok(mut guard) = peers.lock()
                        && guard
                            .get(&old_id)
                            .is_some_and(|p| Arc::ptr_eq(&p.writer, &old_writer))
                    {
                        guard.remove(&old_id);
                    }
                }
                MsgType::UdpBroadcast | MsgType::UdpUnicast | MsgType::Heartbeat => {
                    if let Some((slot_id, _)) = &registered {
                        let routed = RelayFrame {
                            slot_id: *slot_id,
                            ..frame
                        };
                        route_frame(&peers, *slot_id, &routed);
                    }
                }
            },
            Ok(ReadStatus::WouldBlock) => continue,
            Ok(ReadStatus::Eof) | Err(_) => break,
        }
    }

    if let Some((slot_id, my_writer)) = registered
        && let Ok(mut guard) = peers.lock()
        && guard
            .get(&slot_id)
            .is_some_and(|p| Arc::ptr_eq(&p.writer, &my_writer))
    {
        guard.remove(&slot_id);
    }
}

fn current_euid() -> u32 {
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:")
                && let Some(euid_str) = rest.split_whitespace().nth(1)
                && let Ok(uid) = euid_str.parse::<u32>()
            {
                return uid;
            }
        }
    }
    use std::os::unix::fs::MetadataExt;
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX)
}

pub struct UserspaceRelayBroker {
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl UserspaceRelayBroker {
    /// Binds a `0o600` Unix listener and starts relaying registered slot frames.
    pub fn spawn(socket_path: &Path) -> Result<Self, BrokerError> {
        if socket_path.as_os_str().is_empty() || !socket_path.is_absolute() {
            return Err(BrokerError::InvalidSocketPath(
                socket_path.display().to_string(),
            ));
        }
        use std::os::unix::fs::MetadataExt;
        let my_uid = current_euid();
        if let Some(parent) = socket_path.parent()
            && !parent.as_os_str().is_empty()
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
            let pmeta = fs::symlink_metadata(parent)?;
            if pmeta.file_type().is_symlink() || !pmeta.file_type().is_dir() {
                return Err(BrokerError::InvalidSocketPath(parent.display().to_string()));
            }
            if pmeta.uid() != my_uid || (pmeta.mode() & 0o1000) != 0 {
                return Err(BrokerError::InvalidSocketPath(parent.display().to_string()));
            }
            if (pmeta.mode() & 0o777) != 0o700 {
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
            }
        }
        match fs::symlink_metadata(socket_path) {
            Ok(meta) if meta.file_type().is_socket() => {
                if meta.uid() != my_uid {
                    return Err(BrokerError::InvalidSocketPath(
                        socket_path.display().to_string(),
                    ));
                }
                fs::remove_file(socket_path)?;
            }
            Ok(_) => return Err(BrokerError::NotASocket(socket_path.to_path_buf())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(BrokerError::Io(e)),
        }

        let listener = UnixListener::bind(socket_path)?;
        fs::set_permissions(socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let peers: PeerMap = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let accept_thread = thread::spawn(move || {
            let mut workers: Vec<JoinHandle<()>> = Vec::new();
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        workers.retain(|h| !h.is_finished());
                        if workers.len() >= 32 {
                            drop(stream);
                            continue;
                        }
                        let p = Arc::clone(&peers);
                        let s = Arc::clone(&stop_bg);
                        workers.push(thread::spawn(move || handle_client(stream, p, s)));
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
        write_frame(&mut c1, &RelayFrame {
            msg_type: MsgType::UdpUnicast,
            slot_id: 1,
            dst_ipv4: [10, 200, 1, 2],
            dst_port: 47585,
            src_port: 47586,
            payload: b"only-c2".to_vec(),
        }).expect("send uc");
        let u2 = read_frame(&mut c2).expect("c2 intact").expect("frame");
        assert_eq!(u2.payload, b"only-c2");

        broker.shutdown();
    }
}
