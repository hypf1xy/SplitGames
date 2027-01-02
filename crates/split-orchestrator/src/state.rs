// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::error::OrchestratorError;

/// Top-level DAG lifecycle state defined in Section 6.4 of the Handler Rework spec.
///
/// ```text
/// Planned -> Preflight -> OverlayMount -> AtomicPatch -> StaggeredBoot -> ProbeReady
///         -> SeatBind -> ConnectMesh -> LobbyHostReady -> LobbyJoining -> LobbyVerified
///         -> Active <-> DynamicReflow -> Stopping -> Stopped
///         (ConnectMesh may also go directly to Active; lobby states are
///          sequential: HostReady -> Joining -> Verified -> Active)
///                                          \-> Crashed -> (HotRespawn | RestartPrompt | Failed)
///                                          \-> (any error / SIGINT) -> TeardownRollback (idempotent)
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Planned,
    Preflight,
    OverlayMount,
    AtomicPatch,
    StaggeredBoot,
    ProbeReady,
    SeatBind,
    ConnectMesh,
    LobbyHostReady,
    LobbyJoining,
    LobbyVerified,
    Active,
    DynamicReflow,
    Crashed,
    HotRespawn,
    RestartPrompt,
    Failed,
    Stopping,
    Stopped,
    TeardownRollback,
}

impl SessionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Preflight => "preflight",
            Self::OverlayMount => "overlay_mount",
            Self::AtomicPatch => "atomic_patch",
            Self::StaggeredBoot => "staggered_boot",
            Self::ProbeReady => "probe_ready",
            Self::SeatBind => "seat_bind",
            Self::ConnectMesh => "connect_mesh",
            Self::LobbyHostReady => "lobby_host_ready",
            Self::LobbyJoining => "lobby_joining",
            Self::LobbyVerified => "lobby_verified",
            Self::Active => "active",
            Self::DynamicReflow => "dynamic_reflow",
            Self::Crashed => "crashed",
            Self::HotRespawn => "hot_respawn",
            Self::RestartPrompt => "restart_prompt",
            Self::Failed => "failed",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::TeardownRollback => "teardown_rollback",
        }
    }

    /// Validates whether a transition `self -> next` is legal in the orchestrator DAG.
    /// `TeardownRollback` is reachable from any non-terminal state (idempotent
    /// error/SIGINT path); terminal states (Stopped/Failed/TeardownRollback)
    /// cannot re-enter it.
    pub const fn can_transition_to(self, next: Self) -> bool {
        if matches!(next, Self::TeardownRollback) {
            // Terminal states cannot re-enter teardown.
            return !matches!(self, Self::Stopped | Self::Failed | Self::TeardownRollback);
        }
        matches!(
            (self, next),
            (Self::Planned, Self::Preflight)
                | (Self::Preflight, Self::OverlayMount)
                | (Self::OverlayMount, Self::AtomicPatch)
                | (Self::AtomicPatch, Self::StaggeredBoot)
                | (Self::StaggeredBoot, Self::ProbeReady)
                | (Self::ProbeReady, Self::SeatBind)
                | (Self::SeatBind, Self::ConnectMesh)
                | (Self::ConnectMesh, Self::Active)
                // Optional lobby orchestration (Section 6.4): host-ready ->
                // sequential joins -> peers_discovered verification -> Active.
                | (Self::ConnectMesh, Self::LobbyHostReady)
                | (Self::LobbyHostReady, Self::LobbyJoining)
                | (Self::LobbyHostReady, Self::Failed)
                | (Self::LobbyJoining, Self::LobbyVerified)
                | (Self::LobbyJoining, Self::Failed)
                | (Self::LobbyVerified, Self::Active)
                | (Self::LobbyVerified, Self::Failed)
                | (Self::LobbyHostReady, Self::Crashed)
                | (Self::LobbyJoining, Self::Crashed)
                | (Self::LobbyVerified, Self::Crashed)
                | (Self::LobbyHostReady, Self::Stopping)
                | (Self::LobbyJoining, Self::Stopping)
                | (Self::LobbyVerified, Self::Stopping)
                // DynamicReflow loop
                | (Self::Active, Self::DynamicReflow)
                | (Self::DynamicReflow, Self::Active)
                // Crash recovery branches
                | (Self::StaggeredBoot, Self::Crashed)
                | (Self::ProbeReady, Self::Crashed)
                | (Self::SeatBind, Self::Crashed)
                | (Self::ConnectMesh, Self::Crashed)
                | (Self::Active, Self::Crashed)
                | (Self::DynamicReflow, Self::Crashed)
                | (Self::Crashed, Self::HotRespawn)
                | (Self::Crashed, Self::RestartPrompt)
                | (Self::Crashed, Self::Failed)
                // HotRespawn rejoins readiness/bind/mesh/active pipeline
                // HotRespawn must re-enter via readiness, not skip checks.
                | (Self::HotRespawn, Self::ProbeReady)
                | (Self::HotRespawn, Self::Crashed)
                | (Self::HotRespawn, Self::Failed)
                | (Self::HotRespawn, Self::Stopping)
                | (Self::Crashed, Self::Stopping)
                | (Self::RestartPrompt, Self::HotRespawn)
                | (Self::RestartPrompt, Self::Stopping)
                | (Self::RestartPrompt, Self::Failed)
                // Graceful stop
                | (Self::Active, Self::Stopping)
                | (Self::DynamicReflow, Self::Stopping)
                | (Self::Stopping, Self::Stopped)
                // Teardown can conclude into Stopped or Failed
                | (Self::TeardownRollback, Self::Stopped)
                | (Self::TeardownRollback, Self::Failed)
        )
    }

    pub fn check_transition(self, next: Self) -> Result<(), OrchestratorError> {
        if self.can_transition_to(next) {
            Ok(())
        } else {
            Err(OrchestratorError::InvalidTransition {
                from: self.as_str().to_string(),
                to: next.as_str().to_string(),
                reason: "disallowed DAG edge".to_string(),
            })
        }
    }
}

