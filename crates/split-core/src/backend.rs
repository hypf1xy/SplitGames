// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared backend trait contracts for compositor placement, input isolation, and audio routing.
//!
//! Aligns with Handler Rework Section 6.5 so handlers never depend directly on compositor IPC
//! commands, raw `/dev/input`/`/dev/hidraw` paths, or PipeWire/PulseAudio node names.

use serde::{Deserialize, Serialize};
use split_handler_spec::{AudioProfile, CliErrorEnvelope, ErrorCode};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Axis-aligned rectangle in logical screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl TileRect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn validate(&self) -> Result<(), BackendError> {
        if self.width == 0 || self.height == 0 {
            return Err(BackendError::InvalidInput(format!(
                "TileRect dimensions must be non-zero (got {}x{})",
                self.width, self.height
            )));
        }
        Ok(())
    }
}

/// Device descriptor pairing Linux `evdev` and `hidraw` nodes belonging to one physical controller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceId {
    pub label: Option<String>,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub uniq: Option<String>,
    pub evdev_nodes: Vec<PathBuf>,
    pub hidraw_nodes: Vec<PathBuf>,
}

impl DeviceId {
    #[must_use]
    pub fn from_nodes(evdev_nodes: Vec<PathBuf>, hidraw_nodes: Vec<PathBuf>) -> Self {
        Self {
            label: None,
            vendor_id: None,
            product_id: None,
            uniq: None,
            evdev_nodes,
            hidraw_nodes,
        }
    }

    #[must_use]
    pub fn with_metadata(
        mut self,
        label: impl Into<String>,
        vendor_id: u16,
        product_id: u16,
        uniq: Option<String>,
    ) -> Self {
        self.label = Some(label.into());
        self.vendor_id = Some(vendor_id);
        self.product_id = Some(product_id);
        self.uniq = uniq;
        self
    }

    /// Returns `true` when VID matches Sony Interactive Entertainment (`0x054c`, DS4/DualSense).
    #[must_use]
    pub const fn is_sony_hid(&self) -> bool {
        matches!(self.vendor_id, Some(0x054c))
    }
}

/// Mount/masking directives returned by [`InputBackend::isolate_seat`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountRules {
    pub bwrap_args: Vec<String>,
    pub allowed_evdev: Vec<PathBuf>,
    pub allowed_hidraw: Vec<PathBuf>,
    pub masked_hidraw: Vec<PathBuf>,
    pub mask_uinput: bool,
}

/// Audio routing policy matching Handler Rework Section 6.5.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioPolicy {
    #[default]
    TvBalanced,
    PrimarySeatMusicOnly,
    PerSeatHeadset,
    PrimaryOnly,
}

impl AudioPolicy {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TvBalanced => "tv_balanced",
            Self::PrimarySeatMusicOnly => "p1_music_only",
            Self::PerSeatHeadset => "per_seat_headset",
            Self::PrimaryOnly => "p1_only",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, BackendError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tv_balanced" => Ok(Self::TvBalanced),
            "p1_music_only" | "primary_seat_music_only" => Ok(Self::PrimarySeatMusicOnly),
            "per_seat_headset" => Ok(Self::PerSeatHeadset),
            "p1_only" | "primary_only" => Ok(Self::PrimaryOnly),
            other => Err(BackendError::InvalidInput(format!(
                "Unknown audio policy: {other:?}"
            ))),
        }
    }
}

impl From<AudioProfile> for AudioPolicy {
    fn from(profile: AudioProfile) -> Self {
        match profile {
            AudioProfile::TvBalanced => Self::TvBalanced,
            AudioProfile::P1MusicOnly => Self::PrimarySeatMusicOnly,
            AudioProfile::PerSeatHeadset => Self::PerSeatHeadset,
            AudioProfile::P1Only => Self::PrimaryOnly,
        }
    }
}

