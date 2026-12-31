// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mixin / trait resolution (`extends`) and Section 6.3 capability/tier enforcement.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{SpecError, suggest_closest};
use crate::recipe::{
    AudioProfile, AudioSpec, BootPolicy, CapabilitiesSpec, ConfigOp, FrameGenTool, HwidMode,
    InputRoutingSpec, LanDiscoverySpec, LaunchSpec, LifecycleSpec, LobbyJoinMethod, LobbySpec,
    MatchSpec, NeedsSpec, NetworkSpec, NetworkStrategy, OptionSpec, PadIdentity, PatchOp,
    PerformanceSpec,
    RECIPE_V2_SCHEMA, ReadyExpr, RecipeMeta, RecipeV2, RemotePlaySpec, ResizePolicy,
    RestartPolicy, SteamIdMode, UpscalerMode, VerifyProbe, VfsLayer, VfsLayerKind, VfsSpec,
};
use crate::types::{
    CapabilityTier, FsReadAlias, FsWriteAlias, NetworkMode, NtsyncMode, PortRule, Protocol,
    RunnerKind, SingleInstanceLock, StoreKind, VfsStrategy,
};
use crate::validate::{is_valid_mixin_ref, validate_recipe, validate_safe_rel_path};

pub const MIXIN_V1_SCHEMA: &str = "splitgames.mixin/v1";

const BUILTIN_MIXINS: &[(&str, &str)] = &[
    (
        "engine:unreal4@1",
        include_str!("../../../data/mixins/engine-unreal4@1.toml"),
    ),
    (
        "engine:unreal5@2",
        include_str!("../../../data/mixins/engine-unreal5@2.toml"),
    ),
    (
        "engine:unity-mono@1",
        include_str!("../../../data/mixins/engine-unity-mono@1.toml"),
    ),
    (
        "engine:unity-il2cpp@1",
        include_str!("../../../data/mixins/engine-unity-il2cpp@1.toml"),
    ),
    (
        "engine:source@1",
        include_str!("../../../data/mixins/engine-source@1.toml"),
    ),
    (
        "native:linux-sdl@1",
        include_str!("../../../data/mixins/native-linux-sdl@1.toml"),
    ),
    (
        "engine:godot4@1",
        include_str!("../../../data/mixins/engine-godot4@1.toml"),
    ),
    (
        "game:minecraft-java@1",
        include_str!("../../../data/mixins/game-minecraft-java@1.toml"),
    ),
    (
        "net:gbe-fork-invites@2026",
        include_str!("../../../data/mixins/net-gbe-fork-invites@2026.toml"),
    ),
    (
        "net:gbe-coldclient@2026",
        include_str!("../../../data/mixins/net-gbe-coldclient@2026.toml"),
    ),
    (
        "net:eos-nemirtingas@2026",
        include_str!("../../../data/mixins/net-eos-nemirtingas@2026.toml"),
    ),
    (
        "input:xinput-isolated@1",
        include_str!("../../../data/mixins/input-xinput-isolated@1.toml"),
    ),
    (
        "runtime:proton-umu@1",
        include_str!("../../../data/mixins/runtime-proton-umu@1.toml"),
    ),
];

/// Result of resolving a recipe's `extends` mixin DAG (Section 6.3).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRecipe {
    pub recipe: RecipeV2,
    pub mixins_resolved: Vec<String>,
    pub computed_tier: CapabilityTier,
}

/// Declarative mixin definition (`splitgames.mixin/v1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MixinSpec {
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub extends: Vec<String>,
    #[serde(default)]
    pub tier: Option<CapabilityTier>,
    #[serde(rename = "match", default)]
    pub match_info: Option<PartialMatchSpec>,
    #[serde(default)]
    pub needs: Option<PartialNeedsSpec>,
    #[serde(default)]
    pub capabilities: Option<PartialCapabilitiesSpec>,
    #[serde(default)]
    pub launch: Option<PartialLaunchSpec>,
    #[serde(default)]
    pub vfs: Option<PartialVfsSpec>,
    #[serde(default)]
    pub config: Vec<ConfigOp>,
    #[serde(default)]
    pub patches: Vec<PatchOp>,
    #[serde(default)]
    pub network: Option<PartialNetworkSpec>,
    #[serde(default)]
    pub lifecycle: Option<PartialLifecycleSpec>,
    #[serde(default)]
    pub performance: Option<PartialPerformanceSpec>,
    #[serde(default)]
    pub audio: Option<PartialAudioSpec>,
    #[serde(default)]
    pub input_routing: Option<PartialInputRoutingSpec>,
    #[serde(default)]
    pub remote_play: Option<PartialRemotePlaySpec>,
    #[serde(default)]
    pub options: Vec<OptionSpec>,
    #[serde(default)]
    pub verify: Vec<VerifyProbe>,
}

