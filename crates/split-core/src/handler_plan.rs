// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic Handler v2 plan compiler, diff, `owned_keys_3way` apply, and atomic rollback.
//!
//! Derived state lives under `$XDG_DATA_HOME/split-screen/plans/<slug>/` (via [`base_dir`]):
//! - `plan.lock`: canonical JSON compiled execution plan (`splitgames.plan/v1`)
//! - `owned-state.json`: per-key `last_applied_hash` (SHA-256) map for 3-way merging
//! - `snapshots/<ts>-<id>.tar.zst`: hardened `split-backup` snapshot created before `apply`
//! - `latest.json`: metadata pointing to the latest applied snapshot for `rollback`
//!
//! Source `recipe.toml` files and `$GAMEDIR` are never modified.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::mem::DropGuard;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use split_handler_spec::{
    CliErrorEnvelope, ConfigDiffAction, ConfigFormat, ConfigKeyDiff, ConfigMergeMode, ConfigRoot,
    ErrorCode, HostSummary, MixinRegistry, PLAN_LOCK_SCHEMA, PatchKind, PatchOp, PlannedPatch,
    PlanLock, RecipeV2, ResolvedRecipe, SeatPlan, SpecError, Timestamp, VfsStrategy,
    parse_plan_lock_json, resolve_recipe_options, resolve_recipe_toml, suggest_closest,
    validate_plan_lock, validate_safe_rel_path,
};

use crate::archive::{ensure_no_symlink_components, safe_join, validate_rel_path};
use crate::backup::{export_snapshot_archive, read_snapshot_archive};
use crate::build_guard::evaluate_build_match;
use crate::config_patch::{
    ConfigPatchOp, ParsedConfigDoc, apply_config_ops, normalize_value_for_format,
};
use crate::paths::SplitPaths;
use crate::performance::{
    effective_cgroup_weights, frame_gen_summary, gamescope_performance_args_checked,
};
use crate::provider::{
    NetIsolationBackend, ProviderAvailability, derive_seat_identity, plan_provider, strategy_id,
};
use crate::run::doctor::{SystemDoctorReport, collect_system_report};
use crate::sha256::sha256_hex;
use crate::sigpatch::{apply_aob_patches_to_bytes, plan_aob_patch, read_target_regular};
use crate::sysutil::{base_dir, valid_slug, write_atomic};

pub const PLANS_DIR_NAME: &str = "plans";
pub const PLAN_LOCK_FILE: &str = "plan.lock";
pub const OWNED_STATE_FILE: &str = "owned-state.json";
pub const LATEST_FILE: &str = "latest.json";
pub const OPTIONS_FILE: &str = "options.json";
pub const SNAPSHOTS_DIR_NAME: &str = "snapshots";
pub const SNAPSHOT_FORMAT: &str = "splitgames-handler-snapshot-v1";
pub const OWNED_STATE_SCHEMA: &str = "splitgames.owned-state/v1";

const MAX_RECIPE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PLAN_BYTES: u64 = 16 * 1024 * 1024;
const STATE_SNAPSHOT_REL: &str = "__meta/owned-state.json";

#[derive(Debug, Clone)]
pub struct PlanError {
    pub envelope: CliErrorEnvelope,
}

impl PlanError {
    pub fn new(
        code: ErrorCode,
        stage: impl Into<String>,
        message: impl Into<String>,
        suggestion: Option<String>,
    ) -> Self {
        Self {
            envelope: CliErrorEnvelope {
                schema: CliErrorEnvelope::SCHEMA.to_string(),
                code,
                exit_code: code.exit_code(),
                stage: stage.into(),
                message: message.into(),
                suggestion,
            },
        }
    }

    pub fn from_spec(stage: impl Into<String>, err: &SpecError) -> Self {
        Self {
            envelope: CliErrorEnvelope::from_spec_error(stage, err),
        }
    }

    pub fn exit_code(&self) -> i32 {
        i32::from(self.envelope.exit_code)
    }
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.envelope.message)
    }
}

impl std::error::Error for PlanError {}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RootPaths {
    pub game: Option<PathBuf>,
    pub generated: Option<PathBuf>,
    pub windata: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub prefix: Option<PathBuf>,
}

impl RootPaths {
    fn read_candidates(&self, root: ConfigRoot) -> Vec<&Path> {
        match root {
            // Read generated layer first when present; fall back to read-only game dir.
            ConfigRoot::Game => [self.generated.as_deref(), self.game.as_deref()]
                .into_iter()
                .flatten()
                .collect(),
            ConfigRoot::Windata => self.windata.as_deref().into_iter().collect(),
            ConfigRoot::Home => self.home.as_deref().into_iter().collect(),
            ConfigRoot::Prefix => self.prefix.as_deref().into_iter().collect(),
        }
    }

    fn resolve_read_file(&self, root: ConfigRoot, rel: &str) -> Result<Option<PathBuf>, String> {
        let rel_path = validate_rel_path(rel)?;
        for root_dir in self.read_candidates(root) {
            ensure_no_symlink_components(root_dir, &rel_path)?;
            let full = safe_join(root_dir, rel)?;
            match fs::symlink_metadata(&full) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                        return Err(format!("Refusing non-regular file: {}", full.display()));
                    }
                    return Ok(Some(full));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("stat {}: {e}", full.display())),
            }
        }
        Ok(None)
    }

    fn write_root(&self, root: ConfigRoot) -> Result<&Path, String> {
        match root {
            // Never mutate original $GAMEDIR; game-scoped writes must target a generated layer.
            ConfigRoot::Game => self.generated.as_deref().ok_or_else(|| {
                "Refusing to write directly into $GAMEDIR; provide --root generated=<dir>."
                    .to_string()
            }),
            ConfigRoot::Windata => self
                .windata
                .as_deref()
                .ok_or_else(|| "Missing --root windata=<dir> for config target.".to_string()),
            ConfigRoot::Home => self
                .home
                .as_deref()
                .ok_or_else(|| "Missing --root home=<dir> for config target.".to_string()),
            ConfigRoot::Prefix => self
                .prefix
                .as_deref()
                .ok_or_else(|| "Missing --root prefix=<dir> for config target.".to_string()),
        }
    }

    fn to_map(&self) -> BTreeMap<String, PathBuf> {
        let mut m = BTreeMap::new();
        if let Some(p) = &self.generated {
            m.insert("game".to_string(), p.clone());
        }
        if let Some(p) = &self.windata {
            m.insert("windata".to_string(), p.clone());
        }
        if let Some(p) = &self.home {
            m.insert("home".to_string(), p.clone());
        }
        if let Some(p) = &self.prefix {
            m.insert("prefix".to_string(), p.clone());
        }
        m
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedState {
    pub schema: String,
    pub slug: String,
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
}

impl OwnedState {
    pub fn empty(slug: &str) -> Self {
        Self {
            schema: OWNED_STATE_SCHEMA.to_string(),
            slug: slug.to_string(),
            keys: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatestApply {
    pub slug: String,
    pub snapshot_path: PathBuf,
    pub snapshot_format: String,
    pub applied_at: String,
    #[serde(default)]
    pub created_files: Vec<String>,
    #[serde(default)]
    pub existing_files: Vec<String>,
    #[serde(default)]
    pub root_map: BTreeMap<String, PathBuf>,
    pub previous_state_existed: bool,
    #[serde(default)]
    pub recipe_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PlanOptions {
    pub players: u8,
    pub tile_width: u32,
    pub tile_height: u32,
    pub seat_tiles: Vec<(u32, u32)>,
    pub roots: RootPaths,
    pub options: BTreeMap<String, String>,
    pub state_dir: Option<PathBuf>,
    pub legacy_netns_opt_in: bool,
    pub profiles: Vec<String>,
    pub provider_availability: Option<ProviderAvailability>,
    pub build_id: Option<String>,
    pub strict_build_match: bool,
    pub skip_build_check: bool,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            players: 2,
            tile_width: 960,
            tile_height: 1080,
            seat_tiles: Vec::new(),
            roots: RootPaths::default(),
            options: BTreeMap::new(),
            state_dir: None,
            legacy_netns_opt_in: false,
            profiles: Vec::new(),
            provider_availability: None,
            build_id: None,
            strict_build_match: false,
            skip_build_check: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ApplyOptions {
    pub state_dir: Option<PathBuf>,
    pub roots: RootPaths,
    pub recipe_path: Option<PathBuf>,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApplyReport {
    pub slug: String,
    pub snapshot_path: PathBuf,
    pub files_written: usize,
    pub keys_set: usize,
    pub keys_removed: usize,
    pub keys_preserved: usize,
    pub state_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RollbackReport {
    pub slug: String,
    pub snapshot_path: PathBuf,
    pub restored_files: usize,
    pub removed_created_files: usize,
    pub state_restored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanDelta {
    pub has_changes: bool,
    pub recipe_changed: Option<(String, String)>,
    pub recipe_version_changed: Option<(String, String)>,
    pub recipe_sha256_changed: Option<(Option<String>, Option<String>)>,
    pub players_changed: Option<(u8, u8)>,
    pub tier_changed: Option<(String, String)>,
    pub network_provider_changed: Option<(String, String)>,
    pub vfs_backend_changed: Option<(String, String)>,
    pub host_changes: Vec<String>,
    pub seat_changes: Vec<SeatDelta>,
    pub config_diff_changes: Vec<ConfigDelta>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeatDelta {
    pub seat: u8,
    pub change: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigDelta {
    pub root: ConfigRoot,
    pub file: String,
    pub key: String,
    pub change: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// Returns `$XDG_DATA_HOME/split-screen/plans/<slug>` after validating `slug`.
pub fn plan_dir_for(slug: &str) -> Result<PathBuf, PlanError> {
    if !valid_slug(slug) {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "resolve_state_dir",
            format!("Invalid plan slug: {slug:?}"),
            None,
        ));
    }
    Ok(base_dir().join(PLANS_DIR_NAME).join(slug))
}

fn read_regular_capped(path: &Path, max_bytes: u64, stage: &str) -> Result<Vec<u8>, PlanError> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                stage,
                format!("Cannot open {}: {e}", path.display()),
                None,
            )
        })?;
    let meta = f.metadata().map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            stage,
            format!("Cannot stat {}: {e}", path.display()),
            None,
        )
    })?;
    if !meta.file_type().is_file() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            stage,
            format!("Refusing non-regular file: {}", path.display()),
            None,
        ));
    }
    if meta.len() > max_bytes {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            stage,
            format!("File exceeds size limit ({max_bytes} bytes): {}", path.display()),
            None,
        ));
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    f.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                stage,
                format!("Cannot read {}: {e}", path.display()),
                None,
            )
        })?;
    if buf.len() as u64 > max_bytes {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            stage,
            format!("File grew beyond size limit ({max_bytes} bytes): {}", path.display()),
            None,
        ));
    }
    Ok(buf)
}

fn read_bytes_if_regular(roots: &RootPaths, root: ConfigRoot, rel: &str) -> Result<Option<Vec<u8>>, String> {
    let Some(full) = roots.resolve_read_file(root, rel)? else {
        return Ok(None);
    };
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(&full)
        .map_err(|e| format!("open {}: {e}", full.display()))?;
    let mut buf = Vec::new();
    f.take(MAX_CONFIG_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("read {}: {e}", full.display()))?;
    if buf.len() as u64 > MAX_CONFIG_BYTES {
        return Err(format!("Config file exceeds 16 MiB cap: {}", full.display()));
    }
    Ok(Some(buf))
}

fn root_name(root: ConfigRoot) -> &'static str {
    match root {
        ConfigRoot::Game => "game",
        ConfigRoot::Windata => "windata",
        ConfigRoot::Home => "home",
        ConfigRoot::Prefix => "prefix",
    }
}

fn parse_root_name(name: &str) -> Result<ConfigRoot, String> {
    match name {
        "game" => Ok(ConfigRoot::Game),
        "windata" => Ok(ConfigRoot::Windata),
        "home" => Ok(ConfigRoot::Home),
        "prefix" => Ok(ConfigRoot::Prefix),
        other => Err(format!("Unknown config root {other:?}")),
    }
}

fn owned_key_id(root: ConfigRoot, file: &str, key: &str) -> String {
    format!("{}/{file}::{key}", root_name(root))
}

fn archive_rel_for(root: ConfigRoot, file: &str) -> String {
    format!("{}/{file}", root_name(root))
}

fn value_hash(val: &Value) -> String {
    let canonical = serde_json::to_string(val).unwrap_or_else(|_| "null".to_string());
    sha256_hex(canonical.as_bytes())
}

fn load_owned_state(state_dir: &Path, slug: &str) -> Result<OwnedState, PlanError> {
    let fp = state_dir.join(OWNED_STATE_FILE);
    if fs::symlink_metadata(&fp).is_err() {
        return Ok(OwnedState::empty(slug));
    }
    let raw = read_regular_capped(&fp, MAX_PLAN_BYTES, "load_owned_state")?;
    let st: OwnedState = serde_json::from_slice(&raw).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_owned_state",
            format!("Invalid {}: {e}", fp.display()),
            None,
        )
    })?;
    Ok(st)
}

fn detect_compositor() -> Option<String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return Some("hyprland".to_string());
    }
    if std::env::var_os("NIRI_SOCKET").is_some() {
        return Some("niri".to_string());
    }
    if let Some(desk) = std::env::var("XDG_CURRENT_DESKTOP").ok()
        && desk.to_ascii_lowercase().contains("kde")
    {
        return Some("kwin-wayland".to_string());
    }
    std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_ascii_lowercase())
}

fn select_vfs_backend(recipe: &RecipeV2, doctor: &SystemDoctorReport) -> VfsStrategy {
    match recipe.vfs.strategy {
        VfsStrategy::Auto => {
            if doctor.reflink_supported {
                VfsStrategy::Reflink
            } else if doctor.overlayfs_tmpfs_userxattr_probe {
                VfsStrategy::KernelOverlayfs
            } else {
                VfsStrategy::FuseOverlayfs
            }
        }
        explicit => explicit,
    }
}

