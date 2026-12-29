// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Trust baseline persistence and Trust Card assembly for the GUI (Section 6.3 / P1-11).
//!
//! The first time a recipe is loaded, its [`PermissionSummary`] is persisted as an approved
//! baseline under `plans/<slug>/trust-baseline.json`. Later recipe changes are compared against
//! that baseline: added permissions or a raised capability tier require explicit user approval
//! before the game can launch.

use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use split_handler_spec::{CapabilityTier, PermissionItem, PermissionSummary, ResolvedRecipe};

use crate::handler_plan::{PLANS_DIR_NAME, PlanError};
use crate::paths::SplitPaths;
use crate::sha256::sha256_hex;

pub const TRUST_BASELINE_FILE: &str = "trust-baseline.json";
pub const TRUST_BASELINE_SCHEMA: &str = "splitgames.trust-baseline/v1";

const MAX_BASELINE_BYTES: u64 = 256 * 1024;
const MAX_RECIPE_BYTES: u64 = 4 * 1024 * 1024;

/// Approved permission/tier snapshot for one slug, persisted under `plans/<slug>/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustBaseline {
    pub schema: String,
    pub slug: String,
    pub version: String,
    pub tier: CapabilityTier,
    pub permissions: Vec<PermissionItem>,
    pub approved_at_unix: i64,
}

/// Everything the GUI Trust Card needs for one slug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustCardView {
    pub slug: String,
    pub name: String,
    pub version: String,
    pub tier: CapabilityTier,
    pub permissions: Vec<PermissionItem>,
    /// Approved baseline; `None` only when this is the very first load (baseline was just written).
    pub baseline: Option<TrustBaseline>,
    /// Delta between the baseline and the current recipe; `None` when no baseline exists yet.
    pub diff: Option<split_handler_spec::PermissionDiff>,
    /// True when the diff adds permissions or raises the tier (launch must be blocked).
    pub needs_approval: bool,
    /// SHA-256 of the recipe source file (or built-in TOML), used in the verification QR URI.
    pub source_sha256: Option<String>,
}

/// Returns `paths/split_root/plans/<slug>` after slug validation and symlink rejection.
fn plan_slug_dir(paths: &SplitPaths, slug: &str) -> Result<PathBuf, PlanError> {
    if !crate::validate::valid_slug(slug) {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            "trust_baseline",
            format!("Invalid slug: {slug:?}"),
            None,
        ));
    }
    let dir = paths.split_root().join(PLANS_DIR_NAME).join(slug);
    if let Ok(meta) = fs::symlink_metadata(&dir)
        && meta.file_type().is_symlink()
    {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::CapabilityDenied,
            "trust_baseline",
            format!("Refusing symlink plans directory: {}", dir.display()),
            None,
        ));
    }
    Ok(dir)
}

fn read_capped_regular(path: &Path, max_bytes: u64, stage: &str) -> Result<Vec<u8>, PlanError> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            PlanError::new(
                split_handler_spec::ErrorCode::SchemaInvalid,
                stage,
                format!("Cannot open {}: {e}", path.display()),
                None,
            )
        })?;
    let meta = f.metadata().map_err(|e| {
        PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            stage,
            format!("Cannot stat {}: {e}", path.display()),
            None,
        )
    })?;
    if !meta.is_file() {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            stage,
            format!("Refusing non-regular file: {}", path.display()),
            None,
        ));
    }
    if meta.len() > max_bytes {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            stage,
            format!("File exceeds size limit ({max_bytes} bytes): {}", path.display()),
            None,
        ));
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    f.take(max_bytes + 1).read_to_end(&mut buf).map_err(|e| {
        PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            stage,
            format!("Read failed for {}: {e}", path.display()),
            None,
        )
    })?;
    if buf.len() as u64 > max_bytes {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            stage,
            format!("File exceeds size limit ({max_bytes} bytes): {}", path.display()),
            None,
        ));
    }
    Ok(buf)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Loads the approved baseline for `slug`. `Ok(None)` when no baseline exists yet;
