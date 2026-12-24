//! Length-prefixed JSON RPC over `AF_UNIX` `socketpair` + `SCM_RIGHTS` FD passing.
//!
//! Uses `socketpair(..., AddressFamily::UNIX, SocketType::STREAM, SocketFlags::CLOEXEC, None)`
//! (no `NetlinkRoute` protocol hack), enforces bounded message sizes and `SO_RCVTIMEO`/
//! `SO_SNDTIMEO = 2000ms`, and rejects duplicate JSON keys.

use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::io::Errno;
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, SocketFlags, SocketType, recvmsg, sendmsg, socketpair,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::time::Duration;

pub const MAX_RPC_MESSAGE_BYTES: usize = 64 * 1024;
pub const MAX_SCM_FDS: usize = 16;
pub const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_millis(2000);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MountOverlayType {
    Temp,
    Host(PathBuf),
    Container(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MountSpec {
    Bind {
        src: PathBuf,
        dst: PathBuf,
        read_only: bool,
    },
    DevBind {
        src: PathBuf,
        dst: PathBuf,
    },
    Tmpfs {
        dst: PathBuf,
        mode: u32,
    },
    Dir {
        dst: PathBuf,
        mode: u32,
    },
    Overlay {
        lowers: Vec<PathBuf>,
        overlay_type: MountOverlayType,
        dst: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcMessage {
    Started {
        pid: u32,
        stdin_fd: Option<usize>,
        stdout_fd: Option<usize>,
        stderr_fd: Option<usize>,
        userns_fd: usize,
    },
    LaunchFailed {
        code: i32,
        message: String,
    },
    ApplyMount(MountSpec),
    MountAck {
        ok: bool,
        error: Option<String>,
    },
    BindDevice {
        dev_path: PathBuf,
    },
    UnbindDevice {
        dev_path: PathBuf,
    },
    Shutdown {
        grace_ms: u64,
    },
    Ping,
    Pong,
}

#[derive(Debug, thiserror::Error)]
pub enum RpcError {
    #[error("I/O error on namespace RPC socket: {0}")]
    Io(#[from] io::Error),
    #[error("RPC timed out waiting for peer")]
    Timeout,
    #[error("RPC connection closed by peer")]
    Eof,
    #[error("RPC message exceeds limit ({len} > {MAX_RPC_MESSAGE_BYTES})")]
    MessageTooLarge { len: usize },
    #[error("RPC attachment count exceeds limit ({count} > {MAX_SCM_FDS})")]
    TooManyFds { count: usize },
    #[error("Malformed RPC JSON frame: {0}")]
    Json(String),
    #[error("Duplicate JSON key rejected in RPC frame: {0}")]
    DuplicateJsonKey(String),
    #[error("Missing attached SCM_RIGHTS file descriptor at index {0}")]
    MissingFd(usize),
}

#[derive(Debug)]
pub struct RpcSocket {
    fd: OwnedFd,
}

impl RpcSocket {
    pub fn pair() -> Result<(Self, Self), RpcError> {
        let (a, b) = socketpair(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC,
            None,
        )
        .map_err(io::Error::from)?;
        let sa = Self::from_owned_fd(a)?;
        let sb = Self::from_owned_fd(b)?;
        Ok((sa, sb))
    }

    pub fn from_owned_fd(fd: OwnedFd) -> Result<Self, RpcError> {
        set_socket_timeout(&fd, Timeout::Recv, Some(DEFAULT_RPC_TIMEOUT))
            .map_err(io::Error::from)?;
        set_socket_timeout(&fd, Timeout::Send, Some(DEFAULT_RPC_TIMEOUT))
            .map_err(io::Error::from)?;
        Ok(Self { fd })
    }

    #[must_use]
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    pub fn into_owned_fd(self) -> OwnedFd {
        self.fd
    }

    pub fn send(&self, msg: &RpcMessage, fds: &[BorrowedFd<'_>]) -> Result<(), RpcError> {
        if fds.len() > MAX_SCM_FDS {
            return Err(RpcError::TooManyFds { count: fds.len() });
        }
        let payload = serde_json::to_vec(msg).map_err(|e| RpcError::Json(e.to_string()))?;
        if payload.len() > MAX_RPC_MESSAGE_BYTES {
            return Err(RpcError::MessageTooLarge { len: payload.len() });
        }
        let len_be = u32::try_from(payload.len())
            .map_err(|_| RpcError::MessageTooLarge { len: payload.len() })?
            .to_be_bytes();

        let mut frame = Vec::with_capacity(4 + payload.len());
        frame.extend_from_slice(&len_be);
        frame.extend_from_slice(&payload);

        let mut cmsg_space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(MAX_SCM_FDS))];
        let mut ancillary = SendAncillaryBuffer::new(&mut cmsg_space);
        if !fds.is_empty() && !ancillary.push(SendAncillaryMessage::ScmRights(fds)) {
            return Err(RpcError::TooManyFds { count: fds.len() });
        }

        let mut offset = 0usize;
        let mut send_ancillary = !fds.is_empty();
        while offset < frame.len() {
            let iov = [IoSlice::new(&frame[offset..])];
            let res = if send_ancillary {
                sendmsg(&self.fd, &iov, &mut ancillary, SendFlags::NOSIGNAL)
            } else {
                let mut empty_space = [];
                let mut empty_anc = SendAncillaryBuffer::new(&mut empty_space);
                sendmsg(&self.fd, &iov, &mut empty_anc, SendFlags::NOSIGNAL)
            };
            match res {
                Ok(0) => return Err(RpcError::Eof),
                Ok(n) => {
                    send_ancillary = false;
                    offset += n;
                }
                Err(Errno::INTR) => continue,
                Err(Errno::AGAIN) => return Err(RpcError::Timeout),
                Err(e) => return Err(RpcError::Io(io::Error::from(e))),
            }
        }
        Ok(())
    }

    pub fn recv(&self) -> Result<(RpcMessage, Vec<OwnedFd>), RpcError> {
        let mut hdr = [0u8; 4];
        let mut fds = Vec::new();
        self.read_exact_with_cmsg(&mut hdr, &mut fds)?;
        let len = u32::from_be_bytes(hdr) as usize;
        if len == 0 {
            return Err(RpcError::Json("empty RPC frame".to_owned()));
        }
        if len > MAX_RPC_MESSAGE_BYTES {
            return Err(RpcError::MessageTooLarge { len });
        }
        let mut body = vec![0u8; len];
        self.read_exact_with_cmsg(&mut body, &mut fds)?;
        let msg = decode_rpc_json(&body)?;
        Ok((msg, fds))
    }

    fn read_exact_with_cmsg(
        &self,
        dst: &mut [u8],
        out_fds: &mut Vec<OwnedFd>,
    ) -> Result<(), RpcError> {
        let mut offset = 0usize;
        while offset < dst.len() {
            let mut cmsg_space =
                [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(MAX_SCM_FDS))];
            let mut ancillary = RecvAncillaryBuffer::new(&mut cmsg_space);
            let mut iov = [IoSliceMut::new(&mut dst[offset..])];
            match recvmsg(
                &self.fd,
                &mut iov,
                &mut ancillary,
                RecvFlags::CMSG_CLOEXEC,
            ) {
                Ok(res) => {
                    if res.flags.contains(rustix::net::ReturnFlags::CTRUNC) {
                        return Err(RpcError::TooManyFds {
                            count: MAX_SCM_FDS + 1,
                        });
                    }
                    for msg in ancillary.drain() {
                        if let RecvAncillaryMessage::ScmRights(iter) = msg {
                            for fd in iter {
                                if out_fds.len() >= MAX_SCM_FDS {
                                    return Err(RpcError::TooManyFds {
                                        count: out_fds.len() + 1,
                                    });
                                }
                                out_fds.push(fd);
                            }
                        }
                    }
                    if res.bytes == 0 {
                        return Err(RpcError::Eof);
                    }
                    offset += res.bytes;
                }
                Err(Errno::INTR) => continue,
                Err(Errno::AGAIN) => return Err(RpcError::Timeout),
                Err(e) => return Err(RpcError::Io(io::Error::from(e))),
            }
        }
        Ok(())
    }
}

pub fn decode_rpc_json(raw: &[u8]) -> Result<RpcMessage, RpcError> {
    if raw.len() > MAX_RPC_MESSAGE_BYTES {
        return Err(RpcError::MessageTooLarge { len: raw.len() });
    }
    let s = std::str::from_utf8(raw).map_err(|e| RpcError::Json(e.to_string()))?;
    reject_duplicate_json_keys(s)?;
    serde_json::from_str::<RpcMessage>(s).map_err(|e| RpcError::Json(e.to_string()))
}

struct NoDupValue;

impl<'de> serde::de::Deserialize<'de> for NoDupValue {
    fn deserialize<D: serde::de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NoDupVisitor;
        impl<'de> serde::de::Visitor<'de> for NoDupVisitor {
            type Value = NoDupValue;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any valid JSON value without duplicate object keys")
            }

            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_string<E>(self, _: String) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(NoDupValue)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<NoDupValue>()?.is_some() {}
                Ok(NoDupValue)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut seen = HashSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom(format!("DUPKEY:{key}")));
                    }
                    let _ = map.next_value::<NoDupValue>()?;
                }
                Ok(NoDupValue)
            }
        }
        deserializer.deserialize_any(NoDupVisitor)
    }
}

