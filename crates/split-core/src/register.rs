//! Lutris pga.db upsert, YAML, XDG .desktop entry, and desktop shortcut registration.

use crate::atomic::unix_timestamp;
use crate::sysutil::{base_dir, home_dir, resolve_persistent_tool, valid_slug, which, write_atomic};
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// POSIX single-quote escaping matching Python `shlex.quote`.
pub(crate) fn shlex_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'@' | b'%' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'-'))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

pub(crate) fn sanitize_desktop_title(title: &str) -> String {
    let re = Regex::new(r"[/\\\x00-\x1f]+").expect("regex");
    let cleaned = re
        .replace_all(title, "_")
        .trim_matches(|c| c == ' ' || c == '.')
        .replace("..", "_");
    if cleaned.is_empty() {
        "Split-Screen".to_string()
    } else {
        cleaned
    }
}

fn find_icon_for_slug(home: &Path, slug: &str, lutris_slug: Option<&str>) -> String {
    let size_re = Regex::new(r"/([0-9]+)x([0-9]+)/").expect("regex");
    let mut slugs = vec![slug.to_string()];
    if let Some(ls) = lutris_slug
        && !ls.is_empty()
        && ls != slug
    {
        slugs.push(ls.to_string());
    }

    for isg in slugs {
        // 1) ~/.local/share/icons/hicolor/*/apps/lutris_<isg>.*
        let hicolor = home.join(".local/share/icons/hicolor");
        let mut hits: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = fs::read_dir(&hicolor) {
            let pref = format!("lutris_{isg}.");
            for entry in rd.flatten() {
                let apps = entry.path().join("apps");
                if let Ok(ard) = fs::read_dir(&apps) {
                    for f in ard.flatten() {
                        let name = f.file_name().to_string_lossy().into_owned();
                        if name.starts_with(&pref) {
                            hits.push(f.path());
                        }
                    }
                }
            }
        }
        if !hits.is_empty() {
            hits.sort_by_key(|p| {
                let s = p.to_string_lossy().into_owned();
                if let Some(caps) = size_re.captures(&s) {
                    let w = caps[1].parse::<u64>().unwrap_or(0);
                    let h = caps[2].parse::<u64>().unwrap_or(0);
                    (1u8, w.saturating_mul(h), s)
                } else if s.contains("/scalable/") {
                    (2u8, 0u64, s)
                } else {
                    (0u8, 0u64, s)
                }
            });
            return hits.pop().unwrap().to_string_lossy().into_owned();
        }
        // 2) ~/.local/share/lutris/icons/<isg>.*
        let licons = home.join(".local/share/lutris/icons");
        let mut lhits: Vec<PathBuf> = Vec::new();
        let pref = format!("{isg}.");
        if let Ok(rd) = fs::read_dir(&licons) {
            for f in rd.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if name.starts_with(&pref) {
                    lhits.push(f.path());
                }
            }
        }
        if !lhits.is_empty() {
            lhits.sort();
            return lhits.pop().unwrap().to_string_lossy().into_owned();
        }
    }
    "input-gaming".to_string()
}

