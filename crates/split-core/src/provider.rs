// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `[needs]` provider ladder, rootless `pasta` isolation priority (`DECISIONS.md` #5),
//! `gbe_fork` artifact hints (never bundled), and deterministic per-seat identity/HWID.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use split_handler_spec::{
    ErrorCode, HwidMode, NetworkMode, NetworkStrategy, Protocol, RecipeV2, RunnerKind,
    SingleInstanceLock, SteamIdMode,
};

use crate::run::doctor::SystemDoctorReport;
use crate::run::prefix::stable_steamid;
use crate::sha256::sha256_hex;
use crate::status::which;
use crate::sysutil::{base_dir, resolve_goldberg_root};
use crate::validate::valid_steamid64;

/// Current reference `passt`/`pasta` release invoked strictly as an external process.
pub const PASTA_REF_VERSION: &str = "2026_12_23.4f22a85";
/// Upstream license of `passt`/`pasta` (external process only; never linked or bundled).
pub const PASTA_LICENSE: &str = "GPL-2.0-or-later AND BSD-3-Clause";
/// Default DNS forwarder address used with rootless `pasta`.
pub const DEFAULT_PASTA_DNS_FORWARD: &str = "169.254.1.1";

/// Reference `gbe_fork` tag (no emulator binaries are bundled in SplitGames).
pub const GBE_FORK_REF_TAG: &str = "release-2026_09_27";
/// Reference Windows/Proton `gbe_fork` asset targeted by user-side fetch.
pub const GBE_FORK_WIN_ASSET: &str = "emu-win-release-vs22.7z";
/// Architecture of the `release-2026_09_27` Linux archive in `gbe_fork` (ARM, not x86_64).
pub const GBE_FORK_LINUX_REF_ARCH: &str = "arm";
/// Upstream license of `Detanup01/gbe_fork`.
pub const GBE_FORK_LICENSE: &str = "LGPL-3.0-or-later";

/// Canonical least-privileged-first provider ladder (Handler Rework Section 3 #3 / P1-04).
pub const PROVIDER_LADDER: [NetworkStrategy; 8] = [
    NetworkStrategy::NativeLan,
    NetworkStrategy::GbeForkRegular,
    NetworkStrategy::GbeForkExperimental,
    NetworkStrategy::ColdClientLoader,
    NetworkStrategy::EosNemirtingas,
    NetworkStrategy::GogGalaxy,
    NetworkStrategy::DedicatedSidecar,
    NetworkStrategy::SplitNetns,
];

/// Returns the privilege/complexity rank of a network strategy on the ladder.
pub const fn ladder_rank(strategy: NetworkStrategy) -> u8 {
    match strategy {
        NetworkStrategy::NativeLan => 0,
        NetworkStrategy::GbeForkRegular => 1,
        NetworkStrategy::GbeForkExperimental => 2,
        NetworkStrategy::ColdClientLoader => 3,
        NetworkStrategy::EosNemirtingas => 4,
        NetworkStrategy::GogGalaxy => 5,
        NetworkStrategy::DedicatedSidecar => 6,
        NetworkStrategy::SplitNetns => 7,
        NetworkStrategy::Relay => 8,
        NetworkStrategy::HybridOnline => 9,
    }
}

/// Canonical CLI/env identifier for a [`NetworkStrategy`].
pub const fn strategy_id(strategy: NetworkStrategy) -> &'static str {
    match strategy {
        NetworkStrategy::NativeLan => "native-lan",
        NetworkStrategy::GbeForkRegular => "gbe-fork-regular",
        NetworkStrategy::GbeForkExperimental => "gbe-fork-experimental",
        NetworkStrategy::ColdClientLoader => "cold-client-loader",
        NetworkStrategy::EosNemirtingas => "eos-nemirtingas",
        NetworkStrategy::GogGalaxy => "gog-galaxy",
        NetworkStrategy::DedicatedSidecar => "dedicated-sidecar",
        NetworkStrategy::SplitNetns => "split-netns",
        NetworkStrategy::Relay => "relay",
        NetworkStrategy::HybridOnline => "hybrid-online",
    }
}

/// Parses a kebab-case provider name into a [`NetworkStrategy`].
pub fn parse_strategy_id(raw: &str) -> Option<NetworkStrategy> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "native-lan" | "native" => Some(NetworkStrategy::NativeLan),
        "gbe-fork-regular" | "gbe-regular" | "goldberg-regular" => {
            Some(NetworkStrategy::GbeForkRegular)
        }
        "gbe-fork-experimental" | "gbe-experimental" | "goldberg-experimental" => {
            Some(NetworkStrategy::GbeForkExperimental)
        }
        "cold-client-loader" | "coldclient" | "gbe-coldclient" => {
            Some(NetworkStrategy::ColdClientLoader)
        }
        "eos-nemirtingas" | "eos" | "nemirtingas" => Some(NetworkStrategy::EosNemirtingas),
        "gog-galaxy" | "galaxy" | "gog" => Some(NetworkStrategy::GogGalaxy),
        "dedicated-sidecar" | "sidecar" => Some(NetworkStrategy::DedicatedSidecar),
        "split-netns" | "netns" => Some(NetworkStrategy::SplitNetns),
        "relay" => Some(NetworkStrategy::Relay),
        "hybrid-online" => Some(NetworkStrategy::HybridOnline),
        _ => None,
    }
}

