//! Per-player PipeWire/PulseAudio sink helper (`split-audio`).

use crate::sysutil::{ensure_dir_0700, split_run_dir, valid_slug, which};
use serde::Serialize;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::process::{Command, Stdio};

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
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(fp) {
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
            master.trim().to_string()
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
        if let Ok(content) = fs::read_to_string(&fp) {
            for ln in content.lines() {
                let mid = ln.trim();
                if !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_digit()) {
                    let _ = Command::new("pactl")
                        .args(["unload-module", mid])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            }
        }
        let _ = fs::remove_file(&fp);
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