impl MixinSpec {
    /// Computes the minimum tier implied by this mixin's own declaration and fields.
    pub fn effective_tier(&self) -> CapabilityTier {
        let mut tier = self.tier.unwrap_or(CapabilityTier::Tier0);
        if let Some(caps) = &self.capabilities {
            if caps.allow_unsandboxed_helper == Some(true) {
                tier = CapabilityTier::max_of(tier, CapabilityTier::Legacy);
            }
            if matches!(
                caps.network,
                Some(NetworkMode::VirtualLanOnly | NetworkMode::Internet)
            ) {
                tier = CapabilityTier::max_of(tier, CapabilityTier::Tier3);
            }
            if caps.allow_wasm_plugin == Some(true) {
                tier = CapabilityTier::max_of(tier, CapabilityTier::Tier1);
            }
        }
        if let Some(net) = &self.network
            && let Some(strategy) = &net.strategy
        {
            for s in strategy {
                match s {
                    NetworkStrategy::SplitNetns
                    | NetworkStrategy::Relay
                    | NetworkStrategy::HybridOnline => {
                        tier = CapabilityTier::max_of(tier, CapabilityTier::Tier3);
                    }
                    NetworkStrategy::GbeForkRegular
                    | NetworkStrategy::GbeForkExperimental
                    | NetworkStrategy::ColdClientLoader
                    | NetworkStrategy::EosNemirtingas
                    | NetworkStrategy::GogGalaxy
                    | NetworkStrategy::DedicatedSidecar => {
                        tier = CapabilityTier::max_of(tier, CapabilityTier::Tier2);
                    }
                    NetworkStrategy::NativeLan => {}
                }
            }
        }
        if let Some(vfs) = &self.vfs
            && let Some(layers) = &vfs.layers
            && layers
                .iter()
                .any(|l| matches!(l.kind, VfsLayerKind::Emulator | VfsLayerKind::Modpack))
        {
            tier = CapabilityTier::max_of(tier, CapabilityTier::Tier2);
        }
        tier
    }

