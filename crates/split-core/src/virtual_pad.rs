//! Virtual Xbox 360 (`uinput`) bridge and `/dev/input` whitelist helper (`split-pad`).

use crate::sysutil::write_atomic;
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, Device, EventSummary, EventType, FFEffect,
    FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger, InputEvent, InputId, KeyCode,
    UInputCode, UinputAbsSetup,
};
use split_padfwd::{RumbleScheduler, RumbleState};
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};
use std::collections::BTreeMap;
use std::fs;
use std::os::fd::AsFd;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub const X360_VENDOR: u16 = 0x045e;
pub const X360_PRODUCT: u16 = 0x028e;
pub const X360_VERSION: u16 = 0x0114;
pub const X360_NAME: &str = "Microsoft X-Box 360 pad";

static STOP_BRIDGE: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_stop_sig(_: std::ffi::c_int) {
    STOP_BRIDGE.store(true, Ordering::SeqCst);
}

const X360_KEYS: &[KeyCode] = &[
    KeyCode::BTN_SOUTH,
    KeyCode::BTN_EAST,
    KeyCode::BTN_NORTH,
    KeyCode::BTN_WEST,
    KeyCode::BTN_TL,
    KeyCode::BTN_TR,
    KeyCode::BTN_SELECT,
    KeyCode::BTN_START,
    KeyCode::BTN_MODE,
    KeyCode::BTN_THUMBL,
    KeyCode::BTN_THUMBR,
];

fn x360_stick_info() -> AbsInfo {
    AbsInfo::new(0, -32768, 32767, 16, 128, 0)
}

fn x360_trigger_info() -> AbsInfo {
    AbsInfo::new(0, 0, 255, 0, 0, 0)
}

fn x360_hat_info() -> AbsInfo {
    AbsInfo::new(0, -1, 1, 0, 0, 0)
}

pub fn scale_axis(value: i32, src_min: i32, src_max: i32, dst_min: i32, dst_max: i32) -> i32 {
    if src_max <= src_min {
        return 0;
    }
    let clamped = i64::from(value).clamp(i64::from(src_min), i64::from(src_max));
    let num = (clamped - i64::from(src_min)) * (i64::from(dst_max) - i64::from(dst_min));
    let den = i64::from(src_max) - i64::from(src_min);
    let rounded = num / den;
    (i64::from(dst_min) + rounded).clamp(i64::from(dst_min), i64::from(dst_max)) as i32
}

pub fn map_event_to_x360(ev: InputEvent, src_abs: &BTreeMap<u16, AbsInfo>) -> Option<InputEvent> {
    match ev.destructure() {
        EventSummary::Key(_, code, val) => {
            let v = if val != 0 { 1 } else { 0 };
            if X360_KEYS.contains(&code) {
                Some(InputEvent::new(EventType::KEY.0, code.0, v))
            } else if code == KeyCode::BTN_TL2 {
                Some(InputEvent::new(
                    EventType::ABSOLUTE.0,
                    AbsoluteAxisCode::ABS_Z.0,
                    v * 255,
                ))
            } else if code == KeyCode::BTN_TR2 {
                Some(InputEvent::new(
                    EventType::ABSOLUTE.0,
                    AbsoluteAxisCode::ABS_RZ.0,
                    v * 255,
                ))
            } else {
                None
            }
        }
        EventSummary::AbsoluteAxis(_, code, val) => {
            let scaled = match code {
                AbsoluteAxisCode::ABS_X
                | AbsoluteAxisCode::ABS_Y
                | AbsoluteAxisCode::ABS_RX
                | AbsoluteAxisCode::ABS_RY => {
                    if let Some(info) = src_abs.get(&code.0) {
                        scale_axis(val, info.minimum(), info.maximum(), -32768, 32767)
                    } else {
                        val.clamp(-32768, 32767)
                    }
                }
                AbsoluteAxisCode::ABS_Z | AbsoluteAxisCode::ABS_RZ => {
                    if let Some(info) = src_abs.get(&code.0) {
                        scale_axis(val, info.minimum(), info.maximum(), 0, 255)
                    } else {
                        val.clamp(0, 255)
                    }
                }
                AbsoluteAxisCode::ABS_HAT0X | AbsoluteAxisCode::ABS_HAT0Y => val.clamp(-1, 1),
                _ => return None,
            };
            Some(InputEvent::new(EventType::ABSOLUTE.0, code.0, scaled))
        }
        _ => None,
    }
}

