//! Pure strict `bubblewrap` (`bwrap`) argument and environment builder.
//!
//! Masking strategy (no OS calls performed in this module):
//! - Fresh `--tmpfs /tmp` hides host `/tmp` sockets; if `x11_socket_num` is given,
//!   only `/tmp/.X11-unix/X<num>` is re-bound read-only.
//! - `--tmpfs <runtime_dir>` masks the host session D-Bus (`bus`), user `systemd/private`,
//!   and compositor sockets in one layer. Only explicit non-bus/non-systemd runtime sockets
//!   (such as `pipewire-0` or `pulse/native`) are re-bound.
//! - When `mask_system_sockets` is `true`, `/run/dbus/system_bus_socket` and
//!   `/run/systemd/private` are masked via `--ro-bind /dev/null <path>`.
//! - `/dev/input` is replaced with a tmpfs whitelist via `virtual_pad::build_input_whitelist_args`.
//!   `/dev/uinput` is masked when `mask_uinput` is `true`, and unassigned `/dev/hidraw*`
//!   nodes are masked via `--ro-bind /dev/null <node>`.
//! - `--unshare-ipc` defaults to `false` because `gamescope` currently runs outside `bwrap`;
//!   enabling it isolates SysV IPC cleanly for Vulkan/DMA-BUF titles but may break legacy
//!   X11 `MIT-SHM` clients.
//! - Path validation rejects empty strings, NUL bytes, relative paths, and `..` components
//!   (aligning with bubblewrap 0.13.0/0.13.1 path hardening).

use crate::virtual_pad::build_input_whitelist_args;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

pub const SYSTEM_DBUS_SOCKET: &str = "/run/dbus/system_bus_socket";
pub const SYSTEMD_PRIVATE_SOCKET: &str = "/run/systemd/private";
pub const UINPUT_DEV: &str = "/dev/uinput";

/// Blocked runtime entries, keyed on the first path component as a *string*
/// prefix (Path::starts_with only matches whole components, so
/// `gpg-agent.ssh` / `wayland-0` would slip past a component check).
pub fn is_blocked_runtime_entry(rel: &Path) -> bool {
    let Some(first) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
        return true;
    };
    matches!(first, "bus" | "systemd" | "at-spi" | "gnupg" | "keyring" | "p11-kit" | "gcr")
        || first.starts_with("gpg-agent")
        || first.starts_with("ssh-agent")
        || first.starts_with("wayland")
        || first.starts_with("hyprland")
        || first.starts_with("niri")
        || first.starts_with("sway")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BwrapOverlaySpec {
    pub lowers: Vec<PathBuf>,
    pub upper_rw: Option<PathBuf>,
    pub work_dir: Option<PathBuf>,
    pub dest: PathBuf,
}

#[derive(Debug, Clone)]
pub struct SlotSandboxConfig {
    pub slot_id: u8,
    pub runtime_dir: PathBuf,
    pub x11_socket_num: Option<u32>,
    pub allowed_runtime_sockets: Vec<PathBuf>,
    pub assigned_input_nodes: Vec<PathBuf>,
    pub assigned_hidraw_nodes: Vec<PathBuf>,
    pub all_hidraw_nodes: Vec<PathBuf>,
    pub unshare_ipc: bool,
    pub mask_system_sockets: bool,
    pub mask_uinput: bool,
    pub ipc_port: Option<u16>,
    pub gamescope_limiter_file: Option<PathBuf>,
    pub mango_conf_path: Option<PathBuf>,
    pub sync_fd: Option<i32>,
    pub info_fd: Option<i32>,
    pub overlay: Option<BwrapOverlaySpec>,
}