/// Network namespace isolation backend selected per `DECISIONS.md` #5 (`0 sudo` default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetIsolationBackend {
    #[default]
    None,
    /// Rootless `pasta` invoked strictly as an external `Command` process (default when isolating).
    Pasta,
    /// Legacy opt-in `split-netexec` + `split-lan-relay` mode (never selected automatically).
    LegacySplitNetns,
}

impl NetIsolationBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pasta => "pasta",
            Self::LegacySplitNetns => "split-netns",
        }
    }
}

impl fmt::Display for NetIsolationBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Non-bundled artifact reference hint for `gbe_fork` providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GbeArtifactHint {
    pub tag: String,
    pub asset: String,
    pub target_platform: String,
    pub compatible: bool,
    pub bundled: bool,
    pub license: String,
    pub warning: Option<String>,
}

/// Builds a reference-only `gbe_fork` artifact hint (never embeds binaries).
pub fn gbe_fork_artifact_hint(
    strategy: NetworkStrategy,
    runner: RunnerKind,
    host_arch: &str,
) -> Option<GbeArtifactHint> {
    if !matches!(
        strategy,
        NetworkStrategy::GbeForkRegular
            | NetworkStrategy::GbeForkExperimental
            | NetworkStrategy::ColdClientLoader
    ) {
        return None;
    }

    match runner {
        RunnerKind::Umu => Some(GbeArtifactHint {
            tag: GBE_FORK_REF_TAG.to_string(),
            asset: GBE_FORK_WIN_ASSET.to_string(),
            target_platform: "windows-proton".to_string(),
            compatible: true,
            bundled: false,
            license: GBE_FORK_LICENSE.to_string(),
            warning: None,
        }),
        RunnerKind::NativeLinux => {
            let is_arm = matches!(
                host_arch.to_ascii_lowercase().as_str(),
                "aarch64" | "arm64" | "arm" | "armv7l"
            );
            let warning = (!is_arm).then(|| {
                format!(
                    "gbe_fork {GBE_FORK_REF_TAG} Linux release archive is ARM ({GBE_FORK_LINUX_REF_ARCH}), \
                     not {host_arch}; supply an x86_64 build separately or use Proton/Windows ({GBE_FORK_WIN_ASSET})."
                )
            });
            Some(GbeArtifactHint {
                tag: GBE_FORK_REF_TAG.to_string(),
                asset: format!("linux-{GBE_FORK_LINUX_REF_ARCH}"),
                target_platform: format!("linux-{host_arch}"),
                compatible: is_arm,
                bundled: false,
                license: GBE_FORK_LICENSE.to_string(),
                warning,
            })
        }
        RunnerKind::Emulator => Some(GbeArtifactHint {
            tag: GBE_FORK_REF_TAG.to_string(),
            asset: GBE_FORK_WIN_ASSET.to_string(),
            target_platform: "emulator".to_string(),
            compatible: true,
            bundled: false,
            license: GBE_FORK_LICENSE.to_string(),
            warning: None,
        }),
    }
}

/// Host/cache availability snapshot consumed by the `[needs]` provider ladder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderAvailability {
    pub gbe_regular_win: bool,
    pub gbe_experimental_win: bool,
    pub gbe_regular_linux: bool,
    pub gbe_experimental_linux: bool,
    pub cold_client_loader: bool,
    pub eos_nemirtingas: bool,
    pub gog_galaxy: bool,
    pub dedicated_sidecar: bool,
    pub pasta_bin: Option<PathBuf>,
    pub pasta_version: Option<String>,
    pub legacy_netns_available: bool,
    /// Must be explicitly enabled (`DECISIONS.md` #5: `split-netns` is legacy opt-in only).
    pub legacy_netns_opt_in: bool,
    pub host_arch: String,
}

impl Default for ProviderAvailability {
    fn default() -> Self {
        Self {
            gbe_regular_win: false,
            gbe_experimental_win: false,
            gbe_regular_linux: false,
            gbe_experimental_linux: false,
            cold_client_loader: false,
            eos_nemirtingas: false,
            gog_galaxy: false,
            dedicated_sidecar: false,
            pasta_bin: None,
            pasta_version: None,
            legacy_netns_available: false,
            legacy_netns_opt_in: false,
            host_arch: std::env::consts::ARCH.to_string(),
        }
    }
}

impl ProviderAvailability {
    /// Detects installed provider artifacts and `pasta`/`netns` availability without side effects.
    pub fn detect(doctor: &SystemDoctorReport, legacy_netns_opt_in: bool) -> Self {
        let gb = resolve_goldberg_root();
        let base = base_dir();
        let pasta_bin = which("pasta");
        let has_pasta = pasta_bin.is_some() || doctor.pasta_version.is_some();

        let gbe_exp_win = gb.join("steamclient_experimental").is_dir()
            || gb.join("experimental/x64/steam_api64.dll").is_file()
            || gb.join("experimental/steam_api64.dll").is_file();
        let gbe_reg_win = gb.join("regular/x64/steam_api64.dll").is_file()
            || gb.join("regular/steam_api64.dll").is_file()
            || gb.join("nucleus").is_dir();
        let gbe_reg_linux = gb.join("releaselinux/regular/x64/libsteam_api.so").is_file()
            || gb.join("releaselinux/regular/libsteam_api.so").is_file();
        let gbe_exp_linux = gb
            .join("releaselinux/experimental/x64/libsteam_api.so")
            .is_file()
            || gb.join("releaselinux/experimental/libsteam_api.so").is_file();
        let cold_client_loader = gb
            .join("steamclient_experimental/steamclient_loader_x64.exe")
            .is_file()
            || gb
                .join("steamclient_experimental/steamclient_loader.exe")
                .is_file()
            || gb.join("coldclient/ColdClientLoader.ini").is_file()
            || gb.join("steamclient_experimental/ColdClientLoader.ini").is_file();
        let eos_nemirtingas = base.join("eos").is_dir() || base.join("nemirtingas").is_dir();
        let gog_galaxy = base.join("galaxy").is_dir() || base.join("nemirtingas-galaxy").is_dir();
        let dedicated_sidecar = base.join("sidecars").is_dir();

        Self {
            gbe_regular_win: gbe_reg_win,
            gbe_experimental_win: gbe_exp_win,
            gbe_regular_linux: gbe_reg_linux,
            gbe_experimental_linux: gbe_exp_linux,
            cold_client_loader,
            eos_nemirtingas,
            gog_galaxy,
            dedicated_sidecar,
            pasta_bin: if has_pasta {
                pasta_bin.or_else(|| Some(PathBuf::from("pasta")))
            } else {
                None
            },
            pasta_version: doctor.pasta_version.clone(),
            legacy_netns_available: doctor.netns,
            legacy_netns_opt_in,
            host_arch: std::env::consts::ARCH.to_string(),
        }
    }

