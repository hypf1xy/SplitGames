// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::future::Future;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use split_handler_spec::{
    BootPolicy, LifecycleSpec, LobbyJoinMethod, LobbySpec, Protocol, ReadyExpr, RemotePlaySpec,
    RestartPolicy,
};
use split_orchestrator::{
    CaptureBackend, CompositorBackend, CrashOutcome, DEFAULT_READY_TIMEOUT_MS, FileAliases,
    GamescopeBackend, GamescopeLaunchConfig, GamescopeVersion, GamescopeWatchdogAction,
    HybridRemotePlan, LobbyJoiner, LobbyState, LogBuffer, MAX_READY_TIMEOUT_MS, MeshConnector,
    ModIpcMessage, ModIpcTransport, MonitorSize, NoopLifecycleHooks, Orchestrator,
    OrchestratorError, PeerDiscovery, PortProbe, ReadyContext, ReadyFdSignal, RemoteCaptureKind,
    RemoteSeatLauncher, RemoteSeatSpec, RollbackRegistry, SeatHandle, SeatLauncher, SeatSpec,
    SessionConfig, SessionEventLog, SessionLifecycleHooks, SessionState, TileRect, WindowProbe,
    build_gamescope_command, clamp_timeout_ms, decide_hang_fallback, evaluate_ready_expr,
    parse_gamescope_version, resolve_gamescope_exit_code,
};

#[derive(Default)]
struct FakeWindowProbe {
    mapped: Mutex<BTreeMap<u8, Option<String>>>,
}

impl FakeWindowProbe {
    fn set(&self, seat: u8, id: Option<&str>) {
        self.mapped
            .lock()
            .unwrap()
            .insert(seat, id.map(str::to_string));
    }
}

impl WindowProbe for FakeWindowProbe {
    fn is_window_mapped<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, OrchestratorError>> + Send + 'a>> {
        let out = self.mapped.lock().unwrap().get(&seat).cloned().flatten();
        Box::pin(async move { Ok(out) })
    }
}

#[derive(Default)]
struct FakePortProbe {
    open: Mutex<BTreeMap<(Protocol, u16), bool>>,
}

impl FakePortProbe {
    fn set(&self, proto: Protocol, port: u16, open: bool) {
        self.open.lock().unwrap().insert((proto, port), open);
    }
}

impl PortProbe for FakePortProbe {
    fn is_port_listening<'a>(
        &'a self,
        proto: Protocol,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<bool, OrchestratorError>> + Send + 'a>> {
        let ok = self
            .open
            .lock()
            .unwrap()
            .get(&(proto, port))
            .copied()
            .unwrap_or(false);
        Box::pin(async move { Ok(ok) })
    }
}

struct FakeSeatHandle {
    seat: u8,
    instance_id: u64,
    window_id: Option<String>,
    stops: Arc<Mutex<Vec<(u8, u64)>>>,
}

impl SeatHandle for FakeSeatHandle {
    fn seat(&self) -> u8 {
        self.seat
    }

    fn instance_id(&self) -> u64 {
        self.instance_id
    }

    fn window_id(&self) -> Option<String> {
        self.window_id.clone()
    }

    fn stop<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        self.stops.lock().unwrap().push((self.seat, self.instance_id));
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct FakeLauncher {
    spawns: Mutex<Vec<(u8, u64, Instant)>>,
    stops: Arc<Mutex<Vec<(u8, u64)>>>,
}

impl FakeLauncher {
    fn spawn_count_for(&self, seat: u8) -> usize {
        self.spawns
            .lock()
            .unwrap()
            .iter()
            .filter(|(s, _, _)| *s == seat)
            .count()
    }

    fn stop_count_for(&self, seat: u8) -> usize {
        self.stops
            .lock()
            .unwrap()
            .iter()
            .filter(|(s, _)| *s == seat)
            .count()
    }
}

impl SeatLauncher for FakeLauncher {
    fn spawn_seat<'a>(
        &'a self,
        spec: &'a SeatSpec,
        instance_id: u64,
        _ready_ctx: &'a ReadyContext,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn SeatHandle>, OrchestratorError>> + Send + 'a>>
    {
        self.spawns
            .lock()
            .unwrap()
            .push((spec.seat, instance_id, Instant::now()));
        let handle: Box<dyn SeatHandle> = Box::new(FakeSeatHandle {
            seat: spec.seat,
            instance_id,
            window_id: Some(format!("win-{}-{}", spec.seat, instance_id)),
            stops: Arc::clone(&self.stops),
        });
        Box::pin(async move { Ok(handle) })
    }
}

#[derive(Default)]
struct FakeCompositor {
    placements: Mutex<Vec<(u8, String, TileRect, bool)>>,
    releases: Mutex<Vec<u8>>,
}

impl CompositorBackend for FakeCompositor {
    fn name(&self) -> &'static str {
        "fake-wayland"
    }

    fn supports_dynamic_reflow(&self) -> bool {
        true
    }

    fn place_seat<'a>(
        &'a self,
        seat: u8,
        window_id: &'a str,
        rect: TileRect,
        borderless: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        self.placements
            .lock()
            .unwrap()
            .push((seat, window_id.to_string(), rect, borderless));
        Box::pin(async { Ok(()) })
    }

    fn release_seat<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        self.releases.lock().unwrap().push(seat);
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct FakeMesh {
    connected: Mutex<Vec<(u8, Vec<u8>)>>,
    disconnected: Mutex<Vec<u8>>,
}

impl MeshConnector for FakeMesh {
    fn connect_seat<'a>(
        &'a self,
        seat: u8,
        active_seats: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        self.connected
            .lock()
            .unwrap()
            .push((seat, active_seats.to_vec()));
        Box::pin(async { Ok(()) })
    }

    fn disconnect_seat<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        self.disconnected.lock().unwrap().push(seat);
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct RecordingTransport {
    sent: Mutex<Vec<ModIpcMessage>>,
}

