//! Remote play (`split-rtc`) session config, one-time token, PIN pairing, and GStreamer
//! 1.28+ `webrtcsink` pipeline builder.
//!
//! Uses `pipewiresrc keepalive-time=1000` so static screens keep emitting frames, defaults
//! to `BGRx` (`gamescope#2489` NVIDIA NV12 workaround), and supports hardware VA-API or
//! software `x264enc`. Future embedded signaling can swap transport to `str0m` (0.25+).
//!
//! Note: `signaller::uri=ws://127.0.0.1:<port>` intentionally binds only loopback for the
//! local `webrtcsink` signaller helper; remote peers never connect directly without an
//! authenticated host proxy/token barrier (`SessionToken`).

use serde::{Deserialize, Serialize};
use split_core::pipewire_cfg::{RECOMMENDED_CAPTURE_FORMAT, slot_node_name};
use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const MAX_PAIRING_ATTEMPTS: u8 = 3;
pub const MAX_PIN_LEN: usize = 32;
/// Session invite token: 24 random bytes -> 32 base64url chars (decoupled
/// from the PIN length bound).
pub const SESSION_TOKEN_BYTES: usize = 24;
pub const SESSION_TOKEN_LEN: usize = 32;
pub const MAX_REMOTE_INPUT_JSON_BYTES: usize = 4096;
pub const MAX_KEY_CODE_LEN: usize = 32;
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
    #[error("Geçersiz PIN yaşam süresi (Instant taşması)")]
    InvalidTtl,
    #[error("Uzak giriş mesajı boyut sınırını aştı: {0} bayt")]
    MessageTooLarge(usize),
    #[error("JSON içinde yinelenen anahtar reddedildi: {0}")]
    DuplicateJsonKey(String),
    #[error("Geçersiz uzak giriş mesajı: {0}")]
    InvalidInputMsg(String),
    #[error("JSON ayrıştırma hatası: {0}")]
    Json(String),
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
        // Disambiguate sanitization collisions (e.g. `a-b` vs `a_b`) with a
        // deterministic slug hash suffix.
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(slug, &mut hasher);
        let audio_monitor_source = format!(
            "split_{cleaned}_h{:08x}_p{slot_id}.monitor",
            std::hash::Hasher::finish(&hasher)
        );
        validate_media_target(&video_node)?;
        validate_media_target(&audio_monitor_source)?;
        Ok(Self {
            slot_id,
            slug: slug.to_owned(),
            pipewire_video_node: video_node,
            audio_monitor_source,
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

fn ct_eq_bounded(a: &[u8], b: &[u8]) -> bool {
    if a.len() > MAX_PIN_LEN || b.len() > MAX_PIN_LEN {
        return false;
    }
    let mut padded_a = Zeroizing::new([0u8; MAX_PIN_LEN]);
    let mut padded_b = Zeroizing::new([0u8; MAX_PIN_LEN]);
    padded_a[..a.len()].copy_from_slice(a);
    padded_b[..b.len()].copy_from_slice(b);
    let len_eq = (a.len() as u8).ct_eq(&(b.len() as u8));
    let bytes_eq = padded_a.as_ref().ct_eq(padded_b.as_ref());
    bool::from(len_eq & bytes_eq)
}

/// One-time URL-safe invite token wiped on consumption or drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SessionToken {
    secret: Zeroizing<String>,
    #[zeroize(skip)]
    consumed: bool,
}

fn fill_random(buf: &mut [u8]) -> Result<(), RtcError> {
    let mut offset = 0;
    while offset < buf.len() {
        let n = unsafe { libc::getrandom(buf[offset..].as_mut_ptr().cast(), buf.len() - offset, 0) };
        match n {
            -1 => {
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(RtcError::Rng(std::io::Error::last_os_error()));
            }
            0 => return Err(RtcError::Rng(std::io::Error::from_raw_os_error(libc::EAGAIN))),
            got => offset += got as usize,
        }
    }
    Ok(())
}

impl SessionToken {
    pub fn generate() -> Result<Self, RtcError> {
        let mut buf = Zeroizing::new([0u8; SESSION_TOKEN_BYTES]);
        fill_random(&mut *buf)?;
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
            secret: Zeroizing::new(out),
            consumed: false,
        })
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.secret.as_str()
    }

    #[must_use]
    pub fn is_consumed(&self) -> bool {
        self.consumed
    }

    /// Verifies in constant time (fixed padded buffer) and destroys the token on match.
    pub fn consume(&mut self, candidate: &str) -> bool {
        if self.consumed {
            return false;
        }
        let ok = ct_eq_bounded(self.secret.as_bytes(), candidate.as_bytes());
        if ok {
            self.consumed = true;
            self.wipe();
        }
        ok
    }

    fn wipe(&mut self) {
        self.secret.zeroize();
    }
}

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct PinSecret(Zeroizing<String>);

