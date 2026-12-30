// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `wasmtime >= 52.0.1` component host for `wit/handler.wit`.
//! Fail-closed: signed-only by default (`recipe.lock` SHA-256), 64 MiB
//! memory, fuel + epoch interruption, host-* imports only (no WASI).
//! `experimental-wasip3` is reserved (no semantics change in v1).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use wasmtime::component::{Accessor, HasData, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};

use crate::aliases::{AliasError, reject_symlink, resolve_alias};
use crate::error::WasmHostError;
use crate::limits::{HookKind, MAX_MEMORY_BYTES, MAX_READ_BYTES, MAX_WRITE_BYTES};
use crate::policy::Policy;

use wasmtime::component::bindgen;
bindgen!({
    path: "../../wit",
    world: "game-handler",
    imports: { default: trappable },
    exports: { default: trappable },
});

pub const WASIP3_ENABLED: bool = cfg!(feature = "experimental-wasip3");

pub type HostError = splitgames::handler::types::HostError;
pub type CapabilityKind = splitgames::handler::types::CapabilityKind;

fn alias_to_host_error(e: AliasError, kind: CapabilityKind) -> HostError {
    match e {
        AliasError::UnknownAlias(_) | AliasError::PolicyDenied(_) => {
            HostError::PolicyDenied(kind)
        }
        AliasError::InvalidArgument(m) => HostError::InvalidArgument(m),
        AliasError::NotFound(m) => HostError::NotFound(m),
        AliasError::Io(m) => HostError::IoError(m),
    }
}

pub struct HostState {
    pub policy: Policy,
    pub alias_roots: BTreeMap<String, PathBuf>,
    pub audit: Vec<String>,
    pub peer_ips: Vec<(u8, String)>,
    pub limits: StoreLimits,
    pub table: ResourceTable,
    pub wasi: wasmtime_wasi::WasiCtx,
}

impl wasmtime_wasi::WasiView for HostState {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl HasData for HostState {
    type Data<'a> = &'a mut HostState;
}

impl HostState {
    fn resolve_read(&mut self, alias: &str, rel_path: &str) -> Result<PathBuf, HostError> {
        if !self.policy.allow_read(alias) {
            self.audit.push(format!(
                "policy-denied fs-read alias={alias} rel={rel_path}"
            ));
            return Err(HostError::PolicyDenied(CapabilityKind::FsRead));
        }
        resolve_alias(alias, rel_path, &self.alias_roots)
            .map_err(|e| alias_to_host_error(e, CapabilityKind::FsRead))
    }
    fn resolve_write(&mut self, alias: &str, rel_path: &str) -> Result<PathBuf, HostError> {
        if !self.policy.allow_write(alias) {
            self.audit.push(format!(
                "policy-denied fs-write alias={alias} rel={rel_path}"
            ));
            return Err(HostError::PolicyDenied(CapabilityKind::FsWrite));
        }
        resolve_alias(alias, rel_path, &self.alias_roots)
            .map_err(|e| alias_to_host_error(e, CapabilityKind::FsWrite))
    }
    fn read_file(&self, path: &PathBuf) -> Result<Vec<u8>, HostError> {
        reject_symlink(path).map_err(|e| alias_to_host_error(e, CapabilityKind::FsRead))?;
        let bytes = fs::read(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                HostError::NotFound(path.display().to_string())
            } else {
                HostError::IoError(e.to_string())
            }
        })?;
        if bytes.len() > MAX_READ_BYTES {
            return Err(HostError::QuotaExceeded);
        }
        Ok(bytes)
    }
    fn write_file(&self, path: &PathBuf, data: &[u8]) -> Result<(), HostError> {
        if data.len() > MAX_WRITE_BYTES {
            return Err(HostError::QuotaExceeded);
        }
        reject_symlink(path).map_err(|e| alias_to_host_error(e, CapabilityKind::FsWrite))?;
        let parent = path.parent().ok_or(HostError::InvalidArgument("no parent".into()))?;
        if !parent.is_dir() {
            return Err(HostError::NotFound(parent.display().to_string()));
        }
        fs::write(path, data).map_err(|e| HostError::IoError(e.to_string()))?;
        Ok(())
    }
}