    fn as_overlay(&self) -> OverlayFields<'_> {
        OverlayFields {
            match_info: self.match_info.as_ref(),
            needs: self.needs.as_ref(),
            launch: self.launch.as_ref(),
            vfs: self.vfs.as_ref(),
            config: &self.config,
            patches: &self.patches,
            network: self.network.as_ref(),
            lifecycle: self.lifecycle.as_ref(),
            performance: self.performance.as_ref(),
            audio: self.audio.as_ref(),
            input_routing: self.input_routing.as_ref(),
            remote_play: self.remote_play.as_ref(),
            options: &self.options,
            verify: &self.verify,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialMatchSpec {
    #[serde(default)]
    pub steam_appid: Option<u32>,
    #[serde(default)]
    pub store: Option<StoreKind>,
    #[serde(default)]
    pub exe_names: Option<Vec<String>>,
    #[serde(default)]
    pub tested_build_ids: Option<Vec<String>>,
    #[serde(default)]
    pub exe_sha256: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialNeedsSpec {
    #[serde(default)]
    pub distinct_identity: Option<bool>,
    #[serde(default)]
    pub lan_discovery: Option<LanDiscoverySpec>,
    #[serde(default)]
    pub input_without_focus: Option<bool>,
    #[serde(default)]
    pub single_instance_lock: Option<SingleInstanceLock>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialCapabilitiesSpec {
    #[serde(default)]
    pub fs_read: Option<Vec<FsReadAlias>>,
    #[serde(default)]
    pub fs_write: Option<Vec<FsWriteAlias>>,
    #[serde(default)]
    pub network: Option<NetworkMode>,
    #[serde(default)]
    pub allowed_ports: Option<Vec<PortRule>>,
    #[serde(default)]
    pub hide_unassigned_hidraw: Option<bool>,
    #[serde(default)]
    pub allow_wasm_plugin: Option<bool>,
    #[serde(default)]
    pub allow_unsandboxed_helper: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialLaunchSpec {
    #[serde(default)]
    pub exe: Option<String>,
    #[serde(default)]
    pub runner: Option<RunnerKind>,
    #[serde(default)]
    pub umu_gameid: Option<String>,
    #[serde(default)]
    pub umu_store: Option<String>,
    #[serde(default)]
    pub ntsync: Option<NtsyncMode>,
    #[serde(default)]
    pub min_vram_mb: Option<u32>,
    #[serde(default)]
    pub args: Option<Vec<String>>,
    #[serde(default)]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub ready_when: Option<ReadyExpr>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialVfsSpec {
    #[serde(default)]
    pub strategy: Option<VfsStrategy>,
    #[serde(default)]
    pub layers: Option<Vec<VfsLayer>>,
    #[serde(default)]
    pub persistent_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialNetworkIdentitySpec {
    #[serde(default)]
    pub steam_id: Option<SteamIdMode>,
    #[serde(default)]
    pub hwid_mode: Option<HwidMode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialNetworkSpec {
    #[serde(default)]
    pub strategy: Option<Vec<NetworkStrategy>>,
    #[serde(default)]
    pub identity: Option<PartialNetworkIdentitySpec>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialLobbySpec {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub host_ready: Option<ReadyExpr>,
    #[serde(default)]
    pub join_timeout_ms: Option<u64>,
    #[serde(default)]
    pub host_seat: Option<u8>,
    #[serde(default)]
    pub expected_peers: Option<u8>,
    #[serde(default)]
    pub join_method: Option<LobbyJoinMethod>,
    #[serde(default)]
    pub anti_cheat: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialLifecycleSpec {
    #[serde(default)]
    pub boot_policy: Option<BootPolicy>,
    #[serde(default)]
    pub stagger_ms: Option<u64>,
    #[serde(default)]
    pub drop_in: Option<bool>,
    #[serde(default)]
    pub drop_out: Option<bool>,
    #[serde(default)]
    pub on_resize: Option<ResizePolicy>,
    #[serde(default)]
    pub restart_policy: Option<RestartPolicy>,
    #[serde(default)]
    pub lobby: Option<PartialLobbySpec>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialPerformanceSpec {
    #[serde(default)]
    pub cgroups_weight: Option<u32>,
    #[serde(default)]
    pub cgroups_cpu_weight: Option<u32>,
    #[serde(default)]
    pub cgroups_io_weight: Option<u32>,
    #[serde(default)]
    pub default_upscaler: Option<UpscalerMode>,
    #[serde(default)]
    pub sharpness: Option<f32>,
    #[serde(default)]
    pub render_scale_default: Option<f32>,
    #[serde(default)]
    pub prefer_vk_device: Option<String>,
    #[serde(default)]
    pub allow_frame_gen: Option<bool>,
    #[serde(default)]
    pub frame_gen_tool: Option<FrameGenTool>,
    #[serde(default)]
    pub frame_gen_user_attested: Option<bool>,
    #[serde(default)]
    pub frame_gen_version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialAudioSpec {
    #[serde(default)]
    pub profile: Option<AudioProfile>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialInputRoutingSpec {
    #[serde(default)]
    pub exit_chord: Option<String>,
    #[serde(default)]
    pub rumble_scale: Option<f32>,
    #[serde(default)]
    pub pad_identity: Option<PadIdentity>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartialRemotePlaySpec {
    #[serde(default)]
    pub supported: Option<bool>,
    #[serde(default)]
    pub default_max_bitrate_mbps: Option<u32>,
    #[serde(default)]
    pub preferred_input: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecipeOverlay {
    schema: String,
    #[serde(default)]
    extends: Vec<String>,
    meta: RecipeMeta,
    #[serde(rename = "match", default)]
    match_info: Option<PartialMatchSpec>,
    #[serde(default)]
    needs: Option<PartialNeedsSpec>,
    capabilities: CapabilitiesSpec,
    #[serde(default)]
    launch: Option<PartialLaunchSpec>,
    #[serde(default)]
    vfs: Option<PartialVfsSpec>,
    #[serde(default)]
    config: Vec<ConfigOp>,
    #[serde(default)]
    patches: Vec<PatchOp>,
    #[serde(default)]
    network: Option<PartialNetworkSpec>,
    #[serde(default)]
    lifecycle: Option<PartialLifecycleSpec>,
    #[serde(default)]
    performance: Option<PartialPerformanceSpec>,
    #[serde(default)]
    audio: Option<PartialAudioSpec>,
    #[serde(default)]
    input_routing: Option<PartialInputRoutingSpec>,
    #[serde(default)]
    remote_play: Option<PartialRemotePlaySpec>,
    #[serde(default)]
    options: Vec<OptionSpec>,
    #[serde(default)]
    verify: Vec<VerifyProbe>,
}

/// Parses and validates a single mixin TOML document (`splitgames.mixin/v1`).
pub fn parse_mixin_toml(input: &str) -> Result<MixinSpec, SpecError> {
    let mixin: MixinSpec =
        toml::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_mixin(&mixin)?;
    Ok(mixin)
}

pub fn validate_mixin(mixin: &MixinSpec) -> Result<(), SpecError> {
    if mixin.schema != MIXIN_V1_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported mixin schema {:?}, expected {MIXIN_V1_SCHEMA:?}",
                mixin.schema
            ),
            format!("set schema = {MIXIN_V1_SCHEMA:?}"),
        ));
    }
    if !is_valid_mixin_ref(&mixin.id) {
        return Err(SpecError::schema(format!(
            "invalid mixin id {:?}; expected <ns>:<id>@<major>",
            mixin.id
        )));
    }
    for parent in &mixin.extends {
        if !is_valid_mixin_ref(parent) {
            return Err(SpecError::schema(format!(
                "invalid mixin extends entry {parent:?}; expected <ns>:<id>@<major>"
            )));
        }
    }
    if let Some(launch) = &mixin.launch
        && let Some(exe) = &launch.exe
    {
        validate_safe_rel_path("launch.exe", exe)?;
    }
    for cfg in &mixin.config {
        validate_safe_rel_path("config[].file", &cfg.file)?;
    }
    for patch in &mixin.patches {
        validate_safe_rel_path("patches[].file", &patch.file)?;
    }
    if let Some(caps) = &mixin.capabilities
        && let Some(ports) = &caps.allowed_ports
        && ports.iter().any(|p| p.port == 0)
    {
        return Err(SpecError::schema(
            "capabilities.allowed_ports port must be 1..=65535",
        ));
    }
    if let Some(needs) = &mixin.needs
        && let Some(lan) = &needs.lan_discovery
        && lan.ports.contains(&0)
    {
        return Err(SpecError::schema(
            "needs.lan_discovery.ports entries must be 1..=65535",
        ));
    }
    Ok(())
}

/// In-memory catalog of available mixins (built-ins + optional custom overrides).
#[derive(Debug, Clone, Default)]
pub struct MixinRegistry {
    mixins: BTreeMap<String, MixinSpec>,
}

impl MixinRegistry {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Loads the 13 embedded Section P1-03 archetype and helper mixins.
    pub fn builtin() -> Self {
        let mut reg = Self::empty();
        for (expected_id, raw) in BUILTIN_MIXINS {
            let parsed = parse_mixin_toml(raw).unwrap_or_else(|e| {
                panic!("built-in mixin {expected_id} failed validation: {e}")
            });
            assert_eq!(
                parsed.id, *expected_id,
                "built-in mixin id mismatch for {expected_id}"
            );
            reg.mixins.insert(parsed.id.clone(), parsed);
        }
        reg
    }

    pub fn insert(&mut self, mixin: MixinSpec) -> Result<(), SpecError> {
        validate_mixin(&mixin)?;
        self.mixins.insert(mixin.id.clone(), mixin);
        Ok(())
    }

    pub fn insert_toml(&mut self, input: &str) -> Result<String, SpecError> {
        let mixin = parse_mixin_toml(input)?;
        let id = mixin.id.clone();
        self.mixins.insert(id.clone(), mixin);
        Ok(id)
    }

    /// Loads every `*.toml` mixin file from a directory (ignoring subdirectories).
    pub fn load_dir(&mut self, dir: &Path) -> Result<usize, SpecError> {
        let entries = fs::read_dir(dir).map_err(|e| {
            SpecError::schema(format!("failed to read mixin dir {}: {e}", dir.display()))
        })?;
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| {
                SpecError::schema(format!("failed to scan mixin dir {}: {e}", dir.display()))
            })?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("toml") {
                let meta = fs::symlink_metadata(&path).map_err(|e| {
                    SpecError::schema(format!("failed to stat {}: {e}", path.display()))
                })?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(SpecError::schema(format!(
                        "mixin file {} must be a regular non-symlink file",
                        path.display()
                    )));
                }
                paths.push(path);
            }
        }
        paths.sort();
        let mut count = 0usize;
        for path in paths {
            let raw = fs::read_to_string(&path).map_err(|e| {
                SpecError::schema(format!("failed to read {}: {e}", path.display()))
            })?;
            self.insert_toml(&raw)?;
            count += 1;
        }
        Ok(count)
    }

    pub fn get(&self, id: &str) -> Option<&MixinSpec> {
        self.mixins.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.mixins.keys().map(String::as_str)
    }
}

/// Resolves `extends` mixins from raw `recipe.toml` text, preserving TOML field presence.
pub fn resolve_recipe_toml(
    input: &str,
    registry: &MixinRegistry,
) -> Result<ResolvedRecipe, SpecError> {
    let raw: RawRecipeOverlay =
        toml::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    if raw.schema != RECIPE_V2_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported recipe schema {:?}, expected {RECIPE_V2_SCHEMA:?}",
                raw.schema
            ),
            format!("set schema = {RECIPE_V2_SCHEMA:?}"),
        ));
    }
    for mixin_id in &raw.extends {
        if !is_valid_mixin_ref(mixin_id) {
            return Err(SpecError::schema(format!(
                "invalid extends entry {mixin_id:?}; expected <ns>:<id>@<major>"
            )));
        }
    }

    let ordered_mixins = resolve_mixin_order(&raw.extends, registry)?;
    let mut max_mixin_tier = CapabilityTier::Tier0;
    let mut acc = MergeAccumulator::new(raw.schema.clone(), raw.extends.clone(), raw.meta.clone(), raw.capabilities.clone());

    for mixin in &ordered_mixins {
        check_capability_ceiling(mixin, &raw.capabilities)?;
        max_mixin_tier = CapabilityTier::max_of(max_mixin_tier, mixin.effective_tier());
        acc.apply_overlay(&mixin.as_overlay());
    }

    let recipe_overlay = OverlayFields {
        match_info: raw.match_info.as_ref(),
        needs: raw.needs.as_ref(),
        launch: raw.launch.as_ref(),
        vfs: raw.vfs.as_ref(),
        config: &raw.config,
        patches: &raw.patches,
        network: raw.network.as_ref(),
        lifecycle: raw.lifecycle.as_ref(),
        performance: raw.performance.as_ref(),
        audio: raw.audio.as_ref(),
        input_routing: raw.input_routing.as_ref(),
        remote_play: raw.remote_play.as_ref(),
        options: &raw.options,
        verify: &raw.verify,
    };
    acc.apply_overlay(&recipe_overlay);

    let recipe = acc.finish()?;
    validate_recipe(&recipe)?;
    let computed_tier = CapabilityTier::max_of(max_mixin_tier, recipe.compute_base_tier());

    Ok(ResolvedRecipe {
        recipe,
        mixins_resolved: ordered_mixins.into_iter().map(|m| m.id.clone()).collect(),
        computed_tier,
    })
}

/// Resolves `extends` mixins starting from an already-parsed `RecipeV2`.
///
/// Prefer [`resolve_recipe_toml`] when raw TOML is available so omitted defaults in
/// `recipe.toml` do not shadow mixin settings.
pub fn resolve_recipe(
    recipe: &RecipeV2,
    registry: &MixinRegistry,
) -> Result<ResolvedRecipe, SpecError> {
    let serialized =
        toml::to_string(recipe).map_err(|e| SpecError::Serialize(e.to_string()))?;
    resolve_recipe_toml(&serialized, registry)
}

fn resolve_mixin_order<'a>(
    roots: &[String],
    registry: &'a MixinRegistry,
) -> Result<Vec<&'a MixinSpec>, SpecError> {
    let mut visiting = Vec::<String>::new();
    let mut visited = BTreeSet::<String>::new();
    let mut seen_majors = BTreeMap::<String, String>::new();
    let mut out = Vec::<&'a MixinSpec>::new();

    for id in roots {
        visit_mixin(
            id,
            registry,
            &mut visiting,
            &mut visited,
            &mut seen_majors,
            &mut out,
        )?;
    }
    Ok(out)
}

fn split_mixin_key(id: &str) -> (&str, &str) {
    id.rsplit_once('@').unwrap_or((id, ""))
}

fn visit_mixin<'a>(
    id: &str,
    registry: &'a MixinRegistry,
    visiting: &mut Vec<String>,
    visited: &mut BTreeSet<String>,
    seen_majors: &mut BTreeMap<String, String>,
    out: &mut Vec<&'a MixinSpec>,
) -> Result<(), SpecError> {
    if let Some(pos) = visiting.iter().position(|x| x == id) {
        let mut chain = visiting[pos..].to_vec();
        chain.push(id.to_string());
        return Err(SpecError::mixin_conflict(format!(
            "mixin inheritance cycle detected: {}",
            chain.join(" -> ")
        )));
    }

    let (base, _major) = split_mixin_key(id);
    if let Some(existing) = seen_majors.get(base)
        && existing != id
    {
        return Err(SpecError::mixin_conflict(format!(
            "incompatible mixin versions for '{base}': '{existing}' conflicts with '{id}'"
        )));
    }

    if visited.contains(id) {
        return Ok(());
    }

    let Some(mixin) = registry.get(id) else {
        let suggestion = suggest_closest(id, registry.ids()).map(|s| format!("did you mean `{s}`?"));
        return Err(SpecError::Validation {
            code: crate::error::ErrorCode::MixinConflict,
            message: match &suggestion {
                Some(hint) => format!("unknown mixin '{id}' ({hint})"),
                None => format!("unknown mixin '{id}'"),
            },
            suggestion,
        });
    };

    seen_majors.insert(base.to_string(), id.to_string());
    visiting.push(id.to_string());
    for parent in &mixin.extends {
        visit_mixin(parent, registry, visiting, visited, seen_majors, out)?;
    }
    visiting.pop();
    visited.insert(id.to_string());
    out.push(mixin);
    Ok(())
}

