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

use split_handler_spec::{BootPolicy, LifecycleSpec, Protocol, ReadyExpr, RestartPolicy};
use split_orchestrator::{
    CompositorBackend, CrashOutcome, DEFAULT_READY_TIMEOUT_MS, FileAliases, GamescopeBackend,
    GamescopeLaunchConfig, GamescopeVersion, GamescopeWatchdogAction, LogBuffer,
    MAX_READY_TIMEOUT_MS, MeshConnector, MonitorSize, NoopLifecycleHooks, Orchestrator,
    OrchestratorError, PortProbe, ReadyContext, ReadyFdSignal, RollbackRegistry, SeatHandle,
    SeatLauncher, SeatSpec, SessionConfig, SessionEventLog, SessionLifecycleHooks, SessionState,
    TileRect, WindowProbe, build_gamescope_command, clamp_timeout_ms, decide_hang_fallback,
    evaluate_ready_expr, parse_gamescope_version, resolve_gamescope_exit_code,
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
    );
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
    );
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