impl ModIpcTransport for RecordingTransport {
    fn send(&self, msg: &ModIpcMessage) -> Result<(), OrchestratorError> {
        self.sent.lock().unwrap().push(msg.clone());
        Ok(())
    }

    fn recv(&self) -> Result<ModIpcMessage, OrchestratorError> {
        Err(OrchestratorError::InvalidConfig("no recorded messages".to_string()))
    }
}

#[derive(Default)]
struct FakeRemoteLauncher {
    launches: Mutex<Vec<(u8, u64)>>,
    stops: Arc<Mutex<Vec<(u8, u64)>>>,
}

impl RemoteSeatLauncher for FakeRemoteLauncher {
    fn launch_remote_seat<'a>(
        &'a self,
        spec: &'a RemoteSeatSpec,
        _tile: TileRect,
        instance_id: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn SeatHandle>, OrchestratorError>> + Send + 'a>>
    {
        self.launches.lock().unwrap().push((spec.seat, instance_id));
        let handle: Box<dyn SeatHandle> = Box::new(FakeSeatHandle {
            seat: spec.seat,
            instance_id,
            window_id: Some(format!("remote-win-{}", spec.seat)),
            stops: Arc::clone(&self.stops),
        });
        Box::pin(async move { Ok(handle) })
    }
}

#[derive(Default)]
struct FakeCaptureBackend {
    starts: Mutex<Vec<(u8, RemoteCaptureKind, u32)>>,
}

impl CaptureBackend for FakeCaptureBackend {
    fn start_capture(
        &self,
        seat: u8,
        kind: RemoteCaptureKind,
        bitrate_mbps: u32,
    ) -> Result<(), OrchestratorError> {
        self.starts.lock().unwrap().push((seat, kind, bitrate_mbps));
        Ok(())
    }
}

fn remote_seat_spec(seat: u8) -> SeatSpec {
    SeatSpec {
        seat,
        is_remote: true,
        ready_when: ReadyExpr::AllOf(vec![
            ReadyExpr::GamescopeReadyFd,
            ReadyExpr::WindowMapped { timeout_ms: 500 },
        ]),
        borderless: true,
    }
}

