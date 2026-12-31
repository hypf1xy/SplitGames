// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::error::{ErrorCode, SpecError, suggest_closest};
use crate::lock::{RECIPE_LOCK_SCHEMA, RecipeLock};
use crate::plan::{PLAN_LOCK_SCHEMA, PlanLock};
use crate::recipe::{
    FrameGenTool, LobbyJoinMethod, LobbySpec, OptionSpec, OptionType, PerformanceSpec,
    RECIPE_V2_SCHEMA, ReadyExpr, RecipeV2,
};
use crate::types::RunnerKind;

static SLUG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9-]{1,62}$").expect("valid slug regex"));
static EXTENDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z0-9-]+:[a-z0-9-]+@[0-9]+$").expect("valid extends regex")
});
static SHA256_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9a-f]{64}$").expect("valid sha256 regex"));
static OPTION_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,47}$").expect("valid option id regex"));

const STATIC_PLACEHOLDERS: &[&str] = &["tile.w", "tile.h", "seat", "players", "ip"];
const MAX_OPTION_LABEL_CHARS: usize = 48;
const MAX_RECIPE_NAME_CHARS: usize = 120;

/// Extensions forbidden inside `.sgh` packages (Section 6.7).
pub const FORBIDDEN_BINARY_EXTS: &[&str] = &[".dll", ".exe", ".so", ".bat", ".sh", ".ps1"];

/// Parses and validates a `recipe.toml` v2 document (`splitgames.recipe/v2`).
pub fn parse_recipe_toml(input: &str) -> Result<RecipeV2, SpecError> {
    let recipe: RecipeV2 =
        toml::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_recipe(&recipe)?;
    Ok(recipe)
}

/// Parses and validates a `recipe.lock` document (`splitgames.lock/v1`).
pub fn parse_recipe_lock_toml(input: &str) -> Result<RecipeLock, SpecError> {
    let lock: RecipeLock =
        toml::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_recipe_lock(&lock)?;
    Ok(lock)
}

/// Parses and validates a `plan.lock` document (`splitgames.plan/v1`).
pub fn parse_plan_lock_json(input: &str) -> Result<PlanLock, SpecError> {
    let plan: PlanLock =
        serde_json::from_str(input).map_err(|e| SpecError::parse_enriched(&e.to_string()))?;
    validate_plan_lock(&plan)?;
    Ok(plan)
}

pub fn is_valid_mixin_ref(raw: &str) -> bool {
    EXTENDS_RE.is_match(raw)
}

/// Checks whether a filename ends with an extension forbidden inside `.sgh` archives.
pub fn has_forbidden_binary_ext(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    FORBIDDEN_BINARY_EXTS.iter().any(|ext| lower.ends_with(ext))
}

