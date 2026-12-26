use crate::atomic::{AtomicError, atomic_write_json, backup_corrupt_copy};
use crate::paths::SplitPaths;
use crate::validate::valid_slug;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;

pub type PadOrder = Vec<String>;

const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

fn read_capped_regular(path: &std::path::Path, max_bytes: u64) -> Result<Vec<u8>, std::io::Error> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)?;
    let meta = f.metadata()?;
    if !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("normal dosya değil: {}", path.display()),
        ));
    }
    if meta.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("dosya boyut sınırı aşıldı ({} > {max_bytes} bayt)", meta.len()),
        ));
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    f.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("dosya boyut sınırı aşıldı (> {max_bytes} bayt)"),
        ));
    }
    Ok(buf)
}

/// `hidraw`: `true`, `false` veya `"auto"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HidrawMode {
    #[default]
    Auto,
    Bool(bool),
}

impl Serialize for HidrawMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Auto => serializer.serialize_str("auto"),
            Self::Bool(b) => serializer.serialize_bool(*b),
        }
    }
}

impl<'de> Deserialize<'de> for HidrawMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HidrawVisitor;
        impl<'de> Visitor<'de> for HidrawVisitor {
            type Value = HidrawMode;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bool veya \"auto\" dizesi")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(HidrawMode::Bool(v))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v.eq_ignore_ascii_case("auto") {
                    Ok(HidrawMode::Auto)
                } else {
                    Err(E::custom(format!("geçersiz hidraw değeri: {v:?}")))
                }
            }
        }
        deserializer.deserialize_any(HidrawVisitor)
    }
}

/// JSON'da `"true"` gibi dize veya `true` bool gelen alanları kayıpsız saklar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LosslessFlag {
    Str(String),
    Bool(bool),
}

impl LosslessFlag {
    pub fn auto() -> Self {
        Self::Str("auto".to_string())
    }
    pub fn as_str_lossy(&self) -> &str {
        match self {
            Self::Str(s) => s.as_str(),
            Self::Bool(true) => "true",
            Self::Bool(false) => "false",
        }
    }
}

impl Serialize for LosslessFlag {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Str(s) => serializer.serialize_str(s),
            Self::Bool(b) => serializer.serialize_bool(*b),
        }
    }
}

impl<'de> Deserialize<'de> for LosslessFlag {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FlagVisitor;
        impl<'de> Visitor<'de> for FlagVisitor {
            type Value = LosslessFlag;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("dize veya bool")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(LosslessFlag::Bool(v))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(LosslessFlag::Str(v.to_string()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(LosslessFlag::Str(v))
            }
        }
        deserializer.deserialize_any(FlagVisitor)
    }
}

/// `pads`: JSON dizisi veya virgülle ayrılmış dize kabul eder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StringListOrCsv(pub Vec<String>);

impl Serialize for StringListOrCsv {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StringListOrCsv {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ListOrCsvVisitor;
        impl<'de> Visitor<'de> for ListOrCsvVisitor {
            type Value = StringListOrCsv;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("dize dizisi veya virgülle ayrılmış dize")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let items = v
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                Ok(StringListOrCsv(items))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::new();
                while let Some(val) = seq.next_element::<Value>()? {
                    match val {
                        Value::String(s) => {
                            let trimmed = s.trim();
                            if !trimmed.is_empty() {
                                items.push(trimmed.to_string());
                            }
                        }
                        other => items.push(other.to_string()),
                    }
                }
                Ok(StringListOrCsv(items))
            }
        }
        deserializer.deserialize_any(ListOrCsvVisitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutMode {
    #[default]
    Auto,
    #[serde(rename = "3x1")]
    ThreeByOne,
    #[serde(rename = "1x3")]
    OneByThree,
}

/// Anahtar yok (`None`), JSON `null` (`Some(None)`) ve tamsayı (`Some(Some(n))`) ayrımını korur.
mod opt_opt_u64 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        value: &Option<Option<u64>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(Some(n)) => serializer.serialize_some(n),
            Some(None) => serializer.serialize_none(),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Option<u64>>, D::Error> {
        Option::<u64>::deserialize(deserializer).map(Some)
    }
}

/// `~/.local/share/split-screen/games/<slug>.json` kayıpsız şeması.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lutris_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_overlay: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gameroot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proton: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<StringListOrCsv>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidraw: Option<HidrawMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_2p: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single_monitor_split: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_mode: Option<LayoutMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divider_px: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_monitors: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowres_600p: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch_wide: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_16_9: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_w: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_h: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wow64: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sony_xinput: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grab_cursor: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolate_tmp: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolate_dbus: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expose_wayland: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolate_dev: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netns: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vkbasalt: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mangohud_af: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_opt_u64")]
    pub steam_appid: Option<Option<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goldberg_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goldberg_variant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goldberg_win_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goldberg_linux_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eos_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_between_starts: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_runtime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_handler_hooks: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignore_handler: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_ro_binds: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl GameConfig {
    pub fn display_name<'a>(&'a self, slug: &'a str) -> &'a str {
        self.name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(slug)
    }
}

pub fn load_all_games(paths: &SplitPaths) -> Result<Vec<(String, GameConfig)>, LoadError> {
    let dir = paths.games_dir();
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json")
            || !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file())
        {
            continue;
        }
        let Some(slug) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid_slug(slug) {
            continue;
        }
        let raw = read_capped_regular(&path, MAX_CONFIG_BYTES)?;
        let cfg: GameConfig = serde_json::from_slice(&raw)?;
        out.push((slug.to_string(), cfg));
    }
    out.sort_by(|a, b| {
        a.1.display_name(&a.0)
            .to_lowercase()
            .cmp(&b.1.display_name(&b.0).to_lowercase())
    });
    Ok(out)
}

