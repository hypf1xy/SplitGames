use std::collections::HashMap;
use std::ffi::CString;
use std::io;
use std::mem::{self, offset_of};
use std::net::Ipv4Addr;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::exit;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sched::{CloneFlags, setns};
use nix::sys::epoll::{Epoll, EpollCreateFlags, EpollEvent, EpollFlags, EpollTimeout};
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};

const NUM_SLOTS: usize = 4;
const ETH_HDR_LEN: usize = 14;
const IPV4_HDR_LEN: usize = 20;
const UDP_HDR_LEN: usize = 8;
const MAX_FRAME_LEN: usize = 65568;
const MAX_UDP_PAYLOAD_LEN: usize = 65507;
const MAX_PACKETS_PER_EVENT: usize = 64;
const RCVBUF_BYTES: libc::c_int = 4 * 1024 * 1024;
const STATUS_SOCK_PATH: &str = "/run/split-lan-relay/status.sock";
const STATUS_SOCK_TOKEN: u64 = u64::MAX - 1;
const SIGNAL_TOKEN: u64 = u64::MAX;
const TX_ERR_LOG_INTERVAL: Duration = Duration::from_secs(10);

const GOLDBERG_PORT_START: u16 = 47584;
const GOLDBERG_PORT_END: u16 = 47599;
const LOOPBACK_IP: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 1);
const EOS_BROADCAST_IP: Ipv4Addr = Ipv4Addr::new(127, 255, 255, 255);
const EOS_PEER_BASE: u32 = u32::from_be_bytes([127, 0, 0, 10]); // +1..+4 => 127.0.0.11..14
const GOLDBERG_PREFIX: [u8; 3] = [10, 200, 1];
const NOISE_PORTS: &[u16] = &[53, 67, 68, 123, 137, 138, 1900, 5353, 5355];

#[derive(Default, Clone, Copy)]
struct SlotStats {
    rx: u64,
    eos_bc: u64,
    eos_p: u64,
    gb: u64,
    err: u64,
}

#[derive(Hash, PartialEq, Eq)]
struct TxErrKey {
    src_slot: u8,
    dst_slot: u8,
    is_lan: bool,
    errno: i32,
}

struct SlotEndpoint {
    slot: u8, // 1..=4
    rx_sock: OwnedFd,
    tx_sock: OwnedFd,
}

#[derive(Debug, Clone)]
struct RelaySlotConfig {
    slot: u8,
    netns_path: String,
}

fn default_slot_table() -> Vec<RelaySlotConfig> {
    (1u8..=(NUM_SLOTS as u8))
        .map(|slot| RelaySlotConfig {
            slot,
            netns_path: format!("/run/netns/split-p{slot}"),
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PacketKind {
    Goldberg,
    EosBroadcast,
    EosPeer(u8), // hedef slot 1..=4
}

#[derive(Debug, Clone, Copy)]
struct ParsedUdp<'a> {
    kind: PacketKind,
    src_port: u16,
    dst_port: u16,
    payload: &'a [u8],
}

struct RelayState {
    ip_id: u16,
    stats: [SlotStats; NUM_SLOTS],
    err_last: HashMap<TxErrKey, Instant>,
    rx_buf: Vec<u8>,
    rewrite_buf: Vec<u8>,
    eos_rewrite_buf: Vec<u8>,
    tx_pkt_buf: Vec<u8>,
}

impl RelayState {
    fn new() -> Self {
        Self {
            ip_id: 0,
            stats: [SlotStats::default(); NUM_SLOTS],
            err_last: HashMap::new(),
            rx_buf: vec![0u8; MAX_FRAME_LEN],
            rewrite_buf: Vec::with_capacity(4096),
            eos_rewrite_buf: Vec::with_capacity(4096),
            tx_pkt_buf: Vec::with_capacity(4096),
        }
    }

    fn next_ip_id(&mut self) -> u16 {
        self.ip_id = self.ip_id.wrapping_add(1);
        self.ip_id
    }

    fn log_tx_err(&mut self, src_slot: u8, dst_slot: u8, is_lan: bool, err: Errno) {
        let stat_idx = (src_slot - 1) as usize;
        self.stats[stat_idx].err = self.stats[stat_idx].err.saturating_add(1);

        let now = Instant::now();
        let key = TxErrKey {
            src_slot,
            dst_slot,
            is_lan,
            errno: err as i32,
        };
        if let Some(&prev) = self.err_last.get(&key)
            && now.duration_since(prev) < TX_ERR_LOG_INTERVAL
        {
            return;
        }
        self.err_last.insert(key, now);
        let prefix = if is_lan { "lan" } else { "eos" };
        eprintln!(
            "[split-lan-relay] TX hata p{src_slot}->{prefix}-p{dst_slot}: errno={} ({err})",
            err as i32
        );
    }
}

const fn bpf_stmt(code: u32, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code: code as u16,
        jt: 0,
        jf: 0,
        k,
    }
}

const fn bpf_jump(code: u32, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    }
}

/// Mevcut Python split-lan-relay ile birebir ayni 17 talimatlik klasik BPF filtresi.
const fn build_bpf_filter() -> [libc::sock_filter; 17] {
    [
        //  0: ldh [12] (ethertype)
        bpf_stmt(libc::BPF_LD | libc::BPF_H | libc::BPF_ABS, 12),
        //  1: jeq #0x0800 -> 2, else -> 16 (drop)
        bpf_jump(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, 0x0800, 0, 14),
        //  2: ldb [23] (ip.protocol)
        bpf_stmt(libc::BPF_LD | libc::BPF_B | libc::BPF_ABS, 23),
        //  3: jeq #17 (UDP) -> 4, else -> 16 (drop)
        bpf_jump(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, 17, 0, 12),
        //  4: ldh [20] (ip.flags_frag)
        bpf_stmt(libc::BPF_LD | libc::BPF_H | libc::BPF_ABS, 20),
        //  5: jset #0x3fff -> 16 (drop), else -> 6
        bpf_jump(libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K, 0x3fff, 10, 0),
        //  6: ld [30] (ip.dst)
        bpf_stmt(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 30),
        //  7: jeq #127.255.255.255 -> 15 (accept), else -> 8
        bpf_jump(
            libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K,
            0x7fff_ffff,
            7,
            0,
        ),
        //  8: jge #127.0.0.11 -> 9, else -> 10
        bpf_jump(
            libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K,
            0x7f00_000b,
            0,
            1,
        ),
        //  9: jgt #127.0.0.14 -> 16 (drop), else -> 15 (accept)
        bpf_jump(
            libc::BPF_JMP | libc::BPF_JGT | libc::BPF_K,
            0x7f00_000e,
            6,
            5,
        ),
        // 10: jeq #127.0.0.1 -> 11, else -> 16 (drop)
        bpf_jump(
            libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K,
            0x7f00_0001,
            0,
            5,
        ),
        // 11: ldxb 4 * ([14] & 0x0f) (IPv4 header length)
        bpf_stmt(libc::BPF_LDX | libc::BPF_B | libc::BPF_MSH, 14),
        // 12: ldh [x + 16] (UDP dst port)
        bpf_stmt(libc::BPF_LD | libc::BPF_H | libc::BPF_IND, 16),
        // 13: jge #47584 -> 14, else -> 16 (drop)
        bpf_jump(
            libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K,
            GOLDBERG_PORT_START as u32,
            0,
            2,
        ),
        // 14: jgt #47599 -> 16 (drop), else -> 15 (accept)
        bpf_jump(
            libc::BPF_JMP | libc::BPF_JGT | libc::BPF_K,
            GOLDBERG_PORT_END as u32,
            1,
            0,
        ),
        // 15: ret #0x00040000 (accept)
        bpf_stmt(libc::BPF_RET | libc::BPF_K, 0x0004_0000),
        // 16: ret #0 (drop)
        bpf_stmt(libc::BPF_RET | libc::BPF_K, 0),
    ]
}

