// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::future::Future;
use std::mem::DropGuard;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use split_handler_spec::{BootPolicy, LifecycleSpec, ReadyExpr, ResizePolicy, RestartPolicy};
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use crate::error::OrchestratorError;
use crate::ipc::{HudRegion, ModIpcMessage, ModIpcTransport, SeatRegion, SeatStateKind};
use crate::lobby::{LobbyJoiner, PeerDiscovery};
use crate::remote::{CaptureBackend, HybridRemotePlan, RemoteSeatLauncher};
use crate::ready::{ReadyContext, clamp_timeout_ms, evaluate_ready_expr};
use crate::rollback::RollbackRegistry;
use crate::state::{LiveEvent, SeatStatus, SessionEventLog, SessionState, TileRect};

/// Monitor rectangle used for computing dynamic 1P–4P split-screen grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorSize {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Default for MonitorSize {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }
}

/// Computes deterministic non-overlapping tiles for 1P–4P active seat order.
pub fn compute_grid_tiles(
    monitor: MonitorSize,
    seats: &[u8],
    vertical_2p: bool,
) -> Vec<(u8, TileRect)> {
    let n = seats.len();
    if n == 0 {
        return Vec::new();
    }
    let hw = monitor.width / 2;
    let hh = monitor.height / 2;
    let rw = monitor.width - hw;
    let rh = monitor.height - hh;

    match n {
        1 => vec![(
            seats[0],
            TileRect {
                x: monitor.x,
                y: monitor.y,
                width: monitor.width,
                height: monitor.height,
            },
        )],
        2 if vertical_2p => vec![
            (
                seats[0],
                TileRect {
                    x: monitor.x,
                    y: monitor.y,
                    width: hw,
                    height: monitor.height,
                },
            ),
            (
                seats[1],
                TileRect {
                    x: monitor.x + hw as i32,
                    y: monitor.y,
                    width: rw,
                    height: monitor.height,
                },
            ),
        ],
        2 => vec![
            (
                seats[0],
                TileRect {
                    x: monitor.x,
                    y: monitor.y,
                    width: monitor.width,
                    height: hh,
                },
            ),
            (
                seats[1],
                TileRect {
                    x: monitor.x,
                    y: monitor.y + hh as i32,
                    width: monitor.width,
                    height: rh,
                },
            ),
        ],
        3 => vec![
            // P1 bottom-left, P2 bottom-right, P3 top full-width (matches SplitGames layout.rs)
            (
                seats[0],
                TileRect {
                    x: monitor.x,
                    y: monitor.y + hh as i32,
                    width: hw,
                    height: rh,
                },
            ),
            (
                seats[1],
                TileRect {
                    x: monitor.x + hw as i32,
                    y: monitor.y + hh as i32,
                    width: rw,
                    height: rh,
                },
            ),
            (
                seats[2],
                TileRect {
                    x: monitor.x,
                    y: monitor.y,
                    width: monitor.width,
                    height: hh,
                },
            ),
        ],
        _ => {
            // Real row-major grid for n > 4: ceil(sqrt(n)) columns, no overlap.
            let cols = (n as f64).sqrt().ceil() as usize;
            let rows = n.div_ceil(cols);
            let mut out = Vec::with_capacity(n);
            for (idx, &seat) in seats.iter().enumerate() {
                let (col, row) = (idx % cols, idx / cols);
                let cell_w = monitor.width / cols as u32;
                let cell_h = monitor.height / rows as u32;
                let w = if col == cols - 1 {
                    monitor.width - cell_w * (cols as u32 - 1)
                } else {
                    cell_w
                };
                let h = if row == rows - 1 {
                    monitor.height - cell_h * (rows as u32 - 1)
                } else {
                    cell_h
                };
                out.push((
                    seat,
                    TileRect {
                        x: monitor.x + (cell_w * col as u32) as i32,
                        y: monitor.y + (cell_h * row as u32) as i32,
                        width: w,
                        height: h,
                    },
                ));
            }
            out
        }
    }
}

/// Configuration for one player seat.
#[derive(Debug, Clone)]
pub struct SeatSpec {
    pub seat: u8,
    pub is_remote: bool,
    pub ready_when: ReadyExpr,
    pub borderless: bool,
}

/// Running handle to a single spawned seat process.
pub trait SeatHandle: Send + Sync {
    fn seat(&self) -> u8;
    fn instance_id(&self) -> u64;
    fn window_id(&self) -> Option<String>;
    fn stop<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>>;
}

/// Boxed async future used across orchestrator trait boundaries.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Spawns seat processes (real `gamescope`/`bwrap`/`umu` or test doubles).
pub trait SeatLauncher: Send + Sync {
    fn spawn_seat<'a>(
        &'a self,
        spec: &'a SeatSpec,
        instance_id: u64,
        ready_ctx: &'a ReadyContext,
    ) -> BoxFuture<'a, Result<Box<dyn SeatHandle>, OrchestratorError>>;
}

/// Compositor placement backend aligned with Section 6.5 trait contract.
pub trait CompositorBackend: Send + Sync {
    fn name(&self) -> &'static str;
    fn supports_dynamic_reflow(&self) -> bool;
    fn place_seat<'a>(
        &'a self,
        seat: u8,
        window_id: &'a str,
        rect: TileRect,
        borderless: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>>;
    fn release_seat<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>>;
}

/// Mesh / LAN connectivity hook invoked during `ConnectMesh`, `DynamicReflow`, and `HotRespawn`.
pub trait MeshConnector: Send + Sync {
    fn connect_seat<'a>(
        &'a self,
        seat: u8,
        active_seats: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>>;
    fn disconnect_seat<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>>;
}