impl fmt::Display for SessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Logical display tile matching Section 6.5 `CompositorBackend` contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Per-seat runtime state tracked alongside the session DAG.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatStatus {
    pub seat: u8,
    pub instance_id: u64,
    pub spawn_count: u32,
    pub is_remote: bool,
    pub state: SessionState,
    pub window_id: Option<String>,
    pub tile: Option<TileRect>,
    pub last_exit_code: Option<i32>,
}

/// Live domain events emitted on top of state transitions (Section 6.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveEvent {
    SeatJoined { seat: u8, is_remote: bool },
    SeatLeft { seat: u8 },
    LayoutChanged { tiles: Vec<(u8, TileRect)> },
    SeatCrashed { seat: u8, exit_code: Option<i32> },
}

/// One NDJSON record written to `session-events.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub ts_ms: i64,
    pub session_id: String,
    pub seat: Option<u8>,
    pub from: SessionState,
    pub to: SessionState,
    pub reason: String,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveEvent>,
}

impl SessionEvent {
    pub fn now(
        session_id: impl Into<String>,
        seat: Option<u8>,
        from: SessionState,
        to: SessionState,
        reason: impl Into<String>,
        error: Option<String>,
        live: Option<LiveEvent>,
    ) -> Self {
        let now = OffsetDateTime::now_utc();
        let ts_ms = (now.unix_timestamp_nanos() / 1_000_000) as i64;
        Self {
            ts_ms,
            session_id: session_id.into(),
            seat,
            from,
            to,
            reason: reason.into(),
            error,
            live,
        }
    }
}

/// Append-only NDJSON event sink for `session-events.jsonl`.
///
/// Opens the target file with `O_NOFOLLOW | O_CREAT | O_APPEND` and mode `0o600`.
/// Keeps an optional in-memory mirror for inspection/testing without re-reading disk.
pub struct SessionEventLog {
    session_id: String,
    path: Option<PathBuf>,
    writer: Mutex<Option<File>>,
    events: Mutex<Vec<SessionEvent>>,
}

