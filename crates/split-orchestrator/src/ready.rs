// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::future::Future;
use std::io::Read;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use regex::Regex;
use split_handler_spec::{Protocol, ReadyExpr};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout_at};

use crate::error::OrchestratorError;

/// Default timeout for `ready_when` leaves when omitted (Section 6.4).
pub const DEFAULT_READY_TIMEOUT_MS: u64 = 30_000;

/// Hard upper bound for any `ready_when` leaf timeout (Section 6.4).
pub const MAX_READY_TIMEOUT_MS: u64 = 180_000;

/// Internal poll interval for OS resources lacking portable async notification (`/proc/net`, fs).
const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(20);
const PROBE_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_READY_DEPTH: usize = 8;

/// Clamps an optional timeout into `1..=MAX_READY_TIMEOUT_MS`, defaulting to 30 seconds.
pub const fn clamp_timeout_ms(timeout_ms: Option<u64>) -> u64 {
    let raw = match timeout_ms {
        Some(v) => v,
        None => DEFAULT_READY_TIMEOUT_MS,
    };
    if raw == 0 {
        return 1;
    }
    if raw > MAX_READY_TIMEOUT_MS {
        MAX_READY_TIMEOUT_MS
    } else {
        raw
    }
}

/// Supported Wayland compositor backends for `window_mapped` detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositorKind {
    Kwin,
    Hyprland,
    Niri,
    GamescopeHeadless,
}

/// Async probe checking whether a seat's game window is mapped by the compositor.
pub trait WindowProbe: Send + Sync {
    fn is_window_mapped<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, OrchestratorError>> + Send + 'a>>;
}

/// Real external-command window probe supporting Hyprland (`hyprctl -j clients`),
/// niri (`niri msg -j windows`), and KWin/headless fallback (`/proc` or title hint).
pub struct SystemWindowProbe {
    pub kind: CompositorKind,
    pub match_tokens: BTreeMap<u8, String>,
}

impl SystemWindowProbe {
    pub fn new(kind: CompositorKind) -> Self {
        Self {
            kind,
            match_tokens: BTreeMap::new(),
        }
    }

    pub fn with_token(mut self, seat: u8, token: impl Into<String>) -> Self {
        self.match_tokens.insert(seat, token.into());
        self
    }

    fn token_for(&self, seat: u8) -> String {
        self.match_tokens
            .get(&seat)
            .cloned()
            .unwrap_or_else(|| format!("split-p{seat}"))
    }
}