fn check_capability_ceiling(
    mixin: &MixinSpec,
    ceiling: &CapabilitiesSpec,
) -> Result<(), SpecError> {
    if let Some(req) = &mixin.capabilities {
        if let Some(m_net) = req.network
            && m_net > ceiling.network
        {
            let need = network_mode_label(m_net);
            let allow = network_mode_label(ceiling.network);
            return Err(SpecError::capability_escalation(
                format!(
                    "Mixin '{}' requires '{}', but recipe allows '{}'.",
                    mixin.id, need, allow
                ),
                format!("Set capabilities.network = \"{need}\" in recipe.toml."),
            ));
        }

        if let Some(reads) = &req.fs_read {
            for alias in reads {
                if !ceiling.fs_read.contains(alias) {
                    let label = fs_read_label(*alias);
                    return Err(SpecError::capability_escalation(
                        format!(
                            "Mixin '{}' requires fs_read '{label}', which is not allowed by recipe.",
                            mixin.id
                        ),
                        format!("Add \"{label}\" to capabilities.fs_read in recipe.toml."),
                    ));
                }
            }
        }

        if let Some(writes) = &req.fs_write {
            for alias in writes {
                if !ceiling.fs_write.contains(alias) {
                    let label = fs_write_label(*alias);
                    return Err(SpecError::capability_escalation(
                        format!(
                            "Mixin '{}' requires fs_write '{label}', which is not allowed by recipe.",
                            mixin.id
                        ),
                        format!("Add \"{label}\" to capabilities.fs_write in recipe.toml."),
                    ));
                }
            }
        }

        if let Some(ports) = &req.allowed_ports {
            for rule in ports {
                if !ceiling.allowed_ports.contains(rule) {
                    let proto = protocol_label(rule.proto);
                    return Err(SpecError::capability_escalation(
                        format!(
                            "Mixin '{}' requires allowed port {proto}/{}, which is not allowed by recipe.",
                            mixin.id, rule.port
                        ),
                        format!(
                            "Add {{ proto = \"{proto}\", port = {} }} to capabilities.allowed_ports in recipe.toml.",
                            rule.port
                        ),
                    ));
                }
            }
        }

        if req.hide_unassigned_hidraw == Some(false) && ceiling.hide_unassigned_hidraw {
            return Err(SpecError::capability_escalation(
                format!(
                    "Mixin '{}' sets hide_unassigned_hidraw = false, but recipe enforces true.",
                    mixin.id
                ),
                "Set capabilities.hide_unassigned_hidraw = false in recipe.toml.",
            ));
        }

        if req.allow_wasm_plugin == Some(true) && !ceiling.allow_wasm_plugin {
            return Err(SpecError::capability_escalation(
                format!(
                    "Mixin '{}' requires allow_wasm_plugin = true, but recipe sets false.",
                    mixin.id
                ),
                "Set capabilities.allow_wasm_plugin = true in recipe.toml.",
            ));
        }

        if req.allow_unsandboxed_helper == Some(true) && !ceiling.allow_unsandboxed_helper {
            return Err(SpecError::capability_escalation(
                format!(
                    "Mixin '{}' requires allow_unsandboxed_helper = true, but recipe sets false.",
                    mixin.id
                ),
                "Set capabilities.allow_unsandboxed_helper = true in recipe.toml.",
            ));
        }
    }

    if let Some(net) = &mixin.network
        && let Some(strategy) = &net.strategy
        && strategy.iter().any(|s| {
            matches!(
                s,
                NetworkStrategy::SplitNetns
                    | NetworkStrategy::Relay
                    | NetworkStrategy::HybridOnline
            )
        })
        && ceiling.network < NetworkMode::VirtualLanOnly
    {
        let allow = network_mode_label(ceiling.network);
        return Err(SpecError::capability_escalation(
            format!(
                "Mixin '{}' uses virtual/internet network strategy, but recipe allows '{}'.",
                mixin.id, allow
            ),
            "Set capabilities.network = \"virtual_lan_only\" in recipe.toml.",
        ));
    }

    Ok(())
}

