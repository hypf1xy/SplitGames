//! Per-player PipeWire/PulseAudio sink helper (`split-audio`).

use crate::backend::{
    AudioBackend, AudioPolicy, BackendError, SeatAudioEnv, validate_seat_id,
};
use crate::sysutil::{ensure_dir_0700, split_run_dir, valid_slug, which};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use nix::fcntl::{Flock, FlockArg, OFlag};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// Minimum PipeWire version recommended for isolated game client graphs (`CVE-2026-133004`).
pub const MIN_SAFE_PIPEWIRE_VERSION: (u32, u32, u32) = (1, 6, 12);

/// Security guidance note applied whenever PipeWire audio routing is configured.
pub const PIPEWIRE_CVE_2026_133004_NOTE: &str = "Prefer native PipeWire >= 1.6.12 client graph isolation and avoid exposing unrestricted PulseAudio sockets (CVE-2026-133004).";

/// Parses a `major.minor.patch` triplet from `pw-cli --version` or `pipewire --version` output.
#[must_use]
pub fn parse_pipewire_version(raw: &str) -> Option<(u32, u32, u32)> {
    for token in raw.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')')) {
        let trimmed = token.trim_start_matches('v');
        let mut parts = trimmed.split('.');
        let Ok(maj) = parts.next()?.parse::<u32>() else {
            continue;
        };
        let Ok(min) = parts.next()?.parse::<u32>() else {
            continue;
        };
        let patch_s = parts.next().unwrap_or("0");
        let digits: String = patch_s.chars().take_while(|c| c.is_ascii_digit()).collect();
        let patch = digits.parse::<u32>().unwrap_or(0);
        return Some((maj, min, patch));
    }
    None
}

/// Returns a warning if the detected PipeWire version is older than `1.6.12` (`CVE-2026-133004`).
#[must_use]
pub fn check_pipewire_version_warning(version: Option<&str>) -> Option<String> {
    let ver = version.and_then(parse_pipewire_version)?;
    if ver < MIN_SAFE_PIPEWIRE_VERSION {
        Some(format!(
            "PipeWire {}.{}.{} < 1.6.12 (CVE-2026-133004 risk); {PIPEWIRE_CVE_2026_133004_NOTE}",
            ver.0, ver.1, ver.2
        ))
    } else {
        None
    }
}

/// Validates a PipeWire sink target node name.
pub fn validate_sink_target(raw: &str) -> Result<String, BackendError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 160 {
        return Err(BackendError::InvalidInput(format!(
            "invalid sink_target length: {}",
            trimmed.len()
        )));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
    {
        return Err(BackendError::InvalidInput(format!(
            "sink_target contains disallowed characters: {trimmed:?}"
        )));
    }
    Ok(trimmed.to_owned())
}