/// Token match at a non-alphanumeric / `_` / `-` boundary, so `split-p1`
/// does not match `split-p10`.
fn token_boundary_match(value: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = value[start..].find(token) {
        let idx = start + pos;
        let before_ok = idx == 0 || !value.as_bytes()[idx - 1].is_ascii_alphanumeric() && value.as_bytes()[idx - 1] != b'_' && value.as_bytes()[idx - 1] != b'-';
        let end = idx + token.len();
        let after_ok = end >= value.len() || !value.as_bytes()[end].is_ascii_alphanumeric() && value.as_bytes()[end] != b'_' && value.as_bytes()[end] != b'-';
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

async fn run_probe_command(program: &str, args: &[&str]) -> Result<std::process::Output, OrchestratorError> {
    let out = tokio::time::timeout(
        PROBE_COMMAND_TIMEOUT,
        tokio::process::Command::new(program).args(args).output(),
    )
    .await
    .map_err(|_| OrchestratorError::ProbeFailed(format!("{program} probe timed out after 5s")))?;
    out.map_err(|e| OrchestratorError::io(format!("exec {program}"), e))
}

impl WindowProbe for SystemWindowProbe {
    fn is_window_mapped<'a>(
        &'a self,
        seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, OrchestratorError>> + Send + 'a>> {
        Box::pin(async move {
            let token = self.token_for(seat).to_ascii_lowercase();
            match self.kind {
                CompositorKind::Hyprland => {
                    let out = run_probe_command("hyprctl", &["-j", "clients"]).await?;
                    if !out.status.success() {
                        return Err(OrchestratorError::ProbeFailed(
                            "hyprctl -j clients exited non-zero".to_string(),
                        ));
                    }
                    let clients: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| {
                        OrchestratorError::ProbeFailed(format!("hyprctl -j clients JSON parse: {e}"))
                    })?;
                    if let Some(arr) = clients.as_array() {
                        for c in arr {
                            let class = c["class"].as_str().unwrap_or("").to_ascii_lowercase();
                            let title = c["title"].as_str().unwrap_or("").to_ascii_lowercase();
                            if (token_boundary_match(&class, &token)
                                || token_boundary_match(&title, &token))
                                && c["mapped"].as_bool().is_some_and(|m| m)
                            {
                                let id = c["address"]
                                    .as_str()
                                    .unwrap_or("hyprland-window")
                                    .to_string();
                                return Ok(Some(id));
                            }
                        }
                    }
                    Ok(None)
                }
                CompositorKind::Niri => {
                    let out = run_probe_command("niri", &["msg", "-j", "windows"]).await?;
                    if !out.status.success() {
                        return Err(OrchestratorError::ProbeFailed(
                            "niri msg -j windows exited non-zero".to_string(),
                        ));
                    }
                    let windows: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| {
                        OrchestratorError::ProbeFailed(format!("niri msg -j windows JSON parse: {e}"))
                    })?;
                    if let Some(arr) = windows.as_array() {
                        for w in arr {
                            let app_id = w["app_id"].as_str().unwrap_or("").to_ascii_lowercase();
                            let title = w["title"].as_str().unwrap_or("").to_ascii_lowercase();
                            if token_boundary_match(&app_id, &token) || token_boundary_match(&title, &token) {
                                let id = w["id"]
                                    .as_u64()
                                    .map(|n| n.to_string())
                                    .unwrap_or_else(|| "niri-window".to_string());
                                return Ok(Some(id));
                            }
                        }
                    }
                    Ok(None)
                }
                CompositorKind::Kwin => {
                    // No reliable non-interactive window-list D-Bus API
                    // (queryWindowInfo requires a user pick; supportInformation
                    // is a debug dump). Fail closed instead of matching a
                    // substring of that dump.
                    let _ = token;
                    Ok(None)
                }
                CompositorKind::GamescopeHeadless => {
                    // Headless gamescope signals readiness primarily via `-R` (`gamescope_ready_fd`).
                    Ok(None)
                }
            }
        })
    }
}

/// Async probe checking whether a TCP/UDP port is currently listening.
pub trait PortProbe: Send + Sync {
    fn is_port_listening<'a>(
        &'a self,
        proto: Protocol,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<bool, OrchestratorError>> + Send + 'a>>;
}

/// Real Linux `/proc/net/{tcp,udp}{,6}` + optional loopback TCP connect probe.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemPortProbe;