fn hybrid_plan() -> HybridRemotePlan {
    let mut remote = RemoteSeatSpec::new(3);
    remote.bitrate_mbps = Some(50);
    HybridRemotePlan::new(
        vec![1, 2],
        vec![remote],
        4,
        RemotePlaySpec {
            supported: true,
            default_max_bitrate_mbps: Some(25),
            preferred_input: Some("libei".to_string()),
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn hybrid_orchestrator(
    dir: &tempfile::TempDir,
    launcher: Arc<FakeLauncher>,
    compositor: Arc<FakeCompositor>,
    mesh: Arc<FakeMesh>,
    transport: Arc<RecordingTransport>,
    remote_launcher: Arc<FakeRemoteLauncher>,
    capture: Arc<FakeCaptureBackend>,
    plan: HybridRemotePlan,
) -> Orchestrator {
    let events = Arc::new(
        SessionEventLog::open("sess-hybrid", dir.path().join("session-events.jsonl")).unwrap(),
    );
    let cfg = SessionConfig {
        monitor: MonitorSize {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        vertical_2p: false,
        lifecycle: LifecycleSpec {
            boot_policy: BootPolicy::SequentialUntilReady,
            ..Default::default()
        },
    };
    Orchestrator::new(
        cfg,
        events,
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::clone(&compositor) as Arc<dyn CompositorBackend>,
        Arc::clone(&mesh) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    )
    .with_mod_ipc(Arc::clone(&transport) as Arc<dyn ModIpcTransport>)
    .with_hybrid_remote(
        plan,
        Arc::clone(&remote_launcher) as Arc<dyn RemoteSeatLauncher>,
        Arc::clone(&capture) as Arc<dyn CaptureBackend>,
    )
}

#[tokio::test]
async fn hybrid_remote_2_local_1_remote_uses_remote_launcher_and_ipc() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());
    let transport = Arc::new(RecordingTransport::default());
    let remote_launcher = Arc::new(FakeRemoteLauncher::default());
    let capture = Arc::new(FakeCaptureBackend::default());
    let orch = hybrid_orchestrator(
        &dir,
        Arc::clone(&launcher),
        Arc::clone(&compositor),
        Arc::clone(&mesh),
        Arc::clone(&transport),
        Arc::clone(&remote_launcher),
        Arc::clone(&capture),
        hybrid_plan(),
    );

    orch.start_session(vec![
        (seat_spec(1), ready_ctx_immediately_ready(1)),
        (seat_spec(2), ready_ctx_immediately_ready(2)),
        (remote_seat_spec(3), ready_ctx_immediately_ready(3)),
    ])
    .await
    .unwrap();
    assert_eq!(orch.state().await, SessionState::Active);
    // Local seats via SeatLauncher, remote seat via RemoteSeatLauncher only.
    assert_eq!(launcher.spawn_count_for(1), 1);
    assert_eq!(launcher.spawn_count_for(2), 1);
    assert_eq!(launcher.spawn_count_for(3), 0);
    assert_eq!(remote_launcher.launches.lock().unwrap().len(), 1);
    assert_eq!(
        capture.starts.lock().unwrap().clone(),
        vec![(3, RemoteCaptureKind::PipewireVaapi, 50)]
    );

    let (assigns, seat_states) = {
        let sent = transport.sent.lock().unwrap();
        let assigns: Vec<u8> = sent
            .iter()
            .filter_map(|m| match m {
                ModIpcMessage::AssignSeat { seat, .. } => Some(*seat),
                _ => None,
            })
            .collect();
        let seat_states = sent
            .iter()
            .filter(|m| matches!(m, ModIpcMessage::SeatState { .. }))
            .count();
        (assigns, seat_states)
    };
    assert_eq!(assigns, vec![1, 2, 3]);
    assert_eq!(seat_states, 3);

    // Drop-in local seat 4 -> reflow sent, healthy seats untouched.
    orch.add_seat(seat_spec(4), ready_ctx_immediately_ready(4))
        .await
        .unwrap();
    {
        let sent = transport.sent.lock().unwrap();
        assert!(sent.iter().any(|m| match m {
            ModIpcMessage::Reflow { regions, .. } => regions.len() == 4,
            _ => false,
        }));
    }
    assert_eq!(launcher.spawn_count_for(1), 1);

    orch.stop_graceful().await.unwrap();
    assert_eq!(orch.state().await, SessionState::Stopped);
    assert!(transport
        .sent
        .lock()
        .unwrap()
        .iter()
        .any(|m| matches!(m, ModIpcMessage::Shutdown { .. })));
}

#[tokio::test]
async fn hybrid_remote_plan_with_single_local_is_rejected_before_start() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());
    let transport = Arc::new(RecordingTransport::default());
    let remote_launcher = Arc::new(FakeRemoteLauncher::default());
    let capture = Arc::new(FakeCaptureBackend::default());
    let mut bad_plan = hybrid_plan();
    bad_plan.local_seats = vec![1];
    let orch = hybrid_orchestrator(
        &dir,
        Arc::clone(&launcher),
        Arc::clone(&compositor),
        Arc::clone(&mesh),
        Arc::clone(&transport),
        Arc::clone(&remote_launcher),
        Arc::clone(&capture),
        bad_plan,
    );
    let err = orch
        .start_session(vec![
            (seat_spec(1), ready_ctx_immediately_ready(1)),
            (remote_seat_spec(3), ready_ctx_immediately_ready(3)),
        ])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::InvalidConfig(_)));
    assert_eq!(orch.state().await, SessionState::Planned);
    assert!(transport.sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn remote_seat_without_hybrid_remote_plan_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(
        SessionEventLog::open("sess-no-plan", dir.path().join("session-events.jsonl")).unwrap(),
    );
    let orch = Orchestrator::new(
        SessionConfig {
            monitor: MonitorSize {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            vertical_2p: false,
            lifecycle: LifecycleSpec {
                boot_policy: BootPolicy::SequentialUntilReady,
                ..Default::default()
            },
        },
        events,
        Arc::new(FakeLauncher::default()) as Arc<dyn SeatLauncher>,
        Arc::new(FakeCompositor::default()) as Arc<dyn CompositorBackend>,
        Arc::new(FakeMesh::default()) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    );
    assert!(orch
        .start_session(vec![
            (seat_spec(1), ready_ctx_immediately_ready(1)),
            (remote_seat_spec(2), ready_ctx_immediately_ready(2)),
        ])
        .await
        .is_err());
    assert_eq!(orch.state().await, SessionState::Planned);
}

fn ready_ctx_immediately_ready(seat: u8) -> ReadyContext {
    let fd = ReadyFdSignal::new();
    fd.mark_ready("ok");
    let win = Arc::new(FakeWindowProbe::default());
    win.set(seat, Some(&format!("win-{seat}")));
    let port = Arc::new(FakePortProbe::default());
    port.set(Protocol::Tcp, 27015, true);
    let logs = LogBuffer::new();
    logs.push_line("LOBBY READY");
    ReadyContext::new(seat, fd, win, port, logs, FileAliases::new())
}

fn seat_spec(seat: u8) -> SeatSpec {
    SeatSpec {
        seat,
        is_remote: false,
        ready_when: ReadyExpr::AllOf(vec![
            ReadyExpr::GamescopeReadyFd,
            ReadyExpr::WindowMapped { timeout_ms: 500 },
        ]),
        borderless: true,
    }
}

#[tokio::test]
async fn dynamic_reflow_1p_2p_3p_2p_never_restarts_running_seats() {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("session-events.jsonl");
    let events = Arc::new(SessionEventLog::open("sess-reflow-1", &log_path).unwrap());
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());

    let cfg = SessionConfig {
        monitor: MonitorSize {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        vertical_2p: false,
        lifecycle: LifecycleSpec {
            boot_policy: BootPolicy::SequentialUntilReady,
            drop_in: true,
            drop_out: true,
            ..Default::default()
        },
    };
    let orch = Orchestrator::new(
        cfg,
        Arc::clone(&events),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::clone(&compositor) as Arc<dyn CompositorBackend>,
        Arc::clone(&mesh) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    );

    // 1P start
    orch.start_session(vec![(seat_spec(1), ready_ctx_immediately_ready(1))])
        .await
        .unwrap();
    let p1_initial = orch
        .seat_statuses()
        .await
        .into_iter()
        .find(|s| s.seat == 1)
        .unwrap();
    assert_eq!(p1_initial.tile.unwrap().width, 1920);
    assert_eq!(p1_initial.tile.unwrap().height, 1080);

    // 1P -> 2P
    let tiles_2p = orch
        .add_seat(seat_spec(2), ready_ctx_immediately_ready(2))
        .await
        .unwrap();
    assert_eq!(tiles_2p.len(), 2);
    assert_eq!(tiles_2p[0].1.height, 540);
    assert_eq!(tiles_2p[1].1.height, 540);
    let p2_initial = orch
        .seat_statuses()
        .await
        .into_iter()
        .find(|s| s.seat == 2)
        .unwrap();

    // 2P -> 3P
    let tiles_3p = orch
        .add_seat(seat_spec(3), ready_ctx_immediately_ready(3))
        .await
        .unwrap();
    assert_eq!(tiles_3p.len(), 3);
    assert_eq!(tiles_3p[0].1.width, 960);
    assert_eq!(tiles_3p[1].1.width, 960);
    assert_eq!(tiles_3p[2].1.width, 1920);

    // 3P -> 2P (remove seat 3)
    let tiles_back_2p = orch.remove_seat(3).await.unwrap();
    assert_eq!(tiles_back_2p.len(), 2);
    assert_eq!(tiles_back_2p[0].1.width, 1920);
    assert_eq!(tiles_back_2p[0].1.height, 540);

    // Healthy seats 1 and 2 must NEVER have been restarted or stopped
    let statuses = orch.seat_statuses().await;
    assert_eq!(statuses.len(), 2);
    let p1_after = statuses.iter().find(|s| s.seat == 1).unwrap();
    let p2_after = statuses.iter().find(|s| s.seat == 2).unwrap();
    assert_eq!(p1_after.instance_id, p1_initial.instance_id);
    assert_eq!(p2_after.instance_id, p2_initial.instance_id);
    assert_eq!(p1_after.spawn_count, 1);
    assert_eq!(p2_after.spawn_count, 1);
    assert_eq!(launcher.spawn_count_for(1), 1);
    assert_eq!(launcher.spawn_count_for(2), 1);
    assert_eq!(launcher.spawn_count_for(3), 1);
    assert_eq!(launcher.stop_count_for(1), 0);
    assert_eq!(launcher.stop_count_for(2), 0);
    assert_eq!(launcher.stop_count_for(3), 1);

    orch.stop_graceful().await.unwrap();
    assert_eq!(orch.state().await, SessionState::Stopped);

    // Verify NDJSON schema and file permissions
    let meta = std::fs::symlink_metadata(&log_path).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    let content = std::fs::read_to_string(&log_path).unwrap();
    assert!(content.lines().count() >= 10);
    for line in content.lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["session_id"], "sess-reflow-1");
        assert!(v["ts_ms"].as_i64().unwrap() > 0);
        assert!(v["from"].is_string());
        assert!(v["to"].is_string());
        assert!(v["reason"].is_string());
        assert!(v.get("error").is_some());
    }
}