/// Validates a relative path with no traversal, root prefix, backslash, or NUL bytes.
pub fn validate_safe_rel_path(field: &str, raw: &str) -> Result<(), SpecError> {
    if raw.is_empty() {
        return Err(SpecError::schema(format!("{field} must not be empty")));
    }
    if raw.contains('\0') {
        return Err(SpecError::schema(format!("{field} must not contain NUL bytes")));
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.contains('\\') {
        return Err(SpecError::schema(format!(
            "{field} must be a relative POSIX path without backslashes: {raw:?}"
        )));
    }
    if is_windows_drive_path(raw) {
        return Err(SpecError::schema(format!(
            "{field} must not use a Windows drive prefix: {raw:?}"
        )));
    }
    for seg in raw.split('/') {
        if seg == ".." || seg.is_empty() {
            return Err(SpecError::schema(format!(
                "{field} must not contain traversal or empty path segments: {raw:?}"
            )));
        }
    }
    Ok(())
}

fn is_windows_drive_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn validate_sha256_hex(field: &str, digest: &str) -> Result<(), SpecError> {
    if !SHA256_RE.is_match(digest) {
        return Err(SpecError::schema(format!(
            "{field} must be a 64-character lowercase hex SHA-256 digest: {digest:?}"
        )));
    }
    Ok(())
}

fn validate_https_url(field: &str, raw: &str) -> Result<(), SpecError> {
    if raw.chars().any(char::is_whitespace) || raw.contains('\0') {
        return Err(SpecError::schema(format!(
            "{field} must not contain whitespace or NUL bytes: {raw:?}"
        )));
    }
    let Some(rest) = raw.strip_prefix("https://") else {
        return Err(SpecError::schema(format!(
            "{field} must use https:// scheme: {raw:?}"
        )));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(SpecError::schema(format!(
            "{field} must have a valid host without embedded credentials: {raw:?}"
        )));
    }
    Ok(())
}

fn validate_ready_expr(expr: &ReadyExpr) -> Result<(), SpecError> {
    match expr {
        ReadyExpr::GamescopeReadyFd => Ok(()),
        ReadyExpr::AllOf(items) | ReadyExpr::AnyOf(items) => {
            if items.is_empty() {
                return Err(SpecError::schema(
                    "launch.ready_when all_of/any_of must not be empty",
                ));
            }
            for item in items {
                validate_ready_expr(item)?;
            }
            Ok(())
        }
        ReadyExpr::WindowMapped { timeout_ms } => {
            if *timeout_ms == 0 {
                return Err(SpecError::schema(
                    "launch.ready_when.window_mapped.timeout_ms must be > 0",
                ));
            }
            Ok(())
        }
        ReadyExpr::PortListening { port, .. } => {
            if *port == 0 {
                return Err(SpecError::schema(
                    "launch.ready_when.port_listening.port must be 1..=65535",
                ));
            }
            Ok(())
        }
        ReadyExpr::LogMatch { pattern, .. } => {
            if pattern.is_empty() {
                return Err(SpecError::schema(
                    "launch.ready_when.log_match.pattern must not be empty",
                ));
            }
            Ok(())
        }
        ReadyExpr::FileExists { path, .. } => {
            if path.is_empty() {
                return Err(SpecError::schema(
                    "launch.ready_when.file_exists.path must not be empty",
                ));
            }
            Ok(())
        }
    }
}

fn validate_lobby(lobby: &LobbySpec, max_players: u8) -> Result<(), SpecError> {
    if lobby.host_seat == 0 || lobby.host_seat > max_players {
        return Err(SpecError::schema(format!(
            "lifecycle.lobby.host_seat ({}) must be 1..=max_players ({max_players})",
            lobby.host_seat
        )));
    }
    if let Some(join_timeout_ms) = lobby.join_timeout_ms
        && (join_timeout_ms == 0 || join_timeout_ms > 180_000)
    {
        return Err(SpecError::schema(
            "lifecycle.lobby.join_timeout_ms must be 1..=180000",
        ));
    }
    if let Some(expected_peers) = lobby.expected_peers
        && expected_peers > max_players.saturating_sub(1)
    {
        return Err(SpecError::schema(format!(
            "lifecycle.lobby.expected_peers ({expected_peers}) must be <= max_players-1 ({})",
            max_players.saturating_sub(1)
        )));
    }
    if lobby.anti_cheat && lobby.join_method == LobbyJoinMethod::VirtualInputMacro {
        return Err(SpecError::capability_denied(
            "lifecycle.lobby: virtual input macros are forbidden for anti-cheat games",
        ));
    }
    if lobby.enabled {
        let Some(host_ready) = &lobby.host_ready else {
            return Err(SpecError::schema(
                "lifecycle.lobby.host_ready is required when lobby.enabled = true",
            ));
        };
        validate_ready_expr(host_ready)?;
    }
    Ok(())
}

fn validate_template_placeholders(
    arg: &str,
    option_ids: &BTreeSet<&str>,
) -> Result<(), SpecError> {
    let mut candidates: Vec<String> = STATIC_PLACEHOLDERS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for id in option_ids {
        candidates.push(format!("opt.{id}"));
    }
    let candidate_refs: Vec<&str> = candidates.iter().map(String::as_str).collect();

    let mut rest = arg;
    while let Some(open) = rest.find('{') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            return Err(SpecError::template(
                format!("unclosed '{{' in launch arg {arg:?}"),
                None,
            ));
        };
        let key = &after_open[..close];
        if key.is_empty() || key.contains('{') || key.chars().any(char::is_whitespace) {
            return Err(SpecError::template(
                format!("invalid placeholder '{{{key}}}' in launch arg {arg:?}"),
                None,
            ));
        }
        let valid_static = STATIC_PLACEHOLDERS.contains(&key);
        let valid_opt = key
            .strip_prefix("opt.")
            .is_some_and(|id| option_ids.contains(id));
        if !valid_static && !valid_opt {
            let suggestion =
                suggest_closest(key, candidate_refs.iter().copied()).map(|s| format!("{{{s}}}"));
            let msg = match &suggestion {
                Some(hint) => {
                    format!("unknown template variable '{{{key}}}' in {arg:?} (did you mean {hint}?)")
                }
                None => format!("unknown template variable '{{{key}}}' in {arg:?}"),
            };
            return Err(SpecError::template(msg, suggestion));
        }
        rest = &after_open[close + 1..];
    }
    Ok(())
}