fn detect_host_pipewire_version() -> Option<String> {
    let bin = which("pipewire").or_else(|| which("pw-cli"))?;
    let out = Command::new(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .find(|l| l.contains('.'))
        .or_else(|| text.lines().next())
        .map(str::trim)?;
    if line.is_empty() {
        None
    } else {
        Some(line.to_owned())
    }
}

/// `split-audio` [`AudioBackend`] preferring native PipeWire with microphone isolation.
///
/// Masks the host PulseAudio compatibility socket (`pulse/native`) and unsets `PULSE_SERVER` /
/// `PULSE_SOURCE` / `PIPEWIRE_SOURCE` to avoid unrestricted PulseAudio exposure
/// (`CVE-2026-133004`).
pub struct SplitAudioBackend {
    slug: String,
    runtime_dir: PathBuf,
    players: u8,
    create_sinks: bool,
    pipewire_version: Option<String>,
    active_seats: Mutex<BTreeMap<u8, Option<String>>>,
}

impl SplitAudioBackend {
    pub fn new(slug: impl Into<String>, runtime_dir: PathBuf, players: u8) -> Result<Self, BackendError> {
        let slug = slug.into();
        if !valid_slug(&slug) {
            return Err(BackendError::InvalidInput(format!("invalid slug: {slug:?}")));
        }
        if !(1..=16).contains(&players) {
            return Err(BackendError::InvalidInput(format!(
                "players must be in 1..=16 (got {players})"
            )));
        }
        if !runtime_dir.is_absolute() {
            return Err(BackendError::InvalidInput(format!(
                "runtime_dir must be absolute: {}",
                runtime_dir.display()
            )));
        }
        Ok(Self {
            slug,
            runtime_dir,
            players,
            create_sinks: false,
            pipewire_version: detect_host_pipewire_version(),
            active_seats: Mutex::new(BTreeMap::new()),
        })
    }

    #[must_use]
    pub fn with_pipewire_version(mut self, version: Option<String>) -> Self {
        self.pipewire_version = version;
        self
    }

    #[must_use]
    pub fn with_sink_creation(mut self, enabled: bool) -> Self {
        self.create_sinks = enabled;
        self
    }

    fn per_seat_sink_name(&self, seat: u8) -> String {
        let safe_slug: String = self
            .slug
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
            .collect();
        format!("split_{safe_slug}_p{seat}")
    }
}

impl AudioBackend for SplitAudioBackend {
    fn configure_seat(
        &self,
        seat: u8,
        policy: AudioPolicy,
        sink_target: Option<&str>,
    ) -> Result<SeatAudioEnv, BackendError> {
        validate_seat_id(seat)?;
        let validated_target = match sink_target {
            Some(t) => Some(validate_sink_target(t)?),
            None => None,
        };

        let mut env = BTreeMap::new();
        env.insert(
            "PIPEWIRE_RUNTIME_DIR".into(),
            self.runtime_dir.to_string_lossy().into_owned(),
        );
        env.insert("PIPEWIRE_REMOTE".into(), "pipewire-0".into());
        env.insert("SPLIT_AUDIO_POLICY".into(), policy.as_str().into());
        env.insert("SPLIT_AUDIO_MIC_ISOLATED".into(), "1".into());

        // Prefer native PipeWire client graph and block unrestricted PulseAudio compatibility socket.
        let allowed_runtime_sockets = vec![self.runtime_dir.join("pipewire-0")];
        let masked_runtime_sockets = vec![
            self.runtime_dir.join("pulse/native"),
            self.runtime_dir.join("pulse"),
        ];
        let unset_env = vec![
            "PULSE_SERVER".into(),
            "PULSE_COOKIE".into(),
            "PULSE_SINK".into(),
            "PULSE_SOURCE".into(),
            "PIPEWIRE_SOURCE".into(),
            "PIPEWIRE_DEFAULT_SOURCE".into(),
        ];

        let mut warnings = Vec::new();
        if let Some(w) = check_pipewire_version_warning(self.pipewire_version.as_deref()) {
            warnings.push(w);
        }

        let resolved_sink = match policy {
            AudioPolicy::TvBalanced => {
                let scale = 1.0_f32 / f32::from(self.players.max(1));
                env.insert("SPLIT_AUDIO_VOLUME_SCALE".into(), format!("{scale:.2}"));
                validated_target
            }
            AudioPolicy::PrimarySeatMusicOnly => {
                if seat == 1 {
                    env.insert("SPLIT_AUDIO_MUSIC".into(), "1".into());
                    env.insert("SPLIT_AUDIO_MUTE_MUSIC".into(), "0".into());
                } else {
                    env.insert("SPLIT_AUDIO_MUSIC".into(), "0".into());
                    env.insert("SPLIT_AUDIO_MUTE_MUSIC".into(), "1".into());
                }
                validated_target
            }
            AudioPolicy::PerSeatHeadset => {
                if let Some(target) = validated_target {
                    Some(target)
                } else if self.create_sinks {
                    if seat > 4 {
                        return Err(BackendError::unsupported(
                            "split-audio",
                            "automatic sink creation currently supports seats 1..=4",
                        ));
                    }
                    let created = create_split_sink(&self.slug, u32::from(seat), "null", "")
                        .map_err(|e| BackendError::CommandFailed {
                            backend: "split-audio",
                            message: e,
                        })?;
                    if created.is_empty() {
                        warnings.push(format!(
                            "Could not create PipeWire sink for seat {seat}; using planned node name."
                        ));
                        Some(self.per_seat_sink_name(seat))
                    } else {
                        Some(created)
                    }
                } else {
                    Some(self.per_seat_sink_name(seat))
                }
            }
            AudioPolicy::PrimaryOnly => {
                if seat == 1 {
                    env.insert("SPLIT_AUDIO_MUTED".into(), "0".into());
                    validated_target
                } else {
                    env.insert("SPLIT_AUDIO_MUTED".into(), "1".into());
                    if let Some(target) = validated_target {
                        Some(target)
                    } else if self.create_sinks && seat <= 4 {
                        let created = create_split_sink(&self.slug, u32::from(seat), "null", "")
                            .map_err(|e| BackendError::CommandFailed {
                                backend: "split-audio",
                                message: e,
                            })?;
                        if created.is_empty() {
                            Some("auto-null".into())
                        } else {
                            Some(created)
                        }
                    } else {
                        Some("auto-null".into())
                    }
                }
            }
        };

        if let Some(ref sink) = resolved_sink {
            env.insert("PIPEWIRE_NODE".into(), sink.clone());
        }

        let mut guard = self
            .active_seats
            .lock()
            .map_err(|_| BackendError::Io("audio seat mutex poisoned".into()))?;
        guard.insert(seat, resolved_sink.clone());

        Ok(SeatAudioEnv {
            seat,
            policy,
            sink_name: resolved_sink,
            native_pipewire: true,
            mic_isolated: true,
            allowed_runtime_sockets,
            masked_runtime_sockets,
            env,
            unset_env,
            warnings,
        })
    }

    fn release_seat(&self, seat: u8) -> Result<(), BackendError> {
        validate_seat_id(seat)?;
        let should_cleanup = {
            let mut guard = self
                .active_seats
                .lock()
                .map_err(|_| BackendError::Io("audio seat mutex poisoned".into()))?;
            guard.remove(&seat);
            self.create_sinks && guard.is_empty()
        };
        if should_cleanup {
            cleanup_sinks(Some(&self.slug));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AudioSinkEntry {
    pub name: String,
    pub desc: String,
}

pub fn list_sinks() -> Vec<AudioSinkEntry> {
    if which("pactl").is_none() {
        return Vec::new();
    }
    let Ok(out) = Command::new("pactl")
        .args(["-f", "json", "list", "sinks"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(Value::Array(items)) = serde_json::from_slice(&out.stdout) else {
        return Vec::new();
    };
    let mut sinks = Vec::new();
    for item in items {
        if let Some(obj) = item.as_object()
            && let Some(name) = obj.get("name").and_then(|v| v.as_str())
        {
            let desc = obj
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or(name)
                .to_string();
            sinks.push(AudioSinkEntry {
                name: name.to_string(),
                desc,
            });
        }
    }
    sinks
}

pub fn sink_exists(name: &str) -> bool {
    list_sinks().iter().any(|s| s.name == name)
}

fn default_sink() -> String {
    if which("pactl").is_none() {
        return String::new();
    }
    Command::new("pactl")
        .arg("get-default-sink")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn record_module(slug: &str, mid: &str) {
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    let fp = sdir.join(format!("audio-{slug}.modules"));
    let Ok(lock_file) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .custom_flags(OFlag::O_NOFOLLOW.bits())
        .mode(0o600)
        .open(&fp)
    else {
        return;
    };
    let Ok(_guard) = Flock::lock(lock_file, FlockArg::LockExclusive) else {
        return;
    };
    if let Ok(mut f) = OpenOptions::new()
        .append(true)
        .custom_flags(OFlag::O_NOFOLLOW.bits())
        .open(&fp)
    {
        let _ = writeln!(f, "{mid}");
    }
}

pub fn create_split_sink(slug: &str, slot: u32, mode: &str, master: &str) -> Result<String, String> {
    if !valid_slug(slug) || !(1..=4).contains(&slot) {
        return Err(format!("Invalid slug or slot: {slug:?}, {slot}"));
    }
    if which("pactl").is_none() {
        return Ok(String::new());
    }
    let mode = mode.trim();
    let mode = if mode.is_empty() { "null" } else { mode };
    if !matches!(mode, "null" | "left" | "right") {
        return Ok(if sink_exists(mode) {
            mode.to_string()
        } else {
            String::new()
        });
    }
    let safe_slug: String = slug
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    let sname = format!("split_{safe_slug}_p{slot}");
    if sink_exists(&sname) {
        return Ok(sname);
    }
    let base_desc = format!("SplitGames_{safe_slug}_P{slot}");
    let tries: Vec<Vec<String>> = if mode == "null" {
        vec![vec![
            "load-module".into(),
            "module-null-sink".into(),
            format!("sink_name={sname}"),
            format!("sink_properties=device.description={base_desc}"),
        ]]
    } else {
        let mst = if master.trim().is_empty() {
            default_sink()
        } else {
            match validate_sink_target(master) {
                Ok(v) => v,
                Err(e) => return Err(e.to_string()),
            }
        };
        if mst.is_empty() {
            return Ok(String::new());
        }
        let side = if mode == "left" {
            "front-left"
        } else {
            "front-right"
        };
        let desc = format!("{base_desc}_{}", mode.to_ascii_uppercase());
        vec![
            vec![
                "load-module".into(),
                "module-remap-sink".into(),
                format!("sink_name={sname}"),
                format!("master={mst}"),
                "channels=2".into(),
                "channel_map=front-left,front-right".into(),
                format!("master_channel_map={side},{side}"),
                "remix=no".into(),
                format!("sink_properties=device.description={desc}"),
            ],
            vec![
                "load-module".into(),
                "module-remap-sink".into(),
                format!("sink_name={sname}"),
                format!("master={mst}"),
                "channels=1".into(),
                "channel_map=mono".into(),
                format!("master_channel_map={side}"),
                "remix=yes".into(),
                format!("sink_properties=device.description={desc}"),
            ],
        ]
    };

    for args in tries {
        let Ok(out) = Command::new("pactl").args(&args).output() else {
            continue;
        };
        let mid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if out.status.success() && !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_digit()) {
            record_module(slug, &mid);
            return Ok(sname);
        }
    }
    Ok(String::new())
}

/// True only if `pactl list modules` shows `mid` with a SplitGames
/// sink_name/description; a recycled ID owned by another app must not
/// be unloaded.
pub fn module_is_ours(list_output: &str, mid: &str) -> bool {
    let mut in_block = false;
    for line in list_output.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Module #") {
            in_block = rest.split_whitespace().next() == Some(mid);
            continue;
        }
        if in_block
            && (t.contains("sink_name=split_") || t.contains("device.description=SplitGames_"))
        {
            return true;
        }
        if in_block && t.starts_with("Module #") {
            in_block = false;
        }
    }
    false
}

pub fn cleanup_sinks(slug: Option<&str>) {
    if let Some(s) = slug
        && !valid_slug(s)
    {
        return;
    }
    if which("pactl").is_none() {
        return;
    }
    let sdir = split_run_dir();
    if !sdir.is_dir() {
        return;
    }
    let files: Vec<String> = match slug {
        Some(s) => vec![format!("audio-{s}.modules")],
        None => fs::read_dir(&sdir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("audio-") && n.ends_with(".modules") {
                    Some(n)
                } else {
                    None
                }
            })
            .collect(),
    };
    for fnm in files {
        let fp = sdir.join(&fnm);
        let Ok(meta) = fs::symlink_metadata(&fp) else {
            continue;
        };
        if !meta.is_file() || meta.file_type().is_symlink() {
            continue;
        }
        // Hold the same exclusive flock as record_module() while reading
        // and rewriting, so a concurrent record cannot be lost.
        let Ok(mut file) = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(OFlag::O_NOFOLLOW.bits())
            .open(&fp)
        else {
            continue;
        };
        let Ok(clone) = file.try_clone() else { continue };
        let Ok(_guard) = Flock::lock(clone, FlockArg::LockExclusive) else {
            continue;
        };
        let mut content = String::new();
        if std::io::Read::read_to_string(&mut file, &mut content).is_err() {
            continue;
        }
        let mut failed: Vec<String> = Vec::new();
        let module_list = Command::new("pactl")
            .args(["list", "modules"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        for ln in content.lines() {
            let mid = ln.trim();
            if !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_digit()) {
                let owned = module_list
                    .as_ref()
                    .map(|list| module_is_ours(list, mid))
                    .unwrap_or(false);
                let ok = owned
                    && Command::new("pactl")
                        .args(["unload-module", mid])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success());
                if !ok {
                    failed.push(mid.to_owned());
                }
            }
        }
        if failed.is_empty() {
            drop(file);
            let _ = fs::remove_file(&fp);
        } else {
            // Rewrite atomically under the lock: only failed IDs remain.
            use std::io::Seek;
            let _ = file.seek(std::io::SeekFrom::Start(0));
            let _ = file.set_len(0);
            for mid in &failed {
                let _ = writeln!(file, "{mid}");
            }
        }
    }
}

pub fn cli_main(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("--list");
    match cmd {
        "-h" | "--help" => {
            println!(
                "Usage: split-audio --list | --create <slug> <slot> [null|left|right|<sink>] [master] | --cleanup [slug]"
            );
            0
        }
        "--list" => {
            let json = serde_json::to_string(&list_sinks()).unwrap_or_else(|_| "[]".into());
            println!("{json}");
            0
        }
        "--cleanup" => {
            cleanup_sinks(args.get(1).map(String::as_str));
            0
        }
        "--create" if args.len() >= 3 => {
            let Ok(slot) = args[2].parse::<u32>() else {
                return 1;
            };
            let mode = args.get(3).map(String::as_str).unwrap_or("null");
            let master = args.get(4).map(String::as_str).unwrap_or("");
            match create_split_sink(&args[1], slot, mode, master) {
                Ok(sname) => {
                    println!("{sname}");
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_is_ours_matches_only_splitgames_modules() {
        let list = "Module #3\n    Argument: module-null-sink sink_name=split_demo_p1\nModule #4\n    Argument: module-remap-sink sink_name=other\n";
        assert!(module_is_ours(list, "3"));
        assert!(!module_is_ours(list, "4"));
        assert!(!module_is_ours(list, "99"));
        assert!(!module_is_ours("", "3"));
    }

    #[test]
    fn pipewire_version_check_flags_cve_2026_133004() {
        assert_eq!(parse_pipewire_version("Compiled with libpipewire 1.6.11"), Some((1, 6, 11)));
        assert_eq!(parse_pipewire_version("pipewire 1.6.12"), Some((1, 6, 12)));
        let warn = check_pipewire_version_warning(Some("1.6.11")).expect("must warn");
        assert!(warn.contains("CVE-2026-133004"));
        assert!(check_pipewire_version_warning(Some("1.6.12")).is_none());
        assert!(check_pipewire_version_warning(Some("1.7.0")).is_none());
    }

    #[test]
    fn split_audio_backend_policies_isolate_mic_and_avoid_pulse_socket() {
        let rt = PathBuf::from("/run/user/1000");
        let backend = SplitAudioBackend::new("coop-game", rt.clone(), 2)
            .expect("backend")
            .with_pipewire_version(Some("1.6.11".into()));

        // TvBalanced
        let tv = backend
            .configure_seat(1, AudioPolicy::TvBalanced, Some("alsa_output.hdmi"))
            .expect("tv");
        assert!(tv.native_pipewire);
        assert!(tv.mic_isolated);
        assert_eq!(tv.allowed_runtime_sockets, vec![rt.join("pipewire-0")]);
        assert!(tv.masked_runtime_sockets.contains(&rt.join("pulse/native")));
        assert!(tv.unset_env.iter().any(|k| k == "PULSE_SERVER"));
        assert!(tv.unset_env.iter().any(|k| k == "PULSE_SOURCE"));
        assert!(tv.unset_env.iter().any(|k| k == "PIPEWIRE_SOURCE"));
        assert_eq!(tv.env.get("PIPEWIRE_NODE").map(String::as_str), Some("alsa_output.hdmi"));
        assert_eq!(tv.env.get("SPLIT_AUDIO_VOLUME_SCALE").map(String::as_str), Some("0.50"));
        assert!(tv.warnings.iter().any(|w| w.contains("CVE-2026-133004")));

        // PrimarySeatMusicOnly
        let m1 = backend
            .configure_seat(1, AudioPolicy::PrimarySeatMusicOnly, None)
            .expect("m1");
        let m2 = backend
            .configure_seat(2, AudioPolicy::PrimarySeatMusicOnly, None)
            .expect("m2");
        assert_eq!(m1.env.get("SPLIT_AUDIO_MUSIC").map(String::as_str), Some("1"));
        assert_eq!(m2.env.get("SPLIT_AUDIO_MUTE_MUSIC").map(String::as_str), Some("1"));

        // PerSeatHeadset
        let h2 = backend
            .configure_seat(2, AudioPolicy::PerSeatHeadset, None)
            .expect("h2");
        assert_eq!(h2.sink_name.as_deref(), Some("split_coop_game_p2"));
        assert_eq!(h2.env.get("PIPEWIRE_NODE").map(String::as_str), Some("split_coop_game_p2"));

        // PrimaryOnly
        let p2 = backend
            .configure_seat(2, AudioPolicy::PrimaryOnly, None)
            .expect("p2");
        assert_eq!(p2.env.get("SPLIT_AUDIO_MUTED").map(String::as_str), Some("1"));
        assert_eq!(p2.sink_name.as_deref(), Some("auto-null"));

        // Reject invalid sink_target injection
        assert!(backend
            .configure_seat(1, AudioPolicy::TvBalanced, Some("sink;rm -rf /"))
            .is_err());

        backend.release_seat(1).expect("release 1");
        backend.release_seat(2).expect("release 2");
    }
}