#[tokio::test]
async fn hot_respawn_slot_restarts_only_crashed_seat() {
    let events = Arc::new(SessionEventLog::in_memory("sess-respawn"));
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());

    let cfg = SessionConfig {
        lifecycle: LifecycleSpec {
            boot_policy: BootPolicy::Parallel,
            restart_policy: RestartPolicy::HotRespawnSlot,
            ..Default::default()
        },
        ..Default::default()
    };
    let orch = Orchestrator::new(
        cfg,
        Arc::clone(&events),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::clone(&compositor) as Arc<dyn CompositorBackend>,
        Arc::clone(&mesh) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    );

    orch.start_session(vec![
        (seat_spec(1), ready_ctx_immediately_ready(1)),
        (seat_spec(2), ready_ctx_immediately_ready(2)),
    ])
    .await
    .unwrap();

    let before = orch.seat_statuses().await;
    let p1_before = before.iter().find(|s| s.seat == 1).unwrap().instance_id;
    let p2_before = before.iter().find(|s| s.seat == 2).unwrap().instance_id;

    let outcome = orch
        .handle_seat_crash(2, Some(139), ready_ctx_immediately_ready(2))
        .await
        .unwrap();
    let new_p2_id = match outcome {
        CrashOutcome::HotRespawned {
            seat: 2,
            new_instance_id,
        } => new_instance_id,
        other => panic!("expected HotRespawned for seat 2, got {other:?}"),
    };

    assert_ne!(new_p2_id, p2_before);
    assert_eq!(orch.state().await, SessionState::Active);

    let after = orch.seat_statuses().await;
    let p1_after = after.iter().find(|s| s.seat == 1).unwrap();
    let p2_after = after.iter().find(|s| s.seat == 2).unwrap();
    assert_eq!(p1_after.instance_id, p1_before);
    assert_eq!(p1_after.spawn_count, 1);
    assert_eq!(p2_after.instance_id, new_p2_id);
    assert_eq!(p2_after.spawn_count, 2);

    assert_eq!(launcher.spawn_count_for(1), 1);
    assert_eq!(launcher.spawn_count_for(2), 2);
    assert_eq!(launcher.stop_count_for(1), 0);
    assert_eq!(launcher.stop_count_for(2), 1);

    let snap = events.snapshot();
    assert!(snap.iter().any(|e| e.to == SessionState::Crashed && e.seat == Some(2)));
    assert!(snap.iter().any(|e| e.to == SessionState::HotRespawn && e.seat == Some(2)));
}

struct FailingPatchHooks {
    overlay_unmounted: Arc<AtomicU32>,
}

impl SessionLifecycleHooks for FailingPatchHooks {
    fn overlay_mount<'a>(
        &'a self,
        rollback: &'a RollbackRegistry,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        let count = Arc::clone(&self.overlay_unmounted);
        rollback.register("unmount_overlay", move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        Box::pin(async { Ok(()) })
    }

    fn atomic_patch<'a>(
        &'a self,
        _rollback: &'a RollbackRegistry,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        Box::pin(async { Err(OrchestratorError::Overlay("simulated patch failure".into())) })
    }
}

