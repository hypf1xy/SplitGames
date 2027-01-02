//! Per-player isolation wrapper (`split-wrap`): controller discovery, bwrap, Goldberg, pasta/netns, gamescope.

use crate::sysutil::{
    base_dir, copy_dir_recursive_symlinks, ensure_dir_0700, home_dir, is_executable_file,
    path_basename, read_proc_comm, read_proc_stat_state_ppid, read_trimmed_lower, realpath_lenient,
    remove_dir_force, resolve_goldberg_root, run_with_timeout, runtime_root, split_run_dir,
    valid_evdev_path, valid_slug, which, write_atomic,
};
use nix::unistd::getuid;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct PadInfo {
    pub name: String,
    pub event: String,
    pub js: Vec<String>,
    pub hidraws: Vec<String>,
    pub direct_hidraw: bool,
    pub uniq: String,
    pub phys: String,
    pub sig: String,
    pub vid: String,
    pub pid: String,
}

#[derive(Debug, Serialize)]
struct PadJsonRow<'a> {
    idx: usize,
    event: &'a str,
    js: &'a [String],
    name: &'a str,
    phys: &'a str,
    uniq: &'a str,
}

fn pad_order_file() -> PathBuf {
    base_dir().join("pad_order.json")
}

fn has_btn_south(kcaps: &str) -> bool {
    let kcaps = kcaps.trim();
    if kcaps.is_empty() || kcaps == "0" {
        return false;
    }
    let mut words = Vec::new();
    for w in kcaps.split_whitespace() {
        let Ok(v) = u64::from_str_radix(w, 16) else {
            return false;
        };
        words.push(v);
    }
    let wbits = usize::BITS as usize;
    let idx = words.len() as isize - 1 - (304 / wbits) as isize;
    idx >= 0 && (words[idx as usize] & (1u64 << (304 % wbits))) != 0
}

fn is_non_pad_udev(ev_sys: &Path) -> bool {
    let dev_mm = read_trimmed_lower(&ev_sys.join("dev"));
    if dev_mm.is_empty() {
        return false;
    }
    let ufile = PathBuf::from(format!("/run/udev/data/c{dev_mm}"));
    if !ufile.exists() {
        return false;
    }
    let utxt = read_trimmed_lower(&ufile);
    if utxt.contains("e:id_input_joystick=1") {
        return utxt.contains("e:id_input_touchpad=1")
            || utxt.contains("e:id_input_accelerometer=1");
    }
    utxt.contains("e:id_input_touchpad=1")
        || utxt.contains("e:id_input_accelerometer=1")
        || utxt.contains("e:id_input_keyboard=1")
        || utxt.contains("e:id_input_mouse=1")
}

fn walk_has_other_input_if(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if name_s.starts_with("event") {
            let dmm = read_trimmed_lower(&p.join("dev"));
            if !dmm.is_empty() {
                let ut = read_trimmed_lower(Path::new(&format!("/run/udev/data/c{dmm}")));
                if ut.contains("e:id_input_keyboard=1")
                    || ut.contains("e:id_input_mouse=1")
                    || ut.contains("e:id_input_touchpad=1")
                    || ut.contains("e:id_input_joystick=1")
                {
                    return true;
                }
            }
        }
        if walk_has_other_input_if(&p) {
            return true;
        }
    }
    false
}

fn walk_usb_hidraws(
    dir: &Path,
    depth: usize,
    usb_root: &Path,
    ev_real: &Path,
    out: &mut HashSet<String>,
) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        if entry.file_name() == "hidraw" {
            if let Ok(rel) = p.strip_prefix(usb_root)
                && let Some(first) = rel.components().next()
            {
                let usb_if = usb_root.join(first.as_os_str());
                let same_if = ev_real.starts_with(&usb_if);
                if !same_if && usb_if.is_dir() && walk_has_other_input_if(&usb_if) {
                    continue;
                }
            }
            if let Ok(hrd) = fs::read_dir(&p) {
                for he in hrd.flatten() {
                    let hp = format!("/dev/{}", he.file_name().to_string_lossy());
                    if Path::new(&hp).exists() {
                        out.insert(hp);
                    }
                }
            }
        } else {
            walk_usb_hidraws(&p, depth + 1, usb_root, ev_real, out);
        }
    }
}

pub fn find_hidraws(ev_sys: &Path) -> Vec<String> {
    let mut hidraws = HashSet::new();
    for rel in ["device/device/hidraw", "device/hidraw"] {
        let hdir = realpath_lenient(&ev_sys.join(rel));
        if hdir.is_dir()
            && let Ok(rd) = fs::read_dir(&hdir)
        {
            for e in rd.flatten() {
                let hp = format!("/dev/{}", e.file_name().to_string_lossy());
                if Path::new(&hp).exists() {
                    hidraws.insert(hp);
                }
            }
        }
    }
    let mut cur = realpath_lenient(&ev_sys.join("device"));
    let mut usb_root = None;
    for _ in 0..5 {
        if cur.join("idVendor").is_file() && cur.join("idProduct").is_file() {
            usb_root = Some(cur.clone());
            break;
        }
        let Some(par) = cur.parent() else { break };
        if par == cur || par == Path::new("/sys") {
            break;
        }
        cur = par.to_path_buf();
    }
    if let Some(root) = usb_root {
        let ev_real = realpath_lenient(ev_sys);
        walk_usb_hidraws(&root, 0, &root, &ev_real, &mut hidraws);
    }
    let mut sorted: Vec<String> = hidraws.into_iter().collect();
    sorted.sort();
    sorted
}

fn list_js_devs(dev_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dev_dir) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("js") {
            let jp = format!("/dev/input/{name}");
            if Path::new(&jp).exists() {
                out.push(jp);
            }
        }
    }
    out.sort();
    out
}

pub fn get_pads(allow_steam: bool, apply_saved: bool) -> Vec<PadInfo> {
    let mut ev_paths: Vec<(usize, PathBuf, String)> = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/class/input") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(rest) = name.strip_prefix("event") {
                let idx = rest.parse::<usize>().unwrap_or(0);
                ev_paths.push((idx, e.path(), name));
            }
        }
    }
    ev_paths.sort_by_key(|(idx, _, _)| *idx);

    let mut pads = Vec::new();
    for (_, ev_sys, ev_name) in ev_paths {
        let dev_dir = ev_sys.join("device");
        let vid = read_trimmed_lower(&dev_dir.join("id/vendor"));
        let pid = read_trimmed_lower(&dev_dir.join("id/product"));
        let jname = read_trimmed_lower(&dev_dir.join("name"));
        let kcaps = read_trimmed_lower(&dev_dir.join("capabilities/key"));
        if !has_btn_south(&kcaps) || is_non_pad_udev(&ev_sys) {
            continue;
        }
        if !allow_steam && vid == "28de" && pid == "11ff" {
            continue;
        }
        if [
            "motion sensor",
            "touchpad",
            "accelerometer",
            "gyro",
            " imu",
            "keyboard",
            "mouse",
        ]
        .iter()
        .any(|bad| jname.contains(bad))
        {
            continue;
        }
        let ev_dev = format!("/dev/input/{ev_name}");
        if !Path::new(&ev_dev).exists() {
            continue;
        }
        let uniq = read_trimmed_lower(&dev_dir.join("uniq"));
        let phys = read_trimmed_lower(&dev_dir.join("phys"));
        let sig = if !uniq.is_empty() || !phys.is_empty() {
            format!("{uniq}|{phys}")
        } else {
            ev_dev.clone()
        };
        let direct_hidraw = realpath_lenient(&ev_sys.join("device/hidraw")).is_dir()
            || realpath_lenient(&ev_sys.join("device/device/hidraw")).is_dir();
        pads.push(PadInfo {
            name: jname,
            event: ev_dev,
            js: list_js_devs(&dev_dir),
            hidraws: find_hidraws(&ev_sys),
            direct_hidraw,
            uniq,
            phys,
            sig,
            vid,
            pid,
        });
    }

    let order_fp = pad_order_file();
    if apply_saved
        && !pads.is_empty()
        && order_fp.is_file()
        && let Ok(txt) = fs::read_to_string(&order_fp)
        && let Ok(saved) = serde_json::from_str::<Vec<String>>(&txt)
        && !saved.is_empty()
    {
        let mut uniq_cnt: HashMap<String, usize> = HashMap::new();
        for pd in &pads {
            if !pd.uniq.is_empty() {
                *uniq_cnt.entry(pd.uniq.clone()).or_insert(0) += 1;
            }
        }
        let mut indexed: Vec<(usize, PadInfo)> = pads.into_iter().enumerate().collect();
        indexed.sort_by_key(|(orig_i, pd)| {
            if let Some(si) = saved.iter().position(|sv| sv == &pd.sig) {
                return (0usize, si, *orig_i);
            }
            if !pd.uniq.is_empty() && uniq_cnt.get(&pd.uniq).copied().unwrap_or(0) == 1 {
                let pref = format!("{}|", pd.uniq);
                if let Some(si) = saved.iter().position(|sv| sv.starts_with(&pref)) {
                    return (1usize, si, *orig_i);
                }
            }
            (2usize, *orig_i, *orig_i)
        });
        pads = indexed.into_iter().map(|(_, p)| p).collect();
    }
    pads
}

pub fn print_pads_json(pads: &[PadInfo]) {
    let rows: Vec<PadJsonRow<'_>> = pads
        .iter()
        .enumerate()
        .map(|(i, pd)| PadJsonRow {
            idx: i,
            event: &pd.event,
            js: &pd.js,
            name: &pd.name,
            phys: &pd.phys,
            uniq: &pd.uniq,
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into())
    );
}

fn find_gamescope_pid() -> i32 {
    let mut pid = nix::unistd::getppid().as_raw();
    let mut seen = HashSet::new();
    for _ in 0..12 {
        if pid <= 1 || !seen.insert(pid) {
            break;
        }
        let comm = read_proc_comm(pid);
        let exe_bn = fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if matches!(
            comm.as_str(),
            "gamescope" | "gamescope-wl" | "gamescope-xwm"
        ) || exe_bn == "gamescope"
        {
            return pid;
        }
        let Some((_, ppid)) = read_proc_stat_state_ppid(pid) else {
            break;
        };
        pid = ppid;
    }
    0
}

fn get_steam_virtual_devs() -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(rd) = fs::read_dir("/sys/class/input") else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("event") {
            continue;
        }
        let ev_sys = e.path();
        let dev_dir = ev_sys.join("device");
        let vid = read_trimmed_lower(&dev_dir.join("id/vendor"));
        let pid = read_trimmed_lower(&dev_dir.join("id/product"));
        if vid == "28de" && pid == "11ff" {
            let ev_dev = format!("/dev/input/{name}");
            if Path::new(&ev_dev).exists() {
                out.insert(ev_dev);
            }
            out.extend(list_js_devs(&dev_dir));
            out.extend(find_hidraws(&ev_sys));
        }
    }
    out
}

