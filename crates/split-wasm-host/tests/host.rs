// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg(feature = "wasm-hooks")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use split_wasm_host::host::{
    HostOptions, HostState, SeatContext, TileRect, run_hook,
    splitgames::handler::host_fs_and_patch::Host as FsHost,
    splitgames::handler::host_net::Host as NetHost,
};
use split_wasm_host::limits::{HookKind, MAX_MEMORY_BYTES};
use split_wasm_host::policy::Policy;
use wasmtime::{Config, Engine, Store, StoreLimitsBuilder};

fn state_with_tmp(dir: &std::path::Path) -> HostState {
    HostState {
        policy: Policy::default().with_extra_read(&["tmp".into()]).with_extra_write(&["tmp".into()]),
        alias_roots: BTreeMap::from([("tmp".into(), dir.to_path_buf())]),
        audit: Vec::new(),
        peer_ips: Vec::new(),
        limits: StoreLimitsBuilder::new().memory_size(MAX_MEMORY_BYTES).build(),
        table: wasmtime::component::ResourceTable::new(),
        wasi: wasmtime_wasi::WasiCtx::builder().build(),
    }
}

#[test]
fn host_fs_read_write_exists_and_policy_denied() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut state = state_with_tmp(dir.path());
    let write = FsHost::write_bytes(&mut state, "tmp".into(), "a.txt".into(), b"hello".to_vec())
        .expect("write ok");
    assert!(matches!(write, Ok(())));
    let read = FsHost::read_bytes(&mut state, "tmp".into(), "a.txt".into()).expect("read ok");
    assert_eq!(read.unwrap(), b"hello".to_vec());
    let exists = FsHost::exists(&mut state, "tmp".into(), "a.txt".into()).expect("exists ok");
    assert!(exists.unwrap());
    // Traversal is policy-denied, not an I/O error.
    let denied = FsHost::read_bytes(&mut state, "tmp".into(), "../escape".into()).expect("denied");
    assert!(matches!(denied, Err(split_wasm_host::host::HostError::PolicyDenied(_))));
    // Unknown alias is policy-denied.
    let denied2 = FsHost::read_bytes(&mut state, "bogus".into(), "a.txt".into()).expect("denied2");
    assert!(matches!(denied2, Err(split_wasm_host::host::HostError::PolicyDenied(_))));
}

#[test]
fn host_patch_and_net_gates() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut state = state_with_tmp(dir.path());
    std::fs::write(dir.path().join("cfg.ini"), "[Video]\nWidth = 800\n").expect("seed ini");
    // Patch is denied without the patch-ast capability.
    let denied = FsHost::patch_ini(
        &mut state,
        "tmp".into(),
        "cfg.ini".into(),
        "Video".into(),
        "Width".into(),
        "1920".into(),
    )
    .expect("patch denied");
    assert!(matches!(denied, Err(split_wasm_host::host::HostError::PolicyDenied(_))));
    // peer-ips is denied without a virtual-LAN network mode.
    let net = NetHost::peer_ips(&mut state).expect("net denied");
    assert!(matches!(net, Err(split_wasm_host::host::HostError::PolicyDenied(_))));
}

#[test]
fn limits_are_as_specified() {
    assert_eq!(MAX_MEMORY_BYTES, 64 * 1024 * 1024);
    assert_eq!(HookKind::BeforeLaunch.budget(), (5_000, 5_000_000));
    assert_eq!(HookKind::OnReady.budget(), (60_000, 50_000_000));
    assert_eq!(HookKind::OnSeatResized.budget(), (3_000, 3_000_000));
    assert_eq!(HookKind::OnTeardown.budget(), (5_000, 5_000_000));
    assert!(HookKind::OnReady.is_async());
    assert!(!HookKind::BeforeLaunch.is_async());
}

#[test]
fn unsigned_plugin_is_rejected_without_lock() {
    let dir = tempfile::tempdir().expect("tempdir");
    let plugin = dir.path().join("plugin.wasm");
    std::fs::write(&plugin, b"\0asm\x01\0\0\0").expect("write plugin");
    let result = run_hook(HostOptions {
        plugin,
        hook: HookKind::BeforeLaunch,
        ctx: SeatContext {
            session_id: "test".into(),
            seat: 1,
            total_seats: 1,
            player_name: String::new(),
            steam_id: 0,
            virtual_ip: None,
            hostname: String::new(),
            tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
            is_remote: false,
            build_id: None,
            options: vec![],
        },
        tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
        policy: Policy::default(),
        alias_roots: BTreeMap::new(),
        peer_ips: vec![],
        recipe_lock: None,
        allow_unsigned: false,
        fuel_override: None,
    });
    assert!(matches!(
        result,
        Err(split_wasm_host::error::WasmHostError::Unsigned)
    ));
}

