use super::*;

pub(super) fn session_counts(slug: &str, exe_name: &str) -> (usize, usize, usize, usize, usize) {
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

    let target = exe_name.to_ascii_lowercase();
    let stem15: String = target.chars().take(15).collect();
    let (mut g_cnt, mut umu_cnt, mut gs_cnt, mut w_cnt, mut app_cnt) = (0, 0, 0, 0, 0);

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
        let Some(env_map) = read_proc_environ(pid) else {
            continue;
        };
        if env_map.get("SPLIT_SESSION").map(String::as_str) != Some("1")
            || env_map.get("SPLIT_GAME").map(String::as_str) != Some(slug)
        {
            continue;
        }
        let comm = read_proc_comm(pid);
        if comm != "wineserver" {
            w_cnt += 1;
        }
        if comm == "umu-run" || parts.iter().take(3).any(|a| path_basename(a) == "umu-run") {
            umu_cnt += 1;
        }
        if comm == "gamescope" {
            gs_cnt += 1;
        }
        if !NON_APP.contains(&comm.as_str())
            && !parts
                .iter()
                .take(3)
                .any(|a| NON_APP.contains(&path_basename(a)))
        {
            app_cnt += 1;
        }
        if SKIP_WRAP.contains(&comm.as_str()) {
            if let Some(p1) = parts.get(1) {
                let b1 = path_basename(&p1.replace('\\', "/")).to_string();
                if b1 == target {
                    g_cnt += 1;
                }
            }
            continue;
        }
        let p0 = parts[0].replace('\\', "/");
        let arg0 = path_basename(&p0);
        let tok_hit = p0.split_whitespace().any(|tk| path_basename(tk) == target);
        let exe_bn = fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if arg0 == target
            || tok_hit
            || exe_bn == target
            || ((comm == "main thread" || comm == stem15)
                && parts.iter().any(|a| a.contains(&target)))
        {
            g_cnt += 1;
        }
    }
    (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt)
}

pub(super) fn read_session_sid(sess_file: &Path) -> Option<String> {
    fs::read_to_string(sess_file)
        .ok()
        .map(|s| s.trim().to_string())
}
