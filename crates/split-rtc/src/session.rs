//! Remote play (`split-rtc`) session config, one-time token, PIN pairing, and GStreamer
//! 1.28+ `webrtcsink` pipeline builder.
//!
//! Uses `pipewiresrc keepalive-time=1000` so static screens keep emitting frames, defaults
//! to `BGRx` (`gamescope#2489` NVIDIA NV12 workaround), and supports hardware VA-API or
//! software `x264enc`. Future embedded signaling can swap transport to `str0m` (0.25+).

use serde::{Deserialize, Serialize};
use split_core::pipewire_cfg::{RECOMMENDED_CAPTURE_FORMAT, slot_node_name};
use std::fs::File;
use std::io::Read;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

pub const MAX_PAIRING_ATTEMPTS: u8 = 3;
const ALLOWED_FORMATS: &[&str] = &["BGRx", "BGRA", "RGBx", "RGBA", "NV12", "I420"];

#[derive(Debug, thiserror::Error)]
pub enum RtcError {
    #[error("Geçersiz slot_id ({0}); izin verilen aralık: 1..=16")]
    InvalidSlotId(u8),
    #[error("Geçersiz port (0 kullanılamaz)")]
    InvalidPort,
    #[error("Geçersiz çözünürlük veya FPS: {0}x{1}@{2}")]
    InvalidVideoParams(u32, u32, u32),
    #[error("Güvensiz PipeWire/PulseWire düğüm adı: {0}")]
    InvalidMediaTarget(String),
    #[error("Desteklenmeyen piksel formatı: {0}")]
    InvalidPixelFormat(String),
    #[error("Geçersiz PIN biçimi (4–8 rakam gerekli)")]
    InvalidPinFormat,
    #[error("CSPRNG okuma hatası: {0}")]
    Rng(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RtcSessionConfig {
    pub slot_id: u8,
    pub slug: String,
    pub pipewire_video_node: String,
    pub audio_monitor_source: String,
    pub pixel_format: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub use_vaapi: bool,
    pub port: u16,
}

impl RtcSessionConfig {
    pub fn for_slot(slot_id: u8, slug: &str, port: u16, use_vaapi: bool) -> Result<Self, RtcError> {
        let video_node = slot_node_name(slot_id).map_err(|_| RtcError::InvalidSlotId(slot_id))?;
        if port == 0 {
            return Err(RtcError::InvalidPort);
        }
        let cleaned: String = slug
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Ok(Self {
            slot_id,
            slug: slug.to_owned(),
            pipewire_video_node: video_node,
            audio_monitor_source: format!("split_{cleaned}_p{slot_id}.monitor"),
            pixel_format: RECOMMENDED_CAPTURE_FORMAT.to_owned(),
            width: 1280,
            height: 720,
            fps: 60,
            use_vaapi,
            port,
        })
    }
}

fn validate_media_target(target: &str) -> Result<(), RtcError> {
    if target.is_empty()
        || target.len() > 128
        || !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
    {
        return Err(RtcError::InvalidMediaTarget(target.to_owned()));
    }
    Ok(())
}

fn validate_format(fmt: &str) -> Result<&'static str, RtcError> {
    ALLOWED_FORMATS
        .iter()
        .copied()
        .find(|allowed| allowed.eq_ignore_ascii_case(fmt.trim()))
        .ok_or_else(|| RtcError::InvalidPixelFormat(fmt.to_owned()))
}

/// Builds a safe GStreamer 1.28+ `webrtcsink` argument vector for a player slot.
pub fn build_webrtcsink_pipeline(cfg: &RtcSessionConfig) -> Result<Vec<String>, RtcError> {
    if !(1..=16).contains(&cfg.slot_id) {
        return Err(RtcError::InvalidSlotId(cfg.slot_id));
    }
    if cfg.port == 0 {
        return Err(RtcError::InvalidPort);
    }
    if !(160..=7680).contains(&cfg.width)
        || !(120..=4320).contains(&cfg.height)
        || !(1..=120).contains(&cfg.fps)
    {
        return Err(RtcError::InvalidVideoParams(cfg.width, cfg.height, cfg.fps));
    }
    validate_media_target(&cfg.pipewire_video_node)?;
    validate_media_target(&cfg.audio_monitor_source)?;
    let fmt = validate_format(&cfg.pixel_format)?;
    let venc = if cfg.use_vaapi {
        "vah264enc"
    } else {
        "x264enc"
    };

    let mut args = vec![
        "-e".to_owned(),
        "webrtcsink".to_owned(),
        "name=ws".to_owned(),
        format!("signaller::uri=ws://127.0.0.1:{}", cfg.port),
        "pipewiresrc".to_owned(),
        "do-timestamp=true".to_owned(),
        "keepalive-time=1000".to_owned(),
        format!("target-object={}", cfg.pipewire_video_node),
        "!".to_owned(),
        "queue".to_owned(),
        "leaky=downstream".to_owned(),
        "max-size-buffers=2".to_owned(),
        "!".to_owned(),
        format!(
            "video/x-raw,format={fmt},width={},height={},framerate={}/1",
            cfg.width, cfg.height, cfg.fps
        ),
        "!".to_owned(),
        "videoconvert".to_owned(),
        "!".to_owned(),
        venc.to_owned(),
    ];
    if !cfg.use_vaapi {
        args.extend([
            "tune=zerolatency".to_owned(),
            "speed-preset=veryfast".to_owned(),
        ]);
    }
    args.extend([
        "!".to_owned(),
        "ws.".to_owned(),
        "pulsesrc".to_owned(),
        format!("device={}", cfg.audio_monitor_source),
        "!".to_owned(),
        "audioconvert".to_owned(),
        "!".to_owned(),
        "audioresample".to_owned(),
        "!".to_owned(),
        "opusenc".to_owned(),
        "audio-type=restricted-lowdelay".to_owned(),
        "!".to_owned(),
        "ws.".to_owned(),
    ]);
    Ok(args)
}

/// One-time URL-safe invite token wiped on consumption or drop.
pub struct SessionToken {
    secret: String,
    consumed: bool,
}

impl SessionToken {
    pub fn generate() -> Result<Self, RtcError> {
        let mut buf = [0u8; 24];
        File::open("/dev/urandom")?.read_exact(&mut buf)?;
        const ALPHA: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::with_capacity(32);
        for &[b0, b1, b2] in buf.as_chunks::<3>().0 {
            let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
            out.push(ALPHA[((n >> 18) & 0x3F) as usize] as char);
            out.push(ALPHA[((n >> 12) & 0x3F) as usize] as char);
            out.push(ALPHA[((n >> 6) & 0x3F) as usize] as char);
            out.push(ALPHA[(n & 0x3F) as usize] as char);
        }
        Ok(Self {
            secret: out,
            consumed: false,
        })
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.secret
    }

