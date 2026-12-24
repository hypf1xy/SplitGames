use crate::bridge::qobject;
use crate::prefs::PadBindings;
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QString;
use evdev::{AbsoluteAxisCode, Device, EventSummary, KeyCode};
use nix::libc;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct GpConfig {
    pub test_on: bool,
    pub nav_on: bool,
    pub nav_paused: bool,
    pub paths: Vec<String>,
    pub force_reopen: bool,
    pub bindings: PadBindings,
}

struct DevEntry {
    dev: Device,
    abs_min: HashMap<AbsoluteAxisCode, i32>,
    abs_max: HashMap<AbsoluteAxisCode, i32>,
    hat_x: i32,
    hat_y: i32,
    dpad_x: i32,
    dpad_y: i32,
    stick_x: i32,
    stick_y: i32,
    trig_on: HashMap<AbsoluteAxisCode, bool>,
}

pub struct GamepadHandle {
    cfg: Arc<Mutex<GpConfig>>,
    stop: Arc<AtomicBool>,
    wake_tx: Mutex<UnixStream>,
    thread: Option<JoinHandle<()>>,
}

impl GamepadHandle {
    pub fn configure(
        &self,
        test_on: bool,
        nav_on: bool,
        nav_paused: bool,
        paths: Vec<String>,
        bindings: PadBindings,
    ) {
        if let Ok(mut g) = self.cfg.lock() {
            g.test_on = test_on;
            g.nav_on = nav_on;
            g.nav_paused = nav_paused;
            g.paths = paths;
            g.bindings = bindings;
        }
        self.wake();
    }

    pub fn reset_retry(&self) {
        if let Ok(mut g) = self.cfg.lock() {
            g.force_reopen = true;
        }
        self.wake();
    }

    fn wake(&self) {
        if let Ok(mut tx) = self.wake_tx.lock() {
            let _ = tx.write_all(&[1u8]);
        }
    }
}

impl Drop for GamepadHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn spawn_monitor(qt_thread: CxxQtThread<qobject::SplitApp>) -> Option<GamepadHandle> {
    let (wake_rx, wake_tx) = UnixStream::pair().ok()?;
    let _ = wake_rx.set_nonblocking(true);
    let _ = wake_tx.set_nonblocking(true);