/// `Err` when the file exists but is unreadable, corrupt, or has a foreign schema.
pub fn load_trust_baseline(
    paths: &SplitPaths,
    slug: &str,
) -> Result<Option<TrustBaseline>, PlanError> {
    let dir = plan_slug_dir(paths, slug)?;
    let path = dir.join(TRUST_BASELINE_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = read_capped_regular(&path, MAX_BASELINE_BYTES, "trust_baseline")?;
    let baseline: TrustBaseline = serde_json::from_slice(&bytes).map_err(|e| {
        PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            "trust_baseline",
            format!("Corrupt trust baseline {}: {e}", path.display()),
            None,
        )
    })?;
    if baseline.schema != TRUST_BASELINE_SCHEMA {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            "trust_baseline",
            format!(
                "Unexpected trust baseline schema {:?} (expected {TRUST_BASELINE_SCHEMA:?})",
                baseline.schema
            ),
            None,
        ));
    }
    if baseline.slug != slug {
        return Err(PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            "trust_baseline",
            format!(
                "Trust baseline slug mismatch: file has {:?}, expected {:?}",
                baseline.slug, slug
            ),
            None,
        ));
    }
    Ok(Some(baseline))
}

fn write_trust_baseline(
    paths: &SplitPaths,
    slug: &str,
    baseline: &TrustBaseline,
) -> Result<(), PlanError> {
    let dir = plan_slug_dir(paths, slug)?;
    fs::create_dir_all(&dir).map_err(|e| {
        PlanError::new(
            split_handler_spec::ErrorCode::VfsFailed,
            "trust_baseline",
            e.to_string(),
            None,
        )
    })?;
    let mut bytes = serde_json::to_vec_pretty(baseline).map_err(|e| {
        PlanError::new(
            split_handler_spec::ErrorCode::SchemaInvalid,
            "trust_baseline",
            e.to_string(),
            None,
        )
    })?;
    bytes.push(b'\n');
    crate::sysutil::write_atomic(&dir.join(TRUST_BASELINE_FILE), &bytes, 0o600).map_err(|e| {
        PlanError::new(
            split_handler_spec::ErrorCode::VfsFailed,
            "trust_baseline",
            e.to_string(),
            None,
        )
    })
}

fn source_sha256(slug: &str, source: Option<&Path>) -> Option<String> {
    if let Some(path) = source {
        if let Ok(bytes) = read_capped_regular(path, MAX_RECIPE_BYTES, "trust_source") {
            return Some(sha256_hex(&bytes));
        }
        return None;
    }
    if let Some(builtin) = crate::handler_migrate::builtin_recipe_v2_toml(slug) {
        return Some(sha256_hex(builtin.as_bytes()));
    }
    None
}

/// Builds the Trust Card view for `slug` from an already-resolved recipe.
///
/// On the first load (no baseline on disk) the current permission summary is persisted as the
/// approved baseline and no diff is produced. Afterwards the diff between the baseline and the
/// current recipe drives `needs_approval`.
pub fn build_trust_card(
    paths: &SplitPaths,
    slug: &str,
    source: Option<&Path>,
    resolved: &ResolvedRecipe,
) -> Result<TrustCardView, PlanError> {
    let current = PermissionSummary::from_resolved(resolved);
    let existing = load_trust_baseline(paths, slug)?;

    // Diff against the *existing* approved baseline only; the first load produces no diff.
    let diff = existing.as_ref().map(|b| {
        let before = PermissionSummary {
            tier: b.tier,
            permissions: b.permissions.clone(),
        };
        split_handler_spec::PermissionDiff::compute(&before, &current)
    });
    let needs_approval = diff
        .as_ref()
        .is_some_and(|d| d.requires_confirmation);

    let baseline = match existing {
        Some(b) => Some(b),
        None => {
            let fresh = TrustBaseline {
                schema: TRUST_BASELINE_SCHEMA.to_string(),
                slug: slug.to_string(),
                version: resolved.recipe.meta.version.to_string(),
                tier: current.tier,
                permissions: current.permissions.clone(),
                approved_at_unix: unix_now(),
            };
            write_trust_baseline(paths, slug, &fresh)?;
            Some(fresh)
        }
    };

    Ok(TrustCardView {
        slug: slug.to_string(),
        name: resolved.recipe.meta.name.clone(),
        version: resolved.recipe.meta.version.to_string(),
        tier: current.tier,
        permissions: current.permissions,
        baseline,
        diff,
        needs_approval,
        source_sha256: source_sha256(slug, source),
    })
}

