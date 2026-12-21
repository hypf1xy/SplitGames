//! Static directory scanner enhanced with `goblin` PE/ELF import-table inspection.

use crate::manifest::{
    BackendSpec, BinaryArch, CURRENT_SCHEMA_VER, DetectedProfile, DetectedSignal, EngineKind,
    GameManifest, InputProfile,
};
use crate::traits::{DirectoryScanner, ManifestValidator, ScanError};
use goblin::elf::Elf;
use goblin::pe::PE;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_BINARY_INSPECT_BYTES: u64 = 64 * 1024 * 1024;

const HELPER_EXE_MARKERS: &[&str] = &[
    "unins",
    "crashhandler",
    "crashreport",
    "unitycrashhandler",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dotnet",
    "beservice",
    "easyanticheat_setup",
];

#[derive(Debug, Clone)]
struct ExeCandidate {
    path: PathBuf,
    arch: BinaryArch,
    native_linux: bool,
    score: i32,
}

#[derive(Debug, Default)]
pub struct DefaultScanner;

#[derive(Debug, Default)]
pub struct DefaultValidator;

fn derive_slug(game_root: &Path) -> String {
    let raw = game_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "game".to_owned());
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '_' || lower == '.' {
            slug.push(lower);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.contains("..") {
        slug = slug.replace("..", ".");
    }
    let cleaned = slug.trim_matches(['-', '.']).to_owned();
    if cleaned.is_empty() {
        "game".to_owned()
    } else {
        cleaned
    }
}

fn derive_name(game_root: &Path) -> String {
    game_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Unnamed Game".to_owned())
}

fn push_backend_unique(backends: &mut Vec<BackendSpec>, spec: BackendSpec) {
    if !backends.contains(&spec) {
        backends.push(spec);
    }
}

fn score_exe(path: &Path, depth: usize, parsed_non_lib: bool) -> i32 {
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut score = if parsed_non_lib { 100 } else { 50 };
    if HELPER_EXE_MARKERS.iter().any(|m| lower.contains(m)) {
        score -= 80;
    }
    score - (depth as i32 * 5)
}