impl From<AudioPolicy> for AudioProfile {
    fn from(policy: AudioPolicy) -> Self {
        match policy {
            AudioPolicy::TvBalanced => Self::TvBalanced,
            AudioPolicy::PrimarySeatMusicOnly => Self::P1MusicOnly,
            AudioPolicy::PerSeatHeadset => Self::PerSeatHeadset,
            AudioPolicy::PrimaryOnly => Self::P1Only,
        }
    }
}

/// Environment and socket rules returned by [`AudioBackend::configure_seat`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatAudioEnv {
    pub seat: u8,
    pub policy: AudioPolicy,
    pub sink_name: Option<String>,
    pub native_pipewire: bool,
    pub mic_isolated: bool,
    pub allowed_runtime_sockets: Vec<PathBuf>,
    pub masked_runtime_sockets: Vec<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
    pub warnings: Vec<String>,
}

/// Typed errors returned by compositor, input, and audio backends.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BackendError {
    #[error("backend '{backend}' does not support '{feature}'")]
    Unsupported {
        backend: &'static str,
        feature: String,
    },
    #[error("invalid backend input: {0}")]
    InvalidInput(String),
    #[error("device validation error: {0}")]
    DeviceValidation(String),
    #[error("security policy rejected operation: {0}")]
    SecurityPolicy(String),
    #[error("backend '{backend}' command failed: {message}")]
    CommandFailed {
        backend: &'static str,
        message: String,
    },
    #[error("backend I/O error: {0}")]
    Io(String),
}

impl BackendError {
    #[must_use]
    pub fn unsupported(backend: &'static str, feature: impl Into<String>) -> Self {
        Self::Unsupported {
            backend,
            feature: feature.into(),
        }
    }

    #[must_use]
    pub const fn error_code(&self) -> ErrorCode {
        match self {
            Self::Unsupported { .. } => ErrorCode::DependencyMissing,
            Self::InvalidInput(_) | Self::DeviceValidation(_) => ErrorCode::SchemaInvalid,
            Self::SecurityPolicy(_) => ErrorCode::CapabilityDenied,
            Self::CommandFailed { .. } | Self::Io(_) => ErrorCode::ProbeFailed,
        }
    }

    #[must_use]
    pub fn to_cli_error_envelope(&self, stage: impl Into<String>) -> CliErrorEnvelope {
        let code = self.error_code();
        CliErrorEnvelope {
            schema: CliErrorEnvelope::SCHEMA.to_string(),
            code,
            exit_code: code.exit_code(),
            stage: stage.into(),
            message: self.to_string(),
            suggestion: None,
        }
    }
}

/// Validates a seat identifier in the supported range `1..=16`.
pub fn validate_seat_id(seat: u8) -> Result<(), BackendError> {
    if !(1..=16).contains(&seat) {
        return Err(BackendError::InvalidInput(format!(
            "seat must be in 1..=16 (got {seat})"
        )));
    }
    Ok(())
}

/// Compositor placement contract (Section 6.5).
pub trait CompositorBackend: Send + Sync {
    fn name(&self) -> &'static str; // kwin | hyprland | niri | gamescope-headless | xx-zones
    fn supports_dynamic_reflow(&self) -> bool;
    fn place_seat(
        &self,
        seat: u8,
        window_id: &str,
        rect: TileRect,
        borderless: bool,
    ) -> Result<(), BackendError>;
    fn release_seat(&self, seat: u8) -> Result<(), BackendError>;
}

/// Input device isolation contract (Section 6.5).
pub trait InputBackend: Send + Sync {
    /// Koltuğa atanmamış tüm evdev ve hidraw düğümlerini gizler (DualShock/DualSense çakışmasını keser).
    fn isolate_seat(
        &self,
        seat: u8,
        assigned_devices: &[DeviceId],
    ) -> Result<MountRules, BackendError>;
    fn release_seat(&self, seat: u8) -> Result<(), BackendError>;
}