/// Lifecycle hooks for `Preflight`, `OverlayMount`, and `AtomicPatch`.
/// Hooks may register cleanup actions on the provided `RollbackRegistry`.
pub trait SessionLifecycleHooks: Send + Sync {
    fn preflight<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn overlay_mount<'a>(
        &'a self,
        _rollback: &'a RollbackRegistry,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn atomic_patch<'a>(
        &'a self,
        _rollback: &'a RollbackRegistry,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

/// No-op lifecycle hooks when caller already ran preflight/mount/patch externally.
#[derive(Debug, Default)]
pub struct NoopLifecycleHooks;
impl SessionLifecycleHooks for NoopLifecycleHooks {}

/// Session-wide orchestration configuration.
#[derive(Debug, Clone, Default)]
pub struct SessionConfig {
    pub monitor: MonitorSize,
    pub vertical_2p: bool,
    pub lifecycle: LifecycleSpec,
}

/// Outcome of handling a single seat crash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrashOutcome {
    HotRespawned { seat: u8, new_instance_id: u64 },
    RestartPrompt { seat: u8 },
    Failed { seat: u8, reason: String },
}

struct RunningSeat {
    spec: SeatSpec,
    handle: Box<dyn SeatHandle>,
    status: SeatStatus,
}

struct InnerState {
    state: SessionState,
    seats: BTreeMap<u8, RunningSeat>,
}

/// Async DAG session orchestrator implementing Section 6.4:
/// - `StaggeredBoot` (`Parallel` | `SequentialUntilReady` | `StaggerMs`)
/// - `DynamicReflow` (1P -> 2P -> 3P -> 2P without restarting healthy seats)
/// - `hot_respawn_slot` (restarts only the crashed seat)
/// - Idempotent `TeardownRollback` + `std::mem::DropGuard`
/// - `session-events.jsonl` NDJSON event stream
pub struct Orchestrator {
    cfg: SessionConfig,
    events: Arc<SessionEventLog>,
    launcher: Arc<dyn SeatLauncher>,
    compositor: Arc<dyn CompositorBackend>,
    mesh: Arc<dyn MeshConnector>,
    hooks: Arc<dyn SessionLifecycleHooks>,
    rollback: RollbackRegistry,
    lobby_joiner: Option<Arc<dyn LobbyJoiner>>,
    peer_discovery: Option<Arc<dyn PeerDiscovery>>,
    mod_ipc: Option<Arc<dyn ModIpcTransport>>,
    hybrid_remote: Option<HybridRemotePlan>,
    remote_launcher: Option<Arc<dyn RemoteSeatLauncher>>,
    capture_backend: Option<Arc<dyn CaptureBackend>>,
    next_instance_id: AtomicU64,
    inner: Mutex<InnerState>,
}

impl Orchestrator {
    pub fn new(
        cfg: SessionConfig,
        events: Arc<SessionEventLog>,
        launcher: Arc<dyn SeatLauncher>,
        compositor: Arc<dyn CompositorBackend>,
        mesh: Arc<dyn MeshConnector>,
        hooks: Arc<dyn SessionLifecycleHooks>,
    ) -> Self {
        Self {
            cfg,
            events,
            launcher,
            compositor,
            mesh,
            hooks,
            rollback: RollbackRegistry::new(),
            lobby_joiner: None,
            peer_discovery: None,
            mod_ipc: None,
            hybrid_remote: None,
            remote_launcher: None,
            capture_backend: None,
            next_instance_id: AtomicU64::new(1),
            inner: Mutex::new(InnerState {
                state: SessionState::Planned,
                seats: BTreeMap::new(),
            }),
        }
    }

    /// Attaches lobby join/discovery hooks used when `lifecycle.lobby.enabled`.
    pub fn with_lobby(
        mut self,
        joiner: Arc<dyn LobbyJoiner>,
        discovery: Arc<dyn PeerDiscovery>,
    ) -> Self {
        self.lobby_joiner = Some(joiner);
        self.peer_discovery = Some(discovery);
        self
    }

    /// Attaches the `single-copy-mod` IPC transport (Section 6.8). When
    /// attached, seat assignments, reflows and seat states are sent to the
    /// mod; failures fail the session closed.
    pub fn with_mod_ipc(mut self, transport: Arc<dyn ModIpcTransport>) -> Self {
        self.mod_ipc = Some(transport);
        self
    }

    /// Attaches a validated `hybrid-remote` plan (2 local + N remote seats).
    /// Remote seats are launched via `remote_launcher` (headless `gamescope`)
    /// with capture started via `capture_backend`; the plan is re-validated
    /// against the session seats in `start_session`. Remote seats require
    /// `BootPolicy::SequentialUntilReady`.
    pub fn with_hybrid_remote(
        mut self,
        plan: HybridRemotePlan,
        remote_launcher: Arc<dyn RemoteSeatLauncher>,
        capture_backend: Arc<dyn CaptureBackend>,
    ) -> Self {
        self.hybrid_remote = Some(plan);
        self.remote_launcher = Some(remote_launcher);
        self.capture_backend = Some(capture_backend);
        self
    }

    fn send_mod_ipc(&self, msg: &ModIpcMessage) -> Result<(), OrchestratorError> {
        if let Some(transport) = &self.mod_ipc {
            transport.send(msg)?;
        }
        Ok(())
    }

    fn notify_seat_state(&self, seat: u8, state: SeatStateKind) -> Result<(), OrchestratorError> {
        self.send_mod_ipc(&ModIpcMessage::SeatState {
            v: crate::ipc::IPC_PROTOCOL_VERSION,
            seat,
            state,
        })
    }

    fn send_assign_seats(&self, tiles: &[(u8, TileRect)]) -> Result<(), OrchestratorError> {
        for (seat, tile) in tiles {
            let input_backend = if self
                .hybrid_remote
                .as_ref()
                .map(|p| p.is_remote(*seat))
                .unwrap_or(false)
            {
                "libei"
            } else {
                "local"
            };
            self.send_mod_ipc(&ModIpcMessage::AssignSeat {
                v: crate::ipc::IPC_PROTOCOL_VERSION,
                seat: *seat,
                profile_id: format!("seat-{seat}"),
                display_name: format!("P{seat}"),
                input_backend: input_backend.to_string(),
                hud_region: HudRegion {
                    x: tile.x,
                    y: tile.y,
                    width: tile.width,
                    height: tile.height,
                },
            })?;
        }
        Ok(())
    }

    fn send_reflow(&self, tiles: &[(u8, TileRect)]) -> Result<(), OrchestratorError> {
        if tiles.is_empty() {
            return Ok(());
        }
        self.send_mod_ipc(&ModIpcMessage::Reflow {
            v: crate::ipc::IPC_PROTOCOL_VERSION,
            regions: tiles
                .iter()
                .map(|(seat, tile)| SeatRegion {
                    seat: *seat,
                    region: HudRegion {
                        x: tile.x,
                        y: tile.y,
                        width: tile.width,
                        height: tile.height,
                    },
                })
                .collect(),
        })
    }

    pub fn rollback_registry(&self) -> RollbackRegistry {
        self.rollback.clone()
    }

    pub fn event_log(&self) -> Arc<SessionEventLog> {
        Arc::clone(&self.events)
    }

    pub async fn state(&self) -> SessionState {
        self.inner.lock().await.state
    }

    pub async fn seat_statuses(&self) -> Vec<SeatStatus> {
        self.inner
            .lock()
            .await
            .seats
            .values()
            .map(|s| s.status.clone())
            .collect()
    }

