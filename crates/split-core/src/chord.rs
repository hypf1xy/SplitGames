//! Non-grabbing controller exit chord daemon (`split-chord`).

use crate::sysutil::{resolve_tool, split_run_dir, valid_evdev_path, valid_slug};
use evdev::{Device, EventSummary, KeyCode};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::fd::AsFd;
use std::process::{Command, Stdio};
use std::time::Instant;

struct WatchDev {
    dev: Device,
    start_held: bool,
    select_held: bool,
    chord_since: Option<Instant>,
}

pub fn run_chord(slug: &str, sid: &str, hold_sec: f64, event_paths: &[String]) {
    let hold_sec = hold_sec.clamp(0.8, 10.0);
    let mut seen = HashSet::new();
    let mut devs = Vec::new();
    for p in event_paths {
        if !valid_evdev_path(p) || !seen.insert(p.clone()) {
            continue;
        }
        // Strictly readonly, non-grabbing open.
        let Ok(file) = OpenOptions::new().read(true).open(p) else {
            continue;
        };
        let Ok(dev) = Device::try_from(file) else {
            continue;
        };
        if dev.set_nonblocking(true).is_err() {
            continue;
        }
        devs.push(WatchDev {
            dev,
            start_held: false,
            select_held: false,
            chord_since: None,
        });
    }
    if devs.is_empty() {
        return;
    }

    let sess_fp = split_run_dir().join(format!("{slug}.session"));
    let stop_bin = resolve_tool("split-stop");
    let timeout = PollTimeout::from(200u16);

    while !devs.is_empty() {
        let cur_sid = match fs::read_to_string(&sess_fp) {
            Ok(s) => s.trim().to_string(),
            Err(_) => return,
        };
        if cur_sid != sid {
            return;
        }

        let ready: Vec<(usize, bool, bool)> = {
            let mut pfds: Vec<PollFd<'_>> = devs
                .iter()
                .map(|w| PollFd::new(w.dev.as_fd(), PollFlags::POLLIN))
                .collect();
            match poll(&mut pfds, timeout) {
                Ok(_) => {}
                Err(nix::errno::Errno::EINTR) => continue,
                Err(_) => break,
            }
            pfds.iter()
                .enumerate()
                .filter_map(|(i, pfd)| {
                    let rev = pfd.revents().unwrap_or(PollFlags::empty());
                    let has_in = rev.contains(PollFlags::POLLIN);
                    let has_hup_err = rev.intersects(
                        PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL,
                    );
                    if has_in || has_hup_err {
                        Some((i, has_in && !rev.contains(PollFlags::POLLNVAL), has_hup_err))
                    } else {
                        None
                    }
                })
                .collect()
        };

        let now = Instant::now();
        let mut dead = Vec::new();
        for (idx, can_read, has_hup_err) in ready {
            if can_read {
                let w = &mut devs[idx];
                match w.dev.fetch_events() {
                    Ok(iter) => {
                        for ev in iter {
                            if let EventSummary::Key(_, code, value) = ev.destructure() {
                                match code {
                                    KeyCode::BTN_START => {
                                        if value == 1 || value == 2 {
                                            w.start_held = true;
                                        } else if value == 0 {
                                            w.start_held = false;
                                        }
                                    }
                                    KeyCode::BTN_SELECT => {
                                        if value == 1 || value == 2 {
                                            w.select_held = true;
                                        } else if value == 0 {
                                            w.select_held = false;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::Interrupted
                        ) => {}
                    Err(_) => {
                        dead.push(idx);
                        continue;
                    }
                }
            }
            if has_hup_err {
                dead.push(idx);
            }
        }
        for idx in dead.into_iter().rev() {
            devs.remove(idx);
        }
        for w in &mut devs {
            if w.start_held && w.select_held {
                let since = *w.chord_since.get_or_insert(now);
                if now.duration_since(since).as_secs_f64() >= hold_sec {
                    let _ = Command::new(&stop_bin)
                        .arg(slug)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    return;
                }
            } else {
                w.chord_since = None;
            }
        }
    }
}

pub fn cli_main(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: split-chord <slug> <sid> <hold_sec> <event_path...>");
        return 0;
    }
    if args.len() < 4 {
        return 1;
    }
    let slug = &args[0];
    if !valid_slug(slug) {
        return 1;
    }
    let sid = &args[1];
    let Ok(hold_sec) = args[2].parse::<f64>() else {
        return 1;
    };
    if !hold_sec.is_finite() {
        return 1;
    }
    run_chord(slug, sid, hold_sec, &args[3..]);
    0
}
