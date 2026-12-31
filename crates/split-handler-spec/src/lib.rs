// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure Rust specification, validation, and JSON Schema 2020-12 generator for SplitGames Handler v2.

pub mod error;
pub mod lock;
pub mod mixin;
pub mod permissions;
pub mod plan;
pub mod receipt;
pub mod recipe;
pub mod schema;
pub mod smoke;
pub mod types;
pub mod validate;

pub use error::{CliErrorEnvelope, ErrorCode, SpecError, levenshtein, suggest_closest};
pub use lock::{ArtifactRole, ArtifactTargetLayer, LockArtifact, RECIPE_LOCK_SCHEMA, RecipeLock};
pub use mixin::{
    MIXIN_V1_SCHEMA, MixinRegistry, MixinSpec, PartialAudioSpec, PartialCapabilitiesSpec,
    PartialInputRoutingSpec, PartialLaunchSpec, PartialLifecycleSpec, PartialLobbySpec,
    PartialMatchSpec,
    PartialNeedsSpec, PartialNetworkIdentitySpec, PartialNetworkSpec, PartialPerformanceSpec,
    PartialRemotePlaySpec, PartialVfsSpec, ResolvedRecipe, parse_mixin_toml, resolve_recipe,
    resolve_recipe_toml, validate_mixin,
};
pub use permissions::{PermissionDiff, PermissionItem, PermissionSummary};
pub use plan::{
    ConfigDiffAction, ConfigKeyDiff, HostSummary, PLAN_LOCK_SCHEMA, PatchPlanStatus, PlanLock,
    PlannedPatch, SeatPlan,
};
pub use receipt::{
    COMPAT_REPORT_SCHEMA, CompatReportEntry, GpuVendor, ProbeCheckResult, ProbeStatus,
    RECEIPT_SCHEMA, ReportOutcome, VerificationReceipt, compat_success_badge,
    contains_forbidden_pii, parse_compat_report_json, parse_receipt_json, sanitize_no_pii_label,
    validate_compat_report_entry, validate_receipt,
};
pub use recipe::{
    AudioProfile, AudioSpec, BootPolicy, CapabilitiesSpec, ConfigFormat, ConfigMergeMode, ConfigOp,
    ConfigPatchEntry, ConfigRoot, HwidMode, InputRoutingSpec, LanDiscoverySpec, LaunchSpec,
    LifecycleSpec, LobbyJoinMethod, LobbySpec, MatchSpec, NeedsSpec, NetworkIdentitySpec,
    NetworkSpec, NetworkStrategy,
    OptionSpec, OptionType, PadEventMode, PadIdentity, PatchKind, PatchMismatchPolicy, PatchOp,
    FrameGenTool, PerformanceSpec, RECIPE_V2_SCHEMA, ReadyExpr, RecipeMeta, RecipeV2,
    RemotePlaySpec,
    ResizePolicy, RestartPolicy, SteamIdMode, UpscalerMode, VerifyProbe, VfsLayer, VfsLayerKind,
    VfsSpec,
};
pub use schema::{
    compat_report_v1_schema_json, generate_schema_json, plan_lock_v1_schema_json,
    receipt_v1_schema_json, recipe_lock_v1_schema_json, recipe_v2_schema_json,
};
pub use smoke::{
    SMOKE_BACKEND_HEADLESS, SMOKE_SCHEMA, SmokeAssertions, SmokeConfig, parse_smoke_toml,
    validate_smoke_config,
};
pub use types::{
    CapabilityTier, FsReadAlias, FsWriteAlias, GameMode, NetworkMode, NtsyncMode, PortRule,
    Protocol, RunnerKind, SingleInstanceLock, StoreKind, Timestamp, VfsStrategy,
};
pub use validate::{
    FORBIDDEN_BINARY_EXTS, has_forbidden_binary_ext, option_default_string, parse_plan_lock_json,
    parse_recipe_lock_toml, parse_recipe_toml, resolve_recipe_options, validate_option_value,
    validate_plan_lock, validate_recipe, validate_recipe_lock, validate_safe_rel_path,
};