fn main() {
    let code = match run() {
        Ok(()) => 0,
        Err(msg) => {
            eprintln!("split-lan-relay: {msg}");
            1
        }
    };
    exit(code);
}

fn run() -> Result<(), String> {
    let mut mask = SigSet::empty();
    mask.add(Signal::SIGTERM);
    mask.add(Signal::SIGINT);
    mask.add(Signal::SIGUSR1);
    mask.thread_block()
        .map_err(|e| format!("sinyal maskeleme hatasi: {e}"))?;

    let sig_fd = SignalFd::with_flags(&mask, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)
        .map_err(|e| format!("signalfd hatasi: {e}"))?;

    let slots = open_all_slots()?;
    if slots.is_empty() {
        return Err("aktif split-p* ag alani bulunamadi.".to_owned());
    }

    let status_sock_path = std::env::var_os("SPLIT_RELAY_STATUS_SOCK")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(STATUS_SOCK_PATH));
    let status_listener = match open_status_listener(&status_sock_path) {
        Ok(fd) => Some(fd),
        Err(e) => {
            eprintln!(
                "[split-lan-relay] Uyari: durum soketi acilamadi ({}): {e}",
                status_sock_path.display()
            );
            None
        }
    };

    let epoll = Epoll::new(EpollCreateFlags::EPOLL_CLOEXEC)
        .map_err(|e| format!("epoll_create1 hatasi: {e}"))?;
    epoll
        .add(
            sig_fd.as_fd(),
            EpollEvent::new(EpollFlags::EPOLLIN, SIGNAL_TOKEN),
        )
        .map_err(|e| format!("epoll add(signalfd) hatasi: {e}"))?;

    if let Some(ref listener) = status_listener {
        epoll
            .add(
                listener.as_fd(),
                EpollEvent::new(EpollFlags::EPOLLIN, STATUS_SOCK_TOKEN),
            )
            .map_err(|e| format!("epoll add(status_sock) hatasi: {e}"))?;
    }

    for (idx, ep) in slots.iter().enumerate() {
        epoll
            .add(
                ep.rx_sock.as_fd(),
                EpollEvent::new(EpollFlags::EPOLLIN, idx as u64),
            )
            .map_err(|e| format!("epoll add(p{}) hatasi: {e}", ep.slot))?;
    }

    let mut active = vec![true; slots.len()];
    let mut active_count = slots.len();
    let mut state = RelayState::new();
    let mut events = [EpollEvent::empty(); 16];

    sd_notify(&format!("READY=1\n{}", format_status(active_count)));

    'main: loop {
        let n = match epoll.wait(&mut events, EpollTimeout::NONE) {
            Ok(n) => n,
            Err(Errno::EINTR) => continue,
            Err(e) => {
                if status_listener.is_some() {
                    let _ = std::fs::remove_file(&status_sock_path);
                }
                return Err(format!("epoll_wait hatasi: {e}"));
            }
        };

        for ev in &events[..n] {
            let token = ev.data();
            if token == SIGNAL_TOKEN {
                while let Ok(Some(info)) = sig_fd.read_signal() {
                    match Signal::try_from(info.ssi_signo as i32) {
                        Ok(Signal::SIGUSR1) => {
                            eprintln!("{}", format_counters(&slots, &state.stats));
                        }
                        Ok(Signal::SIGTERM) | Ok(Signal::SIGINT) => {
                            sd_notify("STOPPING=1");
                            eprintln!("{}", format_counters(&slots, &state.stats));
                            break 'main;
                        }
                        _ => {}
                    }
                }
                continue;
            }
            if token == STATUS_SOCK_TOKEN {
                if let Some(ref listener) = status_listener {
                    serve_status_clients(listener, &slots, &state.stats);
                }
                continue;
            }

            let idx = token as usize;
            if idx >= slots.len() {
                continue;
            }
            if ev
                .events()
                .intersects(EpollFlags::EPOLLERR | EpollFlags::EPOLLHUP)
            {
                if active[idx] {
                    active[idx] = false;
                    active_count = active_count.saturating_sub(1);
                    let slot = slots[idx].slot;
                    eprintln!("[split-lan-relay] p{slot} soket hatasi, epoll'dan cikariliyor");
                    if let Err(e) = epoll.delete(slots[idx].rx_sock.as_fd()) {
                        eprintln!("[split-lan-relay] Uyari: epoll delete(p{slot}) hatasi: {e}");
                    }
                    sd_notify(&format_status(active_count));
                }
                continue;
            }

            if !active[idx] {
                continue;
            }
            drain_slot(idx, &slots, &active, &mut state);
        }
    }

    if status_listener.is_some() {
        let _ = std::fs::remove_file(&status_sock_path);
    }
    Ok(())
}

