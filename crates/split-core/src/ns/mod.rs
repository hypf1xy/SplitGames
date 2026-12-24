//! Namespace sandbox abstraction (`SandboxBackend`, `BackendKind`) and native Linux backend.
//!
//! Supports selecting between the native `CLONE_NEWUSER | CLONE_NEWNS` + `pivot_root`
//! backend (`BackendKind::Native`) and the `bubblewrap` backend (`BackendKind::Bwrap`),
//! with `BackendKind::Auto` probing host userns/`pivot_root` capabilities first and
//! falling back cleanly to `bwrap` with an explanatory diagnostic message.

pub mod fs_safe;
pub mod inner;
pub mod landlock;
pub mod mount;
pub mod outer;
pub mod pidfd;
pub mod proto;

use crate::sandbox::{
    SandboxError, SandboxPlan, SlotSandboxConfig, SYSTEM_DBUS_SOCKET, SYSTEMD_PRIVATE_SOCKET,
    UINPUT_DEV, build_sandbox_plan, validate_slot_config,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const ENV_SANDBOX_BACKEND: &str = "SPLIT_SANDBOX_BACKEND";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendKind {
    #[default]
    Auto,
    Native,
    Bwrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedBackendKind {
    Native,
    Bwrap,
}

impl BackendKind {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(Self::Auto),
            "native" | "unshare" => Some(Self::Native),
            "bwrap" | "bubblewrap" => Some(Self::Bwrap),
            _ => None,
        }
    }

    #[must_use]
    pub fn from_env_and_cfg(cfg_override: Option<&str>) -> (Self, Option<String>) {
        if let Ok(env_raw) = std::env::var(ENV_SANDBOX_BACKEND) {
            let trimmed = env_raw.trim();
            if !trimmed.is_empty() {
                if let Some(kind) = Self::parse(trimmed) {
                    return (kind, None);
                }
                return (
                    Self::Auto,
                    Some(format!(
                        "Unknown {ENV_SANDBOX_BACKEND}={trimmed:?}; defaulting to 'auto'"
                    )),
                );
            }
        }
        if let Some(raw) = cfg_override {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                if let Some(kind) = Self::parse(trimmed) {
                    return (kind, None);
                }
                return (
                    Self::Auto,
                    Some(format!(
                        "Unknown sandbox_backend={trimmed:?}; defaulting to 'auto'"
                    )),
                );
            }
        }
        (Self::Auto, None)
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Native => "native",
            Self::Bwrap => "bwrap",
        }
    }
}

/// Lightweight host capability check used by `BackendKind::Auto` and `resolve_backend_with`.
pub fn probe_native_prereqs() -> Result<(), String> {
    if !crate::run::doctor::probe_userns() {
        return Err("unprivileged user namespaces are disabled or blocked".to_owned());
    }
    if !crate::run::doctor::probe_pivot_root() {
        return Err("pivot_root inside user namespace failed".to_owned());
    }
    Ok(())
}

/// Resolves `BackendKind` using explicit pre-check closure (unit-testable without syscalls).
#[must_use]
pub fn resolve_backend_with<F>(requested: BackendKind, probe: F) -> (ResolvedBackendKind, Option<String>)
where
    F: FnOnce() -> Result<(), String>,
{
    match requested {
        BackendKind::Bwrap => (ResolvedBackendKind::Bwrap, None),
        BackendKind::Native => match probe() {
            Ok(()) => (ResolvedBackendKind::Native, None),
            Err(reason) => (
                ResolvedBackendKind::Native,
                Some(format!(
                    "SPLIT_SANDBOX_BACKEND=native requested despite failed pre-check: {reason}"
                )),
            ),
        },
        BackendKind::Auto => match probe() {
            Ok(()) => (ResolvedBackendKind::Native, None),
            Err(reason) => (
                ResolvedBackendKind::Bwrap,
                Some(format!(
                    "SPLIT_SANDBOX_BACKEND=auto falling back to bwrap: {reason}"
                )),
            ),
        },
    }
}

/// Resolves `BackendKind` against the live host kernel.
#[must_use]
pub fn resolve_backend(requested: BackendKind) -> (ResolvedBackendKind, Option<String>) {
    resolve_backend_with(requested, probe_native_prereqs)
}