fn resolve_option_values(
    recipe: &RecipeV2,
    overrides: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, PlanError> {
    resolve_recipe_options(recipe, overrides).map_err(|e| PlanError::from_spec("resolve_options", &e))
}

/// Searches user handler/recipe directories for a v2 `recipe.toml` matching `slug`.
pub fn find_recipe_v2_for_slug(paths: &SplitPaths, slug: &str) -> Option<PathBuf> {
    if !valid_slug(slug) {
        return None;
    }
    let candidates = [
        paths.handlers_dir().join(slug).join("recipe.toml"),
        paths.split_root().join("recipes").join(format!("{slug}.toml")),
        paths
            .split_root()
            .join("recipes")
            .join(format!("{slug}.recipe.toml")),
        paths.split_root().join("recipes").join(slug).join("recipe.toml"),
    ];
    for p in candidates {
        if let Ok(meta) = fs::symlink_metadata(&p)
            && !meta.file_type().is_symlink()
            && meta.file_type().is_file()
        {
            return Some(p);
        }
    }
    None
}

/// Loads and resolves a `recipe.toml` v2 for `slug` from user directories (or optional fallback TOML).
pub fn load_recipe_v2_for_slug_with_builtin(
    paths: &SplitPaths,
    slug: &str,
    builtin_toml: Option<&str>,
) -> Result<Option<(Option<PathBuf>, ResolvedRecipe)>, PlanError> {
    if !valid_slug(slug) {
        return Ok(None);
    }
    let reg = MixinRegistry::builtin();
    if let Some(path) = find_recipe_v2_for_slug(paths, slug) {
        let raw = read_regular_capped(&path, MAX_RECIPE_BYTES, "load_recipe")?;
        let text = String::from_utf8(raw).map_err(|e| {
            PlanError::new(
                ErrorCode::SchemaInvalid,
                "load_recipe",
                format!("Recipe is not valid UTF-8: {e}"),
                None,
            )
        })?;
        let resolved = resolve_recipe_toml(&text, &reg)
            .map_err(|e| PlanError::from_spec("resolve_mixins", &e))?;
        return Ok(Some((Some(path), resolved)));
    }
    if let Some(raw_builtin) = builtin_toml {
        let resolved = resolve_recipe_toml(raw_builtin, &reg)
            .map_err(|e| PlanError::from_spec("resolve_mixins", &e))?;
        return Ok(Some((None, resolved)));
    }
    Ok(None)
}

/// Loads a `recipe.toml` v2 for `slug` from user directories or built-in v2 recipes.
pub fn load_recipe_v2_for_slug(
    paths: &SplitPaths,
    slug: &str,
) -> Result<Option<(Option<PathBuf>, ResolvedRecipe)>, PlanError> {
    load_recipe_v2_for_slug_with_builtin(
        paths,
        slug,
        crate::handler_migrate::builtin_recipe_v2_toml(slug),
    )
}

/// Reads persisted per-slug `[[options]]` overrides from `plans/<slug>/options.json`.
pub fn load_saved_recipe_options(paths: &SplitPaths, slug: &str) -> BTreeMap<String, String> {
    if !valid_slug(slug) {
        return BTreeMap::new();
    }
    let p = paths
        .split_root()
        .join(PLANS_DIR_NAME)
        .join(slug)
        .join(OPTIONS_FILE);
    let Ok(bytes) = read_regular_capped(&p, 256 * 1024, "load_options") else {
        return BTreeMap::new();
    };
    serde_json::from_slice::<BTreeMap<String, String>>(&bytes).unwrap_or_default()
}

/// Validates and atomically persists `[[options]]` values under `plans/<slug>/options.json`.
pub fn save_recipe_options(
    paths: &SplitPaths,
    slug: &str,
    recipe: &RecipeV2,
    values: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, PlanError> {
    if !valid_slug(slug) {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "save_options",
            format!("Invalid slug: {slug:?}"),
            None,
        ));
    }
    let resolved = resolve_option_values(recipe, values)?;
    let dir = paths.split_root().join(PLANS_DIR_NAME).join(slug);
    if let Ok(meta) = fs::symlink_metadata(&dir)
        && meta.file_type().is_symlink()
    {
        return Err(PlanError::new(
            ErrorCode::CapabilityDenied,
            "save_options",
            format!("Refusing symlink plans directory: {}", dir.display()),
            None,
        ));
    }
    fs::create_dir_all(&dir).map_err(|e| {
        PlanError::new(ErrorCode::VfsFailed, "save_options", e.to_string(), None)
    })?;
    let mut json_bytes = serde_json::to_vec_pretty(&resolved).map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "save_options", e.to_string(), None)
    })?;
    json_bytes.push(b'\n');
    write_atomic(&dir.join(OPTIONS_FILE), &json_bytes, 0o600).map_err(|e| {
        PlanError::new(ErrorCode::VfsFailed, "save_options", e.to_string(), None)
    })?;
    Ok(resolved)
}

/// Resets persisted `[[options]]` values for `slug` back to recipe defaults.
pub fn reset_recipe_options(
    paths: &SplitPaths,
    slug: &str,
    recipe: &RecipeV2,
) -> Result<BTreeMap<String, String>, PlanError> {
    save_recipe_options(paths, slug, recipe, &BTreeMap::new())
}

fn render_template(
    input: &str,
    seat: u8,
    players: u8,
    tile_w: u32,
    tile_h: u32,
    ip: &str,
    opts: &BTreeMap<String, String>,
) -> Result<String, PlanError> {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Err(PlanError::new(
                ErrorCode::TemplateInvalid,
                "render_template",
                format!("Unclosed '{{' in {input:?}"),
                None,
            ));
        };
        let key = &after[..close];
        let replacement = match key {
            "tile.w" => tile_w.to_string(),
            "tile.h" => tile_h.to_string(),
            "seat" => seat.to_string(),
            "players" => players.to_string(),
            "ip" => ip.to_string(),
            k if k.starts_with("opt.") => {
                let id = &k[4..];
                opts.get(id).cloned().ok_or_else(|| {
                    PlanError::new(
                        ErrorCode::TemplateInvalid,
                        "render_template",
                        format!("Unknown option placeholder '{{{k}}}'"),
                        None,
                    )
                })?
            }
            other => {
                let mut cands = vec!["tile.w", "tile.h", "seat", "players", "ip"];
                let opt_keys: Vec<String> = opts.keys().map(|k| format!("opt.{k}")).collect();
                cands.extend(opt_keys.iter().map(String::as_str));
                let sug = suggest_closest(other, cands).map(|s| format!("did you mean '{{{s}}}'?"));
                return Err(PlanError::new(
                    ErrorCode::TemplateInvalid,
                    "render_template",
                    format!("Unknown placeholder '{{{other}}}' in {input:?}"),
                    sug,
                ));
            }
        };
        out.push_str(&replacement);
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn decide_3way_set(
    merge: ConfigMergeMode,
    current: Option<&Value>,
    desired: &Value,
    last_hash: Option<&str>,
) -> (ConfigDiffAction, Option<String>) {
    let desired_hash = value_hash(desired);
    match merge {
        ConfigMergeMode::Replace => (ConfigDiffAction::Set, Some(desired_hash)),
        ConfigMergeMode::OwnedKeys3way => {
            let Some(cur) = current else {
                return (ConfigDiffAction::Set, Some(desired_hash));
            };
            let cur_hash = value_hash(cur);
            if cur_hash == desired_hash {
                return (ConfigDiffAction::Set, Some(desired_hash));
            }
            if last_hash == Some(cur_hash.as_str()) {
                (ConfigDiffAction::Set, Some(desired_hash))
            } else {
                (
                    ConfigDiffAction::PreserveUser,
                    last_hash.map(str::to_string),
                )
            }
        }
    }
}

fn decide_3way_remove(
    merge: ConfigMergeMode,
    current: Option<&Value>,
    last_hash: Option<&str>,
) -> Option<(ConfigDiffAction, Option<String>)> {
    let cur = current?;
    match merge {
        ConfigMergeMode::Replace => Some((ConfigDiffAction::Remove, None)),
        ConfigMergeMode::OwnedKeys3way => {
            let cur_hash = value_hash(cur);
            if last_hash == Some(cur_hash.as_str()) {
                Some((ConfigDiffAction::Remove, None))
            } else {
                Some((
                    ConfigDiffAction::PreserveUser,
                    last_hash.map(str::to_string),
                ))
            }
        }
    }
}

fn plan_config_diffs(
    recipe: &RecipeV2,
    roots: &RootPaths,
    state: &OwnedState,
    warnings: &mut Vec<String>,
) -> Result<Vec<ConfigKeyDiff>, PlanError> {
    let mut diffs = Vec::new();
    for cfg in &recipe.config {
        validate_safe_rel_path("config[].file", &cfg.file)
            .map_err(|e| PlanError::from_spec("plan_config", &e))?;
        let existing_bytes = read_bytes_if_regular(roots, cfg.root, &cfg.file).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "plan_config", e, None)
        })?;

        let parsed_doc = match existing_bytes.as_deref() {
            Some(bytes) if !bytes.is_empty() => {
                Some(ParsedConfigDoc::parse(cfg.format, bytes).map_err(|e| {
                    PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "plan_config",
                        format!("Failed to parse {:?} file '{}': {e}", cfg.format, cfg.file),
                        None,
                    )
                })?)
            }
            _ => None,
        };

        let lookup = |key: &str| -> Result<Option<Value>, PlanError> {
            match parsed_doc.as_ref() {
                Some(doc) => doc.get(key).map_err(|e| {
                    PlanError::new(
                        ErrorCode::SchemaInvalid,
                        "plan_config",
                        format!("Invalid key {key:?} for '{}': {e}", cfg.file),
                        None,
                    )
                }),
                None => Ok(None),
            }
        };

        for (k, raw_v) in &cfg.set {
            let desired = normalize_value_for_format(cfg.format, raw_v);
            let current = lookup(k)?;
            let state_key = owned_key_id(cfg.root, &cfg.file, k);
            let last_hash = state.keys.get(&state_key).map(String::as_str);
            let (action, applied_hash) =
                decide_3way_set(cfg.merge, current.as_ref(), &desired, last_hash);
            if action == ConfigDiffAction::PreserveUser {
                warnings.push(format!(
                    "Preserving user-modified key '{k}' in {}/{}",
                    root_name(cfg.root),
                    cfg.file
                ));
            }
            diffs.push(ConfigKeyDiff {
                seat: 0,
                root: cfg.root,
                file: cfg.file.clone(),
                format: Some(cfg.format),
                key: k.clone(),
                action,
                before: current,
                after: if action == ConfigDiffAction::Set {
                    Some(desired)
                } else {
                    None
                },
                last_applied_hash: applied_hash,
            });
        }

        for op in &cfg.ops {
            let current = lookup(&op.path)?;
            let state_key = owned_key_id(cfg.root, &cfg.file, &op.path);
            let last_hash = state.keys.get(&state_key).map(String::as_str);
            if op.remove {
                if let Some((action, applied_hash)) =
                    decide_3way_remove(cfg.merge, current.as_ref(), last_hash)
                {
                    if action == ConfigDiffAction::PreserveUser {
                        warnings.push(format!(
                            "Preserving user-modified key '{}' in {}/{} (remove skipped)",
                            op.path,
                            root_name(cfg.root),
                            cfg.file
                        ));
                    }
                    diffs.push(ConfigKeyDiff {
                        seat: 0,
                        root: cfg.root,
                        file: cfg.file.clone(),
                        format: Some(cfg.format),
                        key: op.path.clone(),
                        action,
                        before: current,
                        after: None,
                        last_applied_hash: applied_hash,
                    });
                }
            } else {
                let raw_v = op.value.clone().unwrap_or(Value::Null);
                let desired = normalize_value_for_format(cfg.format, &raw_v);
                let (action, applied_hash) =
                    decide_3way_set(cfg.merge, current.as_ref(), &desired, last_hash);
                if action == ConfigDiffAction::PreserveUser {
                    warnings.push(format!(
                        "Preserving user-modified key '{}' in {}/{}",
                        op.path,
                        root_name(cfg.root),
                        cfg.file
                    ));
                }
                diffs.push(ConfigKeyDiff {
                    seat: 0,
                    root: cfg.root,
                    file: cfg.file.clone(),
                    format: Some(cfg.format),
                    key: op.path.clone(),
                    action,
                    before: current,
                    after: if action == ConfigDiffAction::Set {
                        Some(desired)
                    } else {
                        None
                    },
                    last_applied_hash: applied_hash,
                });
            }
        }
    }
    Ok(diffs)
}

fn plan_recipe_patches(
    recipe: &RecipeV2,
    roots: &RootPaths,
    warnings: &mut Vec<String>,
) -> Result<Vec<PlannedPatch>, PlanError> {
    let mut planned = Vec::new();
    for patch in &recipe.patches {
        validate_safe_rel_path("patches[].file", &patch.file)
            .map_err(|e| PlanError::from_spec("plan_patches", &e))?;
        if roots.read_candidates(ConfigRoot::Game).is_empty() {
            planned.push(PlannedPatch {
                file: patch.file.clone(),
                pattern: patch.pattern.clone(),
                replace_at: patch.replace_at,
                replace_bytes: patch.replace_bytes.clone(),
                expected_matches: patch.expected_matches,
                target_sha256: patch.target_sha256.clone(),
                actual_sha256: None,
                on_mismatch: patch.on_mismatch,
                status: split_handler_spec::PatchPlanStatus::Skipped,
                match_offsets: Vec::new(),
            });
            warnings.push(format!(
                "AOB patch for '{}' deferred: no game root supplied during plan.",
                patch.file
            ));
            continue;
        }
        let full_path = roots.resolve_read_file(ConfigRoot::Game, &patch.file).map_err(|e| {
            PlanError::new(ErrorCode::CapabilityDenied, "plan_patches", e, None)
        })?;
        let Some(full_path) = full_path else {
            planned.push(PlannedPatch {
                file: patch.file.clone(),
                pattern: patch.pattern.clone(),
                replace_at: patch.replace_at,
                replace_bytes: patch.replace_bytes.clone(),
                expected_matches: patch.expected_matches,
                target_sha256: patch.target_sha256.clone(),
                actual_sha256: None,
                on_mismatch: patch.on_mismatch,
                status: split_handler_spec::PatchPlanStatus::Skipped,
                match_offsets: Vec::new(),
            });
            warnings.push(format!(
                "AOB patch target '{}' not found under game root.",
                patch.file
            ));
            continue;
        };
        let data = read_target_regular(&full_path).map_err(|e| {
            PlanError::new(ErrorCode::AobMismatch, "plan_patches", e.to_string(), None)
        })?;
        let (p, warn) = plan_aob_patch(&data, patch).map_err(|e| {
            PlanError::new(e.code(), "plan_patches", e.to_string(), None)
        })?;
        if let Some(w) = warn {
            warnings.push(w);
        }
        planned.push(p);
    }
    Ok(planned)
}