fn open_status_listener(path: &Path) -> Result<OwnedFd, String> {
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty()
        || !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!("gecersiz soket yolu: {}", path.display()));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("soket ust dizini olusturulamadi: {}: {e}", parent.display()))?;
        // Validate every ancestor component (not only the immediate parent).
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty() || ancestor == Path::new("/") {
                continue;
            }
            match std::fs::symlink_metadata(ancestor) {
                Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => {}
                _ => return Err(format!("guvensiz soket ust dizini: {}", ancestor.display())),
            }
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        use std::os::unix::fs::FileTypeExt;
        if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
            return Err(format!(
                "soket disi mevcut dosya silinmeyecek: {}",
                path.display()
            ));
        }
        let _ = std::fs::remove_file(path);
    }

    let mut addr: libc::sockaddr_un = unsafe { mem::zeroed() };
    if bytes.len() >= addr.sun_path.len() {
        return Err(format!("gecersiz soket yolu uzunlugu: {}", path.display()));
    }
    addr.sun_family = libc::AF_UNIX as u16;
    for (i, &b) in bytes.iter().enumerate() {
        addr.sun_path[i] = b as libc::c_char;
    }
    addr.sun_path[bytes.len()] = 0;
    let addr_len = (offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t;

    // Set umask BEFORE bind() (socket permissions are applied at bind time)
    // and restore it only AFTER bind() succeeds, so there is no window
    // where a group/world-writable socket is exposed.
    let old_umask = unsafe { libc::umask(0o077) };
    let raw_fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if raw_fd < 0 {
        unsafe { libc::umask(old_umask) };
        return Err(format!("AF_UNIX socket hatasi: {}", io::Error::last_os_error()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let bind_ok = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
            addr_len,
        )
    } == 0;
    unsafe { libc::umask(old_umask) };
    if !bind_ok {
        return Err(format!("AF_UNIX bind({}) hatasi: {}", path.display(), io::Error::last_os_error()));
    }

    // If a `splitgames` group exists, chown the bound socket to it and
    // open it 0660 so members can read status; otherwise stay root-only
    // (0o600) via fchmod on the bound fd, before listen().
    let group_gid = unsafe {
        let name = std::ffi::CString::new("splitgames").unwrap_or_else(|_| std::ffi::CString::new("").unwrap());
        let grp = libc::getgrnam(name.as_ptr());
        if grp.is_null() {
            None
        } else {
            Some((*grp).gr_gid)
        }
    };
    let mode = match group_gid {
        Some(gid) => {
            if unsafe { libc::fchown(fd.as_raw_fd(), (-1i32) as libc::uid_t, gid as libc::gid_t) } != 0 {
                return Err(format!(
                    "AF_UNIX fchown({}) hatasi: {}",
                    path.display(),
                    io::Error::last_os_error()
                ));
            }
            0o660
        }
        None => 0o600,
    };
    if unsafe { libc::fchmod(fd.as_raw_fd(), mode) } != 0 {
        return Err(format!(
            "AF_UNIX fchmod({}) hatasi: {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    if unsafe { libc::listen(fd.as_raw_fd(), 16) } != 0 {
        return Err(format!("AF_UNIX listen({}) hatasi: {}", path.display(), io::Error::last_os_error()));
    }
    Ok(fd)
}

fn format_counters_for_slots(active_slots: &[u8], stats: &[SlotStats; NUM_SLOTS]) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(active_slots.len());
    for &slot in active_slots {
        let st = stats[(slot - 1) as usize];
        parts.push(format!(
            "p{}:rx={},eos_bc={},eos_p={},gb={},err={}",
            slot, st.rx, st.eos_bc, st.eos_p, st.gb, st.err
        ));
    }
    format!("[split-lan-relay] Sayaclar: {}", parts.join(" | "))
}

fn build_status_json(active_slots: &[u8], stats: &[SlotStats; NUM_SLOTS]) -> Vec<u8> {
    let mut slots_map = serde_json::Map::new();
    for &slot in active_slots {
        let st = stats[(slot - 1) as usize];
        slots_map.insert(
            slot.to_string(),
            serde_json::json!({
                "rx": st.rx,
                "eos_bc": st.eos_bc,
                "eos_p": st.eos_p,
                "gb": st.gb,
                "err": st.err,
            }),
        );
    }
    let payload = serde_json::json!({
        "slots": slots_map,
        "counters": format_counters_for_slots(active_slots, stats),
    });
    let mut out = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
    out.push(b'\n');
    out
}

fn serve_status_clients_for_slots(
    listener: &OwnedFd,
    active_slots: &[u8],
    stats: &[SlotStats; NUM_SLOTS],
) {
    let payload = build_status_json(active_slots, stats);
    for _ in 0..16 {
        let client_raw = unsafe {
            libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            )
        };
        if client_raw < 0 {
            let err = Errno::last();
            if err == Errno::EAGAIN || err == Errno::EWOULDBLOCK {
                break;
            }
            if err == Errno::EINTR {
                continue;
            }
            break;
        }
        let client = unsafe { OwnedFd::from_raw_fd(client_raw) };
        let mut sent = 0usize;
        while sent < payload.len() {
            let n = unsafe {
                libc::send(
                    client.as_raw_fd(),
                    payload.as_ptr().add(sent).cast(),
                    payload.len() - sent,
                    libc::MSG_NOSIGNAL,
                )
            };
            if n > 0 {
                sent += n as usize;
            } else if n == 0 {
                break;
            } else {
                let err = Errno::last();
                if err == Errno::EAGAIN || err == Errno::EWOULDBLOCK || err == Errno::EINTR {
                    if err == Errno::EINTR {
                        continue;
                    }
                    break;
                }
                break;
            }
        }
    }
}

fn serve_status_clients(
    listener: &OwnedFd,
    slots: &[SlotEndpoint],
    stats: &[SlotStats; NUM_SLOTS],
) {
    let active_slots: Vec<u8> = slots.iter().map(|s| s.slot).collect();
    serve_status_clients_for_slots(listener, &active_slots, stats);
}

fn open_nofollow_readonly(path: &Path) -> Result<OwnedFd, String> {
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| format!("yolda NUL bayti var: {}", path.display()))?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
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

fn open_proc_self_ns() -> Result<OwnedFd, String> {
    // /proc/self/ns/net kernel magic-link'tir; O_NOFOLLOW ile acilirsa ELOOP doner.
    let c_path = CString::new("/proc/self/ns/net").map_err(|e| e.to_string())?;
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!(
            "acilamadi (/proc/self/ns/net): {}",
            io::Error::last_os_error()
        ));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_all_slots() -> Result<Vec<SlotEndpoint>, String> {
    let host_ns = open_proc_self_ns()?;
    let mut endpoints = Vec::with_capacity(NUM_SLOTS);

    for cfg in default_slot_table() {
        let slot = cfg.slot;
        let ns_path = cfg.netns_path;
        let ns_fd = match open_nofollow_readonly(Path::new(&ns_path)) {
            Ok(fd) => fd,
            Err(_) => continue,
        };

        let mut st: libc::stat = unsafe { mem::zeroed() };
        if unsafe { libc::fstat(ns_fd.as_raw_fd(), &mut st) } != 0
            || (st.st_mode & libc::S_IFMT) != libc::S_IFREG
            || st.st_uid != 0
        {
            eprintln!("[split-lan-relay] Uyari: {ns_path} guvenlik kontrolunden gecemedi");
            continue;
        }

        setns(ns_fd.as_fd(), CloneFlags::CLONE_NEWNET)
            .map_err(|e| format!("setns({ns_path}) hatasi: {e}"))?;

        let pair_res = (|| -> Result<SlotEndpoint, String> {
            let rx_sock = open_lo_packet_socket(slot)?;
            let tx_sock = open_raw_tx_socket()?;
            Ok(SlotEndpoint {
                slot,
                rx_sock,
                tx_sock,
            })
        })();

        // Soketler olusturuldugu namespace'e baglidir; her durumda host netns'e don.
        setns(host_ns.as_fd(), CloneFlags::CLONE_NEWNET)
            .map_err(|e| format!("host netns geri donus hatasi: {e}"))?;

        endpoints.push(pair_res.map_err(|e| format!("p{slot} soket kurulum hatasi: {e}"))?);
    }

    Ok(endpoints)
}

fn open_lo_packet_socket(slot: u8) -> Result<OwnedFd, String> {
    let proto_be = (libc::ETH_P_ALL as u16).to_be();
    let raw_fd = unsafe {
        libc::socket(
            libc::AF_PACKET,
            libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            i32::from(proto_be),
        )
    };
    if raw_fd < 0 {
        return Err(format!(
            "AF_PACKET socket hatasi: {}",
            io::Error::last_os_error()
        ));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };

    let mut ifr: libc::ifreq = unsafe { mem::zeroed() };
    ifr.ifr_name[0] = b'l' as libc::c_char;
    ifr.ifr_name[1] = b'o' as libc::c_char;
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::SIOCGIFINDEX, &mut ifr) } != 0 {
        return Err(format!(
            "SIOCGIFINDEX(lo) hatasi: {}",
            io::Error::last_os_error()
        ));
    }
    let lo_index = unsafe { ifr.ifr_ifru.ifru_ifindex };

    let sll = libc::sockaddr_ll {
        sll_family: libc::AF_PACKET as u16,
        sll_protocol: proto_be,
        sll_ifindex: lo_index,
        sll_hatype: 0,
        sll_pkttype: 0,
        sll_halen: 0,
        sll_addr: [0; 8],
    };
    if unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&sll as *const libc::sockaddr_ll).cast::<libc::sockaddr>(),
            mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
        )
    } != 0
    {
        return Err(format!(
            "AF_PACKET bind(lo) hatasi: {}",
            io::Error::last_os_error()
        ));
    }

    unsafe {
        let _ = libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            (&RCVBUF_BYTES as *const libc::c_int).cast(),
            mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }

    let filter = build_bpf_filter();
    let fprog = libc::sock_fprog {
        len: filter.len() as libc::c_ushort,
        filter: filter.as_ptr().cast_mut(),
    };
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_ATTACH_FILTER,
            (&fprog as *const libc::sock_fprog).cast(),
            mem::size_of::<libc::sock_fprog>() as libc::socklen_t,
        )
    } != 0
    {
        return Err(format!(
            "SO_ATTACH_FILTER hatasi (p{slot}): {}",
            io::Error::last_os_error()
        ));
    }

    let lock_val: libc::c_int = 1;
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_LOCK_FILTER,
            (&lock_val as *const libc::c_int).cast(),
            mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    } != 0
    {
        eprintln!(
            "[split-lan-relay] Uyari: SO_LOCK_FILTER hatasi (p{slot}): {}",
            io::Error::last_os_error()
        );
    }

    Ok(fd)
}

