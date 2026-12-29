// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Permission summary and permission-diff model for the GUI Trust Card (Section 6.3 / P1-11).
//!
//! A [`PermissionSummary`] is derived from a mixin-resolved [`ResolvedRecipe`] and lists every
//! capability grant with a stable, human-readable ID. [`PermissionDiff::compute`] compares a
//! previously approved baseline against a new recipe and flags added permissions or a raised
//! capability tier as requiring explicit user confirmation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::mixin::ResolvedRecipe;
use crate::recipe::{ConfigRoot, NetworkStrategy, PatchKind, VfsLayerKind};
use crate::types::{CapabilityTier, FsReadAlias, FsWriteAlias, NetworkMode, Protocol};

/// One capability grant shown on the Trust Card.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PermissionItem {
    /// Stable permission identifier, e.g. `fs_read:$GAMEDIR` or `port:tcp/47584`.
    pub id: String,
    /// Stable permission group, e.g. `fs_read`, `network_mode`, `port`.
    pub kind: String,
}

impl PermissionItem {
    fn new(id: String, kind: &str) -> Self {
        Self {
            id,
            kind: kind.to_string(),
        }
    }

    /// Returns the target portion of the ID after the group prefix (`<group>:<target>`).
    pub fn target(&self) -> &str {
        self.id
            .split_once(':')
            .map_or(self.id.as_str(), |(_, target)| target)
    }
}

/// Capability tier plus the deterministically ordered permission list for a recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionSummary {
    pub tier: CapabilityTier,
    pub permissions: Vec<PermissionItem>,
}

impl PermissionSummary {
    /// Derives the permission summary from a mixin-resolved recipe.
    ///
    /// Entries are deduplicated and sorted by ID so the summary is deterministic and suitable
    /// for hashing and baseline comparison.
    pub fn from_resolved(resolved: &ResolvedRecipe) -> Self {
        let recipe = &resolved.recipe;
        let mut items = BTreeMap::<String, PermissionItem>::new();
        {
            let mut add = |id: String, kind: &str| {
                items
                    .entry(id.clone())
                    .or_insert_with(|| PermissionItem::new(id, kind));
            };

            for alias in &recipe.capabilities.fs_read {
                add(
                    format!("fs_read:{}", fs_read_alias_str(*alias)),
                    "fs_read",
                );
            }
            for alias in &recipe.capabilities.fs_write {
                add(
                    format!("fs_write:{}", fs_write_alias_str(*alias)),
                    "fs_write",
                );
            }
            if recipe.capabilities.network != NetworkMode::None {
                add(
                    format!(
                        "network:mode:{}",
                        network_mode_str(recipe.capabilities.network)
                    ),
                    "network_mode",
                );
            }
            for strategy in &recipe.network.strategy {
                add(
                    format!("network:strategy:{}", network_strategy_str(*strategy)),
                    "network_strategy",
                );
            }
            for port in &recipe.capabilities.allowed_ports {
                add(
                    format!(
                        "port:{}/{}",
                        protocol_str(port.proto),
                        port.port
                    ),
                    "port",
                );
            }
            for layer in &recipe.vfs.layers {
                add(
                    format!(
                        "vfs:layer:{}:{}",
                        vfs_layer_kind_str(layer.kind),
                        layer.id
                    ),
                    "vfs_layer",
                );
            }
            for path in &recipe.vfs.persistent_paths {
                add(format!("vfs:persistent:{path}"), "vfs_persistent");
            }
            if recipe.capabilities.allow_wasm_plugin {
                add("cap:wasm_plugin".to_string(), "capability");
            }
            if recipe.capabilities.allow_unsandboxed_helper {
                add("cap:unsandboxed_helper".to_string(), "capability");
            }
            for patch in &recipe.patches {
                add(
                    format!("patch:{}:{}", patch_kind_str(patch.kind), patch.file),
                    "patch",
                );
            }
            for op in &recipe.config {
                add(
                    format!("config:{}:{}", config_root_str(op.root), op.file),
                    "config",
                );
            }
        }
        Self {
            tier: resolved.computed_tier,
            permissions: items.into_values().collect(),
        }
    }

    /// Returns the sorted permission IDs.
    pub fn ids(&self) -> Vec<&str> {
        self.permissions.iter().map(|p| p.id.as_str()).collect()
    }
}

/// Permission delta between an approved baseline and the current recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionDiff {
    pub added: Vec<PermissionItem>,
    pub removed: Vec<PermissionItem>,
    pub tier_before: CapabilityTier,
    pub tier_after: CapabilityTier,
    pub tier_raised: bool,
    /// True when at least one permission was added or the tier was raised.
    pub requires_confirmation: bool,
}