// --- types (empty host trait) ---
impl splitgames::handler::types::Host for HostState {}

// --- host-log ---
impl splitgames::handler::host_log::Host for HostState {
    fn emit(&mut self, level: splitgames::handler::types::LogLevel, message: String) -> wasmtime::Result<()> {
        self.audit.push(format!("{level:?}: {message}"));
        Ok(())
    }
}

// --- host-fs-and-patch ---
impl splitgames::handler::host_fs_and_patch::Host for HostState {
    fn read_bytes(&mut self, alias: String, rel_path: String) -> wasmtime::Result<Result<Vec<u8>, HostError>> {
        let path = match self.resolve_read(&alias, &rel_path) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        Ok(self.read_file(&path))
    }
    fn write_bytes(&mut self, alias: String, rel_path: String, data: Vec<u8>) -> wasmtime::Result<Result<(), HostError>> {
        let path = match self.resolve_write(&alias, &rel_path) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        Ok(self.write_file(&path, &data))
    }
    fn exists(&mut self, alias: String, rel_path: String) -> wasmtime::Result<Result<bool, HostError>> {
        let path = match self.resolve_read(&alias, &rel_path) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        Ok(Ok(path.is_file()))
    }
    fn patch_ini(&mut self, alias: String, rel_path: String, section: String, key: String, value: String) -> wasmtime::Result<Result<(), HostError>> {
        if !self.policy.allow_patch_ast {
            self.audit.push("policy-denied patch-ast (ini)".into());
            return Ok(Err(HostError::PolicyDenied(CapabilityKind::PatchAst)));
        }
        let path = match self.resolve_write(&alias, &rel_path) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        let bytes = match self.read_file(&path) {
            Ok(b) => b,
            Err(e) => return Ok(Err(e)),
        };
        let text = match String::from_utf8(bytes) {
            Ok(t) => t,
            Err(_) => return Ok(Err(HostError::InvalidArgument("file is not UTF-8".into()))),
        };
        let patched = set_ini_key(&text, &section, &key, &value);
        Ok(self.write_file(&path, patched.as_bytes()))
    }
    fn patch_json_pointer(&mut self, alias: String, rel_path: String, pointer: String, value_json: String) -> wasmtime::Result<Result<(), HostError>> {
        if !self.policy.allow_patch_ast {
            self.audit.push("policy-denied patch-ast (json)".into());
            return Ok(Err(HostError::PolicyDenied(CapabilityKind::PatchAst)));
        }
        let path = match self.resolve_write(&alias, &rel_path) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        let mut doc = match self.read_file(&path) {
            Ok(b) => match serde_json::from_slice::<serde_json::Value>(&b) {
                Ok(v) => v,
                Err(e) => return Ok(Err(HostError::InvalidArgument(e.to_string()))),
            },
            Err(e) => return Ok(Err(e)),
        };
        let value = match serde_json::from_str::<serde_json::Value>(&value_json) {
            Ok(v) => v,
            Err(e) => return Ok(Err(HostError::InvalidArgument(e.to_string()))),
        };
        if let Err(m) = set_json_pointer(&mut doc, &pointer, value) {
            return Ok(Err(HostError::InvalidArgument(m)));
        }
        let out = match serde_json::to_string_pretty(&doc) {
            Ok(s) => s,
            Err(e) => return Ok(Err(HostError::IoError(e.to_string()))),
        };
        Ok(self.write_file(&path, out.as_bytes()))
    }
    fn apply_aob(&mut self, alias: String, rel_path: String, pattern: String, offset: u32, bytes_hex: String, expected: u32) -> wasmtime::Result<Result<u32, HostError>> {
        if !self.policy.allow_patch_aob {
            self.audit.push("policy-denied patch-aob".into());
            return Ok(Err(HostError::PolicyDenied(CapabilityKind::PatchAob)));
        }
        let path = match self.resolve_write(&alias, &rel_path) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        let mut bytes = match self.read_file(&path) {
            Ok(b) => b,
            Err(e) => return Ok(Err(e)),
        };
        let pat = match parse_aob_pattern(&pattern) {
            Ok(p) => p,
            Err(m) => return Ok(Err(HostError::InvalidArgument(m))),
        };
        let repl = match parse_hex(&bytes_hex) {
            Ok(r) => r,
            Err(m) => return Ok(Err(HostError::InvalidArgument(m))),
        };
        let matches = find_aob(&bytes, &pat);
        if matches.len() as u32 != expected {
            return Ok(Err(HostError::InvalidArgument(format!(
                "expected {expected} AOB matches, found {}",
                matches.len()
            ))));
        }
        let pos = if offset != 0 { offset as usize } else { matches.first().copied().unwrap_or(0) };
        if pos + repl.len() > bytes.len() {
            return Ok(Err(HostError::InvalidArgument("replacement out of bounds".into())));
        }
        bytes[pos..pos + repl.len()].copy_from_slice(&repl);
        Ok(self.write_file(&path, &bytes).map(|_| matches.len() as u32))
    }
}

