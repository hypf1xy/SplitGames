//! Window tiling backend (`split-tile`): KWin via zbus 6 (`zbus::block_on`), Hyprland, Niri.

use crate::backend::{
    BackendError, CompositorBackend, TileRect, WaylandProtocol, WaylandProtocolCaps,
    ZonesLayoutHook, require_wayland_protocol, validate_seat_id,
};
use crate::sysutil::{
    ensure_dir_0700, parse_kscreen_monitors, run_with_timeout, split_run_dir, which, write_atomic,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use zbus::Connection;

const ALLOWED_HIDING: &[&str] = &[
    "alwaysvisible",
    "autohide",
    "windowsgobelow",
    "dodgewindows",
    "none",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl From<GeoRect> for TileRect {
    fn from(g: GeoRect) -> Self {
        Self {
            x: g.x,
            y: g.y,
            width: g.w.max(0) as u32,
            height: g.h.max(0) as u32,
        }
    }
}

impl TryFrom<TileRect> for GeoRect {
    type Error = BackendError;

    fn try_from(r: TileRect) -> Result<Self, Self::Error> {
        r.validate()?;
        let w = i32::try_from(r.width)
            .map_err(|_| BackendError::InvalidInput(format!("width overflows i32: {}", r.width)))?;
        let h = i32::try_from(r.height)
            .map_err(|_| BackendError::InvalidInput(format!("height overflows i32: {}", r.height)))?;
        Ok(Self {
            x: r.x,
            y: r.y,
            w,
            h,
        })
    }
}

/// Validates a compositor window identifier to prevent IPC batch/script injection.
pub fn validate_window_id(window_id: &str) -> Result<&str, BackendError> {
    let trimmed = window_id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(BackendError::InvalidInput(format!(
            "window_id must be 1..=128 chars (got len {})",
            trimmed.len()
        )));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
    {
        return Err(BackendError::InvalidInput(format!(
            "window_id contains disallowed characters: {trimmed:?}"
        )));
    }
    Ok(trimmed)
}

fn parse_window_pid(window_id: &str) -> Option<i32> {
    // Only an explicit `pid:` prefix means PID (bare numerics are addresses,
    // matching hyprland_selector).
    window_id
        .strip_prefix("pid:")
        .and_then(|raw| raw.parse::<i32>().ok())
        .filter(|&pid| pid > 0)
}

fn hyprland_selector(wid: &str) -> String {
    // Only an explicit `pid:` prefix means PID; bare numerics are addresses.
    if let Some(pid) = wid.strip_prefix("pid:").and_then(|r| r.parse::<i32>().ok()).filter(|&p| p > 0) {
        format!("pid:{pid}")
    } else {
        format!("address:{wid}")
    }
}

fn build_hyprland_release_cmd(window_id: &str) -> Result<String, BackendError> {
    let wid = validate_window_id(window_id)?;
    let selector = hyprland_selector(wid);
    Ok(format!(
        "dispatch unfloat {selector} ; dispatch setprop {selector} noborder 0"
    ))
}

/// Builds a `hyprctl --batch` command string placing one seat window.
pub fn build_hyprland_batch_cmd(
    window_id: &str,
    rect: TileRect,
    borderless: bool,
) -> Result<String, BackendError> {
    let wid = validate_window_id(window_id)?;
    let g = GeoRect::try_from(rect)?;
    let selector = hyprland_selector(wid);
    let mut cmds = vec![
        format!("dispatch setfloating {selector}"),
        format!("dispatch resizewindowpixel exact {} {},{selector}", g.w, g.h),
        format!("dispatch movewindowpixel exact {} {},{selector}", g.x, g.y),
    ];
    if borderless {
        cmds.push(format!("dispatch setprop {selector} noborder 1"));
    } else {
        cmds.push(format!("dispatch setprop {selector} noborder 0"));
    }
    Ok(cmds.join(" ; "))
}

/// Builds `niri msg action ...` argument lists for placing one floating seat window.
pub fn build_niri_actions(window_id: &str, rect: TileRect) -> Result<Vec<Vec<String>>, BackendError> {
    let wid = validate_window_id(window_id)?;
    if !wid.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BackendError::InvalidInput(format!(
            "niri window_id must be numeric (got {wid:?})"
        )));
    }
    let g = GeoRect::try_from(rect)?;
    Ok(vec![
        vec!["msg".into(), "action".into(), "move-window-to-floating".into(), "--id".into(), wid.into()],
        vec!["msg".into(), "action".into(), "set-window-width".into(), "--id".into(), wid.into(), g.w.to_string()],
        vec!["msg".into(), "action".into(), "set-window-height".into(), "--id".into(), wid.into(), g.h.to_string()],
        vec!["msg".into(), "action".into(), "move-floating-window".into(), "--id".into(), wid.into(), "-x".into(), g.x.to_string(), "-y".into(), g.y.to_string()],
    ])
}

/// Builds spawn-time launch flags for `gamescope --backend headless`.
pub fn gamescope_headless_launch_args(
    rect: TileRect,
    borderless: bool,
) -> Result<Vec<String>, BackendError> {
    rect.validate()?;
    let mut args = vec![
        "--backend".into(),
        "headless".into(),
        "-W".into(),
        rect.width.to_string(),
        "-H".into(),
        rect.height.to_string(),
    ];
    if borderless {
        args.push("--borderless".into());
    }
    Ok(args)
}

#[derive(Debug, Clone)]
struct SeatPlacement {
    window_id: String,
    rect: TileRect,
    #[allow(dead_code)]
    borderless: bool,
}

/// KWin 6 compositor backend using `zbus` scripting IPC.
pub struct KwinBackend {
    session_token: Option<String>,
    seats: Mutex<BTreeMap<u8, SeatPlacement>>,
}

impl Default for KwinBackend {
    fn default() -> Self {
        Self::new(None)
    }
}

impl KwinBackend {
    #[must_use]
    pub fn new(session_token: Option<String>) -> Self {
        Self {
            session_token,
            seats: Mutex::new(BTreeMap::new()),
        }
    }

    /// Generates KWin JS for the currently tracked seats (usable in offline tests).
    pub fn plan_kwin_js(&self) -> Result<String, BackendError> {
        let guard = self
            .seats
            .lock()
            .map_err(|_| BackendError::Io("kwin seat mutex poisoned".into()))?;
        let mut geo = Vec::with_capacity(guard.len());
        let mut pids = Vec::with_capacity(guard.len());
        let mut extra = Vec::new();
        for sp in guard.values() {
            geo.push(GeoRect::try_from(sp.rect)?);
            if let Some(pid) = parse_window_pid(&sp.window_id) {
                pids.push(pid);
            } else {
                extra.push(sp.window_id.to_ascii_lowercase());
            }
        }
        Ok(build_kwin_js_with_session(
            &geo,
            &extra,
            &pids,
            self.session_token.as_deref(),
            guard.values().all(|sp| sp.borderless),
        ))
    }

