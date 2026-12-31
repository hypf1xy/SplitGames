// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use schemars::JsonSchema;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::{
    CapabilityTier, FsReadAlias, FsWriteAlias, GameMode, NetworkMode, NtsyncMode, PortRule,
    Protocol, RunnerKind, SingleInstanceLock, StoreKind, VfsStrategy,
};

pub const RECIPE_V2_SCHEMA: &str = "splitgames.recipe/v2";

/// Declarative Handler v2 source recipe (`recipe.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeV2 {
    pub schema: String,
    #[serde(default)]
    pub extends: Vec<String>,
    pub meta: RecipeMeta,
    #[serde(rename = "match", default)]
    pub match_info: MatchSpec,
    #[serde(default)]
    pub needs: NeedsSpec,
    pub capabilities: CapabilitiesSpec,
    pub launch: LaunchSpec,
    #[serde(default)]
    pub vfs: VfsSpec,
    #[serde(default)]
    pub config: Vec<ConfigOp>,
    #[serde(default)]
    pub patches: Vec<PatchOp>,
    #[serde(default)]
    pub network: NetworkSpec,
    #[serde(default)]
    pub lifecycle: LifecycleSpec,
    #[serde(default)]
    pub performance: PerformanceSpec,
    #[serde(default)]
    pub audio: AudioSpec,
    #[serde(default)]
    pub input_routing: InputRoutingSpec,
    #[serde(default)]
    pub remote_play: RemotePlaySpec,
    #[serde(default)]
    pub options: Vec<OptionSpec>,
    #[serde(default)]
    pub verify: Vec<VerifyProbe>,
}