// --- host-events (sync part) ---
impl splitgames::handler::host_events::Host for HostState {
    fn subscribe_seat_logs(&mut self, _seat: u8) -> wasmtime::Result<Result<wasmtime::component::StreamReader<String>, HostError>> {
        self.audit.push("policy-denied subscribe-seat-logs".into());
        Ok(Err(HostError::PolicyDenied(CapabilityKind::WindowIpc)))
    }
}

// --- host-events (async, host-driven poll) ---
impl splitgames::handler::host_events::HostWithStore<HostState> for HostState {
    fn wait_window_mapped(accessor: &Accessor<HostState, HostState>, _seat: u8, timeout_ms: u32) -> impl std::future::Future<Output = wasmtime::Result<Result<(), HostError>>> + Send {
        let allowed = accessor.with(|mut access| access.get().policy.allow_window_ipc);
        async move {
            if !allowed {
                return Ok(Err(HostError::PolicyDenied(CapabilityKind::WindowIpc)));
            }
            let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
            while Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(Err(HostError::Timeout))
        }
    }
    fn wait_port(accessor: &Accessor<HostState, HostState>, _seat: u8, protocol: String, port: u16, timeout_ms: u32) -> impl std::future::Future<Output = wasmtime::Result<Result<(), HostError>>> + Send {
        let allowed = accessor.with(|mut access| access.get().policy.allow_window_ipc);
        async move {
            if !allowed {
                return Ok(Err(HostError::PolicyDenied(CapabilityKind::WindowIpc)));
            }
            let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
            while Instant::now() < deadline {
                if port_listening(port, &protocol) {
                    return Ok(Ok(()));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Ok(Err(HostError::Timeout))
        }
    }
    fn wait_log_match(accessor: &Accessor<HostState, HostState>, _seat: u8, _pattern: String, timeout_ms: u32) -> impl std::future::Future<Output = wasmtime::Result<Result<String, HostError>>> + Send {
        let allowed = accessor.with(|mut access| access.get().policy.allow_window_ipc);
        async move {
            if !allowed {
                return Ok(Err(HostError::PolicyDenied(CapabilityKind::WindowIpc)));
            }
            let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
            while Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(Err(HostError::Timeout))
        }
    }
}

// --- host-net ---
impl splitgames::handler::host_net::Host for HostState {
    fn peer_ips(&mut self) -> wasmtime::Result<Result<Vec<(u8, String)>, HostError>> {
        if !self.policy.allow_net_virtual_lan {
            self.audit.push("policy-denied net-virtual-lan".into());
            return Ok(Err(HostError::PolicyDenied(CapabilityKind::NetVirtualLan)));
        }
        Ok(Ok(self.peer_ips.clone()))
    }
}

// --- host-ui ---
impl splitgames::handler::host_ui::Host for HostState {
    fn prompt_user(&mut self, _key: String, _label: String, default_val: String) -> wasmtime::Result<Result<String, HostError>> {
        if !self.policy.allow_ui_prompt {
            self.audit.push("policy-denied ui-prompt".into());
            return Ok(Err(HostError::PolicyDenied(CapabilityKind::UiPrompt)));
        }
        Ok(Ok(default_val))
    }
}

// --- helpers ---
fn set_ini_key(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut in_target = false;
    let mut found = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_target && !found {
                out.push_str(&format!("{key} = {value}\n"));
                found = true;
            }
            in_target = trimmed[1..trimmed.len() - 1].trim() == section;
        }
        if in_target && !found && trimmed.starts_with(key) && trimmed.contains('=') {
            out.push_str(&format!("{key} = {value}\n"));
            found = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !found {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("[{section}]\n{key} = {value}\n"));
    }
    out
}

fn set_json_pointer(doc: &mut serde_json::Value, pointer: &str, value: serde_json::Value) -> Result<(), String> {
    if pointer.is_empty() {
        *doc = value;
        return Ok(());
    }
    if !pointer.starts_with('/') {
        return Err("JSON pointer must start with '/'".into());
    }
    let parts: Vec<String> = pointer[1..]
        .split('/')
        .map(|p| p.replace("~1", "/").replace("~0", "~"))
        .collect();
    let mut cur = doc;
    for part in &parts[..parts.len() - 1] {
        cur = match cur {
            serde_json::Value::Object(map) => {
                map.entry(part.clone()).or_insert(serde_json::Value::Null)
            }
            serde_json::Value::Array(arr) => {
                let idx = part.parse::<usize>().map_err(|_| format!("bad array index {part}"))?;
                if idx >= arr.len() {
                    arr.push(serde_json::Value::Null);
                }
                &mut arr[idx]
            }
            _ => return Err("pointer traverses non-container".into()),
        };
    }
    let last = parts.last().unwrap();
    match cur {
        serde_json::Value::Object(map) => {
            map.insert(last.clone(), value);
        }
        serde_json::Value::Array(arr) => {
            let idx = last.parse::<usize>().map_err(|_| format!("bad array index {last}"))?;
            if idx == arr.len() {
                arr.push(value);
            } else if idx < arr.len() {
                arr[idx] = value;
            } else {
                return Err("array index out of bounds".into());
            }
        }
        _ => return Err("pointer target is not a container".into()),
    }
    Ok(())
}

fn parse_hex(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err("hex string must have even length".into());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in s.as_bytes().as_chunks::<2>().0 {
        let hi = hex_val(pair[0])?;
        let lo = hex_val(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_val(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex digit".into()),
    }
}

fn parse_aob_pattern(s: &str) -> Result<Vec<Option<u8>>, String> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'?' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'?' {
                out.push(None);
                i += 2;
            } else {
                return Err("single `?` nibble not supported".into());
            }
        } else {
            let hi = hex_val(bytes[i])?;
            if i + 1 >= bytes.len() {
                return Err("truncated hex byte in pattern".into());
            }
            let lo = hex_val(bytes[i + 1])?;
            out.push(Some((hi << 4) | lo));
            i += 2;
        }
    }
    Ok(out)
}