impl PermissionDiff {
    /// Computes the delta between an approved `before` summary and the current `after` summary.
    pub fn compute(before: &PermissionSummary, after: &PermissionSummary) -> Self {
        let before_ids: BTreeMap<&str, ()> = before
            .permissions
            .iter()
            .map(|p| (p.id.as_str(), ()))
            .collect();
        let after_ids: BTreeMap<&str, ()> = after
            .permissions
            .iter()
            .map(|p| (p.id.as_str(), ()))
            .collect();

        let added: Vec<PermissionItem> = after
            .permissions
            .iter()
            .filter(|p| !before_ids.contains_key(p.id.as_str()))
            .cloned()
            .collect();
        let removed: Vec<PermissionItem> = before
            .permissions
            .iter()
            .filter(|p| !after_ids.contains_key(p.id.as_str()))
            .cloned()
            .collect();
        let tier_raised = after.tier > before.tier;
        let requires_confirmation = !added.is_empty() || tier_raised;

        Self {
            added,
            removed,
            tier_before: before.tier,
            tier_after: after.tier,
            tier_raised,
            requires_confirmation,
        }
    }

    /// True when nothing was added, removed, or raised.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && !self.tier_raised
    }
}

fn fs_read_alias_str(alias: FsReadAlias) -> &'static str {
    match alias {
        FsReadAlias::GameDir => "$GAMEDIR",
        FsReadAlias::Mods => "$MODS",
        FsReadAlias::Runtime => "$RUNTIME",
    }
}

fn fs_write_alias_str(alias: FsWriteAlias) -> &'static str {
    match alias {
        FsWriteAlias::Saves => "$SAVES",
        FsWriteAlias::WinData => "$WINDATA",
        FsWriteAlias::Home => "$HOME",
        FsWriteAlias::Prefix => "$PREFIX",
        FsWriteAlias::Tmp => "$TMP",
    }
}

fn network_mode_str(mode: NetworkMode) -> &'static str {
    match mode {
        NetworkMode::None => "none",
        NetworkMode::Loopback => "loopback",
        NetworkMode::Lan => "lan",
        NetworkMode::VirtualLanOnly => "virtual_lan_only",
        NetworkMode::Internet => "internet",
    }
}

fn protocol_str(proto: Protocol) -> &'static str {
    match proto {
        Protocol::Tcp => "tcp",
        Protocol::Udp => "udp",
    }
}

fn vfs_layer_kind_str(kind: VfsLayerKind) -> &'static str {
    match kind {
        VfsLayerKind::Emulator => "emulator",
        VfsLayerKind::Modpack => "modpack",
        VfsLayerKind::HandlerAssets => "handler_assets",
    }
}

fn network_strategy_str(strategy: NetworkStrategy) -> &'static str {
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

fn config_root_str(root: ConfigRoot) -> &'static str {
    match root {
        ConfigRoot::Game => "game",
        ConfigRoot::Windata => "windata",
        ConfigRoot::Home => "home",
        ConfigRoot::Prefix => "prefix",
    }
}

