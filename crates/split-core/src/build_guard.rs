// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Update-breakage protection via `match.tested_build_ids` and `match.exe_sha256`.
//!
//! Checks Steam `appmanifest_<appid>.acf` (`buildid`) and the target executable's
//! SHA-256 digest without modifying `$GAMEDIR`. In strict mode, mismatches return
//! `ErrorCode::BuildMismatch` (`exit_code = 11`).

use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};
use split_handler_spec::{ErrorCode, RecipeV2};

use crate::archive::{ensure_no_symlink_components, safe_join, validate_rel_path};
use crate::handler_plan::PlanError;
use crate::sha256::sha256_reader_hex;

const MAX_ACF_BYTES: u64 = 4 * 1024 * 1024;
const MAX_EXE_HASH_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildMatchStatus {
    Matched,
    Unverified,
    Mismatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildMatchReport {
    pub status: BuildMatchStatus,
    pub tested_build_ids: Vec<String>,
    pub expected_exe_sha256: Vec<String>,
    pub detected_build_id: Option<String>,
    pub detected_exe_sha256: Option<String>,
    pub build_id_matched: Option<bool>,
    pub exe_sha256_matched: Option<bool>,
    pub warnings: Vec<String>,
    pub mismatch_reasons: Vec<String>,
}

/// Parses `"buildid" "<value>"` from a Steam `appmanifest_<appid>.acf` file.
#[must_use]
pub fn parse_appmanifest_build_id(acf_text: &str) -> Option<String> {
    static BUILDID_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r#"(?m)"buildid"\s+"([^"]+)""#).expect("valid buildid regex")
    });
    BUILDID_RE
        .captures(acf_text)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Searches upward from `game_dir` (up to 4 ancestors) for `appmanifest_<appid>.acf`,
/// refusing symlinks along the path.
#[must_use]
pub fn find_appmanifest_for_game_dir(game_dir: &Path, steam_appid: u32) -> Option<PathBuf> {
    let fname = format!("appmanifest_{steam_appid}.acf");
    let mut cur = Some(game_dir);
    for _ in 0..4 {
        let dir = cur?;
        for cand in [dir.join(&fname), dir.join("steamapps").join(&fname)] {
            if let Ok(meta) = fs::symlink_metadata(&cand)
                && !meta.file_type().is_symlink()
                && meta.is_file()
            {
                return Some(cand);
            }
        }
        cur = dir.parent();
    }
    None
}

/// Reads `buildid` from `appmanifest_<appid>.acf` associated with `game_dir`.
pub fn detect_steam_build_id(game_dir: &Path, steam_appid: u32) -> Result<Option<String>, String> {
    let Some(acf_path) = find_appmanifest_for_game_dir(game_dir, steam_appid) else {
        return Ok(None);
    };
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(&acf_path)
        .map_err(|e| format!("open {}: {e}", acf_path.display()))?;
    let meta = f
        .metadata()
        .map_err(|e| format!("stat {}: {e}", acf_path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("Refusing non-regular manifest: {}", acf_path.display()));
    }
    if meta.len() > MAX_ACF_BYTES {
        return Err(format!(
            "Manifest exceeds {MAX_ACF_BYTES} byte cap: {}",
            acf_path.display()
        ));
    }
    let mut raw = String::new();
    f.take(MAX_ACF_BYTES.saturating_add(1))
        .read_to_string(&mut raw)
        .map_err(|e| format!("read {}: {e}", acf_path.display()))?;
    if raw.len() as u64 > MAX_ACF_BYTES {
        return Err(format!(
            "Manifest grew beyond {MAX_ACF_BYTES} byte cap: {}",
            acf_path.display()
        ));
    }
    Ok(parse_appmanifest_build_id(&raw))
}