fn validate_uinput_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 80 {
        return Err(format!("Invalid virtual gamepad name length: {}", name.len()));
    }
    if name.chars().any(char::is_control) {
        return Err("Virtual gamepad name must not contain control characters".into());
    }
    Ok(())
}

pub fn create_virtual_x360(name: &str) -> Result<VirtualDevice, String> {
    validate_uinput_name(name)?;
    let mut keys = AttributeSet::<KeyCode>::new();
    for &k in X360_KEYS {
        keys.insert(k);
    }

    let dev = VirtualDevice::builder()
        .map_err(|e| format!("Cannot open /dev/uinput: {e}"))?
        .name(name)
        .input_id(InputId::new(
            BusType::BUS_USB,
            X360_VENDOR,
            X360_PRODUCT,
            X360_VERSION,
        ))
        .with_keys(&keys)
        .map_err(|e| format!("uinput with_keys failed: {e}"))?
        .with_ff(&{
            let mut ff = AttributeSet::<FFEffectCode>::new();
            ff.insert(FFEffectCode::FF_RUMBLE);
            ff
        })
        .map_err(|e| format!("uinput with_ff failed: {e}"))?
        .with_ff_effects_max(16)
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_X,
            x360_stick_info(),
        ))
        .map_err(|e| format!("uinput ABS_X failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_Y,
            x360_stick_info(),
        ))
        .map_err(|e| format!("uinput ABS_Y failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_RX,
            x360_stick_info(),
        ))
        .map_err(|e| format!("uinput ABS_RX failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_RY,
            x360_stick_info(),
        ))
        .map_err(|e| format!("uinput ABS_RY failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_Z,
            x360_trigger_info(),
        ))
        .map_err(|e| format!("uinput ABS_Z failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_RZ,
            x360_trigger_info(),
        ))
        .map_err(|e| format!("uinput ABS_RZ failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_HAT0X,
            x360_hat_info(),
        ))
        .map_err(|e| format!("uinput ABS_HAT0X failed: {e}"))?
        .with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode::ABS_HAT0Y,
            x360_hat_info(),
        ))
        .map_err(|e| format!("uinput ABS_HAT0Y failed: {e}"))?
        .build()
        .map_err(|e| format!("uinput build failed: {e}"))?;

    Ok(dev)
}

fn find_devnodes_from_syspath(syspath: &Path) -> Vec<PathBuf> {
    let mut nodes = Vec::new();
    let Ok(rd) = fs::read_dir(syspath) else {
        return nodes;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("event") || name.starts_with("js") {
            let dev = Path::new("/dev/input").join(name);
            if dev.exists() {
                nodes.push(dev);
            }
        }
    }
    nodes.sort();
    nodes
}

/// Pure helper producing clean `bwrap` `/dev/input` whitelist arguments instead of `/dev/null` masking.
pub fn build_input_whitelist_args(allowed_nodes: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut args = vec!["--tmpfs".to_string(), "/dev/input".to_string()];
    let mut seen = Vec::new();

    for node in allowed_nodes {
        let s = node.to_string_lossy();
        if s.contains('\0') || !node.starts_with("/dev/input") {
            return Err(format!("Refusing non-/dev/input node: {s}"));
        }
        if node.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("Refusing traversal in device path: {s}"));
        }
        let Some(fname) = node.file_name().and_then(|f| f.to_str()) else {
            return Err(format!("Invalid device node path: {s}"));
        };
        if !(fname.starts_with("event") || fname.starts_with("js")) {
            return Err(format!("Unsupported /dev/input node name: {fname}"));
        }
        let owned = s.into_owned();
        if !seen.contains(&owned) {
            args.push("--dev-bind".to_string());
            args.push(owned.clone());
            args.push(owned.clone());
            seen.push(owned);
        }
    }

    Ok(args)
}