fn record_library_signals(
    lib_name: &str,
    binary_path: &Path,
    signals: &mut Vec<DetectedSignal>,
    backends: &mut Vec<BackendSpec>,
    engine: &mut EngineKind,
) {
    let lower = lib_name.to_ascii_lowercase();
    if lower == "unityplayer.dll" {
        if *engine == EngineKind::Unknown {
            *engine = EngineKind::Unity;
        }
        signals.push(DetectedSignal {
            label: format!("PE import: {lib_name}"),
            matched_path: binary_path.to_path_buf(),
            confidence: 0.95,
        });
    } else if matches!(
        lower.as_str(),
        "steam_api64.dll" | "steam_api.dll" | "libsteam_api.so"
    ) {
        signals.push(DetectedSignal {
            label: format!("Binary import: {lib_name} (Steam SDK)"),
            matched_path: binary_path.to_path_buf(),
            confidence: 0.95,
        });
        push_backend_unique(
            backends,
            BackendSpec::SteamLan {
                app_id: None,
                force_offline: true,
            },
        );
    } else if lower.contains("eossdk-") {
        signals.push(DetectedSignal {
            label: format!("Binary import: {lib_name} (EOS SDK)"),
            matched_path: binary_path.to_path_buf(),
            confidence: 0.95,
        });
        push_backend_unique(
            backends,
            BackendSpec::EosLan {
                product_id: None,
                sandbox_id: None,
            },
        );
    } else if matches!(
        lower.as_str(),
        "galaxy64.dll" | "galaxy.dll" | "libgalaxy64.so"
    ) {
        signals.push(DetectedSignal {
            label: format!("Binary import: {lib_name} (Galaxy SDK)"),
            matched_path: binary_path.to_path_buf(),
            confidence: 0.95,
        });
        push_backend_unique(backends, BackendSpec::GalaxyLan { product_id: None });
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_binary_header(
    path: &Path,
    depth: usize,
    is_exe_ext: bool,
    candidates: &mut Vec<ExeCandidate>,
    signals: &mut Vec<DetectedSignal>,
    backends: &mut Vec<BackendSpec>,
    engine: &mut EngineKind,
    warnings: &mut Vec<String>,
) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.len() > MAX_BINARY_INSPECT_BYTES {
        if is_exe_ext {
            candidates.push(ExeCandidate {
                path: path.to_path_buf(),
                arch: BinaryArch::Unknown,
                native_linux: false,
                score: score_exe(path, depth, false),
            });
            warnings.push(format!(
                "Binary import taramasi atlandi (>64 MiB): {}",
                path.display()
            ));
        }
        return;
    }
    let Ok(bytes) = fs::read(path) else {
        return;
    };

    if bytes.starts_with(b"MZ") {
        match PE::parse(&bytes) {
            Ok(pe) => {
                for lib in &pe.libraries {
                    record_library_signals(lib, path, signals, backends, engine);
                }
                if is_exe_ext && !pe.is_lib {
                    candidates.push(ExeCandidate {
                        path: path.to_path_buf(),
                        arch: if pe.is_64 {
                            BinaryArch::X64
                        } else {
                            BinaryArch::X86
                        },
                        native_linux: false,
                        score: score_exe(path, depth, true),
                    });
                }
            }
            Err(_) if is_exe_ext => {
                candidates.push(ExeCandidate {
                    path: path.to_path_buf(),
                    arch: BinaryArch::Unknown,
                    native_linux: false,
                    score: score_exe(path, depth, false),
                });
                warnings.push(format!(
                    "PE basligi tam ayristirilamadi (stub/packed olabilir): {}",
                    path.display()
                ));
            }
            Err(_) => {}
        }
    } else if bytes.starts_with(b"\x7fELF")
        && let Ok(elf) = Elf::parse(&bytes)
    {
        for lib in &elf.libraries {
            record_library_signals(lib, path, signals, backends, engine);
        }
        let lower_name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !elf.is_lib && !lower_name.ends_with(".so") && !lower_name.contains(".so.") {
            candidates.push(ExeCandidate {
                path: path.to_path_buf(),
                arch: if elf.is_64 {
                    BinaryArch::X64
                } else {
                    BinaryArch::X86
                },
                native_linux: true,
                score: score_exe(path, depth, true),
            });
        }
    } else if is_exe_ext {
        candidates.push(ExeCandidate {
            path: path.to_path_buf(),
            arch: BinaryArch::Unknown,
            native_linux: false,
            score: score_exe(path, depth, false),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_game_dir(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    candidates: &mut Vec<ExeCandidate>,
    signals: &mut Vec<DetectedSignal>,
    backends: &mut Vec<BackendSpec>,
    engine: &mut EngineKind,
    warnings: &mut Vec<String>,
) -> Result<(), ScanError> {
    if depth > max_depth {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|ent| ent.path()))
        .collect();
    entries.sort();

    for path in entries {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lower = name.to_ascii_lowercase();

        if ft.is_dir() {
            if lower == "binaries"
                && path
                    .parent()
                    .and_then(|p| p.file_name())
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("engine"))
            {
                if *engine == EngineKind::Unknown {
                    *engine = EngineKind::Unreal;
                }
                signals.push(DetectedSignal {
                    label: "Unreal Engine (Engine/Binaries)".to_owned(),
                    matched_path: path.clone(),
                    confidence: 0.9,
                });
            } else if lower == "managed"
                && path
                    .parent()
                    .and_then(|p| p.file_name())
                    .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().ends_with("_data"))
            {
                if *engine == EngineKind::Unknown {
                    *engine = EngineKind::Unity;
                }
                signals.push(DetectedSignal {
                    label: "Unity Engine (*_Data/Managed)".to_owned(),
                    matched_path: path.clone(),
                    confidence: 0.9,
                });
            }
            if depth < max_depth {
                walk_game_dir(
                    &path,
                    depth + 1,
                    max_depth,
                    candidates,
                    signals,
                    backends,
                    engine,
                    warnings,
                )?;
            }
            continue;
        }

        if !ft.is_file() {
            continue;
        }

        if lower == "unityplayer.dll" {
            if *engine == EngineKind::Unknown {
                *engine = EngineKind::Unity;
            }
            signals.push(DetectedSignal {
                label: "Unity Engine (UnityPlayer.dll)".to_owned(),
                matched_path: path.clone(),
                confidence: 0.95,
            });
        } else if lower.ends_with(".pak") {
            if *engine == EngineKind::Unknown {
                *engine = EngineKind::Unreal;
            }
            signals.push(DetectedSignal {
                label: "Unreal Engine (*.pak)".to_owned(),
                matched_path: path.clone(),
                confidence: 0.7,
            });
        } else if lower.ends_with(".pck") {
            if *engine == EngineKind::Unknown {
                *engine = EngineKind::Godot;
            }
            signals.push(DetectedSignal {
                label: "Godot Engine (*.pck)".to_owned(),
                matched_path: path.clone(),
                confidence: 0.85,
            });
        } else if matches!(
            lower.as_str(),
            "steam_api64.dll" | "steam_api.dll" | "libsteam_api.so"
        ) {
            signals.push(DetectedSignal {
                label: format!("Steam SDK ({name})"),
                matched_path: path.clone(),
                confidence: 0.95,
            });
            push_backend_unique(
                backends,
                BackendSpec::SteamLan {
                    app_id: None,
                    force_offline: true,
                },
            );
        } else if lower.starts_with("eossdk-")
            && (lower.ends_with(".dll") || lower.ends_with(".so"))
        {
            signals.push(DetectedSignal {
                label: format!("EOS SDK ({name})"),
                matched_path: path.clone(),
                confidence: 0.95,
            });
            push_backend_unique(
                backends,
                BackendSpec::EosLan {
                    product_id: None,
                    sandbox_id: None,
                },
            );
        } else if matches!(
            lower.as_str(),
            "galaxy64.dll" | "galaxy.dll" | "libgalaxy64.so"
        ) {
            signals.push(DetectedSignal {
                label: format!("Galaxy SDK ({name})"),
                matched_path: path.clone(),
                confidence: 0.9,
            });
            push_backend_unique(backends, BackendSpec::GalaxyLan { product_id: None });
        }

        let is_exe_ext = lower.ends_with(".exe");
        let is_so = lower.ends_with(".so") || lower.contains(".so.");
        let is_dll = lower.ends_with(".dll");
        let is_x86_64_linux = lower.ends_with(".x86_64") || lower.ends_with(".x86");
        if is_exe_ext || is_x86_64_linux || (!is_dll && !is_so && !lower.contains('.')) {
            inspect_binary_header(
                &path, depth, is_exe_ext, candidates, signals, backends, engine, warnings,
            );
        }
    }
    Ok(())
}

impl DirectoryScanner for DefaultScanner {
    fn scan(&self, game_root: &Path, max_depth: usize) -> Result<DetectedProfile, ScanError> {
        let mut candidates = Vec::new();
        let mut signals = Vec::new();
        let mut backends = Vec::new();
        let mut warnings = Vec::new();
        let mut engine = EngineKind::Unknown;

        walk_game_dir(
            game_root,
            0,
            max_depth,
            &mut candidates,
            &mut signals,
            &mut backends,
            &mut engine,
            &mut warnings,
        )?;

        if candidates.is_empty() {
            return Err(ScanError::ExecutableNotFound);
        }

        candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
        let best = &candidates[0];

        if engine == EngineKind::Unknown && best.native_linux {
            engine = EngineKind::NativeLinux;
        }
        if backends.is_empty() {
            push_backend_unique(
                &mut backends,
                BackendSpec::DirectLan {
                    udp_ports: Vec::new(),
                },
            );
        }

        let draft = GameManifest {
            schema_ver: CURRENT_SCHEMA_VER,
            id: derive_slug(game_root),
            name: derive_name(game_root),
            executable: best.path.clone(),
            arch: best.arch,
            engine,
            backends,
            launch_args: Vec::new(),
            env_overrides: BTreeMap::new(),
            save_rules: Vec::new(),
            input: InputProfile::default(),
            notes: None,
        };

        Ok(DetectedProfile {
            draft,
            signals,
            warnings,
        })
    }
}

impl ManifestValidator for DefaultValidator {
    fn validate(&self, manifest: &GameManifest) -> Result<Vec<String>, ScanError> {
        if manifest.schema_ver != CURRENT_SCHEMA_VER {
            return Err(ScanError::UnsupportedSchema(manifest.schema_ver));
        }
        if manifest.id.is_empty()
            || manifest.id.contains("..")
            || manifest.id.starts_with(['.', '-'])
            || !manifest
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(ScanError::Parse(format!(
                "Gecersiz manifest id: {}",
                manifest.id
            )));
        }
        if manifest.name.trim().is_empty() {
            return Err(ScanError::Parse("Manifest name bos olamaz".to_owned()));
        }

        let mut warnings = Vec::new();
        if !manifest.executable.is_file() {
            warnings.push(format!(
                "Executable dosyasi mevcut degil: {}",
                manifest.executable.display()
            ));
        }
        if manifest.backends.is_empty() {
            warnings.push("En az bir ag/backend ozelligi tanimlanmali.".to_owned());
        }

        let mut seen_ports = HashSet::new();
        for backend in &manifest.backends {
            if let BackendSpec::DirectLan { udp_ports } = backend {
                for &port in udp_ports {
                    if !seen_ports.insert(port) {
                        warnings.push(format!("Tekrarlanan DirectLan UDP portu: {port}"));
                    }
                }
            }
        }
        Ok(warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_dir_returns_executable_not_found() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let res = DefaultScanner.scan(tmp.path(), 4);
        assert!(matches!(res, Err(ScanError::ExecutableNotFound)));
    }

    #[test]
    fn detects_unity_and_steam_from_layout() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("My Coop Game!");
        fs::create_dir_all(root.join("MyGame_Data/Managed")).expect("mkdir");
        fs::write(root.join("MyGame.exe"), b"MZstub").expect("exe");
        fs::write(root.join("UnityPlayer.dll"), b"dll").expect("unity");
        fs::write(root.join("steam_api64.dll"), b"dll").expect("steam");

        let detected = DefaultScanner.scan(&root, 4).expect("scan");
        assert_eq!(detected.draft.id, "my-coop-game");
        assert_eq!(detected.draft.engine, EngineKind::Unity);
        assert!(detected.draft.backends.contains(&BackendSpec::SteamLan {
            app_id: None,
            force_offline: true
        }));
        assert!(detected.signals.len() >= 3);
        let warnings = DefaultValidator
            .validate(&detected.draft)
            .expect("validate");
        assert!(warnings.is_empty());
    }

    #[test]
    fn detects_unreal_and_eos_and_deduplicates_backends() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("Shooter");
        fs::create_dir_all(root.join("Engine/Binaries/Win64")).expect("mkdir");
        fs::create_dir_all(root.join("Game/Content/Paks")).expect("mkdir");
        fs::write(root.join("Shooter.exe"), b"MZstub").expect("exe");
        fs::write(root.join("Game/Content/Paks/pak0.pak"), b"pak").expect("pak");
        fs::write(root.join("EOSSDK-Win64-Shipping.dll"), b"eos").expect("eos1");
        fs::write(
            root.join("Engine/Binaries/Win64/EOSSDK-Win64-Shipping.dll"),
            b"eos",
        )
        .expect("eos2");

        let detected = DefaultScanner.scan(&root, 5).expect("scan");
        assert_eq!(detected.draft.engine, EngineKind::Unreal);
        let eos_count = detected
            .draft
            .backends
            .iter()
            .filter(|b| matches!(b, BackendSpec::EosLan { .. }))
            .count();
        assert_eq!(eos_count, 1);
    }

    #[test]
    fn detects_godot_pck_and_prefers_real_game_over_uninstaller() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("IndieGodot");
        fs::create_dir_all(&root).expect("mkdir");
        fs::write(root.join("unins000.exe"), b"MZstub").expect("unins");
        fs::write(root.join("IndieGodot.exe"), b"MZstub").expect("exe");
        fs::write(root.join("IndieGodot.pck"), b"pck").expect("pck");

        let detected = DefaultScanner.scan(&root, 3).expect("scan");
        assert_eq!(detected.draft.engine, EngineKind::Godot);
        assert_eq!(
            detected
                .draft
                .executable
                .file_name()
                .and_then(|s| s.to_str()),
            Some("IndieGodot.exe")
        );
        assert_eq!(
            detected.draft.backends,
            vec![BackendSpec::DirectLan {
                udp_ports: Vec::new()
            }]
        );
    }

    #[test]
    fn validator_rejects_unsupported_schema_and_flags_duplicate_ports() {
        let mut manifest = GameManifest {
            schema_ver: 99,
            id: "demo".to_owned(),
            name: "Demo".to_owned(),
            executable: PathBuf::from("/nonexistent/demo.exe"),
            arch: BinaryArch::X64,
            engine: EngineKind::Unknown,
            backends: vec![BackendSpec::DirectLan {
                udp_ports: vec![7777, 7777],
            }],
            launch_args: Vec::new(),
            env_overrides: BTreeMap::new(),
            save_rules: Vec::new(),
            input: InputProfile::default(),
            notes: None,
        };
        assert!(matches!(
            DefaultValidator.validate(&manifest),
            Err(ScanError::UnsupportedSchema(99))
        ));

        manifest.schema_ver = CURRENT_SCHEMA_VER;
        let warnings = DefaultValidator.validate(&manifest).expect("validate");
        assert!(warnings.iter().any(|w| w.contains("7777")));
        assert!(warnings.iter().any(|w| w.contains("mevcut degil")));
    }
}
