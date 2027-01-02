//! `ratatui 0.30` SSH / Konsole TUI for SplitGames with `Drop` terminal guard.

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};
use split_core::config::{GameConfig, load_all_games_with_warnings};
use split_core::handler_plan::{
    load_recipe_v2_for_slug, load_saved_recipe_options, reset_recipe_options, save_recipe_options,
};
use split_core::paths::SplitPaths;
use split_handler_spec::{
    CapabilityTier, OptionType, RecipeV2, option_default_string,
    resolve_recipe_options, validate_option_value,
};
use std::collections::{BTreeMap, BTreeSet};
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

/// Spawns a command on a background thread with a deadline and returns
/// a receiver for its result; kill/wait failures are reported in the
/// message instead of swallowed. The caller must poll the receiver
/// instead of blocking the UI event loop.
fn run_command_background(mut cmd: Command, timeout_secs: u64) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
        let result = match cmd.spawn() {
            Ok(mut child) => loop {
                match child.try_wait() {
                    Ok(Some(status)) => break format!("rc={}", status.code().unwrap_or(1)),
                    Ok(None) if std::time::Instant::now() >= deadline => {
                        if let Err(e) = child.kill() {
                            break format!("timeout kill failed: {e}");
                        }
                        match child.wait() {
                            Ok(s) => break format!("timeout rc={}", s.code().unwrap_or(1)),
                            Err(e) => break format!("timeout wait failed: {e}"),
                        }
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                    Err(e) => break format!("error: {e}"),
                }
            },
            Err(e) => format!("error: {e}"),
        };
        let _ = tx.send(result);
    });
    rx
}

/// Runs a command on a background thread with a deadline; kill/wait
/// failures are reported in the returned message instead of swallowed.
fn run_command_timeout(cmd: Command, timeout_secs: u64) -> String {
    run_command_background(cmd, timeout_secs)
        .recv_timeout(Duration::from_secs(timeout_secs + 2))
        .unwrap_or_else(|_| "command thread did not report".to_string())
}

#[derive(Debug)]
enum PendingKind {
    TileSwap,
    StopAll,
    StopSelected(String),
}

struct PendingCommand {
    rx: std::sync::mpsc::Receiver<String>,
    kind: PendingKind,
}

fn bin_path(paths: &SplitPaths, name: &str) -> PathBuf {
    let p = paths.bin_dir().join(name);
    if p.is_file() {
        p
    } else {
        PathBuf::from(name)
    }
}

struct RecipeUiState {
    recipe: RecipeV2,
    tier: CapabilityTier,
    values: BTreeMap<String, String>,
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
    recipe_state: Option<RecipeUiState>,
    opt_mode: bool,
    opt_sel: usize,
    opt_editing_text: bool,
    opt_text_buf: String,
    msg: String,
    quit: bool,
    pending: Option<PendingCommand>,
}

const DEFAULT_HELP: &str = "j/k sel | 1-4 P | v layout | s split | g gs | n netns | w wm | p swap | o opts | Enter launch | x stop | X all | t tile-swap | r ref | q quit";
const OPTS_HELP: &str = "j/k opt | Space/Enter toggle/edit | Left/Right -/+ | d reset defaults | o/Esc back";