/// Declarative native isolation plan built from `SlotSandboxConfig` with full
/// validation and zero external `bwrap` dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSandboxSpec {
    pub slot_id: u8,
    pub runtime_dir: PathBuf,
    pub unshare_ipc: bool,
    pub isolate_tmp: bool,
    pub x11_socket: Option<PathBuf>,
    pub allowed_runtime_sockets: Vec<PathBuf>,
    pub masked_null_paths: Vec<PathBuf>,
    pub allowed_input_nodes: Vec<PathBuf>,
    pub allowed_hidraw_nodes: Vec<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
}

pub trait SandboxBackend {
    fn kind(&self) -> ResolvedBackendKind;
    fn build_plan(&self, cfg: &SlotSandboxConfig) -> Result<SandboxPlan, SandboxError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct BwrapBackend;

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeUnshareBackend;

impl SandboxBackend for BwrapBackend {
    fn kind(&self) -> ResolvedBackendKind {
        ResolvedBackendKind::Bwrap
    }

    fn build_plan(&self, cfg: &SlotSandboxConfig) -> Result<SandboxPlan, SandboxError> {
        build_sandbox_plan(cfg)
    }
}

impl NativeUnshareBackend {
    /// Builds the exact socket, device, and environment masking matrix for `CLONE_NEWUSER|CLONE_NEWNS`
    /// while preserving `sandbox.rs` path validation and rejecting empty paths.
    pub fn build_native_spec(cfg: &SlotSandboxConfig) -> Result<NativeSandboxSpec, SandboxError> {
        let validated = validate_slot_config(cfg)?;
        let mut masked_null_paths = Vec::new();
        if cfg.mask_system_sockets {
            masked_null_paths.push(PathBuf::from(SYSTEM_DBUS_SOCKET));
            masked_null_paths.push(PathBuf::from(SYSTEMD_PRIVATE_SOCKET));
        }
        // Session bus & systemd user sockets are always isolated/masked inside runtime_dir.
        let rt_path = PathBuf::from(&validated.runtime_dir);
        masked_null_paths.push(rt_path.join("bus"));
        masked_null_paths.push(rt_path.join("systemd/private"));

        if cfg.mask_uinput {
            masked_null_paths.push(PathBuf::from(UINPUT_DEV));
        }
        for hidden_hidraw in &validated.masked_hidraw {
            masked_null_paths.push(PathBuf::from(hidden_hidraw));
        }
        for node in &cfg.assigned_input_nodes {
            let s = node.to_string_lossy();
            let valid = (s.starts_with("/dev/input/event") || s.starts_with("/dev/input/js"))
                && !s.contains('\0')
                && !node
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir));
            if !valid {
                return Err(SandboxError::InvalidPath {
                    field: "assigned_input_nodes",
                    path: s.into_owned(),
                });
            }
        }

        let x11_socket = cfg
            .x11_socket_num
            .map(|n| PathBuf::from(format!("/tmp/.X11-unix/X{n}")));

        Ok(NativeSandboxSpec {
            slot_id: cfg.slot_id,
            runtime_dir: PathBuf::from(&validated.runtime_dir),
            unshare_ipc: cfg.unshare_ipc,
            isolate_tmp: true,
            x11_socket,
            allowed_runtime_sockets: validated
                .allowed_runtime_sockets
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            masked_null_paths,
            allowed_input_nodes: cfg.assigned_input_nodes.clone(),
            allowed_hidraw_nodes: validated
                .allowed_hidraw
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            env: validated.env,
            unset_env: validated.unset_env,
        })
    }
}

impl SandboxBackend for NativeUnshareBackend {
    fn kind(&self) -> ResolvedBackendKind {
        ResolvedBackendKind::Native
    }