/// Persists a new approved baseline for `slug` from the current resolved recipe
/// (user confirmed the pending permission diff).
pub fn approve_trust_baseline(
    paths: &SplitPaths,
    slug: &str,
    resolved: &ResolvedRecipe,
) -> Result<TrustBaseline, PlanError> {
    let current = PermissionSummary::from_resolved(resolved);
    let baseline = TrustBaseline {
        schema: TRUST_BASELINE_SCHEMA.to_string(),
        slug: slug.to_string(),
        version: resolved.recipe.meta.version.to_string(),
        tier: current.tier,
        permissions: current.permissions,
        approved_at_unix: unix_now(),
    };
    write_trust_baseline(paths, slug, &baseline)?;
    Ok(baseline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use split_handler_spec::MixinRegistry;
    use tempfile::TempDir;

    fn test_paths() -> (TempDir, SplitPaths) {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path().join("root");
        let paths = SplitPaths::from_roots(
            root.clone(),
            root.join("data"),
            root.join("config"),
            root.join("run"),
        );
        (dir, paths)
    }

    fn resolved_for(slug: &str, network: &str, extra: &str) -> ResolvedRecipe {
        let toml = format!(
            r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "{slug}"
name = "Trust Demo"
version = "1.0.0"
min_players = 1
max_players = 2

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "{network}"
{extra}

[launch]
exe = "Game.exe"
umu_gameid = "480"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#
        );
        let reg = MixinRegistry::builtin();
        split_handler_spec::resolve_recipe_toml(&toml, &reg).expect("recipe resolves")
    }

    #[test]
    fn first_load_writes_baseline_without_diff() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("trust-first", "lan", "");
        let view = build_trust_card(&paths, "trust-first", None, &resolved).expect("build");
        assert!(!view.needs_approval);
        assert!(view.baseline.is_some());
        assert!(view.diff.is_none());
        assert_eq!(view.tier, CapabilityTier::Tier0);
        let path = paths
            .split_root()
            .join(PLANS_DIR_NAME)
            .join("trust-first")
            .join(TRUST_BASELINE_FILE);
        assert!(path.is_file());
        let raw = fs::read_to_string(&path).expect("baseline readable");
        let parsed: TrustBaseline = serde_json::from_str(&raw).expect("baseline json");
        assert_eq!(parsed.schema, TRUST_BASELINE_SCHEMA);
        assert_eq!(parsed.slug, "trust-first");
        assert!(parsed.approved_at_unix > 0);
    }

    #[test]
    fn same_recipe_needs_no_approval() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("trust-same", "lan", "");
        build_trust_card(&paths, "trust-same", None, &resolved).expect("first build");
        let view = build_trust_card(&paths, "trust-same", None, &resolved).expect("second build");
        assert!(!view.needs_approval);
        let diff = view.diff.expect("diff present");
        assert!(diff.is_empty());
        assert!(view.baseline.is_some());
    }

    #[test]
    fn added_permissions_and_raised_tier_require_approval() {
        let (_dir, paths) = test_paths();
        let before = resolved_for("trust-diff", "lan", "");
        build_trust_card(&paths, "trust-diff", None, &before).expect("first build");

        // Added port permission.
        let after = resolved_for(
            "trust-diff",
            "lan",
            r#"allowed_ports = [{ proto = "tcp", port = 47584 }]"#,
        );
        let view = build_trust_card(&paths, "trust-diff", None, &after).expect("build");
        assert!(view.needs_approval);
        let diff = view.diff.expect("diff");
        assert!(diff.added.iter().any(|p| p.id == "port:tcp/47584"));
        assert!(!diff.tier_raised);

        // Approve, then verify the diff clears.
        approve_trust_baseline(&paths, "trust-diff", &after).expect("approve");
        let view2 = build_trust_card(&paths, "trust-diff", None, &after).expect("rebuild");
        assert!(!view2.needs_approval);
        assert!(view2.diff.expect("diff2").is_empty());

        // Tier raise alone requires approval.
        let tier_up = resolved_for("trust-diff", "internet", "");
        let view3 = build_trust_card(&paths, "trust-diff", None, &tier_up).expect("build");
        assert!(view3.needs_approval);
        let diff3 = view3.diff.expect("diff3");
        assert!(diff3.tier_raised);
        assert!(diff3.tier_after > diff3.tier_before);
    }

    #[test]
    fn corrupt_baseline_is_rejected_not_silently_rewritten() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("trust-corrupt", "lan", "");
        let dir = paths.split_root().join(PLANS_DIR_NAME).join("trust-corrupt");
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(dir.join(TRUST_BASELINE_FILE), b"{not json").expect("write corrupt");
        assert!(build_trust_card(&paths, "trust-corrupt", None, &resolved).is_err());
        // The corrupt file must still be there (no silent re-baseline).
        assert_eq!(
            fs::read_to_string(dir.join(TRUST_BASELINE_FILE)).expect("read"),
            "{not json"
        );
    }

    #[test]
    fn foreign_schema_baseline_is_rejected() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("trust-schema", "lan", "");
        let dir = paths.split_root().join(PLANS_DIR_NAME).join("trust-schema");
        fs::create_dir_all(&dir).expect("mkdir");
        let foreign = TrustBaseline {
            schema: "splitgames.trust-baseline/v0".to_string(),
            slug: "trust-schema".to_string(),
            version: "0.9.0".to_string(),
            tier: CapabilityTier::Tier0,
            permissions: vec![],
            approved_at_unix: 1,
        };
        fs::write(
            dir.join(TRUST_BASELINE_FILE),
            serde_json::to_vec(&foreign).expect("json"),
        )
        .expect("write");
        assert!(build_trust_card(&paths, "trust-schema", None, &resolved).is_err());
    }

    #[test]
    fn symlinked_plans_dir_is_rejected() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("trust-sym", "lan", "");
        let plans = paths.split_root().join(PLANS_DIR_NAME);
        fs::create_dir_all(&plans).expect("mkdir plans");
        let real = _dir.path().join("real-plans");
        fs::create_dir_all(&real).expect("mkdir real");
        std::os::unix::fs::symlink(&real, plans.join("trust-sym")).expect("symlink");
        assert!(build_trust_card(&paths, "trust-sym", None, &resolved).is_err());
    }

    #[test]
    fn invalid_slug_is_rejected() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("ok-slug", "lan", "");
        assert!(build_trust_card(&paths, "../evil", None, &resolved).is_err());
        assert!(load_trust_baseline(&paths, "").is_err());
    }

    #[test]
    fn source_sha256_hashes_recipe_file_and_builtin_fallback() {
        let (_dir, paths) = test_paths();
        let resolved = resolved_for("trust-sha", "lan", "");
        // No source file and no builtin: sha is None.
        let view = build_trust_card(&paths, "trust-sha", None, &resolved).expect("build");
        assert!(view.source_sha256.is_none());

        // Explicit source file is hashed.
        let src = _dir.path().join("recipe.toml");
        fs::write(&src, b"schema = \"splitgames.recipe/v2\"\n").expect("write src");
        let view2 = build_trust_card(&paths, "trust-sha", Some(&src), &resolved).expect("build2");
        assert_eq!(
            view2.source_sha256.as_deref(),
            Some(sha256_hex(b"schema = \"splitgames.recipe/v2\"\n").as_str())
        );
    }
}