    pub fn has_pasta(&self) -> bool {
        self.pasta_bin.is_some() || self.pasta_version.is_some()
    }
}

/// Evaluation record for a single ladder candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCandidateStatus {
    pub strategy: NetworkStrategy,
    pub eligible: bool,
    pub available: bool,
    pub reason: String,
}

/// Result of resolving a recipe's `[needs]` against the provider ladder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSelection {
    pub provider: NetworkStrategy,
    pub isolation: NetIsolationBackend,
    pub external_pasta_bin: Option<PathBuf>,
    pub gbe_artifact_hint: Option<GbeArtifactHint>,
    pub provider_available_locally: bool,
    pub reason: String,
    pub candidates_evaluated: Vec<ProviderCandidateStatus>,
    pub warnings: Vec<String>,
}

/// Error returned when no valid provider or isolation backend satisfies `[needs]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderError {
    pub code: ErrorCode,
    pub message: String,
    pub suggestion: Option<String>,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderError {}

fn allowed_by_network_mode(strategy: NetworkStrategy, mode: NetworkMode) -> bool {
    match mode {
        NetworkMode::None | NetworkMode::Loopback => {
            matches!(strategy, NetworkStrategy::NativeLan)
        }
        NetworkMode::Lan => !matches!(
            strategy,
            NetworkStrategy::SplitNetns | NetworkStrategy::Relay | NetworkStrategy::HybridOnline
        ),
        NetworkMode::VirtualLanOnly => !matches!(
            strategy,
            NetworkStrategy::Relay | NetworkStrategy::HybridOnline
        ),
        NetworkMode::Internet => true,
    }
}

fn check_artifact_available(
    strategy: NetworkStrategy,
    runner: RunnerKind,
    avail: &ProviderAvailability,
) -> (bool, &'static str) {
    match strategy {
        NetworkStrategy::NativeLan => (true, "built-in host/loopback LAN"),
        NetworkStrategy::GbeForkRegular => match runner {
            RunnerKind::NativeLinux => {
                if avail.gbe_regular_linux {
                    (true, "gbe_fork regular Linux SO present")
                } else {
                    (false, "gbe_fork regular Linux SO missing from local cache")
                }
            }
            _ => {
                if avail.gbe_regular_win {
                    (true, "gbe_fork regular Windows DLL present")
                } else {
                    (false, "gbe_fork regular Windows DLL missing from local cache")
                }
            }
        },
        NetworkStrategy::GbeForkExperimental => match runner {
            RunnerKind::NativeLinux => {
                if avail.gbe_experimental_linux {
                    (true, "gbe_fork experimental Linux SO present")
                } else {
                    (false, "gbe_fork experimental Linux SO missing from local cache")
                }
            }
            _ => {
                if avail.gbe_experimental_win {
                    (true, "gbe_fork experimental Windows DLL present")
                } else {
                    (false, "gbe_fork experimental Windows DLL missing from local cache")
                }
            }
        },
        NetworkStrategy::ColdClientLoader => {
            if runner == RunnerKind::NativeLinux {
                (false, "ColdClientLoader is Windows/Proton-only")
            } else if avail.cold_client_loader {
                (true, "ColdClientLoader present")
            } else {
                (false, "ColdClientLoader missing from local cache")
            }
        }
        NetworkStrategy::EosNemirtingas => {
            if avail.eos_nemirtingas {
                (true, "Nemirtingas EOS emulator present")
            } else {
                (false, "Nemirtingas EOS emulator missing from local cache")
            }
        }
        NetworkStrategy::GogGalaxy => {
            if avail.gog_galaxy {
                (true, "Nemirtingas GOG Galaxy emulator present")
            } else {
                (false, "Nemirtingas GOG Galaxy emulator missing from local cache")
            }
        }
        NetworkStrategy::DedicatedSidecar => {
            if avail.dedicated_sidecar {
                (true, "dedicated sidecar directory present")
            } else {
                (false, "dedicated sidecar missing from local cache")
            }
        }
        NetworkStrategy::SplitNetns => {
            if !avail.legacy_netns_opt_in {
                (false, "legacy split-netns requires explicit opt-in (DECISIONS.md #5)")
            } else if !avail.legacy_netns_available {
                (false, "legacy /run/netns/split-p* namespaces not available")
            } else {
                (true, "legacy split-netns opted in and ready")
            }
        }
        NetworkStrategy::Relay => (false, "relay backend is not active in Faz 1"),
        NetworkStrategy::HybridOnline => (false, "hybrid-online backend is not active in Faz 1"),
    }
}