/// Compiles a deterministic `plan.lock` without modifying any game or config file.
pub fn compile_plan(
    recipe_path: &Path,
    opts: &PlanOptions,
    doctor: &SystemDoctorReport,
) -> Result<PlanLock, PlanError> {
    compile_plan_with_registry(recipe_path, opts, doctor, &MixinRegistry::builtin())
}

/// Compiles a deterministic `plan.lock` using an explicit [`MixinRegistry`].
pub fn compile_plan_with_registry(
    recipe_path: &Path,
    opts: &PlanOptions,
    doctor: &SystemDoctorReport,
    registry: &MixinRegistry,
) -> Result<PlanLock, PlanError> {
    let raw = read_regular_capped(recipe_path, MAX_RECIPE_BYTES, "load_recipe")?;
    let recipe_str = String::from_utf8(raw).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_recipe",
            format!("Recipe is not valid UTF-8: {e}"),
            None,
        )
    })?;
    let resolved = resolve_recipe_toml(&recipe_str, registry)
        .map_err(|e| PlanError::from_spec("resolve_mixins", &e))?;
    let recipe = resolved.recipe;
    let mixins_resolved = resolved.mixins_resolved;
    let computed_tier = resolved.computed_tier;
    let recipe_sha256 = sha256_hex(recipe_str.as_bytes());

    if opts.players < 1 || opts.players > 16 {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "compile_plan",
            format!("players ({}) must be in 1..=16", opts.players),
            None,
        ));
    }

    let mut warnings = Vec::new();
    if opts.players < recipe.meta.min_players || opts.players > recipe.meta.max_players {
        warnings.push(format!(
            "Requested players ({}) is outside recipe range {}..={}.",
            opts.players, recipe.meta.min_players, recipe.meta.max_players
        ));
    }

    if !opts.skip_build_check {
        let build_rep = evaluate_build_match(
            &recipe,
            opts.roots.game.as_deref(),
            opts.build_id.as_deref(),
            None,
            opts.strict_build_match,
        )?;
        warnings.extend(build_rep.warnings);
    }

    let state_dir = match &opts.state_dir {
        Some(p) => p.clone(),
        None => plan_dir_for(&recipe.meta.slug)?,
    };
    let state = load_owned_state(&state_dir, &recipe.meta.slug)?;

    let opt_vals = resolve_option_values(&recipe, &opts.options)?;
    let avail = opts
        .provider_availability
        .clone()
        .unwrap_or_else(|| ProviderAvailability::detect(doctor, opts.legacy_netns_opt_in));
    let provider_sel = plan_provider(&recipe, &avail).map_err(|pe| {
        PlanError::new(pe.code, "select_provider", pe.message, pe.suggestion)
    })?;
    warnings.extend(provider_sel.warnings.clone());
    let network_provider = provider_sel.provider;
    let vfs_backend = select_vfs_backend(&recipe, doctor);

    let host = HostSummary {
        kernel: if doctor.kernel_version.is_empty() {
            None
        } else {
            Some(doctor.kernel_version.clone())
        },
        compositor: detect_compositor(),
        ntsync_available: doctor.ntsync,
        fuse_overlayfs_version: doctor.fuse_overlayfs_version.clone(),
        landlock_abi: doctor.landlock_abi.and_then(|v| u8::try_from(v).ok()),
    };

    let mut seats = Vec::with_capacity(usize::from(opts.players));
    let layer_ids: Vec<String> = recipe
        .vfs
        .layers
        .iter()
        .map(|l| format!("{:?}:{}", l.kind, l.id))
        .collect();
    for seat in 0..opts.players {
        let (seat_tile_w, seat_tile_h) = opts
            .seat_tiles
            .get(usize::from(seat))
            .copied()
            .unwrap_or((opts.tile_width, opts.tile_height));
        let ip = format!("10.200.0.{}", u16::from(seat) + 1);
        let mut launch_args = Vec::with_capacity(recipe.launch.args.len());
        for arg in &recipe.launch.args {
            launch_args.push(render_template(
                arg,
                seat,
                opts.players,
                seat_tile_w,
                seat_tile_h,
                &ip,
                &opt_vals,
            )?);
        }
        let mut env = BTreeMap::new();
        for (k, v) in &recipe.launch.env {
            env.insert(
                k.clone(),
                render_template(
                    v,
                    seat,
                    opts.players,
                    seat_tile_w,
                    seat_tile_h,
                    &ip,
                    &opt_vals,
                )?,
            );
        }
        let profile_name = opts
            .profiles
            .get(usize::from(seat))
            .cloned()
            .unwrap_or_else(|| format!("Player{}", seat + 1));
        let seat_identity = derive_seat_identity(
            &recipe.meta.slug,
            seat,
            &profile_name,
            recipe.network.identity.steam_id,
            recipe.network.identity.hwid_mode,
        )
        .map_err(|e| PlanError::new(ErrorCode::SchemaInvalid, "derive_identity", e, None))?;
        seat_identity.apply_env(&mut env);
        env.insert(
            "SPLIT_NET_PROVIDER".to_string(),
            strategy_id(network_provider).to_string(),
        );
        env.insert(
            "SPLIT_NET_ISOLATION".to_string(),
            provider_sel.isolation.as_str().to_string(),
        );
        if let Some(pasta_bin) = &provider_sel.external_pasta_bin {
            env.insert(
                "SPLIT_PASTA_BIN".to_string(),
                pasta_bin.to_string_lossy().into_owned(),
            );
        }

        let netns = if provider_sel.isolation == NetIsolationBackend::LegacySplitNetns {
            Some(format!("split-p{}", seat + 1))
        } else {
            None
        };
        let bwrap_args = if provider_sel.isolation == NetIsolationBackend::Pasta {
            vec!["--unshare-user".to_string(), "--unshare-net".to_string()]
        } else {
            Vec::new()
        };
        // No live `gamescope --help` probe at plan time: `sgsr` fails
        // closed here (unknown support) instead of breaking the launch.
        let perf_args = gamescope_performance_args_checked(&recipe.performance, None).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "performance", e, None)
        })?;
        let (cgroup_cpu_weight, cgroup_io_weight) = match effective_cgroup_weights(&recipe.performance) {
            Some((cpu, io)) => (Some(cpu), Some(io)),
            None => (None, None),
        };
        let (frame_gen_tool, frame_gen_version) = match frame_gen_summary(&recipe.performance) {
            Some((tool, version)) => (Some(tool), Some(version)),
            None => (None, None),
        };
        seats.push(SeatPlan {
            seat,
            tile_width: seat_tile_w,
            tile_height: seat_tile_h,
            bwrap_args,
            gamescope_args: vec![
                "-W".to_string(),
                seat_tile_w.to_string(),
                "-H".to_string(),
                seat_tile_h.to_string(),
            ]
            .into_iter()
            .chain(perf_args)
            .collect(),
            netns,
            env,
            launch_args,
            vfs_layers: layer_ids.clone(),
            cgroup_cpu_weight,
            cgroup_io_weight,
            frame_gen_tool,
            frame_gen_version,
        });
    }

    let config_diffs = plan_config_diffs(&recipe, &opts.roots, &state, &mut warnings)?;
    let patches = plan_recipe_patches(&recipe, &opts.roots, &mut warnings)?;
    let generated_at = Timestamp::now_utc().map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "compile_plan", e, None)
    })?;

    let plan = PlanLock {
        schema: PLAN_LOCK_SCHEMA.to_string(),
        generated_at,
        recipe_slug: recipe.meta.slug,
        recipe_version: recipe.meta.version,
        recipe_sha256: Some(recipe_sha256),
        players: opts.players,
        mixins_resolved,
        computed_tier,
        network_provider,
        vfs_backend,
        host,
        seats,
        config_diffs,
        patches,
        warnings,
    };
    validate_plan_lock(&plan).map_err(|e| PlanError::from_spec("validate_plan", &e))?;
    Ok(plan)
}

pub fn load_plan_lock(path: &Path) -> Result<PlanLock, PlanError> {
    let raw = read_regular_capped(path, MAX_PLAN_BYTES, "load_plan")?;
    let text = String::from_utf8(raw).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "load_plan",
            format!("Plan file is not valid UTF-8: {e}"),
            None,
        )
    })?;
    parse_plan_lock_json(&text).map_err(|e| PlanError::from_spec("parse_plan", &e))
}

/// Computes a deterministic structural delta between two `PlanLock` documents.
pub fn diff_plans(a: &PlanLock, b: &PlanLock) -> PlanDelta {
    let recipe_changed = (a.recipe_slug != b.recipe_slug)
        .then(|| (a.recipe_slug.clone(), b.recipe_slug.clone()));
    let recipe_version_changed = (a.recipe_version != b.recipe_version)
        .then(|| (a.recipe_version.to_string(), b.recipe_version.to_string()));
    let recipe_sha256_changed = (a.recipe_sha256 != b.recipe_sha256)
        .then(|| (a.recipe_sha256.clone(), b.recipe_sha256.clone()));
    let players_changed = (a.players != b.players).then_some((a.players, b.players));
    let tier_changed = (a.computed_tier != b.computed_tier).then(|| {
        (
            format!("{:?}", a.computed_tier),
            format!("{:?}", b.computed_tier),
        )
    });
    let network_provider_changed = (a.network_provider != b.network_provider).then(|| {
        (
            format!("{:?}", a.network_provider),
            format!("{:?}", b.network_provider),
        )
    });
    let vfs_backend_changed = (a.vfs_backend != b.vfs_backend).then(|| {
        (
            format!("{:?}", a.vfs_backend),
            format!("{:?}", b.vfs_backend),
        )
    });

    let mut host_changes = Vec::new();
    if a.host.kernel != b.host.kernel {
        host_changes.push(format!("kernel: {:?} -> {:?}", a.host.kernel, b.host.kernel));
    }
    if a.host.compositor != b.host.compositor {
        host_changes.push(format!(
            "compositor: {:?} -> {:?}",
            a.host.compositor, b.host.compositor
        ));
    }
    if a.host.ntsync_available != b.host.ntsync_available {
        host_changes.push(format!(
            "ntsync_available: {} -> {}",
            a.host.ntsync_available, b.host.ntsync_available
        ));
    }
    if a.host.fuse_overlayfs_version != b.host.fuse_overlayfs_version {
        host_changes.push(format!(
            "fuse_overlayfs_version: {:?} -> {:?}",
            a.host.fuse_overlayfs_version, b.host.fuse_overlayfs_version
        ));
    }
    if a.host.landlock_abi != b.host.landlock_abi {
        host_changes.push(format!(
            "landlock_abi: {:?} -> {:?}",
            a.host.landlock_abi, b.host.landlock_abi
        ));
    }

    let mut seat_changes = Vec::new();
    let max_seats = a.seats.len().max(b.seats.len());
    for i in 0..max_seats {
        match (a.seats.get(i), b.seats.get(i)) {
            (Some(sa), Some(sb)) => {
                if sa.tile_width != sb.tile_width || sa.tile_height != sb.tile_height {
                    seat_changes.push(SeatDelta {
                        seat: sa.seat,
                        change: "tile".to_string(),
                        before: Some(format!("{}x{}", sa.tile_width, sa.tile_height)),
                        after: Some(format!("{}x{}", sb.tile_width, sb.tile_height)),
                    });
                }
                if sa.launch_args != sb.launch_args {
                    seat_changes.push(SeatDelta {
                        seat: sa.seat,
                        change: "launch_args".to_string(),
                        before: Some(sa.launch_args.join(" ")),
                        after: Some(sb.launch_args.join(" ")),
                    });
                }
                if sa.env != sb.env {
                    seat_changes.push(SeatDelta {
                        seat: sa.seat,
                        change: "env".to_string(),
                        before: Some(serde_json::to_string(&sa.env).unwrap_or_default()),
                        after: Some(serde_json::to_string(&sb.env).unwrap_or_default()),
                    });
                }
                if sa.netns != sb.netns {
                    seat_changes.push(SeatDelta {
                        seat: sa.seat,
                        change: "netns".to_string(),
                        before: sa.netns.clone(),
                        after: sb.netns.clone(),
                    });
                }
                if sa.vfs_layers != sb.vfs_layers {
                    seat_changes.push(SeatDelta {
                        seat: sa.seat,
                        change: "vfs_layers".to_string(),
                        before: Some(sa.vfs_layers.join(",")),
                        after: Some(sb.vfs_layers.join(",")),
                    });
                }
            }
            (None, Some(sb)) => seat_changes.push(SeatDelta {
                seat: sb.seat,
                change: "added".to_string(),
                before: None,
                after: Some(format!("{}x{}", sb.tile_width, sb.tile_height)),
            }),
            (Some(sa), None) => seat_changes.push(SeatDelta {
                seat: sa.seat,
                change: "removed".to_string(),
                before: Some(format!("{}x{}", sa.tile_width, sa.tile_height)),
                after: None,
            }),
            (None, None) => {}
        }
    }

    let mut cfg_a: BTreeMap<(String, String, String), &ConfigKeyDiff> = BTreeMap::new();
    let mut cfg_b: BTreeMap<(String, String, String), &ConfigKeyDiff> = BTreeMap::new();
    for d in &a.config_diffs {
        cfg_a.insert(
            (root_name(d.root).to_string(), d.file.clone(), d.key.clone()),
            d,
        );
    }
    for d in &b.config_diffs {
        cfg_b.insert(
            (root_name(d.root).to_string(), d.file.clone(), d.key.clone()),
            d,
        );
    }
    let all_keys: BTreeSet<(String, String, String)> =
        cfg_a.keys().chain(cfg_b.keys()).cloned().collect();
    let mut config_diff_changes = Vec::new();
    for k in all_keys {
        match (cfg_a.get(&k), cfg_b.get(&k)) {
            (Some(da), Some(db)) if da.action != db.action || da.after != db.after => {
                config_diff_changes.push(ConfigDelta {
                    root: db.root,
                    file: db.file.clone(),
                    key: db.key.clone(),
                    change: format!("{:?} -> {:?}", da.action, db.action),
                    before: da.after.clone(),
                    after: db.after.clone(),
                });
            }
            (None, Some(db)) => config_diff_changes.push(ConfigDelta {
                root: db.root,
                file: db.file.clone(),
                key: db.key.clone(),
                change: "added".to_string(),
                before: None,
                after: db.after.clone(),
            }),
            (Some(da), None) => config_diff_changes.push(ConfigDelta {
                root: da.root,
                file: da.file.clone(),
                key: da.key.clone(),
                change: "removed".to_string(),
                before: da.after.clone(),
                after: None,
            }),
            _ => {}
        }
    }

    let has_changes = recipe_changed.is_some()
        || recipe_version_changed.is_some()
        || recipe_sha256_changed.is_some()
        || players_changed.is_some()
        || tier_changed.is_some()
        || network_provider_changed.is_some()
        || vfs_backend_changed.is_some()
        || !host_changes.is_empty()
        || !seat_changes.is_empty()
        || !config_diff_changes.is_empty();

    PlanDelta {
        has_changes,
        recipe_changed,
        recipe_version_changed,
        recipe_sha256_changed,
        players_changed,
        tier_changed,
        network_provider_changed,
        vfs_backend_changed,
        host_changes,
        seat_changes,
        config_diff_changes,
    }
}

