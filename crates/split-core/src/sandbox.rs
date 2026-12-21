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

/// Builds a deterministic, side-effect-free `bwrap` plan for a single player slot.
pub fn build_sandbox_plan(cfg: &SlotSandboxConfig) -> Result<SandboxPlan, SandboxError> {
    if !(1..=16).contains(&cfg.slot_id) {
        return Err(SandboxError::InvalidSlotId(cfg.slot_id));
    }

    let rt_dir = validate_abs_path(&cfg.runtime_dir, "runtime_dir")?;
    let mut bwrap_args = vec![
        "bwrap".to_owned(),
        "--die-with-parent".to_owned(),
        "--dev-bind".to_owned(),
        "/".to_owned(),
        "/".to_owned(),
    ];

    if cfg.unshare_ipc {
        bwrap_args.push("--unshare-ipc".to_owned());
    }

    // Fresh /tmp avoids stale host sockets and root-owned .X11-unix UID 65534 errors.
    bwrap_args.extend(["--tmpfs".to_owned(), "/tmp".to_owned()]);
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

    // Mask host session bus, user systemd/private, and compositor sockets in one tmpfs layer.
    bwrap_args.extend(["--tmpfs".to_owned(), rt_dir.clone()]);
    let mut seen_rt_socks = BTreeSet::new();
    for sock in &cfg.allowed_runtime_sockets {
        let sock_s = validate_abs_path(sock, "allowed_runtime_sockets")?;
        let rel = sock
            .strip_prefix(&cfg.runtime_dir)
            .map_err(|_| SandboxError::ForbiddenRuntimeSocket(sock_s.clone()))?;
        if rel.as_os_str().is_empty() || rel == Path::new("bus") || rel.starts_with("systemd") {
            return Err(SandboxError::ForbiddenRuntimeSocket(sock_s));
        }
        if seen_rt_socks.insert(sock_s.clone()) {
            bwrap_args.extend(["--bind".to_owned(), sock_s.clone(), sock_s]);
        }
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

    // Never allow /dev/uinput into assigned input nodes.
    for node in &cfg.assigned_input_nodes {
        let s = validate_abs_path(node, "assigned_input_nodes")?;
        if s == UINPUT_DEV {
            return Err(SandboxError::ForbiddenDevice(s));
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

    let mut allowed_hidraw = BTreeSet::new();
    for hnode in &cfg.assigned_hidraw_nodes {
        let s = validate_abs_path(hnode, "assigned_hidraw_nodes")?;
        if !is_valid_hidraw_path(&s) {
            return Err(SandboxError::ForbiddenDevice(s));
        }
        if allowed_hidraw.insert(s.clone()) {
            bwrap_args.extend(["--dev-bind".to_owned(), s.clone(), s]);
        }
    }
    let mut masked_hidraw = BTreeSet::new();
    for hnode in &cfg.all_hidraw_nodes {
        let s = validate_abs_path(hnode, "all_hidraw_nodes")?;
        if !is_valid_hidraw_path(&s) {
            return Err(SandboxError::ForbiddenDevice(s));
        }
        if !allowed_hidraw.contains(&s) && masked_hidraw.insert(s.clone()) {
            bwrap_args.extend(["--ro-bind".to_owned(), "/dev/null".to_owned(), s]);
        }
    }

    let mut env = BTreeMap::new();
    env.insert("XDG_RUNTIME_DIR".to_owned(), rt_dir);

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
    let mut maybe_ro_bind_pv = |path: &Path, field: &'static str| -> Result<String, SandboxError> {
        let s = validate_pv_ro_path(path, field)?;
        append_colon_unique(&mut env, "PRESSURE_VESSEL_FILESYSTEMS_RO", &s);
        if (s.starts_with("/tmp/") || path.starts_with(&cfg.runtime_dir))
            && ro_bind_seen.insert(s.clone())
        {
            bwrap_args.extend(["--ro-bind".to_owned(), s.clone(), s.clone()]);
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

    Ok(SandboxPlan {
        bwrap_args,
        env,
        unset_env,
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
}