fn candidate_list(recipe: &RecipeV2) -> Vec<NetworkStrategy> {
    let declared = &recipe.network.strategy;
    let is_implicit_default =
        declared.is_empty() || declared.as_slice() == [NetworkStrategy::NativeLan];

    let mut cands = if is_implicit_default && recipe.needs.distinct_identity {
        // Expand to the canonical ladder when `[needs]` requires distinct per-seat identity.
        PROVIDER_LADDER.to_vec()
    } else if declared.is_empty() {
        vec![NetworkStrategy::NativeLan]
    } else {
        declared.clone()
    };
    cands.sort_by_key(|&s| ladder_rank(s));
    cands.dedup();
    cands
}

fn needs_net_isolation(recipe: &RecipeV2, selected: NetworkStrategy) -> bool {
    matches!(recipe.capabilities.network, NetworkMode::VirtualLanOnly)
        || selected == NetworkStrategy::SplitNetns
        || (recipe.needs.single_instance_lock == SingleInstanceLock::Bypass
            && recipe.needs.lan_discovery.is_some())
}

fn resolve_isolation(
    recipe: &RecipeV2,
    selected: NetworkStrategy,
    avail: &ProviderAvailability,
    strict: bool,
    warnings: &mut Vec<String>,
) -> Result<(NetIsolationBackend, Option<PathBuf>), ProviderError> {
    if !needs_net_isolation(recipe, selected) {
        return Ok((NetIsolationBackend::None, None));
    }

    if selected == NetworkStrategy::SplitNetns {
        if avail.legacy_netns_opt_in && avail.legacy_netns_available {
            warnings.push(
                "Using opt-in legacy split-netns (split-netexec + split-lan-relay); \
                 prefer rootless pasta (DECISIONS.md #5)."
                    .to_string(),
            );
            return Ok((NetIsolationBackend::LegacySplitNetns, None));
        }
        if strict {
            return Err(ProviderError {
                code: ErrorCode::NetnsFailed,
                message: "Legacy split-netns is opt-in only and not enabled/ready.".to_string(),
                suggestion: Some(format!(
                    "Install pasta (passt >= {PASTA_REF_VERSION}) for rootless isolation or pass --legacy-netns."
                )),
            });
        }
        warnings.push(
            "split-netns requested without opt-in; refusing automatic legacy netns activation."
                .to_string(),
        );
        return Ok((NetIsolationBackend::None, None));
    }

    // Rootless `pasta` always takes priority over legacy `split-netns` (DECISIONS.md #5).
    if avail.has_pasta() {
        let bin = avail
            .pasta_bin
            .clone()
            .unwrap_or_else(|| PathBuf::from("pasta"));
        if let Some(lan) = &recipe.needs.lan_discovery
            && lan.protocol == Protocol::Udp
        {
            warnings.push(format!(
                "Rootless pasta ({PASTA_LICENSE}, external Command) selected for UDP discovery ports {:?}; \
                 verify lobby compatibility or opt into --legacy-netns if UDP broadcasts fail.",
                lan.ports
            ));
        }
        return Ok((NetIsolationBackend::Pasta, Some(bin)));
    }

    if avail.legacy_netns_opt_in && avail.legacy_netns_available {
        warnings.push(
            "pasta not found; falling back to opt-in legacy split-netns (split-netexec + split-lan-relay)."
                .to_string(),
        );
        return Ok((NetIsolationBackend::LegacySplitNetns, None));
    }

    if strict {
        let hint = if avail.legacy_netns_available {
            format!(
                "Install pasta (passt >= {PASTA_REF_VERSION}) for 0-sudo isolation, \
                 or explicitly pass --legacy-netns to use existing split-p* namespaces."
            )
        } else {
            format!("Install pasta (passt >= {PASTA_REF_VERSION}) for rootless network isolation.")
        };
        return Err(ProviderError {
            code: ErrorCode::NetnsFailed,
            message: "Network isolation requested, but rootless pasta is not installed and legacy split-netns is not opted in."
                .to_string(),
            suggestion: Some(hint),
        });
    }

    warnings.push(format!(
        "Rootless pasta is not installed (ref passt {PASTA_REF_VERSION}, {PASTA_LICENSE}); \
         install pasta before launch (legacy split-netns remains opt-in only)."
    ));
    Ok((NetIsolationBackend::None, None))
}

/// Evaluates a single ladder candidate against `[needs]`/`[capabilities]` and
/// local artifact availability, using the same rules as [`select_provider`].
pub fn evaluate_provider_candidate(
    strategy: NetworkStrategy,
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
) -> ProviderCandidateStatus {
    if !allowed_by_network_mode(strategy, recipe.capabilities.network) {
        return ProviderCandidateStatus {
            strategy,
            eligible: false,
            available: false,
            reason: format!(
                "exceeds capabilities.network ({:?})",
                recipe.capabilities.network
            ),
        };
    }
    if strategy == NetworkStrategy::NativeLan && recipe.needs.distinct_identity {
        return ProviderCandidateStatus {
            strategy,
            eligible: false,
            available: true,
            reason: "needs.distinct_identity requires an identity-providing backend"
                .to_string(),
        };
    }
    if strategy == NetworkStrategy::SplitNetns && !avail.legacy_netns_opt_in {
        return ProviderCandidateStatus {
            strategy,
            eligible: false,
            available: avail.legacy_netns_available,
            reason: "legacy split-netns is opt-in only (DECISIONS.md #5)".to_string(),
        };
    }
    if strategy == NetworkStrategy::ColdClientLoader
        && recipe.launch.runner == RunnerKind::NativeLinux
    {
        return ProviderCandidateStatus {
            strategy,
            eligible: false,
            available: false,
            reason: "ColdClientLoader is Windows/Proton-only".to_string(),
        };
    }
    let (available, art_reason) = check_artifact_available(strategy, recipe.launch.runner, avail);
    ProviderCandidateStatus {
        strategy,
        eligible: true,
        available,
        reason: art_reason.to_string(),
    }
}