/// Validates a parsed `RecipeV2` against Section 6.1 invariants.
pub fn validate_recipe(recipe: &RecipeV2) -> Result<(), SpecError> {
    if recipe.schema != RECIPE_V2_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported recipe schema {:?}, expected {RECIPE_V2_SCHEMA:?}",
                recipe.schema
            ),
            format!("set schema = {RECIPE_V2_SCHEMA:?}"),
        ));
    }
    for mixin in &recipe.extends {
        if !EXTENDS_RE.is_match(mixin) {
            return Err(SpecError::schema(format!(
                "invalid extends entry {mixin:?}; expected <ns>:<id>@<major>"
            )));
        }
    }
    if !SLUG_RE.is_match(&recipe.meta.slug) {
        return Err(SpecError::schema(format!(
            "meta.slug {:?} must match ^[a-z0-9][a-z0-9-]{{1,62}}$",
            recipe.meta.slug
        )));
    }
    let name_len = recipe.meta.name.trim().chars().count();
    if name_len == 0 || name_len > MAX_RECIPE_NAME_CHARS {
        return Err(SpecError::schema(format!(
            "meta.name length must be 1..={MAX_RECIPE_NAME_CHARS} characters"
        )));
    }
    if recipe.meta.min_players < 1
        || recipe.meta.max_players > 16
        || recipe.meta.min_players > recipe.meta.max_players
    {
        return Err(SpecError::schema(format!(
            "invalid player range min={} max={} (expected 1 <= min <= max <= 16)",
            recipe.meta.min_players, recipe.meta.max_players
        )));
    }
    for digest in &recipe.match_info.exe_sha256 {
        validate_sha256_hex("match.exe_sha256", digest)?;
    }
    if let Some(lan) = &recipe.needs.lan_discovery {
        for &port in &lan.ports {
            if port == 0 {
                return Err(SpecError::schema(
                    "needs.lan_discovery.ports entries must be 1..=65535",
                ));
            }
        }
    }
    for rule in &recipe.capabilities.allowed_ports {
        if rule.port == 0 {
            return Err(SpecError::schema(
                "capabilities.allowed_ports port must be 1..=65535",
            ));
        }
    }
    validate_safe_rel_path("launch.exe", &recipe.launch.exe)?;
    if recipe.launch.runner == RunnerKind::Umu {
        let gid = recipe.launch.umu_gameid.as_deref().unwrap_or("").trim();
        let store = recipe.launch.umu_store.as_deref().unwrap_or("").trim();
        if gid.is_empty() || gid.eq_ignore_ascii_case("umu-default") {
            return Err(SpecError::schema(
                "launch.umu_gameid is required for runner='umu' and must not be 'umu-default'",
            ));
        }
        if store.is_empty() || store.eq_ignore_ascii_case("none") {
            return Err(SpecError::schema(
                "launch.umu_store is required for runner='umu' and must not be 'none'",
            ));
        }
    }
    validate_ready_expr(&recipe.launch.ready_when)?;
    if let Some(lobby) = &recipe.lifecycle.lobby {
        validate_lobby(lobby, recipe.meta.max_players)?;
    }
    validate_performance(&recipe.performance)?;

    let mut option_ids = BTreeSet::new();
    for opt in &recipe.options {
        if !OPTION_ID_RE.is_match(&opt.id) {
            return Err(SpecError::schema(format!(
                "options[].id {:?} must match ^[a-z][a-z0-9_]{{0,47}}$",
                opt.id
            )));
        }
        if !option_ids.insert(opt.id.as_str()) {
            return Err(SpecError::schema(format!(
                "duplicate options[].id {:?}",
                opt.id
            )));
        }
        let label_len = opt.label.trim().chars().count();
        if label_len == 0 || label_len > MAX_OPTION_LABEL_CHARS {
            return Err(SpecError::schema(format!(
                "options[{id}].label length must be 1..={MAX_OPTION_LABEL_CHARS} characters",
                id = opt.id
            )));
        }
        match opt.option_type {
            OptionType::Bool => {
                if !opt.default.is_boolean() {
                    return Err(SpecError::schema(format!(
                        "options[{id}].default must be a bool",
                        id = opt.id
                    )));
                }
            }
            OptionType::Enum => {
                let Some(val) = opt.default.as_str() else {
                    return Err(SpecError::schema(format!(
                        "options[{id}].default must be a string for type='enum'",
                        id = opt.id
                    )));
                };
                if opt.choices.is_empty() || !opt.choices.iter().any(|c| c == val) {
                    return Err(SpecError::schema(format!(
                        "options[{id}].default {val:?} must appear in choices",
                        id = opt.id
                    )));
                }
            }
            OptionType::Int => {
                let Some(val) = opt.default.as_i64() else {
                    return Err(SpecError::schema(format!(
                        "options[{id}].default must be an integer for type='int'",
                        id = opt.id
                    )));
                };
                if let (Some(lo), Some(hi)) = (opt.min, opt.max)
                    && lo > hi
                {
                    return Err(SpecError::schema(format!(
                        "options[{id}] min ({lo}) must be <= max ({hi})",
                        id = opt.id
                    )));
                }
                if opt.min.is_some_and(|lo| val < lo) || opt.max.is_some_and(|hi| val > hi) {
                    return Err(SpecError::schema(format!(
                        "options[{id}].default ({val}) is out of bounds",
                        id = opt.id
                    )));
                }
            }
            OptionType::String => {
                let Some(val) = opt.default.as_str() else {
                    return Err(SpecError::schema(format!(
                        "options[{id}].default must be a string for type='string'",
                        id = opt.id
                    )));
                };
                if let Some(pat) = &opt.pattern {
                    let re = Regex::new(pat).map_err(|e| {
                        SpecError::schema(format!(
                            "options[{id}].pattern invalid regex {pat:?}: {e}",
                            id = opt.id
                        ))
                    })?;
                    if !re.is_match(val) {
                        return Err(SpecError::schema(format!(
                            "options[{id}].default {val:?} does not match pattern {pat:?}",
                            id = opt.id
                        )));
                    }
                }
            }
        }
    }

    for arg in &recipe.launch.args {
        validate_template_placeholders(arg, &option_ids)?;
    }

    for cfg in &recipe.config {
        validate_safe_rel_path("config[].file", &cfg.file)?;
        if matches!(cfg.format, crate::recipe::ConfigFormat::Json) {
            for k in cfg.set.keys() {
                if k.starts_with('/') {
                    validate_rfc6901_pointer("config[].set key", k)?;
                }
            }
            for op in &cfg.ops {
                if op.path.starts_with('/') {
                    validate_rfc6901_pointer("config[].ops[].path", &op.path)?;
                }
            }
        }
    }

    for patch in &recipe.patches {
        validate_safe_rel_path("patches[].file", &patch.file)?;
        if patch.expected_matches == 0 {
            return Err(SpecError::schema(
                "patches[].expected_matches must be >= 1",
            ));
        }
        validate_aob_pattern_syntax(&patch.pattern)?;
        validate_concrete_hex_bytes("patches[].replace_bytes", &patch.replace_bytes)?;
        if let Some(sha) = &patch.target_sha256 {
            validate_sha256_hex("patches[].target_sha256", sha)?;
        }
    }

    // Sanity check for nested JSON nulls/values inside optional patch entries.
    for cfg in &recipe.config {
        for op in &cfg.ops {
            if !op.remove && matches!(op.value, None | Some(Value::Null)) {
                return Err(SpecError::schema(format!(
                    "config[].ops entry {:?} must set a value or remove=true",
                    op.path
                )));
            }
        }
    }

    for probe in &recipe.verify {
        for &port in probe
            .expected_ports_udp
            .iter()
            .chain(probe.expected_ports_tcp.iter())
        {
            if port == 0 {
                return Err(SpecError::schema(
                    "verify[].expected_ports_udp/tcp entries must be 1..=65535",
                ));
            }
        }
        if let Some(var) = probe.min_nonzero_frame_variance
            && (!var.is_finite() || var < 0.0)
        {
            return Err(SpecError::schema(
                "verify[].min_nonzero_frame_variance must be a finite number >= 0.0",
            ));
        }
    }

    Ok(())
}