const fn network_mode_label(mode: NetworkMode) -> &'static str {
    match mode {
        NetworkMode::None => "none",
        NetworkMode::Loopback => "loopback",
        NetworkMode::Lan => "lan",
        NetworkMode::VirtualLanOnly => "virtual_lan_only",
        NetworkMode::Internet => "internet",
    }
}

const fn fs_read_label(alias: FsReadAlias) -> &'static str {
    match alias {
        FsReadAlias::GameDir => "$GAMEDIR",
        FsReadAlias::Mods => "$MODS",
        FsReadAlias::Runtime => "$RUNTIME",
    }
}

const fn fs_write_label(alias: FsWriteAlias) -> &'static str {
    match alias {
        FsWriteAlias::Saves => "$SAVES",
        FsWriteAlias::WinData => "$WINDATA",
        FsWriteAlias::Home => "$HOME",
        FsWriteAlias::Prefix => "$PREFIX",
        FsWriteAlias::Tmp => "$TMP",
    }
}

const fn protocol_label(proto: Protocol) -> &'static str {
    match proto {
        Protocol::Tcp => "tcp",
        Protocol::Udp => "udp",
    }
}

struct OverlayFields<'a> {
    match_info: Option<&'a PartialMatchSpec>,
    needs: Option<&'a PartialNeedsSpec>,
    launch: Option<&'a PartialLaunchSpec>,
    vfs: Option<&'a PartialVfsSpec>,
    config: &'a [ConfigOp],
    patches: &'a [PatchOp],
    network: Option<&'a PartialNetworkSpec>,
    lifecycle: Option<&'a PartialLifecycleSpec>,
    performance: Option<&'a PartialPerformanceSpec>,
    audio: Option<&'a PartialAudioSpec>,
    input_routing: Option<&'a PartialInputRoutingSpec>,
    remote_play: Option<&'a PartialRemotePlaySpec>,
    options: &'a [OptionSpec],
    verify: &'a [VerifyProbe],
}