fn select_provider_inner(
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
    strict: bool,
) -> Result<ProviderSelection, ProviderError> {
    let candidates = candidate_list(recipe);
    let mut evaluated = Vec::with_capacity(candidates.len());
    let mut chosen_available: Option<(NetworkStrategy, String)> = None;
    let mut chosen_planned: Option<(NetworkStrategy, String)> = None;

    for &strategy in &candidates {
        let status = evaluate_provider_candidate(strategy, recipe, avail);
        if status.eligible {
            if status.available && chosen_available.is_none() {
                chosen_available = Some((strategy, status.reason.clone()));
            }
            if chosen_planned.is_none() {
                chosen_planned = Some((strategy, status.reason.clone()));
            }
        }
        evaluated.push(status);
    }

    let (provider, provider_available_locally, mut reason) = if let Some((s, r)) = chosen_available {
        (s, true, r)
    } else if !strict
        && let Some((s, r)) = chosen_planned
    {
        (s, false, r)
    } else {
        let only_legacy_blocked = !candidates.is_empty()
            && candidates.contains(&NetworkStrategy::SplitNetns)
            && !avail.legacy_netns_opt_in
            && chosen_planned.is_none();
        let code = if only_legacy_blocked {
            ErrorCode::CapabilityDenied
        } else {
            ErrorCode::DependencyMissing
        };
        let msg = if only_legacy_blocked {
            "Recipe only permits legacy split-netns, which requires explicit opt-in (DECISIONS.md #5)."
                .to_string()
        } else {
            format!(
                "No available provider on the ladder satisfies [needs] for '{}' (network={:?}, distinct_identity={}).",
                recipe.meta.slug, recipe.capabilities.network, recipe.needs.distinct_identity
            )
        };
        return Err(ProviderError {
            code,
            message: msg,
            suggestion: Some(format!(
                "Fetch required emulator artifacts (e.g. gbe_fork {GBE_FORK_REF_TAG}/{GBE_FORK_WIN_ASSET} for Proton) or install pasta."
            )),
        });
    };

    let mut warnings = Vec::new();
    let gbe_artifact_hint = gbe_fork_artifact_hint(provider, recipe.launch.runner, &avail.host_arch);
    if let Some(hint) = &gbe_artifact_hint
        && let Some(w) = &hint.warning
    {
        warnings.push(w.clone());
    }
    if !provider_available_locally {
        reason = format!("{reason} (selected for offline plan)");
        warnings.push(format!(
            "Provider '{}' selected on ladder for plan, but local artifact is not cached yet.",
            strategy_id(provider)
        ));
    }

    let (isolation, external_pasta_bin) =
        resolve_isolation(recipe, provider, avail, strict, &mut warnings)?;

    Ok(ProviderSelection {
        provider,
        isolation,
        external_pasta_bin,
        gbe_artifact_hint,
        provider_available_locally,
        reason,
        candidates_evaluated: evaluated,
        warnings,
    })
}

/// Strictly selects a locally installed provider and isolation backend (launch/verify gate).
pub fn select_provider(
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
) -> Result<ProviderSelection, ProviderError> {
    select_provider_inner(recipe, avail, true)
}

/// Selects the least-privileged ladder provider for offline `plan.lock` compilation.
///
/// Prefers locally installed providers; when none are cached yet, picks the lowest-rank
/// non-legacy compatible candidate and records actionable warnings without ever enabling
/// legacy `split-netns` automatically.
pub fn plan_provider(
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
) -> Result<ProviderSelection, ProviderError> {
    select_provider_inner(recipe, avail, false)
}

/// Builds an external `pasta` `std::process::Command` attached to a target user/net namespace.
///
/// `pasta` (`GPL-2.0-or-later AND BSD-3-Clause`) is always invoked out-of-process and never linked.
pub fn build_pasta_command(
    pasta_bin: &Path,
    child_pid: u32,
    pid_file: &Path,
) -> Result<Command, ProviderError> {
    if child_pid < 2 {
        return Err(ProviderError {
            code: ErrorCode::NetnsFailed,
            message: format!("Invalid target PID for pasta: {child_pid} (expected >= 2)"),
            suggestion: None,
        });
    }
    let pid_file_s = pid_file.to_str().ok_or_else(|| ProviderError {
        code: ErrorCode::NetnsFailed,
        message: format!("Non-UTF-8 pasta pid file path: {}", pid_file.display()),
        suggestion: None,
    })?;
    if pid_file_s.is_empty()
        || pid_file_s.contains('\0')
        || !pid_file.is_absolute()
        || pid_file
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(ProviderError {
            code: ErrorCode::NetnsFailed,
            message: format!("Unsafe pasta pid file path: {pid_file_s:?}"),
            suggestion: Some("Use an absolute path without '..' components.".to_string()),
        });
    }

    let mut cmd = Command::new(pasta_bin);
    cmd.args([
        "--config-net",
        "--dns-forward",
        DEFAULT_PASTA_DNS_FORWARD,
        "--no-map-gw",
        "--pid",
        pid_file_s,
        "--userns",
        &format!("/proc/{child_pid}/ns/user"),
        "--netns",
        &format!("/proc/{child_pid}/ns/net"),
    ]);
    Ok(cmd)
}

