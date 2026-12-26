// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::types::Timestamp;

pub const RECIPE_LOCK_SCHEMA: &str = "splitgames.lock/v1";

/// Supply-chain lockfile pinning external emulators, mods, patches, and Wasm plugins (`recipe.lock`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeLock {
    pub schema: String,
    pub generated_at: Timestamp,
    #[serde(default)]
    pub artifacts: Vec<LockArtifact>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ArtifactRole {
    SteamEmu,
    ColdClient,
    EosEmu,
    GogEmu,
    ModLoader,
    CoopMod,
    XdeltaPatch,
    WasmPlugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactTargetLayer {
    Emulator,
    Modpack,
    HandlerAssets,
    WasmPlugin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LockArtifact {
    pub id: String,
    pub role: ArtifactRole,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub extract_only: Vec<String>,
    pub license: String,
    pub target_layer: ArtifactTargetLayer,
}
