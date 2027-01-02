// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `hybrid-remote` planning (Section 6.8 / Faz 4 P2-06): 2 local seats plus
//! N remote seats launched through `gamescope --backend headless`, with
//! `libei` input and PipeWire/VA-API capture. This module only validates
//! plans and builds headless command specs; real `libei`/PipeWire streaming
//! is provided by injectable traits (`RemoteSeatLauncher`, `CaptureBackend`,
//! `RemoteInputBackend`) so tests can use fakes and no game is launched.

use std::process::Command;

use split_handler_spec::{GameMode, RemotePlaySpec};

use crate::error::OrchestratorError;
use crate::gamescope::{
    GamescopeBackend, GamescopeCommandSpec, GamescopeLaunchConfig, GamescopeVersion,
    build_gamescope_command,
};
use crate::orchestrator::{BoxFuture, SeatHandle};
use crate::state::TileRect;

/// Capture backend for a remote seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteCaptureKind {
    /// PipeWire capture with VA-API hardware encoding.
    PipewireVaapi,
    /// PipeWire capture without VA-API.
    PipewireOnly,
}

impl RemoteCaptureKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PipewireVaapi => "pipewire-vaapi",
            Self::PipewireOnly => "pipewire",
        }
    }
}

/// Input backend for a remote seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteInputKind {
    /// `libei` virtual input injection.
    Libei,
    /// Plain evdev/XInput passthrough.
    Evdev,
}

impl RemoteInputKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Libei => "libei",
            Self::Evdev => "evdev",
        }
    }
}

/// One remote seat in a `hybrid-remote` plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSeatSpec {
    pub seat: u8,
    /// Per-seat bitrate override; falls back to `RemotePlaySpec::default_max_bitrate_mbps`.
    pub bitrate_mbps: Option<u32>,
    pub input: RemoteInputKind,
    pub capture: RemoteCaptureKind,
}

impl RemoteSeatSpec {
    pub fn new(seat: u8) -> Self {
        Self {
            seat,
            bitrate_mbps: None,
            input: RemoteInputKind::Libei,
            capture: RemoteCaptureKind::PipewireVaapi,
        }
    }
}

/// Validated `hybrid-remote` session plan: at least 2 local seats plus at
/// least 1 remote seat, bounded by the recipe's `max_players`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridRemotePlan {
    pub mode: GameMode,
    pub local_seats: Vec<u8>,
    pub remote_seats: Vec<RemoteSeatSpec>,
    pub max_players: u8,
    pub remote_play: RemotePlaySpec,
}

impl HybridRemotePlan {
    pub fn new(
        local_seats: Vec<u8>,
        remote_seats: Vec<RemoteSeatSpec>,
        max_players: u8,
        remote_play: RemotePlaySpec,
    ) -> Self {
        Self {
            mode: GameMode::HybridRemote,
            local_seats,
            remote_seats,
            max_players,
            remote_play,
        }
    }

    /// Fail-closed validation. `hybrid-remote` needs >= 2 local + >= 1
    /// remote seat, unique seats in `1..=max_players`, and
    /// `remote_play.supported` (Section 6.1).
    pub fn validate(&self) -> Result<(), OrchestratorError> {
        if self.mode != GameMode::HybridRemote {
            return Err(OrchestratorError::InvalidConfig(
                "hybrid-remote plan requires meta.mode = \"hybrid-remote\"".to_string(),
            ));
        }
        if !self.remote_play.supported {
            return Err(OrchestratorError::CapabilityDenied(
                "remote_play.supported is false; remote seats are not allowed".to_string(),
            ));
        }
        if self.local_seats.len() < 2 {
            return Err(OrchestratorError::InvalidConfig(
                "hybrid-remote requires at least 2 local seats".to_string(),
            ));
        }
        if self.remote_seats.is_empty() {
            return Err(OrchestratorError::InvalidConfig(
                "hybrid-remote requires at least 1 remote seat".to_string(),
            ));
        }
        let mut seen: Vec<u8> = Vec::new();
        for seat in self.local_seats.iter().copied().chain(
            self.remote_seats.iter().map(|r| r.seat),
        ) {
            if !(1..=self.max_players).contains(&seat) {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "seat {seat} outside 1..={} (max_players)",
                    self.max_players
                )));
            }
            if seen.contains(&seat) {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "duplicate seat {seat} in hybrid-remote plan"
                )));
            }
            seen.push(seat);
        }
        let total = seen.len();
        if total > self.max_players as usize {
            return Err(OrchestratorError::InvalidConfig(format!(
                "hybrid-remote plan has {total} seats but max_players is {}",
                self.max_players
            )));
        }
        for r in &self.remote_seats {
            if r.input != RemoteInputKind::Libei {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "remote seat {} must use libei input for hybrid-remote",
                    r.seat
                )));
            }
            if let Some(bitrate) = r.bitrate_mbps
                && !(1..=1000).contains(&bitrate)
            {
                return Err(OrchestratorError::InvalidConfig(format!(
                    "remote seat {} bitrate_mbps {bitrate} outside 1..=1000",
                    r.seat
                )));
            }
        }
        Ok(())
    }

    pub fn remote_seat(&self, seat: u8) -> Option<&RemoteSeatSpec> {
        self.remote_seats.iter().find(|r| r.seat == seat)
    }

    pub fn is_local(&self, seat: u8) -> bool {
        self.local_seats.contains(&seat)
    }

    pub fn is_remote(&self, seat: u8) -> bool {
        self.remote_seats.iter().any(|r| r.seat == seat)
    }

    /// Effective bitrate: per-seat override, then `remote_play` default,
    /// then a documented 10 Mbps fallback.
    pub fn effective_bitrate(&self, seat: u8) -> u32 {
        self.remote_seat(seat)
            .and_then(|r| r.bitrate_mbps)
            .or(self.remote_play.default_max_bitrate_mbps)
            .unwrap_or(10)
    }
}