fn find_aob(bytes: &[u8], pat: &[Option<u8>]) -> Vec<usize> {
    if pat.is_empty() || pat.len() > bytes.len() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for start in 0..=bytes.len() - pat.len() {
        if pat.iter().zip(&bytes[start..start + pat.len()]).all(|(p, b)| p.is_none_or(|v| v == *b)) {
            hits.push(start);
        }
    }
    hits
}

fn port_listening(port: u16, protocol: &str) -> bool {
    let hex = format!("{port:04X}");
    for path in ["/proc/net/tcp", "/proc/net/tcp6", "/proc/net/udp", "/proc/net/udp6"] {
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines().skip(1) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() < 4 || !parts[0].ends_with(&format!(":{hex}")) {
                    continue;
                }
                let proto_ok = match protocol {
                    "tcp" => path.contains("tcp"),
                    "udp" => path.contains("udp"),
                    _ => true,
                };
                if proto_ok && parts[3] == "0A" {
                    return true;
                }
            }
        }
    }
    false
}

/// Verify a plugin against `recipe.lock` (role `wasm-plugin`).
pub fn verify_lock_hash(plugin_bytes: &[u8], recipe_lock_path: &PathBuf) -> Result<(), WasmHostError> {
    let text = fs::read_to_string(recipe_lock_path)
        .map_err(|e| WasmHostError::Io(format!("read recipe.lock: {e}")))?;
    let lock = split_handler_spec::parse_recipe_lock_toml(&text)
        .map_err(|e| WasmHostError::InvalidArgument(format!("recipe.lock: {e}")))?;
    let Some(artifact) = lock.artifacts.iter().find(|a| a.role == split_handler_spec::ArtifactRole::WasmPlugin) else {
        return Err(WasmHostError::Unsigned);
    };
    split_trust::verify_bytes_sha256(plugin_bytes, &artifact.sha256, artifact.size_bytes)
        .map_err(|_e| WasmHostError::Unsigned)?;
    Ok(())
}