/// Validates `performance` (P3-05): cgroups v2 weight ranges (1..=10000),
/// gamescope `--sharpness` 0..=20, `-m` scale >0 and <=4, `--prefer-vk-device`
/// PCI-id shape, and fail-closed frame-generation attestation (tool requires
/// `allow_frame_gen` + user attestation + exact pinned version).
pub fn validate_performance(perf: &PerformanceSpec) -> Result<(), SpecError> {
    for (field, weight) in [
        ("performance.cgroups_weight", perf.cgroups_weight),
        ("performance.cgroups_cpu_weight", perf.cgroups_cpu_weight),
        ("performance.cgroups_io_weight", perf.cgroups_io_weight),
    ] {
        if let Some(w) = weight
            && !(1..=10000).contains(&w)
        {
            return Err(SpecError::schema(format!(
                "{field} ({w}) must be in cgroups v2 weight range 1..=10000"
            )));
        }
    }
    if let Some(s) = perf.sharpness
        && (!s.is_finite() || !(0.0..=20.0).contains(&s))
    {
        return Err(SpecError::schema(
            "performance.sharpness must be a finite number in 0..=20 (gamescope --sharpness)",
        ));
    }
    if let Some(scale) = perf.render_scale_default
        && (!scale.is_finite() || !(0.0..=4.0).contains(&scale) || scale <= 0.0)
    {
        return Err(SpecError::schema(
            "performance.render_scale_default must be a finite number in (0, 4] (gamescope -m)",
        ));
    }
    if let Some(dev) = &perf.prefer_vk_device {
        let parts: Vec<&str> = dev.split(':').collect();
        let ok = parts.len() == 2
            && parts.iter().all(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_hexdigit()));
        if !ok {
            return Err(SpecError::schema(format!(
                "performance.prefer_vk_device {dev:?} must be a PCI id like 1002:7300"
            )));
        }
    }
    if perf.frame_gen_tool != FrameGenTool::None {
        if !perf.allow_frame_gen {
            return Err(SpecError::schema(
                "performance.frame_gen_tool requires performance.allow_frame_gen = true",
            ));
        }
        if !perf.frame_gen_user_attested {
            return Err(SpecError::schema(
                "performance.frame_gen_tool requires performance.frame_gen_user_attested = true (user-installed, never distributed)",
            ));
        }
        let pinned = perf.frame_gen_tool.pinned_version().unwrap();
        if perf.frame_gen_version.as_deref() != Some(pinned) {
            return Err(SpecError::schema(format!(
                "performance.frame_gen_version must be exactly {pinned:?} for {:?}",
                perf.frame_gen_tool
            )));
        }
    }
    Ok(())
}

