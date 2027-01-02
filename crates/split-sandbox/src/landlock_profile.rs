// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Landlock LSM profiler using `landlock = "0.4.8"`.
//!
//! Strategy (Section 6.3 of Handler Rework spec):
//! - `LandlockStrategy::HardRequirement` -> `CompatLevel::HardRequirement` + `ABI::V1`
//!   (filesystem rules are strictly enforced; unsupported kernels fail closed).
//! - `LandlockStrategy::BestEffort` -> `CompatLevel::BestEffort` + `ABI::V10`
//!   (highest ABI supported by `landlock 0.4.8`: TCP `BindTcp`/`ConnectTcp` on ABI v4+,
//!   scopes on ABI v6+, UDP `BindUdp`/`ConnectSendUdp` on ABI v10+).
//!
//! NOTE: `Scope::AbstractUnixSocket` defaults to `false` because it blocks abstract X11 sockets
//! (`@/tmp/.X11-unix/X*`) created outside the container by `gamescope` / Xwayland.

use crate::error::SandboxError;
use landlock::{
    ABI, Access, AccessFs, AccessNet, BitFlags, CompatLevel, Compatible, NetPort, PathBeneath,
    PathFd, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope,
};
use serde::{Deserialize, Serialize};
use split_handler_spec::{PortRule, Protocol};
use rustix::fd::AsRawFd;
use std::os::fd::AsFd;
use std::path::{Component, PathBuf};

/// Strict baseline ABI for `CompatLevel::HardRequirement`.
pub const HARD_REQUIREMENT_ABI: ABI = ABI::V1;

/// Highest ABI supported by `landlock = "0.4.8"` (Linux 7.2+, TCP v4+, UDP v10+).
pub const HIGHEST_SUPPORTED_ABI: ABI = ABI::V10;

const LANDLOCK_CREATE_RULESET_VERSION: libc::c_uint = 1;

/// Landlock compatibility enforcement mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LandlockStrategy {
    /// Enforces `ABI::V1` with `CompatLevel::HardRequirement` (fails closed if unavailable).
    HardRequirement,
    /// Enforces up to `ABI::V10` with `CompatLevel::BestEffort` (gracefully degrades on older kernels).
    BestEffort,
}

impl LandlockStrategy {
    #[must_use]
    pub const fn target_abi(self) -> ABI {
        match self {
            Self::HardRequirement => HARD_REQUIREMENT_ABI,
            Self::BestEffort => HIGHEST_SUPPORTED_ABI,
        }
    }

    #[must_use]
    pub const fn compat_level(self) -> CompatLevel {
        match self {
            Self::HardRequirement => CompatLevel::HardRequirement,
            Self::BestEffort => CompatLevel::BestEffort,
        }
    }
}

/// High-level filesystem access permission for a Landlock path rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FsAccess {
    ReadOnly,
    ReadExec,
    ReadWrite,
    ReadWriteExec,
}

impl FsAccess {
    #[must_use]
    pub fn to_access_fs(self, abi: ABI) -> BitFlags<AccessFs> {
        match self {
            Self::ReadOnly => AccessFs::ReadFile | AccessFs::ReadDir,
            Self::ReadExec => AccessFs::from_read(abi),
            Self::ReadWrite => {
                (AccessFs::from_all(abi)) & !(AccessFs::Execute)
            }
            Self::ReadWriteExec => AccessFs::from_all(abi),
        }
    }
}

/// Path rule granted inside the Landlock domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsRule {
    pub path: PathBuf,
    pub access: FsAccess,
}

/// Explicit TCP/UDP port rule granted when network restriction is active (`ABI v4+` TCP, `v10+` UDP).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortPermission {
    pub proto: Protocol,
    pub port: u16,
    pub allow_bind: bool,
    pub allow_connect: bool,
}

impl PortPermission {
    #[must_use]
    pub const fn from_port_rule(rule: PortRule) -> Self {
        Self {
            proto: rule.proto,
            port: rule.port,
            allow_bind: rule.allow_bind,
            allow_connect: rule.allow_connect,
        }
    }

    #[must_use]
    pub fn to_access_net(self) -> BitFlags<AccessNet> {
        let mut flags = BitFlags::EMPTY;
        match self.proto {
            Protocol::Tcp => {
                if self.allow_bind {
                    flags |= AccessNet::BindTcp;
                }
                if self.allow_connect {
                    flags |= AccessNet::ConnectTcp;
                }
            }
            Protocol::Udp => {
                if self.allow_bind {
                    flags |= AccessNet::BindUdp;
                }
                if self.allow_connect {
                    flags |= AccessNet::ConnectSendUdp;
                }
            }
        }
        flags
    }
}

