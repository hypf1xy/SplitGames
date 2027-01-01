//! Virtual Xbox 360 (`uinput`) bridge and `/dev/input` whitelist helper (`split-pad`).

use crate::backend::{
    BackendError, DeviceId, InputBackend, MountRules, is_strict_hidraw_path, validate_seat_id,
};
use crate::input_filter::{DeviceMetadata, is_real_gamepad};
use crate::sysutil::write_atomic;
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, Device, EventSummary, EventType, FFEffect,
    FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger, InputEvent, InputId, KeyCode,
    UInputCode, UinputAbsSetup,
};
use nix::errno::Errno;
use nix::fcntl::OFlag;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};
use nix::unistd::pipe2;
use rustix::fd::{BorrowedFd, OwnedFd};
use rustix::fs::inotify::{self, CreateFlags as InotifyCreateFlags, WatchFlags};
use split_padfwd::{RumbleScheduler, RumbleState};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::fs;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, AsRawFd};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

pub const X360_VENDOR: u16 = 0x045e;
pub const X360_PRODUCT: u16 = 0x028e;
pub const X360_VERSION: u16 = 0x0114;
pub const X360_NAME: &str = "Microsoft X-Box 360 pad";
pub const HOTPLUG_DEBOUNCE: Duration = Duration::from_millis(150);
const HOTPLUG_MAX_SETTLE: Duration = Duration::from_millis(450);

static STOP_BRIDGE: AtomicBool = AtomicBool::new(false);
static STOP_PIPE_WR: AtomicI32 = AtomicI32::new(-1);

extern "C" fn handle_stop_sig(_: std::ffi::c_int) {
    STOP_BRIDGE.store(true, Ordering::SeqCst);
    let fd = STOP_PIPE_WR.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte: u8 = 1;
        // SAFETY: `write(2)` is async-signal-safe per POSIX.1-2008.
        let _ = unsafe { libc::write(fd, (&byte as *const u8).cast::<libc::c_void>(), 1) };
    }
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
        // Parent must be exactly /dev/input; suffix must be digits only.
        if node.parent() != Some(Path::new("/dev/input")) {
            return Err(format!("Refusing non-direct /dev/input node: {s}"));
        }
        let Some(fname) = node.file_name().and_then(|f| f.to_str()) else {
            return Err(format!("Invalid device node path: {s}"));
        };
        let suffix_ok = fname.strip_prefix("event").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
            || fname.strip_prefix("js").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()));
        if !suffix_ok {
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

/// Lists `/dev/hidraw*` device nodes currently present on the host.
#[must_use]
pub fn discover_host_hidraw_nodes() -> Vec<PathBuf> {
    let mut nodes = Vec::new();
    let Ok(rd) = fs::read_dir("/dev") else {
        return nodes;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if let Some(rest) = s.strip_prefix("hidraw")
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            nodes.push(Path::new("/dev").join(s.as_ref()));
        }
    }
    nodes.sort();
    nodes
}

/// Finds sibling `/dev/hidraw*` nodes linked under the same physical HID parent as an `evdev` node.
#[must_use]
pub fn find_sibling_hidraw_nodes(evdev_node: &Path) -> Vec<PathBuf> {
    let Some(fname) = evdev_node.file_name().and_then(|f| f.to_str()) else {
        return Vec::new();
    };
    if !fname.starts_with("event") {
        return Vec::new();
    }
    let dev_link = Path::new("/sys/class/input").join(fname).join("device");
    let Ok(real_dev) = fs::canonicalize(dev_link) else {
        return Vec::new();
    };
    // Only the device's own `device/hidraw` dir: walking hub ancestors
    // would leak another controller's hidraw node on shared hubs/dongles.
    let mut out = BTreeSet::new();
    let Ok(rd) = fs::read_dir(real_dev.join("hidraw")) else {
        return Vec::new();
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if let Some(rest) = s.strip_prefix("hidraw")
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            out.insert(Path::new("/dev").join(s.as_ref()));
        }
    }
    out.into_iter().collect()
}