impl SystemPortProbe {
    fn proc_table_has_port(path: &str, port: u16, is_tcp: bool) -> Result<bool, OrchestratorError> {
        let contents = std::fs::read_to_string(path).map_err(|e| {
            OrchestratorError::ProbeFailed(format!("/proc/net read {path}: {e}"))
        })?;
        let target_hex = format!("{port:04X}");
        for line in contents.lines().skip(1) {
            let mut cols = line.split_whitespace();
            let _sl = cols.next();
            let Some(local_addr) = cols.next() else {
                continue;
            };
            let _rem_addr = cols.next();
            let Some(state) = cols.next() else {
                continue;
            };
            // TCP_LISTEN == "0A". UDP: only bound state "07" (not "01").
            let listening = if is_tcp {
                state.eq_ignore_ascii_case("0A")
            } else {
                state.eq_ignore_ascii_case("07")
            };
            if !listening {
                continue;
            }
            let Some((ip, port_hex)) = local_addr.rsplit_once(':') else {
                continue;
            };
            // Require a parseable local IP so malformed/foreign rows do not
            // create false positives.
            if ip.parse::<std::net::IpAddr>().is_err() {
                continue;
            }
            if port_hex.eq_ignore_ascii_case(&target_hex) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn proc_table_has_port_async(path: &str, port: u16, is_tcp: bool) -> Result<bool, OrchestratorError> {
        let path_owned = path.to_owned();
        tokio::task::spawn_blocking(move || Self::proc_table_has_port(&path_owned, port, is_tcp))
            .await
            .map_err(|e| OrchestratorError::ProbeFailed(format!("proc_table_has_port task failed: {e}")))?
    }
}

impl PortProbe for SystemPortProbe {
    fn is_port_listening<'a>(
        &'a self,
        proto: Protocol,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<bool, OrchestratorError>> + Send + 'a>> {
        Box::pin(async move {
            match proto {
                Protocol::Tcp => {
                    if Self::proc_table_has_port_async("/proc/net/tcp", port, true).await?
                        || Self::proc_table_has_port_async("/proc/net/tcp6", port, true).await?
                    {
                        return Ok(true);
                    }
                    // Direct loopback connect fallback handles container/user-netns edge cases.
                    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
                    let attempt =
                        tokio::time::timeout(Duration::from_millis(25), TcpStream::connect(addr))
                            .await;
                    Ok(matches!(attempt, Ok(Ok(_))))
                }
                Protocol::Udp => Ok(
                    Self::proc_table_has_port_async("/proc/net/udp", port, false).await?
                        || Self::proc_table_has_port_async("/proc/net/udp6", port, false).await?,
                ),
            }
        })
    }
}

/// Thread-safe, notification-driven log buffer for `log_match` probes.
/// Pushing a line wakes waiting futures immediately without polling sleeps.
#[derive(Clone, Default)]
pub struct LogBuffer {
    lines: Arc<Mutex<Vec<String>>>,
    notify: Arc<Notify>,
}

impl LogBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_line(&self, line: impl Into<String>) {
        let mut guard = self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.push(line.into());
        // Ring cap: drop oldest lines so a chatty child cannot OOM the waiter.
        if guard.len() > 1024 {
            let excess = guard.len() - 1024;
            guard.drain(..excess);
        }
        drop(guard);
        self.notify.notify_waiters();
    }

    pub fn find_match(&self, re: &Regex) -> Option<String> {
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|l| re.is_match(l))
            .cloned()
    }

    pub async fn wait_for_regex(
        &self,
        re: &Regex,
        deadline: Instant,
    ) -> Result<String, OrchestratorError> {
        loop {
            let notified = self.notify.notified();
            if let Some(hit) = self.find_match(re) {
                return Ok(hit);
            }
            match timeout_at(deadline, notified).await {
                Ok(()) => continue,
                Err(_) => {
                    return Err(OrchestratorError::ReadyTimeout(format!(
                        "log_match timed out waiting for /{}/",
                        re.as_str()
                    )));
                }
            }
        }
    }
}

/// Join handle returned by [`ReadyFdSignal::create_pipe_watcher`].
pub type ReadyFdWatcher = tokio::task::JoinHandle<Result<bool, OrchestratorError>>;

/// Real pipe-backed signal matching `gamescope -R <fd>` / `--ready-fd`.
#[derive(Clone)]
pub struct ReadyFdSignal {
    ready: Arc<std::sync::atomic::AtomicBool>,
    eof: Arc<std::sync::atomic::AtomicBool>,
    notify: Arc<Notify>,
    payload: Arc<Mutex<Option<String>>>,
}

impl Default for ReadyFdSignal {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadyFdSignal {
    pub fn new() -> Self {
        Self {
            ready: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            eof: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            notify: Arc::new(Notify::new()),
            payload: Arc::new(Mutex::new(None)),
        }
    }

    pub fn mark_ready(&self, payload: impl Into<String>) {
        *self
            .payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(payload.into());
        self.ready.store(true, std::sync::atomic::Ordering::Release);
        self.notify.notify_waiters();
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(std::sync::atomic::Ordering::Acquire)
    }