    async fn transition(
        &self,
        next: SessionState,
        seat: Option<u8>,
        reason: impl Into<String>,
        error: Option<String>,
        live: Option<LiveEvent>,
    ) -> Result<(), OrchestratorError> {
        let from = {
            let mut inner = self.inner.lock().await;
            inner.state.check_transition(next)?;
            let prev = inner.state;
            inner.state = next;
            prev
        };
        self.events.emit(seat, from, next, reason, error, live)?;
        Ok(())
    }

    fn alloc_instance_id(&self) -> u64 {
        self.next_instance_id.fetch_add(1, Ordering::Relaxed)
    }

    async fn boot_single_seat(
        &self,
        spec: SeatSpec,
        ready_ctx: ReadyContext,
    ) -> Result<(RunningSeat, String), OrchestratorError> {
        let instance_id = self.alloc_instance_id();
        let seat_num = spec.seat;
        let stop_handle = instance_id;
        let handle = if spec.is_remote {
            // hybrid-remote: headless gamescope seat via the remote launcher,
            // with capture started first (fail-closed when plan/backend missing).
            let Some(plan) = &self.hybrid_remote else {
                return Err(OrchestratorError::CapabilityDenied(
                    format!("remote seat {seat_num} without a hybrid-remote plan"),
                ));
            };
            let Some(rspec) = plan.remote_seat(seat_num) else {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "remote seat {seat_num} not in hybrid-remote plan"
                )));
            };
            let Some(capture) = &self.capture_backend else {
                return Err(OrchestratorError::CapabilityDenied(
                    "remote seat without CaptureBackend".to_string(),
                ));
            };
            let Some(remote_launcher) = &self.remote_launcher else {
                return Err(OrchestratorError::CapabilityDenied(
                    "remote seat without RemoteSeatLauncher".to_string(),
                ));
            };
            // Start capture only after the launcher exists; stop it on failure below.
            capture.start_capture(
                seat_num,
                rspec.capture,
                plan.effective_bitrate(seat_num),
            )?;
            // Headless seats get the full monitor tile here; SeatBind refines
            // the grid afterwards.
            let full_tile = TileRect {
                x: self.cfg.monitor.x,
                y: self.cfg.monitor.y,
                width: self.cfg.monitor.width,
                height: self.cfg.monitor.height,
            };
            match remote_launcher
                .launch_remote_seat(rspec, full_tile, instance_id)
                .await
            {
                Ok(h) => h,
                Err(err) => {
                    let _ = capture.stop_capture(seat_num);
                    return Err(err);
                }
            }
        } else {
            self.launcher.spawn_seat(&spec, instance_id, &ready_ctx).await?
        };

        // Evaluate ready_when; if it fails, stop the spawned seat before returning the error.
        let ready_reason = match evaluate_ready_expr(&spec.ready_when, &ready_ctx, None).await {
            Ok(r) => r,
            Err(err) => {
                let _ = handle.stop().await;
                if let Some(capture) = &self.capture_backend
                    && spec.is_remote
                {
                    let _ = capture.stop_capture(seat_num);
                }
                return Err(err);
            }
        };
        if let Err(err) = self.notify_seat_state(seat_num, SeatStateKind::Active) {
            // Spawned seat must not be orphaned on IPC failure (SG-06).
            let _ = handle.stop().await;
            if let Some(capture) = &self.capture_backend
                && spec.is_remote
            {
                let _ = capture.stop_capture(seat_num);
            }
            return Err(err);
        }

        let window_id = ready_ctx.window_id().or_else(|| handle.window_id());
        let status = SeatStatus {
            seat: seat_num,
            instance_id: stop_handle,
            spawn_count: 1,
            is_remote: spec.is_remote,
            state: SessionState::ProbeReady,
            window_id,
            tile: None,
            last_exit_code: None,
        };
        Ok((
            RunningSeat {
                spec,
                handle,
                status,
            },
            ready_reason,
        ))
    }

    /// Runs the full initial DAG:
    /// `Planned -> Preflight -> OverlayMount -> AtomicPatch -> StaggeredBoot -> ProbeReady -> SeatBind -> ConnectMesh -> Active`.
    /// Any error triggers idempotent `TeardownRollback` via `std::mem::DropGuard`.
    pub async fn start_session(
        &self,
        seats: Vec<(SeatSpec, ReadyContext)>,
    ) -> Result<(), OrchestratorError> {
        // hybrid-remote plan must match the requested seats exactly
        // (fail-closed before any DAG transition).
        if let Some(plan) = &self.hybrid_remote {
            plan.validate()?;
            if self.cfg.lifecycle.boot_policy != BootPolicy::SequentialUntilReady {
                return Err(OrchestratorError::InvalidConfig(
                    "hybrid-remote requires BootPolicy::SequentialUntilReady".to_string(),
                ));
            }
            for (spec, _) in &seats {
                if spec.is_remote != plan.is_remote(spec.seat) {
                    return Err(OrchestratorError::InvalidConfig(format!(
                        "seat {} is_remote={} does not match hybrid-remote plan",
                        spec.seat, spec.is_remote
                    )));
                }
            }
            for seat in plan.local_seats.iter().copied().chain(
                plan.remote_seats.iter().map(|r| r.seat),
            ) {
                if !seats.iter().any(|(spec, _)| spec.seat == seat) {
                    return Err(OrchestratorError::InvalidConfig(format!(
                        "hybrid-remote plan seat {seat} is not in the session seats"
                    )));
                }
            }
        } else if seats.iter().any(|(spec, _)| spec.is_remote) {
            return Err(OrchestratorError::InvalidConfig(
                "remote seat without a hybrid-remote plan".to_string(),
            ));
        }
        if seats.is_empty() {
            return Err(OrchestratorError::InvalidConfig(
                "session must contain at least one seat".to_string(),
            ));
        }
        // Seat numbers are 1..=4 and must be unique (SG-05).
        let mut seen_seats = std::collections::BTreeSet::new();
        for (spec, _) in &seats {
            if !(1..=4).contains(&spec.seat) {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "seat {} outside 1..=4",
                    spec.seat
                )));
            }
            if !seen_seats.insert(spec.seat) {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "duplicate seat {} in session",
                    spec.seat
                )));
            }
        }
        if let Some(lobby) = &self.cfg.lifecycle.lobby
            && lobby.enabled
            && !seats
                .iter()
                .any(|(spec, _)| spec.seat == lobby.host_seat)
        {
            return Err(OrchestratorError::InvalidConfig(format!(
                "lobby host seat {} is not in the session seats",
                lobby.host_seat
            )));
        }

        let guard = self.rollback.clone().into_drop_guard();

        let res = self.run_start_dag(seats).await;
        match res {
            Ok(()) => {
                let _ = DropGuard::dismiss(guard);
                Ok(())
            }
            Err(err) => {
                self.teardown_rollback("startup_error", Some(err.to_string()))
                    .await;
                let _ = DropGuard::dismiss(guard);
                Err(err)
            }
        }
    }

    async fn stop_booted(&self, booted: &[(RunningSeat, String)]) {
        for (rs, _) in booted {
            let _ = rs.handle.stop().await;
        }
    }

    /// Drains a boot JoinSet (instead of `abort_all`, which would drop
    /// handles without stopping spawned seats) and stops every booted seat.
    async fn drain_and_stop_boot_set(
        &self,
        mut set: JoinSet<Result<(RunningSeat, String), OrchestratorError>>,
        booted: &[(RunningSeat, String)],
    ) {
        for (rs, _) in booted {
            let _ = rs.handle.stop().await;
        }
        set.abort_all();
        while let Some(joined) = set.join_next().await {
            if let Ok(Ok(pair)) = joined {
                let _ = pair.0.handle.stop().await;
            }
        }
    }

    /// Drains remaining boot tasks and stops each completed seat (used after
    /// the current pair and already-booted seats were already stopped).
    async fn drain_boot_set_only(
        &self,
        mut set: JoinSet<Result<(RunningSeat, String), OrchestratorError>>,
    ) {
        // Abort first so a hung boot task cannot block drain indefinitely,
        // then drain the aborted tasks and stop any that completed.
        set.abort_all();
        while let Some(joined) = set.join_next().await {
            if let Ok(Ok(pair)) = joined {
                let _ = pair.0.handle.stop().await;
            }
        }
    }

    async fn run_start_dag(
        &self,
        seats: Vec<(SeatSpec, ReadyContext)>,
    ) -> Result<(), OrchestratorError> {
        self.transition(SessionState::Preflight, None, "start_session", None, None)
            .await?;
        self.hooks.preflight().await?;

        self.transition(
            SessionState::OverlayMount,
            None,
            "preflight_ok",
            None,
            None,
        )
        .await?;
        self.hooks.overlay_mount(&self.rollback).await?;

        self.transition(
            SessionState::AtomicPatch,
            None,
            "overlay_mounted",
            None,
            None,
        )
        .await?;
        self.hooks.atomic_patch(&self.rollback).await?;

        self.transition(
            SessionState::StaggeredBoot,
            None,
            format!("boot_policy:{:?}", self.cfg.lifecycle.boot_policy),
            None,
            None,
        )
        .await?;

        // Preserve the host seat's ready context for the lobby phase (cloned
        // before `seats` is consumed by the boot-policy branches).
        let host_ready_ctx = self
            .cfg
            .lifecycle
            .lobby
            .as_ref()
            .filter(|l| l.enabled && !l.anti_cheat)
            .and_then(|l| {
                seats
                    .iter()
                    .find(|(spec, _)| spec.seat == l.host_seat)
                    .map(|(_, ctx)| ctx.clone())
            });

        let mut booted: Vec<(RunningSeat, String)> = Vec::with_capacity(seats.len());
        match self.cfg.lifecycle.boot_policy {
            BootPolicy::SequentialUntilReady => {
                for (spec, ctx) in seats {
                    let seat_num = spec.seat;
                    let pair = match self.boot_single_seat(spec, ctx).await {
                        Ok(pair) => pair,
                        Err(err) => {
                            self.stop_booted(&booted).await;
                            return Err(err);
                        }
                    };
                    if let Err(err) = self.events.emit(
                        Some(seat_num),
                        SessionState::StaggeredBoot,
                        SessionState::ProbeReady,
                        &pair.1,
                        None,
                        Some(LiveEvent::SeatJoined {
                            seat: seat_num,
                            is_remote: pair.0.spec.is_remote,
                        }),
                    ) {
                        let _ = pair.0.handle.stop().await;
                        self.stop_booted(&booted).await;
                        return Err(err);
                    }
                    booted.push(pair);
                }
            }
            BootPolicy::Parallel => {
                let mut set = JoinSet::new();
                for (spec, ctx) in seats {
                    let launcher = Arc::clone(&self.launcher);
                    let id = self.alloc_instance_id();
                    set.spawn(async move {
                        let handle = launcher.spawn_seat(&spec, id, &ctx).await?;
                        let ready_reason = match evaluate_ready_expr(&spec.ready_when, &ctx, None).await {
                            Ok(r) => r,
                            Err(e) => {
                                let _ = handle.stop().await;
                                return Err(e);
                            }
                        };
                        let window_id = ctx.window_id().or_else(|| handle.window_id());
                        let status = SeatStatus {
                            seat: spec.seat,
                            instance_id: id,
                            spawn_count: 1,
                            is_remote: spec.is_remote,
                            state: SessionState::ProbeReady,
                            window_id,
                            tile: None,
                            last_exit_code: None,
                        };
                        Ok::<_, OrchestratorError>((
                            RunningSeat {
                                spec,
                                handle,
                                status,
                            },
                            ready_reason,
                        ))
                    });
                }
                while let Some(joined) = set.join_next().await {
                    match joined {
                        Ok(Ok(pair)) => {
                            let seat_num = pair.0.spec.seat;
                            // Parallel/StaggerMs bypass boot_single_seat, so
                            // Active IPC must be emitted here too (SG-18).
                            if let Err(err) = self.notify_seat_state(seat_num, SeatStateKind::Active) {
                                let _ = pair.0.handle.stop().await;
                                self.stop_booted(&booted).await;
                                self.drain_boot_set_only(set).await;
                                return Err(err);
                            }
                            if let Err(err) = self.events.emit(
                                Some(seat_num),
                                SessionState::StaggeredBoot,
                                SessionState::ProbeReady,
                                &pair.1,
                                None,
                                Some(LiveEvent::SeatJoined {
                                    seat: seat_num,
                                    is_remote: pair.0.spec.is_remote,
                                }),
                            ) {
                                let _ = pair.0.handle.stop().await;
                                self.stop_booted(&booted).await;
                                self.drain_boot_set_only(set).await;
                                return Err(err);
                            }
                            booted.push(pair);
                        }
                        Ok(Err(err)) => {
                            self.drain_and_stop_boot_set(set, &booted).await;
                            return Err(err);
                        }
                        Err(e) => {
                            self.drain_and_stop_boot_set(set, &booted).await;
                            return Err(OrchestratorError::ProbeFailed(format!(
                                "boot task panicked: {e}"
                            )));
                        }
                    }
                }
            }
            BootPolicy::StaggerMs => {
                let stagger = Duration::from_millis(self.cfg.lifecycle.stagger_ms.unwrap_or(0));
                let mut set = JoinSet::new();
                for (idx, (spec, ctx)) in seats.into_iter().enumerate() {
                    if idx > 0 && !stagger.is_zero() {
                        tokio::time::sleep(stagger).await;
                    }
                    let launcher = Arc::clone(&self.launcher);
                    let id = self.alloc_instance_id();
                    set.spawn(async move {
                        let handle = launcher.spawn_seat(&spec, id, &ctx).await?;
                        let ready_reason = match evaluate_ready_expr(&spec.ready_when, &ctx, None).await {
                            Ok(r) => r,
                            Err(e) => {
                                let _ = handle.stop().await;
                                return Err(e);
                            }
                        };
                        let window_id = ctx.window_id().or_else(|| handle.window_id());
                        let status = SeatStatus {
                            seat: spec.seat,
                            instance_id: id,
                            spawn_count: 1,
                            is_remote: spec.is_remote,
                            state: SessionState::ProbeReady,
                            window_id,
                            tile: None,
                            last_exit_code: None,
                        };
                        Ok::<_, OrchestratorError>((
                            RunningSeat {
                                spec,
                                handle,
                                status,
                            },
                            ready_reason,
                        ))
                    });
                }
                while let Some(joined) = set.join_next().await {
                    match joined {
                        Ok(Ok(pair)) => {
                            let seat_num = pair.0.spec.seat;
                            // Parallel/StaggerMs bypass boot_single_seat, so
                            // Active IPC must be emitted here too (SG-18).
                            if let Err(err) = self.notify_seat_state(seat_num, SeatStateKind::Active) {
                                let _ = pair.0.handle.stop().await;
                                self.stop_booted(&booted).await;
                                self.drain_boot_set_only(set).await;
                                return Err(err);
                            }
                            if let Err(err) = self.events.emit(
                                Some(seat_num),
                                SessionState::StaggeredBoot,
                                SessionState::ProbeReady,
                                &pair.1,
                                None,
                                Some(LiveEvent::SeatJoined {
                                    seat: seat_num,
                                    is_remote: pair.0.spec.is_remote,
                                }),
                            ) {
                                let _ = pair.0.handle.stop().await;
                                self.stop_booted(&booted).await;
                                self.drain_boot_set_only(set).await;
                                return Err(err);
                            }
                            booted.push(pair);
                        }
                        Ok(Err(err)) => {
                            self.drain_and_stop_boot_set(set, &booted).await;
                            return Err(err);
                        }
                        Err(e) => {
                            self.drain_and_stop_boot_set(set, &booted).await;
                            return Err(OrchestratorError::ProbeFailed(format!(
                                "boot task panicked: {e}"
                            )));
                        }
                    }
                }
            }
        }

        // Store booted seats & register cleanup on rollback stack
        {
            let mut inner = self.inner.lock().await;
            for (rs, _) in booted {
                let seat = rs.spec.seat;
                inner.seats.insert(seat, rs);
            }
        }

        self.transition(SessionState::ProbeReady, None, "all_seats_ready", None, None)
            .await?;

        self.transition(SessionState::SeatBind, None, "bind_tiles", None, None)
            .await?;
        let tiles = self.apply_layout_unlocked_all().await?;
        self.events.emit(
            None,
            SessionState::SeatBind,
            SessionState::SeatBind,
            "layout_changed",
            None,
            Some(LiveEvent::LayoutChanged { tiles: tiles.clone() }),
        )?;
        self.send_assign_seats(&tiles)?;

        self.transition(SessionState::ConnectMesh, None, "connect_mesh", None, None)
            .await?;
        let active_seats: Vec<u8> = {
            let inner = self.inner.lock().await;
            inner.seats.keys().copied().collect()
        };
        for &seat in &active_seats {
            self.mesh.connect_seat(seat, &active_seats).await?;
        }

        // Optional lobby phase (Section 6.4): host-ready wait, sequential
        // joins, then `peers_discovered` verification before going Active.
        // Anti-cheat games skip lobby automation entirely (fail-closed).
        let lobby_cfg = self.cfg.lifecycle.lobby.clone();
        let lobby_reason = match &lobby_cfg {
            Some(l) if l.enabled && !l.anti_cheat => {
                let Some(joiner) = &self.lobby_joiner else {
                    return Err(OrchestratorError::CapabilityDenied(
                        "lobby enabled but no LobbyJoiner configured".to_string(),
                    ));
                };
                let Some(discovery) = &self.peer_discovery else {
                    return Err(OrchestratorError::CapabilityDenied(
                        "lobby enabled but no PeerDiscovery configured".to_string(),
                    ));
                };
                let Some(host_ctx) = host_ready_ctx else {
                    return Err(OrchestratorError::InvalidConfig(
                        "lobby host ready context missing".to_string(),
                    ));
                };
                self.run_lobby_phase(host_ctx, &**joiner, &**discovery).await?;
                "lobby_verified"
            }
            Some(l) if l.enabled && l.anti_cheat => "lobby_disabled_anti_cheat",
            _ => "session_ready",
        };

        {
            let mut inner = self.inner.lock().await;
            for rs in inner.seats.values_mut() {
                rs.status.state = SessionState::Active;
            }
        }
        self.transition(SessionState::Active, None, lobby_reason, None, None)
            .await?;
        Ok(())
    }

    /// Runs the lobby phase from `ConnectMesh`:
    /// `LobbyHostReady` (wait `host_ready`) -> `LobbyJoining` (join seats
    /// sequentially, excluding the host) -> `LobbyVerified` (verify
    /// `peers_discovered`). Any failure transitions to `Failed` and the
    /// caller performs `TeardownRollback`.
    pub async fn run_lobby_phase(
        &self,
        host_ready_ctx: ReadyContext,
        joiner: &dyn LobbyJoiner,
        discovery: &dyn PeerDiscovery,
    ) -> Result<(), OrchestratorError> {
        let Some(lobby) = &self.cfg.lifecycle.lobby else {
            return Ok(());
        };
        if !lobby.enabled {
            return Ok(());
        }
        if lobby.anti_cheat {
            return Err(OrchestratorError::CapabilityDenied(
                "lobby automation is disabled for anti-cheat games".to_string(),
            ));
        }
        let Some(host_ready) = &lobby.host_ready else {
            return Err(OrchestratorError::InvalidConfig(
                "lobby.host_ready is required when lobby.enabled".to_string(),
            ));
        };
        let join_timeout = Duration::from_millis(clamp_timeout_ms(lobby.join_timeout_ms));

        self.transition(
            SessionState::LobbyHostReady,
            Some(lobby.host_seat),
            "lobby_host_wait",
            None,
            None,
        )
        .await?;
        let ready_reason = match evaluate_ready_expr(host_ready, &host_ready_ctx, None).await {
            Ok(r) => r,
            Err(err) => {
                let _ = self
                    .transition(
                        SessionState::Failed,
                        Some(lobby.host_seat),
                        "lobby_host_ready_failed",
                        Some(err.to_string()),
                        None,
                    )
                    .await;
                return Err(err);
            }
        };

        self.transition(
            SessionState::LobbyJoining,
            Some(lobby.host_seat),
            &ready_reason,
            None,
            None,
        )
        .await?;

        let active_seats: Vec<u8> = {
            let inner = self.inner.lock().await;
            inner.seats.keys().copied().collect()
        };
        for seat in active_seats.iter().copied().filter(|s| *s != lobby.host_seat) {
            crate::lobby::validate_join_seat(seat, lobby.host_seat)?;
            let res = tokio::time::timeout(
                join_timeout,
                joiner.join_seat(seat, lobby.host_seat, lobby.join_method),
            )
            .await;
            match res {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    let _ = self
                        .transition(
                            SessionState::Failed,
                            Some(seat),
                            "lobby_join_failed",
                            Some(err.to_string()),
                            None,
                        )
                        .await;
                    return Err(err);
                }
                Err(_) => {
                    let err = OrchestratorError::ReadyTimeout(format!(
                        "lobby join timed out for seat {seat} after {join_timeout:?}"
                    ));
                    let _ = self
                        .transition(
                            SessionState::Failed,
                            Some(seat),
                            "lobby_join_timeout",
                            Some(err.to_string()),
                            None,
                        )
                        .await;
                    return Err(err);
                }
            }
        }

        let expected = lobby
            .expected_peers
            .unwrap_or_else(|| active_seats.len().saturating_sub(1) as u8);
        let discovered = match tokio::time::timeout(join_timeout, discovery.discovered_peers(lobby.host_seat)).await {
            Ok(Ok(n)) => n,
            Ok(Err(err)) => {
                let _ = self
                    .transition(
                        SessionState::Failed,
                        Some(lobby.host_seat),
                        "lobby_peer_discovery_failed",
                        Some(err.to_string()),
                        None,
                    )
                    .await;
                return Err(err);
            }
            Err(_) => {
                let err = OrchestratorError::ReadyTimeout(format!(
                    "peers_discovered timed out after {join_timeout:?}"
                ));
                let _ = self
                    .transition(
                        SessionState::Failed,
                        Some(lobby.host_seat),
                        "lobby_peer_discovery_timeout",
                        Some(err.to_string()),
                        None,
                    )
                    .await;
                return Err(err);
            }
        };
        // BTreeSet is already sorted and duplicate-free.
        let discovered_ok = discovered.len() as u8 == expected
            && discovered.iter().all(|s| *s != lobby.host_seat && active_seats.contains(s));
        if !discovered_ok {
            let err = OrchestratorError::ProbeFailed(format!(
                "peers_discovered mismatch: expected {expected}, discovered {discovered:?}"
            ));
            let _ = self
                .transition(
                    SessionState::Failed,
                    Some(lobby.host_seat),
                    "peers_discovered_mismatch",
                    Some(err.to_string()),
                    None,
                )
                .await;
            return Err(err);
        }

        self.transition(
            SessionState::LobbyVerified,
            Some(lobby.host_seat),
            format!("peers_discovered:{:?}", discovered),
            None,
            None,
        )
        .await?;
        Ok(())
    }

    async fn apply_layout_unlocked_all(&self) -> Result<Vec<(u8, TileRect)>, OrchestratorError> {
        let targets: Vec<(u8, String, bool)> = {
            let inner = self.inner.lock().await;
            inner
                .seats
                .values()
                .map(|rs| {
                    let wid = rs
                        .status
                        .window_id
                        .clone()
                        .unwrap_or_else(|| format!("seat-{}", rs.spec.seat));
                    (rs.spec.seat, wid, rs.spec.borderless)
                })
                .collect()
        };
        let seat_order: Vec<u8> = targets.iter().map(|(s, _, _)| *s).collect();
        let tiles = compute_grid_tiles(self.cfg.monitor, &seat_order, self.cfg.vertical_2p);

        for ((seat, wid, borderless), (_, rect)) in targets.iter().zip(tiles.iter()) {
            self.compositor
                .place_seat(*seat, wid, *rect, *borderless)
                .await?;
        }

        let mut inner = self.inner.lock().await;
        for (seat, rect) in &tiles {
            if let Some(rs) = inner.seats.get_mut(seat) {
                rs.status.tile = Some(*rect);
            }
        }
        Ok(tiles)
    }

    /// Dynamically adds a new seat (e.g. `1P -> 2P -> 3P`) via `DynamicReflow`
    /// **without restarting any already-running seat**.
    pub async fn add_seat(
        &self,
        spec: SeatSpec,
        ready_ctx: ReadyContext,
    ) -> Result<Vec<(u8, TileRect)>, OrchestratorError> {
        if !self.compositor.supports_dynamic_reflow() {
            return Err(OrchestratorError::CapabilityDenied(format!(
                "compositor `{}` does not support dynamic reflow",
                self.compositor.name()
            )));
        }
        let seat_num = spec.seat;
        if !(1..=4).contains(&seat_num) {
            return Err(OrchestratorError::InvalidConfig(format!(
                "seat {seat_num} outside 1..=4"
            )));
        }
        {
            let inner = self.inner.lock().await;
            if inner.state != SessionState::Active {
                return Err(OrchestratorError::InvalidTransition {
                    from: inner.state.as_str().to_string(),
                    to: SessionState::DynamicReflow.as_str().to_string(),
                    reason: "add_seat requires Active state".to_string(),
                });
            }
            if inner.seats.contains_key(&seat_num) {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "seat {seat_num} is already active"
                )));
            }
        }

        self.transition(
            SessionState::DynamicReflow,
            Some(seat_num),
            "seat_join_begin",
            None,
            None,
        )
        .await?;

        let boot_res = self.boot_single_seat(spec, ready_ctx).await;
        let (mut rs, ready_reason) = match boot_res {
            Ok(pair) => pair,
            Err(err) => {
                // Keep existing seats alive and return session to Active with error logged.
                let _ = self
                    .transition(
                        SessionState::Active,
                        Some(seat_num),
                        "seat_join_aborted",
                        Some(err.to_string()),
                        None,
                    )
                    .await;
                return Err(err);
            }
        };
        rs.status.state = SessionState::Active;
        let is_remote = rs.spec.is_remote;

        {
            let mut inner = self.inner.lock().await;
            inner.seats.insert(seat_num, rs);
        }

        let layout_res = self.apply_layout_unlocked_all().await;
        let connect_res = match &layout_res {
            Ok(_) => {
                let active_seats: Vec<u8> = {
                    let inner = self.inner.lock().await;
                    inner.seats.keys().copied().collect()
                };
                self.mesh.connect_seat(seat_num, &active_seats).await
            }
            Err(_) => Ok(()),
        };
        let err = match (layout_res.as_ref(), connect_res.as_ref()) {
            (Err(e), _) => Some(e.to_string()),
            (_, Err(e)) => Some(e.to_string()),
            _ => None,
        };
        if let Some(err_str) = err {
            let err = OrchestratorError::ProbeFailed(err_str);
            // Roll back the just-added seat (SG-08/SG-09): remove it,
            // stop its handle and restore Active instead of leaving an
            // orphaned seat in DynamicReflow.
            let removed = {
                let mut inner = self.inner.lock().await;
                inner.seats.remove(&seat_num)
            };
            if let Some(rs) = removed {
                let _ = rs.handle.stop().await;
            }
            let _ = self
                .transition(
                    SessionState::Active,
                    Some(seat_num),
                    "seat_join_rolled_back",
                    Some(err.to_string()),
                    None,
                )
                .await;
            return Err(err);
        }
        let tiles = layout_res.expect("layout checked above");

        self.events.emit(
            Some(seat_num),
            SessionState::DynamicReflow,
            SessionState::DynamicReflow,
            ready_reason,
            None,
            Some(LiveEvent::SeatJoined {
                seat: seat_num,
                is_remote,
            }),
        )?;
        self.transition(
            SessionState::Active,
            Some(seat_num),
            "layout_changed",
            None,
            Some(LiveEvent::LayoutChanged {
                tiles: tiles.clone(),
            }),
        )
        .await?;
        self.send_reflow(&tiles)?;

        Ok(tiles)
    }

    /// Dynamically removes one seat (e.g. `3P -> 2P`) via `DynamicReflow`
    /// **without restarting the remaining seats**.
    pub async fn remove_seat(&self, seat: u8) -> Result<Vec<(u8, TileRect)>, OrchestratorError> {
        if !(1..=4).contains(&seat) {
            return Err(OrchestratorError::InvalidConfig(format!(
                "seat {seat} outside 1..=4"
            )));
        }
        if !self.compositor.supports_dynamic_reflow() {
            return Err(OrchestratorError::CapabilityDenied(format!(
                "compositor `{}` does not support dynamic reflow",
                self.compositor.name()
            )));
        }

        self.transition(
            SessionState::DynamicReflow,
            Some(seat),
            "seat_leave_begin",
            None,
            None,
        )
        .await?;

        let removed = {
            let mut inner = self.inner.lock().await;
            inner.seats.remove(&seat)
        };
        let Some(rs) = removed else {
            let _ = self
                .transition(
                    SessionState::Active,
                    Some(seat),
                    "seat_leave_noop",
                    None,
                    None,
                )
                .await;
            return Err(OrchestratorError::InvalidConfig(format!(
                "seat {seat} is not active"
            )));
        };

        // Stop the seat first, then surface disconnect/release errors
        // instead of silently swallowing them (SG-09).
        let _ = rs.handle.stop().await;
        let teardown_res = match self.mesh.disconnect_seat(seat).await {
            Ok(()) => self.compositor.release_seat(seat).await,
            Err(e) => Err(e),
        };
        let tiles = match self.apply_layout_unlocked_all().await {
            Ok(t) => t,
            Err(err) => {
                let _ = self
                    .transition(
                        SessionState::Active,
                        Some(seat),
                        "seat_leave_layout_failed",
                        Some(err.to_string()),
                        None,
                    )
                    .await;
                return Err(err);
            }
        };
        if let Err(err) = teardown_res {
            let _ = self
                .transition(
                    SessionState::Active,
                    Some(seat),
                    "seat_leave_teardown_failed",
                    Some(err.to_string()),
                    None,
                )
                .await;
            return Err(err);
        }
        self.events.emit(
            Some(seat),
            SessionState::DynamicReflow,
            SessionState::DynamicReflow,
            "seat_left",
            None,
            Some(LiveEvent::SeatLeft { seat }),
        )?;
        self.transition(
            SessionState::Active,
            Some(seat),
            "layout_changed",
            None,
            Some(LiveEvent::LayoutChanged {
                tiles: tiles.clone(),
            }),
        )
        .await?;
        self.send_reflow(&tiles)?;

        Ok(tiles)
    }

    /// Handles a single seat crash according to `cfg.lifecycle.restart_policy` (`RestartPolicy`).
    pub async fn handle_seat_crash(
        &self,
        seat: u8,
        exit_code: Option<i32>,
        ready_ctx: ReadyContext,
    ) -> Result<CrashOutcome, OrchestratorError> {
        self.transition(
            SessionState::Crashed,
            Some(seat),
            "seat_crashed",
            exit_code.map(|c| format!("exit_code={c}")),
            Some(LiveEvent::SeatCrashed { seat, exit_code }),
        )
        .await?;
        let _ = self.notify_seat_state(seat, SeatStateKind::Error);

        {
            let mut inner = self.inner.lock().await;
            if let Some(rs) = inner.seats.get_mut(&seat) {
                rs.status.state = SessionState::Crashed;
                rs.status.last_exit_code = exit_code;
            }
        }

        match self.cfg.lifecycle.restart_policy {
            RestartPolicy::HotRespawnSlot => {
                let new_id = self.hot_respawn_slot(seat, ready_ctx).await?;
                Ok(CrashOutcome::HotRespawned {
                    seat,
                    new_instance_id: new_id,
                })
            }
            RestartPolicy::Prompt => {
                self.transition(
                    SessionState::RestartPrompt,
                    Some(seat),
                    "await_user_decision",
                    None,
                    None,
                )
                .await?;
                Ok(CrashOutcome::RestartPrompt { seat })
            }
            RestartPolicy::Never => {
                let reason = format!("seat {seat} crashed with policy=never");
                self.transition(
                    SessionState::Failed,
                    Some(seat),
                    "restart_policy_never",
                    Some(reason.clone()),
                    None,
                )
                .await?;
                Ok(CrashOutcome::Failed { seat, reason })
            }
        }
    }

    /// Restarts **only** the specified crashed seat while leaving every other running seat intact.
    pub async fn hot_respawn_slot(
        &self,
        seat: u8,
        ready_ctx: ReadyContext,
    ) -> Result<u64, OrchestratorError> {
        let (spec, prev_spawn_count, prev_tile, prev_handle) = {
            let mut inner = self.inner.lock().await;
            if !matches!(
                inner.state,
                SessionState::Crashed | SessionState::RestartPrompt | SessionState::Active
            ) {
                return Err(OrchestratorError::InvalidTransition {
                    from: inner.state.as_str().to_string(),
                    to: SessionState::HotRespawn.as_str().to_string(),
                    reason: "hot_respawn_slot requires Crashed, RestartPrompt, or Active".to_string(),
                });
            }
            let rs = inner.seats.remove(&seat).ok_or_else(|| {
                OrchestratorError::InvalidConfig(format!("seat {seat} not found for respawn"))
            })?;
            (rs.spec, rs.status.spawn_count, rs.status.tile, rs.handle)
        };

        // Ensure valid transition to HotRespawn even if called directly from Active.
        let cur_state = self.state().await;
        if cur_state == SessionState::Active {
            self.transition(
                SessionState::Crashed,
                Some(seat),
                "hot_respawn_requested",
                None,
                None,
            )
            .await?;
        }

        self.transition(
            SessionState::HotRespawn,
            Some(seat),
            "respawn_slot",
            None,
            None,
        )
        .await?;

        let _ = self.mesh.disconnect_seat(seat).await;
        let _ = self.compositor.release_seat(seat).await;
        let _ = prev_handle.stop().await;

        let (mut new_rs, ready_reason) = match self.boot_single_seat(spec, ready_ctx).await {
            Ok(pair) => pair,
            Err(err) => {
                let _ = self
                    .transition(
                        SessionState::Failed,
                        Some(seat),
                        "hot_respawn_failed",
                        Some(err.to_string()),
                        None,
                    )
                    .await;
                return Err(err);
            }
        };

        let new_instance_id = new_rs.status.instance_id;
        new_rs.status.spawn_count = prev_spawn_count.saturating_add(1);
        new_rs.status.state = SessionState::ProbeReady;
        let wid = new_rs
            .status
            .window_id
            .clone()
            .unwrap_or_else(|| format!("seat-{seat}"));
        let borderless = new_rs.spec.borderless;

        self.transition(
            SessionState::ProbeReady,
            Some(seat),
            ready_reason.clone(),
            None,
            None,
        )
        .await?;
        self.events.emit(
            Some(seat),
            SessionState::HotRespawn,
            SessionState::ProbeReady,
            ready_reason,
            None,
            None,
        )?;

        if let Some(rect) = prev_tile {
            self.compositor
                .place_seat(seat, &wid, rect, borderless)
                .await?;
            new_rs.status.tile = Some(rect);
        }

        {
            let mut inner = self.inner.lock().await;
            inner.seats.insert(seat, new_rs);
        }

        let active_seats: Vec<u8> = {
            let inner = self.inner.lock().await;
            inner.seats.keys().copied().collect()
        };
        self.mesh.connect_seat(seat, &active_seats).await?;

        {
            let mut inner = self.inner.lock().await;
            if let Some(rs) = inner.seats.get_mut(&seat) {
                rs.status.state = SessionState::Active;
            }
        }
        self.transition(
            SessionState::SeatBind,
            Some(seat),
            "hot_respawn_seat_bind",
            None,
            None,
        )
        .await?;
        self.transition(
            SessionState::ConnectMesh,
            Some(seat),
            "hot_respawn_connect_mesh",
            None,
            None,
        )
        .await?;
        self.transition(
            SessionState::Active,
            Some(seat),
            "hot_respawn_complete",
            None,
            None,
        )
        .await?;

        Ok(new_instance_id)
    }

    /// Gracefully stops all seats (`Active -> Stopping -> Stopped`) and runs idempotent cleanup.
    pub async fn stop_graceful(&self) -> Result<(), OrchestratorError> {
        self.transition(SessionState::Stopping, None, "graceful_stop", None, None)
            .await?;

        // Notify mods before stopping seats / running rollback.
        let _ = self.send_mod_ipc(&ModIpcMessage::Shutdown {
            v: crate::ipc::IPC_PROTOCOL_VERSION,
            reason: "graceful_stop".to_string(),
            timeout_ms: 5000,
        });

        let drained: Vec<RunningSeat> = {
            let mut inner = self.inner.lock().await;
            let keys: Vec<u8> = inner.seats.keys().copied().collect();
            keys.into_iter()
                .filter_map(|k| inner.seats.remove(&k))
                .collect()
        };

        for rs in drained.into_iter().rev() {
            let seat = rs.spec.seat;
            if rs.spec.is_remote
                && let Some(capture) = &self.capture_backend
            {
                let _ = capture.stop_capture(seat);
            }
            let _ = self.mesh.disconnect_seat(seat).await;
            let _ = self.compositor.release_seat(seat).await;
            let _ = rs.handle.stop().await;
        }

        let _ = self.rollback.rollback();

        self.transition(SessionState::Stopped, None, "stopped", None, None)
            .await?;
        Ok(())
    }

    /// Idempotent `TeardownRollback` callable on any error, panic guard drop, or SIGINT.
    pub async fn teardown_rollback(&self, reason: &str, error: Option<String>) {
        let already = self.rollback.is_rolled_back();
        if !already {
            // Validate and apply in one lock acquisition.
            let mut inner = self.inner.lock().await;
            let from = inner.state;
            // Failed may still enter teardown to drain seats (its state is
            // recorded first); only Stopped / TeardownRollback are terminal.
            if !matches!(from, SessionState::Stopped | SessionState::TeardownRollback) {
                inner.state = SessionState::TeardownRollback;
                drop(inner);
                let _ = self.events.emit(
                    None,
                    from,
                    SessionState::TeardownRollback,
                    reason,
                    error,
                    None,
                );
            }
        }

        let drained: Vec<RunningSeat> = {
            let mut inner = self.inner.lock().await;
            let keys: Vec<u8> = inner.seats.keys().copied().collect();
            keys.into_iter()
                .filter_map(|k| inner.seats.remove(&k))
                .collect()
        };
        for rs in drained.into_iter().rev() {
            let seat = rs.spec.seat;
            if rs.spec.is_remote
                && let Some(capture) = &self.capture_backend
            {
                let _ = capture.stop_capture(seat);
            }
            let _ = self.mesh.disconnect_seat(seat).await;
            let _ = self.compositor.release_seat(seat).await;
            let _ = rs.handle.stop().await;
        }

        let _ = self.rollback.rollback();
    }

    /// Convenience helper wiring `tokio::signal::ctrl_c()` (SIGINT) to idempotent rollback.
    pub async fn wait_for_sigint_and_rollback(&self) {
        if tokio::signal::ctrl_c().await.is_ok() {
            self.teardown_rollback("sigint", Some("received SIGINT".to_string()))
                .await;
        }
    }

    /// Returns the configured resize policy (helpful for callers deciding whether to reflow or prompt).
    pub const fn resize_policy(&self) -> ResizePolicy {
        self.cfg.lifecycle.on_resize
    }
}
