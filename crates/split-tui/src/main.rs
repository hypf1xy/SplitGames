//! `ratatui 0.30` SSH / Konsole TUI for SplitGames with `Drop` terminal guard.

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};
use split_core::config::{GameConfig, load_all_games_with_warnings};
use split_core::paths::SplitPaths;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

const WMS: &[&str] = &["auto", "kwin", "hyprland", "niri"];

struct RestoreGuard;
impl Drop for RestoreGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn active_slugs(paths: &SplitPaths) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Ok(rd) = fs::read_dir(paths.run_dir()) {
        for e in rd.flatten() {
            let nm = e.file_name().to_string_lossy().into_owned();
            if let Some(slug) = nm.strip_suffix(".session") {
                out.insert(slug.to_string());
            }
        }
    }
    out
}

fn bin_path(paths: &SplitPaths, name: &str) -> PathBuf {
    let p = paths.bin_dir().join(name);
    if p.is_file() {
        p
    } else {
        PathBuf::from(name)
    }
}

struct App {
    paths: SplitPaths,
    games: Vec<(String, GameConfig)>,
    sel: usize,
    players: u8,
    vertical: bool,
    fsplit: bool,
    use_gs: bool,
    netns: bool,
    wm_i: usize,
    swap_p: bool,
    msg: String,
    quit: bool,
}

impl App {
    fn new(paths: SplitPaths) -> Self {
        let (games, load_warns) = load_all_games_with_warnings(&paths);
        for w in &load_warns {
            eprintln!("[split-tui] WARN: {w}");
        }
        let mut app = Self {
            paths,
            games,
            sel: 0,
            players: 2,
            vertical: true,
            fsplit: false,
            use_gs: true,
            netns: false,
            wm_i: 0,
            swap_p: false,
            msg: "j/k sel | 1-4 P | v layout | s split | g gs | n netns | w wm | p swap | Enter launch | x stop | X all | t tile-swap | r ref | q quit".to_string(),
            quit: false,
        };
        app.sync_from_selected();
        app
    }

    fn sync_from_selected(&mut self) {
        if let Some((_, cfg)) = self.games.get(self.sel) {
            self.netns = cfg.netns.unwrap_or(false);
            self.players = cfg.players.unwrap_or(2).clamp(1, 4);
            self.vertical = cfg.vertical_2p.unwrap_or(true);
        }
    }

    fn handle_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('j') | KeyCode::Down if !self.games.is_empty() => {
                self.sel = (self.sel + 1) % self.games.len();
                self.sync_from_selected();
            }
            KeyCode::Char('k') | KeyCode::Up if !self.games.is_empty() => {
                self.sel = (self.sel + self.games.len() - 1) % self.games.len();
                self.sync_from_selected();
            }
            KeyCode::Char('1') => self.players = 1,
            KeyCode::Char('2') => self.players = 2,
            KeyCode::Char('3') => self.players = 3,
            KeyCode::Char('4') => self.players = 4,
            KeyCode::Char('v') => self.vertical = !self.vertical,
            KeyCode::Char('s') => self.fsplit = !self.fsplit,
            KeyCode::Char('g') => self.use_gs = !self.use_gs,
            KeyCode::Char('n') => self.netns = !self.netns,
            KeyCode::Char('w') => self.wm_i = (self.wm_i + 1) % WMS.len(),
            KeyCode::Char('p') => self.swap_p = !self.swap_p,
            KeyCode::Char('r') => {
                let (games, load_warns) = load_all_games_with_warnings(&self.paths);
                for w in &load_warns {
                    eprintln!("[split-tui] WARN: {w}");
                }
                self.games = games;
                if !self.games.is_empty() {
                    self.sel = self.sel.min(self.games.len() - 1);
                } else {
                    self.sel = 0;
                }
                self.sync_from_selected();
                self.msg = "Refreshed.".to_string();
            }
            KeyCode::Char('t') => {
                self.msg = match Command::new(bin_path(&self.paths, "split-tile"))
                    .arg("swap")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                {
                    Ok(s) if s.success() => "Screen swap sent.".to_string(),
                    Ok(s) => format!("Screen swap failed (rc={}).", s.code().unwrap_or(1)),
                    Err(e) => format!("Screen swap error: {e}"),
                };
            }
            KeyCode::Char('X') => {
                self.msg = match Command::new(bin_path(&self.paths, "split-stop"))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                {
                    Ok(s) if s.success() => "Stopped all.".to_string(),
                    Ok(s) => format!("Stop all failed (rc={}).", s.code().unwrap_or(1)),
                    Err(e) => format!("Stop all error: {e}"),
                };
            }
            KeyCode::Char('x') if !self.games.is_empty() => {
                let sg = self.games[self.sel].0.clone();
                self.msg = match Command::new(bin_path(&self.paths, "split-stop"))
                    .arg(&sg)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                {
                    Ok(s) if s.success() => format!("Stopped {sg}."),
                    Ok(s) => format!("Stop {sg} failed (rc={}).", s.code().unwrap_or(1)),
                    Err(e) => format!("Stop {sg} error: {e}"),
                };
            }
            KeyCode::Enter | KeyCode::Char('l') if !self.games.is_empty() => {
                let sg = self.games[self.sel].0.clone();
                let mut cmd = Command::new(bin_path(&self.paths, "split-run"));
                cmd.args([
                    sg.as_str(),
                    "--players",
                    &self.players.to_string(),
                    if self.vertical {
                        "--vertical"
                    } else {
                        "--horizontal"
                    },
                ]);
                if self.fsplit {
                    cmd.arg("--split");
                }
                if !self.use_gs {
                    cmd.arg("--no-gamescope");
                }
                cmd.arg(if self.netns { "--netns" } else { "--no-netns" });
                if self.swap_p {
                    cmd.arg("--swap-pads");
                }
                if WMS[self.wm_i] != "auto" {
                    cmd.args(["--wm", WMS[self.wm_i]]);
                }
                match cmd.output() {
                    Ok(out) if out.status.success() => {
                        self.msg = format!("Launched {sg} (rc=0)");
                    }
                    Ok(out) => {
                        let rc = out.status.code().unwrap_or(1);
                        self.msg = format!("Failed (rc={rc})");
                    }
                    Err(e) => {
                        self.msg = format!("Launch error: {e}");
                    }
                }
            }
            _ => {}
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Ok(paths) = SplitPaths::from_env() else {
        eprintln!("ERROR: HOME is not set.");
        return ExitCode::FAILURE;
    };
    if args.iter().any(|a| a == "--smoke") {
        let (games, load_warns) = load_all_games_with_warnings(&paths);
        for w in &load_warns {
            eprintln!("[split-tui] WARN: {w}");
        }
        println!("split-tui OK ({} games)", games.len());
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: split-tui [--smoke]");
        return ExitCode::SUCCESS;
    }