/// Tek bozuk JSON dosyasi tum kutuphaneyi bosaltmadan yukleme yapar.
pub fn load_all_games_with_warnings(paths: &SplitPaths) -> (Vec<(String, GameConfig)>, Vec<String>) {
    let mut out = Vec::new();
    let mut warnings = Vec::new();
    let dir = paths.games_dir();
    if !dir.is_dir() {
        return (out, warnings);
    }
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) => {
            warnings.push(format!("Cannot read {}: {e}", dir.display()));
            return (out, warnings);
        }
    };
    for entry in rd {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                warnings.push(format!("Dir entry error in {}: {e}", dir.display()));
                continue;
            }
        };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json")
            || !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file())
        {
            continue;
        }
        let Some(slug) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid_slug(slug) {
            continue;
        }
        let raw = match read_capped_regular(&path, MAX_CONFIG_BYTES) {
            Ok(r) => r,
            Err(e) => {
                warnings.push(format!("Cannot read {}: {e}", path.display()));
                continue;
            }
        };
        match serde_json::from_slice::<GameConfig>(&raw) {
            Ok(cfg) => out.push((slug.to_string(), cfg)),
            Err(e) => warnings.push(format!("Corrupt game JSON {} skipped: {e}", path.display())),
        }
    }
    out.sort_by(|a, b| {
        a.1.display_name(&a.0)
            .to_lowercase()
            .cmp(&b.1.display_name(&b.0).to_lowercase())
    });
    (out, warnings)
}

pub fn load_pad_order(paths: &SplitPaths) -> Result<PadOrder, LoadError> {
    let fp = paths.pad_order_json();
    match fs::symlink_metadata(&fp) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
        Ok(m) if m.file_type().is_file() => {}
        Ok(_) => return Ok(Vec::new()),
    }
    let raw = read_capped_regular(&fp, MAX_CONFIG_BYTES)?;
    Ok(serde_json::from_slice(&raw)?)
}

