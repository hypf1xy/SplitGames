// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded `goblin` PE/ELF import inspection for the P3-01 black-box trace.
//!
//! This only *detects* SDK and anti-cheat markers from import names; it never
//! patches, bypasses, or embeds anything. Anti-cheat detection is a warning
//! signal for the draft, not a handler feature.

use std::path::Path;

use goblin::elf::Elf;
use goblin::pe::PE;

use crate::error::ProbeError;

pub const MAX_INSPECT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryFormat {
    Pe,
    Elf,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineGuess {
    Unity,
    Unreal,
    Godot,
    NativeLinux,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SdkKind {
    Steam,
    Eos,
    Galaxy,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct StaticInspect {
    pub format: BinaryFormat,
    pub is_64: bool,
    pub imports: Vec<String>,
    pub engine_guess: EngineGuess,
    pub sdks: Vec<SdkKind>,
    pub anti_cheat_markers: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn classify_import(name: &str) -> (Option<EngineGuess>, Option<SdkKind>, bool) {
    let lower = name.to_ascii_lowercase();
    let engine = if lower == "unityplayer.dll" {
        Some(EngineGuess::Unity)
    } else {
        None
    };
    let sdk = if matches!(lower.as_str(), "steam_api64.dll" | "steam_api.dll" | "libsteam_api.so") {
        Some(SdkKind::Steam)
    } else if lower.starts_with("eossdk-") {
        Some(SdkKind::Eos)
    } else if matches!(lower.as_str(), "galaxy64.dll" | "galaxy.dll" | "libgalaxy64.so") {
        Some(SdkKind::Galaxy)
    } else {
        None
    };
    let anti_cheat = lower.starts_with("easyanticheat")
        || lower.starts_with("battley")
        || lower.starts_with("beclient")
        || lower.starts_with("nprotect")
        || lower.starts_with("vgk")
        || lower.starts_with("anticheat");
    (engine, sdk, anti_cheat)
}

fn push_unique<T: PartialEq>(vec: &mut Vec<T>, value: T) {
    if !vec.contains(&value) {
        vec.push(value);
    }
}

pub fn inspect_binary_bytes(bytes: &[u8]) -> StaticInspect {
    let mut out = StaticInspect {
        format: BinaryFormat::Unknown,
        is_64: false,
        imports: Vec::new(),
        engine_guess: EngineGuess::Unknown,
        sdks: Vec::new(),
        anti_cheat_markers: Vec::new(),
        warnings: Vec::new(),
    };
    if bytes.starts_with(b"MZ") {
        match PE::parse(bytes) {
            Ok(pe) => {
                out.format = BinaryFormat::Pe;
                out.is_64 = pe.is_64;
                for lib in &pe.libraries {
                    out.imports.push(lib.to_string());
                    let (engine, sdk, ac) = classify_import(lib);
                    if let Some(engine) = engine && out.engine_guess == EngineGuess::Unknown {
                        out.engine_guess = engine;
                    }
                    if let Some(s) = sdk {
                        push_unique(&mut out.sdks, s);
                    }
                    if ac {
                        push_unique(&mut out.anti_cheat_markers, lib.to_string());
                    }
                }
            }
            Err(_) => {
                out.warnings.push("PE header could not be fully parsed (stub/packed?)".to_owned());
            }
        }
    } else if bytes.starts_with(b"\x7fELF") {
        match Elf::parse(bytes) {
            Ok(elf) => {
                out.format = BinaryFormat::Elf;
                out.is_64 = elf.is_64;
                for lib in &elf.libraries {
                    out.imports.push(lib.to_string());
                    let (engine, sdk, ac) = classify_import(lib);
                    if let Some(engine) = engine && out.engine_guess == EngineGuess::Unknown {
                        out.engine_guess = engine;
                    }
                    if let Some(s) = sdk {
                        push_unique(&mut out.sdks, s);
                    }
                    if ac {
                        push_unique(&mut out.anti_cheat_markers, lib.to_string());
                    }
                }
                if out.engine_guess == EngineGuess::Unknown {
                    out.engine_guess = EngineGuess::NativeLinux;
                }
            }
            Err(_) => {
                out.warnings.push("ELF header could not be fully parsed".to_owned());
            }
        }
    }
    out
}

pub fn inspect_binary_file(path: &Path) -> Result<StaticInspect, ProbeError> {
    let meta = std::fs::symlink_metadata(path).map_err(|source| ProbeError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if meta.file_type().is_symlink() {
        return Err(ProbeError::Symlink(path.to_path_buf()));
    }
    if meta.len() > MAX_INSPECT_BYTES {
        return Err(ProbeError::TooLarge {
            path: path.to_path_buf(),
            max: MAX_INSPECT_BYTES,
        });
    }
    let bytes = std::fs::read(path).map_err(|source| ProbeError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(inspect_binary_bytes(&bytes))
}

/// Layout-based engine/SDK evidence from `split-scan` (directory walk).
pub fn scan_layout(game_root: &Path, max_depth: usize) -> Result<split_scan::DetectedProfile, ProbeError> {
    use split_scan::DirectoryScanner;
    split_scan::DefaultScanner.scan(game_root, max_depth)
        .map_err(|e| ProbeError::TraceParse(e.to_string()))
}