pub fn format_plan_delta(delta: &PlanDelta) -> String {
    if !delta.has_changes {
        return "No differences.".to_string();
    }
    let mut lines = Vec::new();
    if let Some((a, b)) = &delta.recipe_changed {
        lines.push(format!("recipe: {a} -> {b}"));
    }
    if let Some((a, b)) = &delta.recipe_version_changed {
        lines.push(format!("version: {a} -> {b}"));
    }
    if let Some((a, b)) = &delta.recipe_sha256_changed {
        lines.push(format!("recipe_sha256: {a:?} -> {b:?}"));
    }
    if let Some((a, b)) = &delta.players_changed {
        lines.push(format!("players: {a} -> {b}"));
    }
    if let Some((a, b)) = &delta.tier_changed {
        lines.push(format!("computed_tier: {a} -> {b}"));
    }
    if let Some((a, b)) = &delta.network_provider_changed {
        lines.push(format!("network_provider: {a} -> {b}"));
    }
    if let Some((a, b)) = &delta.vfs_backend_changed {
        lines.push(format!("vfs_backend: {a} -> {b}"));
    }
    for h in &delta.host_changes {
        lines.push(format!("host.{h}"));
    }
    for s in &delta.seat_changes {
        lines.push(format!(
            "seat[{}].{}: {:?} -> {:?}",
            s.seat, s.change, s.before, s.after
        ));
    }
    for c in &delta.config_diff_changes {
        lines.push(format!(
            "config[{}/{}::{}] ({}): {:?} -> {:?}",
            root_name(c.root),
            c.file,
            c.key,
            c.change,
            c.before,
            c.after
        ));
    }
    lines.join("\n")
}

struct RollbackContext {
    snapshot_path: PathBuf,
    root_map: BTreeMap<String, PathBuf>,
    created_files: Vec<String>,
    state_path: PathBuf,
    previous_state_existed: bool,
}

fn execute_rollback_inner(ctx: &RollbackContext) -> Result<(usize, usize, bool), String> {
    let mut removed_created = 0usize;
    for rel in &ctx.created_files {
        let Some((rname, file_rel)) = rel.split_once('/') else {
            continue;
        };
        let Some(root_dir) = ctx.root_map.get(rname) else {
            continue;
        };
        let rel_path = validate_rel_path(file_rel)?;
        ensure_no_symlink_components(root_dir, &rel_path)?;
        let dst = safe_join(root_dir, file_rel)?;
        if let Ok(meta) = fs::symlink_metadata(&dst)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            fs::remove_file(&dst).map_err(|e| format!("remove {}: {e}", dst.display()))?;
            removed_created += 1;
        }
    }

    let entries = read_snapshot_archive(&ctx.snapshot_path, SNAPSHOT_FORMAT, None)?;
    let mut restored_files = 0usize;
    let mut state_restored = false;
    for (rel, data) in entries {
        if rel == STATE_SNAPSHOT_REL {
            write_atomic(&ctx.state_path, &data, 0o600)
                .map_err(|e| format!("restore state {}: {e}", ctx.state_path.display()))?;
            state_restored = true;
            continue;
        }
        let Some((rname, file_rel)) = rel.split_once('/') else {
            return Err(format!("Invalid archive entry path: {rel:?}"));
        };
        let root_dir = ctx
            .root_map
            .get(rname)
            .ok_or_else(|| format!("Missing root mapping for {rname:?} during rollback"))?;
        let rel_path = validate_rel_path(file_rel)?;
        ensure_no_symlink_components(root_dir, &rel_path)?;
        let dst = safe_join(root_dir, file_rel)?;
        write_atomic(&dst, &data, 0o600)
            .map_err(|e| format!("restore {}: {e}", dst.display()))?;
        restored_files += 1;
    }

    if !ctx.previous_state_existed
        && let Ok(meta) = fs::symlink_metadata(&ctx.state_path)
        && !meta.file_type().is_symlink()
        && meta.is_file()
    {
        fs::remove_file(&ctx.state_path)
            .map_err(|e| format!("remove state {}: {e}", ctx.state_path.display()))?;
    }
    Ok((restored_files, removed_created, state_restored))
}

fn infer_format(file: &str) -> Option<ConfigFormat> {
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".json") {
        Some(ConfigFormat::Json)
    } else if lower.ends_with(".ini") {
        Some(ConfigFormat::Ini)
    } else if lower.ends_with(".xml") {
        Some(ConfigFormat::Xml)
    } else if lower.ends_with(".toml") {
        Some(ConfigFormat::Toml)
    } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
        Some(ConfigFormat::Yaml)
    } else if lower.ends_with(".vdf") {
        Some(ConfigFormat::Vdf)
    } else if lower.ends_with(".cfg") {
        Some(ConfigFormat::Cfg)
    } else if lower.ends_with(".reg") {
        Some(ConfigFormat::Registry)
    } else {
        None
    }
}

fn check_recipe_drift(plan: &PlanLock, recipe_path: Option<&Path>, force: bool) -> Result<(), PlanError> {
    if force {
        return Ok(());
    }
    let (Some(rp), Some(expected_sha)) = (recipe_path, plan.recipe_sha256.as_deref()) else {
        return Ok(());
    };
    let raw = read_regular_capped(rp, MAX_RECIPE_BYTES, "drift_check")?;
    let actual_sha = sha256_hex(&raw);
    if actual_sha != expected_sha {
        return Err(PlanError::new(
            ErrorCode::PlanDrift,
            "drift_check",
            format!(
                "plan.lock recipe_sha256 ({expected_sha}) does not match current recipe ({actual_sha})."
            ),
            Some("Re-run `split-handler plan` or pass --force.".to_string()),
        ));
    }
    Ok(())
}

/// Applies a validated `plan.lock` using `split-backup` `.tar.zst` snapshots and `DropGuard` rollback.
pub fn apply_plan(plan: &PlanLock, opts: &ApplyOptions) -> Result<ApplyReport, PlanError> {
    apply_plan_inner(plan, opts, None)
}