impl RecipeV2 {
    /// Computes the base capability tier from the recipe's own declarations.
    ///
    /// Note: Mixin-merged tier calculation (`max(mixin_tiers, recipe_tier)`) is handled
    /// by the mixin resolver (P1-03).
    pub fn compute_base_tier(&self) -> CapabilityTier {
        if self.capabilities.allow_unsandboxed_helper {
            return CapabilityTier::Legacy;
        }
        if matches!(
            self.capabilities.network,
            NetworkMode::VirtualLanOnly | NetworkMode::Internet
        ) || self
            .network
            .strategy
            .iter()
            .any(|s| matches!(s, NetworkStrategy::SplitNetns | NetworkStrategy::Relay | NetworkStrategy::HybridOnline))
        {
            return CapabilityTier::Tier3;
        }
        let uses_overlay_emu_or_mod = self
            .vfs
            .layers
            .iter()
            .any(|l| matches!(l.kind, VfsLayerKind::Emulator | VfsLayerKind::Modpack))
            || self.network.strategy.iter().any(|s| {
                matches!(
                    s,
                    NetworkStrategy::GbeForkRegular
                        | NetworkStrategy::GbeForkExperimental
                        | NetworkStrategy::ColdClientLoader
                        | NetworkStrategy::EosNemirtingas
                        | NetworkStrategy::GogGalaxy
                        | NetworkStrategy::DedicatedSidecar
                )
            });
        if uses_overlay_emu_or_mod {
            return CapabilityTier::Tier2;
        }
        if self.capabilities.allow_wasm_plugin {
            return CapabilityTier::Tier1;
        }
        CapabilityTier::Tier0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeMeta {
    pub slug: String,
    pub name: String,
    pub version: Version,
    #[serde(default)]
    pub mode: GameMode,
    pub min_players: u8,
    pub max_players: u8,
    #[serde(default)]
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatchSpec {
    #[serde(default)]
    pub steam_appid: Option<u32>,
    #[serde(default)]
    pub store: Option<StoreKind>,
    #[serde(default)]
    pub exe_names: Vec<String>,
    #[serde(default)]
    pub tested_build_ids: Vec<String>,
    #[serde(default)]
    pub exe_sha256: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NeedsSpec {
    #[serde(default)]
    pub distinct_identity: bool,
    #[serde(default)]
    pub lan_discovery: Option<LanDiscoverySpec>,
    #[serde(default)]
    pub input_without_focus: bool,
    #[serde(default)]
    pub single_instance_lock: SingleInstanceLock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LanDiscoverySpec {
    pub protocol: Protocol,
    pub ports: Vec<u16>,
}

fn default_fs_read() -> Vec<FsReadAlias> {
    vec![FsReadAlias::GameDir]
}

fn default_fs_write() -> Vec<FsWriteAlias> {
    vec![FsWriteAlias::Saves]
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilitiesSpec {
    #[serde(default = "default_fs_read")]
    pub fs_read: Vec<FsReadAlias>,
    #[serde(default = "default_fs_write")]
    pub fs_write: Vec<FsWriteAlias>,
    #[serde(default)]
    pub network: NetworkMode,
    #[serde(default)]
    pub allowed_ports: Vec<PortRule>,
    #[serde(default = "default_true")]
    pub hide_unassigned_hidraw: bool,
    #[serde(default)]
    pub allow_wasm_plugin: bool,
    #[serde(default)]
    pub allow_unsandboxed_helper: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaunchSpec {
    pub exe: String,
    #[serde(default)]
    pub runner: RunnerKind,
    #[serde(default)]
    pub umu_gameid: Option<String>,
    #[serde(default)]
    pub umu_store: Option<String>,
    #[serde(default)]
    pub ntsync: NtsyncMode,
    #[serde(default)]
    pub min_vram_mb: u32,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub ready_when: ReadyExpr,
}

/// Declarative readiness DAG expression replacing fixed `sleep` delays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReadyExpr {
    GamescopeReadyFd,
    AllOf(Vec<ReadyExpr>),
    AnyOf(Vec<ReadyExpr>),
    WindowMapped {
        timeout_ms: u64,
    },
    PortListening {
        proto: Protocol,
        port: u16,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    LogMatch {
        pattern: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    FileExists {
        path: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VfsSpec {
    #[serde(default)]
    pub strategy: VfsStrategy,
    #[serde(default)]
    pub layers: Vec<VfsLayer>,
    #[serde(default)]
    pub persistent_paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VfsLayerKind {
    Emulator,
    Modpack,
    HandlerAssets,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VfsLayer {
    pub kind: VfsLayerKind,
    pub id: String,
    #[serde(default)]
    pub optional_flag: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConfigRoot {
    Game,
    Windata,
    Home,
    Prefix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConfigFormat {
    Ini,
    Xml,
    Json,
    Toml,
    Yaml,
    Vdf,
    Cfg,
    Registry,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigMergeMode {
    #[default]
    OwnedKeys3way,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigOp {
    pub root: ConfigRoot,
    pub file: String,
    pub format: ConfigFormat,
    #[serde(default)]
    pub merge: ConfigMergeMode,
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    #[serde(default)]
    pub ops: Vec<ConfigPatchEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigPatchEntry {
    pub path: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub remove: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PatchKind {
    Aob,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PatchMismatchPolicy {
    Warn,
    Skip,
    #[default]
    Abort,
}

const fn default_expected_matches() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchOp {
    pub kind: PatchKind,
    pub file: String,
    pub pattern: String,
    pub replace_at: usize,
    pub replace_bytes: String,
    #[serde(default = "default_expected_matches")]
    pub expected_matches: u32,
    #[serde(default)]
    pub target_sha256: Option<String>,
    #[serde(default)]
    pub on_mismatch: PatchMismatchPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkStrategy {
    NativeLan,
    GbeForkRegular,
    GbeForkExperimental,
    ColdClientLoader,
    EosNemirtingas,
    GogGalaxy,
    DedicatedSidecar,
    SplitNetns,
    Relay,
    HybridOnline,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SteamIdMode {
    #[default]
    ProfileDeterministic,
    RandomPerSession,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HwidMode {
    #[default]
    Host,
    VirtualPerSeat,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NetworkIdentitySpec {
    #[serde(default)]
    pub steam_id: SteamIdMode,
    #[serde(default)]
    pub hwid_mode: HwidMode,
}

fn default_network_strategy() -> Vec<NetworkStrategy> {
    vec![NetworkStrategy::NativeLan]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NetworkSpec {
    #[serde(default = "default_network_strategy")]
    pub strategy: Vec<NetworkStrategy>,
    #[serde(default)]
    pub identity: NetworkIdentitySpec,
}

impl Default for NetworkSpec {
    fn default() -> Self {
        Self {
            strategy: default_network_strategy(),
            identity: NetworkIdentitySpec::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BootPolicy {
    Parallel,
    #[default]
    SequentialUntilReady,
    StaggerMs,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResizePolicy {
    #[default]
    None,
    RestartSeat,
    NotifyBridge,
    WasmHook,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RestartPolicy {
    Never,
    #[default]
    Prompt,
    HotRespawnSlot,
}

/// How a non-host seat is told to join the host's lobby (Section 6.4 priority:
/// CLI arg -> console command -> config -> virtual input macro as last resort).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LobbyJoinMethod {
    CliArg,
    ConsoleCommand,
    #[default]
    Config,
    VirtualInputMacro,
}

fn default_lobby_host_seat() -> u8 {
    1
}

/// Optional lobby orchestration: host seat opens first, waits for `host_ready`,
/// then the remaining seats join sequentially and `peers_discovered` is verified.
/// Disabled (fail-closed) for games with online anti-cheat (Section 6.12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LobbySpec {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub host_ready: Option<ReadyExpr>,
    #[serde(default)]
    pub join_timeout_ms: Option<u64>,
    #[serde(default = "default_lobby_host_seat")]
    pub host_seat: u8,
    #[serde(default)]
    pub expected_peers: Option<u8>,
    #[serde(default)]
    pub join_method: LobbyJoinMethod,
    #[serde(default)]
    pub anti_cheat: bool,
}

impl Default for LobbySpec {
    fn default() -> Self {
        Self {
            enabled: false,
            host_ready: None,
            join_timeout_ms: None,
            host_seat: 1,
            expected_peers: None,
            join_method: LobbyJoinMethod::Config,
            anti_cheat: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LifecycleSpec {
    #[serde(default)]
    pub boot_policy: BootPolicy,
    #[serde(default)]
    pub stagger_ms: Option<u64>,
    #[serde(default)]
    pub drop_in: bool,
    #[serde(default)]
    pub drop_out: bool,
    #[serde(default)]
    pub on_resize: ResizePolicy,
    #[serde(default)]
    pub restart_policy: RestartPolicy,
    #[serde(default)]
    pub lobby: Option<LobbySpec>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum UpscalerMode {
    #[default]
    None,
    Fsr,
    Nis,
    Sgsr,
    Integer,
}

/// Opt-in frame-generation tool toggle (P3-05). The tool itself (shader /
/// `Lossless.dll`) is never distributed by SplitGames; the user attests they
/// installed and pinned it themselves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FrameGenTool {
    #[default]
    #[serde(rename = "none")]
    None,
    /// lsfg-vk (pinned 2.1.0; LSFG 4.0).
    #[serde(rename = "lsfg-vk")]
    LsfgVk,
    /// MAKO (pinned 5.9.0).
    #[serde(rename = "mako")]
    Mako,
}

impl FrameGenTool {
    /// Exact pinned version required for this tool (fail-closed).
    pub fn pinned_version(self) -> Option<&'static str> {
        match self {
            FrameGenTool::None => None,
            FrameGenTool::LsfgVk => Some("2.1.0"),
            FrameGenTool::Mako => Some("5.9.0"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PerformanceSpec {
    /// Legacy single weight: applies to both cpu.weight and io.weight when the
    /// split weights below are unset.
    #[serde(default)]
    pub cgroups_weight: Option<u32>,
    /// cgroups v2 `cpu.weight` (1..=10000).
    #[serde(default)]
    pub cgroups_cpu_weight: Option<u32>,
    /// cgroups v2 `io.weight` (1..=10000).
    #[serde(default)]
    pub cgroups_io_weight: Option<u32>,
    #[serde(default)]
    pub default_upscaler: UpscalerMode,
    /// gamescope `--sharpness` (0..=20).
    #[serde(default)]
    pub sharpness: Option<f32>,
    /// gamescope `-m` maximum scale factor (>0, <=4).
    #[serde(default)]
    pub render_scale_default: Option<f32>,
    /// gamescope `--prefer-vk-device` PCI id, e.g. `1002:7300`.
    #[serde(default)]
    pub prefer_vk_device: Option<String>,
    #[serde(default)]
    pub allow_frame_gen: bool,
    /// Frame-generation tool toggle; requires `allow_frame_gen`, user attestation
    /// and the pinned version.
    #[serde(default)]
    pub frame_gen_tool: FrameGenTool,
    #[serde(default)]
    pub frame_gen_user_attested: bool,
    #[serde(default)]
    pub frame_gen_version: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioProfile {
    #[default]
    TvBalanced,
    P1MusicOnly,
    PerSeatHeadset,
    P1Only,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AudioSpec {
    #[serde(default)]
    pub profile: AudioProfile,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PadIdentity {
    #[default]
    Xinput,
    SonyXinput,
    Dualsense,
    KbmProxy,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputRoutingSpec {
    #[serde(default)]
    pub exit_chord: Option<String>,
    #[serde(default)]
    pub rumble_scale: Option<f32>,
    #[serde(default)]
    pub pad_identity: PadIdentity,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemotePlaySpec {
    #[serde(default)]
    pub supported: bool,
    #[serde(default)]
    pub default_max_bitrate_mbps: Option<u32>,
    #[serde(default)]
    pub preferred_input: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OptionType {
    Bool,
    Enum,
    Int,
    String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub option_type: OptionType,
    pub default: Value,
    pub label: String,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    #[serde(default)]
    pub pattern: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PadEventMode {
    OwnOnly,
    Any,
    Ignore,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyProbe {
    pub after_sec: u64,
    #[serde(default)]
    pub window_visible: Option<bool>,
    #[serde(default)]
    pub game_dir_untouched: Option<bool>,
    #[serde(default)]
    pub pad_events: Option<PadEventMode>,
    #[serde(default)]
    pub peers_discovered: Option<u8>,
    #[serde(default)]
    pub expected_ports_udp: Vec<u16>,
    #[serde(default)]
    pub expected_ports_tcp: Vec<u16>,
    #[serde(default)]
    pub min_nonzero_frame_variance: Option<f64>,
}