struct MergeAccumulator {
    schema: String,
    extends: Vec<String>,
    meta: RecipeMeta,
    match_info: MatchSpec,
    needs: NeedsSpec,
    capabilities: CapabilitiesSpec,
    launch_exe: Option<String>,
    launch_runner: RunnerKind,
    launch_umu_gameid: Option<String>,
    launch_umu_store: Option<String>,
    launch_ntsync: NtsyncMode,
    launch_min_vram_mb: u32,
    launch_args: Vec<String>,
    launch_env: BTreeMap<String, String>,
    launch_ready_when: Option<ReadyExpr>,
    vfs: VfsSpec,
    config: Vec<ConfigOp>,
    patches: Vec<PatchOp>,
    network: NetworkSpec,
    lifecycle: LifecycleSpec,
    performance: PerformanceSpec,
    audio: AudioSpec,
    input_routing: InputRoutingSpec,
    remote_play: RemotePlaySpec,
    options: Vec<OptionSpec>,
    verify: Vec<VerifyProbe>,
}

impl MergeAccumulator {
    fn new(
        schema: String,
        extends: Vec<String>,
        meta: RecipeMeta,
        capabilities: CapabilitiesSpec,
    ) -> Self {
        Self {
            schema,
            extends,
            meta,
            match_info: MatchSpec::default(),
            needs: NeedsSpec::default(),
            capabilities,
            launch_exe: None,
            launch_runner: RunnerKind::default(),
            launch_umu_gameid: None,
            launch_umu_store: None,
            launch_ntsync: NtsyncMode::default(),
            launch_min_vram_mb: 0,
            launch_args: Vec::new(),
            launch_env: BTreeMap::new(),
            launch_ready_when: None,
            vfs: VfsSpec::default(),
            config: Vec::new(),
            patches: Vec::new(),
            network: NetworkSpec::default(),
            lifecycle: LifecycleSpec::default(),
            performance: PerformanceSpec::default(),
            audio: AudioSpec::default(),
            input_routing: InputRoutingSpec::default(),
            remote_play: RemotePlaySpec::default(),
            options: Vec::new(),
            verify: Vec::new(),
        }
    }