/// Complete Landlock confinement profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandlockProfile {
    pub strategy: LandlockStrategy,
    pub fs_rules: Vec<FsRule>,
    pub restrict_network: bool,
    pub port_rules: Vec<PortPermission>,
    /// Confine cross-domain signals (`ABI v6+`).
    pub scope_signal: bool,
    /// Opt-in abstract Unix socket scoping (`ABI v6+`); disabled by default for X11/gamescope.
    pub scope_abstract_unix_socket: bool,
}

impl LandlockProfile {
    /// Builds a minimal slot profile that grants read-only access to Layers 0–3 and write access
    /// only to Layer 4 (saves) and Layer 5 (tmp), leaving `/etc` and `~/.ssh` ungranted.
    #[must_use]
    pub fn for_slot(
        strategy: LandlockStrategy,
        ro_paths: impl IntoIterator<Item = PathBuf>,
        rw_paths: impl IntoIterator<Item = PathBuf>,
        allowed_ports: impl IntoIterator<Item = PortRule>,
    ) -> Self {
        let mut fs_rules = Vec::new();
        for p in ro_paths {
            fs_rules.push(FsRule {
                path: p,
                access: FsAccess::ReadExec,
            });
        }
        for p in rw_paths {
            fs_rules.push(FsRule {
                path: p,
                access: FsAccess::ReadWrite,
            });
        }
        let port_rules: Vec<PortPermission> = allowed_ports
            .into_iter()
            .map(PortPermission::from_port_rule)
            .collect();
        Self {
            strategy,
            fs_rules,
            restrict_network: true,
            port_rules,
            scope_signal: true,
            scope_abstract_unix_socket: false,
        }
    }
}

/// Enforcement outcome reported by `apply_landlock_profile`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LandlockEnforcement {
    FullyEnforced,
    PartiallyEnforced,
    NotEnforced,
}

/// Structured result of applying a `LandlockProfile` to the calling thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandlockReport {
    pub requested_abi: u32,
    pub host_abi: Option<u32>,
    pub compat_level: &'static str,
    pub enforcement: LandlockEnforcement,
    pub no_new_privs: bool,
    pub applied_fs_rules: usize,
    pub applied_port_rules: usize,
    pub tcp_rules_requested: bool,
    pub udp_rules_requested: bool,
}

/// Queries the running kernel's Landlock ABI version (returns `None` if unsupported).
#[must_use]
pub fn query_host_landlock_abi() -> Option<u32> {
    let ver = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<libc::c_void>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    if ver > 0 {
        u32::try_from(ver).ok()
    } else {
        None
    }
}

/// Validates a `LandlockProfile` without issuing any syscalls.
pub fn validate_landlock_profile(profile: &LandlockProfile) -> Result<(), SandboxError> {
    for (i, rule) in profile.fs_rules.iter().enumerate() {
        let s = rule.path.to_str().ok_or_else(|| {
            SandboxError::InvalidConfig(format!("landlock fs_rules[{i}] is not valid UTF-8"))
        })?;
        if s.is_empty() || s.contains('\0') || !rule.path.is_absolute() {
            return Err(SandboxError::InvalidConfig(format!(
                "landlock fs_rules[{i}] must be a non-empty absolute path: `{s}`"
            )));
        }
        if rule
            .path
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(SandboxError::InvalidConfig(format!(
                "landlock fs_rules[{i}] must not contain `..`: `{s}`"
            )));
        }
    }
    Ok(())
}

