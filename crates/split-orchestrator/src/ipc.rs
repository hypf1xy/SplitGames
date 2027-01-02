// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `single-copy-mod` IPC contract (Section 6.8): a `0600` Unix domain socket
//! at `$XDG_RUNTIME_DIR/splitgames/<session_id>.sock` carrying UTF-8 NDJSON
//! lines of at most 64 KiB. Host -> mod messages are `assign_seat`, `reflow`
//! and `shutdown`; mod -> host messages are `hello` and `seat_state`.
//! No real mod or game is launched here: the transport is injectable so tests
//! can drive it with fakes or a real socket in a temp directory.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::OrchestratorError;

/// IPC protocol version (`v` field on every message).
pub const IPC_PROTOCOL_VERSION: u16 = 1;

/// Maximum bytes per NDJSON line (Section 6.8).
pub const MAX_LINE_BYTES: usize = 64 * 1024;

/// Maximum session id length.
pub const MAX_SESSION_ID_LEN: usize = 128;

/// Upper bound for `shutdown.timeout_ms` (mirrors the ready-timeout ceiling).
pub const SHUTDOWN_TIMEOUT_MAX_MS: u64 = 180_000;

/// Seat numbers are `1..=16` (recipe `max_players` ceiling).
pub const MAX_SEATS: u8 = 16;

fn err_invalid(msg: impl Into<String>) -> OrchestratorError {
    OrchestratorError::InvalidConfig(msg.into())
}

/// Rejects session ids that could escape `$XDG_RUNTIME_DIR/splitgames/`
/// (path traversal, separators, leading dot/dash).
pub fn validate_session_id(id: &str) -> Result<(), OrchestratorError> {
    if id.is_empty() || id.len() > MAX_SESSION_ID_LEN {
        return Err(err_invalid("mod-ipc: session_id must be 1..=128 bytes"));
    }
    if id.starts_with('.') || id.starts_with('-') || id.contains("..") {
        return Err(err_invalid("mod-ipc: session_id contains forbidden '..' or leading '.'/'-'"));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(err_invalid(
            "mod-ipc: session_id may only contain ASCII alphanumerics, '-', '_' and '.'",
        ));
    }
    Ok(())
}

/// `$XDG_RUNTIME_DIR/splitgames/<session_id>.sock` under `runtime_dir`.
pub fn socket_path_in(runtime_dir: &Path, session_id: &str) -> Result<PathBuf, OrchestratorError> {
    validate_session_id(session_id)?;
    Ok(runtime_dir
        .join("splitgames")
        .join(format!("{session_id}.sock")))
}

/// Socket path from `$XDG_RUNTIME_DIR` (fail-closed when unset).
pub fn socket_path_from_env(session_id: &str) -> Result<PathBuf, OrchestratorError> {
    let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return Err(err_invalid("mod-ipc: XDG_RUNTIME_DIR is not set"));
    };
    socket_path_in(Path::new(&runtime_dir), session_id)
}

/// Display region assigned to a seat (host -> mod `assign_seat` / `reflow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// One seat's region in a `reflow` grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatRegion {
    pub seat: u8,
    pub region: HudRegion,
}

/// Lifecycle states reported by the mod (`seat_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeatStateKind {
    Booting,
    Active,
    Error,
}

/// One IPC message (Section 6.8). The `type` tag is the discriminator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModIpcMessage {
    Hello {
        v: u16,
        mod_id: String,
        mod_version: String,
        max_seats: u8,
    },
    AssignSeat {
        v: u16,
        seat: u8,
        profile_id: String,
        display_name: String,
        input_backend: String,
        hud_region: HudRegion,
    },
    SeatState {
        v: u16,
        seat: u8,
        state: SeatStateKind,
    },
    Reflow {
        v: u16,
        regions: Vec<SeatRegion>,
    },
    Shutdown {
        v: u16,
        reason: String,
        timeout_ms: u64,
    },
}