    fn apply_current_script(&self) -> Result<(), BackendError> {
        let js = self.plan_kwin_js()?;
        let (js_path, _, _) = tile_paths();
        write_atomic(&js_path, js.as_bytes(), 0o600)
            .map_err(|e| BackendError::Io(format!("cannot write tile.js: {e}")))?;
        let js_path_str = js_path.to_string_lossy().into_owned();
        zbus::block_on(async {
            let conn = Connection::session()
                .await
                .map_err(|e| BackendError::CommandFailed {
                    backend: "kwin",
                    message: e.to_string(),
                })?;
            kwin_load_and_run_conn(&conn, &js_path_str)
                .await
                .map_err(|message| BackendError::CommandFailed {
                    backend: "kwin",
                    message,
                })
        })
    }
}

impl CompositorBackend for KwinBackend {
    fn name(&self) -> &'static str {
        "kwin"
    }

    fn supports_dynamic_reflow(&self) -> bool {
        true
    }

    fn place_seat(
        &self,
        seat: u8,
        window_id: &str,
        rect: TileRect,
        borderless: bool,
    ) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let wid = validate_window_id(window_id)?.to_owned();
        let _ = GeoRect::try_from(rect)?;
        {
            let mut guard = self
                .seats
                .lock()
                .map_err(|_| BackendError::Io("kwin seat mutex poisoned".into()))?;
            guard.insert(
                seat,
                SeatPlacement {
                    window_id: wid,
                    rect,
                    borderless,
                },
            );
        }
        self.apply_current_script()
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let is_empty = {
            let mut guard = self
                .seats
                .lock()
                .map_err(|_| BackendError::Io("kwin seat mutex poisoned".into()))?;
            guard.remove(&seat);
            guard.is_empty()
        };
        if is_empty {
            unload_kwin_and_cleanup();
            Ok(())
        } else {
            self.apply_current_script()
        }
    }
}

/// Hyprland compositor backend backed by `hyprctl --batch`.
#[derive(Default)]
pub struct HyprlandBackend {
    seats: Mutex<BTreeMap<u8, SeatPlacement>>,
}

impl CompositorBackend for HyprlandBackend {
    fn name(&self) -> &'static str {
        "hyprland"
    }

    fn supports_dynamic_reflow(&self) -> bool {
        true
    }

    fn place_seat(
        &self,
        seat: u8,
        window_id: &str,
        rect: TileRect,
        borderless: bool,
    ) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let batch = build_hyprland_batch_cmd(window_id, rect, borderless)?;
        if which("hyprctl").is_none() {
            return Err(BackendError::unsupported(
                "hyprland",
                "hyprctl binary not found in PATH",
            ));
        }
        let status = Command::new("hyprctl")
            .args(["--batch", &batch])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| BackendError::Io(format!("hyprctl exec failed: {e}")))?;
        if !status.success() {
            return Err(BackendError::CommandFailed {
                backend: "hyprland",
                message: format!("hyprctl exited with {status}"),
            });
        }
        let mut guard = self
            .seats
            .lock()
            .map_err(|_| BackendError::Io("hyprland seat mutex poisoned".into()))?;
        guard.insert(
            seat,
            SeatPlacement {
                window_id: window_id.trim().to_owned(),
                rect,
                borderless,
            },
        );
        Ok(())
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let removed = {
            let mut guard = self
                .seats
                .lock()
                .map_err(|_| BackendError::Io("hyprland seat mutex poisoned".into()))?;
            guard.remove(&seat)
        };
        if let Some(sp) = removed
            && which("hyprctl").is_some()
        {
                let batch = build_hyprland_release_cmd(&sp.window_id)?;
                let status = Command::new("hyprctl")
                    .args(["--batch", &batch])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map_err(|e| BackendError::Io(format!("hyprctl exec failed: {e}")))?;
                if !status.success() {
                    return Err(BackendError::CommandFailed {
                        backend: "hyprland",
                        message: format!("hyprctl release exited with {status}"),
                    });
                }
        }
        Ok(())
    }
}

/// Niri compositor backend backed by `niri msg action`.
#[derive(Default)]
pub struct NiriBackend {
    seats: Mutex<BTreeMap<u8, SeatPlacement>>,
}

impl CompositorBackend for NiriBackend {
    fn name(&self) -> &'static str {
        "niri"
    }

    fn supports_dynamic_reflow(&self) -> bool {
        true
    }

    fn place_seat(
        &self,
        seat: u8,
        window_id: &str,
        rect: TileRect,
        borderless: bool,
    ) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let actions = build_niri_actions(window_id, rect)?;
        if which("niri").is_none() {
            return Err(BackendError::unsupported(
                "niri",
                "niri binary not found in PATH",
            ));
        }
        for args in actions {
            let status = Command::new("niri")
                .args(&args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| BackendError::Io(format!("niri exec failed: {e}")))?;
            if !status.success() {
                return Err(BackendError::CommandFailed {
                    backend: "niri",
                    message: format!("niri {:?} exited with {status}", args.first()),
                });
            }
        }
        let mut guard = self
            .seats
            .lock()
            .map_err(|_| BackendError::Io("niri seat mutex poisoned".into()))?;
        guard.insert(
            seat,
            SeatPlacement {
                window_id: window_id.trim().to_owned(),
                rect,
                borderless,
            },
        );
        Ok(())
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let removed = {
            let mut guard = self
                .seats
                .lock()
                .map_err(|_| BackendError::Io("niri seat mutex poisoned".into()))?;
            guard.remove(&seat)
        };
        if let Some(sp) = removed
            && which("niri").is_some()
            && sp.window_id.bytes().all(|b| b.is_ascii_digit())
        {
                let status = Command::new("niri")
                    .args(["msg", "action", "move-window-to-tiling", "--id", &sp.window_id])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map_err(|e| BackendError::Io(format!("niri exec failed: {e}")))?;
                if !status.success() {
                    return Err(BackendError::CommandFailed {
                        backend: "niri",
                        message: format!("niri release exited with {status}"),
                    });
                }
        }
        Ok(())
    }
}

/// Headless `gamescope` adapter.
///
/// Dynamic live window placement is explicitly reported as `Unsupported`; callers should use
/// [`gamescope_headless_launch_args`] when spawning each headless instance.
#[derive(Default)]
pub struct GamescopeHeadlessBackend {
    seats: Mutex<BTreeMap<u8, SeatPlacement>>,
}

impl CompositorBackend for GamescopeHeadlessBackend {
    fn name(&self) -> &'static str {
        "gamescope-headless"
    }

    fn supports_dynamic_reflow(&self) -> bool {
        false
    }

    fn place_seat(
        &self,
        seat: u8,
        window_id: &str,
        rect: TileRect,
        _borderless: bool,
    ) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let _ = validate_window_id(window_id)?;
        rect.validate()?;
        if which("gamescope").is_none() {
            return Err(BackendError::unsupported(
                "gamescope-headless",
                "gamescope binary not found in PATH",
            ));
        }
        Err(BackendError::unsupported(
            "gamescope-headless",
            "live window placement/reflow is not supported; pass gamescope_headless_launch_args() at spawn time",
        ))
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let mut guard = self
            .seats
            .lock()
            .map_err(|_| BackendError::Io("gamescope-headless seat mutex poisoned".into()))?;
        guard.remove(&seat);
        Ok(())
    }
}