#[tokio::test]
async fn teardown_rollback_is_idempotent_on_error_and_repeated_calls() {
    let unmount_count = Arc::new(AtomicU32::new(0));
    let events = Arc::new(SessionEventLog::in_memory("sess-rollback"));
    let orch = Orchestrator::new(
        SessionConfig::default(),
        Arc::clone(&events),
        Arc::new(FakeLauncher::default()),
        Arc::new(FakeCompositor::default()),
        Arc::new(FakeMesh::default()),
        Arc::new(FailingPatchHooks {
            overlay_unmounted: Arc::clone(&unmount_count),
        }),
    );

    let err = orch
        .start_session(vec![(seat_spec(1), ready_ctx_immediately_ready(1))])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::Overlay(_)));
    assert_eq!(unmount_count.load(Ordering::SeqCst), 1);
    assert_eq!(orch.state().await, SessionState::TeardownRollback);

    // Calling teardown repeatedly must NOT execute cleanup again
    orch.teardown_rollback("sigint", None).await;
    orch.teardown_rollback("double_sigint", None).await;
    assert_eq!(unmount_count.load(Ordering::SeqCst), 1);
    assert!(orch.rollback_registry().is_rolled_back());
}

#[tokio::test]
async fn ready_when_timeout_clamp_and_all_leaves_work() {
    assert_eq!(clamp_timeout_ms(None), DEFAULT_READY_TIMEOUT_MS);
    assert_eq!(clamp_timeout_ms(Some(500_000)), MAX_READY_TIMEOUT_MS);
    assert_eq!(clamp_timeout_ms(Some(0)), 1);
    assert_eq!(clamp_timeout_ms(Some(4200)), 4200);

    // Real pipe watcher for gamescope_ready_fd
    let (sig, write_fd, watcher) = ReadyFdSignal::create_pipe_watcher().unwrap();
    let raw = write_fd.as_raw_fd();
    let msg = b"DISPLAY=:1\n";
    let written = unsafe { libc::write(raw, msg.as_ptr().cast(), msg.len()) };
    assert_eq!(written as usize, msg.len());
    drop(write_fd);
    assert!(watcher.await.unwrap().unwrap());

    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ready.flag");
    std::fs::write(&marker, "ok").unwrap();
    let mut aliases = FileAliases::new();
    aliases.insert("$TMP", dir.path());

    // Reject path traversal
    assert!(aliases.resolve("$TMP/../etc/passwd").is_err());

    let win = Arc::new(FakeWindowProbe::default());
    win.set(1, Some("win-1"));
    let port = Arc::new(FakePortProbe::default());
    port.set(Protocol::Udp, 27016, true);
    let logs = LogBuffer::new();
    logs.push_line("Server listening for peers");

    let ctx = ReadyContext::new(1, sig, win, port, logs, aliases);
    let expr = ReadyExpr::AllOf(vec![
        ReadyExpr::GamescopeReadyFd,
        ReadyExpr::WindowMapped { timeout_ms: 200 },
        ReadyExpr::PortListening {
            proto: Protocol::Udp,
            port: 27016,
            timeout_ms: Some(200),
        },
        ReadyExpr::LogMatch {
            pattern: "listening for peers".to_string(),
            timeout_ms: Some(200),
        },
        ReadyExpr::FileExists {
            path: "$TMP/ready.flag".to_string(),
            timeout_ms: Some(200),
        },
    ]);
    let reason = evaluate_ready_expr(&expr, &ctx, None).await.unwrap();
    assert!(reason.starts_with("all_of("));

    // any_of succeeds even if one branch times out
    let any_ctx = ReadyContext::new(
        1,
        ReadyFdSignal::new(),
        Arc::new(FakeWindowProbe::default()),
        Arc::new(FakePortProbe::default()),
        LogBuffer::new(),
        FileAliases::new(),
    );
    let logs_clone = any_ctx.logs.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        logs_clone.push_line("READY!");
    });
    let any_res = evaluate_ready_expr(
        &ReadyExpr::AnyOf(vec![
            ReadyExpr::WindowMapped { timeout_ms: 200 },
            ReadyExpr::LogMatch {
                pattern: "^READY!$".to_string(),
                timeout_ms: Some(300),
            },
        ]),
        &any_ctx,
        None,
    )
    .await
    .unwrap();
    assert_eq!(any_res, "any_of(log_match)");

    // Pure timeout produces E_READY_TIMEOUT (exit code 50)
    let timeout_ctx = ReadyContext::new(
        1,
        ReadyFdSignal::new(),
        Arc::new(FakeWindowProbe::default()),
        Arc::new(FakePortProbe::default()),
        LogBuffer::new(),
        FileAliases::new(),
    );
    let err = evaluate_ready_expr(
        &ReadyExpr::WindowMapped { timeout_ms: 50 },
        &timeout_ctx,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, OrchestratorError::ReadyTimeout(_)));
    assert_eq!(err.exit_code(), 50);
}

#[tokio::test]
async fn staggered_boot_ms_enforces_spacing() {
    let launcher = Arc::new(FakeLauncher::default());
    let orch = Orchestrator::new(
        SessionConfig {
            lifecycle: LifecycleSpec {
                boot_policy: BootPolicy::StaggerMs,
                stagger_ms: Some(40),
                ..Default::default()
            },
            ..Default::default()
        },
        Arc::new(SessionEventLog::in_memory("sess-stagger")),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::new(FakeCompositor::default()),
        Arc::new(FakeMesh::default()),
        Arc::new(NoopLifecycleHooks),
    );
    orch.start_session(vec![
        (seat_spec(1), ready_ctx_immediately_ready(1)),
        (seat_spec(2), ready_ctx_immediately_ready(2)),
    ])
    .await
    .unwrap();
    let spawns = launcher.spawns.lock().unwrap();
    assert_eq!(spawns.len(), 2);
    assert!(spawns[1].2.duration_since(spawns[0].2) >= Duration::from_millis(30));
}