fn check_version(v: u16) -> Result<(), OrchestratorError> {
    if v != IPC_PROTOCOL_VERSION {
        return Err(err_invalid(format!(
            "mod-ipc: unsupported protocol version {v} (expected {IPC_PROTOCOL_VERSION})"
        )));
    }
    Ok(())
}

fn check_seat(seat: u8) -> Result<(), OrchestratorError> {
    if !(1..=MAX_SEATS).contains(&seat) {
        return Err(err_invalid(format!(
            "mod-ipc: seat {seat} outside 1..={MAX_SEATS}"
        )));
    }
    Ok(())
}

fn check_region(region: &HudRegion) -> Result<(), OrchestratorError> {
    if region.width == 0 || region.height == 0 {
        return Err(err_invalid("mod-ipc: hud_region width/height must be > 0"));
    }
    Ok(())
}

fn check_non_empty(field: &str, value: &str) -> Result<(), OrchestratorError> {
    if value.is_empty() {
        return Err(err_invalid(format!("mod-ipc: {field} must not be empty")));
    }
    Ok(())
}

impl ModIpcMessage {
    /// Validates version, seat ranges, non-empty identifiers and region sizes.
    pub fn validate(&self) -> Result<(), OrchestratorError> {
        match self {
            Self::Hello {
                v,
                mod_id,
                mod_version,
                max_seats,
            } => {
                check_version(*v)?;
                check_non_empty("mod_id", mod_id)?;
                check_non_empty("mod_version", mod_version)?;
                if !(1..=MAX_SEATS).contains(max_seats) {
                    return Err(err_invalid(format!(
                        "mod-ipc: max_seats {max_seats} outside 1..={MAX_SEATS}"
                    )));
                }
            }
            Self::AssignSeat {
                v,
                seat,
                profile_id,
                display_name,
                input_backend,
                hud_region,
            } => {
                check_version(*v)?;
                check_seat(*seat)?;
                check_non_empty("profile_id", profile_id)?;
                check_non_empty("display_name", display_name)?;
                check_non_empty("input_backend", input_backend)?;
                check_region(hud_region)?;
            }
            Self::SeatState { v, seat, .. } => {
                check_version(*v)?;
                check_seat(*seat)?;
            }
            Self::Reflow { v, regions } => {
                check_version(*v)?;
                if regions.is_empty() {
                    return Err(err_invalid("mod-ipc: reflow regions must not be empty"));
                }
                let mut seen = Vec::new();
                for r in regions {
                    check_seat(r.seat)?;
                    check_region(&r.region)?;
                    if seen.contains(&r.seat) {
                        return Err(err_invalid(format!(
                            "mod-ipc: duplicate seat {} in reflow",
                            r.seat
                        )));
                    }
                    seen.push(r.seat);
                }
            }
            Self::Shutdown {
                v,
                reason,
                timeout_ms,
            } => {
                check_version(*v)?;
                check_non_empty("reason", reason)?;
                if *timeout_ms > SHUTDOWN_TIMEOUT_MAX_MS {
                    return Err(err_invalid(format!(
                        "mod-ipc: shutdown timeout_ms {timeout_ms} exceeds {SHUTDOWN_TIMEOUT_MAX_MS}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Serializes to one NDJSON line (with trailing `\n`), enforcing the
    /// 64 KiB line ceiling.
    pub fn encode_line(&self) -> Result<String, OrchestratorError> {
        self.validate()?;
        let bytes = serde_json::to_string(self)
            .map_err(|e| err_invalid(format!("mod-ipc: encode failed: {e}")))?;
        if bytes.len() + 1 > MAX_LINE_BYTES {
            return Err(err_invalid("mod-ipc: message exceeds 64 KiB line limit"));
        }
        Ok(format!("{bytes}\n"))
    }

    /// Parses one NDJSON line (trailing `\n`/`\r` tolerated).
    pub fn decode_line(line: &str) -> Result<Self, OrchestratorError> {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        // Same accounting as encode_line: payload + trailing `\n` must fit.
        if trimmed.len() + 1 > MAX_LINE_BYTES {
            return Err(err_invalid("mod-ipc: line exceeds 64 KiB limit"));
        }
        let msg: Self = serde_json::from_str(trimmed)
            .map_err(|e| err_invalid(format!("mod-ipc: invalid NDJSON: {e}")))?;
        msg.validate()?;
        Ok(msg)
    }
}

/// Injectable message transport (host side). Implementations may be real
/// Unix sockets or recording test doubles.
pub trait ModIpcTransport: Send + Sync {
    fn send(&self, msg: &ModIpcMessage) -> Result<(), OrchestratorError>;
    fn recv(&self) -> Result<ModIpcMessage, OrchestratorError>;
}

/// Binds `$XDG_RUNTIME_DIR/splitgames/<session_id>.sock` with mode `0600`
/// under a `0700` parent directory. Fails closed if the socket already
/// exists (stale or hijacked socket is never silently replaced).
pub fn bind_mod_ipc_socket(
    runtime_dir: &Path,
    session_id: &str,
) -> Result<(UnixListener, PathBuf), OrchestratorError> {
    let dir = runtime_dir.join("splitgames");
    std::fs::create_dir_all(&dir)
        .map_err(|e| OrchestratorError::io("mod-ipc: create splitgames dir", e))?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| OrchestratorError::io("mod-ipc: chmod 0700 splitgames dir", e))?;
    let path = socket_path_in(runtime_dir, session_id)?;
    if path.exists() {
        return Err(err_invalid(
            "mod-ipc: socket already exists; refusing to replace it",
        ));
    }
    // Restrict socket creation permissions before bind (no post-bind window).
    // Restore umask on both success and bind error (process-wide state).
    let bind_result = {
        let old_umask = unsafe { libc::umask(0o077) };
        let result = UnixListener::bind(&path);
        unsafe { libc::umask(old_umask) };
        result
    };
    let listener = bind_result.map_err(|e| OrchestratorError::io("mod-ipc: bind socket", e))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| OrchestratorError::io("mod-ipc: chmod 0600 socket", e))?;
    Ok((listener, path))
}

/// Real transport over an accepted Unix stream. Reads one byte at a time so
/// buffered bytes are never lost between `recv` calls.
pub struct StdUnixTransport {
    stream: Mutex<UnixStream>,
}

impl StdUnixTransport {
    pub fn from_stream(stream: UnixStream) -> Result<Self, OrchestratorError> {
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .map_err(|e| OrchestratorError::io("mod-ipc: set_read_timeout", e))?;
        stream
            .set_write_timeout(Some(std::time::Duration::from_secs(5)))
            .map_err(|e| OrchestratorError::io("mod-ipc: set_write_timeout", e))?;
        Ok(Self {
            stream: Mutex::new(stream),
        })
    }

    /// Accepts the next connection on `listener`.
    pub fn accept_one(listener: &UnixListener) -> Result<Self, OrchestratorError> {
        let stream = listener
            .accept()
            .map(|(s, _)| s)
            .map_err(|e| OrchestratorError::io("mod-ipc: accept", e))?;
        Self::from_stream(stream)
    }
}

impl ModIpcTransport for StdUnixTransport {
    fn send(&self, msg: &ModIpcMessage) -> Result<(), OrchestratorError> {
        let line = msg.encode_line()?;
        let mut stream = self.stream.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        stream
            .write_all(line.as_bytes())
            .map_err(|e| OrchestratorError::io("mod-ipc: send", e))?;
        Ok(())
    }

    fn recv(&self) -> Result<ModIpcMessage, OrchestratorError> {
        let mut stream = self.stream.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            let mut buf = [0u8; 1];
            let n = stream
                .read(&mut buf)
                .map_err(|e| OrchestratorError::io("mod-ipc: recv", e))?;
            if n == 0 {
                return Err(err_invalid("mod-ipc: peer closed before newline"));
            }
            if buf[0] == b'\n' {
                break;
            }
            bytes.push(buf[0]);
            if bytes.len() + 1 > MAX_LINE_BYTES {
                return Err(err_invalid("mod-ipc: line exceeds 64 KiB limit"));
            }
        }
        let line = String::from_utf8(bytes)
            .map_err(|_| err_invalid("mod-ipc: line is not UTF-8"))?;
        ModIpcMessage::decode_line(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn assign_seat() -> ModIpcMessage {
        ModIpcMessage::AssignSeat {
            v: IPC_PROTOCOL_VERSION,
            seat: 2,
            profile_id: "seat-2".into(),
            display_name: "P2".into(),
            input_backend: "libei".into(),
            hud_region: HudRegion {
                x: 960,
                y: 0,
                width: 960,
                height: 1080,
            },
        }
    }

    #[test]
    fn all_message_kinds_round_trip() {
        let msgs = vec![
            ModIpcMessage::Hello {
                v: IPC_PROTOCOL_VERSION,
                mod_id: "demo-mod".into(),
                mod_version: "1.0.0".into(),
                max_seats: 4,
            },
            assign_seat(),
            ModIpcMessage::SeatState {
                v: IPC_PROTOCOL_VERSION,
                seat: 1,
                state: SeatStateKind::Active,
            },
            ModIpcMessage::Reflow {
                v: IPC_PROTOCOL_VERSION,
                regions: vec![SeatRegion {
                    seat: 1,
                    region: HudRegion {
                        x: 0,
                        y: 0,
                        width: 960,
                        height: 1080,
                    },
                }],
            },
            ModIpcMessage::Shutdown {
                v: IPC_PROTOCOL_VERSION,
                reason: "session_end".into(),
                timeout_ms: 5000,
            },
        ];
        for msg in &msgs {
            let line = msg.encode_line().unwrap();
            assert!(line.ends_with('\n'));
            assert_eq!(ModIpcMessage::decode_line(&line).unwrap(), *msg);
        }
    }

    #[test]
    fn decode_rejects_wrong_version_unknown_field_and_oversize() {
        assert!(ModIpcMessage::decode_line(r#"{"type":"hello","v":2,"mod_id":"m","mod_version":"1","max_seats":2}"#)
            .is_err());
        assert!(ModIpcMessage::decode_line(r#"{"type":"hello","v":1,"mod_id":"m","mod_version":"1","max_seats":2,"extra":1}"#)
            .is_err());
        let huge = format!(r#"{{"type":"shutdown","v":1,"reason":"{}","timeout_ms":1}}"#, "x".repeat(MAX_LINE_BYTES));
        assert!(ModIpcMessage::decode_line(&huge).is_err());
    }

    #[test]
    fn session_id_traversal_is_rejected() {
        assert!(validate_session_id("sess-01jh9").is_ok());
        assert!(validate_session_id("../escape").is_err());
        assert!(validate_session_id("a/b").is_err());
        assert!(validate_session_id(".hidden").is_err());
        assert!(validate_session_id("").is_err());
        assert!(socket_path_in(Path::new("/run"), "..").is_err());
    }

    #[test]
    fn bind_creates_0600_socket_and_exchanges_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (listener, path) = bind_mod_ipc_socket(dir.path(), "sess-test").unwrap();
        assert_eq!(path, dir.path().join("splitgames").join("sess-test.sock"));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(bind_mod_ipc_socket(dir.path(), "sess-test").is_err());

        let client = UnixStream::connect(&path).unwrap();
        let server = StdUnixTransport::accept_one(&listener).unwrap();
        let client_t = StdUnixTransport::from_stream(client).unwrap();
        client_t
            .send(&ModIpcMessage::Hello {
                v: IPC_PROTOCOL_VERSION,
                mod_id: "demo-mod".into(),
                mod_version: "1.0.0".into(),
                max_seats: 4,
            })
            .unwrap();
        let hello = server.recv().unwrap();
        assert_eq!(
            hello,
            ModIpcMessage::Hello {
                v: IPC_PROTOCOL_VERSION,
                mod_id: "demo-mod".into(),
                mod_version: "1.0.0".into(),
                max_seats: 4,
            }
        );
        server.send(&assign_seat()).unwrap();
        assert_eq!(client_t.recv().unwrap(), assign_seat());
    }
}