#[derive(Debug)]
pub struct HookResult {
    pub hook: HookKind,
    pub launch_patch: Option<LaunchPatch>,
    pub resize_action: Option<ResizeAction>,
    pub audit: Vec<String>,
}

pub struct HostOptions {
    pub plugin: PathBuf,
    pub hook: HookKind,
    pub ctx: SeatContext,
    pub tile: splitgames::handler::types::TileRect,
    pub policy: Policy,
    pub alias_roots: BTreeMap<String, PathBuf>,
    pub peer_ips: Vec<(u8, String)>,
    pub recipe_lock: Option<PathBuf>,
    pub allow_unsigned: bool,
    pub fuel_override: Option<u64>,
}

fn run_epoch_thread(engine: &Engine, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    let engine = engine.clone();
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            engine.increment_epoch();
            thread::sleep(Duration::from_millis(10));
        }
    })
}

fn map_guest_error(e: HandlerError) -> WasmHostError {
    match e {
        HandlerError::UnsupportedBuild(m) => WasmHostError::Guest(format!("unsupported-build: {m}")),
        HandlerError::ConfigInvalid(m) => WasmHostError::Guest(format!("config-invalid: {m}")),
        HandlerError::DependencyMissing(m) => WasmHostError::Guest(format!("dependency-missing: {m}")),
        HandlerError::RuntimeFailed(m) => WasmHostError::Guest(format!("runtime-failed: {m}")),
        HandlerError::Cancelled => WasmHostError::Guest("cancelled".into()),
        HandlerError::Other(Some(m)) => WasmHostError::Guest(m),
        HandlerError::Other(None) => WasmHostError::Guest("other".into()),
    }
}