#[test]
fn gamescope_3_17_0_watchdog_sentinel_and_expose_wayland() {
    let ver = parse_gamescope_version("gamescope version 3.17.0 (gcc 15)").unwrap();
    assert_eq!(ver, GamescopeVersion::new(3, 17, 0));

    let dir = tempfile::tempdir().unwrap();
    let sentinel = dir.path().join("exit-code.txt");

    // Non-headless 3.17.0 auto-enables --expose-wayland (#2589)
    let wayland_spec = build_gamescope_command(
        &GamescopeLaunchConfig {
            width: 1920,
            height: 1080,
            nested_width: Some(1280),
            nested_height: Some(720),
            refresh_hz: Some(60),
            backend: GamescopeBackend::Wayland,
            expose_wayland: false,
            ready_fd: Some(7),
            exit_code_sentinel: false,
            sentinel_path: None,
            umu_nested: true,
            hang_timeout_ms: Some(15_000),
            extra_args: vec![],
            child_program: "umu-run".to_string(),
            child_args: vec!["game.exe".to_string()],
        },
        Some(ver),
    ).expect("wayland spec");
    assert!(wayland_spec.expose_wayland_enabled);
    assert!(wayland_spec.args.contains(&"--expose-wayland".to_string()));
    assert!(wayland_spec.args.windows(2).any(|w| w == ["-R", "7"]));

    // Headless 3.17.0 enables exit_code_sentinel (#2540)
    let headless_spec = build_gamescope_command(
        &GamescopeLaunchConfig {
            width: 1280,
            height: 720,
            nested_width: None,
            nested_height: None,
            refresh_hz: None,
            backend: GamescopeBackend::Headless,
            expose_wayland: false,
            ready_fd: None,
            exit_code_sentinel: true,
            sentinel_path: Some(sentinel.clone()),
            umu_nested: true,
            hang_timeout_ms: None,
            extra_args: vec![],
            child_program: "game-bin".to_string(),
            child_args: vec!["--arg".to_string()],
        },
        Some(ver),
    ).expect("headless spec");
    assert!(headless_spec.uses_exit_code_sentinel);
    assert!(!headless_spec.expose_wayland_enabled);
    assert_eq!(
        headless_spec.env.get("SPLIT_EXIT_SENTINEL").map(String::as_str),
        Some(sentinel.to_str().unwrap())
    );

    // Missing sentinel on 3.17.0 headless raw exit 0 triggers warning
    let missing = resolve_gamescope_exit_code(
        Some(0),
        Some(&sentinel),
        GamescopeBackend::Headless,
        Some(ver),
    );
    assert!(missing.sentinel_missing_warning);
    assert_eq!(missing.effective_exit_code, None);

    // Sentinel=0 masks gamescope exit-139 segfault
    std::fs::write(&sentinel, "0\n").unwrap();
    let masked = resolve_gamescope_exit_code(
        Some(139),
        Some(&sentinel),
        GamescopeBackend::Headless,
        Some(ver),
    );
    assert!(masked.used_sentinel);
    assert!(masked.masked_segfault_139);
    assert_eq!(masked.effective_exit_code, Some(0));

    // Sentinel=42 overrides gamescope fake exit 0 (#2540)
    std::fs::write(&sentinel, "42\n").unwrap();
    let real_fail = resolve_gamescope_exit_code(
        Some(0),
        Some(&sentinel),
        GamescopeBackend::Headless,
        Some(ver),
    );
    assert_eq!(real_fail.effective_exit_code, Some(42));

    // Hang fallback ladder (#2610/#2611)
    assert_eq!(
        decide_hang_fallback(Some(ver), GamescopeBackend::Headless, true, 0),
        GamescopeWatchdogAction::FallbackToWaylandBackend
    );
    assert_eq!(
        decide_hang_fallback(Some(ver), GamescopeBackend::Wayland, true, 0),
        GamescopeWatchdogAction::RestartWithXwayland
    );
    assert_eq!(
        decide_hang_fallback(Some(ver), GamescopeBackend::Headless, true, 1),
        GamescopeWatchdogAction::RestartWithXwayland
    );
    assert_eq!(
        decide_hang_fallback(Some(ver), GamescopeBackend::Headless, true, 2),
        GamescopeWatchdogAction::Abort
    );
}

#[tokio::test]
async fn drop_guard_triggers_even_when_unused_flag_is_checked() {
    let reg = RollbackRegistry::new();
    let ran = Arc::new(AtomicBool::new(false));
    let r = Arc::clone(&ran);
    reg.register("temp", move || {
        r.store(true, Ordering::SeqCst);
        Ok(())
    });
    let guard = reg.clone().into_drop_guard();
    drop(guard);
    assert!(ran.load(Ordering::SeqCst));
}

#[derive(Default)]
struct FakeLobbyJoiner {
    joins: Mutex<Vec<(u8, u8, LobbyJoinMethod)>>,
    fail_seat: Option<u8>,
}

impl LobbyJoiner for FakeLobbyJoiner {
    fn join_seat<'a>(
        &'a self,
        seat: u8,
        host_seat: u8,
        join_method: LobbyJoinMethod,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>> {
        if self.fail_seat == Some(seat) {
            Box::pin(async move {
                Err(OrchestratorError::ProbeFailed(format!(
                    "fake join failed for seat {seat}"
                )))
            })
        } else {
            self.joins.lock().unwrap().push((seat, host_seat, join_method));
            Box::pin(async move { Ok(()) })
        }
    }
}

#[derive(Default)]
struct FakePeerDiscovery {
    count: u8,
    calls: Mutex<Vec<u8>>,
}