fn apply_plan_inner(
    plan: &PlanLock,
    opts: &ApplyOptions,
    fail_after_writes: Option<usize>,
) -> Result<ApplyReport, PlanError> {
    validate_plan_lock(plan).map_err(|e| PlanError::from_spec("validate_plan", &e))?;
    check_recipe_drift(plan, opts.recipe_path.as_deref(), opts.force)?;

    let state_dir = match &opts.state_dir {
        Some(p) => p.clone(),
        None => plan_dir_for(&plan.recipe_slug)?,
    };
    fs::create_dir_all(&state_dir).map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "apply_plan", e.to_string(), None)
    })?;
    let snapshots_dir = state_dir.join(SNAPSHOTS_DIR_NAME);
    fs::create_dir_all(&snapshots_dir).map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "apply_plan", e.to_string(), None)
    })?;

    let state_path = state_dir.join(OWNED_STATE_FILE);
    let mut state = load_owned_state(&state_dir, &plan.recipe_slug)?;
    let previous_state_existed = fs::symlink_metadata(&state_path)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file());

    // Group actionable diffs by (root, file).
    let mut by_file: BTreeMap<(String, String), (ConfigRoot, Vec<&ConfigKeyDiff>)> =
        BTreeMap::new();
    let mut keys_preserved = 0usize;
    let mut keys_set = 0usize;
    let mut keys_removed = 0usize;
    for d in &plan.config_diffs {
        if d.action == ConfigDiffAction::PreserveUser {
            keys_preserved += 1;
            continue;
        }
        let k = (root_name(d.root).to_string(), d.file.clone());
        by_file
            .entry(k)
            .or_insert_with(|| (d.root, Vec::new()))
            .1
            .push(d);
    }

    // Resolve targets and collect pre-apply snapshot items.
    let mut snap_items: Vec<(String, PathBuf)> = Vec::new();
    let mut existing_files: Vec<String> = Vec::new();
    let mut created_files: Vec<String> = Vec::new();
    let mut resolved_targets: Vec<(ConfigRoot, String, PathBuf, String, Vec<&ConfigKeyDiff>)> =
        Vec::new();

    for ((rname, file), (root, diffs)) in by_file {
        let fmt = diffs
            .first()
            .and_then(|d| d.format)
            .or_else(|| infer_format(&file))
            .ok_or_else(|| {
                PlanError::new(
                    ErrorCode::SchemaInvalid,
                    "apply_plan",
                    format!("Cannot determine config format for {rname}/{file}"),
                    None,
                )
            })?;
        let _ = fmt;
        validate_safe_rel_path("config_diffs[].file", &file)
            .map_err(|e| PlanError::from_spec("apply_plan", &e))?;
        let write_root = opts
            .roots
            .write_root(root)
            .map_err(|e| PlanError::new(ErrorCode::CapabilityDenied, "apply_plan", e, None))?;
        fs::create_dir_all(write_root).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "apply_plan", e.to_string(), None)
        })?;
        let rel_path = validate_rel_path(&file).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "apply_plan", e, None)
        })?;
        ensure_no_symlink_components(write_root, &rel_path).map_err(|e| {
            PlanError::new(ErrorCode::CapabilityDenied, "apply_plan", e, None)
        })?;
        let dst = safe_join(write_root, &file).map_err(|e| {
            PlanError::new(ErrorCode::CapabilityDenied, "apply_plan", e, None)
        })?;
        let arc_rel = archive_rel_for(root, &file);
        match fs::symlink_metadata(&dst) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    return Err(PlanError::new(
                        ErrorCode::CapabilityDenied,
                        "apply_plan",
                        format!("Refusing non-regular target file: {}", dst.display()),
                        None,
                    ));
                }
                snap_items.push((arc_rel.clone(), dst.clone()));
                existing_files.push(arc_rel.clone());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                created_files.push(arc_rel.clone());
            }
            Err(e) => {
                return Err(PlanError::new(
                    ErrorCode::SchemaInvalid,
                    "apply_plan",
                    format!("stat {}: {e}", dst.display()),
                    None,
                ));
            }
        }
        resolved_targets.push((root, file, dst, arc_rel, diffs));
    }

    // Also resolve any planned AOB patch targets before creating the pre-apply snapshot.
    let mut patch_groups: BTreeMap<String, Vec<PatchOp>> = BTreeMap::new();
    for p in &plan.patches {
        if matches!(
            p.status,
            split_handler_spec::PatchPlanStatus::Skipped
                | split_handler_spec::PatchPlanStatus::AlreadyPatched
        ) {
            continue;
        }
        patch_groups
            .entry(p.file.clone())
            .or_default()
            .push(PatchOp {
                kind: PatchKind::Aob,
                file: p.file.clone(),
                pattern: p.pattern.clone(),
                replace_at: p.replace_at,
                replace_bytes: p.replace_bytes.clone(),
                expected_matches: p.expected_matches,
                target_sha256: p.target_sha256.clone(),
                on_mismatch: p.on_mismatch,
            });
    }
    let mut resolved_patches: Vec<(String, PathBuf, PathBuf, Vec<PatchOp>)> = Vec::new();
    for (file, ops) in patch_groups {
        validate_safe_rel_path("plan.patches[].file", &file)
            .map_err(|e| PlanError::from_spec("apply_patch", &e))?;
        let src = opts
            .roots
            .resolve_read_file(ConfigRoot::Game, &file)
            .map_err(|e| PlanError::new(ErrorCode::CapabilityDenied, "apply_patch", e, None))?
            .ok_or_else(|| {
                PlanError::new(
                    ErrorCode::AobMismatch,
                    "apply_patch",
                    format!("Target binary for AOB patch '{file}' not found under game/generated root"),
                    None,
                )
            })?;
        let write_root = opts
            .roots
            .write_root(ConfigRoot::Game)
            .map_err(|e| PlanError::new(ErrorCode::CapabilityDenied, "apply_patch", e, None))?;
        fs::create_dir_all(write_root).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "apply_patch", e.to_string(), None)
        })?;
        let rel = validate_rel_path(&file).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "apply_patch", e, None)
        })?;
        ensure_no_symlink_components(write_root, &rel).map_err(|e| {
            PlanError::new(ErrorCode::CapabilityDenied, "apply_patch", e, None)
        })?;
        let dst = safe_join(write_root, &file).map_err(|e| {
            PlanError::new(ErrorCode::CapabilityDenied, "apply_patch", e, None)
        })?;
        let arc_rel = archive_rel_for(ConfigRoot::Game, &file);
        match fs::symlink_metadata(&dst) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    return Err(PlanError::new(
                        ErrorCode::CapabilityDenied,
                        "apply_patch",
                        format!("Refusing non-regular patch target: {}", dst.display()),
                        None,
                    ));
                }
                if !existing_files.contains(&arc_rel) {
                    snap_items.push((arc_rel.clone(), dst.clone()));
                    existing_files.push(arc_rel.clone());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !created_files.contains(&arc_rel) {
                    created_files.push(arc_rel.clone());
                }
            }
            Err(e) => {
                return Err(PlanError::new(
                    ErrorCode::SchemaInvalid,
                    "apply_patch",
                    format!("stat {}: {e}", dst.display()),
                    None,
                ));
            }
        }
        resolved_patches.push((file, src, dst, ops));
    }

    if previous_state_existed {
        snap_items.push((STATE_SNAPSHOT_REL.to_string(), state_path.clone()));
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let snapshot_path = snapshots_dir.join(format!("{ts}-{}.tar.zst", std::process::id()));
    export_snapshot_archive(&snap_items, &snapshot_path, SNAPSHOT_FORMAT).map_err(|e| {
        PlanError::new(
            ErrorCode::VfsFailed,
            "snapshot",
            format!("Failed to create pre-apply snapshot: {e}"),
            None,
        )
    })?;

    // Guard restores snapshot and removes newly created files unless explicitly dismissed.
    let rb_ctx = RollbackContext {
        snapshot_path: snapshot_path.clone(),
        root_map: opts.roots.to_map(),
        created_files: created_files.clone(),
        state_path: state_path.clone(),
        previous_state_existed,
    };
    let guard = DropGuard::new(rb_ctx, |ctx| {
        if let Err(e) = execute_rollback_inner(&ctx) {
            eprintln!("[split-handler] ERROR: automatic rollback failed: {e}");
        }
    });

    let mut files_written = 0usize;
    for (root, file, dst, _arc_rel, diffs) in resolved_targets {
        if let Some(limit) = fail_after_writes
            && files_written >= limit
        {
            return Err(PlanError::new(
                ErrorCode::VfsFailed,
                "apply_write",
                format!("Injected failure after {files_written} write(s)"),
                None,
            ));
        }

        let existing_bytes = read_bytes_if_regular(&opts.roots, root, &file).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "apply_read", e, None)
        })?;

        let fmt = diffs
            .first()
            .and_then(|d| d.format)
            .or_else(|| infer_format(&file))
            .ok_or_else(|| {
                PlanError::new(
                    ErrorCode::SchemaInvalid,
                    "apply_write",
                    format!("Cannot determine config format for {file}"),
                    None,
                )
            })?;

        let mut ops = Vec::with_capacity(diffs.len());
        let mut pending_state: Vec<(String, Option<String>)> = Vec::with_capacity(diffs.len());
        let mut set_delta = 0usize;
        let mut rem_delta = 0usize;
        for d in diffs {
            let sk = owned_key_id(root, &file, &d.key);
            match d.action {
                ConfigDiffAction::Set => {
                    let val = d.after.clone().unwrap_or(Value::Null);
                    ops.push(ConfigPatchOp::Set {
                        key: d.key.clone(),
                        value: val.clone(),
                    });
                    pending_state.push((sk, Some(value_hash(&val))));
                    set_delta += 1;
                }
                ConfigDiffAction::Remove => {
                    ops.push(ConfigPatchOp::Remove { key: d.key.clone() });
                    pending_state.push((sk, None));
                    rem_delta += 1;
                }
                ConfigDiffAction::PreserveUser => {}
            }
        }

        let rendered = apply_config_ops(fmt, existing_bytes.as_deref(), &ops).map_err(|e| {
            PlanError::new(ErrorCode::SchemaInvalid, "apply_write", e, None)
        })?;

        write_atomic(&dst, &rendered, 0o600).map_err(|e| {
            PlanError::new(
                ErrorCode::VfsFailed,
                "apply_write",
                format!("Failed writing {}: {e}", dst.display()),
                None,
            )
        })?;
        for (sk, hash_opt) in pending_state {
            match hash_opt {
                Some(h) => {
                    state.keys.insert(sk, h);
                }
                None => {
                    state.keys.remove(&sk);
                }
            }
        }
        keys_set += set_delta;
        keys_removed += rem_delta;
        files_written += 1;
    }

    // Apply any planned AOB `.sigpatch` operations into the generated layer (never $GAMEDIR).
    for (_file, src, dst, ops) in resolved_patches {
        let data = read_target_regular(&src).map_err(|e| {
            PlanError::new(e.code(), "apply_patch", e.to_string(), None)
        })?;
        let outcome = apply_aob_patches_to_bytes(&data, &ops).map_err(|e| {
            PlanError::new(e.code(), "apply_patch", e.to_string(), None)
        })?;
        if outcome.changed {
            write_atomic(&dst, &outcome.bytes, 0o644).map_err(|e| {
                PlanError::new(
                    ErrorCode::VfsFailed,
                    "apply_patch",
                    format!("Failed writing patched {}: {e}", dst.display()),
                    None,
                )
            })?;
            files_written += 1;
        }
    }

    let mut state_bytes = serde_json::to_vec_pretty(&state).map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "write_state", e.to_string(), None)
    })?;
    state_bytes.push(b'\n');
    write_atomic(&state_path, &state_bytes, 0o600).map_err(|e| {
        PlanError::new(ErrorCode::VfsFailed, "write_state", e.to_string(), None)
    })?;

    let applied_at = Timestamp::now_utc()
        .map(|t| t.to_string())
        .unwrap_or_else(|_| ts.to_string());
    let latest = LatestApply {
        slug: plan.recipe_slug.clone(),
        snapshot_path: snapshot_path.clone(),
        snapshot_format: SNAPSHOT_FORMAT.to_string(),
        applied_at,
        created_files,
        existing_files,
        root_map: opts.roots.to_map(),
        previous_state_existed,
        recipe_sha256: plan.recipe_sha256.clone(),
    };
    let mut latest_bytes = serde_json::to_vec_pretty(&latest).map_err(|e| {
        PlanError::new(ErrorCode::SchemaInvalid, "write_latest", e.to_string(), None)
    })?;
    latest_bytes.push(b'\n');
    write_atomic(&state_dir.join(LATEST_FILE), &latest_bytes, 0o600).map_err(|e| {
        PlanError::new(ErrorCode::VfsFailed, "write_latest", e.to_string(), None)
    })?;

    // Commit point: dismiss rollback guard after all writes succeed.
    let _ = DropGuard::dismiss(guard);

    Ok(ApplyReport {
        slug: plan.recipe_slug.clone(),
        snapshot_path,
        files_written,
        keys_set,
        keys_removed,
        keys_preserved,
        state_path,
    })
}

/// Rolls back the latest (or specified) snapshot created by [`apply_plan`].
pub fn rollback_plan(
    target: &str,
    state_dir_override: Option<&Path>,
    roots_override: &RootPaths,
) -> Result<RollbackReport, PlanError> {
    let target_path = Path::new(target);
    let (state_dir, latest_path) = if target.ends_with(".tar.zst") && target_path.exists() {
        let sdir = state_dir_override
            .map(Path::to_path_buf)
            .or_else(|| {
                target_path
                    .parent()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .ok_or_else(|| {
                PlanError::new(
                    ErrorCode::SchemaInvalid,
                    "rollback",
                    "Cannot determine state directory for snapshot path.",
                    None,
                )
            })?;
        (sdir.clone(), sdir.join(LATEST_FILE))
    } else {
        let sdir = match state_dir_override {
            Some(p) => p.to_path_buf(),
            None => plan_dir_for(target)?,
        };
        (sdir.clone(), sdir.join(LATEST_FILE))
    };

    let raw = read_regular_capped(&latest_path, MAX_PLAN_BYTES, "rollback_load")?;
    let latest: LatestApply = serde_json::from_slice(&raw).map_err(|e| {
        PlanError::new(
            ErrorCode::SchemaInvalid,
            "rollback_load",
            format!("Invalid {}: {e}", latest_path.display()),
            None,
        )
    })?;

    let snapshot_path = if target.ends_with(".tar.zst") && target_path.exists() {
        target_path.to_path_buf()
    } else {
        latest.snapshot_path.clone()
    };

    let mut root_map = latest.root_map.clone();
    for (k, v) in roots_override.to_map() {
        root_map.insert(k, v);
    }
    // Validate root keys early.
    for k in root_map.keys() {
        parse_root_name(k)
            .map_err(|e| PlanError::new(ErrorCode::SchemaInvalid, "rollback", e, None))?;
    }

    let ctx = RollbackContext {
        snapshot_path: snapshot_path.clone(),
        root_map,
        created_files: latest.created_files.clone(),
        state_path: state_dir.join(OWNED_STATE_FILE),
        previous_state_existed: latest.previous_state_existed,
    };

    let (restored_files, removed_created_files, state_restored) =
        execute_rollback_inner(&ctx).map_err(|e| {
            PlanError::new(ErrorCode::VfsFailed, "rollback_exec", e, None)
        })?;

    Ok(RollbackReport {
        slug: latest.slug,
        snapshot_path,
        restored_files,
        removed_created_files,
        state_restored,
    })
}

fn parse_kv_arg(raw: &str, flag: &str) -> Result<(String, String), PlanError> {
    let Some((k, v)) = raw.split_once('=') else {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "parse_args",
            format!("Expected KEY=VALUE for {flag}, got {raw:?}"),
            None,
        ));
    };
    if k.trim().is_empty() || v.trim().is_empty() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "parse_args",
            format!("Empty key or value for {flag}: {raw:?}"),
            None,
        ));
    }
    Ok((k.trim().to_string(), v.trim().to_string()))
}

pub(crate) fn parse_opt_kv(raw: &str) -> Result<(String, String), PlanError> {
    let Some((k, v)) = raw.split_once('=') else {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "parse_args",
            format!("Expected k=v for --opt, got {raw:?}"),
            None,
        ));
    };
    let key = k.trim();
    if key.is_empty() {
        return Err(PlanError::new(
            ErrorCode::SchemaInvalid,
            "parse_args",
            format!("Empty option key in --opt {raw:?}"),
            None,
        ));
    }
    Ok((key.to_string(), v.to_string()))
}

fn apply_root_kv(roots: &mut RootPaths, key: &str, val: &str) -> Result<(), PlanError> {
    let p = PathBuf::from(val);
    match key {
        "game" => roots.game = Some(p),
        "generated" | "gen" => roots.generated = Some(p),
        "windata" => roots.windata = Some(p),
        "home" => roots.home = Some(p),
        "prefix" => roots.prefix = Some(p),
        other => {
            return Err(PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                format!("Unknown --root key {other:?}; expected game|generated|windata|home|prefix"),
                None,
            ));
        }
    }
    Ok(())
}

fn emit_err(err: &PlanError, json_mode: bool) -> i32 {
    if json_mode {
        if let Ok(s) = serde_json::to_string_pretty(&err.envelope) {
            println!("{s}");
        }
    } else {
        eprintln!("ERROR: {}", err.envelope.message);
        if let Some(sug) = &err.envelope.suggestion {
            eprintln!("HINT: {sug}");
        }
    }
    err.exit_code()
}

/// Dispatches `split-handler <plan|diff|apply|rollback|migrate|verify>` subcommands.
/// Returns `None` when the invocation belongs to the legacy handler CLI.
pub fn cli_subcommand(args: &[String]) -> Option<i32> {
    let cmd = args.first().map(String::as_str)?;
    if !matches!(cmd, "plan" | "diff" | "apply" | "rollback" | "migrate" | "verify") {
        return None;
    }
    let rest = &args[1..];
    let json_mode = rest.iter().any(|a| a == "--json");

    let code = match cmd {
        "plan" => cli_plan(rest, json_mode),
        "diff" => cli_diff(rest, json_mode),
        "apply" => cli_apply(rest, json_mode),
        "rollback" => cli_rollback(rest, json_mode),
        "migrate" => crate::handler_migrate::cli_migrate(rest, json_mode),
        "verify" => crate::verify::cli_verify(rest, json_mode),
        _ => unreachable!(),
    };
    Some(code)
}