    let cfg = Arc::new(Mutex::new(GpConfig::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let cfg_bg = Arc::clone(&cfg);
    let stop_bg = Arc::clone(&stop);

    let thread = thread::spawn(move || {
        run_loop(wake_rx, cfg_bg, stop_bg, qt_thread);
    });

    Some(GamepadHandle {
        cfg,
        stop,
        wake_tx: Mutex::new(wake_tx),
        thread: Some(thread),
    })
}

fn run_loop(
    mut wake_rx: UnixStream,
    cfg: Arc<Mutex<GpConfig>>,
    stop: Arc<AtomicBool>,
    qt_thread: CxxQtThread<qobject::SplitApp>,
) {
    let mut devs: BTreeMap<String, DevEntry> = BTreeMap::new();
    let mut last_want: BTreeSet<String> = BTreeSet::new();
    let mut last_nav: HashMap<&'static str, Instant> = HashMap::new();
    let mut drain = [0u8; 64];
    let mut consecutive_poll_errs: u32 = 0;

    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }

        let snap = {
            let Ok(mut g) = cfg.lock() else {
                break;
            };
            let force = g.force_reopen;
            g.force_reopen = false;
            (g.clone(), force)
        };
        let (cur, force_reopen) = snap;
        let need = cur.test_on || (cur.nav_on && !cur.nav_paused);

        if !need {
            devs.clear();
            last_want.clear();
        } else {
            let want_set: BTreeSet<String> = cur.paths.iter().filter(|s| !s.is_empty()).cloned().collect();
            if force_reopen || want_set != last_want {
                last_want = want_set;
                devs.clear();
                let mut errs = Vec::new();
                for path in &cur.paths {
                    if path.is_empty() {
                        continue;
                    }
                    match open_readonly(path) {
                        Ok(entry) => {
                            devs.insert(path.clone(), entry);
                        }
                        Err(e) => errs.push(format!("{path}: {e}")),
                    }
                }
                let msg = if !devs.is_empty() {
                    if errs.is_empty() {
                        format!("{} controller(s) listening", devs.len())
                    } else {
                        format!(
                            "{} controller(s) listening (warning: {} failed to open)",
                            devs.len(),
                            errs.len()
                        )
                    }
                } else if let Some(first) = errs.first() {
                    format!("Failed to open controller: {first}")
                } else {
                    "No controllers connected.".to_string()
                };
                emit_status(&qt_thread, msg);
            }
        }

        // Olay güdümlü bekleme — boşta %0 CPU; yalnızca yön basılı tutulurken tekrar için kısa zaman aşımı.
        let holding_dir = devs.values().any(|d| {
            d.stick_x != 0
                || d.stick_y != 0
                || d.hat_x != 0
                || d.hat_y != 0
                || d.dpad_x != 0
                || d.dpad_y != 0
        });
        let poll_timeout = if cur.nav_on && !cur.nav_paused && holding_dir {
            PollTimeout::from(140u16)
        } else {
            PollTimeout::NONE
        };
        let paths_snapshot: Vec<String> = devs.keys().cloned().collect();
        let ready_paths: Vec<String> = {
            let mut fds = Vec::with_capacity(1 + paths_snapshot.len());
            fds.push(PollFd::new(wake_rx.as_fd(), PollFlags::POLLIN));
            for p in &paths_snapshot {
                if let Some(d) = devs.get(p) {
                    fds.push(PollFd::new(d.dev.as_fd(), PollFlags::POLLIN));
                }
            }
            match poll(&mut fds, poll_timeout) {
                Ok(_) => consecutive_poll_errs = 0,
                Err(nix::errno::Errno::EINTR) => continue,
                Err(e) => {
                    consecutive_poll_errs += 1;
                    eprintln!("[gamepad] poll error ({consecutive_poll_errs}): {e}");
                    if consecutive_poll_errs >= 5 {
                        emit_status(&qt_thread, format!("Controller monitor stopped: {e}"));
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }
            if fds[0].revents().is_some_and(|r| !r.is_empty()) {
                while wake_rx.read(&mut drain).is_ok_and(|n| n > 0) {}
                continue;
            }
            paths_snapshot
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    fds.get(i + 1)
                        .and_then(PollFd::revents)
                        .filter(|r| !r.is_empty())
                        .map(|_| p.clone())
                })
                .collect()
        };

        let mut dead = Vec::new();
        for path in ready_paths {
            let Some(entry) = devs.get_mut(&path) else {
                continue;
            };
            match entry.dev.fetch_events() {
                Ok(iter) => {
                    for ev in iter {
                        match ev.destructure() {
                            EventSummary::Key(_, code, val) => {
                                match code {
                                    KeyCode::BTN_DPAD_LEFT => {
                                        entry.dpad_x = if val != 0 { -1 } else { 0 };
                                    }
                                    KeyCode::BTN_DPAD_RIGHT => {
                                        entry.dpad_x = if val != 0 { 1 } else { 0 };
                                    }
                                    KeyCode::BTN_DPAD_UP => {
                                        entry.dpad_y = if val != 0 { -1 } else { 0 };
                                    }
                                    KeyCode::BTN_DPAD_DOWN => {
                                        entry.dpad_y = if val != 0 { 1 } else { 0 };
                                    }
                                    _ => {}
                                }
                                if should_emit_key_event(val) {
                                    if cur.test_on {
                                        emit_pad_event(&qt_thread, &path, "btn", &btn_label(code));
                                    }
                                    if cur.nav_on && !cur.nav_paused {
                                        let mapped = match code {
                                            KeyCode::BTN_DPAD_LEFT => Some(("left", "lr", 220)),
                                            KeyCode::BTN_DPAD_RIGHT => Some(("right", "lr", 220)),
                                            KeyCode::BTN_DPAD_UP => Some(("up", "ud", 220)),
                                            KeyCode::BTN_DPAD_DOWN => Some(("down", "ud", 220)),
                                            _ => key_to_pad_button(code)
                                                .and_then(|btn| resolve_pad_action(&cur.bindings, btn)),
                                        };
                                        if let Some((act, key, ms)) = mapped {
                                            emit_nav_cooldown(
                                                &qt_thread,
                                                &mut last_nav,
                                                act,
                                                key,
                                                ms,
                                            );
                                        }
                                    }
                                }
                            }
                            EventSummary::AbsoluteAxis(_, axis, val) => match axis {
                                AbsoluteAxisCode::ABS_HAT0X => {
                                    let prev = entry.hat_x;
                                    entry.hat_x = val.clamp(-1, 1);
                                    if val != 0 && prev != entry.hat_x {
                                        if cur.test_on {
                                            let lbl = if val > 0 { "DPAD_RIGHT" } else { "DPAD_LEFT" };
                                            emit_pad_event(&qt_thread, &path, "axis", lbl);
                                        }
                                        if cur.nav_on && !cur.nav_paused {
                                            let act = if val > 0 { "right" } else { "left" };
                                            emit_nav_cooldown(&qt_thread, &mut last_nav, act, "lr", 220);
                                        }
                                    }
                                }
                                AbsoluteAxisCode::ABS_HAT0Y => {
                                    let prev = entry.hat_y;
                                    entry.hat_y = val.clamp(-1, 1);
                                    if val != 0 && prev != entry.hat_y {
                                        if cur.test_on {
                                            let lbl = if val > 0 { "DPAD_DOWN" } else { "DPAD_UP" };
                                            emit_pad_event(&qt_thread, &path, "axis", lbl);
                                        }
                                        if cur.nav_on && !cur.nav_paused {
                                            let act = if val > 0 { "down" } else { "up" };
                                            emit_nav_cooldown(&qt_thread, &mut last_nav, act, "ud", 220);
                                        }
                                    }
                                }
                                AbsoluteAxisCode::ABS_X => {
                                    let mn = entry.abs_min.get(&axis).copied().unwrap_or(-32768);
                                    let mx = entry.abs_max.get(&axis).copied().unwrap_or(32767);
                                    let dir = stick_dir(val, mn, mx);
                                    let prev = entry.stick_x;
                                    entry.stick_x = dir;
                                    if cur.nav_on && !cur.nav_paused && dir != 0 && dir != prev {
                                        let act = if dir > 0 { "right" } else { "left" };
                                        emit_nav_cooldown(&qt_thread, &mut last_nav, act, "lr", 220);
                                    }
                                }
                                AbsoluteAxisCode::ABS_Y => {
                                    let mn = entry.abs_min.get(&axis).copied().unwrap_or(-32768);
                                    let mx = entry.abs_max.get(&axis).copied().unwrap_or(32767);
                                    let dir = stick_dir(val, mn, mx);
                                    let prev = entry.stick_y;
                                    entry.stick_y = dir;
                                    if cur.nav_on && !cur.nav_paused && dir != 0 && dir != prev {
                                        let act = if dir > 0 { "down" } else { "up" };
                                        emit_nav_cooldown(&qt_thread, &mut last_nav, act, "ud", 220);
                                    }
                                }
                                AbsoluteAxisCode::ABS_Z | AbsoluteAxisCode::ABS_RZ
                                    if cur.test_on || (cur.nav_on && !cur.nav_paused) =>
                                {
                                    let mn = entry.abs_min.get(&axis).copied().unwrap_or(0);
                                    let mx = entry.abs_max.get(&axis).copied().unwrap_or(255);
                                    let is_on = trigger_pressed(val, mn, mx);
                                    let was_on = entry.trig_on.insert(axis, is_on).unwrap_or(false);
                                    if is_on && !was_on {
                                        if cur.test_on {
                                            let suffix = if axis == AbsoluteAxisCode::ABS_Z {
                                                "ABS_Z (LT)"
                                            } else {
                                                "ABS_RZ (RT)"
                                            };
                                            emit_pad_event(&qt_thread, &path, "axis", suffix);
                                        }
                                        if cur.nav_on && !cur.nav_paused {
                                            let btn = if axis == AbsoluteAxisCode::ABS_Z {
                                                "LT"
                                            } else {
                                                "RT"
                                            };
                                            if let Some((act, key, ms)) =
                                                resolve_pad_action(&cur.bindings, btn)
                                            {
                                                emit_nav_cooldown(
                                                    &qt_thread,
                                                    &mut last_nav,
                                                    act,
                                                    key,
                                                    ms,
                                                );
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => {
                    if matches!(
                        e.raw_os_error(),
                        Some(libc::ENODEV | libc::EIO | libc::EBADF)
                    ) {
                        dead.push(path);
                    }
                }
            }
        }

        if cur.nav_on && !cur.nav_paused {
            for entry in devs.values() {
                let dx = if entry.dpad_x != 0 {
                    entry.dpad_x
                } else if entry.hat_x != 0 {
                    entry.hat_x
                } else {
                    entry.stick_x
                };
                if dx != 0 {
                    let act = if dx > 0 { "right" } else { "left" };
                    emit_nav_cooldown(&qt_thread, &mut last_nav, act, "lr", 220);
                }
                let dy = if entry.dpad_y != 0 {
                    entry.dpad_y
                } else if entry.hat_y != 0 {
                    entry.hat_y
                } else {
                    entry.stick_y
                };
                if dy != 0 {
                    let act = if dy > 0 { "down" } else { "up" };
                    emit_nav_cooldown(&qt_thread, &mut last_nav, act, "ud", 220);
                }
            }
        }

        for p in dead {
            devs.remove(&p);
            emit_status(&qt_thread, format!("Controller disconnected: {p}"));
        }
    }
}

fn stick_dir(val: i32, min: i32, max: i32) -> i32 {
    if max <= min {
        return 0;
    }
    let span = f64::from(max) - f64::from(min);
    let mid = (f64::from(max) + f64::from(min)) * 0.5;
    let norm = (f64::from(val) - mid) / (span * 0.5);
    if norm >= 0.45 {
        1
    } else if norm <= -0.45 {
        -1
    } else {
        0
    }
}

fn trigger_pressed(val: i32, min: i32, max: i32) -> bool {
    if max <= min {
        return val > 0;
    }
    let span = f64::from(max) - f64::from(min);
    f64::from(val) >= f64::from(min) + span * 0.7
}

fn open_readonly(path: &str) -> std::io::Result<DevEntry> {
    let f = File::open(path)?;
    let dev = Device::from_fd(OwnedFd::from(f))?;
    dev.set_nonblocking(true)?;
    let mut abs_min = HashMap::new();
    let mut abs_max = HashMap::new();
    if let Ok(iter) = dev.get_absinfo() {
        for (axis, info) in iter {
            abs_min.insert(axis, info.minimum());
            let m = info.maximum();
            abs_max.insert(axis, if m > info.minimum() { m } else { 255 });
        }
    }
    Ok(DevEntry {
        dev,
        abs_min,
        abs_max,
        hat_x: 0,
        hat_y: 0,
        dpad_x: 0,
        dpad_y: 0,
        stick_x: 0,
        stick_y: 0,
        trig_on: HashMap::new(),
    })
}

fn key_to_pad_button(code: KeyCode) -> Option<&'static str> {
    match code {
        KeyCode::BTN_SOUTH => Some("A"),
        KeyCode::BTN_EAST => Some("B"),
        KeyCode::BTN_NORTH => Some("X"),
        KeyCode::BTN_WEST => Some("Y"),
        KeyCode::BTN_TL => Some("LB"),
        KeyCode::BTN_TR => Some("RB"),
        KeyCode::BTN_TL2 => Some("LT"),
        KeyCode::BTN_TR2 => Some("RT"),
        KeyCode::BTN_START => Some("Start"),
        KeyCode::BTN_SELECT => Some("Select"),
        _ => None,
    }
}

fn resolve_pad_action(bindings: &PadBindings, btn: &str) -> Option<(&'static str, &'static str, u64)> {
    if btn == "None" || btn.is_empty() {
        return None;
    }
    if bindings.confirm == btn {
        Some(("confirm", "ok", 450))
    } else if bindings.back == btn {
        Some(("back", "back", 300))
    } else if bindings.layout == btn {
        Some(("layout", "lay", 300))
    } else if bindings.swap == btn {
        Some(("swap", "swap", 300))
    } else if bindings.prev_page == btn {
        Some(("prev_page", "page", 240))
    } else if bindings.next_page == btn {
        Some(("next_page", "page", 240))
    } else if bindings.players_dec == btn {
        Some(("players_dec", "players", 220))
    } else if bindings.players_inc == btn {
        Some(("players_inc", "players", 220))
    } else if bindings.options == btn {
        Some(("options", "opt", 320))
    } else if bindings.fullscreen == btn {
        Some(("fullscreen", "fs", 320))
    } else {
        None
    }
}

fn should_emit_key_event(val: i32) -> bool {
    val == 1
}

fn btn_label(code: KeyCode) -> String {
    match code {
        KeyCode::BTN_SOUTH => "A / Cross (BTN_SOUTH)".to_string(),
        KeyCode::BTN_EAST => "B / O (BTN_EAST)".to_string(),
        KeyCode::BTN_NORTH => "X (BTN_NORTH)".to_string(),
        KeyCode::BTN_WEST => "Y (BTN_WEST)".to_string(),
        other => format!("{other:?}"),
    }
}

fn emit_nav_cooldown(
    qt_thread: &CxxQtThread<qobject::SplitApp>,
    last_nav: &mut HashMap<&'static str, Instant>,
    act: &'static str,
    key: &'static str,
    cooldown_ms: u64,
) {
    let now = Instant::now();
    if let Some(prev) = last_nav.get(key)
        && now.duration_since(*prev) < Duration::from_millis(cooldown_ms)
    {
        return;
    }
    last_nav.insert(key, now);
    let _ = qt_thread.queue(move |mut q| {
        q.as_mut().pad_nav_action(QString::from(act));
    });
}

fn emit_pad_event(
    qt_thread: &CxxQtThread<qobject::SplitApp>,
    path: &str,
    kind: &str,
    label: &str,
) {
    let p = path.to_string();
    let k = kind.to_string();
    let l = label.to_string();
    let _ = qt_thread.queue(move |mut q| {
        q.as_mut()
            .on_pad_event(&QString::from(p.as_str()), &QString::from(k.as_str()), &QString::from(l.as_str()));
    });
}

fn emit_status(qt_thread: &CxxQtThread<qobject::SplitApp>, msg: String) {
    let _ = qt_thread.queue(move |mut q| {
        q.as_mut().on_gp_status(&QString::from(msg.as_str()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stick_dir_handles_signed_and_unsigned_axes_with_deadzone() {
        assert_eq!(stick_dir(0, -32768, 32767), 0);
        assert_eq!(stick_dir(12000, -32768, 32767), 0);
        assert_eq!(stick_dir(20000, -32768, 32767), 1);
        assert_eq!(stick_dir(-20000, -32768, 32767), -1);

        assert_eq!(stick_dir(128, 0, 255), 0);
        assert_eq!(stick_dir(170, 0, 255), 0);
        assert_eq!(stick_dir(230, 0, 255), 1);
        assert_eq!(stick_dir(20, 0, 255), -1);
    }

    #[test]
    fn trigger_pressed_handles_signed_and_unsigned_ranges() {
        assert!(!trigger_pressed(100, 0, 255));
        assert!(trigger_pressed(200, 0, 255));
        assert!(!trigger_pressed(0, -32768, 32767));
        assert!(trigger_pressed(20000, -32768, 32767));
    }

    #[test]
    fn dynamic_pad_bindings_resolve_actions_and_none() {
        let def = PadBindings::default();
        assert_eq!(
            key_to_pad_button(KeyCode::BTN_SOUTH).and_then(|b| resolve_pad_action(&def, b)),
            Some(("confirm", "ok", 450))
        );
        assert_eq!(
            key_to_pad_button(KeyCode::BTN_NORTH).and_then(|b| resolve_pad_action(&def, b)),
            Some(("layout", "lay", 300))
        );
        assert_eq!(resolve_pad_action(&def, "LT"), Some(("players_dec", "players", 220)));

        let mut custom = PadBindings::default();
        custom.set_action("confirm", "X").unwrap();
        custom.set_action("fullscreen", "LT").unwrap();
        custom.set_action("swap", "None").unwrap();
        assert_eq!(
            key_to_pad_button(KeyCode::BTN_NORTH).and_then(|b| resolve_pad_action(&custom, b)),
            Some(("confirm", "ok", 450))
        );
        assert_eq!(resolve_pad_action(&custom, "LT"), Some(("fullscreen", "fs", 320)));
        assert_eq!(
            key_to_pad_button(KeyCode::BTN_WEST).and_then(|b| resolve_pad_action(&custom, b)),
            None
        );
    }

    #[test]
    fn playstation_circle_and_xbox_b_map_to_back_without_repeat() {
        let def = PadBindings::default();
        // Linux input-event-codes.h defines BTN_B == BTN_EAST == 0x131 (Xbox B / PS Circle).
        assert_eq!(KeyCode::BTN_EAST.code(), 0x131);
        assert_eq!(
            key_to_pad_button(KeyCode::BTN_EAST).and_then(|b| resolve_pad_action(&def, b)),
            Some(("back", "back", 300))
        );
        assert_eq!(btn_label(KeyCode::BTN_EAST), "B / O (BTN_EAST)");
        assert!(!should_emit_key_event(0)); // release
        assert!(should_emit_key_event(1)); // initial press
        assert!(!should_emit_key_event(2)); // key repeat must not toggle dialogs
    }
}