/// `split-pad` [`InputBackend`] masking both unassigned `evdev` and `hidraw` nodes per seat.
///
/// Prevents DualShock 4 / DualSense cross-seat collisions where Proton/SDL opens `/dev/hidraw*`
/// directly even when `/dev/input/event*` is already isolated.
type SeatDeviceSet = (BTreeSet<PathBuf>, BTreeSet<PathBuf>);

pub struct SplitPadInputBackend {
    all_hidraw_nodes: Vec<PathBuf>,
    evdev_to_hidraw: BTreeMap<PathBuf, Vec<PathBuf>>,
    mask_uinput: bool,
    resolve_host_sysfs: bool,
    active_seats: Mutex<BTreeMap<u8, SeatDeviceSet>>,
}

impl SplitPadInputBackend {
    #[must_use]
    pub fn new(all_hidraw_nodes: Vec<PathBuf>, mask_uinput: bool) -> Self {
        Self {
            all_hidraw_nodes,
            evdev_to_hidraw: BTreeMap::new(),
            mask_uinput,
            resolve_host_sysfs: false,
            active_seats: Mutex::new(BTreeMap::new()),
        }
    }

    #[must_use]
    pub fn with_evdev_hidraw_map(
        mut self,
        evdev_to_hidraw: BTreeMap<PathBuf, Vec<PathBuf>>,
    ) -> Self {
        self.evdev_to_hidraw = evdev_to_hidraw;
        self
    }

    #[must_use]
    pub fn from_host_dev() -> Self {
        Self {
            all_hidraw_nodes: discover_host_hidraw_nodes(),
            evdev_to_hidraw: BTreeMap::new(),
            mask_uinput: true,
            resolve_host_sysfs: true,
            active_seats: Mutex::new(BTreeMap::new()),
        }
    }
}