impl SlotSandboxConfig {
    #[must_use]
    pub fn new(slot_id: u8, runtime_dir: PathBuf) -> Self {
        Self {
            slot_id,
            runtime_dir,
            x11_socket_num: None,
            allowed_runtime_sockets: Vec::new(),
            assigned_input_nodes: Vec::new(),
            assigned_hidraw_nodes: Vec::new(),
            all_hidraw_nodes: Vec::new(),
            unshare_ipc: false,
            mask_system_sockets: true,
            mask_uinput: true,
            ipc_port: None,
            gamescope_limiter_file: None,
            mango_conf_path: None,
            sync_fd: None,
            info_fd: None,
            overlay: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPlan {
    pub bwrap_args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("Geçersiz slot_id ({0}); izin verilen aralık: 1..=16")]
    InvalidSlotId(u8),
    #[error("Geçersiz {field} yolu: {path}")]
    InvalidPath { field: &'static str, path: String },
    #[error("Geçersiz IPC portu (0 kullanılamaz)")]
    InvalidIpcPort,
    #[error("İzin verilmeyen runtime socket yolu (host bus/systemd dışarı sızamaz): {0}")]
    ForbiddenRuntimeSocket(String),
    #[error("İzin verilmeyen aygıt yolu: {0}")]
    ForbiddenDevice(String),
    #[error("Girdi beyaz listesi hatası: {0}")]
    InputWhitelist(String),
    #[error("Geçersiz file descriptor ({0})")]
    InvalidFd(i32),
    #[error("Geçersiz bwrap overlay yapılandırması: {0}")]
    InvalidOverlay(String),
    #[error("Boş bwrap argümanı üretilemez (bwrap >= 0.13.0 yasağı)")]
    EmptyArgument,
}

fn validate_abs_path(path: &Path, field: &'static str) -> Result<String, SandboxError> {
    let s = path.to_str().ok_or_else(|| SandboxError::InvalidPath {
        field,
        path: path.display().to_string(),
    })?;
    if s.is_empty() || s.contains('\0') || !path.is_absolute() {
        return Err(SandboxError::InvalidPath {
            field,
            path: s.to_owned(),
        });
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(SandboxError::InvalidPath {
            field,
            path: s.to_owned(),
        });
    }
    Ok(s.to_owned())
}

fn validate_pv_ro_path(path: &Path, field: &'static str) -> Result<String, SandboxError> {
    let s = validate_abs_path(path, field)?;
    if s.contains(':') {
        return Err(SandboxError::InvalidPath { field, path: s });
    }
    Ok(s)
}

fn is_valid_hidraw_path(s: &str) -> bool {
    s.strip_prefix("/dev/hidraw")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn append_colon_unique(env: &mut BTreeMap<String, String>, key: &str, value: &str) {
    let mut parts: Vec<String> = env
        .get(key)
        .map(|existing| {
            existing
                .split(':')
                .filter(|item| !item.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if !parts.iter().any(|item| item == value) {
        parts.push(value.to_owned());
    }
    env.insert(key.to_owned(), parts.join(":"));
}

pub(crate) struct ValidatedSlotConfig {
    pub runtime_dir: String,
    pub allowed_runtime_sockets: Vec<String>,
    pub allowed_hidraw: BTreeSet<String>,
    pub masked_hidraw: BTreeSet<String>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
    pub pv_ro_extra_binds: Vec<String>,
}

pub(crate) fn validate_slot_config(cfg: &SlotSandboxConfig) -> Result<ValidatedSlotConfig, SandboxError> {
    if !(1..=16).contains(&cfg.slot_id) {
        return Err(SandboxError::InvalidSlotId(cfg.slot_id));
    }

    let rt_dir = validate_abs_path(&cfg.runtime_dir, "runtime_dir")?;

    let mut seen_rt_socks = BTreeSet::new();
    let mut allowed_runtime_sockets = Vec::new();
    for sock in &cfg.allowed_runtime_sockets {
        let sock_s = validate_abs_path(sock, "allowed_runtime_sockets")?;
        let rel = sock
            .strip_prefix(&cfg.runtime_dir)
            .map_err(|_| SandboxError::ForbiddenRuntimeSocket(sock_s.clone()))?;
        if rel.as_os_str().is_empty() || is_blocked_runtime_entry(rel) {
            return Err(SandboxError::ForbiddenRuntimeSocket(sock_s));
        }
        if seen_rt_socks.insert(sock_s.clone()) {
            allowed_runtime_sockets.push(sock_s);
        }
    }

    for node in &cfg.assigned_input_nodes {
        let s = validate_abs_path(node, "assigned_input_nodes")?;
        if s == UINPUT_DEV {
            return Err(SandboxError::ForbiddenDevice(s));
        }
    }

    let mut allowed_hidraw = BTreeSet::new();
    for hnode in &cfg.assigned_hidraw_nodes {
        let s = validate_abs_path(hnode, "assigned_hidraw_nodes")?;
        if !is_valid_hidraw_path(&s) {
            return Err(SandboxError::ForbiddenDevice(s));
        }
        allowed_hidraw.insert(s);
    }

    let mut masked_hidraw = BTreeSet::new();
    for hnode in &cfg.all_hidraw_nodes {
        let s = validate_abs_path(hnode, "all_hidraw_nodes")?;
        if !is_valid_hidraw_path(&s) {
            return Err(SandboxError::ForbiddenDevice(s));
        }
        if !allowed_hidraw.contains(&s) {
            masked_hidraw.insert(s);
        }
    }

    let mut env = BTreeMap::new();
    env.insert("XDG_RUNTIME_DIR".to_owned(), rt_dir.clone());

    let mut unset_env = vec![
        "MANGOHUD_CONFIG".to_owned(),
        "DBUS_SESSION_BUS_ADDRESS".to_owned(),
        "DBUS_SESSION_BUS_PID".to_owned(),
        "SYSTEMD_EXEC_PID".to_owned(),
        "INVOCATION_ID".to_owned(),
        "MANAGERPID".to_owned(),
    ];

    if let Some(port) = cfg.ipc_port {
        if port == 0 {
            return Err(SandboxError::InvalidIpcPort);
        }
        env.insert(
            "steam_master_ipc_name_override".to_owned(),
            format!("127.0.0.1:{port}"),
        );
    }

    let mut ro_bind_seen = BTreeSet::new();
    let mut pv_ro_extra_binds = Vec::new();
    let mut maybe_ro_bind_pv = |path: &Path, field: &'static str| -> Result<String, SandboxError> {
        let s = validate_pv_ro_path(path, field)?;
        if let Ok(rel) = path.strip_prefix(&cfg.runtime_dir)
            && is_blocked_runtime_entry(rel)
        {
            return Err(SandboxError::ForbiddenRuntimeSocket(s));
        }
        if s == SYSTEM_DBUS_SOCKET || s == SYSTEMD_PRIVATE_SOCKET {
            return Err(SandboxError::ForbiddenRuntimeSocket(s));
        }
        append_colon_unique(&mut env, "PRESSURE_VESSEL_FILESYSTEMS_RO", &s);
        if (s.starts_with("/tmp/") || path.starts_with(&cfg.runtime_dir))
            && ro_bind_seen.insert(s.clone())
        {
            pv_ro_extra_binds.push(s.clone());
        }
        Ok(s)
    };

    if let Some(ref limiter) = cfg.gamescope_limiter_file {
        let _ = maybe_ro_bind_pv(limiter, "gamescope_limiter_file")?;
    }

    if let Some(ref mh_conf) = cfg.mango_conf_path {
        let mh_s = maybe_ro_bind_pv(mh_conf, "mango_conf_path")?;
        env.insert("MANGOHUD".to_owned(), "1".to_owned());
        env.insert("MANGOHUD_CONFIGFILE".to_owned(), mh_s);
    } else {
        unset_env.push("MANGOHUD".to_owned());
        unset_env.push("MANGOHUD_CONFIGFILE".to_owned());
        unset_env.push("MANGOHUD_DLSYM".to_owned());
    }

    Ok(ValidatedSlotConfig {
        runtime_dir: rt_dir,
        allowed_runtime_sockets,
        allowed_hidraw,
        masked_hidraw,
        env,
        unset_env,
        pv_ro_extra_binds,
    })
}

/// Builds a deterministic, side-effect-free `bwrap` plan for a single player slot.
pub fn build_sandbox_plan(cfg: &SlotSandboxConfig) -> Result<SandboxPlan, SandboxError> {
    let validated = validate_slot_config(cfg)?;
    let rt_dir = validated.runtime_dir;

    // Always bind the host root read-only and create a minimal /dev
    // tmpfs; only explicitly assigned input/hidraw nodes are then
    // re-bound with --dev-bind below. A writable `--dev-bind / /` would
    // expose the whole host /dev tree (hotplug /dev/hidraw*, /dev/dri)
    // to every slot.
    let mut bwrap_args = vec![
        "bwrap".to_owned(),
        "--die-with-parent".to_owned(),
        "--ro-bind".to_owned(),
        "/".to_owned(),
        "/".to_owned(),
        "--dev".to_owned(),
        "/dev".to_owned(),
    ];

    if let Some(fd) = cfg.sync_fd {
        if fd < 3 {
            return Err(SandboxError::InvalidFd(fd));
        }
        bwrap_args.extend(["--sync-fd".to_owned(), fd.to_string()]);
    }
    if let Some(fd) = cfg.info_fd {
        if fd < 3 || cfg.sync_fd == Some(fd) {
            return Err(SandboxError::InvalidFd(fd));
        }
        bwrap_args.extend(["--info-fd".to_owned(), fd.to_string()]);
    }

    if cfg.unshare_ipc {
        bwrap_args.push("--unshare-ipc".to_owned());
    }

    // tmpfs mounts must precede overlay mounts, otherwise a later
    // `--tmpfs /tmp` / `--tmpfs <rt_dir>` would mask an overlay dest.
    bwrap_args.extend(["--tmpfs".to_owned(), "/tmp".to_owned()]);
    bwrap_args.extend(["--tmpfs".to_owned(), rt_dir.clone()]);
    if let Some(ref ovl) = cfg.overlay {
        if ovl.lowers.is_empty() {
            return Err(SandboxError::InvalidOverlay(
                "en az bir overlay-src lower katmanı gereklidir".to_owned(),
            ));
        }
        for lower in &ovl.lowers {
            let ls = validate_abs_path(lower, "overlay.lowers")?;
            bwrap_args.extend(["--overlay-src".to_owned(), ls]);
        }
        let dest_s = validate_abs_path(&ovl.dest, "overlay.dest")?;
        let dest_p = Path::new(&dest_s);
        if dest_p.starts_with("/tmp") || dest_p.starts_with(Path::new(&rt_dir)) {
            return Err(SandboxError::InvalidOverlay(
                "overlay dest must not lie under /tmp or the runtime dir".to_owned(),
            ));
        }
        match (&ovl.upper_rw, &ovl.work_dir) {
            (Some(rw), Some(work)) => {
                let rw_s = validate_abs_path(rw, "overlay.upper_rw")?;
                let wk_s = validate_abs_path(work, "overlay.work_dir")?;
                bwrap_args.extend(["--overlay".to_owned(), rw_s, wk_s, dest_s]);
            }
            (None, None) => {
                bwrap_args.extend(["--tmp-overlay".to_owned(), dest_s]);
            }
            _ => {
                return Err(SandboxError::InvalidOverlay(
                    "upper_rw ve work_dir birlikte sağlanmalıdır".to_owned(),
                ));
            }
        }
    }

    if let Some(dnum) = cfg.x11_socket_num {
        let xsock = format!("/tmp/.X11-unix/X{dnum}");
        bwrap_args.extend([
            "--dir".to_owned(),
            "/tmp/.X11-unix".to_owned(),
            "--ro-bind".to_owned(),
            xsock.clone(),
            xsock,
        ]);
    }

    for sock_s in validated.allowed_runtime_sockets {
        bwrap_args.extend(["--bind".to_owned(), sock_s.clone(), sock_s]);
    }

    if cfg.mask_system_sockets {
        for sys_sock in [SYSTEM_DBUS_SOCKET, SYSTEMD_PRIVATE_SOCKET] {
            bwrap_args.extend([
                "--ro-bind".to_owned(),
                "/dev/null".to_owned(),
                sys_sock.to_owned(),
            ]);
        }
    }

    let wl_args = build_input_whitelist_args(&cfg.assigned_input_nodes)
        .map_err(SandboxError::InputWhitelist)?;
    bwrap_args.extend(wl_args);

    if cfg.mask_uinput {
        bwrap_args.extend([
            "--ro-bind".to_owned(),
            "/dev/null".to_owned(),
            UINPUT_DEV.to_owned(),
        ]);
    }

    for s in validated.allowed_hidraw {
        bwrap_args.extend(["--dev-bind".to_owned(), s.clone(), s]);
    }
    for s in validated.masked_hidraw {
        bwrap_args.extend(["--ro-bind".to_owned(), "/dev/null".to_owned(), s]);
    }
    for s in validated.pv_ro_extra_binds {
        bwrap_args.extend(["--ro-bind".to_owned(), s.clone(), s]);
    }

    if bwrap_args.iter().any(String::is_empty) {
        return Err(SandboxError::EmptyArgument);
    }

    Ok(SandboxPlan {
        bwrap_args,
        env: validated.env,
        unset_env: validated.unset_env,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_seq(args: &[String], needle: &[&str]) -> bool {
        args.windows(needle.len())
            .any(|w| w.iter().zip(needle.iter()).all(|(a, b)| a.as_str() == *b))
    }

    #[test]
    fn masks_host_sockets_uinput_and_unassigned_hidraw_with_fresh_tmp() {
        let mut cfg = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        cfg.x11_socket_num = Some(2);
        cfg.allowed_runtime_sockets = vec![PathBuf::from("/run/user/1000/pipewire-0")];
        cfg.assigned_input_nodes = vec![PathBuf::from("/dev/input/event7")];
        cfg.assigned_hidraw_nodes = vec![PathBuf::from("/dev/hidraw1")];
        cfg.all_hidraw_nodes = vec![PathBuf::from("/dev/hidraw1"), PathBuf::from("/dev/hidraw2")];

        let plan = build_sandbox_plan(&cfg).expect("plan");
        assert!(!plan.bwrap_args.iter().any(|a| a == "--unshare-ipc"));
        assert!(has_seq(&plan.bwrap_args, &["--tmpfs", "/tmp"]));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--ro-bind", "/tmp/.X11-unix/X2", "/tmp/.X11-unix/X2"]
        ));
        assert!(has_seq(&plan.bwrap_args, &["--tmpfs", "/run/user/1000"]));
        assert!(has_seq(
            &plan.bwrap_args,
            &[
                "--bind",
                "/run/user/1000/pipewire-0",
                "/run/user/1000/pipewire-0"
            ]
        ));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--ro-bind", "/dev/null", SYSTEM_DBUS_SOCKET]
        ));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--ro-bind", "/dev/null", SYSTEMD_PRIVATE_SOCKET]
        ));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--ro-bind", "/dev/null", UINPUT_DEV]
        ));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--dev-bind", "/dev/hidraw1", "/dev/hidraw1"]
        ));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--ro-bind", "/dev/null", "/dev/hidraw2"]
        ));
    }

    #[test]
    fn dev_root_is_always_readonly_with_minimal_dev() {
        let cfg = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        let plan = build_sandbox_plan(&cfg).expect("plan");
        assert!(has_seq(&plan.bwrap_args, &["--ro-bind", "/", "/"]));
        assert!(has_seq(&plan.bwrap_args, &["--dev", "/dev"]));
        assert!(!has_seq(&plan.bwrap_args, &["--dev-bind", "/", "/"]));
        // Assigned devices stay writable via individual --dev-bind only.
        let mut cfg2 = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        cfg2.assigned_input_nodes = vec![PathBuf::from("/dev/input/event7")];
        let plan2 = build_sandbox_plan(&cfg2).expect("plan");
        assert!(has_seq(&plan2.bwrap_args, &["--ro-bind", "/", "/"]));
        assert!(has_seq(&plan2.bwrap_args, &["--dev", "/dev"]));
        assert!(!has_seq(&plan2.bwrap_args, &["--dev-bind", "/", "/"]));
        assert!(has_seq(
            &plan2.bwrap_args,
            &["--dev-bind", "/dev/input/event7", "/dev/input/event7"]
        ));
    }

    #[test]
    fn configures_ipc_limiter_and_mangohud_configfile_without_mangohud_config() {
        let mut cfg = SlotSandboxConfig::new(2, PathBuf::from("/run/user/1000"));
        cfg.unshare_ipc = true;
        cfg.ipc_port = Some(57402);
        cfg.gamescope_limiter_file = Some(PathBuf::from("/run/user/1000/gamescope-limiter"));
        cfg.mango_conf_path = Some(PathBuf::from("/run/user/1000/split-run/mangoapp.conf"));

        let plan = build_sandbox_plan(&cfg).expect("plan");
        assert!(plan.bwrap_args.iter().any(|a| a == "--unshare-ipc"));
        assert_eq!(
            plan.env
                .get("steam_master_ipc_name_override")
                .map(String::as_str),
            Some("127.0.0.1:57402")
        );
        assert_eq!(
            plan.env
                .get("PRESSURE_VESSEL_FILESYSTEMS_RO")
                .map(String::as_str),
            Some("/run/user/1000/gamescope-limiter:/run/user/1000/split-run/mangoapp.conf")
        );
        assert_eq!(plan.env.get("MANGOHUD").map(String::as_str), Some("1"));
        assert_eq!(
            plan.env.get("MANGOHUD_CONFIGFILE").map(String::as_str),
            Some("/run/user/1000/split-run/mangoapp.conf")
        );
        assert!(!plan.env.contains_key("MANGOHUD_CONFIG"));
        assert!(plan.unset_env.iter().any(|k| k == "MANGOHUD_CONFIG"));
    }

    #[test]
    fn refuses_uinput_host_bus_and_systemd_sockets() {
        let mut cfg_uinput = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        cfg_uinput.assigned_input_nodes = vec![PathBuf::from(UINPUT_DEV)];
        assert!(matches!(
            build_sandbox_plan(&cfg_uinput),
            Err(SandboxError::ForbiddenDevice(_))
        ));

        for forbidden in [
            "/run/user/1000/bus",
            "/run/user/1000/systemd/private",
            "/run/dbus/system_bus_socket",
            "/run/user/1000/gpg-agent.ssh",
            "/run/user/1000/gpg-agent.extra",
            "/run/user/1000/wayland-0",
            "/run/user/1000/wayland-1",
            "/run/user/1000/hyprland",
            "/run/user/1000/niri.sock",
            "/run/user/1000/ssh-agent.sock",
            "/run/user/1000/keyring",
        ] {
            let mut cfg = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
            cfg.allowed_runtime_sockets = vec![PathBuf::from(forbidden)];
            assert!(matches!(
                build_sandbox_plan(&cfg),
                Err(SandboxError::ForbiddenRuntimeSocket(_))
            ));
        }
    }

    #[test]
    fn blocked_runtime_entry_uses_string_prefix_on_first_component() {
        for blocked in ["gpg-agent.ssh", "gpg-agent.extra", "wayland-0", "hyprland", "niri.sock", "ssh-agent.sock", "bus", "keyring"] {
            assert!(is_blocked_runtime_entry(Path::new(blocked)), "{blocked}");
        }
        assert!(!is_blocked_runtime_entry(Path::new("pipewire-0")));
        assert!(!is_blocked_runtime_entry(Path::new("pulse/native")));
    }

    #[test]
    fn rejects_empty_traversal_paths_bad_hidraw_and_port_zero() {
        let mut bad_rt = SlotSandboxConfig::new(1, PathBuf::new());
        assert!(matches!(
            build_sandbox_plan(&bad_rt),
            Err(SandboxError::InvalidPath { .. })
        ));
        bad_rt.runtime_dir = PathBuf::from("/run/user/../root");
        assert!(matches!(
            build_sandbox_plan(&bad_rt),
            Err(SandboxError::InvalidPath { .. })
        ));

        let mut bad_port = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        bad_port.ipc_port = Some(0);
        assert!(matches!(
            build_sandbox_plan(&bad_port),
            Err(SandboxError::InvalidIpcPort)
        ));

        let mut bad_hid = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        bad_hid.assigned_hidraw_nodes = vec![PathBuf::from("/dev/hidrawX")];
        assert!(matches!(
            build_sandbox_plan(&bad_hid),
            Err(SandboxError::ForbiddenDevice(_))
        ));
    }

    #[test]
    fn overlay_dest_uses_path_components_not_string_prefix() {
        // /tmp/foo and <rt_dir>/bar are under the tmpfs mounts; /tmpfs-... is
        // a distinct top-level directory and must be accepted.
        for dest in ["/tmp/foo", "/run/user/1000/bar"] {
            let mut cfg = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
            cfg.overlay = Some(BwrapOverlaySpec {
                lowers: vec![PathBuf::from("/opt/game")],
                upper_rw: None,
                work_dir: None,
                dest: PathBuf::from(dest),
            });
            assert!(
                matches!(build_sandbox_plan(&cfg), Err(SandboxError::InvalidOverlay(_))),
                "dest {dest} must be rejected"
            );
        }
        let mut ok = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        ok.overlay = Some(BwrapOverlaySpec {
            lowers: vec![PathBuf::from("/opt/game")],
            upper_rw: None,
            work_dir: None,
            dest: PathBuf::from("/tmpfs-game/data"),
        });
        assert!(build_sandbox_plan(&ok).is_ok(), "/tmpfs-game/data must be accepted");
    }

    #[test]
    fn unsets_mangohud_vars_when_no_conf_path_is_provided() {
        let cfg = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        let plan = build_sandbox_plan(&cfg).expect("plan");
        for key in [
            "MANGOHUD",
            "MANGOHUD_CONFIG",
            "MANGOHUD_CONFIGFILE",
            "MANGOHUD_DLSYM",
        ] {
            assert!(plan.unset_env.iter().any(|k| k == key));
        }
        assert!(!plan.env.contains_key("MANGOHUD"));
    }

    #[test]
    fn bwrap_sync_fd_info_fd_and_overlay_src_options_without_empty_args() {
        let mut cfg = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        cfg.sync_fd = Some(5);
        cfg.info_fd = Some(6);
        cfg.overlay = Some(BwrapOverlaySpec {
            lowers: vec![PathBuf::from("/opt/game"), PathBuf::from("/opt/ovl")],
            upper_rw: Some(PathBuf::from("/home/u/save")),
            work_dir: Some(PathBuf::from("/home/u/work")),
            dest: PathBuf::from("/mnt/game"),
        });

        let plan = build_sandbox_plan(&cfg).expect("plan");
        assert!(!plan.bwrap_args.iter().any(String::is_empty));
        assert!(has_seq(&plan.bwrap_args, &["--sync-fd", "5"]));
        assert!(has_seq(&plan.bwrap_args, &["--info-fd", "6"]));
        assert!(has_seq(&plan.bwrap_args, &["--overlay-src", "/opt/game"]));
        assert!(has_seq(&plan.bwrap_args, &["--overlay-src", "/opt/ovl"]));
        assert!(has_seq(
            &plan.bwrap_args,
            &["--overlay", "/home/u/save", "/home/u/work", "/mnt/game"]
        ));

        let mut tmp_ovl = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        tmp_ovl.overlay = Some(BwrapOverlaySpec {
            lowers: vec![PathBuf::from("/opt/game")],
            upper_rw: None,
            work_dir: None,
            dest: PathBuf::from("/mnt/game"),
        });
        let tmp_plan = build_sandbox_plan(&tmp_ovl).expect("tmp overlay plan");
        assert!(has_seq(&tmp_plan.bwrap_args, &["--tmp-overlay", "/mnt/game"]));

        let mut bad_fd = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        bad_fd.sync_fd = Some(-1);
        assert!(matches!(
            build_sandbox_plan(&bad_fd),
            Err(SandboxError::InvalidFd(-1))
        ));

        let mut bad_ovl = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        bad_ovl.overlay = Some(BwrapOverlaySpec {
            lowers: vec![],
            upper_rw: None,
            work_dir: None,
            dest: PathBuf::from("/mnt/game"),
        });
        assert!(matches!(
            build_sandbox_plan(&bad_ovl),
            Err(SandboxError::InvalidOverlay(_))
        ));
    }
}