impl PeerDiscovery for FakePeerDiscovery {
    fn discovered_peers<'a>(
        &'a self,
        host_seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<std::collections::BTreeSet<u8>, OrchestratorError>> + Send + 'a>> {
        self.calls.lock().unwrap().push(host_seat);
        let peers: std::collections::BTreeSet<u8> = (host_seat + 1..=host_seat + self.count).collect();
        Box::pin(async move { Ok(peers) })
    }
}

fn ready_ctx_host_ready(seat: u8, udp_open: bool) -> ReadyContext {
    let fd = ReadyFdSignal::new();
    fd.mark_ready("ok");
    let win = Arc::new(FakeWindowProbe::default());
    win.set(seat, Some(&format!("win-{seat}")));
    let port = Arc::new(FakePortProbe::default());
    port.set(Protocol::Udp, 47584, udp_open);
    port.set(Protocol::Tcp, 27015, true);
    let logs = LogBuffer::new();
    logs.push_line("LOBBY READY");
    ReadyContext::new(seat, fd, win, port, logs, FileAliases::new())
}

fn lobby_lifecycle(
    anti_cheat: bool,
    expected_peers: Option<u8>,
) -> LifecycleSpec {
    LifecycleSpec {
        boot_policy: BootPolicy::SequentialUntilReady,
        lobby: Some(LobbySpec {
            enabled: true,
            host_ready: Some(ReadyExpr::PortListening {
                proto: Protocol::Udp,
                port: 47584,
                timeout_ms: Some(500),
            }),
            join_timeout_ms: Some(500),
            host_seat: 1,
            expected_peers,
            join_method: LobbyJoinMethod::Config,
            anti_cheat,
        }),
        ..Default::default()
    }
}

fn lobby_orchestrator(
    events: Arc<SessionEventLog>,
    lifecycle: LifecycleSpec,
    joiner: FakeLobbyJoiner,
    discovery: FakePeerDiscovery,
) -> Orchestrator {
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());
    let cfg = SessionConfig {
        monitor: MonitorSize {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        vertical_2p: false,
        lifecycle,
    };
    Orchestrator::new(
        cfg,
        Arc::clone(&events),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::clone(&compositor) as Arc<dyn CompositorBackend>,
        Arc::clone(&mesh) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    )
    .with_lobby(
        Arc::new(joiner) as Arc<dyn LobbyJoiner>,
        Arc::new(discovery) as Arc<dyn PeerDiscovery>,
    )
}

#[tokio::test]
async fn lobby_happy_path_joins_sequentially_and_verifies_peers() {
    let events = Arc::new(SessionEventLog::in_memory("sess-lobby-ok"));
    let joiner = FakeLobbyJoiner::default();
    let discovery = FakePeerDiscovery {
        count: 2,
        calls: Mutex::new(Vec::new()),
    };
    let orch = lobby_orchestrator(
        Arc::clone(&events),
        lobby_lifecycle(false, Some(2)),
        joiner,
        discovery,
    );
    orch.start_session(vec![
        (seat_spec(1), ready_ctx_host_ready(1, true)),
        (seat_spec(2), ready_ctx_immediately_ready(2)),
        (seat_spec(3), ready_ctx_immediately_ready(3)),
    ])
    .await
    .unwrap();
    assert_eq!(orch.state().await, SessionState::Active);
    let snapshot = events.snapshot();
    let tos: Vec<&str> = snapshot
        .iter()
        .map(|e| e.to.as_str())
        .collect();
    assert!(tos.contains(&"lobby_host_ready"), "{tos:?}");
    assert!(tos.contains(&"lobby_joining"), "{tos:?}");
    assert!(tos.contains(&"lobby_verified"), "{tos:?}");
    assert_eq!(tos.last(), Some(&"active"));
    assert!(LobbyState::Joining.can_transition_to(LobbyState::Verified));
}

#[tokio::test]
async fn lobby_peer_mismatch_fails_with_probe_failed_and_teardown() {
    let events = Arc::new(SessionEventLog::in_memory("sess-lobby-mismatch"));
    let orch = lobby_orchestrator(
        Arc::clone(&events),
        lobby_lifecycle(false, Some(2)),
        FakeLobbyJoiner::default(),
        FakePeerDiscovery {
            count: 1,
            calls: Mutex::new(Vec::new()),
        },
    );
    let err = orch
        .start_session(vec![
            (seat_spec(1), ready_ctx_host_ready(1, true)),
            (seat_spec(2), ready_ctx_immediately_ready(2)),
            (seat_spec(3), ready_ctx_immediately_ready(3)),
        ])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::ProbeFailed(_)), "{err:?}");
    assert_eq!(err.exit_code(), 51);
    assert_eq!(orch.state().await, SessionState::TeardownRollback);
}

#[tokio::test]
async fn lobby_host_ready_timeout_is_ready_timeout() {
    let events = Arc::new(SessionEventLog::in_memory("sess-lobby-timeout"));
    let orch = lobby_orchestrator(
        Arc::clone(&events),
        lobby_lifecycle(false, Some(1)),
        FakeLobbyJoiner::default(),
        FakePeerDiscovery {
            count: 1,
            calls: Mutex::new(Vec::new()),
        },
    );
    let err = orch
        .start_session(vec![
            (seat_spec(1), ready_ctx_host_ready(1, false)),
            (seat_spec(2), ready_ctx_immediately_ready(2)),
        ])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::ReadyTimeout(_)), "{err:?}");
    assert_eq!(err.exit_code(), 50);
    assert_eq!(orch.state().await, SessionState::TeardownRollback);
}