/// Applies the Landlock profile to the calling thread.
///
/// Paths not listed in `profile.fs_rules` (such as `/etc` or `~/.ssh`) will fail with `EACCES`.
/// When `restrict_network` is active under `BestEffort`, TCP ports (ABI v4+) and UDP ports
/// (ABI v10+) not listed in `profile.port_rules` will fail with `EACCES`.
pub fn apply_landlock_profile(profile: &LandlockProfile) -> Result<LandlockReport, SandboxError> {
    validate_landlock_profile(profile)?;
    let target_abi = profile.strategy.target_abi();
    let compat = profile.strategy.compat_level();
    let host_abi = query_host_landlock_abi();

    let compat_label = match compat {
        CompatLevel::HardRequirement => "hard_requirement",
        CompatLevel::BestEffort => "best_effort",
        CompatLevel::SoftRequirement => "soft_requirement",
    };

    let mut ruleset = Ruleset::default().set_compatibility(compat);
    ruleset = ruleset
        .handle_access(AccessFs::from_all(target_abi))
        .map_err(|e| SandboxError::Landlock(format!("handle_access(fs) failed: {e}")))?;

    let handles_net =
        profile.restrict_network && matches!(profile.strategy, LandlockStrategy::BestEffort);
    // HardRequirement must not silently drop requested port rules when the
    // ABI/strategy cannot handle network restrictions.
    if matches!(compat, CompatLevel::HardRequirement)
        && profile.restrict_network
        && !handles_net
    {
        return Err(SandboxError::Landlock(
            "HardRequirement cannot enforce requested port_rules without network handling".to_owned(),
        ));
    }
    if handles_net {
        ruleset = ruleset
            .handle_access(AccessNet::from_all(target_abi))
            .map_err(|e| SandboxError::Landlock(format!("handle_access(net) failed: {e}")))?;
    }

    if matches!(profile.strategy, LandlockStrategy::BestEffort) {
        if profile.scope_signal {
            ruleset = ruleset
                .scope(Scope::Signal)
                .map_err(|e| SandboxError::Landlock(format!("scope(signal) failed: {e}")))?;
        }
        if profile.scope_abstract_unix_socket {
            ruleset = ruleset
                .scope(Scope::AbstractUnixSocket)
                .map_err(|e| {
                    SandboxError::Landlock(format!("scope(abstract_unix_socket) failed: {e}"))
                })?;
        }
    }

    let mut created = ruleset
        .create()
        .map_err(|e| SandboxError::Landlock(format!("ruleset create() failed: {e}")))?;

    let mut applied_fs_rules = 0usize;
    for rule in &profile.fs_rules {
        // Open the descriptor first, then fstat it: no path re-lookup between
        // the type check and the rule (TOCTOU).
        let fd = match PathFd::new(&rule.path) {
            Ok(fd) => fd,
            Err(e) if matches!(profile.strategy, LandlockStrategy::BestEffort) => {
                let not_found = matches!(
                    &e,
                    landlock::PathFdError::OpenCall { source, .. }
                        if source.kind() == std::io::ErrorKind::NotFound
                );
                if not_found {
                    continue;
                }
                return Err(SandboxError::Landlock(format!(
                    "PathFd({}) failed: {e}", rule.path.display()
                )));
            }
            Err(e) => {
                return Err(SandboxError::Landlock(format!(
                    "PathFd({}) failed: {e}", rule.path.display()
                )));
            }
        };
        // SAFETY: `fd.as_fd()` is a live descriptor owned by `fd`.
        let mut stat = unsafe { std::mem::zeroed::<libc::stat>() };
        let is_dir = unsafe { libc::fstat(fd.as_fd().as_raw_fd(), &mut stat) } == 0
            && (stat.st_mode & libc::S_IFMT) == libc::S_IFDIR;
        let mut rights = rule.access.to_access_fs(target_abi);
        if !is_dir {
            rights &= AccessFs::from_file(target_abi);
        }
        created = created
            .add_rule(PathBeneath::new(fd, rights))
            .map_err(|e| {
                SandboxError::Landlock(format!("add_rule({}) failed: {e}", rule.path.display()))
            })?;
        applied_fs_rules += 1;
    }

    let mut applied_port_rules = 0usize;
    let mut tcp_rules_requested = false;
    let mut udp_rules_requested = false;
    for pr in &profile.port_rules {
        match pr.proto {
            Protocol::Tcp => tcp_rules_requested = true,
            Protocol::Udp => udp_rules_requested = true,
        }
        if !handles_net {
            continue;
        }
        let bits = pr.to_access_net();
        if bits.is_empty() {
            continue;
        }
        created = created
            .add_rule(NetPort::new(pr.port, bits))
            .map_err(|e| SandboxError::Landlock(format!("add_rule(port {}) failed: {e}", pr.port)))?;
        applied_port_rules += 1;
    }

    let status = created
        .no_new_privs(true)
        .restrict_self()
        .map_err(|e| SandboxError::Landlock(format!("restrict_self() failed: {e}")))?;

    let enforcement = match status.ruleset {
        RulesetStatus::FullyEnforced => LandlockEnforcement::FullyEnforced,
        RulesetStatus::PartiallyEnforced => LandlockEnforcement::PartiallyEnforced,
        RulesetStatus::NotEnforced => LandlockEnforcement::NotEnforced,
    };

    Ok(LandlockReport {
        requested_abi: target_abi as u32,
        host_abi,
        compat_level: compat_label,
        enforcement,
        no_new_privs: status.no_new_privs,
        applied_fs_rules,
        applied_port_rules,
        tcp_rules_requested,
        udp_rules_requested,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_requirement_restrict_network_without_ports_fails_closed() {
        let profile = LandlockProfile {
            strategy: LandlockStrategy::HardRequirement,
            fs_rules: Vec::new(),
            restrict_network: true,
            port_rules: Vec::new(),
            scope_signal: false,
            scope_abstract_unix_socket: false,
        };
        assert!(apply_landlock_profile(&profile).is_err());
    }
}
