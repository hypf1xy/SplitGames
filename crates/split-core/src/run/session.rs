use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SessionCounts {
    pub g_cnt: usize,
    pub umu_cnt: usize,
    pub gs_cnt: usize,
    pub w_cnt: usize,
    pub app_cnt: usize,
}

const SKIP_WRAP: &[&str] = &[
    "umu-run",
    "bwrap",
    "gamescope",
    "gamescopereaper",
    "srt-bwrap",
    "pv-adverb",
    "python3",
    "bash",
    "sh",
    "wineserver",
];

const NON_APP: &[&str] = &[
    "gamescope",
    "gamescopereaper",
    "bwrap",
    "srt-bwrap",
    "pv-adverb",
    "wineserver",
    "sudo",
    "split-netexec",
    "split-wrap",
    "fusermount",
    "fusermount3",
    "umu-run",
    "game-performance",
    "systemd-inhibit",
    "powerprofilesctl",
    "tlpctl",
    "dbus-run-session",
    "dbus-daemon",
    "game-performanc",
    "powerprofilesct",
];

const SKIP_SCRIPTS: &[&str] = &[
    "lutris",
    "split-run",
    "split-stop",
    "split-tile",
    "splitgames",
    "split-cli",
    "split-gui-rs",
];

pub(super) fn accumulate_process_counts(
    counts: &mut SessionCounts,
    comm: &str,
    parts: &[String],
    exe_bn: &str,
    target: &str,
    stem15: &str,
) {
    // Deliberately exclude `wineserver` from `w_cnt`: Wine's server daemon often lingers
    // several seconds after the game and wrappers have exited, which would otherwise mask
    // launch failures or delay reaper teardown.
    if !matches!(comm, "wineserver" | "wineserver64") {
        counts.w_cnt += 1;
    }
    if comm == "umu-run" || parts.iter().take(3).any(|a| path_basename(a) == "umu-run") {
        counts.umu_cnt += 1;
    }
    if comm == "gamescope" {
        counts.gs_cnt += 1;
    }
    if !NON_APP.contains(&comm)
        && !parts
            .iter()
            .take(3)
            .any(|a| NON_APP.contains(&path_basename(a)))
    {
        counts.app_cnt += 1;
    }
    if SKIP_WRAP.contains(&comm) {
        if let Some(p1) = parts.get(1) {
            let b1 = path_basename(&p1.replace('\\', "/")).to_string();
            if b1 == target {
                counts.g_cnt += 1;
            }
        }
        return;
    }
    let Some(p0_raw) = parts.first() else {
        return;
    };
    let p0 = p0_raw.replace('\\', "/");
    let arg0 = path_basename(&p0);
    let tok_hit = p0.split_whitespace().any(|tk| path_basename(tk) == target);
    if arg0 == target
        || tok_hit
        || exe_bn == target
        || ((comm == "main thread" || comm == stem15)
            && parts.iter().any(|a| {
                path_basename(a) == target
                    || a.split_whitespace().any(|tk| path_basename(tk) == target)
            }))
    {
        counts.g_cnt += 1;
    }
}

pub(crate) fn tracked_userns_ids(sdir: &Path, slug: &str) -> Vec<(u64, u64)> {
    tracked_userns_ids_for(sdir, Some(slug))
}

pub(crate) fn tracked_userns_ids_for(sdir: &Path, slug: Option<&str>) -> Vec<(u64, u64)> {
    if let Some(s) = slug
        && !valid_slug(s)
    {
        return Vec::new();
    }
    let prefix = match slug {
        Some(s) => format!("userns-{s}-"),
        None => "userns-".to_string(),
    };
    let Ok(rd) = fs::read_dir(sdir) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&prefix).and_then(|s| s.strip_suffix(".json")) else {
            continue;
        };
        let slot_ok = match slug {
            Some(_) => !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()),
            None => rest
                .rsplit_once('-')
                .is_some_and(|(sg, slot)| {
                    crate::sysutil::valid_slug(sg)
                        && !slot.is_empty()
                        && slot.bytes().all(|b| b.is_ascii_digit())
                }),
        };
        if !slot_ok {
            continue;
        }
        match fs::symlink_metadata(entry.path()) {
            Ok(m) if !m.file_type().is_symlink() && m.is_file() && m.len() <= 8192 => {}
            _ => continue,
        }
        // O_NOFOLLOW fd read: a swapped symlink must not be followed.
        let Ok(mut f) = OpenOptions::new()
            .read(true)
            .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
            .open(entry.path())
        else {
            continue;
        };
        let mut raw = String::new();
        if std::io::Read::read_to_string(&mut f, &mut raw).is_err() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if let (Some(dev), Some(ino)) = (
            v.get("userns_dev").and_then(serde_json::Value::as_u64),
            v.get("userns_ino").and_then(serde_json::Value::as_u64),
        ) {
            ids.push((dev, ino));
        }
    }
    ids
}

