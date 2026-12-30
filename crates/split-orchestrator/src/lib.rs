// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reactive async DAG orchestrator for SplitGames sessions (Section 6.4).
//!
//! Provides:
//! - Validated lifecycle DAG (`Planned` through `Active`, `DynamicReflow`, `HotRespawn`, `TeardownRollback`)
//! - Declarative `ready_when` evaluation without fixed `sleep()` calls
//! - `StaggeredBoot` (`parallel`, `sequential_until_ready`, `stagger_ms`)
//! - `DynamicReflow` (1P <-> 2P <-> 3P <-> 4P without restarting healthy seats)
//! - `hot_respawn_slot` (single-seat crash recovery)
//! - Idempotent `TeardownRollback` backed by `std::mem::DropGuard`
//! - `session-events.jsonl` append-only NDJSON event stream (`0o600`, `O_NOFOLLOW`)
//! - `gamescope 3.17.0` watchdog/fallback command builder (`#2540`, `#2589`, `#2610`/`#2611`)

pub mod error;
pub mod gamescope;
pub mod ipc;
pub mod lobby;
pub mod orchestrator;
pub mod remote;
pub mod ready;
pub mod rollback;
pub mod state;

pub use error::OrchestratorError;
pub use gamescope::{
    GamescopeBackend, GamescopeCommandSpec, GamescopeExitDecision, GamescopeLaunchConfig,
    GamescopeVersion, GamescopeWatchdogAction, build_gamescope_command, decide_hang_fallback,
    parse_gamescope_version, resolve_gamescope_exit_code,
};
pub use ipc::{
    IPC_PROTOCOL_VERSION, MAX_LINE_BYTES, MAX_SEATS, ModIpcMessage, ModIpcTransport,
    SeatRegion, SeatStateKind, StdUnixTransport, HudRegion, bind_mod_ipc_socket,
    socket_path_from_env, socket_path_in, validate_session_id,
};
pub use lobby::{LobbyJoiner, LobbyState, PeerDiscovery};
pub use remote::{
    CaptureBackend, HybridRemotePlan, RemoteCaptureKind, RemoteInputBackend, RemoteInputKind,
    RemoteSeatLauncher, RemoteSeatSpec, build_remote_gamescope_command, gamescope_headless_available,
};
pub use orchestrator::{
    CompositorBackend, CrashOutcome, MeshConnector, MonitorSize, NoopLifecycleHooks, Orchestrator,
    SeatHandle, SeatLauncher, SeatSpec, SessionConfig, SessionLifecycleHooks, compute_grid_tiles,
};
pub use ready::{
    CompositorKind, DEFAULT_READY_TIMEOUT_MS, FileAliases, LogBuffer, MAX_READY_TIMEOUT_MS,
    PortProbe, ReadyContext, ReadyFdSignal, SystemPortProbe, SystemWindowProbe, WindowProbe,
    clamp_timeout_ms, evaluate_ready_expr,
};
pub use rollback::{RollbackAction, RollbackRegistry};
pub use state::{LiveEvent, SeatStatus, SessionEvent, SessionEventLog, SessionState, TileRect};