fn neutral_events() -> Vec<InputEvent> {
    let mut evs = Vec::with_capacity(X360_KEYS.len() + 9);
    for &k in X360_KEYS {
        evs.push(InputEvent::new(EventType::KEY.0, k.0, 0));
    }
    for ax in [
        AbsoluteAxisCode::ABS_X,
        AbsoluteAxisCode::ABS_Y,
        AbsoluteAxisCode::ABS_RX,
        AbsoluteAxisCode::ABS_RY,
        AbsoluteAxisCode::ABS_Z,
        AbsoluteAxisCode::ABS_RZ,
        AbsoluteAxisCode::ABS_HAT0X,
        AbsoluteAxisCode::ABS_HAT0Y,
    ] {
        evs.push(InputEvent::new(EventType::ABSOLUTE.0, ax.0, 0));
    }
    // VirtualDevice::emit() zaten SYN_REPORT ekler.
    evs
}

fn is_gamepad(dev: &Device) -> bool {
    dev.supported_keys()
        .is_some_and(|keys| keys.contains(KeyCode::BTN_SOUTH))
}

fn collect_abs_info(dev: &Device) -> BTreeMap<u16, AbsInfo> {
    let mut map = BTreeMap::new();
    if let Ok(iter) = dev.get_absinfo() {
        for (code, info) in iter {
            map.insert(code.0, info);
        }
    }
    map
}

fn open_matching_physical(
    target_event: Option<&Path>,
    match_sub: Option<&str>,
    own_nodes: &[PathBuf],
) -> Option<(PathBuf, Device)> {
    if let Some(ev_path) = target_event {
        let dev = Device::open(ev_path).ok()?;
        return Some((ev_path.to_path_buf(), dev));
    }

    let needle = match_sub.map(|s| s.to_ascii_lowercase());
    let mut paths: Vec<PathBuf> = fs::read_dir("/dev/input")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
        })
        .collect();
    paths.sort();

    for p in paths {
        let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if own_nodes.contains(&canon) {
            continue;
        }
        let Ok(dev) = Device::open(&p) else { continue };
        let dname = dev.name().unwrap_or("");
        if !is_gamepad(&dev) {
            continue;
        }
        let id = dev.input_id();
        let hay = format!(
            "{} {} {:04x}:{:04x}",
            dname,
            dev.physical_path().unwrap_or(""),
            id.vendor(),
            id.product()
        )
        .to_ascii_lowercase();
        if needle.as_deref().is_none_or(|n| hay.contains(n)) {
            return Some((p, dev));
        }
    }
    None
}

fn allocate_ff_slot_id(
    requested: i16,
    stored: &BTreeMap<i16, (u16, u16, u16, u16)>,
    max_effects: usize,
) -> Option<i16> {
    if requested >= 0 && (requested as usize) < max_effects {
        return Some(requested);
    }
    (0..max_effects as i16).find(|id| !stored.contains_key(id))
}

fn apply_physical_rumble(
    dev: &mut Device,
    supported: bool,
    active_ff: &mut Option<FFEffect>,
    state: RumbleState,
) {
    if state == RumbleState::ZERO {
        *active_ff = None;
        return;
    }
    if !supported {
        return;
    }
    let data = FFEffectData {
        direction: 0,
        trigger: FFTrigger {
            button: 0,
            interval: 0,
        },
        replay: FFReplay {
            length: 0,
            delay: 0,
        },
        kind: FFEffectKind::Rumble {
            strong_magnitude: state.strong,
            weak_magnitude: state.weak,
        },
    };
    if let Some(eff) = active_ff.as_mut()
        && eff.update(data).is_ok()
        && eff.play(1).is_ok()
    {
        return;
    }
    *active_ff = None;
    if let Ok(mut eff) = dev.upload_ff_effect(data)
        && eff.play(1).is_ok()
    {
        *active_ff = Some(eff);
    }
}