impl PinSecret {
    fn new(pin: String) -> Self {
        Self(Zeroizing::new(pin))
    }

    fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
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

pub enum PairingState {
    Idle,
    AwaitingPin {
        pin: PinSecret,
        expires_at: Instant,
        attempts: u8,
    },
    Paired,
    LockedOut,
}

impl Drop for PairingState {
    fn drop(&mut self) {
        if let Self::AwaitingPin { pin, .. } = self {
            pin.zeroize();
        }
    }
}

impl fmt::Debug for PairingState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
        let expires_at = now.checked_add(ttl).ok_or(RtcError::InvalidTtl)?;
        Ok(Self::AwaitingPin {
            pin: PinSecret::new(pin.to_owned()),
            expires_at,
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
                    pin.zeroize();
                    *self = Self::Idle;
                    return PairingOutcome::Expired;
                }
                if ct_eq_bounded(pin.as_bytes(), candidate.as_bytes()) {
                    pin.zeroize();
                    *self = Self::Paired;
                    return PairingOutcome::Accepted;
                }
                *attempts = attempts.saturating_add(1);
                if *attempts >= MAX_PAIRING_ATTEMPTS {
                    pin.zeroize();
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
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RemoteInputMsg {
    GamepadButton { index: u8, pressed: bool },
    GamepadAxis { index: u8, value: f32 },
    MouseMove { dx: i16, dy: i16 },
    MouseButton { button: u8, pressed: bool },
    Key { code: String, pressed: bool },
    Ping { seq: u32 },
}

struct NoDuplicateTopObject;

impl<'de> serde::de::DeserializeSeed<'de> for NoDuplicateTopObject {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct ObjVisitor;
        impl<'de> serde::de::Visitor<'de> for ObjVisitor {
            type Value = ();

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object without duplicate keys")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut seen = BTreeSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom(format!("DUP_KEY:{key}")));
                    }
                    let _: serde::de::IgnoredAny = map.next_value()?;
                }
                Ok(())
            }
        }
        deserializer.deserialize_map(ObjVisitor)
    }
}

impl RemoteInputMsg {
    pub fn validate(&self) -> Result<(), RtcError> {
        match self {
            Self::GamepadButton { index, .. } => {
                if *index >= 32 {
                    return Err(RtcError::InvalidInputMsg(format!(
                        "gamepad button index out of range: {index}"
                    )));
                }
            }
            Self::GamepadAxis { index, value } => {
                if *index >= 16 {
                    return Err(RtcError::InvalidInputMsg(format!(
                        "gamepad axis index out of range: {index}"
                    )));
                }
                if !value.is_finite() || !(-1.0..=1.0).contains(value) {
                    return Err(RtcError::InvalidInputMsg(format!(
                        "gamepad axis value out of range: {value}"
                    )));
                }
            }
            Self::MouseMove { .. } | Self::Ping { .. } => {}
            Self::MouseButton { button, .. } => {
                if *button >= 16 {
                    return Err(RtcError::InvalidInputMsg(format!(
                        "mouse button out of range: {button}"
                    )));
                }
            }
            Self::Key { code, .. } => {
                if code.is_empty()
                    || code.len() > MAX_KEY_CODE_LEN
                    || !code
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                {
                    return Err(RtcError::InvalidInputMsg("invalid key code".to_owned()));
                }
            }
        }
        Ok(())
    }

