// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use schemars::JsonSchema;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::recipe::{ConfigRoot, NetworkStrategy};
use crate::types::{CapabilityTier, Timestamp, VfsStrategy};

pub const PLAN_LOCK_SCHEMA: &str = "splitgames.plan/v1";

/// Deterministic compiled execution plan (`plan.lock`, Section 6.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanLock {
    pub schema: String,
    pub generated_at: Timestamp,
    pub recipe_slug: String,
    pub recipe_version: Version,
    #[serde(default)]
    pub recipe_sha256: Option<String>,
    pub players: u8,
    #[serde(default)]
    pub mixins_resolved: Vec<String>,
    pub computed_tier: CapabilityTier,
    pub network_provider: NetworkStrategy,
    pub vfs_backend: VfsStrategy,
    pub host: HostSummary,
    #[serde(default)]
    pub seats: Vec<SeatPlan>,
    #[serde(default)]
    pub config_diffs: Vec<ConfigKeyDiff>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HostSummary {
    #[serde(default)]
    pub kernel: Option<String>,
    #[serde(default)]
    pub compositor: Option<String>,
    #[serde(default)]
    pub ntsync_available: bool,
    #[serde(default)]
    pub fuse_overlayfs_version: Option<String>,
    #[serde(default)]
    pub landlock_abi: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeatPlan {
    pub seat: u8,
    pub tile_width: u32,
    pub tile_height: u32,
    #[serde(default)]
    pub bwrap_args: Vec<String>,
    #[serde(default)]
    pub gamescope_args: Vec<String>,
    #[serde(default)]
    pub netns: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub launch_args: Vec<String>,
    #[serde(default)]
    pub vfs_layers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigDiffAction {
    Set,
    PreserveUser,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigKeyDiff {
    pub seat: u8,
    pub root: ConfigRoot,
    pub file: String,
    pub key: String,
    pub action: ConfigDiffAction,
    #[serde(default)]
    pub before: Option<Value>,
    #[serde(default)]
    pub after: Option<Value>,
    #[serde(default)]
    pub last_applied_hash: Option<String>,
}
