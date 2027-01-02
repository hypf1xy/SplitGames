//! Safe game removal: mount guard, stop, Lutris DB/YAML/.desktop cleanup, gamesaves preservation.

use crate::register::sanitize_desktop_title;
use crate::status::{dir_size, fmt_size};
use crate::stop;
use crate::sysutil::{active_mounts_under, base_dir, home_dir, realpath_lenient, split_run_dir, valid_slug, which};
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

fn list_games(base: &Path) {
    let mut slugs = BTreeSet::new();
    let games_dir = base.join("games");
    if let Ok(rd) = fs::read_dir(&games_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("json")
                && let Some(stem) = p.file_stem().and_then(|x| x.to_str())
            {
                slugs.insert(stem.to_string());
            } else if p.is_dir()
                && let Some(nm) = p.file_name().and_then(|x| x.to_str())
            {
                slugs.insert(nm.to_string());
            }
        }
    }
    if let Ok(rd) = fs::read_dir(base.join("prefixes")) {
        for e in rd.flatten() {
            if e.path().is_dir()
                && let Some(nm) = e.file_name().to_str()
            {
                slugs.insert(nm.to_string());
            }
        }
    }
    if slugs.is_empty() {
        println!("No split-screen games registered.");
        return;
    }
    for sg in slugs {
        let mut sz = dir_size(&games_dir.join(format!("{sg}.json")))
            + dir_size(&games_dir.join(&sg))
            + dir_size(&base.join("prefixes").join(&sg));
        if let Ok(prd) = fs::read_dir(base.join("profiles")) {
            for pe in prd.flatten() {
                sz += dir_size(&pe.path().join("gamesaves").join(&sg));
            }
        }
        println!("  {sg} ({})", fmt_size(sz));
    }
}