    pub fn from_json_str(raw: &str) -> Result<Self, RtcError> {
        if raw.len() > MAX_REMOTE_INPUT_JSON_BYTES {
            return Err(RtcError::MessageTooLarge(raw.len()));
        }
        let mut de = serde_json::Deserializer::from_str(raw);
        if let Err(err) = serde::de::DeserializeSeed::deserialize(NoDuplicateTopObject, &mut de) {
            let msg = err.to_string();
            if let Some(key) = msg.strip_prefix("DUP_KEY:") {
                return Err(RtcError::DuplicateJsonKey(
                    key.to_owned(),
                ));
            }
            return Err(RtcError::Json(msg));
        }
        if let Err(err) = de.end() {
            return Err(RtcError::Json(err.to_string()));
        }

        let parsed: Self =
            serde_json::from_str(raw).map_err(|e| RtcError::Json(e.to_string()))?;
        parsed.validate()?;
        Ok(parsed)
    }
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
        assert!(
            pipe.iter().any(|a| a.starts_with("device=split_dead_island_2_h") && a.ends_with("_p2.monitor")),
            "audio monitor source missing: {pipe:?}"
        );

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
        let long_slug = "a".repeat(200);
        assert!(matches!(
            RtcSessionConfig::for_slot(1, &long_slug, 47989, false),
            Err(RtcError::InvalidMediaTarget(_))
        ));
    }

    #[test]
    fn session_token_is_one_time_and_wipes_on_consume() {
        let mut tok = SessionToken::generate().expect("tok");
        let saved = tok.as_str().to_owned();
        assert_eq!(saved.len(), 32);
        assert!(!tok.consume("wrong-token"));
        assert!(!tok.consume(&"x".repeat(64)));
        assert!(!tok.is_consumed());
        assert!(tok.consume(&saved));
        assert!(tok.is_consumed());
        assert!(tok.as_str().is_empty());
        assert!(!tok.consume(&saved));
    }

    #[test]
    fn pairing_state_handles_success_expiry_lockout_and_overflow() {
        let t0 = Instant::now();
        assert!(matches!(
            PairingState::start_pin("12", t0, Duration::from_secs(60)),
            Err(RtcError::InvalidPinFormat)
        ));
        assert!(matches!(
            PairingState::start_pin("1234", t0, Duration::MAX),
            Err(RtcError::InvalidTtl)
        ));

        let mut ok_state =
            PairingState::start_pin("482913", t0, Duration::from_secs(60)).expect("pin");
        assert!(!format!("{ok_state:?}").contains("482913"));
        assert_eq!(
            ok_state.submit_pin("0", t0 + Duration::from_secs(2)),
            PairingOutcome::WrongPin { attempts_left: 2 }
        );
        assert_eq!(
            ok_state.submit_pin("48291300000000000000000000000000000", t0 + Duration::from_secs(3)),
            PairingOutcome::WrongPin { attempts_left: 1 }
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
    fn remote_input_msg_round_trips_and_validates_bounds() {
        let msg = RemoteInputMsg::GamepadAxis {
            index: 0,
            value: -0.75,
        };
        let json = serde_json::to_string(&msg).expect("ser");
        let parsed = RemoteInputMsg::from_json_str(&json).expect("de");
        assert_eq!(parsed, msg);

        assert!(matches!(
            RemoteInputMsg::GamepadAxis {
                index: 0,
                value: f32::NAN
            }
            .validate(),
            Err(RtcError::InvalidInputMsg(_))
        ));
        assert!(matches!(
            RemoteInputMsg::GamepadAxis {
                index: 0,
                value: f32::INFINITY
            }
            .validate(),
            Err(RtcError::InvalidInputMsg(_))
        ));
        assert!(matches!(
            RemoteInputMsg::GamepadAxis {
                index: 0,
                value: 1.5
            }
            .validate(),
            Err(RtcError::InvalidInputMsg(_))
        ));
        assert!(matches!(
            RemoteInputMsg::GamepadButton {
                index: 32,
                pressed: true
            }
            .validate(),
            Err(RtcError::InvalidInputMsg(_))
        ));
        assert!(matches!(
            RemoteInputMsg::MouseButton {
                button: 16,
                pressed: true
            }
            .validate(),
            Err(RtcError::InvalidInputMsg(_))
        ));
        assert!(matches!(
            RemoteInputMsg::Key {
                code: "A".repeat(33),
                pressed: true
            }
            .validate(),
            Err(RtcError::InvalidInputMsg(_))
        ));
        assert!(matches!(
            RemoteInputMsg::from_json_str(
                r#"{"type":"ping","seq":1,"seq":2}"#
            ),
            Err(RtcError::DuplicateJsonKey(_))
        ));
        let huge = format!(r#"{{"type":"key","code":"{}","pressed":true}}"#, "A".repeat(5000));
        assert!(matches!(
            RemoteInputMsg::from_json_str(&huge),
            Err(RtcError::MessageTooLarge(_))
        ));
    }
}
