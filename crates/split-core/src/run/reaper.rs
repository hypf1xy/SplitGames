use super::*;

pub(super) static TERM_REQUESTED: AtomicBool = AtomicBool::new(false);

pub(super) extern "C" fn handle_wait_sig(_: libc_int) {
    TERM_REQUESTED.store(true, Ordering::SeqCst);
}

#[allow(non_camel_case_types)]
type libc_int = std::ffi::c_int;

pub(super) fn run_reaper(
    slug: &str,
    exe_name: &str,
    sid: &str,
    use_gs: bool,
    native: bool,
    exp_players: usize,
    mut init_gs: usize,
) {
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    let sess_file = sdir.join(format!("{slug}.session"));
    let rpid_file = sdir.join(format!("{slug}.reaper.pid"));
    let mypid_s = getpid().as_raw().to_string();
    let _ = write_atomic(&rpid_file, mypid_s.as_bytes(), 0o600);

    let mut late_done = !use_gs || exp_players == 0 || init_gs >= exp_players;
    let late_dl = Instant::now() + Duration::from_secs(60);

    let mut try_sync_late = || {
        if late_done {
            return;
        }
        let mut cur = Vec::new();
        for sl_i in 1..=exp_players {
            let gf = sdir.join(format!("gspid-{slug}-{sl_i}"));
            if let Ok(txt) = fs::read_to_string(&gf) {
                let v = txt.trim();
                if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                    cur.push(v.to_string());
                }
            }
        }
        if cur.len() > init_gs && (cur.len() >= exp_players || Instant::now() >= late_dl) {
            let mut vert = true;
            let mut fspl = false;
            let mut lm_l = "auto".to_string();
            let mut dv_l = 0i64;
            let mut pm_l: Vec<i64> = Vec::new();
            let mut hp_l = false;
            let mut wm_l = "auto".to_string();

            // Prefer a per-game tile_state so concurrent games do not
            // overwrite each other's layout; fall back to the legacy global.
            let st_p = {
                let per_game = sdir.join(format!("tile_state-{slug}.json"));
                if per_game.is_file() {
                    per_game
                } else {
                    sdir.join("tile_state.json")
                }
            };
            if let Ok(raw) = fs::read_to_string(&st_p)
                && let Ok(st) = serde_json::from_str::<Value>(&raw)
            {
                vert = st.get("vertical").and_then(Value::as_bool).unwrap_or(true);
                fspl = st
                    .get("force_split")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                lm_l = st
                    .get("layout_mode")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
                dv_l = st.get("divider_px").and_then(Value::as_i64).unwrap_or(0);
                if let Some(arr) = st.get("player_monitors").and_then(Value::as_array) {
                    pm_l = arr.iter().filter_map(Value::as_i64).collect();
                }
                hp_l = st
                    .get("hide_panels")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                wm_l = st
                    .get("wm_backend")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
            } else if let Ok(raw) =
                fs::read_to_string(base_dir().join("games").join(format!("{slug}.json")))
                && let Ok(cg) = serde_json::from_str::<Value>(&raw)
            {
                vert = cg
                    .get("vertical_2p")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                fspl = cg
                    .get("single_monitor_split")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                lm_l = cg
                    .get("layout_mode")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
                dv_l = cg.get("divider_px").and_then(Value::as_i64).unwrap_or(0);
                if let Some(arr) = cg.get("player_monitors").and_then(Value::as_array) {
                    pm_l = arr.iter().filter_map(Value::as_i64).collect();
                }
                hp_l = cg
                    .get("hide_panels")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                wm_l = cg
                    .get("wm_backend")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string();
            }

            let mut targs = vec![
                "--players".into(),
                exp_players.to_string(),
                if vert { "--vertical" } else { "--horizontal" }.into(),
                "--pids".into(),
                cur.join(","),
            ];
            if fspl {
                targs.push("--split".into());
            }
            if matches!(lm_l.as_str(), "3x1" | "1x3") {
                targs.extend(["--layout-mode".into(), lm_l]);
            }
            if dv_l > 0 {
                targs.extend(["--divider".into(), dv_l.min(16).to_string()]);
            }
            if !pm_l.is_empty() {
                targs.extend([
                    "--player-monitors".into(),
                    pm_l.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                ]);
            }
            if hp_l {
                targs.push("--hide-panels".into());
            }
            if matches!(wm_l.as_str(), "kwin" | "hyprland" | "niri") {
                targs.extend(["--wm".into(), wm_l]);
            }
            if tile::cli_main(&targs) != 0 {
                eprintln!("[split-reaper] late tile sync failed for {slug}");
            }
            init_gs = cur.len();
            if cur.len() >= exp_players || Instant::now() >= late_dl {
                late_done = true;
            }
        }
    };

    let mut seen = false;
    let mut seen_gs = false;
    for idx in 0..150 {
        if TERM_REQUESTED.load(Ordering::SeqCst) {
            break;
        }
        if read_session_sid(&sess_file).as_deref() != Some(sid) {
            cleanup_rpid(&rpid_file, &mypid_s);
            return;
        }
        let (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt) = session_counts(slug, exe_name);
        if gs_cnt > 0 {
            seen_gs = true;
        }
        try_sync_late();
        if g_cnt > 0 || (native && app_cnt > 0) || (idx >= 5 && umu_cnt > 0) {
            seen = true;
            break;
        }
        if idx >= (if native { 6 } else { 12 }) && w_cnt == 0 {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }

    while !TERM_REQUESTED.load(Ordering::SeqCst) {
        if read_session_sid(&sess_file).as_deref() != Some(sid) {
            cleanup_rpid(&rpid_file, &mypid_s);
            return;
        }
        let (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt) = session_counts(slug, exe_name);
        if gs_cnt > 0 {
            seen_gs = true;
        }
        try_sync_late();
        if seen {
            if native {
                if g_cnt == 0 && app_cnt == 0 {
                    break;
                }
            } else if g_cnt == 0 && umu_cnt == 0 {
                break;
            }
            if use_gs && seen_gs && gs_cnt == 0 {
                break;
            }
        } else {
            if g_cnt > 0 || if native { app_cnt > 0 } else { umu_cnt > 0 } {
                seen = true;
                continue;
            }
            if w_cnt == 0 {
                break;
            }
        }
        thread::sleep(Duration::from_secs(2));
    }

    if TERM_REQUESTED.load(Ordering::SeqCst) {
        if read_session_sid(&sess_file).as_deref() == Some(sid) {
            let _ = stop::stop_game_checked(slug, true, sid);
        }
        cleanup_rpid(&rpid_file, &mypid_s);
        return;
    }

    thread::sleep(Duration::from_secs(3));
    if read_session_sid(&sess_file).as_deref() == Some(sid) {
        let (g_cnt, umu_cnt, gs_cnt, w_cnt, app_cnt) = session_counts(slug, exe_name);
        let live_cnt = if native {
            g_cnt + app_cnt
        } else {
            g_cnt + umu_cnt
        };
        if live_cnt == 0 || (!seen && w_cnt == 0) || (use_gs && seen_gs && gs_cnt == 0) {
            let _ = stop::stop_game_checked(slug, true, sid);
        }
    }
    cleanup_rpid(&rpid_file, &mypid_s);
}

fn cleanup_rpid(rpid_file: &Path, mypid_s: &str) {
    if fs::read_to_string(rpid_file)
        .map(|s| s.trim() == mypid_s)
        .unwrap_or(false)
    {
        let _ = fs::remove_file(rpid_file);
    }
}