fn rm_path(tp: &Path, removed: &mut Vec<String>, freed: &mut u64) {
    let Ok(meta) = fs::symlink_metadata(tp) else {
        return;
    };
    if meta.file_type().is_symlink() || meta.is_file() {
        *freed += dir_size(tp);
        if fs::remove_file(tp).is_ok() {
            removed.push(tp.to_string_lossy().into_owned());
        }
    } else if meta.is_dir() {
        *freed += dir_size(tp);
        if fs::remove_dir_all(tp).is_ok() {
            removed.push(format!("{}/", tp.display()));
        }
    }
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-remove <game-slug> [--delete-saves [--yes]] [--keep-saves] | split-remove --list"
        );
        return if !args.is_empty() && matches!(args[0].as_str(), "-h" | "--help") {
            0
        } else {
            1
        };
    }
    let home = home_dir();
    let base = base_dir();
    if matches!(args[0].as_str(), "--list" | "-l") {
        list_games(&base);
        return 0;
    }

    let raw_arg = args[0].trim();
    if raw_arg.starts_with('-') {
        println!("ERROR: Invalid argument: {raw_arg}");
        return 1;
    }
    let opts = &args[1..];
    for opt in opts {
        if !matches!(opt.as_str(), "--delete-saves" | "--keep-saves" | "--yes") {
            println!("ERROR: Unknown flag: {opt}");
            return 1;
        }
    }
    if opts.iter().any(|a| a == "--delete-saves") && opts.iter().any(|a| a == "--keep-saves") {
        println!("ERROR: --delete-saves and --keep-saves are mutually exclusive.");
        return 1;
    }
    let delete_saves = opts.iter().any(|a| a == "--delete-saves");
    let assume_yes = opts.iter().any(|a| a == "--yes");

    let mut slug = raw_arg.to_string();
    if let Some(stripped) = slug.strip_suffix("-split-screen")
        && !base.join("games").join(format!("{slug}.json")).exists()
    {
        slug = stripped.to_string();
    }
    if !valid_slug(&slug) {
        println!("ERROR: Invalid game slug: {raw_arg}");
        return 1;
    }

    let base_real = realpath_lenient(&base);
    let tmp_slug = base.join("tmp").join(&slug);
    for sub in [
        base.join("games").join(&slug),
        base.join("prefixes").join(&slug),
        tmp_slug.clone(),
    ] {
        if !realpath_lenient(&sub).starts_with(&base_real) {
            println!("ERROR: Target path outside allowed directory: {}", sub.display());
            return 1;
        }
    }

    // In-process stop (no subprocess fork). Abort removal on stop
    // failure: deleting a prefix while it may still be launching/running
    // would corrupt the live session.
    let stop_rc = stop::cli_main(std::slice::from_ref(&slug));
    if stop_rc != 0 {
        println!("[split-remove] ERROR: stop returned exit code {stop_rc} for {slug}; removal aborted.");
        return 1;
    }

    let still_mnt = active_mounts_under(&tmp_slug);
    if !still_mnt.is_empty() {
        println!("ERROR: Active mount remains; removal aborted: {still_mnt:?}");
        return 1;
    }

    let mut removed = Vec::new();
    let mut freed = 0u64;

    let cfg_json = base.join("games").join(format!("{slug}.json"));
    let title_desk = if cfg_json.is_file() {
        fs::read(&cfg_json)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
            .filter(|n| !n.is_empty())
            .map(|jn| format!("{}.desktop", sanitize_desktop_title(&format!("{jn} (Split-Screen)"))))
    } else {
        None
    };

    let lslug = format!("{slug}-split-screen");
    let db_path = home.join(".local/share/lutris/pga.db");
    let lutris_games = home.join(".local/share/lutris/games");
    if db_path.is_file()
        && let Ok(con) = Connection::open(&db_path)
    {
        let _ = con.busy_timeout(Duration::from_secs(10));
        if !con.execute("BEGIN", params![]).is_ok() {
            // BEGIN failure: abort the whole Lutris section (no deletes).
            return 1;
        }
        let mut rows = Vec::new();
        if let Ok(mut stmt) = con.prepare("SELECT id, configpath FROM games WHERE slug = ?1")
            && let Ok(iter) = stmt.query_map(params![lslug], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
            })
        {
            for r in iter.flatten() {
                rows.push(r);
            }
        }
        let begin_ok = true;
        if !begin_ok {
            // BEGIN failure: abort the whole Lutris section (no deletes).
        } else {
        let mut pending_yml: Vec<PathBuf> = Vec::new();
        let mut all_ok = true;
        for (gid, cfgname) in &rows {
            if let Some(cn) = cfgname.as_ref().filter(|s| {
                !s.is_empty()
                    && !s.contains('/')
                    && !s.contains('\\')
                    && !s.contains('\0')
                    && !s.contains("..")
                    && !s.starts_with('.')
            }) {
                for yml in [
                    lutris_games.join(format!("{cn}.yml")),
                    lutris_games.join(format!("{cn}.yml.bak")),
                ] {
                    if yml.exists() || fs::symlink_metadata(&yml).is_ok() {
                        pending_yml.push(yml);
                    }
                }
            }
            let ok1 = con.execute("DELETE FROM games_categories WHERE game_id = ?1", params![*gid]).is_ok();
            let ok2 = con.execute("DELETE FROM games WHERE id = ?1", params![*gid]).is_ok();
            if ok1 && ok2 {
                removed.push(format!("lutris-db:id={gid} ({lslug})"));
            } else {
                all_ok = false;
            }
        }
        if all_ok && con.execute("COMMIT", params![]).is_ok() {
            // YAML files are deleted only after a successful COMMIT.
            for yml in pending_yml {
                rm_path(&yml, &mut removed, &mut freed);
            }
        } else {
            let _ = con.execute("ROLLBACK", params![]);
            // Do not claim DB rows removed if the transaction rolled back.
            removed.retain(|r| !r.starts_with("lutris-db:"));
        }
        }
    }

    if let Ok(re_yml) = Regex::new(&format!(r"^{}-[0-9]+\.yml$", regex::escape(&lslug)))
        && let Ok(rd) = fs::read_dir(&lutris_games)
    {
        for e in rd.flatten() {
            let nm = e.file_name().to_string_lossy().into_owned();
            if re_yml.is_match(&nm) {
                rm_path(&e.path(), &mut removed, &mut freed);
            }
        }
    }

    let apps_dir = home.join(".local/share/applications");
    let mut ddirs = BTreeSet::new();
    ddirs.insert(apps_dir.clone());
    ddirs.insert(home.join("Masaüstü"));
    ddirs.insert(home.join("Desktop"));
    if let Ok(out) = Command::new("xdg-user-dir")
        .arg("DESKTOP")
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            ddirs.insert(PathBuf::from(s));
        }
    }

    let mut desk_cands = vec![apps_dir.join(format!("split-{slug}.desktop"))];
    let exec_re = Regex::new(&format!(r"^Exec=.*split-run[ ]+{}(?:[ ]|$)", regex::escape(&slug)))
        .expect("regex");
    let lutris_desk_pref = format!("net.lutris.{lslug}-");
    for ddir in &ddirs {
        if !ddir.is_dir() {
            continue;
        }
        if let Ok(rd) = fs::read_dir(ddir) {
            for e in rd.flatten() {
                let p = e.path();
                let nm = e.file_name().to_string_lossy().into_owned();
                if nm.starts_with(&lutris_desk_pref) && nm.ends_with(".desktop") {
                    desk_cands.push(p);
                } else if ddir != &apps_dir
                    && nm.ends_with(".desktop")
                    && let Ok(txt) = fs::read_to_string(&p)
                    && txt.lines().any(|ln| exec_re.is_match(ln.trim()))
                {
                    desk_cands.push(p);
                }
            }
        }
        if ddir != &apps_dir {
            desk_cands.push(ddir.join(format!("split-{slug}.desktop")));
            if let Some(ref td) = title_desk {
                desk_cands.push(ddir.join(td));
            }
        }
    }

    let real_ddirs: Vec<PathBuf> = ddirs
        .iter()
        .filter(|d| d.is_dir())
        .map(|d| realpath_lenient(d))
        .collect();
    let mut seen_d = BTreeSet::new();
    let mut desk_hit = false;
    for dp in desk_cands {
        if !seen_d.insert(dp.clone()) {
            continue;
        }
        if fs::symlink_metadata(&dp).is_ok()
            && let Some(parent) = dp.parent()
        {
            let pr = realpath_lenient(parent);
            if real_ddirs.iter().any(|rd| pr.starts_with(rd)) {
                rm_path(&dp, &mut removed, &mut freed);
                desk_hit = true;
            }
        }
    }
    if desk_hit && which("update-desktop-database").is_some() {
        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    for tp in [
        cfg_json,
        base.join("games").join(&slug),
        base.join("prefixes").join(&slug),
        tmp_slug,
    ] {
        if fs::symlink_metadata(&tp).is_ok() {
            rm_path(&tp, &mut removed, &mut freed);
        }
    }

    let mut save_dirs = Vec::new();
    if let Ok(prd) = fs::read_dir(base.join("profiles")) {
        for pe in prd.flatten() {
            let gs = pe.path().join("gamesaves").join(&slug);
            if gs.exists() || fs::symlink_metadata(&gs).is_ok() {
                save_dirs.push(gs);
            }
        }
    }
    save_dirs.sort();
    if !save_dirs.is_empty() {
        if delete_saves {
            let confirmed = if assume_yes {
                true
            } else {
                print!(
                    "Permanently delete {slug} overlay saves (gamesaves, {} folder(s))? (windata/ AppData preserved) [y/N]: ",
                    save_dirs.len()
                );
                let _ = io::stdout().flush();
                let mut line = String::new();
                io::stdin().read_line(&mut line).is_ok()
                    && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
            };
            if confirmed {
                for gs in &save_dirs {
                    if realpath_lenient(gs).starts_with(&base_real) {
                        rm_path(gs, &mut removed, &mut freed);
                    }
                }
            } else {
                println!("[split-remove] Save deletion cancelled; kept: {save_dirs:?}");
            }
        } else {
            let sv_sz: u64 = save_dirs.iter().map(|p| dir_size(p)).sum();
            println!(
                "[split-remove] Overlay saves (gamesaves) kept ({}). Pass --delete-saves to remove them. (windata/ AppData unaffected.)",
                fmt_size(sv_sz)
            );
        }
    }

    let sdir = split_run_dir();
    if sdir.is_dir() {
        let esc = regex::escape(&slug);
        let inst_re = Regex::new(&format!(r"^(inst|env|userns)-{esc}-[0-9]+\.json$")).ok();
        let sess_re = Regex::new(&format!(r"^{esc}\.(session|reaper\.pid|p[1-4]\.log|reaper\.log)$")).ok();
        let cold_re = Regex::new(&format!(r"^coldclient-{esc}-[0-9]+\.ini$")).ok();
        let gspid_re = Regex::new(&format!(r"^(gspid|scope)-{esc}-[0-9]+$")).ok();
        let ct_re = Regex::new(&format!(r"^(cc|tmp|rt|mh)-{esc}-[0-9]+$")).ok();
        if let Ok(rd) = fs::read_dir(&sdir) {
            for e in rd.flatten() {
                let fp = e.path();
                let fnm = e.file_name().to_string_lossy().into_owned();
                let Ok(meta) = fs::symlink_metadata(&fp) else {
                    continue;
                };
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    if ct_re.as_ref().is_some_and(|re| re.is_match(&fnm)) {
                        rm_path(&fp, &mut removed, &mut freed);
                    }
                    continue;
                }
                if sess_re.as_ref().is_some_and(|re| re.is_match(&fnm))
                    || inst_re.as_ref().is_some_and(|re| re.is_match(&fnm))
                    || cold_re.as_ref().is_some_and(|re| re.is_match(&fnm))
                    || gspid_re.as_ref().is_some_and(|re| re.is_match(&fnm))
                {
                    rm_path(&fp, &mut removed, &mut freed);
                } else if (fnm.starts_with("inst-") || fnm.starts_with("env-"))
                    && fnm.ends_with(".json")
                    && meta.is_file()
                    && meta.len() <= 64 * 1024
                    && let Ok(raw) = std::fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
                        .open(&fp)
                        .and_then(|mut f| {
                            let mut buf = Vec::new();
                            std::io::Read::read_to_end(&mut f, &mut buf).map(|_| buf)
                        })
                    && let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&raw)
                {
                    let matches_game = map.get("SPLIT_GAME").and_then(Value::as_str) == Some(slug.as_str())
                        || map
                            .get("env")
                            .and_then(Value::as_object)
                            .and_then(|env| env.get("SPLIT_GAME"))
                            .and_then(Value::as_str)
                            == Some(slug.as_str());
                    if matches_game {
                        rm_path(&fp, &mut removed, &mut freed);
                    }
                }
            }
        }
    }

    // Clean up per-slug runtime leftovers (audio record + stop lock).
    for leftover in [
        sdir.join(format!("audio-{slug}.modules")),
        sdir.join(format!("{slug}.lock")),
    ] {
        if fs::symlink_metadata(&leftover).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
            rm_path(&leftover, &mut removed, &mut freed);
        }
    }
    if removed.is_empty() {
        println!("WARN: Nothing found to remove for {slug}.");
        return 1;
    }

    println!("[split-remove] Removed {slug} ({} freed):", fmt_size(freed));
    for item in removed {
        println!("  - {item}");
    }
    if Command::new("pgrep")
        .args(["-x", "lutris"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        println!("Note: Restart Lutris if it is open to refresh its list.");
    }
    0
}