fn patch_kind_str(kind: PatchKind) -> &'static str {
    match kind {
        PatchKind::Aob => "aob",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixin::{MixinRegistry, resolve_recipe_toml};

    const FULL_RECIPE: &str = r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "perm-demo"
name = "Permission Demo"
version = "1.2.3"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR", "$MODS"]
fs_write = ["$SAVES", "$PREFIX"]
network = "loopback"
allowed_ports = [{ proto = "tcp", port = 47584 }, { proto = "udp", port = 47584 }]
allow_wasm_plugin = false
allow_unsandboxed_helper = false

[network]
strategy = ["native-lan", "relay"]

[vfs]
strategy = "kernel_overlayfs"
persistent_paths = ["$WINDATA/saves", "config/engine.ini"]

[[vfs.layers]]
kind = "emulator"
id = "gbe-fork"

[[config]]
root = "windata"
file = "engine.ini"
format = "ini"
merge = "owned_keys3way"

[[config]]
root = "prefix"
file = "user.reg"
format = "registry"

[[patches]]
kind = "aob"
file = "Game.exe"
pattern = "AA BB ?? DD"
replace_at = 2
replace_bytes = "CC"

[launch]
exe = "Game.exe"
umu_gameid = "480"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#;

    #[test]
    fn summary_lists_all_permission_groups_with_stable_ids() {
        let reg = MixinRegistry::builtin();
        let resolved = resolve_recipe_toml(FULL_RECIPE, &reg).expect("recipe resolves");
        let summary = PermissionSummary::from_resolved(&resolved);
        // Tier 3 because of relay + internet-style strategy.
        assert_eq!(summary.tier, CapabilityTier::Tier3);
        let ids = summary.ids();
        assert!(ids.contains(&"fs_read:$GAMEDIR"), "{ids:?}");
        assert!(ids.contains(&"fs_read:$MODS"));
        assert!(ids.contains(&"fs_write:$SAVES"));
        assert!(ids.contains(&"fs_write:$PREFIX"));
        assert!(ids.contains(&"network:mode:loopback"));
        assert!(ids.contains(&"network:strategy:native-lan"));
        assert!(ids.contains(&"network:strategy:relay"));
        assert!(ids.contains(&"port:tcp/47584"));
        assert!(ids.contains(&"port:udp/47584"));
        assert!(ids.contains(&"vfs:layer:emulator:gbe-fork"));
        assert!(ids.contains(&"vfs:persistent:$WINDATA/saves"));
        assert!(ids.contains(&"vfs:persistent:config/engine.ini"));
        assert!(ids.contains(&"config:windata:engine.ini"));
        assert!(ids.contains(&"config:prefix:user.reg"));
        assert!(ids.contains(&"patch:aob:Game.exe"));
        assert!(!ids.contains(&"cap:wasm_plugin"));
        assert!(!ids.contains(&"cap:unsandboxed_helper"));
        assert!(!ids.iter().any(|id| id.starts_with("network:mode:none")));
        // Deterministic ordering.
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted);
        // Target extraction.
        let fs = summary
            .permissions
            .iter()
            .find(|p| p.kind == "fs_read")
            .expect("fs_read item");
        assert_eq!(fs.target(), "$GAMEDIR");
        let cap_like = PermissionItem::new("cap:wasm_plugin".into(), "capability");
        assert_eq!(cap_like.target(), "wasm_plugin");
        assert_eq!(
            PermissionItem::new("weird".into(), "x").target(),
            "weird"
        );
    }

    #[test]
    fn summary_includes_capability_flags_and_legacy_tier() {
        let reg = MixinRegistry::builtin();
        let recipe = r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "legacy-demo"
name = "Legacy Demo"
version = "1.0.0"
min_players = 1
max_players = 2

[capabilities]
allow_wasm_plugin = true
allow_unsandboxed_helper = true

[launch]
exe = "Game.exe"
umu_gameid = "10"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#;
        let resolved = resolve_recipe_toml(recipe, &reg).expect("recipe resolves");
        let summary = PermissionSummary::from_resolved(&resolved);
        assert_eq!(summary.tier, CapabilityTier::Legacy);
        assert!(summary.ids().contains(&"cap:wasm_plugin"));
        assert!(summary.ids().contains(&"cap:unsandboxed_helper"));
        // Defaults from recipe are present.
        assert!(summary.ids().contains(&"fs_read:$GAMEDIR"));
        assert!(summary.ids().contains(&"fs_write:$SAVES"));
        assert!(summary.ids().contains(&"network:strategy:native-lan"));
    }

    #[test]
    fn diff_requires_confirmation_only_for_added_permissions_or_raised_tier() {
        let before = PermissionSummary {
            tier: CapabilityTier::Tier0,
            permissions: vec![
                PermissionItem::new("fs_read:$GAMEDIR".into(), "fs_read"),
                PermissionItem::new("network:strategy:native-lan".into(), "network_strategy"),
            ],
        };
        let after_more = PermissionSummary {
            tier: CapabilityTier::Tier0,
            permissions: vec![
                PermissionItem::new("fs_read:$GAMEDIR".into(), "fs_read"),
                PermissionItem::new("network:strategy:native-lan".into(), "network_strategy"),
                PermissionItem::new("port:tcp/47584".into(), "port"),
            ],
        };
        let diff = PermissionDiff::compute(&before, &after_more);
        assert!(diff.requires_confirmation);
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.added[0].id, "port:tcp/47584");
        assert!(diff.removed.is_empty());
        assert!(!diff.tier_raised);
        assert!(!diff.is_empty());

        // Removing a permission never requires confirmation.
        let diff_removed = PermissionDiff::compute(&after_more, &before);
        assert!(!diff_removed.requires_confirmation);
        assert_eq!(diff_removed.removed.len(), 1);
        assert!(diff_removed.added.is_empty());
        assert!(!diff_removed.is_empty());

        // Tier increase alone requires confirmation.
        let after_tier = PermissionSummary {
            tier: CapabilityTier::Tier2,
            permissions: before.permissions.clone(),
        };
        let diff_tier = PermissionDiff::compute(&before, &after_tier);
        assert!(diff_tier.tier_raised);
        assert!(diff_tier.requires_confirmation);
        assert!(diff_tier.added.is_empty());
        assert!(diff_tier.removed.is_empty());

        // Tier decrease alone does not.
        let diff_lower = PermissionDiff::compute(&after_tier, &before);
        assert!(!diff_lower.tier_raised);
        assert!(!diff_lower.requires_confirmation);

        // Identical summaries produce an empty diff.
        let same = PermissionDiff::compute(&before, &before.clone());
        assert!(same.is_empty());
        assert!(!same.requires_confirmation);
    }
}