/// Per-seat PipeWire audio routing contract (Section 6.5).
pub trait AudioBackend: Send + Sync {
    fn configure_seat(
        &self,
        seat: u8,
        policy: AudioPolicy,
        sink_target: Option<&str>,
    ) -> Result<SeatAudioEnv, BackendError>;
    fn release_seat(&self, seat: u8) -> Result<(), BackendError>;
}

/// Staging/experimental Wayland protocols tracked for SplitGames (`wayland-protocols 1.48/1.49`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WaylandProtocol {
    XdgSessionManagementV1,
    XxZonesV1,
    ExtTransientSeatV1,
}

impl WaylandProtocol {
    #[must_use]
    pub const fn protocol_name(self) -> &'static str {
        match self {
            Self::XdgSessionManagementV1 => "xdg-session-management-v1",
            Self::XxZonesV1 => "xx-zones-v1",
            Self::ExtTransientSeatV1 => "ext-transient-seat-v1",
        }
    }

    #[must_use]
    pub const fn global_prefix(self) -> &'static str {
        match self {
            Self::XdgSessionManagementV1 => "xdg_session_manager_v1",
            Self::XxZonesV1 => "xx_zone_manager_v1",
            Self::ExtTransientSeatV1 => "ext_transient_seat_manager_v1",
        }
    }
}

/// Runtime capability report for staging/experimental Wayland protocols.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaylandProtocolCaps {
    pub xdg_session_management_v1: bool,
    pub xx_zones_v1: bool,
    pub ext_transient_seat_v1: bool,
}

impl WaylandProtocolCaps {
    #[must_use]
    pub const fn supports(&self, proto: WaylandProtocol) -> bool {
        match proto {
            WaylandProtocol::XdgSessionManagementV1 => self.xdg_session_management_v1,
            WaylandProtocol::XxZonesV1 => self.xx_zones_v1,
            WaylandProtocol::ExtTransientSeatV1 => self.ext_transient_seat_v1,
        }
    }

    /// Parses `wayland-info` stdout to detect advertised staging/experimental globals.
    #[must_use]
    pub fn from_wayland_info(output: &str) -> Self {
        let mut caps = Self::default();
        for line in output.lines() {
            let trimmed = line.trim();
            if trimmed.contains(WaylandProtocol::XdgSessionManagementV1.global_prefix()) {
                caps.xdg_session_management_v1 = true;
            }
            if trimmed.contains(WaylandProtocol::XxZonesV1.global_prefix()) {
                caps.xx_zones_v1 = true;
            }
            if trimmed.contains(WaylandProtocol::ExtTransientSeatV1.global_prefix()) {
                caps.ext_transient_seat_v1 = true;
            }
        }
        caps
    }
}

/// Capability probe trait for Wayland compositor protocol extensions.
pub trait WaylandProtocolProbe: Send + Sync {
    fn probe_protocols(&self) -> WaylandProtocolCaps;
}

/// Default host probe using `WAYLAND_DISPLAY` and `wayland-info` when installed.
#[derive(Debug, Default)]
pub struct DefaultWaylandProtocolProbe;

impl WaylandProtocolProbe for DefaultWaylandProtocolProbe {
    fn probe_protocols(&self) -> WaylandProtocolCaps {
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return WaylandProtocolCaps::default();
        }
        let Some(bin) = crate::sysutil::which("wayland-info") else {
            return WaylandProtocolCaps::default();
        };
        let mut cmd = std::process::Command::new(bin);
        let Some(out) = crate::sysutil::run_with_timeout(&mut cmd, std::time::Duration::from_secs(2))
        else {
            return WaylandProtocolCaps::default();
        };
        if !out.status.success() {
            return WaylandProtocolCaps::default();
        }
        WaylandProtocolCaps::from_wayland_info(&String::from_utf8_lossy(&out.stdout))
    }
}

/// Abstract hook for `xdg-session-management-v1` (wayland-protocols staging).
pub trait SessionManagementHook: Send + Sync {
    fn save_seat_session(&self, seat: u8, session_id: &str) -> Result<String, BackendError>;
    fn restore_seat_session(&self, seat: u8, session_token: &str) -> Result<(), BackendError>;
}