    fn apply_overlay(&mut self, ov: &OverlayFields<'_>) {
        if let Some(m) = ov.match_info {
            if let Some(v) = m.steam_appid {
                self.match_info.steam_appid = Some(v);
            }
            if let Some(v) = m.store {
                self.match_info.store = Some(v);
            }
            if let Some(names) = &m.exe_names {
                union_push(&mut self.match_info.exe_names, names);
            }
            if let Some(bids) = &m.tested_build_ids {
                union_push(&mut self.match_info.tested_build_ids, bids);
            }
            if let Some(shas) = &m.exe_sha256 {
                union_push(&mut self.match_info.exe_sha256, shas);
            }
        }

        if let Some(n) = ov.needs {
            if let Some(v) = n.distinct_identity {
                self.needs.distinct_identity = v;
            }
            if let Some(lan) = &n.lan_discovery {
                match &mut self.needs.lan_discovery {
                    Some(existing) => {
                        existing.protocol = lan.protocol;
                        union_push(&mut existing.ports, &lan.ports);
                    }
                    None => self.needs.lan_discovery = Some(lan.clone()),
                }
            }
            if let Some(v) = n.input_without_focus {
                self.needs.input_without_focus = v;
            }
            if let Some(v) = n.single_instance_lock {
                self.needs.single_instance_lock = v;
            }
        }

        if let Some(l) = ov.launch {
            if let Some(v) = &l.exe {
                self.launch_exe = Some(v.clone());
            }
            if let Some(v) = l.runner {
                self.launch_runner = v;
            }
            if let Some(v) = &l.umu_gameid {
                self.launch_umu_gameid = Some(v.clone());
            }
            if let Some(v) = &l.umu_store {
                self.launch_umu_store = Some(v.clone());
            }
            if let Some(v) = l.ntsync {
                self.launch_ntsync = v;
            }
            if let Some(v) = l.min_vram_mb {
                self.launch_min_vram_mb = v;
            }
            if let Some(args) = &l.args {
                if args.first().map(String::as_str) == Some("$REPLACE") {
                    self.launch_args = args[1..].to_vec();
                } else {
                    self.launch_args.extend(args.iter().cloned());
                }
            }
            if let Some(env) = &l.env {
                for (k, v) in env {
                    self.launch_env.insert(k.clone(), v.clone());
                }
            }
            if let Some(ready) = &l.ready_when {
                self.launch_ready_when = Some(ready.clone());
            }
        }

        if let Some(v) = ov.vfs {
            if let Some(s) = v.strategy {
                self.vfs.strategy = s;
            }
            if let Some(layers) = &v.layers {
                if layers.first().is_some_and(|l| l.id == "$REPLACE") {
                    self.vfs.layers = layers[1..].to_vec();
                } else {
                    self.vfs.layers.extend(layers.iter().cloned());
                }
            }
            if let Some(pp) = &v.persistent_paths {
                union_push(&mut self.vfs.persistent_paths, pp);
            }
        }

        for cfg in ov.config {
            merge_config_op(&mut self.config, cfg);
        }

        self.patches.extend(ov.patches.iter().cloned());

        if let Some(net) = ov.network {
            if let Some(strategy) = &net.strategy
                && !strategy.is_empty()
            {
                self.network.strategy = strategy.clone();
            }
            if let Some(id) = &net.identity {
                if let Some(v) = id.steam_id {
                    self.network.identity.steam_id = v;
                }
                if let Some(v) = id.hwid_mode {
                    self.network.identity.hwid_mode = v;
                }
            }
        }

        if let Some(lc) = ov.lifecycle {
            if let Some(v) = lc.boot_policy {
                self.lifecycle.boot_policy = v;
            }
            if let Some(v) = lc.stagger_ms {
                self.lifecycle.stagger_ms = Some(v);
            }
            if let Some(v) = lc.drop_in {
                self.lifecycle.drop_in = v;
            }
            if let Some(v) = lc.drop_out {
                self.lifecycle.drop_out = v;
            }
            if let Some(v) = lc.on_resize {
                self.lifecycle.on_resize = v;
            }
            if let Some(v) = lc.restart_policy {
                self.lifecycle.restart_policy = v;
            }
            if let Some(pl) = &lc.lobby {
                let lobby = self.lifecycle.lobby.get_or_insert_with(LobbySpec::default);
                if let Some(v) = pl.enabled {
                    lobby.enabled = v;
                }
                if let Some(v) = &pl.host_ready {
                    lobby.host_ready = Some(v.clone());
                }
                if let Some(v) = pl.join_timeout_ms {
                    lobby.join_timeout_ms = Some(v);
                }
                if let Some(v) = pl.host_seat {
                    lobby.host_seat = v;
                }
                if let Some(v) = pl.expected_peers {
                    lobby.expected_peers = Some(v);
                }
                if let Some(v) = pl.join_method {
                    lobby.join_method = v;
                }
                if let Some(v) = pl.anti_cheat {
                    lobby.anti_cheat = v;
                }
            }
        }

        if let Some(perf) = ov.performance {
            if let Some(v) = perf.cgroups_weight {
                self.performance.cgroups_weight = Some(v);
            }
            if let Some(v) = perf.default_upscaler {
                self.performance.default_upscaler = v;
            }
            if let Some(v) = perf.sharpness {
                self.performance.sharpness = Some(v);
            }
            if let Some(v) = perf.render_scale_default {
                self.performance.render_scale_default = Some(v);
            }
            if let Some(v) = perf.cgroups_cpu_weight {
                self.performance.cgroups_cpu_weight = Some(v);
            }
            if let Some(v) = perf.cgroups_io_weight {
                self.performance.cgroups_io_weight = Some(v);
            }
            if let Some(v) = &perf.prefer_vk_device {
                self.performance.prefer_vk_device = Some(v.clone());
            }
            if let Some(v) = perf.allow_frame_gen {
                self.performance.allow_frame_gen = v;
            }
            if let Some(v) = perf.frame_gen_tool {
                self.performance.frame_gen_tool = v;
            }
            if let Some(v) = perf.frame_gen_user_attested {
                self.performance.frame_gen_user_attested = v;
            }
            if let Some(v) = &perf.frame_gen_version {
                self.performance.frame_gen_version = Some(v.clone());
            }
        }

        if let Some(audio) = ov.audio
            && let Some(p) = audio.profile
        {
            self.audio.profile = p;
        }

        if let Some(inp) = ov.input_routing {
            if let Some(v) = &inp.exit_chord {
                self.input_routing.exit_chord = Some(v.clone());
            }
            if let Some(v) = inp.rumble_scale {
                self.input_routing.rumble_scale = Some(v);
            }
            if let Some(v) = inp.pad_identity {
                self.input_routing.pad_identity = v;
            }
        }

        if let Some(rp) = ov.remote_play {
            if let Some(v) = rp.supported {
                self.remote_play.supported = v;
            }
            if let Some(v) = rp.default_max_bitrate_mbps {
                self.remote_play.default_max_bitrate_mbps = Some(v);
            }
            if let Some(v) = &rp.preferred_input {
                self.remote_play.preferred_input = Some(v.clone());
            }
        }

        for opt in ov.options {
            if let Some(existing) = self.options.iter_mut().find(|o| o.id == opt.id) {
                *existing = opt.clone();
            } else {
                self.options.push(opt.clone());
            }
        }

        self.verify.extend(ov.verify.iter().cloned());
    }