pub(crate) fn pid_userns_id(pid: i32) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(format!("/proc/{pid}/ns/user")).ok()?;
    Some((meta.dev(), meta.ino()))
}

pub(super) fn session_counts(slug: &str, exe_name: &str) -> (usize, usize, usize, usize, usize) {
    let target = exe_name.to_ascii_lowercase();
    let stem15: String = target.chars().take(15).collect();
    let mut counts = SessionCounts::default();
    let ns_ids = tracked_userns_ids(&split_run_dir(), slug);

    for pid in list_proc_pids() {
        let Some((state, _)) = read_proc_stat_state_ppid(pid) else {
            continue;
        };
        if state == 'Z' {
            continue;
        }
        let Some(raw_parts) = read_proc_cmdline(pid) else {
            continue;
        };
        if raw_parts.is_empty() {
            continue;
        }
        let parts: Vec<String> = raw_parts.into_iter().map(|s| s.to_lowercase()).collect();
        if parts
            .iter()
            .take(4)
            .any(|a| SKIP_SCRIPTS.contains(&path_basename(a)))
        {
            continue;
        }
        let in_tracked_ns = !ns_ids.is_empty()
            && pid_userns_id(pid).is_some_and(|id| ns_ids.contains(&id));
        if !in_tracked_ns {
            let Some(env_map) = read_proc_environ(pid) else {
                continue;
            };
            if env_map.get("SPLIT_SESSION").map(String::as_str) != Some("1")
                || env_map.get("SPLIT_GAME").map(String::as_str) != Some(slug)
            {
                continue;
            }
        }
        let comm = read_proc_comm(pid);
        let exe_bn = fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        accumulate_process_counts(&mut counts, &comm, &parts, &exe_bn, &target, &stem15);
    }
    (
        counts.g_cnt,
        counts.umu_cnt,
        counts.gs_cnt,
        counts.w_cnt,
        counts.app_cnt,
    )
}

pub(super) fn read_session_sid(sess_file: &Path) -> Option<String> {
    fs::read_to_string(sess_file)
        .ok()
        .map(|s| s.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wineserver_does_not_increment_worker_count_while_game_and_wrappers_do() {
        let mut counts = SessionCounts::default();
        let target = "mygame.exe";
        let stem15: String = target.chars().take(15).collect();

        // Lingering wineserver should NOT contribute to w_cnt, app_cnt, or g_cnt.
        accumulate_process_counts(
            &mut counts,
            "wineserver",
            &["/usr/bin/wineserver".into()],
            "wineserver",
            target,
            &stem15,
        );
        assert_eq!(counts, SessionCounts::default());

        // Active gamescope + umu-run should increment gs_cnt, umu_cnt, and w_cnt, but not app_cnt.
        accumulate_process_counts(
            &mut counts,
            "gamescope",
            &["/usr/bin/gamescope".into(), "-f".into()],
            "gamescope",
            target,
            &stem15,
        );
        accumulate_process_counts(
            &mut counts,
            "umu-run",
            &["/usr/bin/umu-run".into(), "/games/mygame.exe".into()],
            "python3",
            target,
            &stem15,
        );
        assert_eq!(counts.gs_cnt, 1);
        assert_eq!(counts.umu_cnt, 1);
        assert_eq!(counts.w_cnt, 2);
        assert_eq!(counts.app_cnt, 0);
        assert_eq!(counts.g_cnt, 1);
    }
}