/// Deterministic or per-session identity + optional `virtual_per_seat` HWID for a single seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatIdentity {
    /// 0-indexed seat number (`PlanLock` convention).
    pub seat: u8,
    /// 1-indexed slot number (`overlay_p<slot>`, `Player<slot>`).
    pub slot: u8,
    pub profile_name: String,
    pub steam_id64: u64,
    pub epic_id_hex32: String,
    pub epic_puid_hex32: String,
    pub galaxy_id: u64,
    pub hwid_mode: HwidMode,
    pub machine_guid: Option<String>,
    pub mac_address: Option<String>,
    pub hostname: Option<String>,
}

impl SeatIdentity {
    /// Exports non-secret seat identity and `virtual_per_seat` HWID variables into `env`.
    pub fn apply_env(&self, env: &mut BTreeMap<String, String>) {
        env.insert("SPLIT_SEAT_ID".to_string(), self.seat.to_string());
        env.insert("SPLIT_SEAT_SLOT".to_string(), self.slot.to_string());
        env.insert(
            "SPLIT_SEAT_STEAM_ID".to_string(),
            self.steam_id64.to_string(),
        );
        match self.hwid_mode {
            HwidMode::Host => {
                env.insert("SPLIT_SEAT_HWID_MODE".to_string(), "host".to_string());
            }
            HwidMode::VirtualPerSeat => {
                env.insert(
                    "SPLIT_SEAT_HWID_MODE".to_string(),
                    "virtual_per_seat".to_string(),
                );
                if let Some(guid) = &self.machine_guid {
                    env.insert("SPLIT_SEAT_MACHINE_GUID".to_string(), guid.clone());
                }
                if let Some(mac) = &self.mac_address {
                    env.insert("SPLIT_SEAT_MAC".to_string(), mac.clone());
                }
                if let Some(host) = &self.hostname {
                    env.insert("SPLIT_SEAT_HOSTNAME".to_string(), host.clone());
                }
            }
        }
    }
}

fn random_steam_id64() -> Result<u64, String> {
    let mut f =
        File::open("/dev/urandom").map_err(|e| format!("open /dev/urandom failed: {e}"))?;
    let mut buf = [0u8; 8];
    f.read_exact(&mut buf)
        .map_err(|e| format!("read /dev/urandom failed: {e}"))?;
    let n = u64::from_le_bytes(buf);
    let sid = 76561198000000000u64 + (n % 1_999_999_999u64);
    debug_assert!(valid_steamid64(&sid.to_string()));
    Ok(sid)
}

fn deterministic_uuid_v4(seed: &str) -> String {
    let hex = sha256_hex(seed.as_bytes());
    let b6 = u8::from_str_radix(&hex[12..14], 16).unwrap_or(0);
    let b8 = u8::from_str_radix(&hex[16..18], 16).unwrap_or(0);
    let ver_b = (b6 & 0x0f) | 0x40;
    let var_b = (b8 & 0x3f) | 0x80;
    format!(
        "{}-{}-{ver_b:02x}{}-{var_b:02x}{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[14..16],
        &hex[18..20],
        &hex[20..32]
    )
}

fn deterministic_mac(seed: &str) -> String {
    let hex = sha256_hex(seed.as_bytes());
    // 02:xx:xx:xx:xx:xx marks a locally administered unicast IEEE 802 address.
    format!(
        "02:{}:{}:{}:{}:{}",
        &hex[0..2],
        &hex[2..4],
        &hex[4..6],
        &hex[6..8],
        &hex[8..10]
    )
}

fn sanitize_hostname(slug: &str, slot: u8) -> String {
    let suffix = format!("-p{slot}");
    let prefix = "split-";
    let max_slug_len = 63usize.saturating_sub(prefix.len() + suffix.len());
    let mut clean: String = slug
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .take(max_slug_len)
        .collect();
    while clean.ends_with('-') {
        clean.pop();
    }
    while clean.starts_with('-') {
        clean.remove(0);
    }
    if clean.is_empty() {
        clean.push_str("game");
    }
    format!("{prefix}{clean}{suffix}")
}