impl SessionEventLog {
    pub fn in_memory(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            path: None,
            writer: Mutex::new(None),
            events: Mutex::new(Vec::new()),
        }
    }

    pub fn open(session_id: impl Into<String>, path: impl AsRef<Path>) -> Result<Self, OrchestratorError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            // Reject symlinked existing ancestors before creating anything.
            for ancestor in parent.ancestors() {
                if ancestor.as_os_str().is_empty() || ancestor == Path::new("/") {
                    continue;
                }
                if let Ok(meta) = std::fs::symlink_metadata(ancestor)
                    && meta.file_type().is_symlink()
                {
                    return Err(OrchestratorError::CapabilityDenied(format!(
                        "session-events parent component is unsafe: {}",
                        ancestor.display()
                    )));
                }
            }
            let existed = std::fs::symlink_metadata(parent).is_ok();
            std::fs::create_dir_all(parent)
                .map_err(|e| OrchestratorError::io("create session-events parent dir", e))?;
            if !existed {
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| OrchestratorError::io("chmod 0700 session-events parent", e))?;
            }
            for ancestor in parent.ancestors() {
                if ancestor.as_os_str().is_empty() || ancestor == Path::new("/") {
                    continue;
                }
                match std::fs::symlink_metadata(ancestor) {
                    Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => {}
                    _ => return Err(OrchestratorError::CapabilityDenied(format!(
                        "session-events parent component is unsafe: {}",
                        ancestor.display()
                    ))),
                }
            }
        }

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .mode(0o600)
            .open(&path)
            .map_err(|e| OrchestratorError::io("open session-events.jsonl", e))?;

        // Enforce 0600 even if file already existed with looser permissions.
        let meta = file
            .metadata()
            .map_err(|e| OrchestratorError::io("stat session-events.jsonl", e))?;
        if !meta.is_file() {
            return Err(OrchestratorError::CapabilityDenied(format!(
                "session-events path is not a regular file: {}",
                path.display()
            )));
        }
        let mut perms = meta.permissions();
        if perms.mode() & 0o777 != 0o600 {
            perms.set_mode(0o600);
            file.set_permissions(perms)
                .map_err(|e| OrchestratorError::io("chmod 0600 session-events.jsonl", e))?;
        }

        Ok(Self {
            session_id: session_id.into(),
            path: Some(path),
            writer: Mutex::new(Some(file)),
            events: Mutex::new(Vec::new()),
        })
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn emit(
        &self,
        seat: Option<u8>,
        from: SessionState,
        to: SessionState,
        reason: impl Into<String>,
        error: Option<String>,
        live: Option<LiveEvent>,
    ) -> Result<SessionEvent, OrchestratorError> {
        if from == to && !matches!(from, SessionState::SeatBind | SessionState::DynamicReflow) {
            return Err(OrchestratorError::InvalidTransition {
                from: from.as_str().to_string(),
                to: to.as_str().to_string(),
                reason: "self-loop emits are only allowed for SeatBind/DynamicReflow".to_string(),
            });
        }
        if from != to && !from.can_transition_to(to) {
            return Err(OrchestratorError::InvalidTransition {
                from: from.as_str().to_string(),
                to: to.as_str().to_string(),
                reason: "emit rejected illegal transition".to_string(),
            });
        }
        let ev = SessionEvent::now(&self.session_id, seat, from, to, reason, error, live);
        self.record(&ev)?;
        Ok(ev)
    }

    pub(crate) fn record(&self, event: &SessionEvent) -> Result<(), OrchestratorError> {
        let mut line = serde_json::to_string(event)
            .map_err(|e| OrchestratorError::InvalidConfig(format!("serialize event: {e}")))?;
        line.push('\n');

        // Hold both locks together so disk order matches in-memory order.
        let mut writer_guard = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut events_guard = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(file) = writer_guard.as_mut() {
            // Rotate in place past 1 MiB so the append-only log cannot grow
            // unbounded; the 0600 fd (not a path) is truncated.
            if file.metadata().map(|m| m.len() >= 1_048_576).unwrap_or(false) {
                use std::io::Seek;
                let _ = file.seek(std::io::SeekFrom::Start(0));
                let _ = file.set_len(0);
            }
            file.write_all(line.as_bytes())
                .map_err(|e| OrchestratorError::io("write session-events.jsonl", e))?;
            file.flush()
                .map_err(|e| OrchestratorError::io("flush session-events.jsonl", e))?;
        }
        events_guard.push(event.clone());
        if events_guard.len() > 10_000 {
            let excess = events_guard.len() - 10_000;
            events_guard.drain(..excess);
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Vec<SessionEvent> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dag_allows_expected_edges_and_rejects_skips() {
        assert!(SessionState::Planned.can_transition_to(SessionState::Preflight));
        assert!(SessionState::Active.can_transition_to(SessionState::DynamicReflow));
        assert!(SessionState::DynamicReflow.can_transition_to(SessionState::Active));
        assert!(SessionState::Active.can_transition_to(SessionState::Crashed));
        assert!(SessionState::Crashed.can_transition_to(SessionState::HotRespawn));
        assert!(SessionState::Planned.can_transition_to(SessionState::TeardownRollback));
        assert!(!SessionState::Planned.can_transition_to(SessionState::Active));
        assert!(!SessionState::Stopped.can_transition_to(SessionState::Active));
        assert!(!SessionState::Stopped.can_transition_to(SessionState::TeardownRollback));
        assert!(!SessionState::Failed.can_transition_to(SessionState::TeardownRollback));
        assert!(!SessionState::HotRespawn.can_transition_to(SessionState::Active));
        assert!(!SessionState::HotRespawn.can_transition_to(SessionState::SeatBind));
        assert!(SessionState::LobbyVerified.can_transition_to(SessionState::Failed));
        assert!(SessionState::Crashed.can_transition_to(SessionState::Stopping));
    }

    #[test]
    fn dag_lobby_edges_are_sequential_and_reject_skips() {
        assert!(SessionState::ConnectMesh.can_transition_to(SessionState::LobbyHostReady));
        assert!(SessionState::LobbyHostReady.can_transition_to(SessionState::LobbyJoining));
        assert!(SessionState::LobbyJoining.can_transition_to(SessionState::LobbyVerified));
        assert!(SessionState::LobbyVerified.can_transition_to(SessionState::Active));
        assert!(SessionState::LobbyJoining.can_transition_to(SessionState::Failed));
        assert!(!SessionState::ConnectMesh.can_transition_to(SessionState::LobbyVerified));
        assert!(!SessionState::LobbyHostReady.can_transition_to(SessionState::Active));
        assert!(!SessionState::LobbyVerified.can_transition_to(SessionState::LobbyJoining));
    }

    #[test]
    fn event_log_writes_0600_ndjson() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-events.jsonl");
        let log = SessionEventLog::open("sess-test-01", &path).unwrap();
        log.emit(
            Some(1),
            SessionState::StaggeredBoot,
            SessionState::ProbeReady,
            "window_mapped",
            None,
            None,
        )
        .unwrap();

        let meta = std::fs::symlink_metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);

        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 1);
        let parsed: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(parsed["session_id"], "sess-test-01");
        assert_eq!(parsed["seat"], 1);
        assert_eq!(parsed["from"], "staggered_boot");
        assert_eq!(parsed["to"], "probe_ready");
        assert_eq!(parsed["reason"], "window_mapped");
        assert!(parsed["error"].is_null());
        assert!(parsed["ts_ms"].as_i64().unwrap() > 0);
    }

    #[test]
    fn event_log_rotates_past_1_mib() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-events.jsonl");
        let log = SessionEventLog::open("sess-rot", &path).unwrap();
        for _ in 0..20000 {
            let ev = SessionEvent::now(
                "sess-rot",
                None,
                SessionState::SeatBind,
                SessionState::SeatBind,
                "rotate",
                None,
                None,
            );
            log.record(&ev).unwrap();
        }
        let meta = std::fs::metadata(&path).unwrap();
        assert!(meta.len() < 1_048_576 + 1024, "log should rotate: {}", meta.len());
    }
}