/// Validates a parsed `RecipeLock` against Section 6.7 invariants.
pub fn validate_recipe_lock(lock: &RecipeLock) -> Result<(), SpecError> {
    if lock.schema != RECIPE_LOCK_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported lock schema {:?}, expected {RECIPE_LOCK_SCHEMA:?}",
                lock.schema
            ),
            format!("set schema = {RECIPE_LOCK_SCHEMA:?}"),
        ));
    }
    let mut ids = BTreeSet::new();
    for art in &lock.artifacts {
        if art.id.trim().is_empty() {
            return Err(SpecError::schema("artifacts[].id must not be empty"));
        }
        if !ids.insert(art.id.as_str()) {
            return Err(SpecError::schema(format!(
                "duplicate artifacts[].id {:?}",
                art.id
            )));
        }
        validate_https_url("artifacts[].url", &art.url)?;
        validate_sha256_hex("artifacts[].sha256", &art.sha256)?;
        if art.size_bytes == 0 {
            return Err(SpecError::schema(format!(
                "artifacts[{id}].size_bytes must be > 0",
                id = art.id
            )));
        }
        if art.license.trim().is_empty() {
            return Err(SpecError::schema(format!(
                "artifacts[{id}].license must not be empty",
                id = art.id
            )));
        }
        for rel in &art.extract_only {
            validate_safe_rel_path("artifacts[].extract_only", rel)?;
        }
    }
    Ok(())
}