/// Derives deterministic (or per-session random `steam_id`) identity and optional
/// `virtual_per_seat` HWID fields matching existing `split-add`/`split-run` conventions.
pub fn derive_seat_identity(
    slug: &str,
    seat: u8,
    profile_name: &str,
    steam_id_mode: SteamIdMode,
    hwid_mode: HwidMode,
) -> Result<SeatIdentity, String> {
    let slot = seat
        .checked_add(1)
        .ok_or_else(|| "seat index overflow".to_string())?;
    let pname = if profile_name.trim().is_empty() {
        format!("Player{slot}")
    } else {
        profile_name.trim().to_string()
    };

    let steam_id64 = match steam_id_mode {
        SteamIdMode::ProfileDeterministic => stable_steamid(&pname),
        SteamIdMode::RandomPerSession => random_steam_id64()?,
    };
    if !valid_steamid64(&steam_id64.to_string()) {
        return Err(format!("Derived invalid SteamID64: {steam_id64}"));
    }

    let epic_id_hex32 = sha256_hex(format!("split-eos-epic:{slot}:{pname}").as_bytes())[..32].to_string();
    let epic_puid_hex32 = format!(
        "0002{}",
        &sha256_hex(format!("split-eos-puid:{slot}:{pname}").as_bytes())[..28]
    );
    let ghex = sha256_hex(format!("split-galaxy:{slot}:{pname}").as_bytes());
    let hnum = u64::from_str_radix(&ghex[..12], 16).unwrap_or(0);
    let galaxy_id = 100_000_000_000_000u64 + (hnum % 90_000_000_000_000u64);

    let (machine_guid, mac_address, hostname) = match hwid_mode {
        HwidMode::Host => (None, None, None),
        HwidMode::VirtualPerSeat => (
            Some(deterministic_uuid_v4(&format!(
                "split-hwid-guid:{slug}:{seat}:{pname}"
            ))),
            Some(deterministic_mac(&format!(
                "split-hwid-mac:{slug}:{seat}:{pname}"
            ))),
            Some(sanitize_hostname(slug, slot)),
        ),
    };

    Ok(SeatIdentity {
        seat,
        slot,
        profile_name: pname,
        steam_id64,
        epic_id_hex32,
        epic_puid_hex32,
        galaxy_id,
        hwid_mode,
        machine_guid,
        mac_address,
        hostname,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu_cfg::valid_hex32;
    use split_handler_spec::parse_recipe_toml;

    fn recipe_with(extra: &str) -> RecipeV2 {
        parse_recipe_toml(&format!(
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "test-coop"
name = "Test Coop"
version = "1.0.0"
min_players = 2
max_players = 4
{extra}
"#
        ))
        .expect("valid recipe")
    }

    #[test]
    fn ladder_prefers_rootless_pasta_and_keeps_split_netns_opt_in() {
        let recipe = recipe_with(
            r#"
[needs]
distinct_identity = true
lan_discovery = { protocol = "udp", ports = [47584] }
single_instance_lock = "bypass"
[capabilities]
network = "virtual_lan_only"
[launch]
exe = "Game.exe"
umu_gameid = "123456"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
[network]
strategy = ["cold-client-loader", "split-netns"]
"#,
        );

        let mut avail = ProviderAvailability {
            cold_client_loader: true,
            pasta_bin: Some(PathBuf::from("/usr/bin/pasta")),
            pasta_version: Some(PASTA_REF_VERSION.to_string()),
            legacy_netns_available: true,
            legacy_netns_opt_in: false,
            host_arch: "x86_64".to_string(),
            ..ProviderAvailability::default()
        };

        let sel = select_provider(&recipe, &avail).expect("pasta selection");
        assert_eq!(sel.provider, NetworkStrategy::ColdClientLoader);
        assert_eq!(sel.isolation, NetIsolationBackend::Pasta);
        assert_eq!(
            sel.gbe_artifact_hint.as_ref().map(|h| h.asset.as_str()),
            Some(GBE_FORK_WIN_ASSET)
        );
        assert!(sel.gbe_artifact_hint.as_ref().is_some_and(|h| !h.bundled));
        assert!(
            sel.candidates_evaluated
                .iter()
                .any(|c| c.strategy == NetworkStrategy::SplitNetns && !c.eligible)
        );
        assert!(sel.warnings.iter().any(|w| w.contains("pasta")));

        // Even with pasta missing and netns present, legacy split-netns must NOT auto-activate.
        avail.pasta_bin = None;
        avail.pasta_version = None;
        let err = select_provider(&recipe, &avail).expect_err("must refuse silent legacy netns");
        assert_eq!(err.code, ErrorCode::NetnsFailed);

        // Explicit opt-in enables legacy fallback.
        avail.legacy_netns_opt_in = true;
        let sel_legacy = select_provider(&recipe, &avail).expect("legacy opt-in");
        assert_eq!(sel_legacy.isolation, NetIsolationBackend::LegacySplitNetns);
        assert!(sel_legacy.warnings.iter().any(|w| w.contains("legacy")));
    }

    #[test]
    fn split_netns_only_recipe_is_blocked_without_opt_in() {
        let recipe = recipe_with(
            r#"
[capabilities]
network = "virtual_lan_only"
[launch]
exe = "Game.exe"
umu_gameid = "123456"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
[network]
strategy = ["split-netns"]
"#,
        );
        let mut avail = ProviderAvailability {
            legacy_netns_available: true,
            legacy_netns_opt_in: false,
            ..ProviderAvailability::default()
        };
        let err = plan_provider(&recipe, &avail).expect_err("opt-in required");
        assert_eq!(err.code, ErrorCode::CapabilityDenied);

        avail.legacy_netns_opt_in = true;
        let sel = select_provider(&recipe, &avail).expect("allowed with opt-in");
        assert_eq!(sel.provider, NetworkStrategy::SplitNetns);
        assert_eq!(sel.isolation, NetIsolationBackend::LegacySplitNetns);
    }

    #[test]
    fn native_lan_chosen_when_no_distinct_identity_needed() {
        let recipe = recipe_with(
            r#"
[capabilities]
network = "lan"
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
"#,
        );
        let sel = select_provider(&recipe, &ProviderAvailability::default()).expect("native lan");
        assert_eq!(sel.provider, NetworkStrategy::NativeLan);
        assert_eq!(sel.isolation, NetIsolationBackend::None);
    }

    #[test]
    fn gbe_fork_linux_x86_64_warns_about_arm_release_archive() {
        let hint = gbe_fork_artifact_hint(
            NetworkStrategy::GbeForkRegular,
            RunnerKind::NativeLinux,
            "x86_64",
        )
        .expect("hint");
        assert_eq!(hint.tag, GBE_FORK_REF_TAG);
        assert!(!hint.compatible);
        assert!(!hint.bundled);
        assert!(hint.warning.as_deref().is_some_and(|w| w.contains("ARM")));

        let win_hint = gbe_fork_artifact_hint(
            NetworkStrategy::GbeForkExperimental,
            RunnerKind::Umu,
            "x86_64",
        )
        .expect("win hint");
        assert_eq!(win_hint.asset, GBE_FORK_WIN_ASSET);
        assert!(win_hint.compatible);
        assert!(win_hint.warning.is_none());
    }

    #[test]
    fn build_pasta_command_validates_pid_and_path() {
        let cmd = build_pasta_command(
            Path::new("/usr/bin/pasta"),
            4242,
            Path::new("/run/user/1000/pasta-1.pid"),
        )
        .expect("valid command");
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "--config-net",
                "--dns-forward",
                DEFAULT_PASTA_DNS_FORWARD,
                "--no-map-gw",
                "--pid",
                "/run/user/1000/pasta-1.pid",
                "--userns",
                "/proc/4242/ns/user",
                "--netns",
                "/proc/4242/ns/net",
            ]
        );
        assert!(build_pasta_command(Path::new("pasta"), 1, Path::new("/run/p.pid")).is_err());
        assert!(build_pasta_command(Path::new("pasta"), 42, Path::new("rel/p.pid")).is_err());
        assert!(build_pasta_command(Path::new("pasta"), 42, Path::new("/run/../p.pid")).is_err());
    }

    #[test]
    fn deterministic_identity_and_virtual_per_seat_hwid() {
        let p1_a = derive_seat_identity(
            "demo-game",
            0,
            "Player1",
            SteamIdMode::ProfileDeterministic,
            HwidMode::VirtualPerSeat,
        )
        .unwrap();
        let p1_b = derive_seat_identity(
            "demo-game",
            0,
            "Player1",
            SteamIdMode::ProfileDeterministic,
            HwidMode::VirtualPerSeat,
        )
        .unwrap();
        let p2 = derive_seat_identity(
            "demo-game",
            1,
            "Player2",
            SteamIdMode::ProfileDeterministic,
            HwidMode::VirtualPerSeat,
        )
        .unwrap();
        let host = derive_seat_identity(
            "demo-game",
            0,
            "Player1",
            SteamIdMode::ProfileDeterministic,
            HwidMode::Host,
        )
        .unwrap();

        assert_eq!(p1_a, p1_b);
        assert_eq!(p1_a.steam_id64, 76561197960287931);
        assert_eq!(p2.steam_id64, 76561197960287932);
        assert!(valid_steamid64(&p1_a.steam_id64.to_string()));
        assert!(valid_hex32(&p1_a.epic_id_hex32));
        assert!(valid_hex32(&p1_a.epic_puid_hex32));
        assert!(p1_a.epic_puid_hex32.starts_with("0002"));
        assert_ne!(p1_a.machine_guid, p2.machine_guid);
        assert_ne!(p1_a.mac_address, p2.mac_address);
        assert!(p1_a.mac_address.as_deref().is_some_and(|m| m.starts_with("02:")));
        assert_eq!(p1_a.hostname.as_deref(), Some("split-demo-game-p1"));
        assert_eq!(p2.hostname.as_deref(), Some("split-demo-game-p2"));
        assert!(host.machine_guid.is_none());
        assert!(host.mac_address.is_none());
        assert!(host.hostname.is_none());

        // RandomPerSession produces valid SteamID64.
        let rnd = derive_seat_identity(
            "demo-game",
            0,
            "Player1",
            SteamIdMode::RandomPerSession,
            HwidMode::Host,
        )
        .unwrap();
        assert!(valid_steamid64(&rnd.steam_id64.to_string()));

        // Env export check.
        let mut env = BTreeMap::new();
        p1_a.apply_env(&mut env);
        assert_eq!(
            env.get("SPLIT_SEAT_HWID_MODE").map(String::as_str),
            Some("virtual_per_seat")
        );
        assert_eq!(
            env.get("SPLIT_SEAT_STEAM_ID").map(String::as_str),
            Some("76561197960287931")
        );
        assert!(env.contains_key("SPLIT_SEAT_MACHINE_GUID"));
        assert!(env.contains_key("SPLIT_SEAT_MAC"));
        assert!(env.contains_key("SPLIT_SEAT_HOSTNAME"));
    }

    #[test]
    fn provider_ladder_selects_eos_when_declared_and_available() {
        let recipe = recipe_with(
            r#"
[needs]
distinct_identity = true
[capabilities]
network = "lan"
[launch]
exe = "Game.exe"
umu_gameid = "epic-app"
umu_store = "egs"
ready_when = "gamescope_ready_fd"
[network]
strategy = ["eos-nemirtingas"]
"#,
        );
        let avail = ProviderAvailability {
            eos_nemirtingas: true,
            ..ProviderAvailability::default()
        };
        let sel = select_provider(&recipe, &avail).expect("eos");
        assert_eq!(sel.provider, NetworkStrategy::EosNemirtingas);
        assert_eq!(sel.isolation, NetIsolationBackend::None);
        assert!(sel.gbe_artifact_hint.is_none());
    }
}