impl InputBackend for SplitPadInputBackend {
    fn isolate_seat(
        &self,
        seat: u8,
        assigned_devices: &[DeviceId],
    ) -> Result<MountRules, BackendError> {
        validate_seat_id(seat)?;

        let mut allowed_evdev_set = BTreeSet::new();
        let mut allowed_hidraw_set = BTreeSet::new();

        for dev in assigned_devices {
            for ev in &dev.evdev_nodes {
                let s = ev.to_string_lossy();
                if s == "/dev/uinput" {
                    return Err(BackendError::SecurityPolicy(
                        "refusing to expose /dev/uinput to a game seat".into(),
                    ));
                }
                allowed_evdev_set.insert(ev.clone());
                if let Some(mapped) = self.evdev_to_hidraw.get(ev) {
                    for h in mapped {
                        if !is_strict_hidraw_path(h) {
                            return Err(BackendError::DeviceValidation(format!(
                                "invalid mapped hidraw path: {}",
                                h.display()
                            )));
                        }
                        allowed_hidraw_set.insert(h.clone());
                    }
                } else if self.resolve_host_sysfs {
                    for h in find_sibling_hidraw_nodes(ev) {
                        if is_strict_hidraw_path(&h) {
                            allowed_hidraw_set.insert(h);
                        }
                    }
                }
            }
            for h in &dev.hidraw_nodes {
                if !is_strict_hidraw_path(h) {
                    return Err(BackendError::DeviceValidation(format!(
                        "invalid hidraw path: {}",
                        h.display()
                    )));
                }
                allowed_hidraw_set.insert(h.clone());
            }
        }

        let allowed_evdev: Vec<PathBuf> = allowed_evdev_set.iter().cloned().collect();
        let allowed_hidraw: Vec<PathBuf> = allowed_hidraw_set.iter().cloned().collect();

        // Validate evdev whitelist first before recording seat ownership.
        let mut bwrap_args = build_input_whitelist_args(&allowed_evdev)
            .map_err(BackendError::DeviceValidation)?;

        let mut all_hidraw_set = BTreeSet::new();
        for h in &self.all_hidraw_nodes {
            if !is_strict_hidraw_path(h) {
                return Err(BackendError::DeviceValidation(format!(
                    "invalid host hidraw path: {}",
                    h.display()
                )));
            }
            all_hidraw_set.insert(h.clone());
        }

        // Prevent cross-seat DualShock/DualSense collisions and include other seats' nodes in mask set.
        {
            let mut guard = self
                .active_seats
                .lock()
                .map_err(|_| BackendError::Io("input seat mutex poisoned".into()))?;
            for (&other_seat, (other_ev, other_hid)) in guard.iter() {
                if other_seat == seat {
                    continue;
                }
                if let Some(dup) = allowed_evdev_set.intersection(other_ev).next() {
                    return Err(BackendError::SecurityPolicy(format!(
                        "evdev device {} already assigned to seat {other_seat}",
                        dup.display()
                    )));
                }
                if let Some(dup) = allowed_hidraw_set.intersection(other_hid).next() {
                    return Err(BackendError::SecurityPolicy(format!(
                        "hidraw device {} already assigned to seat {other_seat}",
                        dup.display()
                    )));
                }
                all_hidraw_set.extend(other_hid.iter().cloned());
            }
            guard.insert(
                seat,
                (allowed_evdev_set.clone(), allowed_hidraw_set.clone()),
            );
        }

        let masked_hidraw: Vec<PathBuf> = all_hidraw_set
            .difference(&allowed_hidraw_set)
            .cloned()
            .collect();

        if self.mask_uinput {
            bwrap_args.extend(["--ro-bind".into(), "/dev/null".into(), "/dev/uinput".into()]);
        }
        for h in &allowed_hidraw {
            let hs = h.to_string_lossy().into_owned();
            bwrap_args.extend(["--dev-bind".into(), hs.clone(), hs]);
        }
        for h in &masked_hidraw {
            bwrap_args.extend([
                "--ro-bind".into(),
                "/dev/null".into(),
                h.to_string_lossy().into_owned(),
            ]);
        }

        Ok(MountRules {
            bwrap_args,
            allowed_evdev,
            allowed_hidraw,
            masked_hidraw,
            mask_uinput: self.mask_uinput,
        })
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let mut guard = self
            .active_seats
            .lock()
            .map_err(|_| BackendError::Io("input seat mutex poisoned".into()))?;
        guard.remove(&seat);
        Ok(())
    }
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareFingerprint {
    pub vendor_id: u16,
    pub product_id: u16,
    pub phys: String,
    pub uniq: String,
    pub metadata: DeviceMetadata,
}

impl HardwareFingerprint {
    #[must_use]
    pub fn from_device(dev: &Device) -> Self {
        let id = dev.input_id();
        let keys = dev.supported_keys();
        let has_ev_abs = dev.supported_events().contains(EventType::ABSOLUTE);
        let has_btn_south = keys.is_some_and(|k| k.contains(KeyCode::BTN_SOUTH));
        let has_btn_gamepad = has_btn_south || keys.is_some_and(|k| k.contains(KeyCode::BTN_EAST));
        let has_btn_joystick = keys.is_some_and(|k| k.contains(KeyCode::BTN_TRIGGER));
        let has_rel_xy = dev.supported_relative_axes().is_some_and(|rel| {
            rel.contains(evdev::RelativeAxisCode::REL_X)
                && rel.contains(evdev::RelativeAxisCode::REL_Y)
        });
        let has_alpha_keys =
            keys.is_some_and(|k| k.contains(KeyCode::KEY_Q) && k.contains(KeyCode::KEY_A));

        Self {
            vendor_id: id.vendor(),
            product_id: id.product(),
            phys: dev.physical_path().unwrap_or("").trim().to_owned(),
            uniq: dev.unique_name().unwrap_or("").trim().to_owned(),
            metadata: DeviceMetadata {
                name: dev.name().unwrap_or("").trim().to_owned(),
                has_ev_abs,
                has_btn_gamepad,
                has_btn_south,
                has_btn_joystick,
                has_rel_xy,
                has_alpha_keys,
            },
        }
    }