fn json_val_to_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn inst_str(inst: &Map<String, Value>, key: &str) -> String {
    inst.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn inst_bool(inst: &Map<String, Value>, key: &str, default: bool) -> bool {
    inst.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn inst_i64(inst: &Map<String, Value>, key: &str, default: i64) -> i64 {
    inst.get(key).and_then(Value::as_i64).unwrap_or(default)
}

fn inst_str_list(inst: &Map<String, Value>, key: &str) -> Vec<String> {
    inst.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Null => None,
                    other => Some(other.to_string()),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn resolve_inst_candidates(sdir: &Path, gslug: &str, slot: u32) -> Vec<PathBuf> {
    let mut cands = Vec::new();
    if !gslug.is_empty() && valid_slug(gslug) {
        cands.push(sdir.join(format!("inst-{gslug}-{slot}.json")));
    }
    cands.push(sdir.join(format!("inst-{slot}.json")));
    cands
}

fn load_inst(slot: u32) -> Map<String, Value> {
    let sdir = split_run_dir();
    let gslug = std::env::var("SPLIT_GAME").unwrap_or_default();
    if !gslug.is_empty() && !valid_slug(&gslug) {
        eprintln!("[split-wrap] WARN: Ignoring invalid SPLIT_GAME slug in load_inst.");
        return Map::new();
    }
    for fp in resolve_inst_candidates(&sdir, &gslug, slot) {
        if fp.is_file()
            && let Ok(txt) = fs::read_to_string(&fp)
            && let Ok(Value::Object(map)) = serde_json::from_str(&txt)
        {
            return map;
        }
    }
    Map::new()
}

fn select_pad_idx(pads: &[PadInfo], inst: &Map<String, Value>, slot: u32) -> isize {
    let psig = inst_str(inst, "pad_sig");
    if !psig.is_empty() {
        let hits: Vec<usize> = pads
            .iter()
            .enumerate()
            .filter_map(|(i, p)| if p.sig == psig { Some(i) } else { None })
            .collect();
        if hits.len() == 1 {
            return hits[0] as isize;
        }
    }
    let pev = inst_str(inst, "pad_event");
    if !pev.is_empty() {
        let hits: Vec<usize> = pads
            .iter()
            .enumerate()
            .filter_map(|(i, p)| if p.event == pev { Some(i) } else { None })
            .collect();
        if hits.len() == 1 {
            return hits[0] as isize;
        }
    }
    match inst.get("pad_idx") {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(slot as i64 - 1) as isize,
        Some(Value::Null) => -1,
        _ => slot as isize - 1,
    }
}

fn self_wrap_exec_prefix() -> (PathBuf, bool) {
    if let Ok(exe) = std::env::current_exe() {
        let bn = exe
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if bn == "split-wrap" {
            return (exe, false);
        }
        return (exe, true);
    }
    (PathBuf::from("split-wrap"), false)
}

fn append_pv_ro_path(env: &mut HashMap<String, String>, path: &Path) {
    let p = path.to_string_lossy();
    if p.is_empty() {
        return;
    }
    let mut parts: Vec<String> = env
        .get("PRESSURE_VESSEL_FILESYSTEMS_RO")
        .map(|s| {
            s.split(':')
                .filter(|item| !item.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if !parts.iter().any(|item| item == p.as_ref()) {
        parts.push(p.into_owned());
    }
    env.insert("PRESSURE_VESSEL_FILESYSTEMS_RO".into(), parts.join(":"));
}

fn is_valid_display_num(dnum: &str) -> bool {
    !dnum.is_empty() && dnum.bytes().all(|b| b.is_ascii_digit())
}

fn is_safe_tmp_subpath(raw: &str) -> bool {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\n') {
        return false;
    }
    let p = Path::new(raw);
    if !p.is_absolute()
        || !p.starts_with("/tmp")
        || p == Path::new("/tmp")
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let tmp_real = realpath_lenient(Path::new("/tmp"));
    let rp = realpath_lenient(p);
    rp.starts_with(&tmp_real) && rp != tmp_real
}

fn is_safe_runtime_bind(real_rt: &Path, candidate: &Path) -> bool {
    let Some(cs) = candidate.to_str() else {
        return false;
    };
    if cs.is_empty()
        || cs.contains('\0')
        || cs.contains('\n')
        || !candidate.is_absolute()
        || candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let Ok(rel) = candidate.strip_prefix(real_rt) else {
        return false;
    };
    if rel.as_os_str().is_empty() || rel == Path::new("bus") || rel.starts_with("systemd") {
        return false;
    }
    let rt_real = realpath_lenient(real_rt);
    let cand_real = realpath_lenient(candidate);
    let Ok(rel_real) = cand_real.strip_prefix(&rt_real) else {
        return false;
    };
    !(rel_real.as_os_str().is_empty()
        || rel_real == Path::new("bus")
        || rel_real.starts_with("systemd"))
}

fn is_safe_host_bind_path(raw: &str, real_rt: &Path) -> bool {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\n') {
        return false;
    }
    let p = Path::new(raw);
    if !p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let rt_real = realpath_lenient(real_rt);
    let rp = realpath_lenient(p);
    let rt_bus = real_rt.join("bus");
    let rt_sysd = real_rt.join("systemd");
    let rt_real_bus = rt_real.join("bus");
    let rt_real_sysd = rt_real.join("systemd");
    for check in [p, rp.as_path()] {
        if check == Path::new("/")
            || check == real_rt
            || check == rt_real.as_path()
        {
            return false;
        }
        for bad_pref in [
            Path::new("/dev"),
            Path::new("/proc"),
            Path::new("/sys"),
            Path::new("/tmp"),
            Path::new("/var/tmp"),
            Path::new(crate::sandbox::UINPUT_DEV),
            Path::new("/run/dbus"),
            Path::new("/run/systemd"),
            rt_bus.as_path(),
            rt_sysd.as_path(),
            rt_real_bus.as_path(),
            rt_real_sysd.as_path(),
        ] {
            if check.starts_with(bad_pref) || bad_pref.starts_with(check) {
                return false;
            }
        }
    }
    true
}

fn pad_bustype(pad: &PadInfo) -> Option<String> {
    let bn = Path::new(&pad.event).file_name()?.to_str()?;
    let p = PathBuf::from("/sys/class/input").join(bn).join("device/id/bustype");
    let bt = read_trimmed_lower(&p);
    (!bt.is_empty()).then_some(bt)
}

fn pad_is_bluetooth(pad: &PadInfo) -> bool {
    if let Some(bt) = pad_bustype(pad)
        && bt == "0005"
    {
        return true;
    }
    pad.phys.starts_with("bth") || pad.phys.contains("bluetooth")
}

fn apply_sony_proton_profile(
    inst: &Map<String, Value>,
    selected_pad: Option<&PadInfo>,
    env: &mut HashMap<String, String>,
) {
    if inst_bool(inst, "sony_xinput", true) {
        env.insert("PROTON_SONY_HIDRAW_XINPUT".into(), "1".into());
    }
    let is_sony = selected_pad.is_some_and(|p| p.vid.eq_ignore_ascii_case("054c"));
    let want_win_names = inst
        .get("sony_windows_device_names")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            is_sony
                && selected_pad.is_some_and(|p| p.direct_hidraw && !pad_is_bluetooth(p))
        });
    if want_win_names {
        env.insert("PROTON_SONY_WINDOWS_DEVICE_NAMES".into(), "1".into());
    }
    if inst_bool(inst, "sony_bt_steady_reports", false) {
        env.insert("PROTON_SONY_BT_STEADY_REPORTS".into(), "1".into());
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct GamescopeCaps {
    has_evdev: bool,
    has_backend_wayland: bool,
    has_borderless: bool,
}

fn probe_gamescope_caps(gs_bin: &str) -> GamescopeCaps {
    run_with_timeout(Command::new(gs_bin).arg("--help"), Duration::from_secs(2))
        .map(|o| {
            let txt = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            GamescopeCaps {
                has_evdev: txt.contains("--evdev"),
                has_backend_wayland: txt.contains("--backend") && txt.contains("wayland"),
                has_borderless: txt.contains("--borderless"),
            }
        })
        .unwrap_or_default()
}

fn resolve_gamescope_wsi(
    inst: &Map<String, Value>,
    env_user_map: &Map<String, Value>,
) -> &'static str {
    if let Some(v) = env_user_map.get("ENABLE_GAMESCOPE_WSI") {
        let s = json_val_to_str(v);
        return if s == "1" || s.eq_ignore_ascii_case("true") {
            "1"
        } else {
            "0"
        };
    }
    // Enable VK_EXT_present_timing / WSI pacing on explicit fixed-FPS profiles.
    if inst_bool(inst, "gamescope_wsi", false) {
        "1"
    } else {
        "0"
    }
}

fn resolve_gamescope_backend_arg(
    inst: &Map<String, Value>,
    env: &HashMap<String, String>,
    caps: GamescopeCaps,
) -> Option<String> {
    let explicit = inst_str(inst, "gamescope_backend").trim().to_ascii_lowercase();
    if matches!(explicit.as_str(), "wayland" | "sdl" | "drm" | "headless") {
        return Some(explicit);
    }
    let has_wayland = env
        .get("WAYLAND_DISPLAY")
        .is_some_and(|w| !w.trim().is_empty());
    if has_wayland && caps.has_backend_wayland {
        Some("wayland".to_owned())
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct BwrapCapabilities {
    version: Option<(u32, u32, u32)>,
    is_setuid: bool,
    supports_sync_fd: bool,
    supports_overlay_src: bool,
}

fn probe_bwrap_capabilities(bwrap_bin: &str) -> BwrapCapabilities {
    let resolved = Path::new(bwrap_bin);
    let bin_path = if resolved.is_absolute() {
        Some(resolved.to_path_buf())
    } else {
        which(bwrap_bin)
    };
    let is_setuid = bin_path
        .as_deref()
        .and_then(|p| fs::metadata(p).ok())
        .is_some_and(|m| (m.mode() & 0o4000) != 0);
    let version = run_with_timeout(Command::new(bwrap_bin).arg("--version"), Duration::from_secs(2))
        .and_then(|o| {
            let txt = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            crate::run::doctor::parse_semver_triplet(&txt)
        });
    BwrapCapabilities {
        version,
        is_setuid,
        supports_sync_fd: version.is_some_and(|v| v >= (0, 13, 1)),
        supports_overlay_src: !is_setuid && version.is_some_and(|v| v >= (0, 11, 0)),
    }
}

fn mountinfo_has_nested_submount(target: &Path, mountinfo: &str) -> bool {
    let canon = realpath_lenient(target);
    let mut best_match_len = 0usize;
    let mut mounts: Vec<PathBuf> = Vec::new();
    for line in mountinfo.lines() {
        let mut fields = line.split_whitespace();
        let Some(mp_raw) = fields.nth(4) else {
            continue;
        };
        let mp = mp_raw.replace("\\040", " ").replace("\\011", "\t");
        let mp_path = PathBuf::from(mp);
        if canon.starts_with(&mp_path) {
            best_match_len = best_match_len.max(mp_path.as_os_str().len());
        }
        mounts.push(mp_path);
    }
    mounts.into_iter().any(|mp| {
        mp != canon
            && mp.starts_with(&canon)
            && mp.as_os_str().len() > best_match_len
    })
}

fn can_use_bwrap_native_overlay(caps: BwrapCapabilities, lowers: &[PathBuf]) -> bool {
    if !caps.supports_overlay_src || lowers.is_empty() {
        return false;
    }
    if !crate::run::doctor::probe_tmpfs_userxattr() {
        return false;
    }
    let Ok(mountinfo) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    !lowers
        .iter()
        .any(|lower| mountinfo_has_nested_submount(lower, &mountinfo))
}

fn ensure_non_empty_bwrap_args(args: &[String]) -> Result<(), String> {
    if let Some((idx, _)) = args.iter().enumerate().find(|(_, a)| a.is_empty()) {
        return Err(format!(
            "Refusing empty bubblewrap argument at index {idx} (rejected by bwrap >= 0.13.0)"
        ));
    }
    Ok(())
}

fn parse_bwrap_to_native_config(
    slot: u32,
    bwrap_args: &[String],
    inner_cmd: &[String],
    env: &HashMap<String, String>,
    sdir: &Path,
) -> Option<crate::ns::inner::InnerLaunchConfig> {
    use crate::ns::proto::{MountOverlayType, MountSpec};
    use std::collections::BTreeMap;

    let mut rt_dir = runtime_root();
    let mut isolate_tmp = false;
    let mut isolate_dev = false;
    let mut isolate_runtime_dir = false;
    let mut runtime_dir_bind: Option<PathBuf> = None;
    let mut x11_socket = None;
    let mut allowed_runtime_sockets = Vec::new();
    let mut allowed_runtime_ro_binds = Vec::new();
    let mut masked_null_paths = Vec::new();
    let mut allowed_input_nodes = Vec::new();
    let mut allowed_hidraw_nodes = Vec::new();
    let mut input_whitelist = false;
    let mut extra_mounts = Vec::new();
    let mut pending_ovl_lowers: Vec<PathBuf> = Vec::new();
    let mut cwd = None;
    let mut i = 1usize; // skip argv[0] ("bwrap")
    while i < bwrap_args.len() {
        let arg = bwrap_args[i].as_str();
        match arg {
            "--die-with-parent" | "--unshare-ipc" => {
                i += 1;
            }
            "--dev-bind" => {
                let src = bwrap_args.get(i + 1)?.as_str();
                let dst = bwrap_args.get(i + 2)?.as_str();
                i += 3;
                if src == "/" && dst == "/" {
                    continue;
                }
                if dst.starts_with("/dev/input/event") || dst.starts_with("/dev/input/js") {
                    allowed_input_nodes.push(PathBuf::from(dst));
                } else if dst.starts_with("/dev/hidraw") {
                    allowed_hidraw_nodes.push(PathBuf::from(dst));
                } else {
                    extra_mounts.push(MountSpec::DevBind {
                        src: PathBuf::from(src),
                        dst: PathBuf::from(dst),
                    });
                }
            }
            "--bind" => {
                let src = bwrap_args.get(i + 1)?.as_str();
                let dst = bwrap_args.get(i + 2)?.as_str();
                i += 3;
                let rt_path = rt_dir.clone();
                let is_rt_root = src != dst
                    && (Path::new(dst) == rt_path
                        || dst
                            .strip_prefix("/run/user/")
                            .is_some_and(|rest| !rest.is_empty() && !rest.contains('/')));
                if src == "/dev/null" {
                    masked_null_paths.push(PathBuf::from(dst));
                } else if is_rt_root {
                    rt_dir = PathBuf::from(dst);
                    isolate_runtime_dir = true;
                    runtime_dir_bind = Some(PathBuf::from(src));
                } else if src == dst && Path::new(dst).starts_with(&rt_path) {
                    allowed_runtime_sockets.push(PathBuf::from(dst));
                } else {
                    extra_mounts.push(MountSpec::Bind {
                        src: PathBuf::from(src),
                        dst: PathBuf::from(dst),
                        read_only: false,
                    });
                }
            }
            "--ro-bind" => {
                let src = bwrap_args.get(i + 1)?.as_str();
                let dst = bwrap_args.get(i + 2)?.as_str();
                i += 3;
                if src == "/dev/null" {
                    masked_null_paths.push(PathBuf::from(dst));
                } else if dst.starts_with("/tmp/.X11-unix/X") {
                    x11_socket = Some(PathBuf::from(dst));
                } else if src == dst && dst.starts_with(rt_dir.to_string_lossy().as_ref()) {
                    allowed_runtime_ro_binds.push(PathBuf::from(dst));
                } else {
                    extra_mounts.push(MountSpec::Bind {
                        src: PathBuf::from(src),
                        dst: PathBuf::from(dst),
                        read_only: true,
                    });
                }
            }
            "--tmpfs" => {
                let dst = bwrap_args.get(i + 1)?.as_str();
                i += 2;
                if dst == "/tmp" {
                    isolate_tmp = true;
                } else if dst == "/dev/input" {
                    input_whitelist = true;
                } else if Path::new(dst) == rt_dir || dst.starts_with("/run/user/") {
                    rt_dir = PathBuf::from(dst);
                    isolate_runtime_dir = true;
                } else {
                    extra_mounts.push(MountSpec::Tmpfs {
                        dst: PathBuf::from(dst),
                        mode: 0o755,
                    });
                }
            }
            "--dir" => {
                let dst = bwrap_args.get(i + 1)?.as_str();
                i += 2;
                extra_mounts.push(MountSpec::Dir {
                    dst: PathBuf::from(dst),
                    mode: 0o755,
                });
            }
            "--dev" => {
                let dst = bwrap_args.get(i + 1)?.as_str();
                if dst == "/dev" {
                    isolate_dev = true;
                }
                i += 2;
            }
            "--chdir" => {
                let dir = bwrap_args.get(i + 1)?;
                cwd = Some(PathBuf::from(dir));
                i += 2;
            }
            "--overlay-src" => {
                let src = bwrap_args.get(i + 1)?;
                pending_ovl_lowers.push(PathBuf::from(src));
                i += 2;
            }
            "--overlay" => {
                let rw = bwrap_args.get(i + 1)?;
                let _wk = bwrap_args.get(i + 2)?;
                let dst = bwrap_args.get(i + 3)?;
                extra_mounts.push(MountSpec::Overlay {
                    lowers: std::mem::take(&mut pending_ovl_lowers),
                    overlay_type: MountOverlayType::Host(PathBuf::from(rw)),
                    dst: PathBuf::from(dst),
                });
                i += 4;
            }
            "--tmp-overlay" => {
                let dst = bwrap_args.get(i + 1)?;
                extra_mounts.push(MountSpec::Overlay {
                    lowers: std::mem::take(&mut pending_ovl_lowers),
                    overlay_type: MountOverlayType::Temp,
                    dst: PathBuf::from(dst),
                });
                i += 2;
            }
            "--sync-fd" | "--info-fd" => {
                i += 2;
            }
            _ => return None,
        }
    }

    // Only mask system/session D-Bus & systemd sockets when isolate_dbus / runtime_dir isolation is enabled.
    let unset_env = if isolate_runtime_dir {
        for required_mask in [
            PathBuf::from(crate::sandbox::SYSTEM_DBUS_SOCKET),
            PathBuf::from(crate::sandbox::SYSTEMD_PRIVATE_SOCKET),
            rt_dir.join("bus"),
            rt_dir.join("systemd/private"),
        ] {
            if !masked_null_paths.contains(&required_mask) {
                masked_null_paths.push(required_mask);
            }
        }
        vec![
            "DBUS_SESSION_BUS_ADDRESS".into(),
            "DBUS_SESSION_BUS_PID".into(),
            "SYSTEMD_EXEC_PID".into(),
            "INVOCATION_ID".into(),
            "MANAGERPID".into(),
        ]
    } else {
        Vec::new()
    };

    let slot_u8 = u8::try_from(slot).ok().filter(|&s| (1..=16).contains(&s))?;
    let mut btree_env = BTreeMap::new();
    for (k, v) in env {
        btree_env.insert(k.clone(), v.clone());
    }
    Some(crate::ns::inner::InnerLaunchConfig {
        slot_id: slot_u8,
        runtime_dir: rt_dir,
        stage_root: sdir.join("ns-stage"),
        stage_dir: None,
        unshare_ipc: bwrap_args.iter().any(|a| a == "--unshare-ipc"),
        isolate_dev,
        isolate_tmp,
        isolate_runtime_dir,
        runtime_dir_bind,
        x11_socket,
        allowed_runtime_sockets,
        allowed_runtime_ro_binds,
        masked_null_paths,
        allowed_input_nodes,
        allowed_hidraw_nodes,
        input_whitelist,
        extra_mounts,
        argv: inner_cmd.to_vec(),
        cwd,
        env: btree_env,
        unset_env,
    })
}

fn wrap_cmd_with_ld_preload(
    env_bin: &str,
    ld_preload_val: &str,
    inner_cmd: Vec<String>,
) -> Vec<String> {
    // `--` must precede `NAME=VALUE` operands for POSIX/GNU `env`; putting `--` after
    // `LD_PRELOAD=...` causes `env` to treat `--` as the executable name.
    let mut wrapped = vec![
        env_bin.to_string(),
        "--".into(),
        format!("LD_PRELOAD={ld_preload_val}"),
    ];
    wrapped.extend(inner_cmd);
    wrapped
}

fn run_inner(slot: u32, cmd_in: &[String], inst: &Map<String, Value>) -> i32 {
    let sdir = split_run_dir();
    let env_user_map: Map<String, Value> = inst
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let gslug = std::env::var("SPLIT_GAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            env_user_map
                .get("SPLIT_GAME")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        });
    if !gslug.is_empty() && !valid_slug(&gslug) {
        eprintln!("[split-wrap] ERROR: Invalid SPLIT_GAME slug: {gslug}");
        return 1;
    }
    let use_gs = inst_bool(inst, "use_gamescope", true);
    let gs_pid = if use_gs { find_gamescope_pid() } else { 0 };
    if gs_pid > 1 && !gslug.is_empty() {
        let _ = ensure_dir_0700(&sdir);
        let _ = write_atomic(
            &sdir.join(format!("gspid-{gslug}-{slot}")),
            gs_pid.to_string().as_bytes(),
            0o600,
        );
    }

    let allow_steam = inst_bool(inst, "allow_steam_input", false);
    let pads = get_pads(allow_steam, true);
    let pad_idx = select_pad_idx(&pads, inst, slot);

    // Pure HashMap env construction avoids unsafe set_var/remove_var under Rust Edition 2024.
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.entry("SDL_JOYSTICK_HIDAPI".into())
        .or_insert_with(|| "0".into());
    env.entry("SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS".into())
        .or_insert_with(|| "0".into());
    env.entry("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS".into())
        .or_insert_with(|| "1".into());
    env.entry("SDL_GAMECONTROLLER_ALLOW_BACKGROUND_EVENTS".into())
        .or_insert_with(|| "1".into());

    let native = inst_bool(inst, "native", false);
    if !native {
        match inst.get("hidraw") {
            Some(Value::Bool(false)) => {
                env.insert("PROTON_ENABLE_HIDRAW".into(), "0".into());
            }
            hr => {
                let want_hr = matches!(hr, Some(Value::Bool(true)));
                if pad_idx >= 0
                    && (pad_idx as usize) < pads.len()
                    && (want_hr || pads[pad_idx as usize].direct_hidraw)
                {
                    let pd = &pads[pad_idx as usize];
                    let valid_hex4 = |s: &str| {
                        s.len() == 4
                            && s.bytes()
                                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                    };
                    if valid_hex4(&pd.vid) && valid_hex4(&pd.pid) {
                        env.insert(
                            "PROTON_ENABLE_HIDRAW".into(),
                            format!(
                                "0x{}/0x{}",
                                pd.vid.to_ascii_uppercase(),
                                pd.pid.to_ascii_uppercase()
                            ),
                        );
                    } else {
                        env.insert("PROTON_ENABLE_HIDRAW".into(), "1".into());
                    }
                }
            }
        }
        env.insert("WINE_AUDIO_BACKGROUND".into(), "1".into());
        let selected_pad = if pad_idx >= 0 {
            pads.get(pad_idx as usize)
        } else {
            None
        };
        apply_sony_proton_profile(inst, selected_pad, &mut env);
    }

    for (k, v) in &env_user_map {
        env.insert(k.clone(), json_val_to_str(v));
    }
    if inst_bool(inst, "vkbasalt", true) {
        env.insert("ENABLE_VKBASALT".into(), "1".into());
    } else {
        env.remove("ENABLE_VKBASALT");
    }
    if let Some(v) = env_user_map.get("ENABLE_VKBASALT") {
        env.insert("ENABLE_VKBASALT".into(), json_val_to_str(v));
    }
    let mut mh_config_path: Option<PathBuf> = None;
    let user_overrides_mh = env_user_map.contains_key("MANGOHUD_CONFIG")
        || env_user_map.contains_key("MANGOHUD_CONFIGFILE");
    if user_overrides_mh {
        for k in ["MANGOHUD", "MANGOHUD_CONFIG", "MANGOHUD_CONFIGFILE"] {
            if let Some(v) = env_user_map.get(k) {
                env.insert(k.into(), json_val_to_str(v));
            }
        }
        if let Some(cf) = env.get("MANGOHUD_CONFIGFILE").cloned() {
            let p = PathBuf::from(&cf);
            let is_safe = p.is_absolute()
                && !cf.contains('\0')
                && !cf.contains('\n')
                && !p.components().any(|c| matches!(c, std::path::Component::ParentDir))
                && fs::symlink_metadata(&p)
                    .map(|m| m.is_file() && !m.file_type().is_symlink())
                    .unwrap_or(false)
                && (p.starts_with(&sdir) || is_safe_runtime_bind(&runtime_root(), &p));
            if is_safe {
                mh_config_path = Some(p);
            } else {
                eprintln!("[split-wrap] WARN: ignoring unsafe MANGOHUD_CONFIGFILE: {cf}");
                env.remove("MANGOHUD_CONFIGFILE");
            }
        }
    } else {
        let fps_limit = inst_i64(inst, "fps_limit", 0);
        let mh_af = inst_i64(inst, "mangohud_af", 16);
        let mh_cfg = crate::mangohud::MangoHudConfig {
            fps_limit: u32::try_from(fps_limit).ok().filter(|&v| v > 0),
            anisotropic_filtering: u8::try_from(mh_af).ok().filter(|&v| v > 0),
            no_display: true,
            extra_options: Vec::new(),
        };
        let mh_lbl = if valid_slug(&gslug) {
            gslug.as_str()
        } else {
            "app"
        };
        let mh_base = sdir.join(format!("mh-{mh_lbl}-{slot}"));
        if let Err(e) = ensure_dir_0700(&sdir) {
            eprintln!("[split-wrap] ERROR: unsafe runtime dir {}: {e}", sdir.display());
            return 1;
        }
        match crate::mangohud::write_config(&mh_base, &mh_cfg) {
            Ok(plan) => {
                plan.apply_to_env(&mut env);
                if let Some(ref cfg_path) = plan.config_path {
                    append_pv_ro_path(&mut env, cfg_path);
                }
                mh_config_path = plan.config_path;
            }
            Err(e) => {
                eprintln!("[split-wrap] WARN: MangoHud config skipped: {e}");
                env.remove("MANGOHUD");
                env.remove("MANGOHUD_CONFIG");
                env.remove("MANGOHUD_CONFIGFILE");
            }
        }
        if let Some(v) = env_user_map.get("MANGOHUD") {
            env.insert("MANGOHUD".into(), json_val_to_str(v));
        }
    }

    let exp_wl = inst_bool(inst, "expose_wayland", false);
    if use_gs {
        let wsi_val = resolve_gamescope_wsi(inst, &env_user_map);
        env.insert("ENABLE_GAMESCOPE_WSI".into(), wsi_val.into());
        if !exp_wl {
            if !env_user_map.contains_key("WAYLAND_DISPLAY") {
                env.remove("WAYLAND_DISPLAY");
            }
            if !env_user_map.contains_key("SDL_VIDEODRIVER") {
                env.insert("SDL_VIDEODRIVER".into(), "x11".into());
            }
            if !env_user_map.contains_key("XDG_SESSION_TYPE") {
                env.insert("XDG_SESSION_TYPE".into(), "x11".into());
            }
        }
    }

    let mut bwrap_args: Vec<String> = vec![
        "bwrap".into(),
        "--die-with-parent".into(),
        "--dev-bind".into(),
        "/".into(),
        "/".into(),
    ];
    if inst_bool(inst, "unshare_ipc", false)
        || env.get("SPLIT_UNSHARE_IPC").map(String::as_str) == Some("1")
    {
        bwrap_args.push("--unshare-ipc".into());
    }

    if inst_bool(inst, "isolate_tmp", false) {
        bwrap_args.extend(["--tmpfs".into(), "/tmp".into()]);
        let disp = env.get("DISPLAY").cloned().unwrap_or_default();
        if let Some(rest) = disp.strip_prefix(':') {
            let dnum = rest.split('.').next().unwrap_or("");
            if is_valid_display_num(dnum) {
                let xsock = format!("/tmp/.X11-unix/X{dnum}");
                if Path::new(&xsock).exists() {
                    bwrap_args.extend([
                        "--dir".into(),
                        "/tmp/.X11-unix".into(),
                        "--ro-bind".into(),
                        xsock.clone(),
                        xsock,
                    ]);
                }
            }
        }
        let xauth = env.get("XAUTHORITY").cloned().unwrap_or_default();
        if is_safe_tmp_subpath(&xauth) && Path::new(&xauth).exists() {
            bwrap_args.extend(["--ro-bind".into(), xauth.clone(), xauth]);
        }
    }

    if inst_bool(inst, "isolate_dbus", false) {
        let real_rt = runtime_root();
        let g_lbl = if valid_slug(&gslug) {
            gslug.as_str()
        } else {
            "app"
        };
        let _ = ensure_dir_0700(&sdir);
        let slot_rt = sdir.join(format!("rt-{g_lbl}-{slot}"));
        if fs::symlink_metadata(&slot_rt)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            let _ = fs::remove_file(&slot_rt);
        }
        if let Err(e) = fs::create_dir_all(&slot_rt) {
            eprintln!("[split-wrap] ERROR: Failed to create slot_rt: {e}");
            return 1;
        }
        match fs::symlink_metadata(&slot_rt) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() && m.uid() == getuid().as_raw() => {
                let _ = fs::set_permissions(&slot_rt, fs::Permissions::from_mode(0o700));
            }
            _ => {
                eprintln!(
                    "[split-wrap] Security: {} is not owned by current user",
                    slot_rt.display()
                );
                return 1;
            }
        }
        let slot_rt_s = slot_rt.to_string_lossy().into_owned();
        let real_rt_s = real_rt.to_string_lossy().into_owned();
        bwrap_args.extend(["--bind".into(), slot_rt_s, real_rt_s.clone()]);
        env.insert("XDG_RUNTIME_DIR".into(), real_rt_s.clone());
        let pw_sock = real_rt.join("pipewire-0");
        if pw_sock.exists() {
            let pws = pw_sock.to_string_lossy().into_owned();
            bwrap_args.extend(["--bind".into(), pws.clone(), pws]);
        }
        let pulse_nat = real_rt.join("pulse/native");
        if pulse_nat.exists() {
            let _ = ensure_dir_0700(&slot_rt.join("pulse"));
            let pns = pulse_nat.to_string_lossy().into_owned();
            bwrap_args.extend(["--bind".into(), pns.clone(), pns]);
        }
        let xauth_rt = env.get("XAUTHORITY").cloned().unwrap_or_default();
        if !xauth_rt.is_empty() {
            let xap = Path::new(&xauth_rt);
            if is_safe_runtime_bind(&real_rt, xap)
                && let Ok(rel) = xap.strip_prefix(&real_rt)
                && xap.exists()
            {
                if let Some(par) = slot_rt.join(rel).parent() {
                    let _ = ensure_dir_0700(par);
                }
                bwrap_args.extend(["--ro-bind".into(), xauth_rt.clone(), xauth_rt]);
            }
        }
        if let Some(ref mhp) = mh_config_path
            && mhp.exists()
        {
            if let Ok(rel) = mhp.strip_prefix(&real_rt)
                && let Some(par) = slot_rt.join(rel).parent()
            {
                let _ = ensure_dir_0700(par);
            }
            let mh_s = mhp.to_string_lossy().into_owned();
            bwrap_args.extend(["--ro-bind".into(), mh_s.clone(), mh_s]);
        }
        if exp_wl || !use_gs {
            let wdisp = env.get("WAYLAND_DISPLAY").cloned().unwrap_or_default();
            if !wdisp.is_empty() {
                let wsock = if Path::new(&wdisp).is_absolute() {
                    PathBuf::from(&wdisp)
                } else {
                    real_rt.join(&wdisp)
                };
                if is_safe_runtime_bind(&real_rt, &wsock) && wsock.exists() {
                    let ws = wsock.to_string_lossy().into_owned();
                    bwrap_args.extend(["--bind".into(), ws.clone(), ws]);
                }
            }
        }
        for sys_sock in [
            crate::sandbox::SYSTEM_DBUS_SOCKET,
            crate::sandbox::SYSTEMD_PRIVATE_SOCKET,
        ] {
            if Path::new(sys_sock).exists() {
                bwrap_args.extend(["--ro-bind".into(), "/dev/null".into(), sys_sock.into()]);
            }
        }
    }

    if let Some(ref mhp) = mh_config_path
        && mhp.exists()
        && inst_bool(inst, "isolate_tmp", false)
        && !inst_bool(inst, "isolate_dbus", false)
        && mhp.starts_with("/tmp/")
    {
        let mh_s = mhp.to_string_lossy().into_owned();
        bwrap_args.extend(["--ro-bind".into(), mh_s.clone(), mh_s]);
    }

    let mut keep_devs: HashSet<String> = HashSet::new();
    let mut keep_hidraws: HashSet<String> = HashSet::new();
    let mut mask_devs: HashSet<String> = HashSet::new();
    if !pads.is_empty() {
        if pad_idx >= 0 && (pad_idx as usize) < pads.len() {
            let keep = &pads[pad_idx as usize];
            eprintln!(
                "[split-wrap] Player {slot} -> {} / {:?} ({})",
                keep.event, keep.js, keep.name
            );
            keep_devs.insert(keep.event.clone());
            keep_devs.extend(keep.js.iter().cloned());
            keep_hidraws.extend(keep.hidraws.iter().cloned());
        } else {
            eprintln!("[split-wrap] Player {slot} -> all controllers hidden");
        }
        for (i, pd) in pads.iter().enumerate() {
            if i as isize == pad_idx {
                continue;
            }
            mask_devs.insert(pd.event.clone());
            mask_devs.extend(pd.js.iter().cloned());
            mask_devs.extend(pd.hidraws.iter().cloned());
        }
    }
    if !allow_steam {
        mask_devs.extend(get_steam_virtual_devs());
    }
    let iso_dev = inst_bool(inst, "isolate_dev", false)
        || env.get("SPLIT_ISOLATE_DEV").map(String::as_str) == Some("1");
    if iso_dev {
        bwrap_args.extend(["--dev".into(), "/dev".into()]);
        for dev_n in [
            "/dev/dri",
            "/dev/shm",
            "/dev/ntsync",
            "/dev/udmabuf",
            "/dev/kfd",
            "/dev/fuse",
            "/dev/snd",
        ] {
            if Path::new(dev_n).exists() {
                bwrap_args.extend(["--dev-bind".into(), dev_n.into(), dev_n.into()]);
            }
        }
        let mut kept: Vec<String> = keep_devs.union(&keep_hidraws).cloned().collect();
        kept.sort();
        for d in kept {
            if Path::new(&d).exists() {
                bwrap_args.extend(["--dev-bind".into(), d.clone(), d]);
            }
        }
    } else if inst_bool(inst, "input_whitelist", false)
        || env.get("SPLIT_INPUT_WHITELIST").map(String::as_str) == Some("1")
    {
        let wl_nodes: Vec<PathBuf> = keep_devs
            .iter()
            .filter(|d| d.starts_with("/dev/input/event") || d.starts_with("/dev/input/js"))
            .filter(|d| Path::new(d).exists())
            .map(PathBuf::from)
            .collect();
        match crate::virtual_pad::build_input_whitelist_args(&wl_nodes) {
            Ok(wl_args) => bwrap_args.extend(wl_args),
            Err(e) => eprintln!("  [split-wrap] WARN: input_whitelist skipped: {e}"),
        }
        // Still mask non-/dev/input devices (such as other players' /dev/hidraw*)
        let mut masked: Vec<String> = mask_devs
            .into_iter()
            .filter(|d| !d.starts_with("/dev/input/"))
            .filter(|d| !keep_devs.contains(d) && !keep_hidraws.contains(d))
            .collect();
        masked.sort();
        for d in masked {
            if Path::new(&d).exists() {
                bwrap_args.extend(["--bind".into(), "/dev/null".into(), d]);
            }
        }
    } else {
        let mut masked: Vec<String> = mask_devs
            .into_iter()
            .filter(|d| !keep_devs.contains(d) && !keep_hidraws.contains(d))
            .collect();
        masked.sort();
        for d in masked {
            if Path::new(&d).exists() {
                bwrap_args.extend(["--bind".into(), "/dev/null".into(), d]);
            }
        }
    }
    if !iso_dev && Path::new(crate::sandbox::UINPUT_DEV).exists() {
        bwrap_args.extend([
            "--ro-bind".into(),
            "/dev/null".into(),
            crate::sandbox::UINPUT_DEV.into(),
        ]);
    }

    let mut inner_cmd = cmd_in.to_vec();
    if native {
        if use_gs && !exp_wl {
            for (vk, vv) in [
                ("GDK_BACKEND", "x11"),
                ("QT_QPA_PLATFORM", "xcb"),
                ("WINIT_UNIX_BACKEND", "x11"),
                ("EGL_PLATFORM", "x11"),
            ] {
                if !env_user_map.contains_key(vk) {
                    env.entry(vk.into()).or_insert_with(|| vv.into());
                }
            }
        }
        let real_home = home_dir();
        let real_home_s = real_home.to_string_lossy().into_owned();
        let linux_home = inst_str(inst, "linux_home");
        let lh_path = Path::new(&linux_home);
        if !linux_home.is_empty() && lh_path.is_dir() {
            env.insert("HOME".into(), real_home_s.clone());
            for (xk, xs) in [
                ("XDG_DATA_HOME", ".local/share"),
                ("XDG_CONFIG_HOME", ".config"),
                ("XDG_CACHE_HOME", ".cache"),
                ("XDG_STATE_HOME", ".local/state"),
            ] {
                if !env_user_map.contains_key(xk) {
                    env.insert(xk.into(), real_home.join(xs).to_string_lossy().into_owned());
                }
            }
            bwrap_args.extend(["--bind".into(), linux_home.clone(), real_home_s.clone()]);
            for rel_ro in [
                ".config/vkBasalt",
                ".config/MangoHud",
                ".config/fontconfig",
                ".local/share/fonts",
            ] {
                let src_ro = real_home.join(rel_ro);
                let dst_ro = lh_path.join(rel_ro);
                let dst_empty_or_missing = !dst_ro.exists()
                    || (dst_ro.is_dir()
                        && fs::read_dir(&dst_ro)
                            .map(|mut d| d.next().is_none())
                            .unwrap_or(false));
                if src_ro.exists() && dst_empty_or_missing {
                    let s = src_ro.to_string_lossy().into_owned();
                    bwrap_args.extend(["--ro-bind".into(), s.clone(), s]);
                }
            }
            for (bkey, bflag) in [
                ("mount_dir", "--bind"),
                ("gse_dir", "--bind"),
                ("gse_app", "--ro-bind"),
            ] {
                let bp = inst_str(inst, bkey);
                let bpp = Path::new(&bp);
                if !bp.is_empty()
                    && bpp.is_dir()
                    && realpath_lenient(bpp).starts_with(realpath_lenient(&real_home))
                {
                    bwrap_args.extend([bflag.into(), bp.clone(), bp]);
                }
            }
        }
        let real_rt_bind = runtime_root();
        let is_valid_host_bind = |raw: &str| -> bool {
            is_safe_host_bind_path(raw, &real_rt_bind) && Path::new(raw).exists()
        };
        for bp in inst_str_list(inst, "host_ro_binds") {
            if is_valid_host_bind(&bp) {
                bwrap_args.extend(["--ro-bind".into(), bp.clone(), bp]);
            } else if !bp.is_empty() {
                eprintln!("[split-wrap] WARN: unsafe or missing host_ro_bind skipped: {bp}");
            }
        }
        for bp in inst_str_list(inst, "host_binds") {
            if is_valid_host_bind(&bp) {
                bwrap_args.extend(["--bind".into(), bp.clone(), bp]);
            } else if !bp.is_empty() {
                eprintln!("[split-wrap] WARN: unsafe or missing host_bind skipped: {bp}");
            }
        }
        if inst_str(inst, "goldberg_mode") == "steamclient" {
            let gb_root = resolve_goldberg_root();
            let gb_cfg = inst_str(inst, "goldberg_linux_dir");
            let mut gb_ld = if !gb_cfg.is_empty() {
                PathBuf::from(gb_cfg)
            } else {
                gb_root.join("releaselinux/regular")
            };
            if !gb_ld.is_dir() {
                gb_ld = gb_root.join("releaselinux/regular");
            }
            if gb_ld.is_dir() && !linux_home.is_empty() && lh_path.is_dir() {
                for dsub in ["sdk32", "sdk64"] {
                    let _ = fs::create_dir_all(lh_path.join(".steam").join(dsub));
                }
                let _ = write_atomic(
                    &lh_path.join(".steam/steam.pid"),
                    format!("{}\n", std::process::id()).as_bytes(),
                    0o600,
                );
            }
            if gb_ld.is_dir() {
                for (arch_s, sdk_s) in [("x86", "sdk32"), ("x64", "sdk64")] {
                    let sc_src = gb_ld.join(arch_s).join("steamclient.so");
                    if sc_src.is_file() {
                        bwrap_args.extend([
                            "--ro-bind".into(),
                            sc_src.to_string_lossy().into_owned(),
                            real_home
                                .join(".steam")
                                .join(sdk_s)
                                .join("steamclient.so")
                                .to_string_lossy()
                                .into_owned(),
                        ]);
                    }
                }
                let cmd0_dir = inner_cmd
                    .first()
                    .and_then(|c| Path::new(c).parent())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut ld_parts = Vec::new();
                for lp in [
                    inst_str(inst, "steamclient_ld_dir"),
                    cmd0_dir,
                    inst_str(inst, "cwd"),
                ] {
                    if !lp.is_empty() && Path::new(&lp).is_dir() && !ld_parts.contains(&lp) {
                        ld_parts.push(lp);
                    }
                }
                if let Some(cur_ld) = env.get("LD_LIBRARY_PATH").filter(|s| !s.is_empty()) {
                    ld_parts.push(cur_ld.clone());
                }
                if !ld_parts.is_empty() {
                    env.insert("LD_LIBRARY_PATH".into(), ld_parts.join(":"));
                }
            }
        }
        if inner_cmd
            .first()
            .is_some_and(|c| c.to_ascii_lowercase().ends_with(".appimage"))
        {
            if !env_user_map.contains_key("APPIMAGE_EXTRACT_AND_RUN") {
                env.entry("APPIMAGE_EXTRACT_AND_RUN".into())
                    .or_insert_with(|| "1".into());
            }
            if !env_user_map.contains_key("TMPDIR") && !inst_bool(inst, "isolate_tmp", false) {
                let _ = ensure_dir_0700(&sdir);
                let app_lbl = if valid_slug(&gslug) {
                    gslug.as_str()
                } else {
                    "app"
                };
                let slot_tmp = sdir.join(format!("tmp-{app_lbl}-{slot}"));
                let _ = ensure_dir_0700(&slot_tmp);
                env.insert("TMPDIR".into(), slot_tmp.to_string_lossy().into_owned());
            }
        }
        let mut cwd_p = inst_str(inst, "cwd");
        if !cwd_p.is_empty() && Path::new(&cwd_p).is_dir() {
            if !linux_home.is_empty() && lh_path.is_dir() {
                let lh_abs = realpath_lenient(lh_path);
                let cw_abs = realpath_lenient(Path::new(&cwd_p));
                if cw_abs == lh_abs {
                    cwd_p = real_home_s;
                } else if let Ok(rel) = cw_abs.strip_prefix(&lh_abs) {
                    cwd_p = real_home.join(rel).to_string_lossy().into_owned();
                }
            }
            bwrap_args.extend(["--chdir".into(), cwd_p]);
        }
    } else {
        let pfx = {
            let s = inst_str(inst, "prefix");
            if !s.is_empty() {
                s
            } else {
                env.get("WINEPREFIX").cloned().unwrap_or_default()
            }
        };
        let windata = inst_str(inst, "windata");
        if !pfx.is_empty() && !windata.is_empty() && Path::new(&windata).is_dir() {
            let pfx_user = Path::new(&pfx).join("drive_c/users/steamuser");
            let is_sym = fs::symlink_metadata(&pfx_user)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false);
            if pfx_user.is_dir() && !is_sym {
                bwrap_args.extend([
                    "--bind".into(),
                    windata,
                    pfx_user.to_string_lossy().into_owned(),
                ]);
            } else {
                eprintln!(
                    "[split-wrap] WARN: {} is not a valid directory; windata not mounted.",
                    pfx_user.display()
                );
            }
        }
        if !pfx.is_empty() && inst_str(inst, "goldberg_mode") == "steamclient" {
            env.insert("PROTON_DISABLE_LSTEAMCLIENT".into(), "1".into());
            let mut kept = Vec::new();
            let cur_ov = env.get("WINEDLLOVERRIDES").cloned().unwrap_or_default();
            for it in cur_ov.split(';') {
                let it = it.trim();
                if it.is_empty() {
                    continue;
                }
                if let Some((kp, vp)) = it.split_once('=') {
                    let rem: Vec<&str> = kp
                        .split(',')
                        .map(str::trim)
                        .filter(|x| {
                            !x.is_empty()
                                && !matches!(
                                    x.to_ascii_lowercase().as_str(),
                                    "steamclient" | "steamclient64"
                                )
                        })
                        .collect();
                    if !rem.is_empty() {
                        kept.push(format!("{}={}", rem.join(","), vp.trim()));
                    }
                } else if !matches!(
                    it.to_ascii_lowercase().as_str(),
                    "steamclient" | "steamclient64"
                ) {
                    kept.push(it.to_string());
                }
            }
            kept.push("steamclient,steamclient64=n,b".into());
            env.insert("WINEDLLOVERRIDES".into(), kept.join(";"));

            let gb_root = resolve_goldberg_root();
            let gb_cfg = inst_str(inst, "goldberg_win_dir");
            let mut gb_win = if !gb_cfg.is_empty() {
                PathBuf::from(gb_cfg)
            } else {
                gb_root.join("steamclient_experimental")
            };
            if !gb_win.is_dir() {
                gb_win = gb_root.join("steamclient_experimental");
            }
            if gb_win.is_dir() {
                let dst = Path::new(&pfx).join("drive_c/Program Files (x86)/Steam");
                let _ = fs::create_dir_all(&dst);
                let cc_ini = inst_str(inst, "coldclient_ini");
                let gse_app = inst_str(inst, "gse_app");
                let gse_st = if !gse_app.is_empty() {
                    Some(Path::new(&gse_app).join("steam_settings"))
                } else {
                    None
                };
                if !cc_ini.is_empty() && Path::new(&cc_ini).is_file() {
                    let _ = ensure_dir_0700(&sdir);
                    let lbl = if valid_slug(&gslug) {
                        gslug.as_str()
                    } else {
                        "aaa"
                    };
                    let cc_stage = sdir.join(format!("cc-{lbl}-{slot}"));
                    remove_dir_force(&cc_stage);
                    if ensure_dir_0700(&cc_stage).is_err() {
                        eprintln!("[split-wrap] ERROR: Failed to create ColdClient staging dir.");
                        return 1;
                    }
                    let mut skip_fn: HashSet<&str> = [
                        "coldclientloader.ini",
                        "steamclient_loader_x64.ini",
                        "steamclient_loader_x32.ini",
                        "steamclient_loader_x86.ini",
                        "appcache",
                        "config",
                        "steamapps",
                    ]
                    .into_iter()
                    .collect();
                    let has_gse_st = gse_st.as_ref().is_some_and(|p| p.is_dir());
                    if has_gse_st {
                        skip_fn.insert("steam_settings");
                    }
                    if let Ok(rd) = fs::read_dir(&gb_win) {
                        for entry in rd.flatten() {
                            let fnm = entry.file_name().to_string_lossy().into_owned();
                            if skip_fn.contains(fnm.to_ascii_lowercase().as_str()) {
                                continue;
                            }
                            let sp = entry.path();
                            let dp = cc_stage.join(&fnm);
                            let is_dir = fs::symlink_metadata(&sp)
                                .map(|m| m.is_dir())
                                .unwrap_or(false);
                            if is_dir {
                                let _ = copy_dir_recursive_symlinks(&sp, &dp);
                            } else {
                                let _ = fs::copy(&sp, &dp);
                            }
                        }
                    }
                    for ini_nm in [
                        "ColdClientLoader.ini",
                        "steamclient_loader_x64.ini",
                        "steamclient_loader_x32.ini",
                        "steamclient_loader_x86.ini",
                    ] {
                        let _ = fs::copy(&cc_ini, cc_stage.join(ini_nm));
                    }
                    if has_gse_st && let Some(st_src) = gse_st {
                        let _ =
                            copy_dir_recursive_symlinks(&st_src, &cc_stage.join("steam_settings"));
                    }
                    bwrap_args.extend([
                        "--ro-bind".into(),
                        cc_stage.to_string_lossy().into_owned(),
                        dst.to_string_lossy().into_owned(),
                    ]);
                } else {
                    bwrap_args.extend([
                        "--ro-bind".into(),
                        gb_win.to_string_lossy().into_owned(),
                        dst.to_string_lossy().into_owned(),
                    ]);
                }
            }
        }
    }

    // Pop LD_PRELOAD BEFORE dbus-run-session so dbus-daemon never inherits game hooks.
    if let Some(ld_preload_val) = env.remove("LD_PRELOAD")
        && !ld_preload_val.is_empty()
    {
        let env_bin = which("env")
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/usr/bin/env".into());
        inner_cmd = wrap_cmd_with_ld_preload(&env_bin, &ld_preload_val, inner_cmd);
    }

    if inst_bool(inst, "isolate_dbus", false) {
        env.remove("DBUS_SESSION_BUS_ADDRESS");
        env.remove("DBUS_SESSION_BUS_PID");
        env.remove("SYSTEMD_EXEC_PID");
        env.remove("INVOCATION_ID");
        env.remove("MANAGERPID");
        if let Some(dbus_bin) = which("dbus-run-session") {
            let mut wrapped = vec![dbus_bin.to_string_lossy().into_owned(), "--".into()];
            wrapped.extend(inner_cmd);
            inner_cmd = wrapped;
        }
    }

    let backend_cfg = inst_str(inst, "sandbox_backend");
    let (req_backend, backend_warn) = crate::ns::BackendKind::from_env_and_cfg(
        if backend_cfg.is_empty() {
            None
        } else {
            Some(backend_cfg.as_str())
        },
    );
    if let Some(w) = backend_warn {
        eprintln!("[split-wrap] WARN: {w}");
    }
    let (resolved_backend, fallback_note) = crate::ns::resolve_backend(req_backend);
    if let Some(note) = fallback_note {
        eprintln!("[split-wrap] INFO: {note}");
    }
    let ovl_dest = inst_str(inst, "overlay_dest");
    let bwrap_caps = if resolved_backend == crate::ns::ResolvedBackendKind::Bwrap || !ovl_dest.is_empty() {
        probe_bwrap_capabilities("bwrap")
    } else {
        BwrapCapabilities::default()
    };
    if !ovl_dest.is_empty() {
        let lowers: Vec<PathBuf> = inst_str_list(inst, "overlay_lowers")
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        if resolved_backend == crate::ns::ResolvedBackendKind::Bwrap
            && can_use_bwrap_native_overlay(bwrap_caps, &lowers)
        {
            let ovl_up = inst_str(inst, "overlay_upper");
            let ovl_wk = inst_str(inst, "overlay_work");
            for l in &lowers {
                bwrap_args.extend(["--overlay-src".into(), l.to_string_lossy().into_owned()]);
            }
            if !ovl_up.is_empty() && !ovl_wk.is_empty() {
                bwrap_args.extend(["--overlay".into(), ovl_up, ovl_wk, ovl_dest]);
            } else {
                bwrap_args.extend(["--tmp-overlay".into(), ovl_dest]);
            }
        }
    }

    let nb = inst_str(inst, "net_backend").to_ascii_lowercase();
    let use_pasta = nb == "pasta" && which("pasta").is_some();
    let use_netns = inst_bool(inst, "netns", false);
    if resolved_backend == crate::ns::ResolvedBackendKind::Native
        && !use_pasta
        && !use_netns
        && let Some(native_cfg) = parse_bwrap_to_native_config(slot, &bwrap_args, &inner_cmd, &env, &sdir)
    {
        match crate::ns::outer::RemoteNamespace::spawn(&native_cfg) {
            Ok(mut ns) => {
                if !gslug.is_empty() {
                    let _ = ensure_dir_0700(&sdir);
                    let (dev, ino) = ns.userns_id();
                    let ns_meta = serde_json::json!({
                        "pid": ns.inner_pid(),
                        "helper_pid": ns.helper_pid(),
                        "userns_dev": dev,
                        "userns_ino": ino,
                    });
                    let _ = write_atomic(
                        &sdir.join(format!("userns-{gslug}-{slot}.json")),
                        ns_meta.to_string().as_bytes(),
                        0o600,
                    );
                }
                match ns.wait() {
                    Ok(code) => return code,
                    Err(e) => {
                        eprintln!("[split-wrap] ERROR: native namespace wait failed: {e}");
                        return 1;
                    }
                }
            }
            Err(e) => {
                if req_backend == crate::ns::BackendKind::Native {
                    eprintln!("[split-wrap] ERROR: native sandbox backend failed: {e}");
                    return 1;
                }
                eprintln!("[split-wrap] WARN: native backend spawn failed ({e}); falling back to bwrap.");
            }
        }
    } else if resolved_backend == crate::ns::ResolvedBackendKind::Native
        && (use_pasta || use_netns)
        && bwrap_caps.supports_sync_fd
        && bwrap_caps.supports_overlay_src
    {
        eprintln!("[split-wrap] INFO: netns/pasta active; using bwrap inner container ordering.");
    }

    let mut final_cmd = bwrap_args;
    if let Err(msg) = ensure_non_empty_bwrap_args(&final_cmd) {
        eprintln!("[split-wrap] ERROR: {msg}");
        return 1;
    }
    final_cmd.push("--".into());
    final_cmd.extend(inner_cmd);

    let nb = inst_str(inst, "net_backend").to_ascii_lowercase();
    let _ = use_pasta;
    if nb == "pasta"
        && let Some(pasta_bin) = which("pasta")
    {
        eprintln!("[split-wrap] WARN: 'pasta' isolates each player netns; split-lan-relay LAN discovery will NOT see guest broadcasts.");
        let phelp = run_with_timeout(
            Command::new(&pasta_bin).arg("--help"),
            Duration::from_secs(2),
        )
        .map(|o| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        })
        .unwrap_or_default();
        let mut pcmd = vec![pasta_bin.to_string_lossy().into_owned(), "--config-net".into()];
        for pf in ["--no-map-gw", "--no-pidns"] {
            if phelp.contains(pf) {
                pcmd.push(pf.into());
            }
        }
        pcmd.push("--".into());
        pcmd.extend(final_cmd);
        let mut c = Command::new(&pcmd[0]);
        c.args(&pcmd[1..]).env_clear().envs(&env);
        let err = c.exec();
        eprintln!("[split-wrap] ERROR: exec pasta failed: {err}");
        return 127;
    }

    if inst_bool(inst, "netns", false) {
        if let Err(e) = ensure_dir_0700(&sdir) {
            eprintln!("[split-wrap] ERROR: unsafe runtime dir {}: {e}", sdir.display());
            return 1;
        }
        let env_name = if valid_slug(&gslug) {
            format!("env-{gslug}-{slot}.json")
        } else {
            format!("env-{slot}.json")
        };
        let env_fp = sdir.join(env_name);
        let mut env_out = env.clone();
        if gs_pid > 1 {
            env_out.insert("SPLIT_WATCH_PID".into(), gs_pid.to_string());
        }
        let Ok(json_bytes) = serde_json::to_vec(&env_out) else {
            eprintln!("[split-wrap] ERROR: failed to serialize netns env");
            return 1;
        };
        if let Err(e) = write_atomic(&env_fp, &json_bytes, 0o600) {
            eprintln!(
                "[split-wrap] ERROR: failed to write {}: {e}",
                env_fp.display()
            );
            return 1;
        }
        // Stale env from a previous run must not be reused.
        let _ = fs::remove_file(&env_fp);
        // DropGuard cleans up on every return below; explicit removes
        // on failure paths make that guarantee visible, not implicit.
        let _env_fp_guard = std::mem::DropGuard::new(env_fp.clone(), |p| {
            let _ = fs::remove_file(p);
        });
        let sudo_bin = if Path::new("/usr/bin/sudo").is_file() {
            PathBuf::from("/usr/bin/sudo")
        } else if let Some(p) = which("sudo") {
            p
        } else {
            eprintln!("[split-wrap] ERROR: sudo binary not found");
            let _ = fs::remove_file(&env_fp);
            return 127;
        };
        let netexec_bin = [
            "/usr/local/sbin/split-netexec",
            "/usr/lib/splitgames/split-netexec",
        ]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .unwrap_or("/usr/local/sbin/split-netexec");
        let mut c = Command::new(&sudo_bin);
        c.args([
            "-n",
            netexec_bin,
            &slot.to_string(),
            &env_fp.to_string_lossy(),
        ])
        .args(&final_cmd)
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
        for k in ["LANG", "LC_ALL", "TERM"] {
            if let Ok(v) = std::env::var(k) {
                c.env(k, v);
            }
        }
        let err = c.exec();
        eprintln!("[split-wrap] ERROR: exec sudo split-netexec failed: {err}");
        let _ = fs::remove_file(&env_fp);
        return 127;
    }

    let mut c = Command::new(&final_cmd[0]);
    c.args(&final_cmd[1..]).env_clear().envs(&env);
    let err = c.exec();
    eprintln!("[split-wrap] ERROR: exec {} failed: {err}", final_cmd[0]);
    127
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        println!(
            "Usage: split-wrap --list | --swap-order | --set-order <csv> | --reset-order | <slot> <cmd...> | --inner <slot> <cmd...>"
        );
        return 0;
    }
    if args.len() == 1 && args[0] == "--list" {
        print_pads_json(&get_pads(false, true));
        return 0;
    }
    if let Some(act) = args.first().map(String::as_str)
        && matches!(act, "--swap-order" | "--set-order" | "--reset-order")
    {
        let order_fp = pad_order_file();
        if act == "--reset-order" {
            let _ = fs::remove_file(&order_fp);
            println!("[split-wrap] Persistent controller order reset:");
            print_pads_json(&get_pads(false, true));
            return 0;
        }
        let cur = get_pads(false, true);
        if cur.len() < 2 {
            println!("ERROR: At least 2 connected controllers are required to reorder.");
            return 1;
        }
        let new_pads: Vec<&PadInfo> = if act == "--swap-order" {
            let mut v = vec![&cur[1], &cur[0]];
            v.extend(cur.iter().skip(2));
            v
        } else {
            let Some(csv) = args.get(1) else {
                println!("Usage: split-wrap --set-order 1,0");
                return 1;
            };
            let mut seen = Vec::new();
            let mut v = Vec::new();
            for ix in csv
                .split(',')
                .filter_map(|x| x.trim().parse::<usize>().ok())
            {
                if ix < cur.len() && !seen.contains(&ix) {
                    seen.push(ix);
                    v.push(&cur[ix]);
                }
            }
            for (ix, pd) in cur.iter().enumerate() {
                if !seen.contains(&ix) {
                    v.push(pd);
                }
            }
            v
        };
        let sigs: Vec<&str> = new_pads.iter().map(|p| p.sig.as_str()).collect();
        if let Ok(mut buf) = serde_json::to_vec_pretty(&sigs) {
            buf.push(b'\n');
            if let Err(e) = write_atomic(&order_fp, &buf, 0o644) {
                eprintln!("ERROR: Failed to save controller order: {e}");
                return 1;
            }
        }
        println!(
            "[split-wrap] Persistent controller order saved ({}):",
            order_fp.display()
        );
        print_pads_json(&get_pads(false, true));
        return 0;
    }

    if args.len() >= 3 && args[0] == "--ns-helper" {
        return crate::ns::inner::cli_main(&args[1..]);
    }
    if args.len() >= 3 && args[0] == "--inner" {
        let Ok(slot) = args[1].parse::<u32>() else {
            return 1;
        };
        let inst = load_inst(slot);
        return run_inner(slot, &args[2..], &inst);
    }

    if args.len() < 2 {
        return 1;
    }
    let Ok(slot) = args[0].parse::<u32>() else {
        return 1;
    };
    let cmd_in = &args[1..];
    let inst = load_inst(slot);
    let use_gs = inst_bool(&inst, "use_gamescope", true);

    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.insert("SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS".into(), "0".into());
    if use_gs {
        for ck in [
            "ENABLE_VKBASALT",
            "MANGOHUD",
            "MANGOHUD_CONFIG",
            "MANGOHUD_CONFIGFILE",
            "MANGOHUD_DLSYM",
            "LD_PRELOAD",
            "VK_INSTANCE_LAYERS",
            "MESA_LOADER_DRIVER_OVERRIDE",
            "GALLIUM_DRIVER",
        ] {
            env.remove(ck);
        }
    }
    if let Some(eu) = inst.get("env").and_then(Value::as_object) {
        for (k, v) in eu {
            if use_gs && k != "SPLIT_SESSION" && k != "SPLIT_GAME" {
                continue;
            }
            env.insert(k.clone(), json_val_to_str(v));
        }
    }

    let mut prefix: Vec<String> = Vec::new();
    if let Some(gp) = which("game-performance")
        && (which("powerprofilesctl").is_some() || which("tlpctl").is_some())
    {
        env.insert("GAME_PERFORMANCE_SCREENSAVER_ON".into(), "1".into());
        if let Some(inh) = which("systemd-inhibit") {
            prefix.extend([
                inh.to_string_lossy().into_owned(),
                "--what=idle:sleep".into(),
                "--who=split-screen".into(),
                "--why=Split-Screen game running".into(),
            ]);
        }
        prefix.push(gp.to_string_lossy().into_owned());
    }

    let (self_exe, needs_subcmd) = self_wrap_exec_prefix();
    let self_s = self_exe.to_string_lossy().into_owned();

    if use_gs {
        let user_env = inst.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
        env.insert(
            "ENABLE_GAMESCOPE_WSI".into(),
            resolve_gamescope_wsi(&inst, &user_env).into(),
        );
        let iw = inst_i64(&inst, "iw", 960);
        let ih = inst_i64(&inst, "ih", 1080);
        let ow = inst_i64(&inst, "ow", 960);
        let oh = inst_i64(&inst, "oh", 1080);
        let env_gs = std::env::var("SPLIT_GAMESCOPE_BIN").unwrap_or_default();
        let env_gs = env_gs.trim();
        let kbd_evs = inst_str_list(&inst, "kbd_events");
        let mouse_evs = inst_str_list(&inst, "mouse_events");
        let want_kbm = !kbd_evs.is_empty() || !mouse_evs.is_empty();
        let kbm_gs = [
            home_dir().join(".local/bin/gamescope-kbm"),
            PathBuf::from("/usr/local/bin/gamescope-kbm"),
        ]
        .into_iter()
        .find(|p| is_executable_file(p));

        // Explicitly prefer /usr/bin/gamescope to bypass ~/.local/bin/gamescope PartyDeck wrapper.
        let gs_bin = if !env_gs.is_empty() && is_executable_file(Path::new(env_gs)) {
            env_gs.to_string()
        } else if want_kbm && let Some(kp) = kbm_gs {
            kp.to_string_lossy().into_owned()
        } else if Path::new("/usr/bin/gamescope").is_file() {
            "/usr/bin/gamescope".into()
        } else {
            "gamescope".into()
        };

        let caps = probe_gamescope_caps(&gs_bin);
        let mut gs = vec![
            gs_bin.clone(),
            "-w".into(),
            iw.to_string(),
            "-h".into(),
            ih.to_string(),
            "-W".into(),
            ow.to_string(),
            "-H".into(),
            oh.to_string(),
        ];
        // Fallback FPS cap via gamescope `-r` when MangoHud is not active/installed.
        let fps_limit = inst_i64(&inst, "fps_limit", 0);
        if fps_limit > 0 && !env.contains_key("MANGOHUD_CONFIGFILE") && which("mangohud").is_none() {
            gs.extend(["-r".into(), fps_limit.to_string()]);
        }
        if let Some(backend) = resolve_gamescope_backend_arg(&inst, &env, caps) {
            gs.extend(["--backend".into(), backend]);
        }
        if caps.has_borderless {
            gs.push("-b".into());
        }
        let scaler = inst_str(&inst, "scaler");
        if matches!(scaler.as_str(), "auto" | "integer" | "fit" | "fill" | "stretch") {
            gs.extend(["-S".into(), scaler]);
        } else if inst_bool(&inst, "stretch", false) {
            gs.extend(["-S".into(), "stretch".into()]);
        }
        if inst_bool(&inst, "expose_wayland", false) {
            gs.push("--expose-wayland".into());
        }
        if inst_bool(&inst, "grab_cursor", false) {
            gs.push("--force-grab-cursor".into());
        }
        let kbm_valid: Vec<String> = kbd_evs
            .into_iter()
            .chain(mouse_evs)
            .filter(|p| valid_evdev_path(p))
            .collect();
        if !kbm_valid.is_empty() {
            if caps.has_evdev {
                for ev in kbm_valid {
                    gs.extend(["--evdev".into(), ev]);
                }
            } else {
                eprintln!(
                    "[split-wrap] WARN: Installed gamescope lacks --evdev; skipping multi-KBM flags."
                );
            }
        }
        let mut final_cmd = prefix;
        final_cmd.extend(gs);
        final_cmd.push("--".into());
        final_cmd.push(self_s);
        if needs_subcmd {
            final_cmd.push("wrap".into());
        }
        final_cmd.extend(["--inner".into(), slot.to_string()]);
        final_cmd.extend(cmd_in.iter().cloned());
        let mut c = Command::new(&final_cmd[0]);
        c.args(&final_cmd[1..]).env_clear().envs(&env);
        let err = c.exec();
        eprintln!(
            "[split-wrap] ERROR: exec {} failed: {err}",
            path_basename(&final_cmd[0])
        );
        127
    } else if !prefix.is_empty() {
        let mut final_cmd = prefix;
        final_cmd.push(self_s);
        if needs_subcmd {
            final_cmd.push("wrap".into());
        }
        final_cmd.extend(["--inner".into(), slot.to_string()]);
        final_cmd.extend(cmd_in.iter().cloned());
        let mut c = Command::new(&final_cmd[0]);
        c.args(&final_cmd[1..]).env_clear().envs(&env);
        let err = c.exec();
        eprintln!("[split-wrap] ERROR: exec {} failed: {err}", final_cmd[0]);
        127
    } else {
        run_inner(slot, cmd_in, &inst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_num_and_tmp_subpath_validation() {
        assert!(is_valid_display_num("0"));
        assert!(is_valid_display_num("12"));
        assert!(!is_valid_display_num(""));
        assert!(!is_valid_display_num("0/../../etc"));
        assert!(!is_valid_display_num("0a"));

        assert!(is_safe_tmp_subpath("/tmp/xauth_1234"));
        assert!(!is_safe_tmp_subpath("/tmp"));
        assert!(!is_safe_tmp_subpath("/tmp/../run/dbus/system_bus_socket"));
        assert!(!is_safe_tmp_subpath("/tmp/a\nb"));
        assert!(!is_safe_tmp_subpath("/etc/passwd"));
    }

    #[test]
    fn runtime_bind_rejects_bus_systemd_and_traversal() {
        let rt = Path::new("/run/user/1000");
        assert!(is_safe_runtime_bind(rt, Path::new("/run/user/1000/wayland-0")));
        assert!(is_safe_runtime_bind(rt, Path::new("/run/user/1000/xauth_abc")));
        assert!(!is_safe_runtime_bind(rt, rt));
        assert!(!is_safe_runtime_bind(rt, Path::new("/run/user/1000/bus")));
        assert!(!is_safe_runtime_bind(rt, Path::new("/run/user/1000/./bus")));
        assert!(!is_safe_runtime_bind(
            rt,
            Path::new("/run/user/1000/foo/../bus")
        ));
        assert!(!is_safe_runtime_bind(
            rt,
            Path::new("/run/user/1000/systemd/private")
        ));
        assert!(!is_safe_runtime_bind(rt, Path::new("/run/dbus/system_bus_socket")));
    }

    #[test]
    fn host_bind_rejects_sensitive_system_and_runtime_paths() {
        let rt = Path::new("/run/user/1000");
        assert!(is_safe_host_bind_path("/opt/games/demo", rt));
        assert!(is_safe_host_bind_path("/run/user/1000/split-run/mh.conf", rt));
        for bad in [
            "/",
            "/dev",
            "/dev/input",
            "/dev/uinput",
            "/proc",
            "/sys",
            "/tmp",
            "/tmp/evil",
            "/var/tmp",
            "/run",
            "/run/user",
            "/run/dbus/system_bus_socket",
            "/run/systemd/private",
            "/run/user/1000",
            "/run/user/1000/bus",
            "/run/user/1000/systemd/private",
            "/opt/games/../etc",
            "/opt/games/a\nb",
        ] {
            assert!(!is_safe_host_bind_path(bad, rt), "should reject {bad}");
        }
    }

    #[test]
    fn btn_south_bit_check() {
        // Bit 304 = 0x130 -> 304 % 64 = 48, word index from right = 4
        let word = 1u64 << 48;
        let caps = format!("{word:x} 0 0 0 0");
        assert!(has_btn_south(&caps));
        assert!(!has_btn_south("0"));
        assert!(!has_btn_south("1 0 0 0"));
    }

    #[test]
    fn pv_ro_path_appends_without_duplicates() {
        let mut env = HashMap::new();
        append_pv_ro_path(&mut env, Path::new("/run/user/1000/a.conf"));
        assert_eq!(
            env.get("PRESSURE_VESSEL_FILESYSTEMS_RO").map(String::as_str),
            Some("/run/user/1000/a.conf")
        );
        append_pv_ro_path(&mut env, Path::new("/run/user/1000/a.conf"));
        append_pv_ro_path(&mut env, Path::new("/run/user/1000/b.conf"));
        assert_eq!(
            env.get("PRESSURE_VESSEL_FILESYSTEMS_RO").map(String::as_str),
            Some("/run/user/1000/a.conf:/run/user/1000/b.conf")
        );
    }

    #[test]
    fn resolve_inst_candidates_blocks_traversal_slug() {
        let sdir = Path::new("/run/user/1000/split-run");
        let bad = resolve_inst_candidates(sdir, "../evil", 1);
        assert_eq!(bad, vec![sdir.join("inst-1.json")]);
        let good = resolve_inst_candidates(sdir, "demo", 2);
        assert_eq!(
            good,
            vec![sdir.join("inst-demo-2.json"), sdir.join("inst-2.json")]
        );
    }

    #[test]
    fn ld_preload_env_wrapper_places_double_dash_before_operand() {
        let cmd = wrap_cmd_with_ld_preload(
            "/usr/bin/env",
            "/tmp/libtest.so",
            vec!["AppRun".into(), "--arg".into()],
        );
        assert_eq!(
            cmd,
            vec![
                "/usr/bin/env",
                "--",
                "LD_PRELOAD=/tmp/libtest.so",
                "AppRun",
                "--arg"
            ]
        );
        if Path::new("/usr/bin/env").is_file() && Path::new("/bin/true").is_file() {
            let st = Command::new(&cmd[0])
                .args(["--", "LD_PRELOAD=", "/bin/true"])
                .status()
                .expect("run env");
            assert!(st.success(), "env rejected operand ordering");
        }
    }

    #[test]
    fn sony_proton_profile_enables_dualsense_usb_and_bt_flags() {
        let usb_dualsense = PadInfo {
            name: "dualsense wireless controller".into(),
            event: "/dev/input/event10".into(),
            js: vec![],
            hidraws: vec!["/dev/hidraw4".into()],
            direct_hidraw: true,
            uniq: "aa:bb".into(),
            phys: "usb-0000:00:14.0-1/input3".into(),
            sig: "aa:bb|usb".into(),
            vid: "054c".into(),
            pid: "0ce6".into(),
        };
        let mut env = HashMap::new();
        let inst = Map::new();
        apply_sony_proton_profile(&inst, Some(&usb_dualsense), &mut env);
        assert_eq!(env.get("PROTON_SONY_HIDRAW_XINPUT").map(String::as_str), Some("1"));
        assert_eq!(
            env.get("PROTON_SONY_WINDOWS_DEVICE_NAMES").map(String::as_str),
            Some("1")
        );
        assert!(!env.contains_key("PROTON_SONY_BT_STEADY_REPORTS"));

        let bt_ds = PadInfo {
            phys: "bthid-aa:bb".into(),
            ..usb_dualsense
        };
        let mut bt_env = HashMap::new();
        apply_sony_proton_profile(&inst, Some(&bt_ds), &mut bt_env);
        assert!(!bt_env.contains_key("PROTON_SONY_BT_STEADY_REPORTS"));
        assert!(!bt_env.contains_key("PROTON_SONY_WINDOWS_DEVICE_NAMES"));

        let mut bt_opt_in = Map::new();
        bt_opt_in.insert("sony_bt_steady_reports".into(), Value::Bool(true));
        let mut bt_env_explicit = HashMap::new();
        apply_sony_proton_profile(&bt_opt_in, Some(&bt_ds), &mut bt_env_explicit);
        assert_eq!(
            bt_env_explicit
                .get("PROTON_SONY_BT_STEADY_REPORTS")
                .map(String::as_str),
            Some("1")
        );
    }

    #[test]
    fn gamescope_wsi_backend_and_submount_checks() {
        let mut inst = Map::new();
        let mut user_env = Map::new();
        assert_eq!(resolve_gamescope_wsi(&inst, &user_env), "0");
        inst.insert("gamescope_wsi".into(), Value::Bool(true));
        assert_eq!(resolve_gamescope_wsi(&inst, &user_env), "1");
        user_env.insert("ENABLE_GAMESCOPE_WSI".into(), Value::String("0".into()));
        assert_eq!(resolve_gamescope_wsi(&inst, &user_env), "0");

        let mut env = HashMap::new();
        env.insert("WAYLAND_DISPLAY".into(), "wayland-0".into());
        let caps = GamescopeCaps {
            has_evdev: true,
            has_backend_wayland: true,
            has_borderless: true,
        };
        assert_eq!(
            resolve_gamescope_backend_arg(&inst, &env, caps).as_deref(),
            Some("wayland")
        );
        inst.insert("gamescope_backend".into(), Value::String("sdl".into()));
        assert_eq!(
            resolve_gamescope_backend_arg(&inst, &env, caps).as_deref(),
            Some("sdl")
        );

        let mountinfo = "22 1 0:21 / / rw,relatime - ext4 /dev/sda1 rw\n\
                         35 22 0:42 / /opt/game/dlc rw,relatime - ext4 /dev/sdb1 rw\n";
        assert!(mountinfo_has_nested_submount(
            Path::new("/opt/game"),
            mountinfo
        ));
        assert!(!mountinfo_has_nested_submount(
            Path::new("/opt/other"),
            mountinfo
        ));
        assert!(ensure_non_empty_bwrap_args(&["bwrap".into(), "/".into()]).is_ok());
        assert!(ensure_non_empty_bwrap_args(&["bwrap".into(), "".into()]).is_err());

        // Touch can_use_bwrap_native_overlay without triggering unused warning.
        assert!(!can_use_bwrap_native_overlay(BwrapCapabilities::default(), &[]));
    }

    #[test]
    fn parse_bwrap_preserves_runtime_dir_when_isolate_dbus_false_and_binds_slot_rt_when_true() {
        let mut env = HashMap::new();
        env.insert("DISPLAY".into(), ":2".into());
        env.insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/run/user/1000/bus".into());
        let sdir = PathBuf::from("/run/user/1000/split-run");

        let no_iso_args: Vec<String> = ["bwrap", "--die-with-parent", "--dev-bind", "/", "/"]
            .into_iter()
            .map(String::from)
            .collect();
        let c1 = parse_bwrap_to_native_config(1, &no_iso_args, &["/bin/true".into()], &env, &sdir)
            .expect("config1");
        assert!(!c1.isolate_runtime_dir);
        assert!(c1.runtime_dir_bind.is_none());
        assert!(c1.unset_env.is_empty());
        assert!(c1.masked_null_paths.is_empty());

        let rt = runtime_root();
        let rt_s = rt.to_string_lossy().into_owned();
        let pw_s = format!("{rt_s}/pipewire-0");
        let xa_s = format!("{rt_s}/xauth_test");
        let slot_rt_s = format!("{rt_s}/split-run/rt-demo-1");
        let iso_args: Vec<String> = [
            "bwrap",
            "--die-with-parent",
            "--dev-bind",
            "/",
            "/",
            "--bind",
            &slot_rt_s,
            &rt_s,
            "--bind",
            &pw_s,
            &pw_s,
            "--ro-bind",
            &xa_s,
            &xa_s,
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let c2 = parse_bwrap_to_native_config(1, &iso_args, &["/bin/true".into()], &env, &sdir)
            .expect("config2");
        assert!(c2.isolate_runtime_dir);
        assert_eq!(c2.runtime_dir_bind, Some(PathBuf::from(&slot_rt_s)));
        assert_eq!(c2.allowed_runtime_sockets, vec![PathBuf::from(&pw_s)]);
        assert_eq!(c2.allowed_runtime_ro_binds, vec![PathBuf::from(&xa_s)]);
        assert!(c2.extra_mounts.is_empty(), "slot_rt must not land in extra_mounts and hide sockets");
        assert!(c2.unset_env.contains(&"DBUS_SESSION_BUS_ADDRESS".to_string()));
        assert!(c2.masked_null_paths.contains(&PathBuf::from(crate::sandbox::SYSTEM_DBUS_SOCKET)));
    }
}