fn open_raw_tx_socket() -> Result<OwnedFd, String> {
    let raw_fd = unsafe {
        libc::socket(
            libc::AF_INET,
            libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            libc::IPPROTO_RAW,
        )
    };
    if raw_fd < 0 {
        return Err(format!(
            "IPPROTO_RAW socket hatasi: {}",
            io::Error::last_os_error()
        ));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };

    let one: libc::c_int = 1;
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_HDRINCL,
            (&one as *const libc::c_int).cast(),
            mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    } != 0
    {
        return Err(format!(
            "IP_HDRINCL hatasi: {}",
            io::Error::last_os_error()
        ));
    }

    let pmtudisc = libc::IP_PMTUDISC_DONT;
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_MTU_DISCOVER,
            (&pmtudisc as *const libc::c_int).cast(),
            mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    } != 0
    {
        return Err(format!(
            "IP_PMTUDISC_DONT hatasi: {}",
            io::Error::last_os_error()
        ));
    }

    Ok(fd)
}

fn drain_slot(src_idx: usize, slots: &[SlotEndpoint], active: &[bool], state: &mut RelayState) {
    let src_ep = &slots[src_idx];
    let src_slot = src_ep.slot;
    let stat_idx = (src_slot - 1) as usize;
    let min_addrlen = (offset_of!(libc::sockaddr_ll, sll_pkttype) + mem::size_of::<u8>()) as u32;

    for _ in 0..MAX_PACKETS_PER_EVENT {
        let mut sll: libc::sockaddr_ll = unsafe { mem::zeroed() };
        let mut addrlen = mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t;
        let n = unsafe {
            libc::recvfrom(
                src_ep.rx_sock.as_raw_fd(),
                state.rx_buf.as_mut_ptr().cast(),
                state.rx_buf.len(),
                0,
                (&mut sll as *mut libc::sockaddr_ll).cast::<libc::sockaddr>(),
                &mut addrlen,
            )
        };
        if n < 0 {
            let err = Errno::last();
            if err == Errno::EAGAIN || err == Errno::EWOULDBLOCK {
                break;
            }
            if err == Errno::EINTR {
                continue;
            }
            break;
        }
        if addrlen < min_addrlen || sll.sll_pkttype != libc::PACKET_OUTGOING {
            continue;
        }

        let Some(pkt) = classify_and_parse(&state.rx_buf[..n as usize], src_slot) else {
            continue;
        };
        let pkt_kind = pkt.kind;
        let src_port = pkt.src_port;
        let dst_port = pkt.dst_port;
        let payload_len = pkt.payload.len();
        if payload_len > MAX_UDP_PAYLOAD_LEN {
            state.stats[stat_idx].err = state.stats[stat_idx].err.saturating_add(1);
            continue;
        }
        // rewrite_buf icinde payload'u kopyalayarak rx_buf borrow'unu serbest birakiyoruz.
        state.rewrite_buf.clear();
        state.rewrite_buf.extend_from_slice(pkt.payload);
        state.stats[stat_idx].rx = state.stats[stat_idx].rx.saturating_add(1);

        match pkt_kind {
            PacketKind::Goldberg => {
                // Python paritesi: raws[src_slot] uzerinden br-split'e 10.200.1.X -> 10.200.1.Y gonder.
                let new_src = Ipv4Addr::new(
                    GOLDBERG_PREFIX[0],
                    GOLDBERG_PREFIX[1],
                    GOLDBERG_PREFIX[2],
                    src_slot,
                );
                for (dst_idx, dst_ep) in slots.iter().enumerate() {
                    if !active[dst_idx] || dst_ep.slot == src_slot {
                        continue;
                    }
                    let new_dst = Ipv4Addr::new(
                        GOLDBERG_PREFIX[0],
                        GOLDBERG_PREFIX[1],
                        GOLDBERG_PREFIX[2],
                        dst_ep.slot,
                    );
                    let ip_id = state.next_ip_id();
                    if build_ipv4_udp_packet(
                        ip_id,
                        new_src,
                        new_dst,
                        src_port,
                        dst_port,
                        &state.rewrite_buf,
                        &mut state.tx_pkt_buf,
                    ) {
                        match send_raw_ipv4(&src_ep.tx_sock, new_dst, &state.tx_pkt_buf) {
                            Ok(()) => {
                                state.stats[stat_idx].gb =
                                    state.stats[stat_idx].gb.saturating_add(1);
                            }
                            Err(e) => state.log_tx_err(src_slot, dst_ep.slot, true, e),
                        }
                    }
                }
            }
            PacketKind::EosBroadcast | PacketKind::EosPeer(_) => {
                let is_bc = matches!(pkt_kind, PacketKind::EosBroadcast);
                if let PacketKind::EosPeer(tslot) = pkt_kind
                    && !slots.iter().any(|e| e.slot == tslot && tslot != src_slot)
                {
                    continue;
                }

                // Python paritesi: hem EOS broadcast hem unicast hedefi 127.0.0.1 olarak raws[t]'ye yazilir.
                let new_src = eos_peer_ip(src_slot);
                let ip_id = state.next_ip_id();
                state.eos_rewrite_buf.clear();
                let final_payload =
                    if rewrite_eos_candidates(&state.rewrite_buf, src_slot, &mut state.eos_rewrite_buf) {
                        state.eos_rewrite_buf.as_slice()
                    } else {
                        state.rewrite_buf.as_slice()
                    };
                if !build_ipv4_udp_packet(
                    ip_id,
                    new_src,
                    LOOPBACK_IP,
                    src_port,
                    dst_port,
                    final_payload,
                    &mut state.tx_pkt_buf,
                ) {
                    let stat_idx = (src_slot - 1) as usize;
                    state.stats[stat_idx].err = state.stats[stat_idx].err.saturating_add(1);
                    continue;
                }

                for (dst_idx, dst_ep) in slots.iter().enumerate() {
                    let matched = active[dst_idx]
                        && match pkt_kind {
                            PacketKind::EosBroadcast => dst_ep.slot != src_slot,
                            PacketKind::EosPeer(tslot) => dst_ep.slot == tslot,
                            PacketKind::Goldberg => false,
                        };
                    if !matched {
                        continue;
                    }
                    match send_raw_ipv4(&dst_ep.tx_sock, LOOPBACK_IP, &state.tx_pkt_buf) {
                        Ok(()) => {
                            if is_bc {
                                state.stats[stat_idx].eos_bc =
                                    state.stats[stat_idx].eos_bc.saturating_add(1);
                            } else {
                                state.stats[stat_idx].eos_p =
                                    state.stats[stat_idx].eos_p.saturating_add(1);
                            }
                        }
                        Err(e) => state.log_tx_err(src_slot, dst_ep.slot, false, e),
                    }
                }
            }
        }
    }
}