pub fn register_game(slug: &str, no_desktop: bool) -> Result<(), String> {
    if !valid_slug(slug) {
        return Err(format!("ERROR: Invalid game slug: {slug}"));
    }
    let home = home_dir();
    let base = base_dir();
    let cfg_path = base.join("games").join(format!("{slug}.json"));
    if !cfg_path.is_file() {
        return Err(format!("ERROR: {} not found.", cfg_path.display()));
    }
    let raw = fs::read(&cfg_path).map_err(|e| e.to_string())?;
    let cfg: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let gname = cfg
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(slug);
    let title = format!("{gname} (Split-Screen)");
    let lslug = format!("{slug}-split-screen");
    let icon = find_icon_for_slug(&home, slug, cfg.get("lutris_slug").and_then(Value::as_str))
        .replace(['\r', '\n', '\0'], " ");

    let db_path = home.join(".local/share/lutris/pga.db");
    let run_bin = resolve_persistent_tool("split-run");
    let tile_bin = resolve_persistent_tool("split-tile");
    let q_slug = shlex_quote(slug);
    let mut yml_path: Option<PathBuf> = None;
    let mut lutris_ready = false;
    if db_path.is_file() {
        lutris_ready = true;
        let games_dir = home.join(".local/share/lutris/games");
    fs::create_dir_all(&games_dir).map_err(|e| e.to_string())?;

    let con = Connection::open(&db_path).map_err(|e| format!("Lutris DB error: {e}"))?;
    con.busy_timeout(Duration::from_secs(10))
        .map_err(|e| e.to_string())?;

    let existing: Option<(i64, String, String)> = con
        .query_row(
            "SELECT id, configpath, name FROM games WHERE slug = ?1",
            params![lslug],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    let (_gid, cfgname) = if let Some((id, cp, old_name)) = existing {
        if old_name != title {
            con.execute(
                "UPDATE games SET name = ?1 WHERE id = ?2",
                params![title, id],
            )
            .map_err(|e| e.to_string())?;
        }
        (id, cp)
    } else {
        let ts = unix_timestamp() as i64;
        let cp = format!("{lslug}-{ts}");
        con.execute(
            "INSERT INTO games (name, sortname, slug, platform, runner, directory, installed, installed_at, configpath, has_custom_banner, has_custom_icon, has_custom_coverart_big, playtime) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![title, "", lslug, "Linux", "linux", "", 1i64, ts, cp, 0i64, 0i64, 0i64, 0.0f64],
        )
        .map_err(|e| e.to_string())?;
        let id: i64 = con.last_insert_rowid();
        (id, cp)
    };

    let run_exe_yaml = yaml_single_quote(&run_bin.display().to_string());
    let yml_path_inner = games_dir.join(format!("{cfgname}.yml"));
    let yml = format!(
        "game:\n  args: {q_slug} --wait\n  exe: {run_exe_yaml}\nsystem:\n  disable_runtime: true\n  gamemode: false\n  mangohud: false\n"
    );
    write_atomic(&yml_path_inner, yml.as_bytes(), 0o644).map_err(|e| e.to_string())?;
        yml_path = Some(yml_path_inner);
    } else {
        eprintln!("[split-register] WARN: Lutris database not found at {}; desktop entry still created.", db_path.display());
    }

    let apps_dir = home.join(".local/share/applications");
    fs::create_dir_all(&apps_dir).map_err(|e| e.to_string())?;
    let desk_path = apps_dir.join(format!("split-{slug}.desktop"));
    let xdg_quote_exec = |s: String| -> String {
        format!(
            "\"{}\"",
            s.replace(['\r', '\n'], "")
                .replace('\\', "\\\\\\\\")
                .replace('"', "\\\\\"")
                .replace('$', "\\\\$")
                .replace('`', "\\\\`")
                .replace('%', "%%")
        )
    };
    let rb = xdg_quote_exec(run_bin.display().to_string());
    let tb = xdg_quote_exec(tile_bin.display().to_string());
    let desk = [
        "[Desktop Entry]".to_string(),
        "Type=Application".to_string(),
        format!("Name={}", title.replace(['\r', '\n'], " ")),
        "Comment=Split-Screen (split-run)".to_string(),
        format!("Exec={rb} {q_slug}"),
        format!("Icon={icon}"),
        "Terminal=false".to_string(),
        "StartupNotify=false".to_string(),
        "Categories=Game;".to_string(),
        "Actions=P3;Horiz;Vert;SwapPads;TileSwap;Stop;".to_string(),
        String::new(),
        "[Desktop Action P3]".to_string(),
        "Name=3 Players (--players 3)".to_string(),
        format!("Exec={rb} {q_slug} --players 3"),
        "Icon=input-gaming".to_string(),
        String::new(),
        "[Desktop Action Horiz]".to_string(),
        "Name=Top / Bottom (--horizontal)".to_string(),
        format!("Exec={rb} {q_slug} --horizontal"),
        "Icon=view-split-top-bottom".to_string(),
        String::new(),
        "[Desktop Action Vert]".to_string(),
        "Name=Side by Side (--vertical)".to_string(),
        format!("Exec={rb} {q_slug} --vertical"),
        "Icon=view-split-left-right".to_string(),
        String::new(),
        "[Desktop Action SwapPads]".to_string(),
        "Name=Swap Controllers (--swap-pads)".to_string(),
        format!("Exec={rb} {q_slug} --swap-pads"),
        "Icon=input-gaming".to_string(),
        String::new(),
        "[Desktop Action TileSwap]".to_string(),
        "Name=Swap Screens (swap)".to_string(),
        format!("Exec={tb} swap"),
        "Icon=view-split-left-right".to_string(),
        String::new(),
        "[Desktop Action Stop]".to_string(),
        "Name=Stop & Clean (--stop)".to_string(),
        format!("Exec={rb} {q_slug} --stop"),
        "Icon=process-stop".to_string(),
        String::new(),
    ]
    .join("\n");
    write_atomic(&desk_path, desk.as_bytes(), 0o644).map_err(|e| e.to_string())?;

    if which("update-desktop-database").is_some() {
        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    if lutris_ready {
        println!(
            "[split-register] Lutris entry ({}) + {} ready.",
            yml_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            desk_path.display()
        );
    } else {
        println!("[split-register] Desktop entry {} ready (Lutris skipped).", desk_path.display());
    }

    if !no_desktop {
        let xdg_out = Command::new("xdg-user-dir")
            .arg("DESKTOP")
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());
        let mut ddir = xdg_out
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Masaüstü"));
        if !ddir.is_dir() {
            ddir = home.join("Desktop");
        }
        if ddir.is_dir() {
            let safe_t = sanitize_desktop_title(&title);
            let mdesk = ddir.join(format!("{safe_t}.desktop"));
            fs::copy(&desk_path, &mdesk).map_err(|e| e.to_string())?;
            let _ = fs::set_permissions(&mdesk, fs::Permissions::from_mode(0o744));
            println!("[split-register] Desktop shortcut: {}", mdesk.display());
        }
    }
    Ok(())
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("Usage: split-register <game-slug> [--no-desktop]");
        return if args.is_empty() { 1 } else { 0 };
    }
    let slug = &args[0];
    let no_desktop = args[1..].iter().any(|a| a == "--no-desktop");
    match register_game(slug, no_desktop) {
        Ok(()) => 0,
        Err(e) => {
            println!("{e}");
            1
        }
    }
}

fn yaml_single_quote(s: &str) -> String {
    let cleaned = s.replace(['\r', '\n', '\0'], "");
    format!("'{}'", cleaned.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_quote() {
        assert_eq!(sanitize_desktop_title("A/B: C..D\n"), "A_B: C_D_");
        assert_eq!(shlex_quote("dead-island-2"), "dead-island-2");
        assert_eq!(shlex_quote("a b'c"), "'a b'\"'\"'c'");
        assert_eq!(
            yaml_single_quote("/home/user's game/bin\n/split-run"),
            "'/home/user''s game/bin/split-run'"
        );
    }
}