    fn finish(self) -> Result<RecipeV2, SpecError> {
        let exe = self
            .launch_exe
            .ok_or_else(|| SpecError::schema("launch.exe is required (from recipe or mixin)"))?;
        let ready_when = self.launch_ready_when.ok_or_else(|| {
            SpecError::schema("launch.ready_when is required (from recipe or mixin)")
        })?;

        Ok(RecipeV2 {
            schema: self.schema,
            extends: self.extends,
            meta: self.meta,
            match_info: self.match_info,
            needs: self.needs,
            capabilities: self.capabilities,
            launch: LaunchSpec {
                exe,
                runner: self.launch_runner,
                umu_gameid: self.launch_umu_gameid,
                umu_store: self.launch_umu_store,
                ntsync: self.launch_ntsync,
                min_vram_mb: self.launch_min_vram_mb,
                args: self.launch_args,
                env: self.launch_env,
                ready_when,
            },
            vfs: self.vfs,
            config: self.config,
            patches: self.patches,
            network: self.network,
            lifecycle: self.lifecycle,
            performance: self.performance,
            audio: self.audio,
            input_routing: self.input_routing,
            remote_play: self.remote_play,
            options: self.options,
            verify: self.verify,
        })
    }
}

fn union_push<T: PartialEq + Clone>(dst: &mut Vec<T>, incoming: &[T]) {
    for item in incoming {
        if !dst.contains(item) {
            dst.push(item.clone());
        }
    }
}

fn deep_merge_value(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Object(dst_map), Value::Object(src_map)) => {
            for (k, v) in src_map {
                match dst_map.get_mut(k) {
                    Some(existing) => deep_merge_value(existing, v),
                    None => {
                        dst_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (dst_slot, src_val) => {
            *dst_slot = src_val.clone();
        }
    }
}

fn merge_config_op(acc: &mut Vec<ConfigOp>, incoming: &ConfigOp) {
    if let Some(existing) = acc
        .iter_mut()
        .find(|c| c.root == incoming.root && c.file == incoming.file && c.format == incoming.format)
    {
        existing.merge = incoming.merge;
        for (k, v) in &incoming.set {
            match existing.set.get_mut(k) {
                Some(prev) => deep_merge_value(prev, v),
                None => {
                    existing.set.insert(k.clone(), v.clone());
                }
            }
        }
        for op in &incoming.ops {
            if let Some(prev) = existing.ops.iter_mut().find(|o| o.path == op.path) {
                *prev = op.clone();
            } else {
                existing.ops.push(op.clone());
            }
        }
    } else {
        acc.push(incoming.clone());
    }
}