/// Validates a parsed `PlanLock` against Section 6.2 invariants.
pub fn validate_plan_lock(plan: &PlanLock) -> Result<(), SpecError> {
    if plan.schema != PLAN_LOCK_SCHEMA {
        return Err(SpecError::schema_with_suggestion(
            format!(
                "unsupported plan schema {:?}, expected {PLAN_LOCK_SCHEMA:?}",
                plan.schema
            ),
            format!("set schema = {PLAN_LOCK_SCHEMA:?}"),
        ));
    }
    if !SLUG_RE.is_match(&plan.recipe_slug) {
        return Err(SpecError::schema(format!(
            "plan.recipe_slug {:?} must match ^[a-z0-9][a-z0-9-]{{1,62}}$",
            plan.recipe_slug
        )));
    }
    if let Some(sha) = &plan.recipe_sha256 {
        validate_sha256_hex("plan.recipe_sha256", sha)?;
    }
    if plan.players < 1 || plan.players > 16 {
        return Err(SpecError::schema(format!(
            "plan.players ({}) must be in 1..=16",
            plan.players
        )));
    }
    if !plan.seats.is_empty() {
        if plan.seats.len() != usize::from(plan.players) {
            return Err(SpecError::schema(format!(
                "plan.seats length ({}) does not match players ({})",
                plan.seats.len(),
                plan.players
            )));
        }
        for (expected, seat) in plan.seats.iter().enumerate() {
            if usize::from(seat.seat) != expected {
                return Err(SpecError::schema(format!(
                    "plan.seats[{expected}].seat must equal {expected}, got {}",
                    seat.seat
                )));
            }
        }
    }
    for diff in &plan.config_diffs {
        validate_safe_rel_path("plan.config_diffs[].file", &diff.file)?;
    }
    for patch in &plan.patches {
        validate_safe_rel_path("plan.patches[].file", &patch.file)?;
        if patch.expected_matches == 0 {
            return Err(SpecError::schema(
                "plan.patches[].expected_matches must be >= 1",
            ));
        }
        validate_aob_pattern_syntax(&patch.pattern)?;
        validate_concrete_hex_bytes("plan.patches[].replace_bytes", &patch.replace_bytes)?;
        if let Some(sha) = &patch.target_sha256 {
            validate_sha256_hex("plan.patches[].target_sha256", sha)?;
        }
    }
    Ok(())
}

fn validate_rfc6901_pointer(field: &str, ptr: &str) -> Result<(), SpecError> {
    if ptr.is_empty() {
        return Ok(());
    }
    if !ptr.starts_with('/') {
        return Err(SpecError::schema(format!(
            "{field} RFC 6901 JSON Pointer must start with '/': {ptr:?}"
        )));
    }
    let bytes = ptr.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'~' {
            match bytes.get(i + 1) {
                Some(b'0' | b'1') => i += 2,
                _ => {
                    return Err(SpecError::schema(format!(
                        "{field} has invalid RFC 6901 escape sequence in {ptr:?}"
                    )));
                }
            }
        } else {
            i += 1;
        }
    }
    Ok(())
}

fn validate_aob_pattern_syntax(pattern: &str) -> Result<(), SpecError> {
    let tokens: Vec<&str> = pattern.split_whitespace().collect();
    if tokens.is_empty() {
        return Err(SpecError::Validation {
            code: ErrorCode::AobMismatch,
            message: "patches[].pattern must not be empty".to_string(),
            suggestion: Some("provide space-separated hex bytes with optional ?? wildcards".to_string()),
        });
    }
    let mut has_concrete = false;
    for tok in tokens {
        if tok == "?" || tok == "??" || tok == "**" || tok == "*" {
            continue;
        }
        if tok.len() != 2 {
            return Err(SpecError::Validation {
                code: ErrorCode::AobMismatch,
                message: format!("invalid AOB pattern token {tok:?} (expected 2 hex digits or wildcard)"),
                suggestion: None,
            });
        }
        let b = tok.as_bytes();
        let hi_wild = b[0] == b'?';
        let lo_wild = b[1] == b'?';
        let hi_ok = hi_wild || b[0].is_ascii_hexdigit();
        let lo_ok = lo_wild || b[1].is_ascii_hexdigit();
        if !hi_ok || !lo_ok {
            return Err(SpecError::Validation {
                code: ErrorCode::AobMismatch,
                message: format!("invalid AOB pattern token {tok:?}"),
                suggestion: None,
            });
        }
        if !hi_wild || !lo_wild {
            has_concrete = true;
        }
    }
    if !has_concrete {
        return Err(SpecError::Validation {
            code: ErrorCode::AobMismatch,
            message: "patches[].pattern must contain at least one non-wildcard byte or nibble".to_string(),
            suggestion: None,
        });
    }
    Ok(())
}