fn cli_plan(args: &[String], json_mode: bool) -> i32 {
    let mut recipe_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut opts = PlanOptions::default();

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--legacy-netns" => {
                opts.legacy_netns_opt_in = true;
                i += 1;
            }
            "--strict-build" => {
                opts.strict_build_match = true;
                i += 1;
            }
            "--build-id" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --build-id", None),
                        json_mode,
                    );
                };
                opts.build_id = Some(val.clone());
                i += 2;
            }
            "--profile" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --profile", None),
                        json_mode,
                    );
                };
                opts.profiles.push(val.clone());
                i += 2;
            }
            "--players" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --players", None),
                        json_mode,
                    );
                };
                match val.parse::<u8>() {
                    Ok(n) => opts.players = n,
                    Err(_) => {
                        return emit_err(
                            &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Invalid --players value: {val:?}"), None),
                            json_mode,
                        );
                    }
                }
                i += 2;
            }
            "--tile" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --tile", None),
                        json_mode,
                    );
                };
                let parsed = val
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
                match parsed {
                    Some((w, h)) if w > 0 && h > 0 => {
                        opts.tile_width = w;
                        opts.tile_height = h;
                    }
                    _ => {
                        return emit_err(
                            &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Invalid --tile value (expected WxH): {val:?}"), None),
                            json_mode,
                        );
                    }
                }
                i += 2;
            }
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --out", None),
                        json_mode,
                    );
                };
                out_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--state-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --state-dir", None),
                        json_mode,
                    );
                };
                opts.state_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--root" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --root", None),
                        json_mode,
                    );
                };
                match parse_kv_arg(val, "--root").and_then(|(k, v)| apply_root_kv(&mut opts.roots, &k, &v)) {
                    Ok(()) => {}
                    Err(e) => return emit_err(&e, json_mode),
                }
                i += 2;
            }
            "--opt" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --opt", None),
                        json_mode,
                    );
                };
                match parse_opt_kv(val) {
                    Ok((k, v)) => {
                        opts.options.insert(k, v);
                    }
                    Err(e) => return emit_err(&e, json_mode),
                }
                i += 2;
            }
            opt_eq if opt_eq.starts_with("--opt=") => {
                let val = &opt_eq[6..];
                match parse_opt_kv(val) {
                    Ok((k, v)) => {
                        opts.options.insert(k, v);
                    }
                    Err(e) => return emit_err(&e, json_mode),
                }
                i += 1;
            }
            flag if flag.starts_with('-') => {
                return emit_err(
                    &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Unknown flag: {flag}"), None),
                    json_mode,
                );
            }
            pos => {
                if recipe_path.is_none() {
                    recipe_path = Some(PathBuf::from(pos));
                } else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Unexpected argument: {pos}"), None),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    let Some(recipe_path) = recipe_path else {
        return emit_err(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-handler plan <recipe.toml> [--players N] [--tile WxH] [--out plan.lock] [--state-dir DIR] [--root k=v] [--opt k=v] [--profile NAME] [--legacy-netns] [--build-id ID] [--strict-build] [--json]",
                None,
            ),
            json_mode,
        );
    };

    let doctor = collect_system_report();
    let plan = match compile_plan(&recipe_path, &opts, &doctor) {
        Ok(p) => p,
        Err(e) => return emit_err(&e, json_mode),
    };
    let mut json_bytes = match serde_json::to_vec_pretty(&plan) {
        Ok(b) => b,
        Err(e) => {
            return emit_err(
                &PlanError::new(ErrorCode::SchemaInvalid, "serialize_plan", e.to_string(), None),
                json_mode,
            );
        }
    };
    json_bytes.push(b'\n');

    if let Some(out) = out_path {
        if let Err(e) = write_atomic(&out, &json_bytes, 0o600) {
            return emit_err(
                &PlanError::new(ErrorCode::VfsFailed, "write_plan", e.to_string(), None),
                json_mode,
            );
        }
        if json_mode {
            print!("{}", String::from_utf8_lossy(&json_bytes));
        } else {
            eprintln!("[split-handler] Wrote plan -> {}", out.display());
        }
    } else {
        print!("{}", String::from_utf8_lossy(&json_bytes));
    }
    0
}

fn cli_diff(args: &[String], json_mode: bool) -> i32 {
    let pos: Vec<&String> = args.iter().filter(|a| a.as_str() != "--json").collect();
    if pos.len() != 2 {
        return emit_err(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-handler diff <plan_a.lock> <plan_b.lock> [--json]",
                None,
            ),
            json_mode,
        );
    }
    let plan_a = match load_plan_lock(Path::new(pos[0])) {
        Ok(p) => p,
        Err(e) => return emit_err(&e, json_mode),
    };
    let plan_b = match load_plan_lock(Path::new(pos[1])) {
        Ok(p) => p,
        Err(e) => return emit_err(&e, json_mode),
    };
    let delta = diff_plans(&plan_a, &plan_b);
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&delta).unwrap_or_default());
    } else {
        println!("{}", format_plan_delta(&delta));
    }
    0
}

fn cli_apply(args: &[String], json_mode: bool) -> i32 {
    let mut plan_path: Option<PathBuf> = None;
    let mut opts = ApplyOptions {
        state_dir: None,
        roots: RootPaths::default(),
        recipe_path: None,
        force: false,
    };

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--force" => {
                opts.force = true;
                i += 1;
            }
            "--state-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --state-dir", None),
                        json_mode,
                    );
                };
                opts.state_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--recipe" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --recipe", None),
                        json_mode,
                    );
                };
                opts.recipe_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--root" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --root", None),
                        json_mode,
                    );
                };
                match parse_kv_arg(val, "--root").and_then(|(k, v)| apply_root_kv(&mut opts.roots, &k, &v)) {
                    Ok(()) => {}
                    Err(e) => return emit_err(&e, json_mode),
                }
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return emit_err(
                    &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Unknown flag: {flag}"), None),
                    json_mode,
                );
            }
            pos => {
                if plan_path.is_none() {
                    plan_path = Some(PathBuf::from(pos));
                } else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Unexpected argument: {pos}"), None),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    let Some(plan_path) = plan_path else {
        return emit_err(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-handler apply <plan.lock> [--state-dir DIR] [--recipe recipe.toml] [--root k=v] [--force] [--json]",
                None,
            ),
            json_mode,
        );
    };

    let plan = match load_plan_lock(&plan_path) {
        Ok(p) => p,
        Err(e) => return emit_err(&e, json_mode),
    };
    match apply_plan(&plan, &opts) {
        Ok(rep) => {
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            } else {
                println!(
                    "[split-handler] Applied {}: {} file(s), {} set, {} removed, {} preserved (snapshot: {}).",
                    rep.slug,
                    rep.files_written,
                    rep.keys_set,
                    rep.keys_removed,
                    rep.keys_preserved,
                    rep.snapshot_path.display()
                );
            }
            0
        }
        Err(e) => emit_err(&e, json_mode),
    }
}