pub fn run_virtual_x360_bridge(
    target_event: Option<&Path>,
    match_sub: Option<&str>,
    name: &str,
    ready_file: Option<&Path>,
    grab: bool,
) -> Result<(), String> {
    STOP_BRIDGE.store(false, Ordering::SeqCst);
    let action = SigAction::new(
        SigHandler::Handler(handle_stop_sig),
        SaFlags::empty(),
        SigSet::empty(),
    );
    // SAFETY: handle_stop_sig only sets an AtomicBool (async-signal-safe).
    unsafe {
        let _ = sigaction(Signal::SIGTERM, &action);
        let _ = sigaction(Signal::SIGINT, &action);
    }

    let mut vdev = create_virtual_x360(name)?;
    let nodes = vdev
        .get_syspath()
        .map(|p| find_devnodes_from_syspath(&p))
        .unwrap_or_default();
    let node_list: Vec<String> = nodes
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if let Some(rf) = ready_file {
        let payload = serde_json::json!({
            "name": name,
            "nodes": node_list,
        })
        .to_string();
        write_atomic(rf, payload.as_bytes(), 0o600).map_err(|e| e.to_string())?;
    }
    println!(
        "[split-pad] Virtual Xbox 360 ready ({name}): {}",
        node_list.join(", ")
    );

    const MAX_FF_EFFECTS: usize = 16;

    let mut out_batch = Vec::with_capacity(32);
    let mut stored_ff: BTreeMap<i16, (u16, u16, u16, u16)> = BTreeMap::new();
    let mut rumble_sched = RumbleScheduler::new();
    let mut last_rumble = RumbleState::ZERO;
    let mut ff_pending_until: Option<Instant> = None;

    let own_nodes: Vec<PathBuf> = node_list
        .iter()
        .map(|s| fs::canonicalize(s).unwrap_or_else(|_| PathBuf::from(s)))
        .collect();
    while !STOP_BRIDGE.load(Ordering::SeqCst) {
        let Some((src_path, mut src_dev)) =
            open_matching_physical(target_event, match_sub, &own_nodes)
        else {
            thread::sleep(Duration::from_millis(250));
            continue;
        };
        if grab && let Err(e) = src_dev.grab() {
            eprintln!(
                "[split-pad] WARN: grab failed on {}: {e}",
                src_path.display()
            );
        }
        let abs_map = collect_abs_info(&src_dev);
        let phys_supports_rumble = src_dev
            .supported_ff()
            .is_some_and(|ff| ff.contains(FFEffectCode::FF_RUMBLE));
        let mut active_phys_ff: Option<FFEffect> = None;
        println!(
            "[split-pad] Attached physical pad {} ({}, rumble={})",
            src_path.display(),
            src_dev.name().unwrap_or("unknown"),
            phys_supports_rumble
        );

        loop {
            if STOP_BRIDGE.load(Ordering::SeqCst) {
                break;
            }
            let poll_now = Instant::now();
            let ff_active = last_rumble != RumbleState::ZERO
                || ff_pending_until.is_some_and(|dl| poll_now < dl);
            if ff_pending_until.is_some_and(|dl| poll_now >= dl) {
                ff_pending_until = None;
            }
            let timeout_ms = if ff_active { 50u16 } else { 250u16 };
            let (src_ready, src_hup, vdev_ready) = {
                let mut pfds = [
                    PollFd::new(src_dev.as_fd(), PollFlags::POLLIN),
                    PollFd::new(vdev.as_fd(), PollFlags::POLLIN),
                ];
                match poll(&mut pfds, PollTimeout::from(timeout_ms)) {
                    Err(Errno::EINTR) => continue,
                    Err(e) => {
                        eprintln!("[split-pad] poll error on {}: {e}", src_path.display());
                        break;
                    }
                    Ok(0) => (false, false, false),
                    Ok(_) => {
                        let s_rev = pfds[0].revents().unwrap_or_else(PollFlags::empty);
                        let v_rev = pfds[1].revents().unwrap_or_else(PollFlags::empty);
                        (
                            s_rev.contains(PollFlags::POLLIN),
                            s_rev.intersects(PollFlags::POLLERR | PollFlags::POLLHUP),
                            v_rev.contains(PollFlags::POLLIN),
                        )
                    }
                }
            };

            let now = Instant::now();
            if vdev_ready {
                let v_events: Vec<InputEvent> = match vdev.fetch_events() {
                    Ok(it) => it.collect(),
                    Err(e) => {
                        eprintln!("[split-pad] WARN: vdev fetch_events failed: {e}");
                        Vec::new()
                    }
                };
                for ev in v_events {
                    match ev.destructure() {
                        EventSummary::UInput(u_ev, UInputCode::UI_FF_UPLOAD, _) => {
                            if let Ok(mut up) = vdev.process_ff_upload(u_ev) {
                                let eid = allocate_ff_slot_id(
                                    up.effect_id(),
                                    &stored_ff,
                                    MAX_FF_EFFECTS,
                                );
                                if let Some(id) = eid {
                                    up.set_effect_id(id);
                                    let data = up.effect();
                                    if let FFEffectKind::Rumble {
                                        strong_magnitude,
                                        weak_magnitude,
                                    } = data.kind
                                    {
                                        stored_ff.insert(
                                            id,
                                            (
                                                strong_magnitude,
                                                weak_magnitude,
                                                data.replay.delay,
                                                data.replay.length,
                                            ),
                                        );
                                    } else {
                                        stored_ff.remove(&id);
                                        rumble_sched.erase(id);
                                    }
                                } else {
                                    up.set_retval(-nix::libc::ENOSPC);
                                }
                            }
                        }
                        EventSummary::UInput(u_ev, UInputCode::UI_FF_ERASE, _) => {
                            if let Ok(er) = vdev.process_ff_erase(u_ev) {
                                let id = er.effect_id() as i16;
                                stored_ff.remove(&id);
                                rumble_sched.erase(id);
                            }
                        }
                        EventSummary::ForceFeedback(_, code, val)
                            if code != FFEffectCode::FF_GAIN
                                && code != FFEffectCode::FF_AUTOCENTER =>
                        {
                            let id = code.0 as i16;
                            if val > 0 {
                                if let Some(&(strong, weak, delay_ms, length_ms)) =
                                    stored_ff.get(&id)
                                {
                                    rumble_sched.play(id, strong, weak, delay_ms, length_ms, now);
                                    let end = now
                                        + Duration::from_millis(
                                            u64::from(delay_ms) + u64::from(length_ms),
                                        );
                                    ff_pending_until =
                                        Some(ff_pending_until.map_or(end, |prev| prev.max(end)));
                                }
                            } else {
                                rumble_sched.erase(id);
                            }
                        }
                        _ => {}
                    }
                }
            }

            if let Some(next_rumble) = rumble_sched.tick(now) {
                last_rumble = next_rumble;
                apply_physical_rumble(
                    &mut src_dev,
                    phys_supports_rumble,
                    &mut active_phys_ff,
                    next_rumble,
                );
            }

            if src_ready {
                match src_dev.fetch_events() {
                    Ok(events) => {
                        out_batch.clear();
                        for ev in events {
                            if let Some(mapped) = map_event_to_x360(ev, &abs_map) {
                                out_batch.push(mapped);
                            }
                        }
                        if !out_batch.is_empty() {
                            let _ = vdev.emit(&out_batch);
                        }
                    }
                    Err(e) => {
                        eprintln!(
                            "[split-pad] Physical pad disconnected ({}): {e}; keeping virtual slot alive.",
                            src_path.display()
                        );
                        break;
                    }
                }
            } else if src_hup {
                eprintln!(
                    "[split-pad] Physical pad hangup ({}); keeping virtual slot alive.",
                    src_path.display()
                );
                break;
            }
        }
        rumble_sched.clear();
        last_rumble = RumbleState::ZERO;
        drop(active_phys_ff);
        let _ = vdev.emit(&neutral_events());
    }

    Ok(())
}