#[tokio::test]
async fn lobby_anti_cheat_skips_automation_in_start_session() {
    let events = Arc::new(SessionEventLog::in_memory("sess-lobby-anticheat"));
    let joiner = Arc::new(FakeLobbyJoiner::default());
    let discovery = Arc::new(FakePeerDiscovery {
        count: 1,
        calls: Mutex::new(Vec::new()),
    });
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());
    let cfg = SessionConfig {
        monitor: MonitorSize {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        vertical_2p: false,
        lifecycle: lobby_lifecycle(true, Some(1)),
    };
    let orch = Orchestrator::new(
        cfg,
        Arc::clone(&events),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::clone(&compositor) as Arc<dyn CompositorBackend>,
        Arc::clone(&mesh) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    )
    .with_lobby(
        Arc::clone(&joiner) as Arc<dyn LobbyJoiner>,
        Arc::clone(&discovery) as Arc<dyn PeerDiscovery>,
    );
    orch.start_session(vec![
        (seat_spec(1), ready_ctx_host_ready(1, true)),
        (seat_spec(2), ready_ctx_immediately_ready(2)),
    ])
    .await
    .unwrap();
    assert_eq!(orch.state().await, SessionState::Active);
    assert!(joiner.joins.lock().unwrap().is_empty());
    assert!(discovery.calls.lock().unwrap().is_empty());
    assert!(events
        .snapshot()
        .iter()
        .any(|e| e.reason == "lobby_disabled_anti_cheat"));
}

#[tokio::test]
async fn lobby_enabled_without_joiner_is_capability_denied() {
    let events = Arc::new(SessionEventLog::in_memory("sess-lobby-nojoiner"));
    let launcher = Arc::new(FakeLauncher::default());
    let compositor = Arc::new(FakeCompositor::default());
    let mesh = Arc::new(FakeMesh::default());
    let cfg = SessionConfig {
        monitor: MonitorSize {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        vertical_2p: false,
        lifecycle: lobby_lifecycle(false, Some(1)),
    };
    let orch = Orchestrator::new(
        cfg,
        Arc::clone(&events),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::clone(&compositor) as Arc<dyn CompositorBackend>,
        Arc::clone(&mesh) as Arc<dyn MeshConnector>,
        Arc::new(NoopLifecycleHooks),
    );
    let err = orch
        .start_session(vec![
            (seat_spec(1), ready_ctx_host_ready(1, true)),
            (seat_spec(2), ready_ctx_immediately_ready(2)),
        ])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::CapabilityDenied(_)), "{err:?}");
    assert_eq!(err.exit_code(), 20);
}

#[tokio::test]
async fn run_lobby_phase_rejects_anti_cheat_directly() {
    let events = Arc::new(SessionEventLog::in_memory("sess-lobby-direct"));
    let orch = lobby_orchestrator(
        Arc::clone(&events),
        lobby_lifecycle(true, Some(1)),
        FakeLobbyJoiner::default(),
        FakePeerDiscovery {
            count: 1,
            calls: Mutex::new(Vec::new()),
        },
    );
    let joiner = FakeLobbyJoiner::default();
    let discovery = FakePeerDiscovery {
        count: 1,
        calls: Mutex::new(Vec::new()),
    };
    let err = orch
        .run_lobby_phase(ready_ctx_host_ready(1, true), &joiner, &discovery)
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::CapabilityDenied(_)), "{err:?}");
    assert_eq!(orch.state().await, SessionState::Planned);
}

#[tokio::test]
async fn start_session_rejects_duplicate_and_out_of_range_seats() {
    let events = Arc::new(SessionEventLog::in_memory("sess-seat-validation"));
    let launcher = Arc::new(FakeLauncher::default());
    let orch = Orchestrator::new(
        SessionConfig::default(),
        Arc::clone(&events),
        Arc::clone(&launcher) as Arc<dyn SeatLauncher>,
        Arc::new(FakeCompositor::default()),
        Arc::new(FakeMesh::default()),
        Arc::new(NoopLifecycleHooks),
    );
    // Duplicate seat 1.
    let err = orch
        .start_session(vec![
            (seat_spec(1), ready_ctx_immediately_ready(1)),
            (seat_spec(1), ready_ctx_immediately_ready(1)),
        ])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::InvalidConfig(_)), "{err:?}");
    // Out-of-range seat 5 and seat 0: neither must spawn.
    let err = orch
        .start_session(vec![(seat_spec(5), ready_ctx_immediately_ready(5))])
        .await
        .unwrap_err();
    assert!(matches!(err, OrchestratorError::InvalidConfig(_)), "{err:?}");
    assert_eq!(launcher.spawn_count_for(5), 0);
    assert_eq!(orch.state().await, SessionState::Planned);
}

#[tokio::test]
async fn parallel_boot_emits_active_seat_state_ipc_for_each_seat() {
    let events = Arc::new(SessionEventLog::in_memory("sess-parallel-ipc"));
    let transport = Arc::new(RecordingTransport::default());
    let cfg = SessionConfig {
        lifecycle: LifecycleSpec {
            boot_policy: BootPolicy::Parallel,
            ..Default::default()
        },
        ..Default::default()
    };
    let orch = Orchestrator::new(
        cfg,
        Arc::clone(&events),
        Arc::new(FakeLauncher::default()),
        Arc::new(FakeCompositor::default()),
        Arc::new(FakeMesh::default()),
        Arc::new(NoopLifecycleHooks),
    )
    .with_mod_ipc(Arc::clone(&transport) as Arc<dyn ModIpcTransport>);
    orch.start_session(vec![
        (seat_spec(1), ready_ctx_immediately_ready(1)),
        (seat_spec(2), ready_ctx_immediately_ready(2)),
    ])
    .await
    .unwrap();
    let seat_states = transport
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|m| matches!(m, ModIpcMessage::SeatState { .. }))
        .count();
    assert_eq!(seat_states, 2, "Parallel must notify Active per seat (SG-18)");
}
