// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline, injectable trace parsers for P3-01.
//!
//! Inputs are *captured* `strace` / `WINEDEBUG` / fanotify text. Nothing here
//! spawns a process, opens a fanotify fd, or launches a game. Real collection
//! backends are traits (`TraceRunner` / `FanotifyBackend`) with fail-closed
//! defaults; this module only turns text into evidence.

use std::path::Path;

use serde::Serialize;

use crate::error::ProbeError;
use crate::static_inspect::StaticInspect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    Game,
    Windata,
    Home,
    Prefix,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PathCategory {
    Save,
    Config,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ObservedPath {
    pub raw: String,
    pub kind: PathKind,
    pub category: PathCategory,
    pub rel_after_marker: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TraceProto {
    Tcp,
    Udp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ObservedPort {
    pub proto: TraceProto,
    pub port: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TraceFacts {
    pub save_paths: Vec<ObservedPath>,
    pub config_paths: Vec<ObservedPath>,
    pub mutexes: Vec<String>,
    pub ports: Vec<ObservedPort>,
    pub anti_tamper_hints: Vec<String>,
}

pub fn classify_path(path: &str, game_root: &Path) -> PathKind {
    if Path::new(path).strip_prefix(game_root).is_ok() {
        return PathKind::Game;
    }
    let lower = path.to_ascii_lowercase();
    if lower.contains("appdata") {
        PathKind::Windata
    } else if lower.contains(".wine") || lower.contains("drive_c") {
        PathKind::Prefix
    } else if lower.contains("/home/") {
        PathKind::Home
    } else {
        PathKind::External
    }
}

fn category_of(path: &str) -> Option<PathCategory> {
    let lower = path.to_ascii_lowercase();
    let ext = lower.rsplit('.').next();
    if matches!(
        ext,
        Some("ini" | "json" | "cfg" | "toml" | "yaml" | "yml" | "vdf" | "xml")
    ) || lower.ends_with(".user.reg") || lower == "user.reg" {
        return Some(PathCategory::Config);
    }
    if lower.contains("save") || lower.contains("profile") {
        return Some(PathCategory::Save);
    }
    None
}

fn rel_after_marker(path: &str, kind: PathKind, game_root: &Path) -> Option<String> {
    let rel = match kind {
        PathKind::Game => Path::new(path)
            .strip_prefix(game_root)
            .ok()
            .and_then(|p| p.to_str())
            .map(str::to_owned),
        PathKind::Windata => {
            let lower = path.to_ascii_lowercase();
            let mut found = None;
            for marker in ["appdata/local/", "appdata/roaming/"] {
                if let Some(idx) = lower.find(marker) {
                    found = Some(path[idx + marker.len()..].to_owned());
                    break;
                }
            }
            found
        }
        PathKind::Home => {
            let idx = path.find("/home/")?;
            let rest = &path[idx + "/home/".len()..];
            let slash = rest.find('/')?;
            Some(rest[slash + 1..].to_owned())
        }
        PathKind::Prefix => {
            let lower = path.to_ascii_lowercase();
            let idx = lower.find("drive_c/")?;
            Some(path[idx + "drive_c/".len()..].to_owned())
        }
        PathKind::External => None,
    }?;
    if rel.is_empty() {
        return None;
    }
    split_handler_spec::validate_safe_rel_path("trace_path", &rel).ok()?;
    Some(rel)
}

fn push_path(facts: &mut TraceFacts, path: &str, game_root: &Path) {
    let Some(category) = category_of(path) else {
        return;
    };
    let kind = classify_path(path, game_root);
    let entry = ObservedPath {
        raw: path.to_owned(),
        kind,
        category,
        rel_after_marker: rel_after_marker(path, kind, game_root),
    };
    let vec = if category == PathCategory::Save {
        &mut facts.save_paths
    } else {
        &mut facts.config_paths
    };
    if !vec.contains(&entry) {
        vec.push(entry);
    }
}

fn first_quoted(line: &str) -> Option<String> {
    let start = line.find('"')?;
    let rest = &line[start + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn parse_htons(line: &str) -> Option<u16> {
    let idx = line.find("htons(")?;
    let rest = &line[idx + "htons(".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u16>().ok()
}

fn parse_port_generic(line: &str) -> Option<(TraceProto, u16)> {
    let proto = if line.contains("SOCK_DGRAM") || line.to_ascii_lowercase().contains("udp") {
        TraceProto::Udp
    } else {
        TraceProto::Tcp
    };
    if let Some(p) = parse_htons(line) {
        return Some((proto, p));
    }
    for marker in ["sin_port", "port"] {
        if let Some(idx) = line.find(marker) {
            let rest = &line[idx + marker.len()..];
            let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(p) = digits.parse::<u16>() && p != 0 {
                return Some((proto, p));
            }
        }
    }
    None
}

fn push_port(facts: &mut TraceFacts, proto: TraceProto, port: u16) {
    if port == 0 {
        return;
    }
    let entry = ObservedPort { proto, port };
    if !facts.ports.contains(&entry) {
        facts.ports.push(entry);
    }
}

fn is_file_syscall(line: &str) -> bool {
    let head = line.split('(').next().unwrap_or("");
    matches!(
        head.trim(),
        "open" | "openat" | "newfstatat" | "access" | "stat" | "lstat" | "readlink"
    )
}

pub fn parse_strace(text: &str, game_root: &Path) -> TraceFacts {
    let mut facts = TraceFacts::default();
    let mut current_proto = TraceProto::Tcp;
    for line in text.lines() {
        if line.contains("socket(AF_INET") || line.contains("socket(AF_INET6") {
            current_proto = if line.contains("SOCK_DGRAM") {
                TraceProto::Udp
            } else {
                TraceProto::Tcp
            };
        }
        if is_file_syscall(line) {
            if let Some(path) = first_quoted(line) {
                push_path(&mut facts, &path, game_root);
            }
        } else if line.contains("bind(") || line.contains("connect(") {
            if let Some(p) = parse_htons(line) {
                push_port(&mut facts, current_proto, p);
            } else if let Some((_, p)) = parse_port_generic(line) {
                push_port(&mut facts, current_proto, p);
            }
        }
    }
    facts.ports.sort();
    facts.save_paths.sort_by(|a, b| a.raw.cmp(&b.raw));
    facts.config_paths.sort_by(|a, b| a.raw.cmp(&b.raw));
    facts
}

pub fn parse_winedebug(text: &str, game_root: &Path) -> TraceFacts {
    let mut facts = TraceFacts::default();
    for raw_line in text.lines() {
        let line = raw_line.trim_start();
        if let Some(rest) = line.strip_prefix("file:") {
            if let Some(path) = first_quoted(rest) {
                push_path(&mut facts, &path, game_root);
            }
        } else if let Some(rest) = line.strip_prefix("sync:") {
            for token in ["CreateMutex", "NtCreateMutex", "CreateNamedPipe"] {
                if let Some(idx) = rest.find(token) {
                    let after = &rest[idx + token.len()..];
                    if let Some(name) = first_quoted(after) {
                        if !facts.mutexes.contains(&name) {
                            facts.mutexes.push(name.clone());
                        }
                        let lower = name.to_ascii_lowercase();
                        if (lower.contains("anticheat")
                            || lower.contains("eac")
                            || lower.contains("battley")
                            || lower.contains("vgk"))
                            && !facts.anti_tamper_hints.contains(&name)
                        {
                            facts.anti_tamper_hints.push(name);
                        }
                    }
                    break;
                }
            }
        } else if let Some(rest) = line.strip_prefix("winsock:")
            && let Some((proto, port)) = parse_port_generic(rest)
        {
            push_port(&mut facts, proto, port);
        }
    }
    facts.ports.sort();
    facts.save_paths.sort_by(|a, b| a.raw.cmp(&b.raw));
    facts.config_paths.sort_by(|a, b| a.raw.cmp(&b.raw));
    facts
}

pub fn parse_fanotify_jsonl(text: &str, game_root: &Path) -> Result<TraceFacts, ProbeError> {
    let mut facts = TraceFacts::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| ProbeError::TraceParse(format!("invalid fanotify JSONL line: {e}")))?;
        let Some(path) = value.get("path").and_then(|v| v.as_str()) else {
            return Err(ProbeError::TraceParse("fanotify line missing \"path\"".to_owned()));
        };
        let mask = value.get("mask").and_then(|v| v.as_str()).unwrap_or("");
        if !mask.is_empty() && !mask.contains("FAN_ACCESS") && !mask.contains("FAN_OPEN") {
            continue;
        }
        push_path(&mut facts, path, game_root);
    }
    facts.ports.sort();
    facts.save_paths.sort_by(|a, b| a.raw.cmp(&b.raw));
    facts.config_paths.sort_by(|a, b| a.raw.cmp(&b.raw));
    Ok(facts)
}

pub fn merge_facts(a: TraceFacts, b: TraceFacts) -> TraceFacts {
    let mut out = TraceFacts::default();
    for p in a.save_paths.into_iter().chain(b.save_paths) {
        if !out.save_paths.contains(&p) {
            out.save_paths.push(p);
        }
    }
    for p in a.config_paths.into_iter().chain(b.config_paths) {
        if !out.config_paths.contains(&p) {
            out.config_paths.push(p);
        }
    }
    for m in a.mutexes.into_iter().chain(b.mutexes) {
        if !out.mutexes.contains(&m) {
            out.mutexes.push(m);
        }
    }
    for p in a.ports.into_iter().chain(b.ports) {
        if !out.ports.contains(&p) {
            out.ports.push(p);
        }
    }
    for h in a.anti_tamper_hints.into_iter().chain(b.anti_tamper_hints) {
        if !out.anti_tamper_hints.contains(&h) {
            out.anti_tamper_hints.push(h);
        }
    }
    out.ports.sort();
    out.save_paths.sort_by(|x, y| x.raw.cmp(&y.raw));
    out.config_paths.sort_by(|x, y| x.raw.cmp(&y.raw));
    out
}

pub fn confidence(static_inspect: Option<&StaticInspect>, facts: &TraceFacts) -> f32 {
    let mut score: f32 = if static_inspect.is_some() { 0.25 } else { 0.1 };
    if let Some(s) = static_inspect {
        if s.engine_guess != crate::static_inspect::EngineGuess::Unknown {
            score += 0.2;
        }
        if !s.sdks.is_empty() {
            score += 0.15;
        }
    }
    if !facts.ports.is_empty() {
        score += 0.15;
    }
    if !facts.save_paths.is_empty() {
        score += 0.1;
    }
    if !facts.config_paths.is_empty() {
        score += 0.1;
    }
    if !facts.mutexes.is_empty() {
        score += 0.05;
    }
    score.min(1.0)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TraceReport {
    pub static_inspect: Option<StaticInspect>,
    pub facts: TraceFacts,
    pub confidence: f32,
    pub anti_cheat_detected: bool,
}

pub fn build_report(static_inspect: Option<StaticInspect>, facts: TraceFacts) -> TraceReport {
    let anti = static_inspect
        .as_ref()
        .is_some_and(|s| !s.anti_cheat_markers.is_empty())
        || !facts.anti_tamper_hints.is_empty();
    let conf = confidence(static_inspect.as_ref(), &facts);
    TraceReport {
        static_inspect,
        facts,
        confidence: conf,
        anti_cheat_detected: anti,
    }
}

/// Real trace collection is intentionally not implemented in v1. The default
/// runner fails closed instead of silently claiming a trace was captured.
pub trait TraceRunner {
    fn collect(&self) -> Result<TraceFacts, ProbeError>;
}

pub struct NoLaunchRunner;

impl TraceRunner for NoLaunchRunner {
    fn collect(&self) -> Result<TraceFacts, ProbeError> {
        Err(ProbeError::TraceParse(
            "real trace collection is not supported in this offline build; provide captured --strace/--winedebug/--fanotify files".to_owned(),
        ))
    }
}

/// fanotify collection needs CAP_FANOTIFY / root; unavailable by default.
pub trait FanotifyBackend {
    fn available(&self) -> bool;
}

pub struct UnavailableFanotify;

impl FanotifyBackend for UnavailableFanotify {
    fn available(&self) -> bool {
        false
    }
}