/// Builds the headless `gamescope` command for a remote seat (Section 6.8).
/// Reuses `build_gamescope_command` with `--backend headless` and the
/// `exit_code_sentinel` guard for `gamescope 3.17.0` (#2540).
pub fn build_remote_gamescope_command(
    _spec: &RemoteSeatSpec,
    tile: TileRect,
    child_program: &str,
    child_args: &[String],
    version: Option<GamescopeVersion>,
    sentinel_path: Option<std::path::PathBuf>,
) -> Result<GamescopeCommandSpec, String> {
    let cfg = GamescopeLaunchConfig {
        width: tile.width,
        height: tile.height,
        nested_width: None,
        nested_height: None,
        refresh_hz: None,
        backend: GamescopeBackend::Headless,
        expose_wayland: false,
        ready_fd: None,
        exit_code_sentinel: true,
        sentinel_path,
        umu_nested: false,
        hang_timeout_ms: None,
        extra_args: Vec::new(),
        child_program: child_program.to_string(),
        child_args: child_args.to_vec(),
    };
    build_gamescope_command(&cfg, version)
}

/// Probes whether `gamescope --backend headless` is available on this host.
pub fn gamescope_headless_available() -> bool {
    Command::new("gamescope")
        .arg("--help")
        .output()
        .map(|o| {
            if !o.status.success() {
                return false;
            }
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            text.contains("--backend") && text.contains("headless")
        })
        .unwrap_or(false)
}

/// Launches one remote seat through a headless `gamescope` instance.
/// Implementations must not launch a game unless the caller has validated
/// the plan; test doubles return fake `SeatHandle`s.
pub trait RemoteSeatLauncher: Send + Sync {
    fn launch_remote_seat<'a>(
        &'a self,
        spec: &'a RemoteSeatSpec,
        tile: TileRect,
        instance_id: u64,
    ) -> BoxFuture<'a, Result<Box<dyn SeatHandle>, OrchestratorError>>;
}

/// Starts video capture (PipeWire/VA-API) for one remote seat.
pub trait CaptureBackend: Send + Sync {
    fn start_capture(
        &self,
        seat: u8,
        kind: RemoteCaptureKind,
        bitrate_mbps: u32,
    ) -> Result<(), OrchestratorError>;

    /// Stops capture started by [`start_capture`] for `seat` (SG-08).
    /// Default is a no-op for backends with no stop handle.
    fn stop_capture(&self, _seat: u8) -> Result<(), OrchestratorError> {
        Ok(())
    }
}

/// Injects virtual input (`libei`) for one remote seat.
pub trait RemoteInputBackend: Send + Sync {
    fn inject_input(&self, seat: u8) -> Result<(), OrchestratorError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> HybridRemotePlan {
        HybridRemotePlan::new(
            vec![1, 2],
            vec![RemoteSeatSpec::new(3)],
            4,
            RemotePlaySpec {
                supported: true,
                default_max_bitrate_mbps: Some(25),
                preferred_input: Some("libei".to_string()),
            },
        )
    }

    #[test]
    fn valid_hybrid_remote_plan_passes() {
        let p = plan();
        p.validate().unwrap();
        assert!(p.is_local(1));
        assert!(p.is_remote(3));
        assert_eq!(p.effective_bitrate(3), 25);
    }

    #[test]
    fn plan_rejects_single_local_and_unsupported_remote_play() {
        let mut p = plan();
        p.local_seats = vec![1];
        assert!(p.validate().is_err());
        let mut p = plan();
        p.remote_seats = Vec::new();
        assert!(p.validate().is_err());
        let mut p = plan();
        p.remote_play.supported = false;
        assert!(p.validate().is_err());
    }

    #[test]
    fn plan_rejects_duplicate_and_out_of_range_seats() {
        let mut p = plan();
        p.remote_seats[0].seat = 2;
        assert!(p.validate().is_err());
        let mut p = plan();
        p.remote_seats[0].seat = 9;
        assert!(p.validate().is_err());
    }

    #[test]
    fn per_seat_bitrate_overrides_default() {
        let mut p = plan();
        p.remote_seats[0].bitrate_mbps = Some(50);
        assert_eq!(p.effective_bitrate(3), 50);
        let mut p = plan();
        p.remote_seats[0].bitrate_mbps = Some(0);
        assert!(p.validate().is_err());
    }

    #[test]
    fn remote_gamescope_command_is_headless_with_sentinel() {
        let spec = RemoteSeatSpec::new(3);
        let tile = TileRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        };
        let cmd = build_remote_gamescope_command(
            &spec,
            tile,
            "umu-run",
            &["1966720".to_string()],
            Some(GamescopeVersion::new(3, 17, 0)),
            Some(std::path::PathBuf::from("/tmp/sentinel-test")),
        ).expect("remote gamescope spec");
        assert!(cmd.args.windows(2).any(|w| w == ["--backend", "headless"]));
        assert!(cmd.uses_exit_code_sentinel);
        assert_eq!(cmd.program, "gamescope");
    }
}