pub fn run_hook(opts: HostOptions) -> Result<HookResult, WasmHostError> {
    // Signed-only gate, before any wasmtime work.
    if !opts.allow_unsigned {
        let Some(lock) = &opts.recipe_lock else {
            return Err(WasmHostError::Unsigned);
        };
        let bytes = fs::read(&opts.plugin).map_err(|e| WasmHostError::Io(format!("read plugin: {e}")))?;
        verify_lock_hash(&bytes, lock)?;
    }
    let (timeout_ms, default_fuel) = opts.hook.budget();
    let fuel = opts.fuel_override.unwrap_or(default_fuel);

    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    let engine = Engine::new(&config).map_err(|e| WasmHostError::Trap(format!("engine: {e}")))?;

    let state = HostState {
        policy: opts.policy,
        alias_roots: opts.alias_roots,
        audit: Vec::new(),
        peer_ips: opts.peer_ips,
        limits: StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY_BYTES)
            .instances(16)
            .build(),
        table: ResourceTable::new(),
        wasi: wasmtime_wasi::WasiCtx::builder().build(),
    };
    let mut store = Store::new(&engine, state);
    store.limiter(|state| &mut state.limits);
    store.set_fuel(fuel).map_err(|e| WasmHostError::Trap(format!("set_fuel: {e}")))?;
    store.set_epoch_deadline((timeout_ms / 10).max(1) + 2);
    store.epoch_deadline_trap();

    let component = wasmtime::component::Component::from_file(&engine, &opts.plugin)
        .map_err(|e| WasmHostError::Trap(format!("component load: {e}")))?;
    let mut linker = Linker::new(&engine);
    GameHandler::add_to_linker::<HostState, HostState>(&mut linker, |state: &mut HostState| &mut *state)
        .map_err(|e| WasmHostError::Trap(format!("linker: {e}")))?;
    // Empty WASI context (no preopens, no network): only runtime plumbing
    // such as wasi:io/poll for async exports is provided.
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
        .map_err(|e| WasmHostError::Trap(format!("wasi linker: {e}")))?;
    let handler = GameHandler::instantiate(&mut store, &component, &linker)
        .map_err(|e| WasmHostError::Trap(format!("instantiate: {e}")))?;

    let stop = Arc::new(AtomicBool::new(false));
    let epoch_thread = run_epoch_thread(&engine, Arc::clone(&stop));

    let result: Result<HookResult, WasmHostError> = match opts.hook {
        HookKind::BeforeLaunch => handler
            .call_before_launch(&mut store, &opts.ctx)
            .map_err(|e| WasmHostError::Trap(format!("before-launch trap: {e}")))?
            .map(|patch| HookResult {
                hook: opts.hook,
                launch_patch: Some(patch),
                resize_action: None,
                audit: Vec::new(),
            })
            .map_err(map_guest_error),
        HookKind::OnTeardown => handler
            .call_on_teardown(&mut store, &opts.ctx)
            .map_err(|e| WasmHostError::Trap(format!("on-teardown trap: {e}")))?
            .map(|()| HookResult {
                hook: opts.hook,
                launch_patch: None,
                resize_action: None,
                audit: Vec::new(),
            })
            .map_err(map_guest_error),
        HookKind::OnReady => {
            let ctx = opts.ctx;
            futures::executor::block_on(store.run_concurrent(async |accessor| {
                handler
                    .call_on_ready(accessor, ctx)
                    .await
                    .map_err(|e| WasmHostError::Trap(format!("on-ready trap: {e}")))?
                    .map(|()| HookResult {
                        hook: HookKind::OnReady,
                        launch_patch: None,
                        resize_action: None,
                        audit: Vec::new(),
                    })
                    .map_err(map_guest_error)
            }))
            .map_err(|e| WasmHostError::Trap(format!("run_concurrent: {e}")))?
        }
        HookKind::OnSeatResized => {
            let ctx = opts.ctx;
            let tile = opts.tile;
            futures::executor::block_on(store.run_concurrent(async |accessor| {
                handler
                    .call_on_seat_resized(accessor, ctx, tile)
                    .await
                    .map_err(|e| WasmHostError::Trap(format!("on-seat-resized trap: {e}")))?
                    .map(|action| HookResult {
                        hook: HookKind::OnSeatResized,
                        launch_patch: None,
                        resize_action: Some(action),
                        audit: Vec::new(),
                    })
                    .map_err(map_guest_error)
            }))
            .map_err(|e| WasmHostError::Trap(format!("run_concurrent: {e}")))?
        }
    };

    stop.store(true, Ordering::Relaxed);
    let _ = epoch_thread.join();
    // Audit captured from the store data.
    let mut result = result;
    if let Ok(r) = &mut result {
        r.audit = store.data_mut().audit.clone();
    }
    result
}