fn cli_rollback(args: &[String], json_mode: bool) -> i32 {
    let mut target: Option<String> = None;
    let mut state_dir: Option<PathBuf> = None;
    let mut roots = RootPaths::default();

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--state-dir" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --state-dir", None),
                        json_mode,
                    );
                };
                state_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--root" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", "Missing value for --root", None),
                        json_mode,
                    );
                };
                match parse_kv_arg(val, "--root").and_then(|(k, v)| apply_root_kv(&mut roots, &k, &v)) {
                    Ok(()) => {}
                    Err(e) => return emit_err(&e, json_mode),
                }
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return emit_err(
                    &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Unknown flag: {flag}"), None),
                    json_mode,
                );
            }
            pos => {
                if target.is_none() {
                    target = Some(pos.to_string());
                } else {
                    return emit_err(
                        &PlanError::new(ErrorCode::SchemaInvalid, "parse_args", format!("Unexpected argument: {pos}"), None),
                        json_mode,
                    );
                }
                i += 1;
            }
        }
    }

    let Some(target) = target else {
        return emit_err(
            &PlanError::new(
                ErrorCode::SchemaInvalid,
                "parse_args",
                "Usage: split-handler rollback <slug|snapshot.tar.zst> [--state-dir DIR] [--root k=v] [--json]",
                None,
            ),
            json_mode,
        );
    };
    match rollback_plan(&target, state_dir.as_deref(), &roots) {
        Ok(rep) => {
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            } else {
                println!(
                    "[split-handler] Rolled back {}: {} file(s) restored, {} created file(s) removed (state_restored={}).",
                    rep.slug, rep.restored_files, rep.removed_created_files, rep.state_restored
                );
            }
            0
        }
        Err(e) => emit_err(&e, json_mode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use split_handler_spec::NetworkStrategy;
    use tempfile::tempdir;

    fn sample_doctor() -> SystemDoctorReport {
        SystemDoctorReport {
            kernel_version: "7.2.0".to_string(),
            userns: true,
            pivot_root: true,
            empty_mntns_supported: true,
            bwrap_version: Some("0.12.0".to_string()),
            bwrap_is_setuid: Some(false),
            bwrap_has_openat2: true,
            overlayfs_tmpfs_userxattr_probe: true,
            overlayfs_safe_opts: "userxattr".to_string(),
            fuse_overlayfs: true,
            fuse_overlayfs_version: Some("1.18.0".to_string()),
            umu_version: Some("1.4.4".to_string()),
            landlock_abi: Some(10),
            reflink_supported: false,
            uinput: true,
            pasta_version: None,
            netns: true,
            systemd_version: None,
            cgroup_v2: true,
            gamescope_version: Some("3.17.2".to_string()),
            libei_ok: true,
            ntsync: true,
            vram_total_mb: None,
            vram_used_mb: None,
            known_issues: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn sample_recipe(extra_cfg: &str) -> String {
        format!(
            r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "demo-game"
name = "Demo Game"
version = "1.0.0"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "lan"

[launch]
exe = "Demo.exe"
runner = "umu"
umu_gameid = "123456"
umu_store = "steam"
args = ["-w", "{{tile.w}}", "-h", "{{tile.h}}", "-p", "{{players}}", "-s", "{{seat}}", "-ui", "{{opt.ui_scale}}"]
ready_when = "gamescope_ready_fd"

[[options]]
id = "ui_scale"
type = "bool"
default = true
label = "Large UI"

{extra_cfg}
"#
        )
    }

    #[test]
    fn plan_has_no_side_effects_and_round_trips() {
        let td = tempdir().unwrap();
        let recipe_path = td.path().join("recipe.toml");
        let game_dir = td.path().join("game");
        let windata = td.path().join("windata");
        fs::create_dir_all(&game_dir).unwrap();
        fs::create_dir_all(&windata).unwrap();
        let cfg_text = "[Video]\nWidth=800\nVolume=50\n";
        fs::write(windata.join("settings.ini"), cfg_text).unwrap();
        let recipe_src = sample_recipe(
            r#"
[[config]]
root = "windata"
file = "settings.ini"
format = "ini"
[config.set]
"Video.Width" = 1280
"Video.Height" = 1080
"#,
        );
        fs::write(&recipe_path, &recipe_src).unwrap();
        let recipe_before = sha256_hex(&fs::read(&recipe_path).unwrap());

        let opts = PlanOptions {
            players: 2,
            tile_width: 960,
            tile_height: 1080,
            roots: RootPaths {
                game: Some(game_dir),
                windata: Some(windata.clone()),
                ..RootPaths::default()
            },
            state_dir: Some(td.path().join("state")),
            ..PlanOptions::default()
        };
        let plan = compile_plan(&recipe_path, &opts, &sample_doctor()).expect("plan");
        assert_eq!(plan.players, 2);
        assert_eq!(plan.seats.len(), 2);
        assert!(plan.seats[1].launch_args.contains(&"1".to_string()));
        assert_eq!(plan.config_diffs.len(), 2);
        let height_diff = plan.config_diffs.iter().find(|d| d.key == "Video.Height").unwrap();
        let width_diff = plan.config_diffs.iter().find(|d| d.key == "Video.Width").unwrap();
        assert_eq!(height_diff.action, ConfigDiffAction::Set);
        assert_eq!(width_diff.action, ConfigDiffAction::PreserveUser);

        // Source recipe and target file untouched.
        assert_eq!(sha256_hex(&fs::read(&recipe_path).unwrap()), recipe_before);
        assert_eq!(fs::read_to_string(windata.join("settings.ini")).unwrap(), cfg_text);

        let serialized = serde_json::to_string_pretty(&plan).unwrap();
        let parsed = parse_plan_lock_json(&serialized).expect("round-trip");
        assert_eq!(parsed.recipe_slug, "demo-game");
    }

    #[test]
    fn diff_detects_players_and_config_changes() {
        let td = tempdir().unwrap();
        let rp = td.path().join("recipe.toml");
        fs::write(
            &rp,
            sample_recipe(
                r#"
[[config]]
root = "windata"
file = "cfg.json"
format = "json"
[config.set]
"/video/width" = 1280
"#,
            ),
        )
        .unwrap();
        let base_opts = PlanOptions {
            players: 2,
            tile_width: 960,
            tile_height: 1080,
            state_dir: Some(td.path().join("state")),
            ..PlanOptions::default()
        };
        let p2 = compile_plan(&rp, &base_opts, &sample_doctor()).unwrap();
        let mut opts4 = base_opts;
        opts4.players = 4;
        opts4.tile_width = 640;
        let p4 = compile_plan(&rp, &opts4, &sample_doctor()).unwrap();

        let delta = diff_plans(&p2, &p4);
        assert!(delta.has_changes);
        assert_eq!(delta.players_changed, Some((2, 4)));
        assert!(!delta.seat_changes.is_empty());
        assert!(format_plan_delta(&delta).contains("players: 2 -> 4"));
    }

    #[test]
    fn owned_keys_3way_preserves_user_edits_and_is_idempotent() {
        let td = tempdir().unwrap();
        let windata = td.path().join("windata");
        let state_dir = td.path().join("state");
        fs::create_dir_all(&windata).unwrap();
        let ini_path = windata.join("game.ini");
        fs::write(&ini_path, "[Video]\nWidth=800\nVolume=33\n").unwrap();

        let rp1 = td.path().join("r1.toml");
        fs::write(
            &rp1,
            sample_recipe(
                r#"
[[config]]
root = "windata"
file = "game.ini"
format = "ini"
[config.set]
"Video.Width" = 960
"Video.Height" = 540
"#,
            ),
        )
        .unwrap();

        let roots = RootPaths {
            windata: Some(windata.clone()),
            ..RootPaths::default()
        };
        // First apply: Height does not exist (Set), Width exists without last_applied_hash (PreserveUser).
        let plan1 = compile_plan(
            &rp1,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();
        let rep1 = apply_plan(
            &plan1,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: roots.clone(),
                recipe_path: Some(rp1.clone()),
                force: false,
            },
        )
        .unwrap();
        assert_eq!(rep1.keys_set, 1);
        assert_eq!(rep1.keys_preserved, 1);
        let after1 = fs::read_to_string(&ini_path).unwrap();
        assert!(after1.contains("Width=800"), "unmanaged existing key preserved: {after1}");
        assert!(after1.contains("Height=540"), "missing key set: {after1}");
        assert!(after1.contains("Volume=33"), "sibling key preserved: {after1}");

        // Second recipe updates owned key Height=540 -> 720 (must update cleanly).
        let rp2 = td.path().join("r2.toml");
        fs::write(
            &rp2,
            sample_recipe(
                r#"
[[config]]
root = "windata"
file = "game.ini"
format = "ini"
[config.set]
"Video.Height" = 720
"#,
            ),
        )
        .unwrap();
        let plan2 = compile_plan(
            &rp2,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();
        let rep2 = apply_plan(
            &plan2,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: roots.clone(),
                recipe_path: Some(rp2.clone()),
                force: false,
            },
        )
        .unwrap();
        assert_eq!(rep2.keys_set, 1);
        assert!(fs::read_to_string(&ini_path).unwrap().contains("Height=720"));

        // User edits Height=999 -> handler must preserve user edit on next plan/apply.
        let edited = fs::read_to_string(&ini_path).unwrap().replace("Height=720", "Height=999");
        fs::write(&ini_path, edited).unwrap();
        let plan3 = compile_plan(
            &rp2,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();
        assert_eq!(plan3.config_diffs[0].action, ConfigDiffAction::PreserveUser);
        let rep3 = apply_plan(
            &plan3,
            &ApplyOptions {
                state_dir: Some(state_dir),
                roots,
                recipe_path: Some(rp2),
                force: false,
            },
        )
        .unwrap();
        assert_eq!(rep3.keys_preserved, 1);
        assert!(fs::read_to_string(&ini_path).unwrap().contains("Height=999"));
    }

    #[test]
    fn drop_guard_rolls_back_on_partial_failure() {
        let td = tempdir().unwrap();
        let windata = td.path().join("windata");
        let state_dir = td.path().join("state");
        fs::create_dir_all(&windata).unwrap();
        let f1 = windata.join("a.json");
        let f2 = windata.join("b.json");
        fs::write(&f1, "{\"old\":1}\n").unwrap();

        let rp = td.path().join("recipe.toml");
        fs::write(
            &rp,
            sample_recipe(
                r#"
[[config]]
root = "windata"
file = "a.json"
format = "json"
[config.set]
"/added" = true

[[config]]
root = "windata"
file = "b.json"
format = "json"
[config.set]
"/created" = true
"#,
            ),
        )
        .unwrap();
        let roots = RootPaths {
            windata: Some(windata),
            ..RootPaths::default()
        };
        let plan = compile_plan(
            &rp,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();

        let err = apply_plan_inner(
            &plan,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots,
                recipe_path: Some(rp),
                force: false,
            },
            Some(1),
        )
        .expect_err("expected injected failure");
        assert_eq!(err.envelope.code, ErrorCode::VfsFailed);
        assert_eq!(fs::read_to_string(&f1).unwrap(), "{\"old\":1}\n");
        assert!(!f2.exists());
        assert!(!state_dir.join(OWNED_STATE_FILE).exists());
    }

    #[test]
    fn manual_rollback_and_drift_check_work() {
        let td = tempdir().unwrap();
        let windata = td.path().join("windata");
        let state_dir = td.path().join("state");
        fs::create_dir_all(&windata).unwrap();
        let cfg_fp = windata.join("prefs.json");
        fs::write(&cfg_fp, "{\"lang\":\"en\"}\n").unwrap();
        let rp = td.path().join("recipe.toml");
        let original_recipe = sample_recipe(
            r#"
[[config]]
root = "windata"
file = "prefs.json"
format = "json"
[config.set]
"/split" = true
"#,
        );
        fs::write(&rp, &original_recipe).unwrap();

        let roots = RootPaths {
            windata: Some(windata),
            ..RootPaths::default()
        };
        let plan = compile_plan(
            &rp,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();

        // Drift check blocks apply when recipe changed.
        fs::write(&rp, format!("{original_recipe}\n# changed\n")).unwrap();
        let drift_err = apply_plan(
            &plan,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: roots.clone(),
                recipe_path: Some(rp.clone()),
                force: false,
            },
        )
        .expect_err("expected drift error");
        assert_eq!(drift_err.envelope.code, ErrorCode::PlanDrift);
        assert_eq!(drift_err.exit_code(), 14);

        // Restore recipe, apply, then rollback.
        fs::write(&rp, original_recipe).unwrap();
        apply_plan(
            &plan,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: roots.clone(),
                recipe_path: Some(rp),
                force: false,
            },
        )
        .expect("apply");
        assert!(fs::read_to_string(&cfg_fp).unwrap().contains("\"split\": true"));

        let rb = rollback_plan("demo-game", Some(&state_dir), &roots).expect("rollback");
        assert_eq!(rb.restored_files, 1);
        assert_eq!(fs::read_to_string(&cfg_fp).unwrap(), "{\"lang\":\"en\"}\n");
        assert!(!state_dir.join(OWNED_STATE_FILE).exists());
    }

    #[test]
    fn refuses_direct_gamedir_writes_and_symlinks() {
        let td = tempdir().unwrap();
        let game_dir = td.path().join("game");
        let windata = td.path().join("windata");
        let state_dir = td.path().join("state");
        fs::create_dir_all(&game_dir).unwrap();
        fs::create_dir_all(&windata).unwrap();

        let rp_game = td.path().join("game_cfg.toml");
        fs::write(
            &rp_game,
            sample_recipe(
                r#"
[[config]]
root = "game"
file = "engine.ini"
format = "ini"
[config.set]
"Video.Width" = 960
"#,
            ),
        )
        .unwrap();
        let plan_game = compile_plan(
            &rp_game,
            &PlanOptions {
                roots: RootPaths {
                    game: Some(game_dir),
                    ..RootPaths::default()
                },
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();
        let err = apply_plan(
            &plan_game,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: RootPaths::default(),
                recipe_path: None,
                force: false,
            },
        )
        .expect_err("must refuse direct $GAMEDIR write");
        assert_eq!(err.envelope.code, ErrorCode::CapabilityDenied);

        let real = td.path().join("real.ini");
        fs::write(&real, "[Video]\nWidth=800\n").unwrap();
        std::os::unix::fs::symlink(&real, windata.join("sym.ini")).unwrap();
        let rp_sym = td.path().join("sym.toml");
        fs::write(
            &rp_sym,
            sample_recipe(
                r#"
[[config]]
root = "windata"
file = "sym.ini"
format = "ini"
[config.set]
"Video.Width" = 960
"#,
            ),
        )
        .unwrap();
        assert!(
            compile_plan(
                &rp_sym,
                &PlanOptions {
                    roots: RootPaths {
                        windata: Some(windata),
                        ..RootPaths::default()
                    },
                    state_dir: Some(state_dir),
                    ..PlanOptions::default()
                },
                &sample_doctor(),
            )
            .is_err()
        );
    }

    #[test]
    fn compile_plan_resolves_mixins_and_enforces_security_locks() {
        use split_handler_spec::{CapabilityTier, MIXIN_V1_SCHEMA};

        let td = tempdir().unwrap();
        let state_dir = td.path().join("state");
        let ok_rp = td.path().join("ue5.toml");
        fs::write(
            &ok_rp,
            r#"
schema = "splitgames.recipe/v2"
extends = ["engine:unreal5@2", "net:gbe-coldclient@2026", "input:xinput-isolated@1", "runtime:proton-umu@1"]

[meta]
slug = "ue5-coop"
name = "UE5 Coop"
version = "1.0.0"
min_players = 2
max_players = 4

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "virtual_lan_only"

[launch]
exe = "Game.exe"
umu_gameid = "123456"
umu_store = "steam"
args = ["-NoSplash"]
"#,
        )
        .unwrap();

        let plan = compile_plan(
            &ok_rp,
            &PlanOptions {
                players: 2,
                tile_width: 960,
                tile_height: 1080,
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("plan with mixins");
        assert_eq!(
            plan.mixins_resolved,
            vec![
                "engine:unreal5@2",
                "net:gbe-coldclient@2026",
                "input:xinput-isolated@1",
                "runtime:proton-umu@1",
            ]
        );
        assert_eq!(plan.computed_tier, CapabilityTier::Tier3);
        assert_eq!(plan.network_provider, NetworkStrategy::ColdClientLoader);
        assert_eq!(
            plan.seats[0].launch_args,
            vec!["-windowed", "-ResX=960", "-ResY=1080", "-NoSplash"]
        );
        assert_eq!(plan.seats[0].env.get("PROTON_ENABLE_NVAPI").map(String::as_str), Some("0"));
        assert!(plan.seats[0].vfs_layers.iter().any(|l| l.contains("gbe-coldclient")));

        // Escalation error returns exit code 21.
        let esc_rp = td.path().join("esc.toml");
        fs::write(
            &esc_rp,
            r#"
schema = "splitgames.recipe/v2"
extends = ["net:gbe-coldclient@2026"]

[meta]
slug = "esc-coop"
name = "Esc Coop"
version = "1.0.0"
min_players = 2
max_players = 2

[capabilities]
network = "none"

[launch]
exe = "Game.exe"
umu_gameid = "123456"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();
        let esc_err = compile_plan(
            &esc_rp,
            &PlanOptions {
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect_err("must reject escalation");
        assert_eq!(esc_err.envelope.code, ErrorCode::CapabilityEscalation);
        assert_eq!(esc_err.exit_code(), 21);

        // Cycle error returns exit code 22.
        let mut reg = MixinRegistry::empty();
        reg.insert_toml(&format!(
            "schema = \"{MIXIN_V1_SCHEMA}\"\nid = \"cyc:a@1\"\nextends = [\"cyc:b@1\"]\n"
        ))
        .unwrap();
        reg.insert_toml(&format!(
            "schema = \"{MIXIN_V1_SCHEMA}\"\nid = \"cyc:b@1\"\nextends = [\"cyc:a@1\"]\n"
        ))
        .unwrap();
        let cyc_rp = td.path().join("cyc.toml");
        fs::write(
            &cyc_rp,
            r#"
schema = "splitgames.recipe/v2"
extends = ["cyc:a@1"]
[meta]
slug = "cyc-coop"
name = "Cycle Coop"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
network = "none"
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();
        let cyc_err = compile_plan_with_registry(
            &cyc_rp,
            &PlanOptions {
                state_dir: Some(state_dir),
                ..PlanOptions::default()
            },
            &sample_doctor(),
            &reg,
        )
        .expect_err("must reject cycle");
        assert_eq!(cyc_err.envelope.code, ErrorCode::MixinConflict);
        assert_eq!(cyc_err.exit_code(), 22);
    }

    #[test]
    fn compile_plan_applies_performance_gamescope_and_cgroup_weights() {
        let td = tempdir().unwrap();
        let rp = td.path().join("perf.toml");
        fs::write(
            &rp,
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "perf-coop"
name = "Perf Coop"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
network = "none"
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
[performance]
cgroups_cpu_weight = 300
cgroups_io_weight = 100
default_upscaler = "fsr"
sharpness = 10.0
render_scale_default = 1.5
prefer_vk_device = "1002:7300"
allow_frame_gen = true
frame_gen_tool = "lsfg-vk"
frame_gen_user_attested = true
frame_gen_version = "2.1.0"
"#,
        )
        .unwrap();
        let plan = compile_plan(
            &rp,
            &PlanOptions {
                players: 2,
                tile_width: 960,
                tile_height: 1080,
                state_dir: Some(td.path().join("state")),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("performance plan");
        let seat = &plan.seats[0];
        assert_eq!(
            seat.gamescope_args,
            vec!["-W", "960", "-H", "1080", "-F", "fsr", "--sharpness", "10", "-m", "1.50", "--prefer-vk-device", "1002:7300"]
        );
        assert_eq!(seat.cgroup_cpu_weight, Some(300));
        assert_eq!(seat.cgroup_io_weight, Some(100));
        assert_eq!(seat.frame_gen_tool.as_deref(), Some("lsfg-vk"));
        assert_eq!(seat.frame_gen_version.as_deref(), Some("2.1.0"));
    }

    #[test]
    fn compile_plan_runs_provider_ladder_pasta_priority_and_seat_identity() {
        let td = tempdir().unwrap();
        let state_dir = td.path().join("state");
        let rp = td.path().join("ladder.toml");
        fs::write(
            &rp,
            r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "ladder-coop"
name = "Ladder Coop"
version = "1.0.0"
min_players = 2
max_players = 4

[needs]
distinct_identity = true
lan_discovery = { protocol = "udp", ports = [47584] }
single_instance_lock = "bypass"

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "virtual_lan_only"

[launch]
exe = "Game.exe"
umu_gameid = "123456"
umu_store = "steam"
ready_when = "gamescope_ready_fd"

[network.identity]
steam_id = "profile_deterministic"
hwid_mode = "virtual_per_seat"
"#,
        )
        .unwrap();

        let avail = ProviderAvailability {
            gbe_regular_win: true,
            pasta_bin: Some(PathBuf::from("/usr/bin/pasta")),
            pasta_version: Some(crate::provider::PASTA_REF_VERSION.to_string()),
            legacy_netns_available: true,
            legacy_netns_opt_in: false,
            host_arch: "x86_64".to_string(),
            ..ProviderAvailability::default()
        };

        let plan = compile_plan(
            &rp,
            &PlanOptions {
                players: 2,
                state_dir: Some(state_dir.clone()),
                provider_availability: Some(avail),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("plan with ladder + pasta");

        assert_eq!(plan.network_provider, NetworkStrategy::GbeForkRegular);
        assert_eq!(
            plan.seats[0].bwrap_args,
            vec!["--unshare-user", "--unshare-net"]
        );
        assert!(plan.seats[0].netns.is_none());
        assert_eq!(
            plan.seats[0].env.get("SPLIT_NET_ISOLATION").map(String::as_str),
            Some("pasta")
        );
        assert_eq!(
            plan.seats[0].env.get("SPLIT_SEAT_STEAM_ID").map(String::as_str),
            Some("76561197960287931")
        );
        assert_eq!(
            plan.seats[1].env.get("SPLIT_SEAT_STEAM_ID").map(String::as_str),
            Some("76561197960287932")
        );
        assert_eq!(
            plan.seats[0].env.get("SPLIT_SEAT_HWID_MODE").map(String::as_str),
            Some("virtual_per_seat")
        );
        assert_ne!(
            plan.seats[0].env.get("SPLIT_SEAT_MACHINE_GUID"),
            plan.seats[1].env.get("SPLIT_SEAT_MACHINE_GUID")
        );
        assert_eq!(
            plan.seats[0].env.get("SPLIT_SEAT_HOSTNAME").map(String::as_str),
            Some("split-ladder-coop-p1")
        );

        // Legacy split-netns requires explicit opt-in even in compile_plan.
        let legacy_rp = td.path().join("legacy_netns.toml");
        fs::write(
            &legacy_rp,
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "legacy-netns-coop"
name = "Legacy Netns Coop"
version = "1.0.0"
min_players = 2
max_players = 2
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
        )
        .unwrap();

        let err = compile_plan(
            &legacy_rp,
            &PlanOptions {
                state_dir: Some(state_dir.clone()),
                provider_availability: Some(ProviderAvailability {
                    legacy_netns_available: true,
                    legacy_netns_opt_in: false,
                    ..ProviderAvailability::default()
                }),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect_err("split-netns must require opt-in");
        assert_eq!(err.envelope.code, ErrorCode::CapabilityDenied);

        let ok_legacy = compile_plan(
            &legacy_rp,
            &PlanOptions {
                state_dir: Some(state_dir),
                legacy_netns_opt_in: true,
                provider_availability: Some(ProviderAvailability {
                    legacy_netns_available: true,
                    legacy_netns_opt_in: true,
                    ..ProviderAvailability::default()
                }),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("opt-in legacy split-netns");
        assert_eq!(ok_legacy.network_provider, NetworkStrategy::SplitNetns);
        assert_eq!(ok_legacy.seats[0].netns.as_deref(), Some("split-p1"));
        assert_eq!(ok_legacy.seats[1].netns.as_deref(), Some("split-p2"));
    }

    #[test]
    fn all_eight_config_formats_plan_apply_3way_and_rollback() {
        let td = tempdir().unwrap();
        let windata = td.path().join("windata");
        let prefix = td.path().join("prefix");
        let state_dir = td.path().join("state");
        fs::create_dir_all(&windata).unwrap();
        fs::create_dir_all(&prefix).unwrap();

        fs::write(windata.join("a.ini"), "# keep\r\n[Video]\r\nWidth = 800\r\n").unwrap();
        fs::write(
            windata.join("b.xml"),
            "<?xml version=\"1.0\"?>\n<Settings><Video w=\"800\">600</Video></Settings>\n",
        )
        .unwrap();
        fs::write(windata.join("c.json"), r#"{"a/b":{"k~1":10},"keep":true}"#).unwrap();
        fs::write(windata.join("d.toml"), "# comment\n[video]\nwidth = 800 # inline\n").unwrap();
        fs::write(windata.join("e.yaml"), "# hdr\nvideo:\n  width: 800 # keep\n").unwrap();
        fs::write(
            windata.join("f.vdf"),
            "\"Cfg\"\n{\n\t\"Name\"\t\t\"Old\"\n}\n",
        )
        .unwrap();
        fs::write(windata.join("g.cfg"), "// source\ncl_fov 90\n").unwrap();
        fs::write(
            prefix.join("user.reg"),
            "WINE REGISTRY Version 2\n\n[Software\\\\Demo] 1700000000\n\"Width\"=dword:00000320\n",
        )
        .unwrap();

        let rp = td.path().join("all8.toml");
        fs::write(
            &rp,
            sample_recipe(
                r#"
[[config]]
root = "windata"
file = "a.ini"
format = "ini"
[config.set]
"Video.Height" = 540

[[config]]
root = "windata"
file = "b.xml"
format = "xml"
[config.set]
"/Settings/Video/@h" = 540

[[config]]
root = "windata"
file = "c.json"
format = "json"
[config.set]
"/a~1b/k~02" = 99

[[config]]
root = "windata"
file = "d.toml"
format = "toml"
[config.set]
"video.height" = 540

[[config]]
root = "windata"
file = "e.yaml"
format = "yaml"
[config.set]
"video.height" = 540

[[config]]
root = "windata"
file = "f.vdf"
format = "vdf"
[config.set]
"Cfg.LAN" = "1"

[[config]]
root = "windata"
file = "g.cfg"
format = "cfg"
[config.set]
"cl_updaterate" = 60

[[config]]
root = "prefix"
file = "user.reg"
format = "registry"
[config.set]
"Software\\Demo|Height" = 540
"#,
            ),
        )
        .unwrap();

        let roots = RootPaths {
            windata: Some(windata.clone()),
            prefix: Some(prefix.clone()),
            ..RootPaths::default()
        };
        let plan = compile_plan(
            &rp,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("compile all 8 formats");
        assert_eq!(plan.config_diffs.len(), 8);
        assert!(plan.config_diffs.iter().all(|d| d.action == ConfigDiffAction::Set));

        let rep = apply_plan(
            &plan,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: roots.clone(),
                recipe_path: Some(rp.clone()),
                force: false,
            },
        )
        .expect("apply all 8 formats");
        assert_eq!(rep.keys_set, 8);
        assert_eq!(rep.files_written, 8);

        assert!(fs::read_to_string(windata.join("a.ini")).unwrap().contains("Height = 540\r\n"));
        assert!(fs::read_to_string(windata.join("b.xml")).unwrap().contains("h=\"540\""));
        assert!(fs::read_to_string(windata.join("c.json")).unwrap().contains("\"k~2\": 99"));
        assert!(fs::read_to_string(windata.join("d.toml")).unwrap().contains("# inline"));
        assert!(fs::read_to_string(windata.join("d.toml")).unwrap().contains("height = 540"));
        assert!(fs::read_to_string(windata.join("e.yaml")).unwrap().contains("# keep"));
        assert!(fs::read_to_string(windata.join("e.yaml")).unwrap().contains("height: 540"));
        assert!(fs::read_to_string(windata.join("f.vdf")).unwrap().contains("\"LAN\"\t\t\"1\""));
        assert!(fs::read_to_string(windata.join("g.cfg")).unwrap().contains("cl_updaterate \"60\""));
        assert!(fs::read_to_string(prefix.join("user.reg")).unwrap().contains("\"Height\"=dword:0000021c"));

        // User modifies owned key in YAML -> 3-way merge preserves it on next plan.
        let edited_yaml = fs::read_to_string(windata.join("e.yaml"))
            .unwrap()
            .replace("height: 540", "height: 1440");
        fs::write(windata.join("e.yaml"), edited_yaml).unwrap();
        let replan = compile_plan(
            &rp,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .unwrap();
        let yaml_diff = replan
            .config_diffs
            .iter()
            .find(|d| d.file == "e.yaml" && d.key == "video.height")
            .unwrap();
        assert_eq!(yaml_diff.action, ConfigDiffAction::PreserveUser);

        // Rollback restores all 8 files cleanly.
        let rb = rollback_plan("demo-game", Some(&state_dir), &roots).expect("rollback");
        assert_eq!(rb.restored_files, 8);
        assert!(!fs::read_to_string(windata.join("a.ini")).unwrap().contains("Height"));
        assert!(!fs::read_to_string(prefix.join("user.reg")).unwrap().contains("Height"));
    }

    #[test]
    fn aob_patch_writes_generated_layer_and_aborts_on_mismatch() {
        let td = tempdir().unwrap();
        let game = td.path().join("game");
        let generated = td.path().join("generated");
        let state_dir = td.path().join("state");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&generated).unwrap();

        let original_bin = vec![0x90, 0x48, 0x8B, 0x45, 0x10, 0x74, 0x20, 0xC3];
        let bin_sha = sha256_hex(&original_bin);
        fs::write(game.join("game.bin"), &original_bin).unwrap();

        let rp = td.path().join("aob.toml");
        fs::write(
            &rp,
            sample_recipe(&format!(
                r#"
[[patches]]
kind = "aob"
file = "game.bin"
pattern = "48 8B 4? ?? 74 20"
replace_at = 4
replace_bytes = "EB"
expected_matches = 1
target_sha256 = "{bin_sha}"
on_mismatch = "abort"
"#
            )),
        )
        .unwrap();

        let roots = RootPaths {
            game: Some(game.clone()),
            generated: Some(generated.clone()),
            ..RootPaths::default()
        };
        let plan = compile_plan(
            &rp,
            &PlanOptions {
                roots: roots.clone(),
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("plan AOB patch");
        assert_eq!(plan.patches.len(), 1);
        assert_eq!(plan.patches[0].status, split_handler_spec::PatchPlanStatus::Ready);

        let rep = apply_plan(
            &plan,
            &ApplyOptions {
                state_dir: Some(state_dir.clone()),
                roots: roots.clone(),
                recipe_path: Some(rp),
                force: false,
            },
        )
        .expect("apply AOB patch");
        assert_eq!(rep.files_written, 1);
        assert_eq!(fs::read(game.join("game.bin")).unwrap(), original_bin, "$GAMEDIR must remain untouched");
        assert_eq!(fs::read(generated.join("game.bin")).unwrap()[5], 0xEB);

        // Rollback removes newly generated patched binary cleanly while keeping $GAMEDIR intact.
        let rb = rollback_plan("demo-game", Some(&state_dir), &roots).expect("rollback AOB");
        assert_eq!(rb.removed_created_files, 1);
        assert!(!generated.join("game.bin").exists());
        assert_eq!(fs::read(game.join("game.bin")).unwrap(), original_bin);

        // Mutate $GAMEDIR copy -> plan must fail with E_AOB_MISMATCH (exit 13).
        let changed_bin = vec![0x90, 0x48, 0x8B, 0x45, 0x10, 0x75, 0x20, 0xC3];
        fs::write(game.join("game.bin"), &changed_bin).unwrap();
        let bad_rp = td.path().join("aob_bad.toml");
        fs::write(
            &bad_rp,
            sample_recipe(&format!(
                r#"
[[patches]]
kind = "aob"
file = "game.bin"
pattern = "48 8B 4? ?? 74 20"
replace_at = 4
replace_bytes = "EB"
expected_matches = 1
target_sha256 = "{bin_sha}"
on_mismatch = "abort"
"#
            )),
        )
        .unwrap();
        let err = compile_plan(
            &bad_rp,
            &PlanOptions {
                roots: RootPaths {
                    game: Some(game),
                    ..RootPaths::default()
                },
                state_dir: Some(state_dir),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect_err("SHA mismatch must abort");
        assert_eq!(err.envelope.code, ErrorCode::AobMismatch);
        assert_eq!(err.exit_code(), 13);
    }

    #[test]
    fn compile_plan_enforces_tested_build_ids_and_exe_sha256() {
        let td = tempdir().unwrap();
        let state_dir = td.path().join("state");
        let steamapps = td.path().join("steamapps");
        let game = steamapps.join("common/Demo");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("Demo.exe"), b"exe-v2-after-update").unwrap();
        fs::write(
            steamapps.join("appmanifest_123456.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"123456\"\n\t\"buildid\"\t\t\"999999\"\n}\n",
        )
        .unwrap();

        let rp = td.path().join("recipe_build.toml");
        let expected_sha = sha256_hex(b"exe-v1");
        fs::write(
            &rp,
            sample_recipe(&format!(
                r#"
[match]
steam_appid = 123456
tested_build_ids = ["100001"]
exe_sha256 = ["{expected_sha}"]
"#
            )),
        )
        .unwrap();

        let warn_plan = compile_plan(
            &rp,
            &PlanOptions {
                roots: RootPaths {
                    game: Some(game.clone()),
                    ..RootPaths::default()
                },
                state_dir: Some(state_dir.clone()),
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect("non-strict compile_plan warns on build mismatch");
        assert!(
            warn_plan
                .warnings
                .iter()
                .any(|w| w.contains("999999") && w.contains("tested_build_ids"))
        );
        assert!(
            warn_plan
                .warnings
                .iter()
                .any(|w| w.contains("exe_sha256"))
        );

        let strict_err = compile_plan(
            &rp,
            &PlanOptions {
                roots: RootPaths {
                    game: Some(game),
                    ..RootPaths::default()
                },
                state_dir: Some(state_dir),
                strict_build_match: true,
                ..PlanOptions::default()
            },
            &sample_doctor(),
        )
        .expect_err("strict compile_plan must fail with E_BUILD_MISMATCH");
        assert_eq!(strict_err.envelope.code, ErrorCode::BuildMismatch);
        assert_eq!(strict_err.exit_code(), 11);
    }

    #[test]
    fn options_persistence_validates_bounds_and_regex_and_roundtrips() {
        let td = tempdir().unwrap();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let recipe_toml = r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "opts-demo"
name = "Options Demo"
version = "1.0.0"
min_players = 2
max_players = 4
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "none"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "480"
umu_store = "steam"
args = ["-mode", "{opt.mode}", "-port", "{opt.port}", "-tag", "{opt.tag}"]
ready_when = "gamescope_ready_fd"
[[options]]
id = "mode"
type = "enum"
default = "mp"
label = "Mode"
choices = ["mp", "zm"]
[[options]]
id = "port"
type = "int"
default = 4980
label = "Base Port"
min = 1024
max = 60000
[[options]]
id = "tag"
type = "string"
default = "lan"
label = "Room Tag"
pattern = "^[a-z0-9_]{1,12}$"
"#;
        let resolved = resolve_recipe_toml(recipe_toml, &MixinRegistry::builtin()).unwrap();
        let mut bad = BTreeMap::new();
        bad.insert("port".into(), "80".into());
        assert!(save_recipe_options(&paths, "opts-demo", &resolved.recipe, &bad).is_err());

        let mut bad_tag = BTreeMap::new();
        bad_tag.insert("tag".into(), "invalid space!".into());
        assert!(save_recipe_options(&paths, "opts-demo", &resolved.recipe, &bad_tag).is_err());

        let mut good = BTreeMap::new();
        good.insert("mode".into(), "zm".into());
        good.insert("port".into(), "5000".into());
        good.insert("tag".into(), "coop_1".into());
        let saved = save_recipe_options(&paths, "opts-demo", &resolved.recipe, &good).unwrap();
        assert_eq!(saved["mode"], "zm");
        assert_eq!(saved["port"], "5000");
        assert_eq!(saved["tag"], "coop_1");

        let reloaded = load_saved_recipe_options(&paths, "opts-demo");
        assert_eq!(reloaded, saved);

        let reset = reset_recipe_options(&paths, "opts-demo", &resolved.recipe).unwrap();
        assert_eq!(reset["mode"], "mp");
        assert_eq!(reset["port"], "4980");
        assert_eq!(reset["tag"], "lan");
    }
}