/// Capability-gated adapter for experimental `xx-zones-v1` (`wayland-protocols 1.48/1.49`).
///
/// Returns an explicit [`BackendError::Unsupported`] unless the compositor advertises
/// `xx_zone_manager_v1` and a native [`ZonesLayoutHook`] implementation is injected.
pub struct XxZonesBackend {
    caps: WaylandProtocolCaps,
    hook: Option<Box<dyn ZonesLayoutHook>>,
}

impl XxZonesBackend {
    #[must_use]
    pub fn new(caps: WaylandProtocolCaps, hook: Option<Box<dyn ZonesLayoutHook>>) -> Self {
        Self { caps, hook }
    }
}

impl CompositorBackend for XxZonesBackend {
    fn name(&self) -> &'static str {
        "xx-zones"
    }

    fn supports_dynamic_reflow(&self) -> bool {
        self.caps.xx_zones_v1 && self.hook.is_some()
    }

    fn place_seat(
        &self,
        seat: u8,
        window_id: &str,
        rect: TileRect,
        _borderless: bool,
    ) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let wid = validate_window_id(window_id)?;
        rect.validate()?;
        require_wayland_protocol("xx-zones", &self.caps, WaylandProtocol::XxZonesV1)?;
        let Some(hook) = self.hook.as_deref() else {
            return Err(BackendError::unsupported(
                "xx-zones",
                "xx-zones-v1 global advertised, but no native Wayland client hook is bound",
            ));
        };
        let zone_id = format!("split-seat-{seat}");
        hook.place_seat_in_zone(seat, wid, &zone_id, rect)
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        require_wayland_protocol("xx-zones", &self.caps, WaylandProtocol::XxZonesV1)?;
        if self.hook.is_none() {
            return Err(BackendError::unsupported(
                "xx-zones",
                "xx-zones-v1 release requires a bound native Wayland client hook",
            ));
        }
        Ok(())
    }
}