    pub async fn wait(&self, deadline: Instant) -> Result<String, OrchestratorError> {
        loop {
            let notified = self.notify.notified();
            if self.eof.load(std::sync::atomic::Ordering::Acquire) && !self.is_ready() {
                return Err(OrchestratorError::ReadyTimeout(
                    "gamescope_ready_fd EOF before readiness line".to_string(),
                ));
            }
            if self.is_ready() {
                let msg = self
                    .payload
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
                    .unwrap_or_else(|| "gamescope_ready_fd".to_string());
                return Ok(msg);
            }
            match timeout_at(deadline, notified).await {
                Ok(()) => continue,
                Err(_) => {
                    return Err(OrchestratorError::ReadyTimeout(
                        "gamescope_ready_fd timed out before child wrote readiness line".to_string(),
                    ));
                }
            }
        }
    }

    /// Creates a real OS pipe for `gamescope -R <write_fd>` and returns
    /// `(signal, write_fd_for_child, watcher_task)`.
    ///
    /// Note: The returned write `OwnedFd` should be passed to the child (with `O_CLOEXEC`
    /// cleared right before exec) and dropped in the parent after spawning so EOF is observed
    /// if the child exits before writing readiness.
    pub fn create_pipe_watcher() -> Result<(Self, OwnedFd, ReadyFdWatcher), OrchestratorError> {
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` is a valid 2-element stack array.
        let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
        if rc != 0 {
            return Err(OrchestratorError::io(
                "pipe2 for gamescope_ready_fd",
                std::io::Error::last_os_error(),
            ));
        }
        // SAFETY: `pipe2` returned two distinct open file descriptors owned by us.
        let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        // SAFETY: see above.
        let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };

        let signal = Self::new();
        let sig_clone = signal.clone();
        let handle = tokio::spawn(async move {
            // SAFETY: `read_fd` is a valid `OwnedFd` owned exclusively by this `AsyncFd`; it stays
            // open and refers to the same pipe read description for the entire lifetime of `async_fd`.
            let async_fd = unsafe { AsyncFd::register_with_interest(read_fd, Interest::READABLE) }
                .map_err(|e| OrchestratorError::io("register AsyncFd for ready_fd", e.into()))?;
            let mut buf = Vec::new();
            let mut chunk = [0u8; 256];
            loop {
                let mut guard = async_fd
                    .readable()
                    .await
                    .map_err(|e| OrchestratorError::io("wait readable ready_fd", e))?;
                match guard.try_io(|inner| {
                    let raw: RawFd = inner.get_ref().as_raw_fd_copy();
                    // SAFETY: `raw` is alive for the duration of `try_io` and non-blocking.
                    let n = unsafe {
                        libc::read(raw, chunk.as_mut_ptr().cast::<libc::c_void>(), chunk.len())
                    };
                    if n < 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(n as usize)
                    }
                }) {
                    Ok(Ok(0)) => {
                        if !buf.is_empty() {
                            let line = String::from_utf8_lossy(&buf).trim().to_string();
                            sig_clone.mark_ready(line);
                            return Ok(true);
                        }
                        // EOF with no data: signal immediately so wait() fails
                        // fast instead of hanging until the deadline.
                        sig_clone.eof.store(true, std::sync::atomic::Ordering::Release);
                        sig_clone.notify.notify_waiters();
                        return Ok(false);
                    }
                    Ok(Ok(n)) => {
                        if buf.len() + n > 4096 {
                            return Err(OrchestratorError::ReadyTimeout(
                                "gamescope_ready_fd line exceeds 4096 bytes".to_string(),
                            ));
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                            let line = String::from_utf8_lossy(&buf[..pos]).trim().to_string();
                            sig_clone.mark_ready(line);
                            return Ok(true);
                        }
                    }
                    Ok(Err(e)) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Ok(Err(e)) => {
                        return Err(OrchestratorError::io("read gamescope_ready_fd", e));
                    }
                    Err(_would_block) => continue,
                }
            }
        });

        Ok((signal, write_fd, handle))
    }

}

trait OwnedFdExt {
    fn as_raw_fd_copy(&self) -> RawFd;
}

impl OwnedFdExt for OwnedFd {
    fn as_raw_fd_copy(&self) -> RawFd {
        use std::os::fd::AsRawFd;
        self.as_raw_fd()
    }
}

/// Resolves safe `file_exists` aliases (`$GAMEDIR`, `$SAVES`, `$WINDATA`, `$HOME`, `$PREFIX`, `$TMP`).
#[derive(Debug, Clone, Default)]
pub struct FileAliases {
    roots: BTreeMap<String, PathBuf>,
}

impl FileAliases {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, alias: impl Into<String>, path: impl Into<PathBuf>) {
        self.roots.insert(alias.into(), path.into());
    }

    /// Resolves either `"$ALIAS/rel/path"` or a relative path against `$TMP`/`$WINDATA`/`$SAVES`.
    /// Rejects absolute paths, `..`, backslashes, and NUL bytes.
    pub fn resolve(&self, raw: &str) -> Result<PathBuf, OrchestratorError> {
        if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
            return Err(OrchestratorError::CapabilityDenied(format!(
                "invalid file_exists path: {raw:?}"
            )));
        }

        let (base, rel) = if let Some(rest) = raw.strip_prefix('$') {
            let (alias_name, tail) = match rest.split_once('/') {
                Some((a, t)) => (a, t),
                None => {
                    return Err(OrchestratorError::InvalidConfig(format!(
                        "file_exists alias missing relative path: {raw}"
                    )));
                }
            };
            let key = format!("${alias_name}");
            let root = self.roots.get(&key).ok_or_else(|| {
                OrchestratorError::InvalidConfig(format!("unknown file_exists alias: {key}"))
            })?;
            (root, tail)
        } else {
            let root = self
                .roots
                .get("$TMP")
                .or_else(|| self.roots.get("$WINDATA"))
                .or_else(|| self.roots.get("$SAVES"))
                .ok_or_else(|| {
                    OrchestratorError::InvalidConfig(
                        "no default root registered for relative file_exists path".to_string(),
                    )
                })?;
            (root, raw)
        };

        let rel_path = Path::new(rel);
        if rel_path.is_absolute() {
            return Err(OrchestratorError::CapabilityDenied(format!(
                "absolute path rejected in file_exists: {raw}"
            )));
        }
        for comp in rel_path.components() {
            if matches!(
                comp,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            ) {
                return Err(OrchestratorError::CapabilityDenied(format!(
                    "path traversal rejected in file_exists: {raw}"
                )));
            }
        }
        Ok(base.join(rel_path))
    }
}

/// Checks if a file exists safely: intermediate components are opened with
/// `O_NOFOLLOW | O_DIRECTORY` so a swapped symlink cannot redirect the leaf.
fn safe_file_exists(path: &Path) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    let comps: Vec<Component> = path.components().collect();
    if comps.is_empty() {
        return false;
    }
    let mut current = PathBuf::new();
    for (idx, comp) in comps.iter().enumerate() {
        current.push(comp.as_os_str());
        if idx + 1 < comps.len()
            && std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
                .open(&current)
                .is_err()
        {
            return false;
        }
    }
    std::fs::symlink_metadata(path)
        .map(|m| m.is_file() || m.is_dir())
        .unwrap_or(false)
}

/// Per-seat context passed into `evaluate_ready_expr`.
#[derive(Clone)]
pub struct ReadyContext {
    pub seat: u8,
    pub ready_fd: ReadyFdSignal,
    pub window_probe: Arc<dyn WindowProbe>,
    pub port_probe: Arc<dyn PortProbe>,
    pub logs: LogBuffer,
    pub file_aliases: FileAliases,
    pub default_timeout_ms: u64,
    pub matched_window_id: Arc<Mutex<Option<String>>>,
}

impl ReadyContext {
    pub fn new(
        seat: u8,
        ready_fd: ReadyFdSignal,
        window_probe: Arc<dyn WindowProbe>,
        port_probe: Arc<dyn PortProbe>,
        logs: LogBuffer,
        file_aliases: FileAliases,
    ) -> Self {
        Self {
            seat,
            ready_fd,
            window_probe,
            port_probe,
            logs,
            file_aliases,
            default_timeout_ms: DEFAULT_READY_TIMEOUT_MS,
            matched_window_id: Arc::new(Mutex::new(None)),
        }
    }

    pub fn window_id(&self) -> Option<String> {
        self.matched_window_id
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// Evaluates a `ReadyExpr` tree without any fixed `sleep()` calls.
/// Returns the matched reason label (e.g. `"gamescope_ready_fd"`, `"window_mapped"`, `"port_listening:tcp:27015"`).
pub fn evaluate_ready_expr<'a>(
    expr: &'a ReadyExpr,
    ctx: &'a ReadyContext,
    parent_deadline: Option<Instant>,
) -> Pin<Box<dyn Future<Output = Result<String, OrchestratorError>> + Send + 'a>> {
    evaluate_ready_expr_inner(expr, ctx, parent_deadline, 0)
}

fn evaluate_ready_expr_inner<'a>(
    expr: &'a ReadyExpr,
    ctx: &'a ReadyContext,
    parent_deadline: Option<Instant>,
    depth: usize,
) -> Pin<Box<dyn Future<Output = Result<String, OrchestratorError>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_READY_DEPTH {
            return Err(OrchestratorError::InvalidConfig(format!(
                "ready_when nesting depth exceeds {MAX_READY_DEPTH}"
            )));
        }
        let cap_deadline =
            Instant::now() + Duration::from_millis(MAX_READY_TIMEOUT_MS);
        let default_deadline = parent_deadline
            .unwrap_or_else(|| Instant::now() + Duration::from_millis(clamp_timeout_ms(Some(ctx.default_timeout_ms))))
            .min(cap_deadline);

        match expr {
            ReadyExpr::GamescopeReadyFd => {
                ctx.ready_fd.wait(default_deadline).await?;
                Ok("gamescope_ready_fd".to_string())
            }
            ReadyExpr::WindowMapped { timeout_ms } => {
                let leaf_deadline = (Instant::now() + Duration::from_millis(clamp_timeout_ms(Some(*timeout_ms))))
                    .min(cap_deadline);
                let deadline = match parent_deadline {
                    Some(p) => p.min(leaf_deadline),
                    None => leaf_deadline,
                };
                loop {
                    match ctx.window_probe.is_window_mapped(ctx.seat).await {
                        Ok(Some(win_id)) => {
                            *ctx.matched_window_id
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(win_id);
                            return Ok("window_mapped".to_string());
                        }
                        Ok(None) => {}
                        Err(e) => {
                            if Instant::now() >= deadline {
                                return Err(e);
                            }
                            tokio::time::sleep(PROBE_POLL_INTERVAL).await;
                            continue;
                        }
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(OrchestratorError::ReadyTimeout(format!(
                            "window_mapped timed out for seat {}",
                            ctx.seat
                        )));
                    }
                    let remaining = deadline - now;
                    tokio::time::sleep(remaining.min(PROBE_POLL_INTERVAL)).await;
                }
            }
            ReadyExpr::PortListening {
                proto,
                port,
                timeout_ms,
            } => {
                if *port == 0 {
                    return Err(OrchestratorError::InvalidConfig(
                        "port_listening port must be non-zero".to_string(),
                    ));
                }
                let leaf_deadline = (Instant::now()
                    + Duration::from_millis(clamp_timeout_ms(*timeout_ms)))
                .min(cap_deadline);
                let deadline = match parent_deadline {
                    Some(p) => p.min(leaf_deadline),
                    None => leaf_deadline,
                };
                loop {
                    match ctx.port_probe.is_port_listening(*proto, *port).await {
                        Ok(true) => {
                            let proto_s = match proto {
                                Protocol::Tcp => "tcp",
                                Protocol::Udp => "udp",
                            };
                            return Ok(format!("port_listening:{proto_s}:{port}"));
                        }
                        Ok(false) => {}
                        Err(e) => {
                            if Instant::now() >= deadline {
                                return Err(e);
                            }
                            tokio::time::sleep(PROBE_POLL_INTERVAL).await;
                            continue;
                        }
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(OrchestratorError::ReadyTimeout(format!(
                            "port_listening timed out for {proto:?}:{port}"
                        )));
                    }
                    let remaining = deadline - now;
                    tokio::time::sleep(remaining.min(PROBE_POLL_INTERVAL)).await;
                }
            }
            ReadyExpr::LogMatch {
                pattern,
                timeout_ms,
            } => {
                let re = regex::RegexBuilder::new(pattern)
                    .size_limit(1024 * 1024)
                    .dfa_size_limit(1024 * 1024)
                    .build()
                    .map_err(|e| {
                        OrchestratorError::InvalidConfig(format!(
                            "invalid log_match regex `{pattern}`: {e}"
                        ))
                    })?;
                let leaf_deadline = (Instant::now()
                    + Duration::from_millis(clamp_timeout_ms(*timeout_ms)))
                .min(cap_deadline);
                let deadline = match parent_deadline {
                    Some(p) => p.min(leaf_deadline),
                    None => leaf_deadline,
                };
                let _line = ctx.logs.wait_for_regex(&re, deadline).await?;
                Ok("log_match".to_string())
            }
            ReadyExpr::FileExists { path, timeout_ms } => {
                let target = ctx.file_aliases.resolve(path)?;
                let leaf_deadline = (Instant::now()
                    + Duration::from_millis(clamp_timeout_ms(*timeout_ms)))
                .min(cap_deadline);
                let deadline = match parent_deadline {
                    Some(p) => p.min(leaf_deadline),
                    None => leaf_deadline,
                };
                loop {
                    let target_clone = target.clone();
                    let exists = tokio::task::spawn_blocking(move || safe_file_exists(&target_clone))
                        .await
                        .map_err(|e| OrchestratorError::ProbeFailed(format!("safe_file_exists task failed: {e}")))?;
                    if exists {
                        return Ok(format!("file_exists:{path}"));
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(OrchestratorError::ReadyTimeout(format!(
                            "file_exists timed out for {path}"
                        )));
                    }
                    let remaining = deadline - now;
                    tokio::time::sleep(remaining.min(PROBE_POLL_INTERVAL)).await;
                }
            }
            ReadyExpr::AllOf(items) => {
                if items.is_empty() {
                    return Err(OrchestratorError::InvalidConfig(
                        "ready_when.all_of must not be empty".to_string(),
                    ));
                }
                let mut set = JoinSet::new();
                for item in items.clone() {
                    let c = ctx.clone();
                    set.spawn(async move { evaluate_ready_expr_inner(&item, &c, parent_deadline, depth + 1).await });
                }
                let mut reasons = Vec::with_capacity(items.len());
                while let Some(joined) = set.join_next().await {
                    let res = joined.map_err(|e| {
                        OrchestratorError::ProbeFailed(format!("ready_when task panicked: {e}"))
                    })?;
                    match res {
                        Ok(r) => reasons.push(r),
                        Err(err) => {
                            set.abort_all();
                            return Err(err);
                        }
                    }
                }
                Ok(format!("all_of({})", reasons.join(",")))
            }
            ReadyExpr::AnyOf(items) => {
                if items.is_empty() {
                    return Err(OrchestratorError::InvalidConfig(
                        "ready_when.any_of must not be empty".to_string(),
                    ));
                }
                let mut set = JoinSet::new();
                for item in items.clone() {
                    let c = ctx.clone();
                    set.spawn(async move { evaluate_ready_expr_inner(&item, &c, parent_deadline, depth + 1).await });
                }
                let mut errors: Vec<String> = Vec::new();
                while let Some(joined) = set.join_next().await {
                    match joined {
                        Ok(Ok(reason)) => {
                            set.abort_all();
                            return Ok(format!("any_of({reason})"));
                        }
                        Ok(Err(err)) => errors.push(err.to_string()),
                        Err(e) => errors.push(format!("ready_when task panicked: {e}")),
                    }
                }
                if errors.is_empty() {
                    Err(OrchestratorError::ReadyTimeout(
                        "ready_when.any_of exhausted".to_string(),
                    ))
                } else {
                    Err(OrchestratorError::ProbeFailed(format!(
                        "any_of all failed ({}): {}",
                        errors.len(),
                        errors.join("; ")
                    )))
                }
            }
        }
    })
}

/// Helper to read a full small file into string (for sentinel tests / diagnostics).
pub fn read_small_pipe_fd(fd: OwnedFd) -> Result<String, std::io::Error> {
    let mut f = std::fs::File::from(fd);
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}
