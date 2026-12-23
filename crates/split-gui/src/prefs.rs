use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyBindings {
    pub launch: String,
    pub stop: String,
    pub swap: String,
    pub refresh: String,
    pub fullscreen: String,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            launch: "Ctrl+L".to_string(),
            stop: "Ctrl+K".to_string(),
            swap: "Ctrl+T".to_string(),
            refresh: "Ctrl+R".to_string(),
            fullscreen: "F11".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadBindings {
    pub confirm: String,
    pub back: String,
    pub layout: String,
    pub swap: String,
    pub prev_page: String,
    pub next_page: String,
    pub players_dec: String,
    pub players_inc: String,
    pub options: String,
    pub fullscreen: String,
}

impl Default for PadBindings {
    fn default() -> Self {
        Self {
            confirm: "A".to_string(),
            back: "B".to_string(),
            layout: "X".to_string(),
            swap: "Y".to_string(),
            prev_page: "LB".to_string(),
            next_page: "RB".to_string(),
            players_dec: "LT".to_string(),
            players_inc: "RT".to_string(),
            options: "Start".to_string(),
            fullscreen: "Select".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiPrefs {
    pub ui_lang: String,
    pub window_mode: String,
    pub normal_width: i32,
    pub normal_height: i32,
    pub wallpaper_mode: String,
    pub key_bindings: KeyBindings,
    pub pad_bindings: PadBindings,
}

impl Default for GuiPrefs {
    fn default() -> Self {
        Self {
            ui_lang: detect_system_lang(),
            window_mode: "normal".to_string(),
            normal_width: 1240,
            normal_height: 780,
            wallpaper_mode: "builtin".to_string(),
            key_bindings: KeyBindings::default(),
            pad_bindings: PadBindings::default(),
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

pub fn normalize_key_sequence(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 48 || trimmed.chars().any(char::is_control) {
        return None;
    }

    // Trailing literal `+` (e.g. "Ctrl++" -> parts ["Ctrl", "", ""])
    let (prefix, trailing_plus) = if trimmed == "+" {
        ("", true)
    } else if let Some(rest) = trimmed.strip_suffix("++") {
        (rest, true)
    } else {
        (trimmed, false)
    };

    let raw_parts: Vec<&str> = if prefix.is_empty() {
        Vec::new()
    } else {
        prefix.split('+').map(str::trim).collect()
    };
    if raw_parts.iter().any(|p| p.is_empty()) {
        return None;
    }

    let (mods_slice, base_key) = if trailing_plus {
        (raw_parts.as_slice(), "+".to_string())
    } else {
        let (last, rest) = raw_parts.split_last()?;
        (rest, canonical_key_token(last)?)
    };

    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_meta = false;
    for m in mods_slice {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => has_ctrl = true,
            "alt" => has_alt = true,
            "shift" => has_shift = true,
            "meta" | "super" => has_meta = true,
            _ => return None,
        }
    }

    let is_fn_key = is_function_key(&base_key);
    if !(has_ctrl || has_alt || has_meta || is_fn_key) {
        return None;
    }

    let mut out = Vec::with_capacity(5);
    if has_ctrl {
        out.push("Ctrl".to_string());
    }
    if has_alt {
        out.push("Alt".to_string());
    }
    if has_shift {
        out.push("Shift".to_string());
    }
    if has_meta {
        out.push("Meta".to_string());
    }
    out.push(base_key);
    Some(out.join("+"))
}

fn is_function_key(token: &str) -> bool {
    if let Some(num) = token.strip_prefix('F')
        && let Ok(n) = num.parse::<u8>()
    {
        return (1..=35).contains(&n);
    }
    false
}

fn canonical_key_token(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if matches!(
        t.to_ascii_lowercase().as_str(),
        "ctrl" | "control" | "alt" | "shift" | "meta" | "super" | "esc" | "escape"
    ) {
        return None;
    }
    if t.chars().count() == 1 {
        let ch = t.chars().next()?;
        if ch.is_ascii_alphanumeric() {
            return Some(ch.to_ascii_uppercase().to_string());
        }
        return Some(ch.to_string());
    }
    if let Some(rest) = t.strip_prefix(['f', 'F'])
        && let Ok(n) = rest.parse::<u8>()
        && (1..=35).contains(&n)
    {
        return Some(format!("F{n}"));
    }
    Some(t.to_string())
}

pub fn normalize_pad_button(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "a" | "south" | "btn_south" => Some("A".to_string()),
        "b" | "east" | "btn_east" => Some("B".to_string()),
        "x" | "north" | "btn_north" => Some("X".to_string()),
        "y" | "west" | "btn_west" => Some("Y".to_string()),
        "lb" | "l1" | "tl" | "btn_tl" => Some("LB".to_string()),
        "rb" | "r1" | "tr" | "btn_tr" => Some("RB".to_string()),
        "lt" | "l2" | "tl2" | "btn_tl2" => Some("LT".to_string()),
        "rt" | "r2" | "tr2" | "btn_tr2" => Some("RT".to_string()),
        "start" | "menu" | "btn_start" => Some("Start".to_string()),
        "select" | "back" | "view" | "btn_select" => Some("Select".to_string()),
        "none" | "off" | "" => Some("None".to_string()),
        _ => None,
    }
}

impl KeyBindings {
    fn slot_mut(&mut self, action: &str) -> Option<&mut String> {
        match action {
            "launch" => Some(&mut self.launch),
            "stop" => Some(&mut self.stop),
            "swap" => Some(&mut self.swap),
            "refresh" => Some(&mut self.refresh),
            "fullscreen" => Some(&mut self.fullscreen),
            _ => None,
        }
    }

    pub fn sanitize(&mut self) {
        let def = Self::default();
        let slots = [
            (&mut self.launch, &def.launch),
            (&mut self.stop, &def.stop),
            (&mut self.swap, &def.swap),
            (&mut self.refresh, &def.refresh),
            (&mut self.fullscreen, &def.fullscreen),
        ];
        for (cur, fb) in slots {
            *cur = normalize_key_sequence(cur).unwrap_or_else(|| fb.clone());
        }
        // Deduplicate hand-edited collisions deterministically
        let mut seen: HashSet<String> = HashSet::new();
        for cur in [
            &mut self.launch,
            &mut self.stop,
            &mut self.swap,
            &mut self.refresh,
            &mut self.fullscreen,
        ] {
            let low = cur.to_ascii_lowercase();
            if !seen.insert(low) {
                for cand in [
                    &def.launch,
                    &def.stop,
                    &def.swap,
                    &def.refresh,
                    &def.fullscreen,
                    "F9".to_string().as_str(),
                    "F10".to_string().as_str(),
                    "F12".to_string().as_str(),
                ] {
                    if seen.insert(cand.to_ascii_lowercase()) {
                        *cur = cand.to_string();
                        break;
                    }
                }
            }
        }
    }

    pub fn set_action(&mut self, action: &str, raw_seq: &str) -> Result<bool, String> {
        let norm = normalize_key_sequence(raw_seq)
            .ok_or_else(|| "Shortcut must use Ctrl/Alt/Meta or F1–F12.".to_string())?;
        if self.slot_mut(action).is_none() {
            return Err("Unknown shortcut action.".to_string());
        }
        let prev = self
            .slot_mut(action)
            .map(|s| s.clone())
            .unwrap_or_default();
        if prev.eq_ignore_ascii_case(&norm) {
            return Ok(false);
        }

        let mut swapped = false;
        for name in ["launch", "stop", "swap", "refresh", "fullscreen"] {
            if name == action {
                continue;
            }
            if let Some(other) = self.slot_mut(name)
                && other.eq_ignore_ascii_case(&norm)
            {
                *other = prev.clone();
                swapped = true;
            }
        }
        if let Some(target) = self.slot_mut(action) {
            *target = norm;
        }
        Ok(swapped)
    }
}

impl PadBindings {
    fn slot_mut(&mut self, action: &str) -> Option<&mut String> {
        match action {
            "confirm" => Some(&mut self.confirm),
            "back" => Some(&mut self.back),
            "layout" => Some(&mut self.layout),
            "swap" => Some(&mut self.swap),
            "prev_page" => Some(&mut self.prev_page),
            "next_page" => Some(&mut self.next_page),
            "players_dec" => Some(&mut self.players_dec),
            "players_inc" => Some(&mut self.players_inc),
            "options" => Some(&mut self.options),
            "fullscreen" => Some(&mut self.fullscreen),
            _ => None,
        }
    }

    pub fn sanitize(&mut self) {
        let def = Self::default();
        for (cur, fb) in [
            (&mut self.confirm, &def.confirm),
            (&mut self.back, &def.back),
            (&mut self.layout, &def.layout),
            (&mut self.swap, &def.swap),
            (&mut self.prev_page, &def.prev_page),
            (&mut self.next_page, &def.next_page),
            (&mut self.players_dec, &def.players_dec),
            (&mut self.players_inc, &def.players_inc),
            (&mut self.options, &def.options),
            (&mut self.fullscreen, &def.fullscreen),
        ] {
            *cur = normalize_pad_button(cur).unwrap_or_else(|| fb.clone());
        }
        let mut seen: HashSet<String> = HashSet::new();
        for cur in [
            &mut self.confirm,
            &mut self.back,
            &mut self.layout,
            &mut self.swap,
            &mut self.prev_page,
            &mut self.next_page,
            &mut self.players_dec,
            &mut self.players_inc,
            &mut self.options,
            &mut self.fullscreen,
        ] {
            if *cur != "None" && !seen.insert(cur.clone()) {
                *cur = "None".to_string();
            }
        }
    }

    pub fn set_action(&mut self, action: &str, raw_btn: &str) -> Result<bool, String> {
        let norm = normalize_pad_button(raw_btn)
            .ok_or_else(|| "Unsupported gamepad button.".to_string())?;
        if self.slot_mut(action).is_none() {
            return Err("Unknown gamepad action.".to_string());
        }
        let prev = self
            .slot_mut(action)
            .map(|s| s.clone())
            .unwrap_or_else(|| "None".to_string());
        if prev == norm {
            return Ok(false);
        }

        let mut swapped = false;
        if norm != "None" {
            for name in [
                "confirm",
                "back",
                "layout",
                "swap",
                "prev_page",
                "next_page",
                "players_dec",
                "players_inc",
                "options",
                "fullscreen",
            ] {
                if name == action {
                    continue;
                }
                if let Some(other) = self.slot_mut(name)
                    && *other == norm
                {
                    *other = prev.clone();
                    swapped = true;
                }
            }
        }
        if let Some(target) = self.slot_mut(action) {
            *target = norm;
        }
        Ok(swapped)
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
        prefs.key_bindings.sanitize();
        prefs.pad_bindings.sanitize();
        (prefs, had_wp_mode)
    }

    pub fn save(&self, gui_config_dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(gui_config_dir)?;
        let mut key_bindings = self.key_bindings.clone();
        key_bindings.sanitize();
        let mut pad_bindings = self.pad_bindings.clone();
        pad_bindings.sanitize();
        let sanitized = Self {
            ui_lang: normalize_lang(&self.ui_lang),
            window_mode: normalize_window_mode(&self.window_mode),
            normal_width: self.normal_width.clamp(760, 7680),
            normal_height: self.normal_height.clamp(520, 4320),
            wallpaper_mode: normalize_wallpaper_mode(&self.wallpaper_mode),
            key_bindings,
            pad_bindings,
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
            key_bindings: KeyBindings {
                stop: "ctrl+p".to_string(),
                ..KeyBindings::default()
            },
            pad_bindings: PadBindings {
                confirm: "x".to_string(),
                layout: "a".to_string(),
                ..PadBindings::default()
            },
        };
        p.save(&dir).unwrap();
        let (loaded, had_wp) = GuiPrefs::load_with_meta(&dir, 1240, 780);
        assert!(had_wp);
        assert_eq!(loaded.ui_lang, "tr");
        assert_eq!(loaded.window_mode, "maximized");
        assert_eq!(loaded.wallpaper_mode, "custom");
        assert_eq!(loaded.normal_width, 760);
        assert_eq!(loaded.normal_height, 4320);
        assert_eq!(loaded.key_bindings.stop, "Ctrl+P");
        assert_eq!(loaded.pad_bindings.confirm, "X");
        assert_eq!(loaded.pad_bindings.layout, "A");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn key_and_pad_bindings_validate_and_swap_on_conflict() {
        assert_eq!(normalize_key_sequence("P"), None);
        assert_eq!(normalize_key_sequence("Shift+K"), None);
        assert_eq!(normalize_key_sequence("Escape"), None);
        assert_eq!(normalize_key_sequence("ctrl+shift+p"), Some("Ctrl+Shift+P".to_string()));
        assert_eq!(normalize_key_sequence("f9"), Some("F9".to_string()));
        assert_eq!(normalize_key_sequence("ctrl++"), Some("Ctrl++".to_string()));

        let mut kb = KeyBindings::default();
        assert!(!kb.set_action("stop", "ctrl+p").unwrap());
        assert_eq!(kb.stop, "Ctrl+P");
        // Assigning existing key swaps seamlessly
        assert!(kb.set_action("stop", "Ctrl+L").unwrap());
        assert_eq!(kb.stop, "Ctrl+L");
        assert_eq!(kb.launch, "Ctrl+P");
        assert!(kb.set_action("stop", "K").is_err());

        let mut pb = PadBindings::default();
        assert!(pb.set_action("confirm", "lb").unwrap());
        assert_eq!(pb.confirm, "LB");
        assert_eq!(pb.prev_page, "A");
        assert!(!pb.set_action("options", "off").unwrap());
        assert_eq!(pb.options, "None");
        assert!(!pb.set_action("fullscreen", "None").unwrap());
        assert_eq!(pb.fullscreen, "None");
    }
}