    let mut terminal = ratatui::init();
    let _guard = RestoreGuard;
    let mut app = App::new(paths);

    while !app.quit {
        let active = active_slugs(&app.paths);
        if terminal
            .draw(|f| {
                let chunks = Layout::vertical([
                    Constraint::Length(3),
                    Constraint::Min(3),
                    Constraint::Length(3),
                    Constraint::Length(3),
                ])
                .split(f.area());

                let header = Paragraph::new(Line::from(vec![Span::styled(
                    "SplitGames TUI",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )]))
                .block(Block::default().borders(Borders::ALL));
                f.render_widget(header, chunks[0]);

                if app.games.is_empty() {
                    let empty = Paragraph::new("No configured games.")
                        .block(Block::default().borders(Borders::ALL).title("Games"));
                    f.render_widget(empty, chunks[1]);
                } else {
                    let items: Vec<ListItem> = app
                        .games
                        .iter()
                        .map(|(sg, cfg)| {
                            let tag = if active.contains(sg) { "[RUN]" } else { "[   ]" };
                            let style = if active.contains(sg) {
                                Style::default().fg(Color::Green)
                            } else {
                                Style::default()
                            };
                            ListItem::new(format!("{tag} {} ({sg})", cfg.display_name(sg)))
                                .style(style)
                        })
                        .collect();
                    let list = List::new(items)
                        .block(Block::default().borders(Borders::ALL).title("Games"))
                        .highlight_symbol("> ")
                        .highlight_style(
                            Style::default()
                                .bg(Color::Blue)
                                .fg(Color::White)
                                .add_modifier(Modifier::BOLD),
                        );
                    let mut state = ListState::default();
                    state.select(Some(app.sel.min(app.games.len() - 1)));
                    f.render_stateful_widget(list, chunks[1], &mut state);
                }

                let opts_line = format!(
                    "P:{}  Layout:{}  Split:{}  GS:{}  Netns:{}  WM:{}  SwapPads:{}",
                    app.players,
                    if app.vertical { "vert" } else { "horiz" },
                    app.fsplit,
                    app.use_gs,
                    app.netns,
                    WMS[app.wm_i],
                    app.swap_p
                );
                let opts = Paragraph::new(opts_line)
                    .style(Style::default().add_modifier(Modifier::BOLD))
                    .block(Block::default().borders(Borders::ALL).title("Options"));
                f.render_widget(opts, chunks[2]);

                let help = Paragraph::new(app.msg.as_str())
                    .block(Block::default().borders(Borders::ALL));
                f.render_widget(help, chunks[3]);
            })
            .is_err()
        {
            break;
        }

        if event::poll(Duration::from_millis(250)).unwrap_or(false)
            && let Ok(Event::Key(key)) = event::read()
            && key.kind == KeyEventKind::Press
        {
            app.handle_key(key.code);
        }
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!(
                "split-tui-test-{}-{}",
                std::process::id(),
                n
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn refresh_resyncs_selected_game_config_and_stop_reports_error() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        fs::create_dir_all(paths.games_dir()).unwrap();
        fs::write(
            paths.game_json("demo"),
            r#"{"name":"Demo","players":2,"vertical_2p":true,"netns":false}"#,
        )
        .unwrap();

        let mut app = App::new(paths.clone());
        assert_eq!(app.players, 2);
        assert!(app.vertical);
        assert!(!app.netns);

        fs::write(
            paths.game_json("demo"),
            r#"{"name":"Demo","players":4,"vertical_2p":false,"netns":true}"#,
        )
        .unwrap();
        app.handle_key(KeyCode::Char('r'));
        assert_eq!(app.players, 4);
        assert!(!app.vertical);
        assert!(app.netns);

        let bad_paths = SplitPaths::from_roots(
            td.path().join("nobin"),
            td.path(),
            td.path(),
            td.path(),
        );
        app.paths = bad_paths.clone();
        let fake_bin = bad_paths.bin_dir().join("split-stop");
        fs::create_dir_all(fake_bin.parent().unwrap()).unwrap();
        fs::write(&fake_bin, "#!/bin/sh\nexit 2\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        app.handle_key(KeyCode::Char('X'));
        assert!(app.msg.contains("failed (rc=2)"), "got: {}", app.msg);
    }
}