fn list_gamepads() {
    let mut paths: Vec<PathBuf> = fs::read_dir("/dev/input")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
        })
        .collect();
    paths.sort();

    for p in paths {
        let Ok(dev) = Device::open(&p) else { continue };
        if !is_gamepad(&dev) {
            continue;
        }
        let id = dev.input_id();
        println!(
            "{} | {:04x}:{:04x} | {} | phys={}",
            p.display(),
            id.vendor(),
            id.product(),
            dev.name().unwrap_or("unknown"),
            dev.physical_path().unwrap_or("-")
        );
    }
}

fn print_usage() {
    println!(
        "Usage:\n  split-pad --list\n  split-pad --whitelist-preview /dev/input/eventX [...]\n  split-pad --virtual-x360 [--event /dev/input/eventX | --match <substr>] [--name <label>] [--ready-file <path>] [--no-grab]"
    );
}

pub fn cli_main(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("--list") => {
            list_gamepads();
            0
        }
        Some("--whitelist-preview") => {
            let nodes: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
            match build_input_whitelist_args(&nodes) {
                Ok(out) => {
                    println!("{}", out.join(" "));
                    0
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        Some("--virtual-x360") => {
            let mut event_path: Option<PathBuf> = None;
            let mut match_sub: Option<String> = None;
            let mut name = X360_NAME.to_string();
            let mut ready_file: Option<PathBuf> = None;
            let mut grab = true;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--event" if i + 1 < args.len() => {
                        event_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--match" if i + 1 < args.len() => {
                        match_sub = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--name" if i + 1 < args.len() => {
                        name = args[i + 1].clone();
                        i += 2;
                    }
                    "--ready-file" if i + 1 < args.len() => {
                        ready_file = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--no-grab" => {
                        grab = false;
                        i += 1;
                    }
                    _ => {
                        print_usage();
                        return 1;
                    }
                }
            }
            match run_virtual_x360_bridge(
                event_path.as_deref(),
                match_sub.as_deref(),
                &name,
                ready_file.as_deref(),
                grab,
            ) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        Some("-h" | "--help" | "help") => {
            print_usage();
            0
        }
        _ => {
            print_usage();
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_axis_maps_dualsense_and_triggers_cleanly() {
        assert_eq!(scale_axis(0, 0, 255, -32768, 32767), -32768);
        assert_eq!(scale_axis(255, 0, 255, -32768, 32767), 32767);
        let mid = scale_axis(128, 0, 255, -32768, 32767);
        assert!((-200..=200).contains(&mid));
        assert_eq!(scale_axis(512, 0, 1023, 0, 255), 127);
    }

    #[test]
    fn map_event_normalizes_sticks_digital_triggers_and_buttons() {
        let mut abs = BTreeMap::new();
        abs.insert(
            AbsoluteAxisCode::ABS_X.0,
            AbsInfo::new(128, 0, 255, 0, 0, 0),
        );
        let ev_x = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, 255);
        let mx = map_event_to_x360(ev_x, &abs).unwrap();
        assert_eq!(mx.value(), 32767);

        let ev_l2 = InputEvent::new(EventType::KEY.0, KeyCode::BTN_TL2.0, 1);
        let ml2 = map_event_to_x360(ev_l2, &abs).unwrap();
        assert_eq!(ml2.event_type(), EventType::ABSOLUTE);
        assert_eq!(ml2.code(), AbsoluteAxisCode::ABS_Z.0);
        assert_eq!(ml2.value(), 255);

        let ev_a = InputEvent::new(EventType::KEY.0, KeyCode::BTN_SOUTH.0, 1);
        let ma = map_event_to_x360(ev_a, &abs).unwrap();
        assert_eq!(ma.event_type(), EventType::KEY);
        assert_eq!(ma.code(), KeyCode::BTN_SOUTH.0);
    }

    #[test]
    fn whitelist_args_reject_traversal_and_outside_paths() {
        let ok = build_input_whitelist_args(&[
            PathBuf::from("/dev/input/event7"),
            PathBuf::from("/dev/input/js0"),
            PathBuf::from("/dev/input/event7"),
        ])
        .unwrap();
        assert_eq!(
            ok,
            vec![
                "--tmpfs",
                "/dev/input",
                "--dev-bind",
                "/dev/input/event7",
                "/dev/input/event7",
                "--dev-bind",
                "/dev/input/js0",
                "/dev/input/js0",
            ]
        );
        assert!(build_input_whitelist_args(&[PathBuf::from("/dev/sda")]).is_err());
        assert!(build_input_whitelist_args(&[PathBuf::from("/dev/input/../sda")]).is_err());
        assert!(build_input_whitelist_args(&[PathBuf::from("/dev/input/mice")]).is_err());
    }

    #[test]
    fn allocate_ff_slot_id_assigns_reuses_and_caps_slots() {
        let mut stored = BTreeMap::new();
        assert_eq!(allocate_ff_slot_id(3, &stored, 4), Some(3));
        stored.insert(0, (1, 1, 0, 100));
        stored.insert(1, (1, 1, 0, 100));
        assert_eq!(allocate_ff_slot_id(-1, &stored, 3), Some(2));
        stored.insert(2, (1, 1, 0, 100));
        assert_eq!(allocate_ff_slot_id(-1, &stored, 3), None);
        assert_eq!(allocate_ff_slot_id(1, &stored, 3), Some(1));
    }
}

#[cfg(test)]
mod uinput_name_tests {
    use super::*;

    #[test]
    fn validates_uinput_device_name() {
        assert!(validate_uinput_name("SplitGames Virtual Xbox 360").is_ok());
        assert!(validate_uinput_name("").is_err());
        assert!(validate_uinput_name(&"A".repeat(81)).is_err());
        assert!(validate_uinput_name("pad\nACTION=add").is_err());
        assert!(validate_uinput_name("pad\0x").is_err());
    }
}