/// `core.py::DEFAULT_UI_CFG` — 54 alanın tamamı + bilinmeyen alanları koruyan `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub width: i64,
    pub height: i64,
    pub hide_on_launch: bool,
    pub minimize_on_close: bool,
    pub log_open: bool,
    pub pad_nav: bool,
    pub default_use_gamescope: bool,
    pub prune_backups_keep: i64,
    pub warn_unsaved_nav: bool,
    pub default_profiles: Vec<String>,
    pub default_proton: String,
    pub default_players: i64,
    pub default_vertical_2p: bool,
    pub default_single_monitor_split: bool,
    pub default_force_16_9: bool,
    pub default_render_w: i64,
    pub default_render_h: i64,
    pub default_scaler: String,
    pub default_stretch_wide: bool,
    pub default_lowres_600p: bool,
    pub default_fps_limit: i64,
    pub default_mangohud_af: i64,
    pub default_vkbasalt: LosslessFlag,
    pub default_grab_cursor: bool,
    pub default_pause_between_starts: f64,
    pub default_auto_register: bool,
    pub default_wow64: LosslessFlag,
    pub default_sony_xinput: bool,
    pub default_hidraw: LosslessFlag,
    pub default_goldberg_mode: LosslessFlag,
    pub default_goldberg_variant_win: String,
    pub default_goldberg_variant_linux: String,
    pub default_eos_mode: LosslessFlag,
    pub default_netns_mode: LosslessFlag,
    pub default_isolate_tmp: bool,
    pub default_isolate_dbus: bool,
    pub default_expose_wayland: bool,
    pub default_isolate_dev: bool,
    pub default_no_overlay_mode: LosslessFlag,
    pub default_steam_runtime: LosslessFlag,
    pub ui_theme: String,
    pub recipe_index_url: String,
    pub emergency_shortcut: String,
    pub default_wm_backend: LosslessFlag,
    pub default_border_color: String,
    pub default_galaxy_mode: LosslessFlag,
    pub default_net_backend: LosslessFlag,
    pub default_layout_mode: LosslessFlag,
    pub default_divider_px: i64,
    pub default_hide_panels: bool,
    pub default_cpu_affinity: String,
    pub default_exit_chord: bool,
    pub default_black_backdrop: bool,
    pub default_env: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 820,
            hide_on_launch: true,
            minimize_on_close: true,
            log_open: false,
            pad_nav: false,
            default_use_gamescope: true,
            prune_backups_keep: 2,
            warn_unsaved_nav: true,
            default_profiles: vec![
                "Player1".to_string(),
                "Player2".to_string(),
                "Player3".to_string(),
                "Player4".to_string(),
            ],
            default_proton: "Proton-GE Latest".to_string(),
            default_players: 2,
            default_vertical_2p: true,
            default_single_monitor_split: false,
            default_force_16_9: false,
            default_render_w: 1280,
            default_render_h: 720,
            default_scaler: String::new(),
            default_stretch_wide: false,
            default_lowres_600p: false,
            default_fps_limit: 60,
            default_mangohud_af: 16,
            default_vkbasalt: LosslessFlag::auto(),
            default_grab_cursor: false,
            default_pause_between_starts: 1.0,
            default_auto_register: true,
            default_wow64: LosslessFlag::auto(),
            default_sony_xinput: true,
            default_hidraw: LosslessFlag::auto(),
            default_goldberg_mode: LosslessFlag::auto(),
            default_goldberg_variant_win: "experimental".to_string(),
            default_goldberg_variant_linux: "regular".to_string(),
            default_eos_mode: LosslessFlag::auto(),
            default_netns_mode: LosslessFlag::auto(),
            default_isolate_tmp: false,
            default_isolate_dbus: false,
            default_expose_wayland: false,
            default_isolate_dev: false,
            default_no_overlay_mode: LosslessFlag::auto(),
            default_steam_runtime: LosslessFlag::auto(),
            ui_theme: "midnight".to_string(),
            recipe_index_url: String::new(),
            emergency_shortcut: "Meta+Shift+Escape".to_string(),
            default_wm_backend: LosslessFlag::auto(),
            default_border_color: String::new(),
            default_galaxy_mode: LosslessFlag::auto(),
            default_net_backend: LosslessFlag::auto(),
            default_layout_mode: LosslessFlag::auto(),
            default_divider_px: 0,
            default_hide_panels: false,
            default_cpu_affinity: String::new(),
            default_exit_chord: true,
            default_black_backdrop: false,
            default_env: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl UiConfig {
    pub fn sanitize(&mut self) {
        self.default_proton = self.default_proton.trim().to_string();
        self.width = self.width.clamp(1020, 7680);
        self.height = self.height.clamp(660, 4320);
        self.prune_backups_keep = self.prune_backups_keep.clamp(0, 50);
        self.default_players = self.default_players.clamp(1, 4);
        self.default_render_w = self.default_render_w.clamp(320, 7680);
        self.default_render_h = self.default_render_h.clamp(240, 4320);
        self.default_fps_limit = self.default_fps_limit.clamp(0, 360);
        self.default_mangohud_af = self.default_mangohud_af.clamp(0, 16);
        if !self.default_pause_between_starts.is_finite() {
            self.default_pause_between_starts = 1.0;
        } else {
            self.default_pause_between_starts = self.default_pause_between_starts.clamp(0.0, 15.0);
        }
        self.default_divider_px = self.default_divider_px.clamp(0, 16);
        if self.ui_theme.trim().is_empty() {
            self.ui_theme = "midnight".to_string();
        }
    }

    /// `core.py::load_ui_cfg` gibi bool olmayan sayısal değerleri ve dize sayıları toleranslı okur.
    pub fn from_json_map(mut map: Map<String, Value>) -> Self {
        let mut cfg = Self::default();
        let take_i64 = |m: &mut Map<String, Value>, k: &str, fb: i64| -> i64 {
            m.remove(k).map_or(fb, |v| safe_i64(&v, fb))
        };
        let take_f64 = |m: &mut Map<String, Value>, k: &str, fb: f64| -> f64 {
            m.remove(k).map_or(fb, |v| safe_f64(&v, fb))
        };
        let take_bool = |m: &mut Map<String, Value>, k: &str, fb: bool| -> bool {
            m.remove(k).and_then(|v| v.as_bool()).unwrap_or(fb)
        };
        let take_str = |m: &mut Map<String, Value>, k: &str, fb: String| -> String {
            match m.remove(k) {
                Some(Value::String(s)) => s,
                Some(Value::Null) => String::new(),
                _ => fb,
            }
        };
        let take_flag = |m: &mut Map<String, Value>, k: &str, fb: LosslessFlag| -> LosslessFlag {
            match m.remove(k) {
                Some(Value::String(s)) => LosslessFlag::Str(s),
                Some(Value::Bool(b)) => LosslessFlag::Bool(b),
                _ => fb,
            }
        };

        cfg.width = take_i64(&mut map, "width", cfg.width);
        cfg.height = take_i64(&mut map, "height", cfg.height);
        cfg.hide_on_launch = take_bool(&mut map, "hide_on_launch", cfg.hide_on_launch);
        cfg.minimize_on_close = take_bool(&mut map, "minimize_on_close", cfg.minimize_on_close);
        cfg.log_open = take_bool(&mut map, "log_open", cfg.log_open);
        cfg.pad_nav = take_bool(&mut map, "pad_nav", cfg.pad_nav);
        cfg.default_use_gamescope =
            take_bool(&mut map, "default_use_gamescope", cfg.default_use_gamescope);
        cfg.prune_backups_keep = take_i64(&mut map, "prune_backups_keep", cfg.prune_backups_keep);
        cfg.warn_unsaved_nav = take_bool(&mut map, "warn_unsaved_nav", cfg.warn_unsaved_nav);

        if let Some(Value::Array(arr)) = map.remove("default_profiles") {
            cfg.default_profiles = arr
                .into_iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s),
                    _ => None,
                })
                .collect();
        }
        cfg.default_proton = take_str(&mut map, "default_proton", cfg.default_proton);
        cfg.default_players = take_i64(&mut map, "default_players", cfg.default_players);
        cfg.default_vertical_2p =
            take_bool(&mut map, "default_vertical_2p", cfg.default_vertical_2p);
        cfg.default_single_monitor_split = take_bool(
            &mut map,
            "default_single_monitor_split",
            cfg.default_single_monitor_split,
        );
        cfg.default_force_16_9 =
            take_bool(&mut map, "default_force_16_9", cfg.default_force_16_9);
        cfg.default_render_w = take_i64(&mut map, "default_render_w", cfg.default_render_w);
        cfg.default_render_h = take_i64(&mut map, "default_render_h", cfg.default_render_h);
        cfg.default_scaler = take_str(&mut map, "default_scaler", cfg.default_scaler);
        cfg.default_stretch_wide =
            take_bool(&mut map, "default_stretch_wide", cfg.default_stretch_wide);
        cfg.default_lowres_600p =
            take_bool(&mut map, "default_lowres_600p", cfg.default_lowres_600p);
        cfg.default_fps_limit = take_i64(&mut map, "default_fps_limit", cfg.default_fps_limit);
        cfg.default_mangohud_af =
            take_i64(&mut map, "default_mangohud_af", cfg.default_mangohud_af);
        cfg.default_vkbasalt = take_flag(&mut map, "default_vkbasalt", cfg.default_vkbasalt);
        cfg.default_grab_cursor =
            take_bool(&mut map, "default_grab_cursor", cfg.default_grab_cursor);
        cfg.default_pause_between_starts = take_f64(
            &mut map,
            "default_pause_between_starts",
            cfg.default_pause_between_starts,
        );
        cfg.default_auto_register =
            take_bool(&mut map, "default_auto_register", cfg.default_auto_register);
        cfg.default_wow64 = take_flag(&mut map, "default_wow64", cfg.default_wow64);
        cfg.default_sony_xinput =
            take_bool(&mut map, "default_sony_xinput", cfg.default_sony_xinput);
        cfg.default_hidraw = take_flag(&mut map, "default_hidraw", cfg.default_hidraw);
        cfg.default_goldberg_mode =
            take_flag(&mut map, "default_goldberg_mode", cfg.default_goldberg_mode);
        cfg.default_goldberg_variant_win = take_str(
            &mut map,
            "default_goldberg_variant_win",
            cfg.default_goldberg_variant_win,
        );
        cfg.default_goldberg_variant_linux = take_str(
            &mut map,
            "default_goldberg_variant_linux",
            cfg.default_goldberg_variant_linux,
        );
        cfg.default_eos_mode = take_flag(&mut map, "default_eos_mode", cfg.default_eos_mode);
        cfg.default_netns_mode = take_flag(&mut map, "default_netns_mode", cfg.default_netns_mode);
        cfg.default_isolate_tmp =
            take_bool(&mut map, "default_isolate_tmp", cfg.default_isolate_tmp);
        cfg.default_isolate_dbus =
            take_bool(&mut map, "default_isolate_dbus", cfg.default_isolate_dbus);
        cfg.default_expose_wayland =
            take_bool(&mut map, "default_expose_wayland", cfg.default_expose_wayland);
        cfg.default_isolate_dev =
            take_bool(&mut map, "default_isolate_dev", cfg.default_isolate_dev);
        cfg.default_no_overlay_mode = take_flag(
            &mut map,
            "default_no_overlay_mode",
            cfg.default_no_overlay_mode,
        );
        cfg.default_steam_runtime =
            take_flag(&mut map, "default_steam_runtime", cfg.default_steam_runtime);
        cfg.ui_theme = take_str(&mut map, "ui_theme", cfg.ui_theme);
        cfg.recipe_index_url = take_str(&mut map, "recipe_index_url", cfg.recipe_index_url);
        cfg.emergency_shortcut =
            take_str(&mut map, "emergency_shortcut", cfg.emergency_shortcut);
        cfg.default_wm_backend = take_flag(&mut map, "default_wm_backend", cfg.default_wm_backend);
        cfg.default_border_color =
            take_str(&mut map, "default_border_color", cfg.default_border_color);
        cfg.default_galaxy_mode =
            take_flag(&mut map, "default_galaxy_mode", cfg.default_galaxy_mode);
        cfg.default_net_backend =
            take_flag(&mut map, "default_net_backend", cfg.default_net_backend);
        cfg.default_layout_mode =
            take_flag(&mut map, "default_layout_mode", cfg.default_layout_mode);
        cfg.default_divider_px = take_i64(&mut map, "default_divider_px", cfg.default_divider_px);
        cfg.default_hide_panels =
            take_bool(&mut map, "default_hide_panels", cfg.default_hide_panels);
        cfg.default_cpu_affinity =
            take_str(&mut map, "default_cpu_affinity", cfg.default_cpu_affinity);
        cfg.default_exit_chord =
            take_bool(&mut map, "default_exit_chord", cfg.default_exit_chord);
        cfg.default_black_backdrop =
            take_bool(&mut map, "default_black_backdrop", cfg.default_black_backdrop);

        if let Some(Value::Object(env_obj)) = map.remove("default_env") {
            cfg.default_env = env_obj
                .into_iter()
                .filter_map(|(k, v)| match v {
                    Value::String(s) => Some((k, s)),
                    Value::Bool(b) => Some((k, if b { "1" } else { "0" }.to_string())),
                    Value::Number(n) => Some((k, n.to_string())),
                    _ => None,
                })
                .collect();
        }
        for (k, v) in map {
            cfg.extra.insert(k, v);
        }
        cfg.sanitize();
        cfg
    }

    /// Okuma sırasında dosyayı değiştirmez; bozuksa `(default, Some(uyarı))` döner.
    pub fn load(paths: &SplitPaths) -> (Self, Option<String>) {
        let fp = paths.ui_json();
        match fs::symlink_metadata(&fp) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return (
                    Self::default(),
                    Some(format!("Refusing symlink {}: using defaults.", fp.display())),
                );
            }
            Ok(meta) if meta.file_type().is_file() => {}
            Ok(_) => {
                return (
                    Self::default(),
                    Some(format!("Non-regular {}: using defaults.", fp.display())),
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(exc) => {
                return (
                    Self::default(),
                    Some(format!("Failed to load {}: {exc}", fp.display())),
                );
            }
        }
        let raw = match read_capped_regular(&fp, MAX_CONFIG_BYTES) {
            Ok(b) => b,
            Err(exc) => return (Self::default(), Some(format!("Failed to load {}: {exc}", fp.display()))),
        };
        match serde_json::from_slice::<Value>(&raw) {
            Ok(Value::Object(map)) => (Self::from_json_map(map), None),
            Ok(other) => (
                Self::default(),
                Some(format!("Invalid ui.json root type ({other}); using defaults.")),
            ),
            Err(exc) => (
                Self::default(),
                Some(format!("Failed to load {}: {exc}", fp.display())),
            ),
        }
    }

    /// Önceki yükleme bozuk idiyse üzerine yazmadan `.corrupt.<ts>` kopyası alır.
    pub fn save(&self, paths: &SplitPaths, had_load_err: bool) -> Result<Option<PathBuf>, AtomicError> {
        let fp = paths.ui_json();
        let bak = if had_load_err
            && fs::symlink_metadata(&fp).is_ok_and(|m| m.file_type().is_file())
        {
            backup_corrupt_copy(&fp)?
        } else {
            None
        };
        atomic_write_json(&fp, self, 0o644)?;
        Ok(bak)
    }
}