    fn build_plan(&self, cfg: &SlotSandboxConfig) -> Result<SandboxPlan, SandboxError> {
        let spec = Self::build_native_spec(cfg)?;
        // Also validate there are no empty path strings anywhere in the native matrix.
        for p in spec
            .masked_null_paths
            .iter()
            .chain(spec.allowed_runtime_sockets.iter())
            .chain(spec.allowed_input_nodes.iter())
            .chain(spec.allowed_hidraw_nodes.iter())
            .chain(spec.x11_socket.iter())
        {
            if p.as_os_str().is_empty() {
                return Err(SandboxError::InvalidPath {
                    field: "native_spec",
                    path: String::new(),
                });
            }
        }
        Ok(SandboxPlan {
            bwrap_args: Vec::new(),
            env: spec.env,
            unset_env: spec.unset_env,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_resolution_handles_auto_fallback_and_explicit_overrides() {
        assert_eq!(
            resolve_backend_with(BackendKind::Bwrap, || Err("no userns".into())),
            (ResolvedBackendKind::Bwrap, None)
        );
        assert_eq!(
            resolve_backend_with(BackendKind::Auto, || Ok(())),
            (ResolvedBackendKind::Native, None)
        );
        let (resolved, note) =
            resolve_backend_with(BackendKind::Auto, || Err("pivot_root EPERM".into()));
        assert_eq!(resolved, ResolvedBackendKind::Bwrap);
        assert!(
            note.as_deref()
                .is_some_and(|s| s.contains("falling back to bwrap") && s.contains("pivot_root EPERM"))
        );

        let (forced, warn) =
            resolve_backend_with(BackendKind::Native, || Err("disabled".into()));
        assert_eq!(forced, ResolvedBackendKind::Native);
        assert!(warn.is_some());
    }

    #[test]
    fn native_unshare_matches_bwrap_masking_matrix_and_has_no_empty_paths() {
        let mut cfg = SlotSandboxConfig::new(2, PathBuf::from("/run/user/1000"));
        cfg.x11_socket_num = Some(3);
        cfg.allowed_runtime_sockets = vec![PathBuf::from("/run/user/1000/pipewire-0")];
        cfg.assigned_input_nodes = vec![PathBuf::from("/dev/input/event4")];
        cfg.assigned_hidraw_nodes = vec![PathBuf::from("/dev/hidraw0")];
        cfg.all_hidraw_nodes = vec![PathBuf::from("/dev/hidraw0"), PathBuf::from("/dev/hidraw5")];
        cfg.ipc_port = Some(57401);
        cfg.mango_conf_path = Some(PathBuf::from("/run/user/1000/split-run/mango.conf"));

        let bwrap_plan = BwrapBackend.build_plan(&cfg).expect("bwrap plan");
        let native_plan = NativeUnshareBackend.build_plan(&cfg).expect("native plan");
        assert!(native_plan.bwrap_args.is_empty());
        assert_eq!(native_plan.env, bwrap_plan.env);
        assert_eq!(native_plan.unset_env, bwrap_plan.unset_env);

        let spec = NativeUnshareBackend::build_native_spec(&cfg).expect("native spec");
        assert!(
            spec.masked_null_paths
                .contains(&PathBuf::from(SYSTEM_DBUS_SOCKET))
        );
        assert!(
            spec.masked_null_paths
                .contains(&PathBuf::from(SYSTEMD_PRIVATE_SOCKET))
        );
        assert!(
            spec.masked_null_paths
                .contains(&PathBuf::from("/run/user/1000/bus"))
        );
        assert!(
            spec.masked_null_paths
                .contains(&PathBuf::from("/run/user/1000/systemd/private"))
        );
        assert!(spec.masked_null_paths.contains(&PathBuf::from(UINPUT_DEV)));
        assert!(
            spec.masked_null_paths
                .contains(&PathBuf::from("/dev/hidraw5"))
        );
        assert!(
            !spec
                .masked_null_paths
                .contains(&PathBuf::from("/dev/hidraw0"))
        );
        assert_eq!(spec.x11_socket, Some(PathBuf::from("/tmp/.X11-unix/X3")));
    }

    #[test]
    fn native_unshare_rejects_uinput_and_bus_sockets() {
        let mut bad_bus = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        bad_bus.allowed_runtime_sockets = vec![PathBuf::from("/run/user/1000/bus")];
        assert!(matches!(
            NativeUnshareBackend.build_plan(&bad_bus),
            Err(SandboxError::ForbiddenRuntimeSocket(_))
        ));

        let mut bad_uinput = SlotSandboxConfig::new(1, PathBuf::from("/run/user/1000"));
        bad_uinput.assigned_input_nodes = vec![PathBuf::from(UINPUT_DEV)];
        assert!(matches!(
            NativeUnshareBackend.build_plan(&bad_uinput),
            Err(SandboxError::ForbiddenDevice(_))
        ));
    }
}