    #[must_use]
    pub fn match_score(&self, candidate: &Self) -> Option<u8> {
        if !is_real_gamepad(&candidate.metadata) {
            return None;
        }
        if candidate.vendor_id != self.vendor_id || candidate.product_id != self.product_id {
            return None;
        }
        if !self.uniq.is_empty() && candidate.uniq == self.uniq {
            return Some(100);
        }
        if !self.phys.is_empty() && candidate.phys == self.phys {
            return Some(80);
        }
        if !self.metadata.name.is_empty()
            && candidate.metadata.name.eq_ignore_ascii_case(&self.metadata.name)
        {
            return Some(40);
        }
        Some(10)
    }
}

fn is_fd_stale(raw_fd: i32, expected_path: &Path) -> bool {
    let link = match fs::read_link(format!("/proc/self/fd/{raw_fd}")) {
        Ok(p) => p,
        Err(_) => return true,
    };
    if link.to_string_lossy().ends_with(" (deleted)") {
        return true;
    }
    !expected_path.exists()
}

fn drain_inotify(ino_fd: BorrowedFd<'_>) -> bool {
    let mut buf = [MaybeUninit::<u8>::uninit(); 4096];
    let mut saw_event = false;
    let mut reader = inotify::Reader::new(ino_fd, &mut buf);
    loop {
        match reader.next() {
            Ok(_ev) => saw_event = true,
            Err(rustix::io::Errno::WOULDBLOCK) => return saw_event,
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return saw_event,
        }
    }
}

fn debounce_hotplug_events(ino_fd: BorrowedFd<'_>, stop_fd: BorrowedFd<'_>) {
    let start = Instant::now();
    loop {
        if STOP_BRIDGE.load(Ordering::SeqCst) {
            return;
        }
        let elapsed = start.elapsed();
        if elapsed >= HOTPLUG_MAX_SETTLE {
            return;
        }
        let wait = HOTPLUG_DEBOUNCE.min(HOTPLUG_MAX_SETTLE.saturating_sub(elapsed));
        let wait_ms = u16::try_from(wait.as_millis()).unwrap_or(150);
        let mut pfds = [
            PollFd::new(ino_fd, PollFlags::POLLIN),
            PollFd::new(stop_fd, PollFlags::POLLIN),
        ];
        match poll(&mut pfds, PollTimeout::from(wait_ms)) {
            Ok(0) => return,
            Ok(_) => {
                if pfds[1]
                    .revents()
                    .is_some_and(|r| r.contains(PollFlags::POLLIN))
                {
                    return;
                }
                let _ = drain_inotify(ino_fd);
            }
            Err(Errno::EINTR) => continue,
            Err(_) => return,
        }
    }
}

fn is_gamepad(dev: &Device) -> bool {
    is_real_gamepad(&HardwareFingerprint::from_device(dev).metadata)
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
    preferred_fp: Option<&HardwareFingerprint>,
    own_nodes: &[PathBuf],
) -> Option<(PathBuf, Device, HardwareFingerprint)> {
    if let Some(ev_path) = target_event {
        let ev_s = ev_path.to_string_lossy();
        if crate::validate::valid_evdev_path(&ev_s)
            && !fs::symlink_metadata(ev_path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        {
            let canon = fs::canonicalize(ev_path).unwrap_or_else(|_| ev_path.to_path_buf());
            if !own_nodes.contains(&canon)
                && let Ok(dev) = Device::open(ev_path)
            {
                let fp = HardwareFingerprint::from_device(&dev);
                if is_real_gamepad(&fp.metadata) {
                    return Some((ev_path.to_path_buf(), dev, fp));
                }
                eprintln!(
                    "[split-pad] WARN: refusing non-gamepad device {}: {}",
                    ev_path.display(),
                    fp.metadata.name
                );
            }
        }
        // Only fall back to fingerprint matching after initial attach was lost.
        preferred_fp?;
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

    let mut best: Option<(u8, PathBuf, Device, HardwareFingerprint)> = None;
    for p in paths {
        let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if own_nodes.contains(&canon) {
            continue;
        }
        let Ok(dev) = Device::open(&p) else { continue };
        let fp = HardwareFingerprint::from_device(&dev);
        if !is_real_gamepad(&fp.metadata) {
            continue;
        }
        if let Some(pref) = preferred_fp
            && let Some(score) = pref.match_score(&fp)
        {
            let replace = best.as_ref().is_none_or(|(bscore, ..)| score > *bscore);
            if replace {
                best = Some((score, p, dev, fp));
            }
            continue;
        }
        if target_event.is_none() {
            let hay = format!(
                "{} {} {} {:04x}:{:04x}",
                fp.metadata.name, fp.phys, fp.uniq, fp.vendor_id, fp.product_id
            )
            .to_ascii_lowercase();
            if needle.as_deref().is_none_or(|n| hay.contains(n)) {
                return Some((p, dev, fp));
            }
        }
    }
    best.map(|(_, p, d, fp)| (p, d, fp))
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
    let (stop_rd, stop_wr): (OwnedFd, OwnedFd) = pipe2(OFlag::O_NONBLOCK | OFlag::O_CLOEXEC)
        .map_err(|e| format!("Failed to create stop self-pipe: {e}"))?;
    STOP_PIPE_WR.store(stop_wr.as_raw_fd(), Ordering::SeqCst);
    struct StopPipeGuard;
    impl Drop for StopPipeGuard {
        fn drop(&mut self) {
            STOP_PIPE_WR.store(-1, Ordering::SeqCst);
        }
    }
    let _stop_guard = StopPipeGuard;

    let action = SigAction::new(
        SigHandler::Handler(handle_stop_sig),
        SaFlags::empty(),
        SigSet::empty(),
    );
    // SAFETY: handle_stop_sig only sets an AtomicBool and writes 1 byte to a nonblocking pipe.
    unsafe {
        let _ = sigaction(Signal::SIGTERM, &action);
        let _ = sigaction(Signal::SIGINT, &action);
    }

    let ino_fd = inotify::init(InotifyCreateFlags::NONBLOCK | InotifyCreateFlags::CLOEXEC)
        .map_err(|e| format!("Failed to init inotify: {e}"))?;
    inotify::add_watch(
        &ino_fd,
        "/dev/input",
        WatchFlags::CREATE | WatchFlags::DELETE | WatchFlags::MOVED_TO | WatchFlags::MOVED_FROM | WatchFlags::ATTRIB,
    )
    .map_err(|e| format!("Failed to watch /dev/input via inotify: {e}"))?;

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
    let mut remembered_fp: Option<HardwareFingerprint> = None;

    let own_nodes: Vec<PathBuf> = node_list
        .iter()
        .map(|s| fs::canonicalize(s).unwrap_or_else(|_| PathBuf::from(s)))
        .collect();
    while !STOP_BRIDGE.load(Ordering::SeqCst) {
        let Some((src_path, mut src_dev, fp)) = open_matching_physical(
            target_event,
            match_sub,
            remembered_fp.as_ref(),
            &own_nodes,
        ) else {
            let mut wait_pfds = [
                PollFd::new(ino_fd.as_fd(), PollFlags::POLLIN),
                PollFd::new(stop_rd.as_fd(), PollFlags::POLLIN),
                PollFd::new(vdev.as_fd(), PollFlags::POLLIN),
            ];
            match poll(&mut wait_pfds, PollTimeout::NONE) {
                Ok(_) => {
                    if wait_pfds[2]
                        .revents()
                        .is_some_and(|r| r.contains(PollFlags::POLLIN))
                        && let Ok(it) = vdev.fetch_events()
                    {
                        for _ in it {}
                    }
                    if drain_inotify(ino_fd.as_fd()) {
                        debounce_hotplug_events(ino_fd.as_fd(), stop_rd.as_fd());
                    }
                }
                Err(Errno::EINTR) => continue,
                Err(e) => return Err(format!("Hotplug inotify poll failed: {e}")),
            }
            continue;
        };
        remembered_fp = Some(fp);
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
            let timeout = if ff_active {
                PollTimeout::from(50u16)
            } else {
                PollTimeout::NONE
            };
            let (src_ready, src_hup, vdev_ready, ino_ready) = {
                let mut pfds = [
                    PollFd::new(src_dev.as_fd(), PollFlags::POLLIN),
                    PollFd::new(vdev.as_fd(), PollFlags::POLLIN),
                    PollFd::new(ino_fd.as_fd(), PollFlags::POLLIN),
                    PollFd::new(stop_rd.as_fd(), PollFlags::POLLIN),
                ];
                match poll(&mut pfds, timeout) {
                    Err(Errno::EINTR) => continue,
                    Err(e) => {
                        eprintln!("[split-pad] poll error on {}: {e}", src_path.display());
                        break;
                    }
                    Ok(0) => (false, false, false, false),
                    Ok(_) => {
                        let s_rev = pfds[0].revents().unwrap_or_else(PollFlags::empty);
                        let v_rev = pfds[1].revents().unwrap_or_else(PollFlags::empty);
                        let i_rev = pfds[2].revents().unwrap_or_else(PollFlags::empty);
                        (
                            s_rev.contains(PollFlags::POLLIN),
                            s_rev.intersects(PollFlags::POLLERR | PollFlags::POLLHUP),
                            v_rev.contains(PollFlags::POLLIN),
                            i_rev.contains(PollFlags::POLLIN),
                        )
                    }
                }
            };
            if ino_ready && drain_inotify(ino_fd.as_fd()) && is_fd_stale(src_dev.as_fd().as_raw_fd(), &src_path) {
                eprintln!(
                    "[split-pad] Physical pad handle became stale ({}); keeping virtual slot alive.",
                    src_path.display()
                );
                break;
            }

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
                                    if let Err(err) =
                                        rumble_sched.play(id, strong, weak, delay_ms, length_ms, now)
                                    {
                                        eprintln!("[split-pad] rumble play ignored: {err}");
                                    } else {
                                        let span = Duration::from_millis(
                                            u64::from(delay_ms) + u64::from(length_ms),
                                        );
                                        if let Some(end) = now.checked_add(span) {
                                            ff_pending_until =
                                                Some(ff_pending_until.map_or(end, |prev| prev.max(end)));
                                        }
                                    }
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
        assert!(build_input_whitelist_args(&[PathBuf::from("/dev/input/eventX")]).is_err());
        assert!(build_input_whitelist_args(&[PathBuf::from("/dev/input/sub/event1")]).is_err());
        assert!(build_input_whitelist_args(&[PathBuf::from("/dev/input/event")]).is_err());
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

    #[test]
    fn hardware_fingerprint_ranks_uniq_then_phys_and_rejects_motion() {
        let base = HardwareFingerprint {
            vendor_id: 0x054c,
            product_id: 0x0ce6,
            phys: "usb-0000:00:14.0-1/input0".into(),
            uniq: "aa:bb:cc:dd:ee:ff".into(),
            metadata: DeviceMetadata {
                name: "DualSense Wireless Controller".into(),
                has_ev_abs: true,
                has_btn_gamepad: true,
                has_btn_south: true,
                ..DeviceMetadata::default()
            },
        };
        let same_uniq = HardwareFingerprint {
            phys: "usb-0000:00:14.0-2/input0".into(),
            ..base.clone()
        };
        let same_phys = HardwareFingerprint {
            uniq: "00:00:00:00:00:00".into(),
            ..base.clone()
        };
        let motion = HardwareFingerprint {
            metadata: DeviceMetadata {
                name: "DualSense Wireless Controller Motion Sensors".into(),
                ..base.metadata.clone()
            },
            ..base.clone()
        };
        assert_eq!(base.match_score(&same_uniq), Some(100));
        assert_eq!(base.match_score(&same_phys), Some(80));
        assert_eq!(base.match_score(&motion), None);
        assert_eq!(HOTPLUG_DEBOUNCE, Duration::from_millis(150));
    }

    #[test]
    fn split_pad_input_backend_masks_unassigned_evdev_and_hidraw_for_dualsense() {
        let mut hidraw_map = BTreeMap::new();
        hidraw_map.insert(
            PathBuf::from("/dev/input/event10"),
            vec![PathBuf::from("/dev/hidraw2")],
        );
        hidraw_map.insert(
            PathBuf::from("/dev/input/event11"),
            vec![PathBuf::from("/dev/hidraw3")],
        );
        let backend = SplitPadInputBackend::new(
            vec![
                PathBuf::from("/dev/hidraw1"),
                PathBuf::from("/dev/hidraw2"),
                PathBuf::from("/dev/hidraw3"),
            ],
            true,
        )
        .with_evdev_hidraw_map(hidraw_map);

        let ds_p1 = DeviceId::from_nodes(vec![PathBuf::from("/dev/input/event10")], vec![])
            .with_metadata("DualSense P1", 0x054c, 0x0ce6, Some("aa:bb".into()));
        let ds_p2 = DeviceId::from_nodes(vec![PathBuf::from("/dev/input/event11")], vec![])
            .with_metadata("DualSense P2", 0x054c, 0x0ce6, Some("cc:dd".into()));
        assert!(ds_p1.is_sony_hid());

        let r1 = backend.isolate_seat(1, &[ds_p1]).expect("seat 1");
        assert_eq!(r1.allowed_evdev, vec![PathBuf::from("/dev/input/event10")]);
        assert_eq!(r1.allowed_hidraw, vec![PathBuf::from("/dev/hidraw2")]);
        assert_eq!(
            r1.masked_hidraw,
            vec![PathBuf::from("/dev/hidraw1"), PathBuf::from("/dev/hidraw3")]
        );
        assert!(r1.mask_uinput);
        assert!(r1.bwrap_args.windows(2).any(|w| w == ["--tmpfs", "/dev/input"]));
        assert!(r1.bwrap_args.windows(3).any(|w| w == ["--ro-bind", "/dev/null", "/dev/uinput"]));
        assert!(r1.bwrap_args.windows(3).any(|w| w == ["--dev-bind", "/dev/hidraw2", "/dev/hidraw2"]));
        assert!(r1.bwrap_args.windows(3).any(|w| w == ["--ro-bind", "/dev/null", "/dev/hidraw3"]));

        // Collision on seat 2 sharing seat 1's hidraw must be rejected.
        let collision = DeviceId::from_nodes(
            vec![PathBuf::from("/dev/input/event12")],
            vec![PathBuf::from("/dev/hidraw2")],
        );
        assert!(matches!(
            backend.isolate_seat(2, &[collision]),
            Err(BackendError::SecurityPolicy(_))
        ));

        // Disjoint DualSense for seat 2 succeeds and hides seat 1's nodes.
        let r2 = backend.isolate_seat(2, &[ds_p2]).expect("seat 2");
        assert_eq!(r2.allowed_hidraw, vec![PathBuf::from("/dev/hidraw3")]);
        assert!(r2.masked_hidraw.contains(&PathBuf::from("/dev/hidraw2")));

        // Release frees ownership cleanly.
        backend.release_seat(1).expect("release 1");
        let bad_hid = DeviceId::from_nodes(vec![], vec![PathBuf::from("/dev/hidrawX")]);
        assert!(matches!(
            backend.isolate_seat(1, &[bad_hid]),
            Err(BackendError::DeviceValidation(_))
        ));
        let uinput_dev = DeviceId::from_nodes(vec![PathBuf::from("/dev/uinput")], vec![]);
        assert!(matches!(
            backend.isolate_seat(1, &[uinput_dev]),
            Err(BackendError::SecurityPolicy(_))
        ));
    }
}