/// Computes lowercase SHA-256 of `<game_dir>/<rel_exe>` safely (`O_NOFOLLOW`, no traversal).
pub fn compute_game_exe_sha256(game_dir: &Path, rel_exe: &str) -> Result<Option<String>, String> {
    let rel = validate_rel_path(rel_exe)?;
    ensure_no_symlink_components(game_dir, &rel)?;
    let full = safe_join(game_dir, rel_exe)?;
    let mut f = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(&full)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("open {}: {e}", full.display())),
    };
    let meta = f
        .metadata()
        .map_err(|e| format!("stat {}: {e}", full.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("Refusing non-regular executable: {}", full.display()));
    }
    if meta.len() > MAX_EXE_HASH_BYTES {
        return Err(format!(
            "Executable exceeds {MAX_EXE_HASH_BYTES} byte hash cap: {}",
            full.display()
        ));
    }
    let digest = sha256_reader_hex(&mut f, MAX_EXE_HASH_BYTES)
        .map_err(|e| format!("hash {}: {e}", full.display()))?;
    Ok(Some(digest))
}

/// Evaluates `match.tested_build_ids` and `match.exe_sha256` against detected or supplied values.
///
/// When `strict == true` and a declared `build_id` or `exe_sha256` mismatches (or the
/// expected executable is missing when `exe_sha256` is pinned), returns `ErrorCode::BuildMismatch` (11).
pub fn evaluate_build_match(
    recipe: &RecipeV2,
    game_dir: Option<&Path>,
    explicit_build_id: Option<&str>,
    explicit_exe_sha256: Option<&str>,
    strict: bool,
) -> Result<BuildMatchReport, PlanError> {
    let tested_build_ids = recipe.match_info.tested_build_ids.clone();
    let expected_exe_sha256: Vec<String> = recipe
        .match_info
        .exe_sha256
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();

    let detected_build_id = if let Some(bid) = explicit_build_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(bid.to_string())
    } else if let (Some(gd), Some(appid)) = (game_dir, recipe.match_info.steam_appid) {
        detect_steam_build_id(gd, appid).map_err(|e| {
            PlanError::new(ErrorCode::BuildMismatch, "check_build_match", e, None)
        })?
    } else {
        None
    };

    let detected_exe_sha256 = if let Some(sha) = explicit_exe_sha256
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(sha.to_ascii_lowercase())
    } else if let Some(gd) = game_dir {
        compute_game_exe_sha256(gd, &recipe.launch.exe).map_err(|e| {
            PlanError::new(ErrorCode::BuildMismatch, "check_build_match", e, None)
        })?
    } else {
        None
    };

    let mut warnings = Vec::new();
    let mut mismatch_reasons = Vec::new();

    let build_id_matched = if tested_build_ids.is_empty() {
        None
    } else if let Some(ref bid) = detected_build_id {
        let ok = tested_build_ids.iter().any(|t| t.trim() == bid);
        if !ok {
            let msg = format!(
                "Detected game build_id {bid:?} is not in match.tested_build_ids ({:?}); game update may require recipe verification.",
                tested_build_ids
            );
            mismatch_reasons.push(msg.clone());
            warnings.push(msg);
        }
        Some(ok)
    } else {
        if game_dir.is_some() && recipe.match_info.steam_appid.is_some() {
            warnings.push(format!(
                "Could not locate Steam appmanifest_{}.acf to verify match.tested_build_ids ({:?}).",
                recipe.match_info.steam_appid.unwrap_or_default(),
                tested_build_ids
            ));
        }
        None
    };

    let exe_sha256_matched = if expected_exe_sha256.is_empty() {
        None
    } else if let Some(ref actual_sha) = detected_exe_sha256 {
        let ok = expected_exe_sha256.iter().any(|s| s == actual_sha);
        if !ok {
            let msg = format!(
                "Executable '{}' SHA-256 ({actual_sha}) does not match match.exe_sha256 ({:?}); binary changed after update.",
                recipe.launch.exe, expected_exe_sha256
            );
            mismatch_reasons.push(msg.clone());
            warnings.push(msg);
        }
        Some(ok)
    } else {
        if game_dir.is_some() {
            let msg = format!(
                "Executable '{}' was not found under game directory while match.exe_sha256 is pinned.",
                recipe.launch.exe
            );
            mismatch_reasons.push(msg.clone());
            warnings.push(msg);
        }
        None
    };

    let status = if !mismatch_reasons.is_empty() {
        BuildMatchStatus::Mismatch
    } else if build_id_matched == Some(true) || exe_sha256_matched == Some(true) {
        BuildMatchStatus::Matched
    } else {
        BuildMatchStatus::Unverified
    };

    if strict && !mismatch_reasons.is_empty() {
        return Err(PlanError::new(
            ErrorCode::BuildMismatch,
            "check_build_match",
            mismatch_reasons.join(" | "),
            Some(
                "Verify the updated game build with `split-recipe check --matrix` or update match.tested_build_ids / match.exe_sha256 in recipe.toml."
                    .to_string(),
            ),
        ));
    }

    Ok(BuildMatchReport {
        status,
        tested_build_ids,
        expected_exe_sha256,
        detected_build_id,
        detected_exe_sha256,
        build_id_matched,
        exe_sha256_matched,
        warnings,
        mismatch_reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256::sha256_hex;
    use split_handler_spec::parse_recipe_toml;
    use tempfile::tempdir;

    fn mk_recipe(match_block: &str) -> RecipeV2 {
        let raw = format!(
            r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "build-guard-demo"
name = "Build Guard Demo"
version = "1.0.0"
min_players = 2
max_players = 4

{match_block}

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"

[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "480"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#
        );
        parse_recipe_toml(&raw).expect("valid recipe")
    }

    #[test]
    fn detects_steam_build_id_and_exe_sha256_and_enforces_strict_mode() {
        let td = tempdir().unwrap();
        let steamapps = td.path().join("steamapps");
        let game_dir = steamapps.join("common/DemoGame");
        fs::create_dir_all(&game_dir).unwrap();
        let exe_bytes = b"MZ-demo-game-binary-v1";
        fs::write(game_dir.join("Game.exe"), exe_bytes).unwrap();
        let exe_hash = sha256_hex(exe_bytes);

        fs::write(
            steamapps.join("appmanifest_480.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"480\"\n\t\"buildid\"\t\t\"16204910\"\n}\n",
        )
        .unwrap();

        let recipe_ok = mk_recipe(&format!(
            "[match]\nsteam_appid = 480\ntested_build_ids = [\"16204910\"]\nexe_sha256 = [\"{exe_hash}\"]"
        ));
        let ok = evaluate_build_match(&recipe_ok, Some(&game_dir), None, None, true).unwrap();
        assert_eq!(ok.status, BuildMatchStatus::Matched);
        assert_eq!(ok.detected_build_id.as_deref(), Some("16204910"));
        assert_eq!(ok.detected_exe_sha256.as_deref(), Some(exe_hash.as_str()));
        assert_eq!(ok.build_id_matched, Some(true));
        assert_eq!(ok.exe_sha256_matched, Some(true));
        assert!(ok.warnings.is_empty());

        // Simulate Steam updating the game to a new untested build and modified exe.
        fs::write(
            steamapps.join("appmanifest_480.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"480\"\n\t\"buildid\"\t\t\"17000000\"\n}\n",
        )
        .unwrap();
        fs::write(game_dir.join("Game.exe"), b"MZ-demo-game-binary-v2").unwrap();

        // Non-strict mode returns warnings without failing.
        let warn_rep =
            evaluate_build_match(&recipe_ok, Some(&game_dir), None, None, false).unwrap();
        assert_eq!(warn_rep.status, BuildMatchStatus::Mismatch);
        assert_eq!(warn_rep.build_id_matched, Some(false));
        assert_eq!(warn_rep.exe_sha256_matched, Some(false));
        assert_eq!(warn_rep.warnings.len(), 2);

        // Strict mode fails closed with E_BUILD_MISMATCH (exit 11).
        let err = evaluate_build_match(&recipe_ok, Some(&game_dir), None, None, true).unwrap_err();
        assert_eq!(err.envelope.code, ErrorCode::BuildMismatch);
        assert_eq!(err.exit_code(), 11);
    }

    #[test]
    fn refuses_symlinked_manifest_and_executable() {
        let td = tempdir().unwrap();
        let steamapps = td.path().join("steamapps");
        let game_dir = steamapps.join("common/DemoGame");
        fs::create_dir_all(&game_dir).unwrap();
        let outside = td.path().join("outside");
        fs::write(&outside, "secret").unwrap();
        std::os::unix::fs::symlink(&outside, game_dir.join("Game.exe")).unwrap();
        std::os::unix::fs::symlink(&outside, steamapps.join("appmanifest_480.acf")).unwrap();

        assert!(detect_steam_build_id(&game_dir, 480).unwrap().is_none());
        assert!(compute_game_exe_sha256(&game_dir, "Game.exe").is_err());
    }
}
