//! Safe `mangoapp.conf` writer for MangoHud 0.8.x (`MANGOHUD_CONFIGFILE`).
//!
//! In MangoHud 0.8.0–0.8.4, setting `MANGOHUD_CONFIG=read_cfg,...` triggers duplicate
//! HUD elements when `legacy_layout=false` (upstream issues #1566 and #1816), and any
//! inherited `MANGOHUD_CONFIG` overrides `MANGOHUD_CONFIGFILE`. This module writes a
//! per-slot config file atomically and always lists `MANGOHUD_CONFIG` to be unset.

use crate::atomic::{AtomicError, atomic_write_bytes};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const CONFIG_REL_PATH: &str = ".config/splitgames/mangoapp.conf";
pub const MAX_FPS_LIMIT: u32 = 1000;
pub const MAX_ANISOTROPIC_FILTERING: u8 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MangoHudConfig {
    /// Target FPS cap (`None` or `Some(0)` means unlimited).
    pub fps_limit: Option<u32>,
    /// Optional anisotropic filtering override (`1..=16`; `None` or `Some(0)` omits it).
    pub anisotropic_filtering: Option<u8>,
    /// Hide the overlay by default while keeping FPS limit / AF active.
    pub no_display: bool,
    /// Additional validated config lines (e.g. `"fps_limit_method=late"`).
    pub extra_options: Vec<String>,
}

impl Default for MangoHudConfig {
    fn default() -> Self {
        Self {
            fps_limit: None,
            anisotropic_filtering: None,
            no_display: true,
            extra_options: Vec::new(),
        }
    }
}

impl MangoHudConfig {
    fn effective_fps_limit(&self) -> Option<u32> {
        self.fps_limit.filter(|&fps| fps > 0)
    }

    fn effective_af(&self) -> Option<u8> {
        self.anisotropic_filtering.filter(|&af| af > 0)
    }