pub fn safe_i64(value: &Value, fallback: i64) -> i64 {
    match value {
        Value::Bool(_) => fallback,
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
            .unwrap_or(fallback),
        Value::String(s) => s.trim().parse::<i64>().unwrap_or(fallback),
        _ => fallback,
    }
}

pub fn safe_f64(value: &Value, fallback: f64) -> f64 {
    match value {
        Value::Bool(_) => fallback,
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()).unwrap_or(fallback),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .unwrap_or(fallback),
        _ => fallback,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("G/Ç hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON ayrıştırma hatası: {0}")]
    Json(#[from] serde_json::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_UI: &str = r#"{
      "width": 1920,
      "height": 1012,
      "hide_on_launch": false,
      "minimize_on_close": false,
      "log_open": true,
      "pad_nav": false,
      "default_use_gamescope": true,
      "prune_backups_keep": 2,
      "warn_unsaved_nav": true,
      "default_profiles": ["Player1", "Player2", "Player3", "Player4"],
      "default_proton": "Proton-GE Latest",
      "default_players": 2,
      "default_vertical_2p": true,
      "default_single_monitor_split": false,
      "default_force_16_9": false,
      "default_render_w": 1280,
      "default_render_h": 720,
      "default_scaler": "",
      "default_stretch_wide": false,
      "default_lowres_600p": false,
      "default_fps_limit": 60,
      "default_mangohud_af": 16,
      "default_vkbasalt": "true",
      "default_grab_cursor": false,
      "default_pause_between_starts": 1.0,
      "default_auto_register": true,
      "default_wow64": "auto",
      "default_sony_xinput": true,
      "default_hidraw": "auto",
      "default_goldberg_mode": "auto",
      "default_goldberg_variant_win": "experimental",
      "default_goldberg_variant_linux": "regular",
      "default_eos_mode": "auto",
      "default_netns_mode": "auto",
      "default_isolate_tmp": false,
      "default_isolate_dbus": false,
      "default_expose_wayland": false,
      "default_isolate_dev": false,
      "default_no_overlay_mode": "auto",
      "default_steam_runtime": "auto",
      "ui_theme": "midnight",
      "recipe_index_url": "",
      "emergency_shortcut": "Meta+Shift+Escape",
      "default_wm_backend": "auto",
      "default_border_color": "",
      "default_galaxy_mode": "auto",
      "default_net_backend": "auto",
      "default_layout_mode": "auto",
      "default_divider_px": 0,
      "default_hide_panels": false,
      "default_cpu_affinity": "",
      "default_exit_chord": true,
      "default_black_backdrop": false,
      "default_env": { "RADV_TEX_ANISO": "16" }
    }"#;

    const FIXTURE_PAD_ORDER: &str = r#"[
      "|usb-0000:00:14.0-4/input0",
      "|usb-0000:00:14.0-7/input0"
    ]"#;

    const FIXTURES_GAMES: [&str; 4] = [
        r#"{
          "lutris_slug": "", "native": false, "arch": "x86", "no_overlay": false,
          "exe": "plutonium/plutonium-bootstrapper-win32.exe",
          "gameroot": "/home/user/Games/CoD-BO2/Call of Duty Black Ops II",
          "seed_prefix": "", "proton": "Proton-GE Latest", "players": 2,
          "profiles": ["Player1", "Player2", "Player3", "Misafir"],
          "vertical_2p": false, "lowres_600p": true, "stretch_wide": false,
          "wow64": true, "sony_xinput": false, "grab_cursor": false,
          "isolate_tmp": false, "netns": false, "fps_limit": 60, "vkbasalt": true,
          "mangohud_af": 16, "steam_appid": null, "goldberg_mode": "none", "eos_mode": "none",
          "env": { "WINEDLLOVERRIDES": "d3d11=n,b" },
          "isolate_dbus": false, "expose_wayland": false,
          "name": "Call of Duty: Black Ops II (MP)",
          "args": "t6mp \"Z:/home/user/Games/CoD-BO2/Call of Duty Black Ops II\" -lan -name \"{profile}\" +set r_fullscreen 0 +set r_noborder 1 +set r_vsync 0",
          "single_monitor_split": false, "force_16_9": false, "render_w": 1280, "render_h": 720,
          "pause_between_starts": 1.0, "goldberg_variant": "experimental",
          "steam_runtime": "auto", "isolate_dev": false, "allow_handler_hooks": true
        }"#,
        r#"{
          "lutris_slug": "", "native": false, "arch": "x86", "no_overlay": false,
          "exe": "plutonium/plutonium-bootstrapper-win32.exe",
          "gameroot": "/home/user/Games/CoD-BO2/Call of Duty Black Ops II",
          "seed_prefix": "", "proton": "Proton-GE Latest", "players": 2,
          "profiles": ["Player1", "Player2", "Player3", "Misafir"],
          "vertical_2p": false, "lowres_600p": true, "stretch_wide": false,
          "wow64": true, "sony_xinput": false, "grab_cursor": false,
          "isolate_tmp": false, "netns": false, "fps_limit": 60, "vkbasalt": true,
          "mangohud_af": 16, "steam_appid": null, "goldberg_mode": "none", "eos_mode": "none",
          "env": { "WINEDLLOVERRIDES": "d3d11=n,b" },
          "isolate_dbus": false, "expose_wayland": false,
          "name": "Call of Duty: Black Ops II (Zombies)",
          "args": "t6zm \"Z:/home/user/Games/CoD-BO2/Call of Duty Black Ops II\" -lan -name \"{profile}\" +set r_fullscreen 0 +set r_noborder 1 +set r_vsync 0 +set zombies_minplayers {players}",
          "single_monitor_split": false, "force_16_9": false, "render_w": 1280, "render_h": 720,
          "pause_between_starts": 1.0, "goldberg_variant": "experimental",
          "steam_runtime": "auto", "isolate_dev": false, "allow_handler_hooks": true
        }"#,
        r#"{
          "name": "Dead Island 2", "lutris_slug": "dead-island-2",
          "exe": "DeadIsland/Binaries/Win64/DeadIsland-Win64-Shipping.exe",
          "gameroot": "/home/user/Games/DeadIsland2",
          "seed_prefix": "", "proton": "Proton-GE Latest", "players": 2,
          "profiles": ["Player1", "Player2", "Player3", "Misafir"],
          "vertical_2p": false, "lowres_600p": false, "stretch_wide": false,
          "wow64": true, "sony_xinput": true, "grab_cursor": false,
          "isolate_tmp": false, "netns": true, "fps_limit": 45, "steam_appid": 934700,
          "goldberg_mode": "dll", "args": "-windowed -ResX={iw} -ResY={ih}",
          "env": { "RADV_TEX_ANISO": "16", "WINEDLLOVERRIDES": "steam_api64,EOSSDK-Win64-Shipping=n,b" },
          "goldberg_win_dir": "/home/user/İndirilenler/Goldberg/steamclient_experimental",
          "eos_mode": "dll", "native": false, "arch": "x64", "no_overlay": false,
          "isolate_dbus": false, "expose_wayland": false, "vkbasalt": true, "mangohud_af": 16,
          "goldberg_linux_dir": "/home/user/İndirilenler/Goldberg/releaselinux/experimental",
          "goldberg_variant": "experimental", "single_monitor_split": false,
          "force_16_9": false, "render_w": 1280, "render_h": 720,
          "pause_between_starts": 1.0, "steam_runtime": "auto", "isolate_dev": false
        }"#,
        r#"{
          "name": "ElyHorizon", "lutris_slug": "elyhorizon", "native": true,
          "arch": "x64", "no_overlay": true, "exe": "AppRun",
          "gameroot": "/home/user/Games/Elyhorizon", "seed_prefix": "", "proton": "",
          "players": 2, "profiles": ["Player1", "Player2", "Player3", "Misafir"],
          "vertical_2p": false, "lowres_600p": false, "stretch_wide": false,
          "wow64": false, "sony_xinput": false, "grab_cursor": false,
          "isolate_tmp": false, "netns": false, "fps_limit": 60, "vkbasalt": true,
          "mangohud_af": 16, "steam_appid": null, "goldberg_mode": "none", "eos_mode": "none",
          "goldberg_win_dir": "/home/user/İndirilenler/Goldberg/steamclient_experimental",
          "goldberg_linux_dir": "/home/user/İndirilenler/Goldberg/releaselinux/regular",
          "goldberg_variant": "regular", "args": "",
          "env": { "LD_PRELOAD": "/home/user/.local/share/split-screen/lib/mc_lan_reuse.so" },
          "isolate_dbus": false, "expose_wayland": false,
          "host_ro_binds": ["/home/user/.local/share/split-screen/lib"],
          "single_monitor_split": false, "force_16_9": false, "render_w": 1280, "render_h": 720,
          "pause_between_starts": 1.0, "steam_runtime": "auto", "isolate_dev": false
        }"#,
    ];

    #[test]
    fn round_trips_all_four_real_game_configs_losslessly() {
        for raw in FIXTURES_GAMES {
            let orig: Value = serde_json::from_str(raw).expect("orig json");
            let parsed: GameConfig = serde_json::from_str(raw).expect("parse GameConfig");
            assert!(parsed.extra.is_empty(), "beklenmeyen extra anahtar: {:?}", parsed.extra);
            let out: Value = serde_json::to_value(&parsed).expect("serialize");
            assert_eq!(out, orig);
        }
    }

    #[test]
    fn round_trips_real_ui_cfg_and_pad_order_losslessly() {
        let orig: Value = serde_json::from_str(FIXTURE_UI).expect("orig ui");
        let parsed = UiConfig::from_json_map(orig.as_object().cloned().expect("obj"));
        assert!(parsed.extra.is_empty(), "beklenmeyen extra ui anahtarı: {:?}", parsed.extra);
        assert_eq!(parsed.ui_theme, "midnight");
        assert_eq!(parsed.default_vkbasalt, LosslessFlag::Str("true".to_string()));
        let out: Value = serde_json::to_value(&parsed).expect("serialize ui");
        assert_eq!(out, orig);

        let pads: PadOrder = serde_json::from_str(FIXTURE_PAD_ORDER).expect("pads");
        assert_eq!(pads.len(), 2);
        assert_eq!(pads[0], "|usb-0000:00:14.0-4/input0");
    }

    #[test]
    fn bool_is_rejected_by_safe_i64_and_ui_clamps() {
        assert_eq!(safe_i64(&Value::Bool(true), 60), 60);
        assert_eq!(safe_f64(&Value::Bool(false), 1.0), 1.0);
        let raw: Value = serde_json::from_str(
            r#"{"width": 100, "height": 50, "default_players": 9, "default_fps_limit": 999, "default_mangohud_af": -2, "default_pause_between_starts": 99.0, "prune_backups_keep": 88, "future_key": 42}"#,
        )
        .expect("json");
        let cfg = UiConfig::from_json_map(raw.as_object().cloned().expect("obj"));
        assert_eq!((cfg.width, cfg.height), (1020, 660));
        assert_eq!(cfg.default_players, 4);
        assert_eq!(cfg.default_fps_limit, 360);
        assert_eq!(cfg.default_mangohud_af, 0);
        assert_eq!(cfg.default_pause_between_starts, 15.0);
        assert_eq!(cfg.prune_backups_keep, 50);
        assert_eq!(cfg.extra["future_key"], 42);
    }

    #[test]
    fn preserves_hidraw_auto_and_csv_pads_and_extra() {
        let raw = r#"{"hidraw": "auto", "pads": "/dev/input/event0, /dev/input/event2", "future_field": true}"#;
        let cfg: GameConfig = serde_json::from_str(raw).expect("parse");
        assert_eq!(cfg.hidraw, Some(HidrawMode::Auto));
        assert_eq!(
            cfg.pads,
            Some(StringListOrCsv(vec!["/dev/input/event0".into(), "/dev/input/event2".into()]))
        );
        assert_eq!(cfg.extra["future_field"], true);
    }

    #[test]
    fn refuses_symlink_and_oversized_ui_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = SplitPaths::from_roots(dir.path(), dir.path(), dir.path(), dir.path());
        fs::create_dir_all(paths.gui_config_dir()).expect("mkdir");
        let target = dir.path().join("secret.json");
        fs::write(&target, r#"{"width": 1600}"#).expect("write");
        std::os::unix::fs::symlink(&target, paths.ui_json()).expect("symlink");
        let (cfg, warn) = UiConfig::load(&paths);
        assert!(warn.is_some());
        assert_eq!(cfg.width, UiConfig::default().width);

        fs::remove_file(paths.ui_json()).expect("rm");
        let huge = vec![b' '; (MAX_CONFIG_BYTES + 1) as usize];
        fs::write(paths.ui_json(), huge).expect("huge");
        let (_cfg2, warn2) = UiConfig::load(&paths);
        assert!(warn2.is_some());
    }

    #[test]
    fn ui_config_defaults_enable_hide_and_minimize_on_close() {
        let def = UiConfig::default();
        assert!(def.hide_on_launch);
        assert!(def.minimize_on_close);
        let from_empty = UiConfig::from_json_map(serde_json::Map::new());
        assert!(from_empty.hide_on_launch);
        assert!(from_empty.minimize_on_close);
    }
}
