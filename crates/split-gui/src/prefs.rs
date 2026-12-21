use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiPrefs {
    pub ui_lang: String,
    pub window_mode: String,
    pub normal_width: i32,
    pub normal_height: i32,
    pub wallpaper_mode: String,
}

impl Default for GuiPrefs {
    fn default() -> Self {
        Self {
            ui_lang: detect_system_lang(),
            window_mode: "normal".to_string(),
            normal_width: 1240,
            normal_height: 780,
            wallpaper_mode: "builtin".to_string(),
        }
    }
}

pub fn detect_system_lang() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            let low = v.trim().to_ascii_lowercase();
            if !low.is_empty() && low != "c" && low != "posix" {
                return if low.starts_with("tr") { "tr" } else { "en" }.to_string();
            }
        }
    }
    "en".to_string()
}

pub fn normalize_lang(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("tr") {
        "tr".to_string()
    } else {
        "en".to_string()
    }
}

pub fn normalize_window_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "maximized" => "maximized".to_string(),
        "fullscreen" => "fullscreen".to_string(),
        _ => "normal".to_string(),
    }
}

pub fn normalize_wallpaper_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "custom" => "custom".to_string(),
        "none" => "none".to_string(),
        _ => "builtin".to_string(),
    }
}

impl GuiPrefs {
    pub fn file_path(gui_config_dir: &Path) -> PathBuf {
        gui_config_dir.join("gui-prefs.json")
    }

    pub fn load_with_meta(gui_config_dir: &Path, fallback_w: i32, fallback_h: i32) -> (Self, bool) {
        let path = Self::file_path(gui_config_dir);
        let raw = fs::read_to_string(&path).ok();
        let had_wp_mode = raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .is_some_and(|v| v.get("wallpaper_mode").is_some());

        let mut prefs = raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<Self>(s).ok())
            .unwrap_or_else(|| Self {
                normal_width: fallback_w,
                normal_height: fallback_h,
                ..Self::default()
            });
        prefs.ui_lang = normalize_lang(&prefs.ui_lang);
        prefs.window_mode = normalize_window_mode(&prefs.window_mode);
        prefs.wallpaper_mode = normalize_wallpaper_mode(&prefs.wallpaper_mode);
        prefs.normal_width = prefs.normal_width.clamp(760, 7680);
        prefs.normal_height = prefs.normal_height.clamp(520, 4320);
        (prefs, had_wp_mode)
    }

    pub fn save(&self, gui_config_dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(gui_config_dir)?;
        let sanitized = Self {
            ui_lang: normalize_lang(&self.ui_lang),
            window_mode: normalize_window_mode(&self.window_mode),
            normal_width: self.normal_width.clamp(760, 7680),
            normal_height: self.normal_height.clamp(520, 4320),
            wallpaper_mode: normalize_wallpaper_mode(&self.wallpaper_mode),
        };
        let mut payload = serde_json::to_string_pretty(&sanitized)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        payload.push('\n');

        let dst = Self::file_path(gui_config_dir);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = gui_config_dir.join(format!(".gui-prefs.{}.{}.tmp", std::process::id(), nanos));

        let res = (|| -> std::io::Result<()> {
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(payload.as_bytes())?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &dst)?;
            Ok(())
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizers_and_roundtrip() {
        assert_eq!(normalize_lang("TR"), "tr");
        assert_eq!(normalize_lang("de"), "en");
        assert_eq!(normalize_window_mode("MAXIMIZED"), "maximized");
        assert_eq!(normalize_window_mode("fullscreen"), "fullscreen");
        assert_eq!(normalize_window_mode("weird"), "normal");
        assert_eq!(normalize_wallpaper_mode("CUSTOM"), "custom");
        assert_eq!(normalize_wallpaper_mode("none"), "none");
        assert_eq!(normalize_wallpaper_mode("invalid"), "builtin");

        let dir = std::env::temp_dir().join(format!("split-gui-prefs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = GuiPrefs {
            ui_lang: "tr".to_string(),
            window_mode: "maximized".to_string(),
            normal_width: 300,
            normal_height: 9999,
            wallpaper_mode: "custom".to_string(),
        };
        p.save(&dir).unwrap();
        let (loaded, had_wp) = GuiPrefs::load_with_meta(&dir, 1240, 780);
        assert!(had_wp);
        assert_eq!(loaded.ui_lang, "tr");
        assert_eq!(loaded.window_mode, "maximized");
        assert_eq!(loaded.wallpaper_mode, "custom");
        assert_eq!(loaded.normal_width, 760);
        assert_eq!(loaded.normal_height, 4320);
        let _ = fs::remove_dir_all(&dir);
    }
}