fn reject_duplicate_json_keys(raw: &str) -> Result<(), RpcError> {
    match serde_json::from_str::<NoDupValue>(raw) {
        Ok(_) => Ok(()),
        Err(e) => {
            let msg = e.to_string();
            if let Some(rest) = msg.strip_prefix("DUPKEY:") {
                let key = rest.split(" at line ").next().unwrap_or(rest).to_owned();
                Err(RpcError::DuplicateJsonKey(key))
            } else {
                Err(RpcError::Json(msg))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_socket_round_trips_messages_and_scm_rights_fds() {
        let (tx, rx) = RpcSocket::pair().expect("socketpair");
        let (rfd, wfd) = nix::unistd::pipe2(nix::fcntl::OFlag::O_CLOEXEC).expect("pipe2");
        let msg = RpcMessage::Started {
            pid: 1234,
            stdin_fd: None,
            stdout_fd: Some(0),
            stderr_fd: None,
            userns_fd: 0,
        };
        tx.send(&msg, &[rfd.as_fd()]).expect("send");
        drop(rfd);
        drop(wfd);

        let (got, fds) = rx.recv().expect("recv");
        assert_eq!(got, msg);
        assert_eq!(fds.len(), 1);
    }

    #[test]
    fn rpc_rejects_oversize_frames_and_duplicate_json_keys() {
        let big = vec![b'{'; MAX_RPC_MESSAGE_BYTES + 1];
        assert!(matches!(
            decode_rpc_json(&big),
            Err(RpcError::MessageTooLarge { .. })
        ));

        let dup = br#"{"Shutdown":{"grace_ms":100,"grace_ms":200}}"#;
        assert!(matches!(
            decode_rpc_json(dup),
            Err(RpcError::DuplicateJsonKey(ref k)) if k == "grace_ms"
        ));

        let dup_unicode = br#"{"Shutdown":{"grace_ms":100,"\u0067race_ms":200}}"#;
        assert!(matches!(
            decode_rpc_json(dup_unicode),
            Err(RpcError::DuplicateJsonKey(ref k)) if k == "grace_ms"
        ));
    }
}