    #[must_use]
    pub fn is_consumed(&self) -> bool {
        self.consumed
    }

    /// Verifies in constant time and destroys the token on the first valid match.
    pub fn consume(&mut self, candidate: &str) -> bool {
        if self.consumed {
            return false;
        }
        let ok = bool::from(self.secret.as_bytes().ct_eq(candidate.as_bytes()));
        if ok {
            self.consumed = true;
            self.wipe();
        }
        ok
    }

    fn wipe(&mut self) {
        // SAFETY: zeroing valid UTF-8 bytes with ASCII '0' preserves UTF-8 validity.
        unsafe {
            for byte in self.secret.as_bytes_mut() {
                std::ptr::write_volatile(byte, 0);
            }
        }
        self.secret.clear();
    }
}

impl Drop for SessionToken {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingOutcome {
    Accepted,
    WrongPin { attempts_left: u8 },
    LockedOut,
    Expired,
    NotWaiting,
}

#[derive(Clone)]
pub enum PairingState {
    Idle,
    AwaitingPin {
        pin: String,
        expires_at: Instant,
        attempts: u8,
    },
    Paired,
    LockedOut,
}

impl std::fmt::Debug for PairingState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Idle => f.write_str("Idle"),
            Self::AwaitingPin {
                expires_at,
                attempts,
                ..
            } => f
                .debug_struct("AwaitingPin")
                .field("pin", &"<redacted>")
                .field("expires_at", expires_at)
                .field("attempts", attempts)
                .finish(),
            Self::Paired => f.write_str("Paired"),
            Self::LockedOut => f.write_str("LockedOut"),
        }
    }
}

impl PairingState {
    pub fn start_pin(pin: &str, now: Instant, ttl: Duration) -> Result<Self, RtcError> {
        if !(4..=8).contains(&pin.len()) || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return Err(RtcError::InvalidPinFormat);
        }
        Ok(Self::AwaitingPin {
            pin: pin.to_owned(),
            expires_at: now + ttl,
            attempts: 0,
        })
    }

    pub fn submit_pin(&mut self, candidate: &str, now: Instant) -> PairingOutcome {
        match self {
            Self::LockedOut => PairingOutcome::LockedOut,
            Self::AwaitingPin {
                pin,
                expires_at,
                attempts,
            } => {
                if now >= *expires_at {
                    *self = Self::Idle;
                    return PairingOutcome::Expired;
                }
                if bool::from(pin.as_bytes().ct_eq(candidate.as_bytes())) {
                    *self = Self::Paired;
                    return PairingOutcome::Accepted;
                }
                *attempts = attempts.saturating_add(1);
                if *attempts >= MAX_PAIRING_ATTEMPTS {
                    *self = Self::LockedOut;
                    PairingOutcome::LockedOut
                } else {
                    PairingOutcome::WrongPin {
                        attempts_left: MAX_PAIRING_ATTEMPTS - *attempts,
                    }
                }
            }
            Self::Idle | Self::Paired => PairingOutcome::NotWaiting,
        }
    }
}