/// Abstract hook for `xx-zones-v1` (wayland-protocols experimental).
pub trait ZonesLayoutHook: Send + Sync {
    fn place_seat_in_zone(
        &self,
        seat: u8,
        window_id: &str,
        zone_id: &str,
        rect: TileRect,
    ) -> Result<(), BackendError>;
}

/// Abstract hook for `ext-transient-seat-v1` (wayland-protocols staging).
pub trait TransientSeatHook: Send + Sync {
    fn create_transient_seat(&self, seat: u8, label: &str) -> Result<String, BackendError>;
    fn destroy_transient_seat(&self, seat: u8) -> Result<(), BackendError>;
}

/// Checks whether a candidate Wayland protocol is supported and returns an explicit
/// [`BackendError::Unsupported`] otherwise.
pub fn require_wayland_protocol(
    backend: &'static str,
    caps: &WaylandProtocolCaps,
    proto: WaylandProtocol,
) -> Result<(), BackendError> {
    if caps.supports(proto) {
        Ok(())
    } else {
        Err(BackendError::unsupported(
            backend,
            format!(
                "{} (wayland-protocols 1.48/1.49 staging/experimental global '{}' not advertised)",
                proto.protocol_name(),
                proto.global_prefix()
            ),
        ))
    }
}

/// Validates that a path looks strictly like `/dev/hidraw<digits>` without traversal or NULs.
pub(crate) fn is_strict_hidraw_path(path: &Path) -> bool {
    let Some(s) = path.to_str() else {
        return false;
    };
    if s.contains('\0') {
        return false;
    }
    s.strip_prefix("/dev/hidraw")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_policy_round_trips_with_handler_spec_profile() {
        for (raw, expected) in [
            ("tv_balanced", AudioPolicy::TvBalanced),
            ("p1_music_only", AudioPolicy::PrimarySeatMusicOnly),
            ("per_seat_headset", AudioPolicy::PerSeatHeadset),
            ("p1_only", AudioPolicy::PrimaryOnly),
        ] {
            let parsed = AudioPolicy::parse(raw).expect("parse");
            assert_eq!(parsed, expected);
            assert_eq!(parsed.as_str(), raw);
            let spec_profile: AudioProfile = parsed.into();
            assert_eq!(AudioPolicy::from(spec_profile), parsed);
        }
        assert!(AudioPolicy::parse("surround_9_9").is_err());
    }

    #[test]
    fn wayland_protocol_caps_parse_and_require_explicit_unsupported() {
        let sample = "\
interface: 'xdg_session_manager_v1', version: 1, name: 42
interface: 'ext_transient_seat_manager_v1', version: 1, name: 55
";
        let caps = WaylandProtocolCaps::from_wayland_info(sample);
        assert!(caps.xdg_session_management_v1);
        assert!(!caps.xx_zones_v1);
        assert!(caps.ext_transient_seat_v1);

        assert!(
            require_wayland_protocol("test", &caps, WaylandProtocol::XdgSessionManagementV1)
                .is_ok()
        );
        let err = require_wayland_protocol("xx-zones", &caps, WaylandProtocol::XxZonesV1)
            .expect_err("must report unsupported");
        assert!(matches!(err, BackendError::Unsupported { backend: "xx-zones", .. }));
        assert_eq!(err.error_code(), ErrorCode::DependencyMissing);
        assert_eq!(err.to_cli_error_envelope("compositor").exit_code, 60);
    }

    #[test]
    fn seat_and_rect_validation_reject_invalid_values() {
        assert!(validate_seat_id(0).is_err());
        assert!(validate_seat_id(17).is_err());
        assert!(validate_seat_id(1).is_ok());
        assert!(TileRect::new(0, 0, 0, 1080).validate().is_err());
        assert!(TileRect::new(0, 0, 1920, 0).validate().is_err());
        assert!(TileRect::new(0, 0, 1920, 1080).validate().is_ok());
    }
}
