// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Defense-in-depth sandbox crate for SplitGames (Handler Rework P0-07).
//!
//! Combines:
//! - 6-layer VFS manager and CVE-gated backend selector (`unprivileged kernel overlayfs` ->
//!   `Btrfs/ZFS/patched-XFS reflink` -> external `fuse-overlayfs >= 1.18.0`).
//! - External `bubblewrap >= 0.12.0` (`CVE-2026-87766`, non-setuid) command builder with
//!   `hide_unassigned_hidraw` and sensitive `$HOME` (`~/.ssh`, keyrings, cloud creds) masking.
//! - `landlock = "0.4.8"` profiler (`CompatLevel::HardRequirement` -> `ABI::V1`,
//!   `CompatLevel::BestEffort` -> `ABI::V10` TCP/UDP/path/scope rules).
//! - `seccompiler = "0.5.0"` allow-list BPF filter returning `EPERM` on denied syscalls.

pub mod bwrap;
pub mod error;
pub mod landlock_profile;
pub mod seccomp;
pub mod vfs;

pub use bwrap::{
    BwrapConfig, BwrapOverlaySpec, BwrapPlan, BwrapProbe, MIN_SAFE_BWRAP_VERSION,
    SENSITIVE_HOME_REL_PATHS, SYSTEM_DBUS_SOCKET, SYSTEMD_PRIVATE_SOCKET, SensitiveHomeMode,
    UINPUT_DEV, build_bwrap_command, build_bwrap_plan, probe_bwrap, validate_bwrap_binary,
};
pub use error::SandboxError;
pub use landlock_profile::{
    FsAccess, FsRule, HARD_REQUIREMENT_ABI, HIGHEST_SUPPORTED_ABI, LandlockEnforcement,
    LandlockProfile, LandlockReport, LandlockStrategy, PortPermission, apply_landlock_profile,
    query_host_landlock_abi, validate_landlock_profile,
};
pub use seccomp::{
    SeccompProfileKind, apply_seccomp_filter, apply_seccomp_filter_all_threads,
    build_seccomp_filter, current_target_arch, default_allowlist,
};
pub use vfs::{
    BackendProbe, BackendSelection, HostFsType, KERNEL_OVERLAYFS_SAFE_OPTS, KernelVersion,
    MIN_SAFE_FUSE_OVERLAYFS, MIN_SAFE_XFS_REFLINK_KERNEL, VfsBackend, VfsLayerId, VfsLayerMode,
    VfsMountSession, VfsSpec6Layer, build_kernel_overlayfs_opts, current_kernel_version,
    detect_fs_type, is_xfs_reflink_safe, parse_kernel_version, parse_semver_triplet,
    probe_fuse_overlayfs_version, safe_overlay_arg, select_vfs_backend,
    validate_fuse_overlayfs_version,
};