/// JSON message schema exchanged over the browser WebRTC DataChannel.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteInputMsg {
    GamepadButton { index: u8, pressed: bool },
    GamepadAxis { index: u8, value: f32 },
    MouseMove { dx: i16, dy: i16 },
    MouseButton { button: u8, pressed: bool },
    Key { code: String, pressed: bool },
    Ping { seq: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_webrtcsink_pipeline_with_bgrx_and_keepalive() {
        let cfg = RtcSessionConfig::for_slot(2, "dead-island-2", 47989, true).expect("cfg");
        let pipe = build_webrtcsink_pipeline(&cfg).expect("pipeline");
        assert!(pipe.contains(&"webrtcsink".to_owned()));
        assert!(pipe.contains(&"signaller::uri=ws://127.0.0.1:47989".to_owned()));
        assert!(pipe.contains(&"keepalive-time=1000".to_owned()));
        assert!(pipe.contains(&"target-object=splitgames-gamescope-2".to_owned()));
        assert!(
            pipe.contains(
                &"video/x-raw,format=BGRx,width=1280,height=720,framerate=60/1".to_owned()
            )
        );
        assert!(pipe.contains(&"vah264enc".to_owned()));
        assert!(pipe.contains(&"device=split_dead_island_2_p2.monitor".to_owned()));

        let sw_cfg = RtcSessionConfig {
            use_vaapi: false,
            ..cfg
        };
        let sw_pipe = build_webrtcsink_pipeline(&sw_cfg).expect("sw pipeline");
        assert!(sw_pipe.contains(&"x264enc".to_owned()));
    }

    #[test]
    fn rejects_pipeline_injection_and_bad_video_params() {
        let mut cfg = RtcSessionConfig::for_slot(1, "demo", 47989, false).expect("cfg");
        cfg.pipewire_video_node = "bad ! filesink".to_owned();
        assert!(matches!(
            build_webrtcsink_pipeline(&cfg),
            Err(RtcError::InvalidMediaTarget(_))
        ));

        cfg.pipewire_video_node = "splitgames-gamescope-1".to_owned();
        cfg.pixel_format = "YUV!".to_owned();
        assert!(matches!(
            build_webrtcsink_pipeline(&cfg),
            Err(RtcError::InvalidPixelFormat(_))
        ));

        assert!(matches!(
            RtcSessionConfig::for_slot(0, "demo", 47989, false),
            Err(RtcError::InvalidSlotId(0))
        ));
        assert!(matches!(
            RtcSessionConfig::for_slot(1, "demo", 0, false),
            Err(RtcError::InvalidPort)
        ));
    }

    #[test]
    fn session_token_is_one_time_and_wipes_on_consume() {
        let mut tok = SessionToken::generate().expect("tok");
        let saved = tok.as_str().to_owned();
        assert_eq!(saved.len(), 32);
        assert!(!tok.consume("wrong-token"));
        assert!(!tok.is_consumed());
        assert!(tok.consume(&saved));
        assert!(tok.is_consumed());
        assert!(tok.as_str().is_empty());
        assert!(!tok.consume(&saved));
    }

    #[test]
    fn pairing_state_handles_success_expiry_and_lockout() {
        let t0 = Instant::now();
        assert!(matches!(
            PairingState::start_pin("12", t0, Duration::from_secs(60)),
            Err(RtcError::InvalidPinFormat)
        ));

        let mut ok_state =
            PairingState::start_pin("482913", t0, Duration::from_secs(60)).expect("pin");
        assert!(!format!("{ok_state:?}").contains("482913"));
        assert_eq!(
            ok_state.submit_pin("000000", t0 + Duration::from_secs(5)),
            PairingOutcome::WrongPin { attempts_left: 2 }
        );
        assert_eq!(
            ok_state.submit_pin("482913", t0 + Duration::from_secs(10)),
            PairingOutcome::Accepted
        );
        assert_eq!(
            ok_state.submit_pin("482913", t0 + Duration::from_secs(11)),
            PairingOutcome::NotWaiting
        );

        let mut lock_state =
            PairingState::start_pin("1234", t0, Duration::from_secs(60)).expect("pin");
        assert_eq!(
            lock_state.submit_pin("1111", t0),
            PairingOutcome::WrongPin { attempts_left: 2 }
        );
        assert_eq!(
            lock_state.submit_pin("2222", t0),
            PairingOutcome::WrongPin { attempts_left: 1 }
        );
        assert_eq!(lock_state.submit_pin("3333", t0), PairingOutcome::LockedOut);
        assert_eq!(lock_state.submit_pin("1234", t0), PairingOutcome::LockedOut);

        let mut exp_state =
            PairingState::start_pin("5678", t0, Duration::from_secs(10)).expect("pin");
        assert_eq!(
            exp_state.submit_pin("5678", t0 + Duration::from_secs(10)),
            PairingOutcome::Expired
        );
    }

    #[test]
    fn remote_input_msg_round_trips_json() {
        let msg = RemoteInputMsg::GamepadAxis {
            index: 0,
            value: -0.75,
        };
        let json = serde_json::to_string(&msg).expect("ser");
        let parsed: RemoteInputMsg = serde_json::from_str(&json).expect("de");
        assert_eq!(parsed, msg);
    }
}