fn validate_concrete_hex_bytes(field: &str, raw: &str) -> Result<(), SpecError> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() || !compact.len().is_multiple_of(2) {
        return Err(SpecError::Validation {
            code: ErrorCode::AobMismatch,
            message: format!("{field} must contain a non-empty even number of hex digits"),
            suggestion: None,
        });
    }
    if !compact.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(SpecError::Validation {
            code: ErrorCode::AobMismatch,
            message: format!("{field} contains non-hex characters"),
            suggestion: None,
        });
    }
    Ok(())
}

/// Converts an `OptionSpec` default `Value` to its canonical string form.
pub fn option_default_string(opt: &OptionSpec) -> String {
    match &opt.default {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// Validates a single user-supplied `[[options]]` value against its `OptionSpec`.
pub fn validate_option_value(spec: &OptionSpec, raw: &str) -> Result<String, SpecError> {
    if raw.contains('\0') {
        return Err(SpecError::schema(format!(
            "Option '{}' must not contain NUL bytes",
            spec.id
        )));
    }
    match spec.option_type {
        OptionType::Bool => match raw {
            "true" | "false" => Ok(raw.to_string()),
            _ => Err(SpecError::schema_with_suggestion(
                format!("Option '{}' expects bool (true|false), got {raw:?}", spec.id),
                "use 'true' or 'false'",
            )),
        },
        OptionType::Int => {
            let val = raw.trim().parse::<i64>().map_err(|_| {
                SpecError::schema(format!(
                    "Option '{}' expects integer, got {raw:?}",
                    spec.id
                ))
            })?;
            if let Some(lo) = spec.min
                && val < lo
            {
                return Err(SpecError::schema_with_suggestion(
                    format!("Option '{}' value {val} is below minimum {lo}", spec.id),
                    format!("choose an integer >= {lo}"),
                ));
            }
            if let Some(hi) = spec.max
                && val > hi
            {
                return Err(SpecError::schema_with_suggestion(
                    format!("Option '{}' value {val} exceeds maximum {hi}", spec.id),
                    format!("choose an integer <= {hi}"),
                ));
            }
            Ok(val.to_string())
        }
        OptionType::Enum => {
            if !spec.choices.is_empty() && !spec.choices.iter().any(|c| c == raw) {
                let sug = suggest_closest(raw, spec.choices.iter().map(String::as_str))
                    .map(|s| format!("did you mean `{s}`?"))
                    .unwrap_or_else(|| format!("valid choices: {}", spec.choices.join(", ")));
                return Err(SpecError::schema_with_suggestion(
                    format!(
                        "Option '{}' must be one of {:?}, got {raw:?}",
                        spec.id, spec.choices
                    ),
                    sug,
                ));
            }
            Ok(raw.to_string())
        }
        OptionType::String => {
            if let Some(pat) = &spec.pattern {
                let re = Regex::new(pat).map_err(|e| {
                    SpecError::schema(format!(
                        "options[{}].pattern invalid regex {pat:?}: {e}",
                        spec.id
                    ))
                })?;
                if !re.is_match(raw) {
                    return Err(SpecError::schema_with_suggestion(
                        format!(
                            "Option '{}' value {raw:?} does not match pattern {pat:?}",
                            spec.id
                        ),
                        format!("provide a value matching {pat}"),
                    ));
                }
            }
            Ok(raw.to_string())
        }
    }
}

/// Resolves all `[[options]]` values from defaults + validated `--opt` overrides.
pub fn resolve_recipe_options(
    recipe: &RecipeV2,
    overrides: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, SpecError> {
    let mut out = BTreeMap::new();
    for opt in &recipe.options {
        out.insert(opt.id.clone(), option_default_string(opt));
    }
    for (k, v) in overrides {
        let Some(spec) = recipe.options.iter().find(|o| &o.id == k) else {
            let cands: Vec<&str> = recipe.options.iter().map(|o| o.id.as_str()).collect();
            let sug = suggest_closest(k, cands).map(|s| format!("did you mean `{s}`?"));
            return Err(SpecError::template(format!("Unknown option '{k}'"), sug));
        };
        let normalized = validate_option_value(spec, v)?;
        out.insert(k.clone(), normalized);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validate_option_value_enforces_types_bounds_choices_and_regex() {
        let b = OptionSpec {
            id: "lowres".into(),
            option_type: OptionType::Bool,
            default: json!(false),
            label: "Lowres".into(),
            choices: Vec::new(),
            min: None,
            max: None,
            pattern: None,
        };
        assert_eq!(validate_option_value(&b, "true").unwrap(), "true");
        assert!(validate_option_value(&b, "yes").is_err());

        let i = OptionSpec {
            id: "port_base".into(),
            option_type: OptionType::Int,
            default: json!(4980),
            label: "Port Base".into(),
            choices: Vec::new(),
            min: Some(1024),
            max: Some(60000),
            pattern: None,
        };
        assert_eq!(validate_option_value(&i, "4990").unwrap(), "4990");
        assert!(validate_option_value(&i, "80").is_err());
        assert!(validate_option_value(&i, "70000").is_err());

        let e = OptionSpec {
            id: "mode".into(),
            option_type: OptionType::Enum,
            default: json!("mp"),
            label: "Mode".into(),
            choices: vec!["mp".into(), "zm".into()],
            min: None,
            max: None,
            pattern: None,
        };
        assert_eq!(validate_option_value(&e, "zm").unwrap(), "zm");
        assert!(validate_option_value(&e, "sp").is_err());

        let s = OptionSpec {
            id: "tag".into(),
            option_type: OptionType::String,
            default: json!("lan1"),
            label: "Tag".into(),
            choices: Vec::new(),
            min: None,
            max: None,
            pattern: Some("^[a-z0-9_]{1,12}$".into()),
        };
        assert_eq!(validate_option_value(&s, "room_2").unwrap(), "room_2");
        assert!(validate_option_value(&s, "BAD SPACE!").is_err());
    }

    #[test]
    fn validate_performance_rejects_bad_weights_sharpness_pci_and_unattested_frame_gen() {
        fn perf(cpu: Option<u32>, sharpness: Option<f32>, device: Option<&str>) -> PerformanceSpec {
            PerformanceSpec {
                cgroups_cpu_weight: cpu,
                sharpness,
                prefer_vk_device: device.map(str::to_string),
                ..Default::default()
            }
        }
        assert!(validate_performance(&perf(Some(0), None, None)).is_err());
        assert!(validate_performance(&perf(Some(10001), None, None)).is_err());
        assert!(validate_performance(&perf(Some(100), Some(21.0), None)).is_err());
        assert!(validate_performance(&perf(Some(100), Some(10.0), Some("1002"))).is_err());
        assert!(validate_performance(&perf(Some(100), Some(10.0), Some("1002:7300"))).is_ok());
        let fg = PerformanceSpec {
            allow_frame_gen: true,
            frame_gen_tool: FrameGenTool::LsfgVk,
            frame_gen_user_attested: true,
            frame_gen_version: Some("2.0.0".to_string()),
            ..Default::default()
        };
        assert!(validate_performance(&fg).is_err(), "wrong pinned version must fail");
        let fg_ok = PerformanceSpec {
            frame_gen_version: Some("2.1.0".to_string()),
            ..fg
        };
        assert!(validate_performance(&fg_ok).is_ok());
        let fg_mako = PerformanceSpec {
            frame_gen_tool: FrameGenTool::Mako,
            ..fg_ok
        };
        assert!(validate_performance(&fg_mako).is_err(), "MAKO requires 5.9.0");
        let fg_mako_ok = PerformanceSpec {
            frame_gen_version: Some("5.9.0".to_string()),
            ..fg_mako
        };
        assert!(validate_performance(&fg_mako_ok).is_ok());
        let fg_unattested = PerformanceSpec {
            frame_gen_user_attested: false,
            ..fg_mako_ok
        };
        assert!(validate_performance(&fg_unattested).is_err());
    }
}