#[test]
fn core_module_fuel_trap_and_memory_cap() {
    let mut config = Config::new();
    config.consume_fuel(true);
    let engine = Engine::new(&config).expect("engine");
    let module = wasmtime::Module::new(&engine, "(module (func (export \"loop\") (loop br 0)))").expect("module");
    let state = HostState {
        policy: Policy::default(),
        alias_roots: BTreeMap::new(),
        audit: Vec::new(),
        peer_ips: Vec::new(),
        limits: StoreLimitsBuilder::new().memory_size(MAX_MEMORY_BYTES).build(),
        table: wasmtime::component::ResourceTable::new(),
        wasi: wasmtime_wasi::WasiCtx::builder().build(),
    };
    let mut store = Store::new(&engine, state);
    store.limiter(|state| &mut state.limits);
    store.set_fuel(10_000).expect("fuel");
    let instance = wasmtime::Instance::new(&mut store, &module, &[]).expect("instance");
    let func = instance.get_func(&mut store, "loop").expect("func");
    let start = Instant::now();
    let mut results: Vec<wasmtime::Val> = Vec::new();
    let result = func.call(&mut store, &[], &mut results);
    assert!(result.is_err(), "infinite loop must trap on fuel exhaustion");
    assert!(start.elapsed().as_millis() < 500, "fuel trap must be fast");
    // Memory above 64 MiB is rejected by the limiter.
    let big = wasmtime::Memory::new(
        &mut store,
        wasmtime::MemoryType::new(16 * 1024 + 1, None).expect("memory type"),
    );
    assert!(big.is_err(), "memory above 64 MiB must be rejected");
}

fn build_guest(name: &str) -> Option<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixture = manifest_dir
        .join("tests/fixtures")
        .join(name)
        .join("Cargo.toml");
    let output = Command::new("cargo")
        .arg("build")
        .arg("--target")
        .arg("wasm32-wasip2")
        .arg("--manifest-path")
        .arg(&fixture)
        .output();
    let Ok(output) = output else { return None };
    if !output.status.success() {
        eprintln!("guest build skipped (no wasm32-wasip2 target?): {name}");
        return None;
    }
    let wasm = fixture
        .parent()?
        .join("target/wasm32-wasip2/debug")
        .join(format!("wasm_host_test_{name}.wasm"));
    wasm.is_file().then_some(wasm)
}

fn ctx() -> SeatContext {
    SeatContext {
        session_id: "test".into(),
        seat: 1,
        total_seats: 1,
        player_name: String::new(),
        steam_id: 0,
        virtual_ip: None,
        hostname: String::new(),
        tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
        is_remote: false,
        build_id: None,
        options: vec![],
    }
}

#[test]
fn good_guest_before_launch_returns_patch() {
    let Some(plugin) = build_guest("good") else { return };
    let result = run_hook(HostOptions {
        plugin,
        hook: HookKind::BeforeLaunch,
        ctx: ctx(),
        tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
        policy: Policy::default(),
        alias_roots: BTreeMap::new(),
        peer_ips: vec![],
        recipe_lock: None,
        allow_unsigned: true,
        fuel_override: None,
    });
    let result = result.expect("good guest runs");
    assert_eq!(
        result.launch_patch.map(|p| p.extra_args),
        Some(vec!["--test".into()])
    );
}

#[test]
fn loop_guest_traps_fast_on_fuel() {
    let Some(plugin) = build_guest("loop") else { return };
    let start = Instant::now();
    let result = run_hook(HostOptions {
        plugin,
        hook: HookKind::BeforeLaunch,
        ctx: ctx(),
        tile: TileRect { x: 0, y: 0, width: 0, height: 0 },
        policy: Policy::default(),
        alias_roots: BTreeMap::new(),
        peer_ips: vec![],
        recipe_lock: None,
        allow_unsigned: true,
        fuel_override: Some(100_000),
    });
    assert!(result.is_err(), "loop guest must trap");
    // First-run compilation dominates; the fuel trap itself is immediate.
    assert!(start.elapsed().as_millis() < 10_000, "fuel trap must complete < 10 s");
}