fn eos_peer_ip(slot: u8) -> Ipv4Addr {
    Ipv4Addr::from(EOS_PEER_BASE + u32::from(slot))
}

fn eos_peer_slot(ip: Ipv4Addr) -> Option<u8> {
    let v = u32::from_be_bytes(ip.octets());
    if v > EOS_PEER_BASE && v <= EOS_PEER_BASE + (NUM_SLOTS as u32) {
        Some((v - EOS_PEER_BASE) as u8)
    } else {
        None
    }
}

fn classify_and_parse(frame: &[u8], rx_slot: u8) -> Option<ParsedUdp<'_>> {
    if frame.len() < 34 {
        return None;
    }
    if frame[12] != 0x08 || frame[13] != 0x00 {
        return None;
    }

    let ip = &frame[ETH_HDR_LEN..];
    if (ip[0] >> 4) != 4 {
        return None;
    }
    let ihl = ((ip[0] & 0x0f) as usize) * 4;
    if ihl < IPV4_HDR_LEN || ip[9] != 17 || frame.len() < ETH_HDR_LEN + ihl + UDP_HDR_LEN {
        return None;
    }

    // IPv4 fragment kontrolu (MF=0x2000 veya offset=0x1fff)
    let flags_frag = u16::from_be_bytes([frame[20], frame[21]]);
    if (flags_frag & 0x3fff) != 0 {
        return None;
    }

    let tot_len = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    let src_ip = Ipv4Addr::new(ip[12], ip[13], ip[14], ip[15]);
    let dst_ip = Ipv4Addr::new(ip[16], ip[17], ip[18], ip[19]);

    // Echo/loop onleme: relay'in enjekte ettigi 127.0.0.11..14 kaynaklarini dusur.
    if eos_peer_slot(src_ip).is_some() {
        return None;
    }

    let udp_off = ETH_HDR_LEN + ihl;
    let src_port = u16::from_be_bytes([frame[udp_off], frame[udp_off + 1]]);
    let dst_port = u16::from_be_bytes([frame[udp_off + 2], frame[udp_off + 3]]);
    let ulen = u16::from_be_bytes([frame[udp_off + 4], frame[udp_off + 5]]) as usize;

    // Python paritesi: NOISE_PORTS yalnizca dport uzerinde kontrol edilir.
    if ulen < UDP_HDR_LEN || NOISE_PORTS.contains(&dst_port) {
        return None;
    }
    let end_off = udp_off + ulen;
    if tot_len < ihl + ulen
        || tot_len > IPV4_HDR_LEN + UDP_HDR_LEN + MAX_UDP_PAYLOAD_LEN
        || frame.len() < ETH_HDR_LEN + tot_len
        || frame.len() < end_off
    {
        return None;
    }

    let kind = if src_ip == LOOPBACK_IP
        && (dst_ip == LOOPBACK_IP || dst_ip == EOS_BROADCAST_IP)
        && (GOLDBERG_PORT_START..=GOLDBERG_PORT_END).contains(&dst_port)
    {
        PacketKind::Goldberg
    } else if dst_ip == EOS_BROADCAST_IP {
        PacketKind::EosBroadcast
    } else {
        let target_slot = eos_peer_slot(dst_ip)?;
        if target_slot == rx_slot {
            return None;
        }
        PacketKind::EosPeer(target_slot)
    };

    Some(ParsedUdp {
        kind,
        src_port,
        dst_port,
        payload: &frame[udp_off + UDP_HDR_LEN..end_off],
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn is_cand_forbidden(b: u8) -> bool {
    matches!(b, b'\r' | b'\n' | b'"' | b'\\')
}

/// Python CAND_RE paritesi:
/// `(a=candidate:[^\r\n"\\]*? )127\.0\.0\.1( [0-9]+ )` -> `\g<1>127.0.0.1<src_slot>\g<2>`
/// Degisiklik yapildiysa `true` dondurur (yapilmadiysa hic bellek ayirmaz).
fn rewrite_eos_candidates(payload: &[u8], src_slot: u8, out: &mut Vec<u8>) -> bool {
    if payload.len() > MAX_UDP_PAYLOAD_LEN || src_slot > 9 {
        return false;
    }
    const PREFIX: &[u8] = b"a=candidate:";
    const TOKEN: &[u8] = b" 127.0.0.1 ";

    if find_subslice(payload, PREFIX).is_none() || find_subslice(payload, b"127.0.0.1").is_none() {
        return false;
    }

    let slot_digit = b'0' + src_slot;
    let mut changed = false;
    let mut copied = 0usize;
    let mut pos = 0usize;

    while pos < payload.len() {
        let Some(rel_start) = find_subslice(&payload[pos..], PREFIX) else {
            break;
        };
        let cand_start = pos + rel_start;
        let inner_start = cand_start + PREFIX.len();
        let cand_end = payload[inner_start..]
            .iter()
            .position(|&b| is_cand_forbidden(b))
            .map_or(payload.len(), |i| inner_start + i);
        let span = &payload[inner_start..cand_end];

        let mut matched: Option<(usize, usize)> = None;
        let mut s = 0usize;
        while let Some(rel_tok) = find_subslice(&span[s..], TOKEN) {
            let tok_pos = s + rel_tok;
            let digits_start = tok_pos + TOKEN.len();
            let digits_len = span[digits_start..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits_len > 0 && span.get(digits_start + digits_len) == Some(&b' ') {
                let ip_end = inner_start + tok_pos + b" 127.0.0.1".len();
                let match_end = inner_start + digits_start + digits_len + 1;
                matched = Some((ip_end, match_end));
                break;
            }
            s = tok_pos + 1;
        }

        if let Some((ip_end, match_end)) = matched {
            if !changed {
                out.clear();
                out.reserve(payload.len().saturating_add(16));
                changed = true;
            }
            out.extend_from_slice(&payload[copied..ip_end]);
            out.push(slot_digit);
            copied = ip_end;
            pos = match_end;
        } else {
            pos = cand_end;
        }
    }

    if changed {
        out.extend_from_slice(&payload[copied..]);
    }
    changed
}

fn checksum_fold(mut sum: u32) -> u16 {
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn checksum_add_slice(mut sum: u32, data: &[u8]) -> u32 {
    let (chunks, remainder) = data.as_chunks::<2>();
    for &c in chunks {
        sum += u32::from(u16::from_be_bytes(c));
    }
    if let [last] = remainder {
        sum += u32::from(u16::from_be_bytes([*last, 0]));
    }
    sum
}

fn ipv4_header_checksum(hdr: &[u8]) -> u16 {
    checksum_fold(checksum_add_slice(0, hdr))
}

fn udp_ipv4_checksum(src: Ipv4Addr, dst: Ipv4Addr, udp_segment: &[u8]) -> u16 {
    let mut sum = 0u32;
    sum = checksum_add_slice(sum, &src.octets());
    sum = checksum_add_slice(sum, &dst.octets());
    sum += 17u32;
    sum += udp_segment.len() as u32;
    sum = checksum_add_slice(sum, udp_segment);
    let csum = checksum_fold(sum);
    if csum == 0 { 0xffff } else { csum }
}

fn build_ipv4_udp_packet(
    ip_id: u16,
    src_ip: Ipv4Addr,
    dst_ip: Ipv4Addr,
    src_port: u16,
    dst_port: u16,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> bool {
    if payload.len() > MAX_UDP_PAYLOAD_LEN {
        return false;
    }
    let ulen = UDP_HDR_LEN + payload.len();
    let tlen = IPV4_HDR_LEN + ulen;

    out.clear();
    out.resize(tlen, 0);

    // IPv4 baslik
    out[0] = 0x45;
    out[1] = 0;
    out[2..4].copy_from_slice(&(tlen as u16).to_be_bytes());
    out[4..6].copy_from_slice(&ip_id.to_be_bytes());
    out[6..8].copy_from_slice(&0u16.to_be_bytes());
    out[8] = 64;
    out[9] = 17;
    out[10..12].copy_from_slice(&[0, 0]);
    out[12..16].copy_from_slice(&src_ip.octets());
    out[16..20].copy_from_slice(&dst_ip.octets());
    let ic = ipv4_header_checksum(&out[..IPV4_HDR_LEN]);
    out[10..12].copy_from_slice(&ic.to_be_bytes());

    // UDP baslik + payload
    out[20..22].copy_from_slice(&src_port.to_be_bytes());
    out[22..24].copy_from_slice(&dst_port.to_be_bytes());
    out[24..26].copy_from_slice(&(ulen as u16).to_be_bytes());
    out[26..28].copy_from_slice(&[0, 0]);
    out[28..tlen].copy_from_slice(payload);

    let uc = udp_ipv4_checksum(src_ip, dst_ip, &out[20..tlen]);
    out[26..28].copy_from_slice(&uc.to_be_bytes());
    true
}

fn send_raw_ipv4(tx_sock: &OwnedFd, dst_ip: Ipv4Addr, pkt: &[u8]) -> Result<(), Errno> {
    let dst_addr = libc::sockaddr_in {
        sin_family: libc::AF_INET as u16,
        sin_port: 0,
        sin_addr: libc::in_addr {
            s_addr: u32::from_ne_bytes(dst_ip.octets()),
        },
        sin_zero: [0; 8],
    };
    let rc = unsafe {
        libc::sendto(
            tx_sock.as_raw_fd(),
            pkt.as_ptr().cast(),
            pkt.len(),
            0,
            (&dst_addr as *const libc::sockaddr_in).cast::<libc::sockaddr>(),
            mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(Errno::last());
    }
    Ok(())
}

fn format_counters(slots: &[SlotEndpoint], stats: &[SlotStats; NUM_SLOTS]) -> String {
    let active_slots: Vec<u8> = slots.iter().map(|s| s.slot).collect();
    format_counters_for_slots(&active_slots, stats)
}

fn format_status(active: usize) -> String {
    format!("STATUS=active ({active}/{NUM_SLOTS} slots)")
}

/// NOTIFY_SOCKET uzerinden systemd bildirimi gonderir (abstract '@' ve '/...' yolu destekli).
fn sd_notify(msg: &str) {
    let Some(sock_os) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let bytes = sock_os.as_bytes();
    if bytes.is_empty() {
        return;
    }

    let mut addr: libc::sockaddr_un = unsafe { mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as u16;
    let max_path = addr.sun_path.len();

    let addr_len = if bytes[0] == b'@' {
        if bytes.len() > max_path || bytes.len() < 2 {
            eprintln!("[split-lan-relay] Uyari: gecersiz abstract NOTIFY_SOCKET uzunlugu");
            return;
        }
        addr.sun_path[0] = 0;
        for (i, &b) in bytes[1..].iter().enumerate() {
            addr.sun_path[i + 1] = b as libc::c_char;
        }
        (offset_of!(libc::sockaddr_un, sun_path) + bytes.len()) as libc::socklen_t
    } else if bytes[0] == b'/' {
        if bytes.len() >= max_path {
            eprintln!("[split-lan-relay] Uyari: gecersiz NOTIFY_SOCKET yolu");
            return;
        }
        for (i, &b) in bytes.iter().enumerate() {
            addr.sun_path[i] = b as libc::c_char;
        }
        addr.sun_path[bytes.len()] = 0;
        (offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t
    } else {
        eprintln!("[split-lan-relay] Uyari: bilinmeyen NOTIFY_SOCKET oneki");
        return;
    };

    let raw_fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    if raw_fd < 0 {
        eprintln!(
            "[split-lan-relay] Uyari: NOTIFY_SOCKET acilamadi: {}",
            io::Error::last_os_error()
        );
        return;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let payload = msg.as_bytes();
    let rc = unsafe {
        libc::sendto(
            fd.as_raw_fd(),
            payload.as_ptr().cast(),
            payload.len(),
            0,
            (&addr as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
            addr_len,
        )
    };
    if rc < 0 {
        eprintln!(
            "[split-lan-relay] Uyari: sd_notify({msg}) basarisiz: {}",
            io::Error::last_os_error()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_be_u8(pkt: &[u8], off: usize) -> Option<u32> {
        pkt.get(off).map(|&b| u32::from(b))
    }

    fn load_be_u16(pkt: &[u8], off: usize) -> Option<u32> {
        let s = pkt.get(off..off + 2)?;
        Some(u32::from(u16::from_be_bytes([s[0], s[1]])))
    }

    fn load_be_u32(pkt: &[u8], off: usize) -> Option<u32> {
        let s = pkt.get(off..off + 4)?;
        Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn eval_cbpf(filter: &[libc::sock_filter], pkt: &[u8]) -> u32 {
        let mut a = 0u32;
        let mut x = 0u32;
        let mut pc = 0usize;
        while let Some(insn) = filter.get(pc) {
            let code = u32::from(insn.code);
            let k = insn.k;
            if code == (libc::BPF_LD | libc::BPF_H | libc::BPF_ABS) {
                let Some(v) = load_be_u16(pkt, k as usize) else {
                    return 0;
                };
                a = v;
                pc += 1;
            } else if code == (libc::BPF_LD | libc::BPF_B | libc::BPF_ABS) {
                let Some(v) = load_be_u8(pkt, k as usize) else {
                    return 0;
                };
                a = v;
                pc += 1;
            } else if code == (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) {
                let Some(v) = load_be_u32(pkt, k as usize) else {
                    return 0;
                };
                a = v;
                pc += 1;
            } else if code == (libc::BPF_LDX | libc::BPF_B | libc::BPF_MSH) {
                let Some(v) = load_be_u8(pkt, k as usize) else {
                    return 0;
                };
                x = 4 * (v & 0x0f);
                pc += 1;
            } else if code == (libc::BPF_LD | libc::BPF_H | libc::BPF_IND) {
                let Some(v) = load_be_u16(pkt, (x + k) as usize) else {
                    return 0;
                };
                a = v;
                pc += 1;
            } else if code == (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) {
                pc += 1 + usize::from(if a == k { insn.jt } else { insn.jf });
            } else if code == (libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K) {
                pc += 1 + usize::from(if a >= k { insn.jt } else { insn.jf });
            } else if code == (libc::BPF_JMP | libc::BPF_JGT | libc::BPF_K) {
                pc += 1 + usize::from(if a > k { insn.jt } else { insn.jf });
            } else if code == (libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K) {
                pc += 1 + usize::from(if (a & k) != 0 { insn.jt } else { insn.jf });
            } else if code == (libc::BPF_RET | libc::BPF_K) {
                return k;
            } else {
                panic!("beklenmeyen BPF opcode: {code:#x}");
            }
        }
        0
    }

    #[allow(clippy::too_many_arguments)]
    fn make_eth_ipv4_udp(
        eth_type: u16,
        ihl_words: u8,
        flags_frag: u16,
        proto: u8,
        src: Ipv4Addr,
        dst: Ipv4Addr,
        sport: u16,
        dport: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let ihl = (ihl_words as usize) * 4;
        let udp_len = 8 + payload.len();
        let tot_len = ihl + udp_len;
        let mut frame = vec![0u8; 14 + tot_len];
        frame[12..14].copy_from_slice(&eth_type.to_be_bytes());
        frame[14] = 0x40 | (ihl_words & 0x0f);
        frame[16..18].copy_from_slice(&(tot_len as u16).to_be_bytes());
        frame[20..22].copy_from_slice(&flags_frag.to_be_bytes());
        frame[23] = proto;
        frame[26..30].copy_from_slice(&src.octets());
        frame[30..34].copy_from_slice(&dst.octets());
        let udp_off = 14 + ihl;
        frame[udp_off..udp_off + 2].copy_from_slice(&sport.to_be_bytes());
        frame[udp_off + 2..udp_off + 4].copy_from_slice(&dport.to_be_bytes());
        frame[udp_off + 4..udp_off + 6].copy_from_slice(&(udp_len as u16).to_be_bytes());
        frame[udp_off + 8..udp_off + 8 + payload.len()].copy_from_slice(payload);
        frame
    }

    #[test]
    fn bpf_filter_matches_python_exactly() {
        let f = build_bpf_filter();
        let expected: [(u16, u8, u8, u32); 17] = [
            (0x28, 0, 0, 12),
            (0x15, 0, 14, 0x0800),
            (0x30, 0, 0, 23),
            (0x15, 0, 12, 17),
            (0x28, 0, 0, 20),
            (0x45, 10, 0, 0x3fff),
            (0x20, 0, 0, 30),
            (0x15, 7, 0, 0x7fff_ffff),
            (0x35, 0, 1, 0x7f00_000b),
            (0x25, 6, 5, 0x7f00_000e),
            (0x15, 0, 5, 0x7f00_0001),
            (0xb1, 0, 0, 14),
            (0x48, 0, 0, 16),
            (0x35, 0, 2, 47584),
            (0x25, 1, 0, 47599),
            (0x06, 0, 0, 0x0004_0000),
            (0x06, 0, 0, 0),
        ];
        for (i, (c, jt, jf, k)) in expected.into_iter().enumerate() {
            assert_eq!((f[i].code, f[i].jt, f[i].jf, f[i].k), (c, jt, jf, k), "pc={i}");
        }

        let accept = |pkt: &[u8]| eval_cbpf(&f, pkt) > 0;
        let lo = LOOPBACK_IP;

        assert!(accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, EOS_BROADCAST_IP, 50000, 50001, b"x")));
        for p in 11..=14 {
            assert!(accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, Ipv4Addr::new(127, 0, 0, p), 1, 2, b"x")));
        }
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, Ipv4Addr::new(127, 0, 0, 10), 1, 2, b"x")));
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, Ipv4Addr::new(127, 0, 0, 15), 1, 2, b"x")));
        assert!(accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, lo, 47584, 47584, b"gb")));
        assert!(accept(&make_eth_ipv4_udp(0x0800, 6, 0, 17, lo, lo, 47584, 47599, b"gb")));
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, lo, 47583, 47583, b"gb")));
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, lo, 47600, 47600, b"gb")));
        assert!(!accept(&make_eth_ipv4_udp(0x86dd, 5, 0, 17, lo, EOS_BROADCAST_IP, 1, 2, b"x")));
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0, 6, lo, EOS_BROADCAST_IP, 1, 2, b"x")));
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0x2000, 17, lo, EOS_BROADCAST_IP, 1, 2, b"x")));
        assert!(!accept(&make_eth_ipv4_udp(0x0800, 5, 0x0001, 17, lo, EOS_BROADCAST_IP, 1, 2, b"x")));
    }

    #[test]
    fn eos_candidate_rewrite_matches_python_regex() {
        let mut out = Vec::new();
        let raw = b"v=0\r\na=candidate:1 1 udp 2130706431 127.0.0.1 51234 typ host\r\nother=127.0.0.1 9999 \r\na=candidate:2 1 udp 1 127.0.0.12 51235 typ host\r\na=candidate:3 1 udp 1 127.0.0.100 51236 typ host\r\n";
        assert!(rewrite_eos_candidates(raw, 2, &mut out));
        let expected = b"v=0\r\na=candidate:1 1 udp 2130706431 127.0.0.12 51234 typ host\r\nother=127.0.0.1 9999 \r\na=candidate:2 1 udp 1 127.0.0.12 51235 typ host\r\na=candidate:3 1 udp 1 127.0.0.100 51236 typ host\r\n";
        assert_eq!(out, expected);

        let escaped = b"\"a=candidate:1 1 udp 1\\127.0.0.1 40000 \"";
        assert!(!rewrite_eos_candidates(escaped, 3, &mut out));

        let no_port = b"a=candidate:1 1 udp 1 127.0.0.1 typ host";
        assert!(!rewrite_eos_candidates(no_port, 3, &mut out));
    }

    #[test]
    fn classify_goldberg_broadcast_and_guards() {
        let lo = LOOPBACK_IP;
        // Python paritesi: 127.0.0.1 -> 127.255.255.255:47584 Goldberg olarak siniflandirilir
        let gb_bc = make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, EOS_BROADCAST_IP, 47584, 47584, b"g");
        assert_eq!(classify_and_parse(&gb_bc, 1).unwrap().kind, PacketKind::Goldberg);

        // src != 127.0.0.1 ise 47584 broadcast EOS broadcast olarak kalir
        let non_lo_src = make_eth_ipv4_udp(
            0x0800,
            5,
            0,
            17,
            Ipv4Addr::new(10, 200, 1, 1),
            EOS_BROADCAST_IP,
            47584,
            47584,
            b"e",
        );
        assert_eq!(
            classify_and_parse(&non_lo_src, 1).unwrap().kind,
            PacketKind::EosBroadcast
        );

        let dns = make_eth_ipv4_udp(0x0800, 5, 0, 17, lo, EOS_BROADCAST_IP, 55555, 53, b"q");
        assert!(classify_and_parse(&dns, 1).is_none());

        let echo = make_eth_ipv4_udp(
            0x0800,
            5,
            0,
            17,
            Ipv4Addr::new(127, 0, 0, 11),
            EOS_BROADCAST_IP,
            55555,
            55556,
            b"q",
        );
        assert!(classify_and_parse(&echo, 1).is_none());

        let peer = make_eth_ipv4_udp(
            0x0800,
            5,
            0,
            17,
            lo,
            Ipv4Addr::new(127, 0, 0, 12),
            55555,
            55556,
            b"q",
        );
        assert_eq!(classify_and_parse(&peer, 1).unwrap().kind, PacketKind::EosPeer(2));
    }

    #[test]
    fn checksum_and_packet_builder() {
        let mut out = Vec::new();
        let src = Ipv4Addr::new(10, 200, 1, 1);
        let dst = Ipv4Addr::new(10, 200, 1, 2);
        assert!(build_ipv4_udp_packet(42, src, dst, 47584, 47584, b"hello", &mut out));
        assert_eq!(out.len(), 20 + 8 + 5);
        assert_eq!(u16::from_be_bytes([out[4], out[5]]), 42);
        assert_eq!(ipv4_header_checksum(&out[..20]), 0);
        assert_ne!(u16::from_be_bytes([out[26], out[27]]), 0);
    }

    #[test]
    fn counter_log_format_matches_python_pipe_separator() {
        let stats = [
            SlotStats {
                rx: 10,
                eos_bc: 4,
                eos_p: 3,
                gb: 2,
                err: 1,
            },
            SlotStats::default(),
            SlotStats::default(),
            SlotStats::default(),
        ];
        let mut parts = Vec::new();
        for (idx, st) in stats.iter().take(2).enumerate() {
            parts.push(format!(
                "p{}:rx={},eos_bc={},eos_p={},gb={},err={}",
                idx + 1,
                st.rx,
                st.eos_bc,
                st.eos_p,
                st.gb,
                st.err
            ));
        }
        let line = format!("[split-lan-relay] Sayaclar: {}", parts.join(" | "));
        assert_eq!(
            line,
            "[split-lan-relay] Sayaclar: p1:rx=10,eos_bc=4,eos_p=3,gb=2,err=1 | p2:rx=0,eos_bc=0,eos_p=0,gb=0,err=0"
        );
    }

    #[test]
    fn status_format_reports_active_slots() {
        assert_eq!(format_status(4), "STATUS=active (4/4 slots)");
        assert_eq!(format_status(2), "STATUS=active (2/4 slots)");
        assert_eq!(format_status(0), "STATUS=active (0/4 slots)");
    }

    #[test]
    fn status_socket_round_trips_json_counters() {
        use std::io::Read;
        use std::os::unix::net::UnixStream;

        let dir = std::env::temp_dir().join(format!("split-relay-sock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sock = dir.join("status.sock");

        let listener = open_status_listener(&sock).expect("listen");
        let mut stats = [SlotStats::default(); NUM_SLOTS];
        stats[0].rx = 12;
        stats[0].gb = 5;
        stats[1].eos_p = 3;

        let client = UnixStream::connect(&sock).expect("connect");
        serve_status_clients_for_slots(&listener, &[1, 2], &stats);

        let mut raw = String::new();
        let mut client = client;
        client.set_read_timeout(Some(Duration::from_secs(1))).expect("timeout");
        client.read_to_string(&mut raw).expect("read");
        let v: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert_eq!(v["slots"]["1"]["rx"], 12);
        assert_eq!(v["slots"]["1"]["gb"], 5);
        assert_eq!(v["slots"]["2"]["eos_p"], 3);
        assert!(v["counters"]
            .as_str()
            .unwrap()
            .contains("p1:rx=12,eos_bc=0,eos_p=0,gb=5,err=0"));

        let _ = std::fs::remove_file(&sock);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn classify_and_parse_never_panics_or_self_routes(
            frame in prop::collection::vec(any::<u8>(), 0..256),
            rx_slot in 1u8..=4,
        ) {
            if let Some(pkt) = classify_and_parse(&frame, rx_slot) {
                prop_assert!(pkt.payload.len() <= frame.len());
                prop_assert_ne!(pkt.kind, PacketKind::EosPeer(rx_slot));
            }
        }

        #[test]
        fn rewrite_eos_candidates_preserves_untouched_and_grows_on_change(
            payload in prop::collection::vec(any::<u8>(), 0..256),
            src_slot in 1u8..=4,
        ) {
            let mut out = vec![0xAAu8];
            let changed = rewrite_eos_candidates(&payload, src_slot, &mut out);
            if !changed {
                prop_assert_eq!(out, vec![0xAAu8]);
            } else {
                prop_assert!(out.len() > payload.len());
            }
        }

        #[test]
        fn eos_broadcast_packet_round_trips_through_builder_and_parser(
            id in any::<u16>(),
            sport in 1024u16..=65535,
            dport in 1024u16..47584,
            payload in prop::collection::vec(any::<u8>(), 0..1400),
        ) {
            prop_assume!(!NOISE_PORTS.contains(&dport));
            let mut pkt = Vec::new();
            prop_assert!(build_ipv4_udp_packet(
                id,
                LOOPBACK_IP,
                EOS_BROADCAST_IP,
                sport,
                dport,
                &payload,
                &mut pkt,
            ));
            prop_assert_eq!(ipv4_header_checksum(&pkt[..IPV4_HDR_LEN]), 0);
            prop_assert_ne!(u16::from_be_bytes([pkt[26], pkt[27]]), 0);

            let mut frame = Vec::with_capacity(ETH_HDR_LEN + pkt.len());
            frame.extend_from_slice(&[0u8; 12]);
            frame.extend_from_slice(&0x0800u16.to_be_bytes());
            frame.extend_from_slice(&pkt);

            let parsed = classify_and_parse(&frame, 1).expect("valid EOS broadcast frame");
            prop_assert_eq!(parsed.kind, PacketKind::EosBroadcast);
            prop_assert_eq!(parsed.src_port, sport);
            prop_assert_eq!(parsed.dst_port, dport);
            prop_assert_eq!(parsed.payload, payload.as_slice());
        }
    }
}
