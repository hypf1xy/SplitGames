use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const CURRENT_SCHEMA_VER: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Unity,
    Unreal,
    Godot,
    NativeLinux,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BinaryArch {
    X86,
    X64,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BackendSpec {
    SteamLan {
        app_id: Option<u32>,
        force_offline: bool,
    },
    EosLan {
        product_id: Option<String>,
        sandbox_id: Option<String>,
    },
    GalaxyLan {
        product_id: Option<String>,
    },
    DirectLan {
        udp_ports: Vec<u16>,
    },
    PluginRuntime {
        profile: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SaveRule {
    pub relative_path: PathBuf,
    pub scope: SaveScope,
    pub id_remap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SaveScope {
    ProfileIsolated,
    AnchorToMaster,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InputProfile {
    pub supports_gamepad: bool,
    pub supports_kbm: bool,
    pub requires_evdev_gamescope: bool,
}

impl Default for InputProfile {
    fn default() -> Self {
        Self {
            supports_gamepad: true,
            supports_kbm: true,
            requires_evdev_gamescope: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameManifest {
    pub schema_ver: u32,
    pub id: String,
    pub name: String,
    pub executable: PathBuf,
    pub arch: BinaryArch,
    pub engine: EngineKind,
    pub backends: Vec<BackendSpec>,
    pub launch_args: Vec<String>,
    pub env_overrides: BTreeMap<String, String>,
    pub save_rules: Vec<SaveRule>,
    pub input: InputProfile,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetectedSignal {
    pub label: String,
    pub matched_path: PathBuf,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetectedProfile {
    pub draft: GameManifest,
    pub signals: Vec<DetectedSignal>,
    pub warnings: Vec<String>,
}