    /// Returns `true` when MangoHud needs to be enabled for the slot.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.effective_fps_limit().is_some()
            || self.effective_af().is_some()
            || !self.no_display
            || !self.extra_options.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MangoHudEnv {
    pub config_path: Option<PathBuf>,
    pub set_env: Vec<(&'static str, String)>,
    pub unset_env: Vec<&'static str>,
}

impl MangoHudEnv {
    /// Applies unset/set rules directly to a launch environment map.
    pub fn apply_to_env(&self, env: &mut HashMap<String, String>) {
        for key in &self.unset_env {
            env.remove(*key);
        }
        for (key, val) in &self.set_env {
            env.insert((*key).to_owned(), val.clone());
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MangoHudError {
    #[error("Geçersiz FPS limiti ({0}); izin verilen aralık: 0..={MAX_FPS_LIMIT}")]
    InvalidFpsLimit(u32),
    #[error(
        "Geçersiz anisotropic filtering değeri ({0}); izin verilen aralık: 0..={MAX_ANISOTROPIC_FILTERING}"
    )]
    InvalidAf(u8),
    #[error("Güvensiz veya geçersiz MangoHud ayarı: {0}")]
    UnsafeOption(String),
    #[error(transparent)]
    Atomic(#[from] AtomicError),
}

/// Returns `<base_dir>/.config/splitgames/mangoapp.conf`.
#[must_use]
pub fn config_path(base_dir: &Path) -> PathBuf {
    base_dir.join(CONFIG_REL_PATH)
}

fn validate_option(opt: &str) -> Result<&str, MangoHudError> {
    let trimmed = opt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.contains('\0')
        || trimmed.contains('\r')
        || trimmed.contains('\n')
    {
        return Err(MangoHudError::UnsafeOption(opt.to_owned()));
    }
    let key = trimmed.split_once('=').map_or(trimmed, |(k, _)| k).trim();
    if key.is_empty() || key.eq_ignore_ascii_case("read_cfg") {
        return Err(MangoHudError::UnsafeOption(opt.to_owned()));
    }
    Ok(trimmed)
}

/// Validates and renders the config file body for `MANGOHUD_CONFIGFILE`.
pub fn render_config(cfg: &MangoHudConfig) -> Result<String, MangoHudError> {
    if let Some(fps) = cfg.fps_limit
        && fps > MAX_FPS_LIMIT
    {
        return Err(MangoHudError::InvalidFpsLimit(fps));
    }
    if let Some(af) = cfg.anisotropic_filtering
        && af > MAX_ANISOTROPIC_FILTERING
    {
        return Err(MangoHudError::InvalidAf(af));
    }

    let mut lines = Vec::new();
    if cfg.no_display {
        lines.push("no_display".to_owned());
    }
    if let Some(fps) = cfg.effective_fps_limit() {
        lines.push(format!("fps_limit={fps}"));
    }
    if let Some(af) = cfg.effective_af() {
        lines.push(format!("af={af}"));
    }
    for extra in &cfg.extra_options {
        lines.push(validate_option(extra)?.to_owned());
    }

    if lines.is_empty() {
        Ok(String::new())
    } else {
        let mut out = lines.join("\n");
        out.push('\n');
        Ok(out)
    }
}

/// Writes `<base_dir>/.config/splitgames/mangoapp.conf` atomically (when active) and
/// returns the environment variables to set and unset for the game slot.
pub fn write_config(base_dir: &Path, cfg: &MangoHudConfig) -> Result<MangoHudEnv, MangoHudError> {
    let content = render_config(cfg)?;
    if !cfg.is_active() {
        return Ok(MangoHudEnv {
            config_path: None,
            set_env: Vec::new(),
            unset_env: vec![
                "MANGOHUD",
                "MANGOHUD_CONFIG",
                "MANGOHUD_CONFIGFILE",
                "MANGOHUD_DLSYM",
            ],
        });
    }

    let path = config_path(base_dir);
    atomic_write_bytes(&path, content.as_bytes(), 0o644)?;
    Ok(MangoHudEnv {
        config_path: Some(path.clone()),
        set_env: vec![
            ("MANGOHUD", "1".to_owned()),
            ("MANGOHUD_CONFIGFILE", path.to_string_lossy().into_owned()),
        ],
        unset_env: vec!["MANGOHUD_CONFIG"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn disabled_or_zero_fps_limit_unsets_mangohud_and_skips_file() {
        let tmp = tempfile::tempdir().expect("tempdir");

        for fps in [None, Some(0)] {
            let cfg = MangoHudConfig {
                fps_limit: fps,
                ..MangoHudConfig::default()
            };
            let env_plan = write_config(tmp.path(), &cfg).expect("write");
            assert!(env_plan.config_path.is_none());
            assert!(env_plan.set_env.is_empty());
            assert!(env_plan.unset_env.contains(&"MANGOHUD_CONFIG"));
            assert!(env_plan.unset_env.contains(&"MANGOHUD"));
            assert!(!config_path(tmp.path()).exists());
        }
    }

    #[test]
    fn active_fps_limit_writes_configfile_and_unsets_mangohud_config() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg = MangoHudConfig {
            fps_limit: Some(60),
            anisotropic_filtering: Some(16),
            no_display: true,
            extra_options: vec!["fps_limit_method=late".to_owned()],
        };

        let env_plan = write_config(tmp.path(), &cfg).expect("write");
        let written_path = env_plan.config_path.clone().expect("config path");
        assert_eq!(written_path, config_path(tmp.path()));

        let body = fs::read_to_string(&written_path).expect("read");
        assert_eq!(
            body,
            "no_display\nfps_limit=60\naf=16\nfps_limit_method=late\n"
        );

        let mut env = HashMap::new();
        env.insert(
            "MANGOHUD_CONFIG".to_owned(),
            "read_cfg,fps_limit=30".to_owned(),
        );
        env_plan.apply_to_env(&mut env);
        assert_eq!(env.get("MANGOHUD").map(String::as_str), Some("1"));
        assert_eq!(
            env.get("MANGOHUD_CONFIGFILE").map(String::as_str),
            Some(written_path.to_string_lossy().as_ref())
        );
        assert!(!env.contains_key("MANGOHUD_CONFIG"));
    }

    #[test]
    fn rejects_out_of_range_values_read_cfg_and_newline_injection() {
        let tmp = tempfile::tempdir().expect("tempdir");

        assert!(matches!(
            write_config(
                tmp.path(),
                &MangoHudConfig {
                    fps_limit: Some(1200),
                    ..MangoHudConfig::default()
                }
            ),
            Err(MangoHudError::InvalidFpsLimit(1200))
        ));
        assert!(matches!(
            write_config(
                tmp.path(),
                &MangoHudConfig {
                    anisotropic_filtering: Some(32),
                    ..MangoHudConfig::default()
                }
            ),
            Err(MangoHudError::InvalidAf(32))
        ));
        assert!(matches!(
            write_config(
                tmp.path(),
                &MangoHudConfig {
                    extra_options: vec!["read_cfg".to_owned()],
                    ..MangoHudConfig::default()
                }
            ),
            Err(MangoHudError::UnsafeOption(_))
        ));
        assert!(matches!(
            write_config(
                tmp.path(),
                &MangoHudConfig {
                    extra_options: vec!["fps_limit=60\nfull".to_owned()],
                    ..MangoHudConfig::default()
                }
            ),
            Err(MangoHudError::UnsafeOption(_))
        ));
    }
}