impl App {
    fn new(paths: SplitPaths) -> Self {
        let (games, load_warns) = load_all_games_with_warnings(&paths);
        let warn_msg = if load_warns.is_empty() {
            None
        } else {
            Some(format!("Warnings: {}", load_warns.join("; ")))
        };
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
            recipe_state: None,
            opt_mode: false,
            opt_sel: 0,
            opt_editing_text: false,
            opt_text_buf: String::new(),
            msg: DEFAULT_HELP.to_string(),
            quit: false,
            pending: None,
        };
        app.sync_from_selected();
        if let Some(w) = warn_msg {
            app.msg = w;
        }
        app
    }

    fn sync_from_selected(&mut self) {
        self.opt_mode = false;
        self.opt_sel = 0;
        self.opt_editing_text = false;
        self.opt_text_buf.clear();
        self.recipe_state = None;
        if let Some((sg, cfg)) = self.games.get(self.sel) {
            self.netns = cfg.netns.unwrap_or(false);
            self.players = cfg.players.unwrap_or(2).clamp(1, 4);
            self.vertical = cfg.vertical_2p.unwrap_or(true);
            if let Ok(Some((_, resolved))) = load_recipe_v2_for_slug(&self.paths, sg) {
                let saved = load_saved_recipe_options(&self.paths, sg);
                let values = resolve_recipe_options(&resolved.recipe, &saved)
                    .unwrap_or_else(|_| {
                        resolved
                            .recipe
                            .options
                            .iter()
                            .map(|o| (o.id.clone(), option_default_string(o)))
                            .collect()
                    });
                self.recipe_state = Some(RecipeUiState {
                    recipe: resolved.recipe,
                    tier: resolved.computed_tier,
                    values,
                });
            }
        }
    }

    fn selected_slug(&self) -> Option<&str> {
        self.games.get(self.sel).map(|(s, _)| s.as_str())
    }

    /// Runs `split-tile`/`split-stop` on a background thread so the UI
    /// event loop is not frozen for up to 10s; the result is drained
    /// by `poll_pending` in the main loop.
    fn spawn_background_command(&mut self, cmd: Command, kind: PendingKind) {
        let msg = match &kind {
            PendingKind::TileSwap => "Screen swap running…".to_string(),
            PendingKind::StopAll => "Stopping all…".to_string(),
            PendingKind::StopSelected(sg) => format!("Stopping {sg}…"),
        };
        self.msg = msg;
        self.pending = Some(PendingCommand {
            rx: run_command_background(cmd, 10),
            kind,
        });
    }

    fn poll_pending(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending.rx.try_recv() {
            Ok(res) => {
                self.msg = match pending.kind {
                    PendingKind::TileSwap => {
                        if res == "rc=0" {
                            "Screen swap sent.".to_string()
                        } else {
                            format!("Screen swap failed ({res}).")
                        }
                    }
                    PendingKind::StopAll => {
                        if res == "rc=0" {
                            "Stopped all.".to_string()
                        } else {
                            format!("Stop all failed ({res}).")
                        }
                    }
                    PendingKind::StopSelected(sg) => {
                        if res == "rc=0" {
                            format!("Stopped {sg}.")
                        } else {
                            format!("Stop {sg} failed ({res}).")
                        }
                    }
                };
            }
            Err(_) => self.pending = Some(pending),
        }
    }

    fn persist_option(&mut self, id: &str, new_val: String) {
        let Some(sg) = self.selected_slug().map(str::to_string) else {
            return;
        };
        let Some(st) = &mut self.recipe_state else {
            return;
        };
        let Some(spec) = st.recipe.options.iter().find(|o| o.id == id).cloned() else {
            return;
        };
        let normalized = match validate_option_value(&spec, &new_val) {
            Ok(v) => v,
            Err(e) => {
                self.msg = format!("Invalid '{}': {e}", spec.id);
                return;
            }
        };
        let mut next = st.values.clone();
        next.insert(spec.id.clone(), normalized.clone());
        match save_recipe_options(&self.paths, &sg, &st.recipe, &next) {
            Ok(saved) => {
                st.values = saved;
                self.msg = format!("Saved {} = {normalized}", spec.id);
            }
            Err(e) => {
                self.msg = format!("Save failed: {e}");
            }
        }
    }

    fn step_selected_option(&mut self, dir: i64, start_text_edit: bool) {
        let Some((spec, cur)) = self.recipe_state.as_ref().and_then(|st| {
            let opt = st.recipe.options.get(self.opt_sel)?;
            let val = st
                .values
                .get(&opt.id)
                .cloned()
                .unwrap_or_else(|| option_default_string(opt));
            Some((opt.clone(), val))
        }) else {
            return;
        };

        match spec.option_type {
            OptionType::Bool => {
                let next = if cur == "true" { "false" } else { "true" };
                self.persist_option(&spec.id, next.to_string());
            }
            OptionType::Enum => {
                if spec.choices.is_empty() {
                    return;
                }
                let pos = spec.choices.iter().position(|c| c == &cur).unwrap_or(0);
                let len = spec.choices.len();
                let next_idx = if dir < 0 {
                    (pos + len - 1) % len
                } else {
                    (pos + 1) % len
                };
                self.persist_option(&spec.id, spec.choices[next_idx].clone());
            }
            OptionType::Int => {
                let Ok(cur_n) = cur.parse::<i64>() else {
                    self.msg = format!("Invalid integer for {}: {cur}", spec.id);
                    return;
                };
                let delta = if dir == 0 { 1 } else { dir };
                let mut next = cur_n.saturating_add(delta);
                if let Some(lo) = spec.min {
                    next = next.max(lo);
                }
                if let Some(hi) = spec.max {
                    next = next.min(hi);
                }
                self.persist_option(&spec.id, next.to_string());
            }
            OptionType::String => {
                if start_text_edit {
                    self.opt_editing_text = true;
                    self.opt_text_buf = cur;
                    self.msg = format!("Editing '{}' (Enter=save, Esc=cancel)", spec.id);
                }
            }
        }
    }

    fn handle_opt_key(&mut self, code: KeyCode) {
        if self.opt_editing_text {
            match code {
                KeyCode::Esc => {
                    self.opt_editing_text = false;
                    self.opt_text_buf.clear();
                    self.msg = OPTS_HELP.to_string();
                }
                KeyCode::Enter => {
                    let id = self
                        .recipe_state
                        .as_ref()
                        .and_then(|st| st.recipe.options.get(self.opt_sel))
                        .map(|o| o.id.clone());
                    let val = std::mem::take(&mut self.opt_text_buf);
                    self.opt_editing_text = false;
                    if let Some(id) = id {
                        self.persist_option(&id, val);
                    }
                }
                KeyCode::Backspace => {
                    self.opt_text_buf.pop();
                }
                KeyCode::Char(c) if !c.is_control() && self.opt_text_buf.len() < 512 => {
                    self.opt_text_buf.push(c);
                }
                _ => {}
            }
            return;
        }

        let count = self
            .recipe_state
            .as_ref()
            .map_or(0, |st| st.recipe.options.len());
        match code {
            KeyCode::Char('q') | KeyCode::Char('o') | KeyCode::Esc => {
                self.opt_mode = false;
                self.msg = DEFAULT_HELP.to_string();
            }
            KeyCode::Char('j') | KeyCode::Down if count > 0 => {
                self.opt_sel = (self.opt_sel + 1) % count;
            }
            KeyCode::Char('k') | KeyCode::Up if count > 0 => {
                self.opt_sel = (self.opt_sel + count - 1) % count;
            }
            KeyCode::Char(' ') | KeyCode::Enter => self.step_selected_option(1, true),
            KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => {
                self.step_selected_option(1, false);
            }
            KeyCode::Left | KeyCode::Char('-') => self.step_selected_option(-1, false),
            KeyCode::Char('d') => {
                if let (Some(sg), Some(st)) = (
                    self.selected_slug().map(str::to_string),
                    self.recipe_state.as_mut(),
                ) {
                    match reset_recipe_options(&self.paths, &sg, &st.recipe) {
                        Ok(defaults) => {
                            st.values = defaults;
                            self.msg = format!("Reset {sg} recipe options to defaults.");
                        }
                        Err(e) => self.msg = format!("Reset failed: {e}"),
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_key(&mut self, code: KeyCode) {
        if self.opt_mode {
            self.handle_opt_key(code);
            return;
        }
        match code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('o') => {
                let has_opts = self
                    .recipe_state
                    .as_ref()
                    .is_some_and(|st| !st.recipe.options.is_empty());
                if has_opts {
                    self.opt_mode = true;
                    self.opt_sel = 0;
                    self.msg = OPTS_HELP.to_string();
                } else {
                    self.msg = "No recipe.toml v2 [[options]] for selected game.".to_string();
                }
            }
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
                if !load_warns.is_empty() {
                    self.msg = format!("Refreshed. Warnings: {}", load_warns.join("; "));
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
                let mut tile_cmd = Command::new(bin_path(&self.paths, "split-tile")); tile_cmd.arg("swap");
                self.spawn_background_command(tile_cmd, PendingKind::TileSwap);
            }
            KeyCode::Char('X') => {
                self.spawn_background_command(
                    Command::new(bin_path(&self.paths, "split-stop")),
                    PendingKind::StopAll,
                );
            }
            KeyCode::Char('x') if !self.games.is_empty() => {
                let sg = self.games[self.sel].0.clone();
                let mut stop_cmd = Command::new(bin_path(&self.paths, "split-stop")); stop_cmd.arg("--"); stop_cmd.arg(&sg);
                self.spawn_background_command(stop_cmd, PendingKind::StopSelected(sg));
            }
            KeyCode::Enter | KeyCode::Char('l') if !self.games.is_empty() => {
                let sg = self.games[self.sel].0.clone();
                let mut cmd = Command::new(bin_path(&self.paths, "split-run"));
                cmd.args([
                    "--",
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
                let res = run_command_timeout(cmd, 10);
                self.msg = if res == "rc=0" {
                    format!("Launched {sg} (rc=0)")
                } else {
                    format!("Launch failed ({res})")
                };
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
        app.poll_pending();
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

                if app.opt_mode
                    && let Some(st) = &app.recipe_state
                {
                    let title = format!(
                        "Recipe Options — {} ({}) [{}]",
                        st.recipe.meta.name, st.recipe.meta.version, st.tier
                    );
                    let items: Vec<ListItem> = st
                        .recipe
                        .options
                        .iter()
                        .enumerate()
                        .map(|(idx, opt)| {
                            let val = if app.opt_editing_text && idx == app.opt_sel {
                                format!("{}|", app.opt_text_buf)
                            } else {
                                st.values
                                    .get(&opt.id)
                                    .cloned()
                                    .unwrap_or_else(|| option_default_string(opt))
                            };
                            let meta = match opt.option_type {
                                OptionType::Bool => "[bool]".to_string(),
                                OptionType::Enum => {
                                    format!("[enum: {}]", opt.choices.join("/"))
                                }
                                OptionType::Int => format!(
                                    "[int {}..{}]",
                                    opt.min.map_or("-inf".into(), |m| m.to_string()),
                                    opt.max.map_or("+inf".into(), |m| m.to_string())
                                ),
                                OptionType::String => opt
                                    .pattern
                                    .as_deref()
                                    .map_or_else(|| "[string]".into(), |p| format!("[re:{p}]")),
                            };
                            ListItem::new(format!(
                                "{} ({}) = {}   {}",
                                opt.label, opt.id, val, meta
                            ))
                        })
                        .collect();
                    let list = List::new(items)
                        .block(Block::default().borders(Borders::ALL).title(title))
                        .highlight_symbol("> ")
                        .highlight_style(
                            Style::default()
                                .bg(Color::Blue)
                                .fg(Color::White)
                                .add_modifier(Modifier::BOLD),
                        );
                    let mut state = ListState::default();
                    if !st.recipe.options.is_empty() {
                        state.select(Some(app.opt_sel.min(st.recipe.options.len() - 1)));
                    }
                    f.render_stateful_widget(list, chunks[1], &mut state);
                } else if app.games.is_empty() {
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

                let recipe_summary = app
                    .recipe_state
                    .as_ref()
                    .filter(|st| !st.recipe.options.is_empty())
                    .map(|st| {
                        let pairs: Vec<String> = st
                            .recipe
                            .options
                            .iter()
                            .take(3)
                            .map(|o| {
                                let v = st
                                    .values
                                    .get(&o.id)
                                    .map(String::as_str)
                                    .unwrap_or("");
                                format!("{}={v}", o.id)
                            })
                            .collect();
                        format!("  |  Recipe[{}]: {}", st.tier, pairs.join(", "))
                    })
                    .unwrap_or_default();
                let opts_line = format!(
                    "P:{}  Layout:{}  Split:{}  GS:{}  Netns:{}  WM:{}  SwapPads:{}{}",
                    app.players,
                    if app.vertical { "vert" } else { "horiz" },
                    app.fsplit,
                    app.use_gs,
                    app.netns,
                    WMS[app.wm_i],
                    app.swap_p,
                    recipe_summary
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
            app.msg = "Draw error: terminal write failed.".to_string();
            break;
        }

        match event::poll(Duration::from_millis(250)) {
            Ok(true) => match event::read() {
                Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                    app.handle_key(key.code);
                }
                Ok(_) => {}
                Err(e) => app.msg = format!("Event read error: {e}"),
            },
            Ok(false) => {}
            Err(e) => app.msg = format!("Event poll error: {e}"),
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
        // Background stop: drain the pending result instead of blocking.
        for _ in 0..100 {
            if app.pending.is_none() {
                break;
            }
            app.poll_pending();
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.pending.is_none(), "background stop did not finish");
        assert!(app.msg.contains("failed (rc=2)"), "got: {}", app.msg);
    }

    #[test]
    fn recipe_options_editor_toggles_validates_persists_and_resets() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        fs::create_dir_all(paths.games_dir()).unwrap();
        fs::write(
            paths.game_json("cod-bo2-plutonium"),
            r#"{"name":"BO2","players":2,"vertical_2p":true}"#,
        )
        .unwrap();
        let handler_dir = paths.handlers_dir().join("custom-opts");
        fs::create_dir_all(&handler_dir).unwrap();
        fs::write(
            paths.game_json("custom-opts"),
            r#"{"name":"Custom Opts","players":2}"#,
        )
        .unwrap();
        fs::write(
            handler_dir.join("recipe.toml"),
            r#"
schema = "splitgames.recipe/v2"
options = [
  { id = "ui_scale", type = "bool", default = true, label = "Large UI" },
  { id = "mode", type = "enum", default = "coop", label = "Mode", choices = ["coop", "versus"] },
  { id = "port", type = "int", default = 4981, label = "Port", min = 4980, max = 4982 },
  { id = "tag", type = "string", default = "room1", label = "Tag", pattern = "^[a-z0-9_]{1,8}$" },
]
[meta]
slug = "custom-opts"
name = "Custom Opts"
version = "2.0.0"
min_players = 2
max_players = 4
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "none"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "480"
umu_store = "steam"
args = ["-mode", "{opt.mode}", "-port", "{opt.port}", "-tag", "{opt.tag}"]
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();

        let mut app = App::new(paths.clone());
        let custom_idx = app
            .games
            .iter()
            .position(|(s, _)| s == "custom-opts")
            .unwrap();
        app.sel = custom_idx;
        app.sync_from_selected();
        assert!(app.recipe_state.is_some());

        app.handle_key(KeyCode::Char('o'));
        assert!(app.opt_mode);

        // Option 0: bool toggle true -> false
        app.handle_key(KeyCode::Char(' '));
        assert_eq!(
            app.recipe_state.as_ref().unwrap().values["ui_scale"],
            "false"
        );

        // Option 1: enum coop -> versus
        app.handle_key(KeyCode::Char('j'));
        app.handle_key(KeyCode::Right);
        assert_eq!(app.recipe_state.as_ref().unwrap().values["mode"], "versus");

        // Option 2: int 4981 -> 4982 -> clamped at max 4982
        app.handle_key(KeyCode::Char('j'));
        app.handle_key(KeyCode::Right);
        app.handle_key(KeyCode::Right);
        assert_eq!(app.recipe_state.as_ref().unwrap().values["port"], "4982");

        // Option 3: string invalid regex rejected, valid regex persisted
        app.handle_key(KeyCode::Char('j'));
        app.handle_key(KeyCode::Enter);
        assert!(app.opt_editing_text);
        app.opt_text_buf = "BAD!".to_string();
        app.handle_key(KeyCode::Enter);
        assert!(app.msg.contains("Invalid 'tag'"), "got: {}", app.msg);
        assert_eq!(app.recipe_state.as_ref().unwrap().values["tag"], "room1");

        app.handle_key(KeyCode::Enter);
        app.opt_text_buf = "lan_2".to_string();
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.recipe_state.as_ref().unwrap().values["tag"], "lan_2");

        // Reload persisted options from disk
        let reloaded = load_saved_recipe_options(&paths, "custom-opts");
        assert_eq!(reloaded["ui_scale"], "false");
        assert_eq!(reloaded["mode"], "versus");
        assert_eq!(reloaded["port"], "4982");
        assert_eq!(reloaded["tag"], "lan_2");

        // Reset defaults
        app.handle_key(KeyCode::Char('d'));
        assert_eq!(
            app.recipe_state.as_ref().unwrap().values["ui_scale"],
            "true"
        );
        assert_eq!(app.recipe_state.as_ref().unwrap().values["mode"], "coop");
        app.handle_key(KeyCode::Esc);
        assert!(!app.opt_mode);
    }
}