/// Selects a [`CompositorBackend`] matching `preferred` (or auto-detected compositor).
#[must_use]
pub fn select_compositor_backend(preferred: &str) -> Box<dyn CompositorBackend> {
    match preferred.trim().to_ascii_lowercase().as_str() {
        "gamescope-headless" | "headless" => Box::new(GamescopeHeadlessBackend::default()),
        "xx-zones" | "xx-zones-v1" => {
            use crate::backend::{DefaultWaylandProtocolProbe, WaylandProtocolProbe};
            let caps = DefaultWaylandProtocolProbe.probe_protocols();
            Box::new(XxZonesBackend::new(caps, None))
        }
        other => match detect_wm(other).as_str() {
            "hyprland" => Box::new(HyprlandBackend::default()),
            "niri" => Box::new(NiriBackend::default()),
            _ => Box::new(KwinBackend::default()),
        },
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TileState {
    pub players: usize,
    pub vertical: bool,
    pub force_split: bool,
    pub extra_matches: Vec<String>,
    pub target_pids: Vec<i32>,
    pub swap_offset: usize,
    pub layout_mode: String,
    pub divider_px: i32,
    pub player_monitors: Vec<usize>,
    pub hide_panels: bool,
    pub wm_backend: String,
    pub monitor: Option<usize>,
}

fn tile_paths() -> (PathBuf, PathBuf, PathBuf) {
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    (
        sdir.join("tile.js"),
        sdir.join("tile_state.json"),
        sdir.join("panel_state.json"),
    )
}

pub fn detect_wm(req: &str) -> String {
    let env_wm = std::env::var("SPLIT_WM").unwrap_or_else(|_| "auto".into());
    let r = if req.trim().is_empty() {
        env_wm.trim().to_ascii_lowercase()
    } else {
        req.trim().to_ascii_lowercase()
    };
    if matches!(r.as_str(), "kwin" | "hyprland" | "niri") {
        return r;
    }
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && which("hyprctl").is_some() {
        return "hyprland".into();
    }
    if std::env::var_os("NIRI_SOCKET").is_some() && which("niri").is_some() {
        return "niri".into();
    }
    let desk = format!(
        "{} {}",
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        std::env::var("DESKTOP_SESSION").unwrap_or_default()
    )
    .to_ascii_lowercase();
    if desk.contains("hyprland") && which("hyprctl").is_some() {
        return "hyprland".into();
    }
    if desk.contains("niri") && which("niri").is_some() {
        return "niri".into();
    }
    "kwin".into()
}

async fn plasma_eval_conn(conn: &Connection, script: &str) -> Result<String, zbus::Error> {
    let reply = conn
        .call_method(
            Some("org.kde.plasmashell"),
            "/PlasmaShell",
            Some("org.kde.PlasmaShell"),
            "evaluateScript",
            &(script,),
        )
        .await?;
    let out: String = reply.body().deserialize()?;
    Ok(out.trim().to_string())
}

async fn kwin_unload_conn(conn: &Connection) {
    let _ = conn
        .call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "unloadScript",
            &("splittile",),
        )
        .await;
    for _ in 0..10 {
        let loaded = match conn
            .call_method(
                Some("org.kde.KWin"),
                "/Scripting",
                Some("org.kde.kwin.Scripting"),
                "isScriptLoaded",
                &("splittile",),
            )
            .await
        {
            Ok(reply) => reply.body().deserialize::<bool>().unwrap_or(false),
            Err(_) => false,
        };
        if !loaded {
            break;
        }
        thread::sleep(Duration::from_millis(30));
    }
}

async fn kwin_load_and_run_conn(conn: &Connection, js_path: &str) -> Result<(), String> {
    kwin_unload_conn(conn).await;
    let reply = conn
        .call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "loadScript",
            &(js_path, "splittile"),
        )
        .await
        .map_err(|e| e.to_string())?;
    let body = reply.body();
    let script_id: i32 = match body.deserialize::<i32>() {
        Ok(id) => id,
        Err(_) => body
            .deserialize::<u32>()
            .map(|u| u as i32)
            .map_err(|e| format!("unexpected loadScript return: {e}"))?,
    };
    if script_id < 0 {
        return Err(format!("KWin returned invalid script id: {script_id}"));
    }
    let obj_path = format!("/Scripting/Script{script_id}");
    conn.call_method(
        Some("org.kde.KWin"),
        obj_path.as_str(),
        Some("org.kde.kwin.Script"),
        "run",
        &(),
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

async fn hide_panels_conn(conn: &Connection, panel_state_path: &Path) {
    if panel_state_path.is_file() {
        return;
    }
    let Ok(raw) = plasma_eval_conn(
        conn,
        "print(panels().map(function(p){ return p.hiding; }).join(','));",
    )
    .await
    else {
        return;
    };
    let states: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| ALLOWED_HIDING.contains(s))
        .map(ToOwned::to_owned)
        .collect();
    if states.is_empty() {
        return;
    }
    if let Ok(json) = serde_json::to_vec(&states) {
        let _ = write_atomic(panel_state_path, &json, 0o600);
    }
    let _ = plasma_eval_conn(
        conn,
        "panels().forEach(function(p){ p.hiding = 'autohide'; });",
    )
    .await;
}

pub fn restore_panels() {
    let (_, _, panel_state_path) = tile_paths();
    if !panel_state_path.is_file() {
        return;
    }
    let states = fs::read_to_string(&panel_state_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok());
    if let Some(states) = states {
        let parts: Vec<String> = states
            .iter()
            .enumerate()
            .filter(|(_, s)| ALLOWED_HIDING.contains(&s.as_str()))
            .map(|(i, s)| format!("if (panels()[{i}]) panels()[{i}].hiding = '{s}';"))
            .collect();
        if !parts.is_empty() {
            let script = parts.join(" ");
            let _ = zbus::block_on(async {
                let conn = Connection::session().await?;
                plasma_eval_conn(&conn, &script).await
            });
        }
    }
    let _ = fs::remove_file(&panel_state_path);
}

pub fn unload_kwin_and_cleanup() {
    let (js_path, state_path, _) = tile_paths();
    let _ = zbus::block_on(async {
        let conn = Connection::session().await?;
        kwin_unload_conn(&conn).await;
        Ok::<(), zbus::Error>(())
    });
    let _ = fs::remove_file(js_path);
    let _ = fs::remove_file(state_path);
}

pub fn parse_hyprland_monitors_json(raw: &[u8]) -> Vec<(i32, i32, i32, i32)> {
    let mut mons = Vec::new();
    let Ok(Value::Array(arr)) = serde_json::from_slice(raw) else {
        return mons;
    };
    for m in arr {
        let Some(obj) = m.as_object() else { continue };
        if obj
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let x = obj.get("x").and_then(Value::as_i64).unwrap_or(0) as i32;
        let y = obj.get("y").and_then(Value::as_i64).unwrap_or(0) as i32;
        let phys_w = obj.get("width").and_then(Value::as_i64).unwrap_or(1920).max(1) as f64;
        let phys_h = obj.get("height").and_then(Value::as_i64).unwrap_or(1080).max(1) as f64;
        let scale = obj
            .get("scale")
            .and_then(Value::as_f64)
            .filter(|&s| s.is_finite() && s > 0.05)
            .unwrap_or(1.0);
        let transform = obj.get("transform").and_then(Value::as_i64).unwrap_or(0);
        let mut lw = ((phys_w / scale).round() as i32).max(1);
        let mut lh = ((phys_h / scale).round() as i32).max(1);
        if matches!(transform, 1 | 3 | 5 | 7) {
            std::mem::swap(&mut lw, &mut lh);
        }
        mons.push((x, y, lw, lh));
    }
    mons
}

pub fn get_monitors(wm: &str) -> Vec<(i32, i32, i32, i32)> {
    let mut mons = Vec::new();
    if wm == "hyprland"
        && which("hyprctl").is_some()
        && let Some(out) = run_with_timeout(
            Command::new("hyprctl").args(["-j", "monitors"]),
            Duration::from_secs(3),
        )
        && out.status.success()
    {
        mons = parse_hyprland_monitors_json(&out.stdout);
    } else if wm == "niri"
        && which("niri").is_some()
        && let Some(out) = run_with_timeout(
            Command::new("niri").args(["msg", "-j", "outputs"]),
            Duration::from_secs(3),
        )
        && out.status.success()
        && let Ok(Value::Object(map)) = serde_json::from_slice(&out.stdout)
    {
        for m in map.values() {
            if let Some(lg) = m.get("logical").and_then(Value::as_object) {
                let x = lg.get("x").and_then(Value::as_i64).unwrap_or(0) as i32;
                let y = lg.get("y").and_then(Value::as_i64).unwrap_or(0) as i32;
                let w = lg.get("width").and_then(Value::as_i64).unwrap_or(1920) as i32;
                let h = lg.get("height").and_then(Value::as_i64).unwrap_or(1080) as i32;
                mons.push((x, y, w, h));
            }
        }
    }
    if mons.is_empty() {
        return parse_kscreen_monitors();
    }
    mons.sort_by_key(|g| (g.0, g.1));
    mons
}

fn tile_hyprland(geo: &[GeoRect], pids: &[i32], matches: &[String]) {
    if which("hyprctl").is_none() {
        return;
    }
    let Some(out) = run_with_timeout(
        Command::new("hyprctl").args(["-j", "clients"]),
        Duration::from_secs(3),
    ) else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let Ok(Value::Array(clients)) = serde_json::from_slice(&out.stdout) else {
        return;
    };
    let mut wins: Vec<(i32, String, bool)> = Vec::new();
    for w in clients {
        let Some(obj) = w.as_object() else { continue };
        let Some(addr) = obj
            .get("address")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let pid = obj.get("pid").and_then(Value::as_i64).unwrap_or(0) as i32;
        let cls = obj
            .get("class")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let ttl = obj
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let combined = format!("{cls} {ttl}");
        let hit = if !pids.is_empty() {
            pids.contains(&pid)
        } else {
            matches!(cls.as_str(), "gamescope" | "gamescope-kbm")
                || matches.iter().any(|m| combined.contains(m.as_str()))
        };
        if hit {
            let floating = obj
                .get("floating")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            wins.push((pid, addr.to_string(), floating));
        }
    }
    wins.sort_by_key(|(pid, _, _)| {
        pids.iter()
            .position(|p| p == pid)
            .map(|i| (0usize, i))
            .unwrap_or((1usize, (*pid).max(0) as usize))
    });
    let mut cmds = Vec::new();
    for ((_, addr, floating), g) in wins.iter().zip(geo.iter()) {
        if !floating {
            cmds.push(format!("dispatch setfloating address:{addr}"));
        }
        cmds.push(format!(
            "dispatch resizewindowpixel exact {} {},address:{addr}",
            g.w, g.h
        ));
        cmds.push(format!(
            "dispatch movewindowpixel exact {} {},address:{addr}",
            g.x, g.y
        ));
    }
    if !cmds.is_empty() {
        let _ = Command::new("hyprctl")
            .args(["--batch", &cmds.join(" ; ")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn tile_niri(geo: &[GeoRect], pids: &[i32], matches: &[String]) {
    if which("niri").is_none() {
        return;
    }
    let Some(out) = run_with_timeout(
        Command::new("niri").args(["msg", "-j", "windows"]),
        Duration::from_secs(3),
    ) else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let Ok(Value::Array(windows)) = serde_json::from_slice(&out.stdout) else {
        return;
    };
    let mut wins: Vec<(i32, String, bool)> = Vec::new();
    for w in windows {
        let Some(obj) = w.as_object() else { continue };
        let Some(id_val) = obj.get("id") else {
            continue;
        };
        let wid = match id_val {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => continue,
        };
        let pid = obj.get("pid").and_then(Value::as_i64).unwrap_or(0) as i32;
        let app = obj
            .get("app_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let ttl = obj
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let combined = format!("{app} {ttl}");
        let hit = if !pids.is_empty() {
            pids.contains(&pid)
        } else {
            matches!(app.as_str(), "gamescope" | "gamescope-kbm")
                || matches.iter().any(|m| combined.contains(m.as_str()))
        };
        if hit {
            let floating = obj
                .get("is_floating")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            wins.push((pid, wid, floating));
        }
    }
    wins.sort_by_key(|(pid, _, _)| {
        pids.iter()
            .position(|p| p == pid)
            .map(|i| (0usize, i))
            .unwrap_or((1usize, (*pid).max(0) as usize))
    });
    for ((_, wid, floating), g) in wins.iter().zip(geo.iter()) {
        if !floating {
            let _ = Command::new("niri")
                .args(["msg", "action", "move-window-to-floating", "--id", wid])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = Command::new("niri")
            .args([
                "msg",
                "action",
                "set-window-width",
                "--id",
                wid,
                &g.w.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("niri")
            .args([
                "msg",
                "action",
                "set-window-height",
                "--id",
                wid,
                &g.h.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("niri")
            .args([
                "msg",
                "action",
                "move-floating-window",
                "--id",
                wid,
                "-x",
                &g.x.to_string(),
                "-y",
                &g.y.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn compute_tile_geo(
    mons: &[(i32, i32, i32, i32)],
    players: usize,
    vertical: bool,
    force_split: bool,
    layout_mode: &str,
    divider_px: i32,
    player_monitors: &[usize],
) -> Vec<GeoRect> {
    let mut geo = if !player_monitors.is_empty()
        && player_monitors.len() >= players
        && player_monitors[..players].iter().all(|&m| m < mons.len())
    {
        player_monitors[..players]
            .iter()
            .map(|&m| GeoRect {
                x: mons[m].0,
                y: mons[m].1,
                w: mons[m].2,
                h: mons[m].3,
            })
            .collect()
    } else if players == 2 && mons.len() >= 2 && !force_split {
        vec![
            GeoRect {
                x: mons[0].0,
                y: mons[0].1,
                w: mons[0].2,
                h: mons[0].3,
            },
            GeoRect {
                x: mons[1].0,
                y: mons[1].1,
                w: mons[1].2,
                h: mons[1].3,
            },
        ]
    } else {
        let (mx, my, mw, mh) = mons[0];
        let (hw, hh) = (mw / 2, mh / 2);
        if players == 1 {
            vec![GeoRect {
                x: mx,
                y: my,
                w: mw,
                h: mh,
            }]
        } else if players == 2 && vertical {
            vec![
                GeoRect {
                    x: mx,
                    y: my,
                    w: hw,
                    h: mh,
                },
                GeoRect {
                    x: mx + hw,
                    y: my,
                    w: mw - hw,
                    h: mh,
                },
            ]
        } else if players == 2 {
            vec![
                GeoRect {
                    x: mx,
                    y: my,
                    w: mw,
                    h: hh,
                },
                GeoRect {
                    x: mx,
                    y: my + hh,
                    w: mw,
                    h: mh - hh,
                },
            ]
        } else if players == 3 && layout_mode == "3x1" {
            let tw = mw / 3;
            vec![
                GeoRect {
                    x: mx,
                    y: my,
                    w: tw,
                    h: mh,
                },
                GeoRect {
                    x: mx + tw,
                    y: my,
                    w: tw,
                    h: mh,
                },
                GeoRect {
                    x: mx + tw * 2,
                    y: my,
                    w: mw - tw * 2,
                    h: mh,
                },
            ]
        } else if players == 3 && layout_mode == "1x3" {
            let th = mh / 3;
            vec![
                GeoRect {
                    x: mx,
                    y: my,
                    w: mw,
                    h: th,
                },
                GeoRect {
                    x: mx,
                    y: my + th,
                    w: mw,
                    h: th,
                },
                GeoRect {
                    x: mx,
                    y: my + th * 2,
                    w: mw,
                    h: mh - th * 2,
                },
            ]
        } else if players == 3 {
            vec![
                GeoRect {
                    x: mx,
                    y: my + hh,
                    w: hw,
                    h: mh - hh,
                },
                GeoRect {
                    x: mx + hw,
                    y: my + hh,
                    w: mw - hw,
                    h: mh - hh,
                },
                GeoRect {
                    x: mx,
                    y: my,
                    w: mw,
                    h: hh,
                },
            ]
        } else {
            vec![
                GeoRect {
                    x: mx,
                    y: my,
                    w: hw,
                    h: hh,
                },
                GeoRect {
                    x: mx + hw,
                    y: my,
                    w: mw - hw,
                    h: hh,
                },
                GeoRect {
                    x: mx,
                    y: my + hh,
                    w: hw,
                    h: mh - hh,
                },
                GeoRect {
                    x: mx + hw,
                    y: my + hh,
                    w: mw - hw,
                    h: mh - hh,
                },
            ]
        }
    };

    if divider_px > 0
        && geo.len() > 1
        && !(players == 2 && mons.len() >= 2 && !force_split)
        && player_monitors.is_empty()
    {
        for g in &mut geo {
            g.w = (g.w - divider_px).max(1);
            g.h = (g.h - divider_px).max(1);
        }
    }
    geo
}

/// Validates an optional sandbox session token embedded in generated KWin tracker scripts.
#[must_use]
pub fn validate_session_token(token: &str) -> bool {
    (8..=64).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn build_kwin_js(geo: &[GeoRect], extra_matches: &[String], target_pids: &[i32]) -> String {
    build_kwin_js_with_session(geo, extra_matches, target_pids, None, true)
}

/// Builds a KWin 6 script that tracks windows by host `gamescope` PID (even across empty
/// `app_id` or window recreation) and tracks signal handlers for clean teardown.
pub fn build_kwin_js_with_session(
    geo: &[GeoRect],
    extra_matches: &[String],
    target_pids: &[i32],
    session_token: Option<&str>,
    borderless: bool,
) -> String {
    let geo_j = serde_json::to_string(geo).unwrap_or_else(|_| "[]".into());
    let extra_j = serde_json::to_string(extra_matches).unwrap_or_else(|_| "[]".into());
    let pids_j = serde_json::to_string(target_pids).unwrap_or_else(|_| "[]".into());
    let tok_j = session_token
        .filter(|t| validate_session_token(t))
        .and_then(|t| serde_json::to_string(t).ok())
        .unwrap_or_else(|| "null".into());
    let lines = [
        "(function() {".to_string(),
        "  var sgRoot = (typeof globalThis !== 'undefined') ? globalThis : (this || null);".into(),
        "  if (sgRoot && sgRoot.__sgCleanup) { try { sgRoot.__sgCleanup(); } catch (e) {} }".into(),
        format!("  var geo = {geo_j}; var extra = {extra_j}; var targetPids = {pids_j}; var sessionToken = {tok_j}; var borderless = {borderless};"),
        "  var wsConns = [], winConns = {}, watched = {}, retries = {};".into(),
        "  function isTarget(w) {".into(),
        "    if (!w || w.deleted || w.desktopWindow || w.popupWindow) return false;".into(),
        "    var rc = (w.resourceClass || '').toLowerCase(), rn = (w.resourceName || '').toLowerCase();".into(),
        "    var s = (rc + ' ' + rn + ' ' + (w.caption || '')).toLowerCase();".into(),
        "    if (s.indexOf('crashreport') >= 0 || s.indexOf('crashhandler') >= 0) return false;".into(),
        "    if (targetPids.length > 0) return targetPids.indexOf(w.pid) >= 0 && (rc === '' || rc === 'gamescope' || rc === 'gamescope-kbm' || rn === 'gamescope' || w.normalWindow !== false);".into(),
        "    if (extra.length === 0 && (rc === 'gamescope' || rc === 'gamescope-kbm' || rn === 'gamescope')) return true;".into(),
        "    if (w.normalWindow === false) return false;".into(),
        "    if (rc === 'lutris' || rc === 'konsole' || rc === 'dolphin' || rc === 'firefox' || rc === 'plasmashell' || rc === 'steam') return false;".into(),
        "    for (var k = 0; k < extra.length; k++) { if (extra[k] && s.indexOf(extra[k]) >= 0) return true; }".into(),
        "    return false; }".into(),
        "  var initDone = false, tiling = false, disposed = false;".into(),
        "  var t1 = new QTimer(); t1.interval = 60; t1.singleShot = true;".into(),
        "  var t2 = new QTimer(); t2.interval = 400; t2.singleShot = true;".into(),
        "  function disconnectWin(wid) { var cs = winConns[wid]; if (cs) { for (var j = 0; j < cs.length; j++) { try { cs[j].sig.disconnect(cs[j].fn); } catch (e) {} } delete winConns[wid]; delete watched[wid]; delete retries[wid]; } }".into(),
        "  function cleanup() { disposed = true; try { t1.stop(); t1.timeout.disconnect(tileAll); } catch (e) {} try { t2.stop(); t2.timeout.disconnect(tileAll); } catch (e) {} for (var i = 0; i < wsConns.length; i++) { try { wsConns[i].sig.disconnect(wsConns[i].fn); } catch (e) {} } wsConns = []; for (var wid in winConns) { disconnectWin(wid); } }".into(),
        "  if (sgRoot) { sgRoot.__sgCleanup = cleanup; sgRoot.__sgSessionToken = sessionToken; }".into(),
        "  function listWins() { if (workspace && workspace.windowList) return workspace.windowList(); if (workspace && workspace.clientList) return workspace.clientList(); return []; }".into(),
        "  function enforceGeom(w, g, wid, keepTop) {".into(),
        "    try { if (w.fullScreen) w.fullScreen = false; w.setMaximize(false, false); w.noBorder = borderless; w.keepAbove = keepTop; } catch (e) {}".into(),
        "    try { var fg = w.frameGeometry; if (!fg || Math.abs(fg.x - g.x) > 1 || Math.abs(fg.y - g.y) > 1 || Math.abs(fg.width - g.w) > 1 || Math.abs(fg.height - g.h) > 1) { if ((retries[wid] || 0) < 8) { retries[wid] = (retries[wid] || 0) + 1; w.frameGeometry = {x: g.x, y: g.y, width: g.w, height: g.h}; } } else { retries[wid] = 0; } } catch (e) {}".into(),
        "  }".into(),
        "  function tileAll() { if (disposed || tiling) return; tiling = true; try {".into(),
        "    var wins = listWins().filter(isTarget);".into(),
        "    wins.sort(function(a, b) { var ia = targetPids.indexOf(a.pid), ib = targetPids.indexOf(b.pid); if (ia >= 0 && ib >= 0 && ia !== ib) return ia - ib; return ((a.pid || 0) - (b.pid || 0)); });".into(),
        "    if (!initDone && wins.length > 0) { initDone = true; if (!isTarget(workspace.activeWindow)) { try { workspace.activeWindow = wins[0]; } catch (e) {} } }".into(),
        "    var keepTop = isTarget(workspace.activeWindow);".into(),
        "    for (var i = 0; i < wins.length && i < geo.length; i++) {".into(),
        "      let w = wins[i], g = geo[i], wid = '' + (w.internalId || i);".into(),
        "      enforceGeom(w, g, wid, keepTop);".into(),
        "      if (!watched[wid]) {".into(),
        "        watched[wid] = true; var cs = [];".into(),
        "        let cb = function() { if (!disposed && !tiling) sched(); };".into(),
        "        let cbSnap = function() { if (!disposed && !tiling) { retries[wid] = 0; tileAll(); sched(); } };".into(),
        "        try { if (w.frameGeometryChanged) { w.frameGeometryChanged.connect(cb); cs.push({ sig: w.frameGeometryChanged, fn: cb }); } } catch (e) {}".into(),
        "        try { if (w.fullScreenChanged) { w.fullScreenChanged.connect(cbSnap); cs.push({ sig: w.fullScreenChanged, fn: cbSnap }); } } catch (e) {}".into(),
        "        try { if (w.maximizedChanged) { w.maximizedChanged.connect(cbSnap); cs.push({ sig: w.maximizedChanged, fn: cbSnap }); } } catch (e) {}".into(),
        "        winConns[wid] = cs;".into(),
        "      }".into(),
        "    } } finally { tiling = false; } }".into(),
        "  t1.timeout.connect(tileAll);".into(),
        "  t2.timeout.connect(tileAll);".into(),
        "  function sched() { if (disposed) return; t1.start(); t2.start(); } function rst() { retries = {}; sched(); }".into(),
        "  function onAdded(w) { retries = {}; if (isTarget(w)) { tileAll(); } sched(); }".into(),
        "  function onRemoved(w) { if (w && w.internalId) disconnectWin('' + w.internalId); sched(); }".into(),
        "  function bindWs(sig, fn) { if (sig && sig.connect) { sig.connect(fn); wsConns.push({ sig: sig, fn: fn }); } }".into(),
        "  if (workspace) { bindWs(workspace.windowAdded, onAdded); bindWs(workspace.windowRemoved, onRemoved); bindWs(workspace.windowActivated, rst); }".into(),
        "  tileAll(); })();".into(),
    ];
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Usage: split-tile [--players N] [--vertical|--horizontal] [--split] [--layout-mode auto|3x1|1x3] [--divider PX] [--player-monitors 0,1] [--monitor IDX] [--wm auto|kwin|hyprland|niri] [--hide-panels] [--pids P1,P2] [--match NAME] | swap | --unload | --restore-panels"
        );
        return 0;
    }
    if args.iter().any(|a| a == "--restore-panels") {
        restore_panels();
        return 0;
    }
    if args.iter().any(|a| a == "--unload") {
        unload_kwin_and_cleanup();
        return 0;
    }

    let (js_path, state_path, panel_state_path) = tile_paths();
    let mut players = 2usize;
    let mut vertical = false;
    let mut force_split = false;
    let mut do_swap = false;
    let mut saw_flags = false;
    let mut extra_matches: Vec<String> = Vec::new();
    let mut target_pids: Vec<i32> = Vec::new();
    let mut player_monitors: Vec<usize> = Vec::new();
    let mut layout_mode = "auto".to_string();
    let mut divider_px = 0i32;
    let mut wm_req = "auto".to_string();
    let mut mon_ovr: Option<usize> = None;
    let mut do_hide = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--players" && i + 1 < args.len() {
            let pv = args[i + 1].trim();
            match pv.parse::<usize>() {
                Ok(n) if pv.bytes().all(|b| b.is_ascii_digit()) => {
                    players = n.clamp(1, 4);
                    saw_flags = true;
                    i += 2;
                }
                _ => {
                    eprintln!("[split-tile] ERROR: Invalid --players value: {pv}");
                    return 1;
                }
            }
        } else if let Some(pv) = a.strip_prefix("--players=") {
            let pv = pv.trim();
            match pv.parse::<usize>() {
                Ok(n) if pv.bytes().all(|b| b.is_ascii_digit()) => {
                    players = n.clamp(1, 4);
                    saw_flags = true;
                    i += 1;
                }
                _ => {
                    eprintln!("[split-tile] ERROR: Invalid --players value: {pv}");
                    return 1;
                }
            }
        } else if a == "--vertical" {
            vertical = true;
            saw_flags = true;
            i += 1;
        } else if a == "--horizontal" {
            vertical = false;
            saw_flags = true;
            i += 1;
        } else if a == "--split" {
            force_split = true;
            saw_flags = true;
            i += 1;
        } else if matches!(a, "swap" | "--swap") {
            do_swap = true;
            i += 1;
        } else if a == "--match" && i + 1 < args.len() {
            extra_matches.push(args[i + 1].to_lowercase());
            saw_flags = true;
            i += 2;
        } else if a == "--pids" && i + 1 < args.len() {
            target_pids = args[i + 1]
                .split(',')
                .filter_map(|x| x.trim().parse::<i32>().ok())
                .collect();
            saw_flags = true;
            i += 2;
        } else if let Some(raw) = a.strip_prefix("--pids=") {
            target_pids = raw
                .split(',')
                .filter_map(|x| x.trim().parse::<i32>().ok())
                .collect();
            saw_flags = true;
            i += 1;
        } else if a == "--layout-mode" && i + 1 < args.len() {
            layout_mode = args[i + 1].trim().to_ascii_lowercase();
            i += 2;
        } else if a == "--divider" && i + 1 < args.len() {
            divider_px = args[i + 1].trim().parse::<i32>().unwrap_or(0).clamp(0, 16);
            i += 2;
        } else if a == "--player-monitors" && i + 1 < args.len() {
            player_monitors = args[i + 1]
                .split(',')
                .filter_map(|x| x.trim().parse::<usize>().ok())
                .collect();
            i += 2;
        } else if a == "--monitor" {
            if i + 1 >= args.len() {
                eprintln!("[split-tile] ERROR: Missing value for --monitor");
                return 1;
            }
            let mv = args[i + 1].trim();
            match mv.parse::<usize>() {
                Ok(m) if mv.bytes().all(|b| b.is_ascii_digit()) => {
                    mon_ovr = Some(m);
                    i += 2;
                }
                _ => {
                    eprintln!("[split-tile] ERROR: Invalid --monitor value: {mv}");
                    return 1;
                }
            }
        } else if let Some(mv) = a.strip_prefix("--monitor=") {
            let mv = mv.trim();
            match mv.parse::<usize>() {
                Ok(m) if mv.bytes().all(|b| b.is_ascii_digit()) => {
                    mon_ovr = Some(m);
                    i += 1;
                }
                _ => {
                    eprintln!("[split-tile] ERROR: Invalid --monitor value: {mv}");
                    return 1;
                }
            }
        } else if a == "--wm" && i + 1 < args.len() {
            wm_req = args[i + 1].trim().to_ascii_lowercase();
            i += 2;
        } else if a == "--hide-panels" {
            do_hide = true;
            i += 1;
        } else {
            i += 1;
        }
    }

    let mut swap_offset = 0usize;
    if do_swap && !saw_flags {
        if !state_path.is_file() {
            eprintln!("[split-tile] ERROR: tile_state.json missing.");
            return 1;
        }
        if let Ok(raw) = fs::read_to_string(&state_path)
            && let Ok(st) = serde_json::from_str::<TileState>(&raw)
        {
            players = st.players.clamp(1, 4);
            vertical = st.vertical;
            force_split = st.force_split;
            extra_matches = st
                .extra_matches
                .into_iter()
                .map(|s| s.to_lowercase())
                .collect();
            target_pids = st.target_pids;
            layout_mode = st.layout_mode.to_ascii_lowercase();
            divider_px = st.divider_px.clamp(0, 16);
            player_monitors = st.player_monitors;
            do_hide = st.hide_panels;
            wm_req = st.wm_backend.to_ascii_lowercase();
            mon_ovr = st.monitor;
            swap_offset = st.swap_offset.saturating_add(1);
        } else {
            swap_offset = 1;
        }
    } else if do_swap {
        swap_offset = 1;
    }

    let wm = detect_wm(&wm_req);
    let mut mons = get_monitors(&wm);
    if let Some(idx) = mon_ovr
        && idx < mons.len()
    {
        mons = vec![mons[idx]];
    }

    let mut geo = compute_tile_geo(
        &mons,
        players,
        vertical,
        force_split,
        &layout_mode,
        divider_px,
        &player_monitors,
    );
    let off = if geo.len() >= 2 {
        swap_offset % geo.len()
    } else {
        0
    };
    if off > 0 {
        geo.rotate_left(off);
    }

    let state = TileState {
        players,
        vertical,
        force_split,
        extra_matches: extra_matches.clone(),
        target_pids: target_pids.clone(),
        swap_offset: off,
        layout_mode,
        divider_px,
        player_monitors,
        hide_panels: do_hide,
        wm_backend: wm.clone(),
        monitor: mon_ovr,
    };
    if let Ok(mut buf) = serde_json::to_vec(&state) {
        buf.push(b'\n');
        let _ = write_atomic(&state_path, &buf, 0o600);
    }

    if wm == "hyprland" {
        tile_hyprland(&geo, &target_pids, &extra_matches);
        return 0;
    }
    if wm == "niri" {
        tile_niri(&geo, &target_pids, &extra_matches);
        return 0;
    }

    let js = build_kwin_js(&geo, &extra_matches, &target_pids);
    if let Err(e) = write_atomic(&js_path, js.as_bytes(), 0o600) {
        eprintln!("[split-tile] ERROR: Cannot write tile.js: {e}");
        return 1;
    }
    let js_path_str = js_path.to_string_lossy().into_owned();
    // Single persistent D-Bus session connection via zbus 6 `block_on`
    let res = zbus::block_on(async {
        let conn = Connection::session().await.map_err(|e| e.to_string())?;
        if do_hide {
            hide_panels_conn(&conn, &panel_state_path).await;
        }
        kwin_load_and_run_conn(&conn, &js_path_str).await
    });
    if let Err(e) = res {
        eprintln!("[split-tile] KWin error: {e}");
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geo_layouts_match_python() {
        let m1 = vec![(0, 0, 1920, 1080)];
        let v = compute_tile_geo(&m1, 2, true, false, "auto", 0, &[]);
        assert_eq!((v[0].w, v[0].h, v[1].x, v[1].w), (960, 1080, 960, 960));

        let g3 = compute_tile_geo(&m1, 3, false, false, "3x1", 4, &[]);
        assert_eq!(g3.len(), 3);
        assert_eq!((g3[0].w, g3[0].h), (636, 1076));

        let m2 = vec![(0, 0, 1920, 1080), (1920, 0, 2560, 1440)];
        let dual = compute_tile_geo(&m2, 2, true, false, "auto", 4, &[]);
        assert_eq!((dual[0].w, dual[1].x, dual[1].w), (1920, 1920, 2560));
    }

    #[test]
    fn kwin_js_contains_expected_payload() {
        let js = build_kwin_js(
            &[GeoRect {
                x: 0,
                y: 0,
                w: 960,
                h: 1080,
            }],
            &["game".into()],
            &[1234],
        );
        assert!(js.contains("\"targetPids\"") || js.contains("targetPids = [1234]"));
        assert!(js.contains("extra = [\"game\"]"));
        assert!(js.contains("new QTimer()"));
    }

    #[test]
    fn session_token_validation_and_empty_app_id_pid_tracking() {
        assert!(validate_session_token("sess_2026-abcd"));
        assert!(!validate_session_token("short"));
        assert!(!validate_session_token("bad token;evil"));

        let js = build_kwin_js_with_session(
            &[GeoRect {
                x: 0,
                y: 0,
                w: 960,
                h: 1080,
            }],
            &[],
            &[4321],
            Some("sess_2026-abcd"),
            true,
        );
        assert!(js.contains(r#"var sessionToken = "sess_2026-abcd""#));
        assert!(js.contains("rc === ''"));
        assert!(js.contains("fullScreenChanged"));
        assert!(js.contains("maximizedChanged"));
        assert!(js.contains("function onAdded(w)"));
        assert!(js.contains("cs[j].sig.disconnect"));

        let bad = build_kwin_js_with_session(&[], &[], &[1], Some("bad;quote"), false);
        assert!(bad.contains("var borderless = false"));
        assert!(bad.contains("var sessionToken = null"));
    }

    #[test]
    fn kwin_js_tracks_listener_cleanup() {
        let js = build_kwin_js(&[], &[], &[999]);
        assert!(js.contains("function cleanup()"));
        assert!(js.contains("t1.stop()"));
        assert!(js.contains("t1.timeout.disconnect"));
        assert!(js.contains("t2.stop()"));
        assert!(js.contains("t2.timeout.disconnect"));
        assert!(js.contains("disconnectWin"));
        assert!(js.contains("bindWs(workspace.windowRemoved, onRemoved)"));
        assert!(js.contains("typeof globalThis !== 'undefined'"));
        assert!(!js.contains("if (globalThis."));
        assert!(!js.contains("\n  globalThis."));
    }

    #[test]
    fn cli_main_rejects_invalid_monitor_flag() {
        assert_eq!(cli_main(&["--monitor".into(), "abc".into()]), 1);
        assert_eq!(cli_main(&["--monitor".into()]), 1);
        assert_eq!(cli_main(&["--monitor=-1".into()]), 1);
    }

    #[test]
    fn hyprland_monitors_apply_scale_and_rotation_transform() {
        let raw = br#"[
            {"x":0,"y":0,"width":3840,"height":2160,"scale":2.0,"transform":0,"disabled":false},
            {"x":1920,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":1,"disabled":false},
            {"x":3000,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":0,"disabled":true}
        ]"#;
        let mons = parse_hyprland_monitors_json(raw);
        assert_eq!(mons, vec![(0, 0, 1920, 1080), (1920, 0, 1080, 1920)]);
    }

    #[test]
    fn compositor_backends_validate_ids_and_report_unsupported_honestly() {
        assert!(validate_window_id("0x55ab12cd").is_ok());
        assert!(validate_window_id("pid:4321").is_ok());
        assert!(validate_window_id("bad;exec evil").is_err());
        assert!(validate_window_id("").is_err());

        let rect = TileRect::new(0, 0, 960, 1080);
        let release = build_hyprland_release_cmd("pid:4321").expect("release cmd");
        assert!(release.contains("dispatch unfloat pid:4321"));
        assert!(release.contains("noborder 0"));
        let bare = build_hyprland_batch_cmd("4321", rect, true).expect("bare cmd");
        assert!(bare.contains("address:4321"));
        let hypr = build_hyprland_batch_cmd("0xdeadbeef", rect, true).expect("hypr cmd");
        assert!(hypr.contains("dispatch setfloating address:0xdeadbeef"));
        assert!(hypr.contains("dispatch resizewindowpixel exact 960 1080,address:0xdeadbeef"));
        assert!(hypr.contains("dispatch movewindowpixel exact 0 0,address:0xdeadbeef"));
        assert!(hypr.contains("noborder 1"));

        let niri_cmds = build_niri_actions("42", rect).expect("niri cmds");
        assert_eq!(niri_cmds.len(), 4);
        assert!(build_niri_actions("not-numeric", rect).is_err());

        let gs_args = gamescope_headless_launch_args(rect, true).expect("gs args");
        assert_eq!(
            gs_args,
            vec!["--backend", "headless", "-W", "960", "-H", "1080", "--borderless"]
        );

        let gs = GamescopeHeadlessBackend::default();
        assert_eq!(gs.name(), "gamescope-headless");
        assert!(!gs.supports_dynamic_reflow());
        let gs_err = gs.place_seat(1, "pid:100", rect, true).expect_err("must be unsupported");
        assert!(matches!(gs_err, BackendError::Unsupported { backend: "gamescope-headless", .. }));

        let xx = XxZonesBackend::new(WaylandProtocolCaps::default(), None);
        assert_eq!(xx.name(), "xx-zones");
        assert!(!xx.supports_dynamic_reflow());
        let xx_err = xx.place_seat(1, "win-1", rect, true).expect_err("must be unsupported");
        assert!(matches!(xx_err, BackendError::Unsupported { backend: "xx-zones", .. }));

        let xx_adv = XxZonesBackend::new(
            WaylandProtocolCaps {
                xx_zones_v1: true,
                ..WaylandProtocolCaps::default()
            },
            None,
        );
        assert!(!xx_adv.supports_dynamic_reflow());
        assert!(matches!(
            xx_adv.place_seat(1, "win-1", rect, true),
            Err(BackendError::Unsupported { backend: "xx-zones", .. })
        ));
    }

    #[test]
    fn kwin_backend_plans_script_from_tracked_seats() {
        let kb = KwinBackend::new(Some("sess_2026-p110".into()));
        assert_eq!(kb.name(), "kwin");
        assert!(kb.supports_dynamic_reflow());
        kb.seats.lock().unwrap().insert(
            1,
            SeatPlacement {
                window_id: "pid:2222".into(),
                rect: TileRect::new(0, 0, 960, 1080),
                borderless: true,
            },
        );
        let js = kb.plan_kwin_js().expect("kwin js");
        assert!(js.contains("targetPids = [2222]"));
        assert!(js.contains(r#"sessionToken = "sess_2026-p110""#));
    }
}
