//! Wayland-native backdrop curtain using `zwlr_layer_shell_v1` (KWin 6.7+ v5 compatible).

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SigHandler, Signal, signal};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_output, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use split_core::validate::{valid_hex_color, valid_slug};
use std::fs;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

static EXIT_FLAG: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: i32) {
    EXIT_FLAG.store(true, Ordering::Relaxed);
}

#[derive(Clone, Debug)]
struct Config {
    divider: i32,
    color_rgb: (u8, u8, u8),
    players: u8,
    vertical: bool,
    layout_mode: String,
    session_file: PathBuf,
    sid: String,
    ready_fd: Option<i32>,
}

struct BackdropApp {
    registry_state: RegistryState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    width: u32,
    height: u32,
    configured: bool,
    exit: bool,
    cfg: Config,
}

impl BackdropApp {
    fn draw(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let w = self.width as i32;
        let h = self.height as i32;
        let stride = w * 4;
        let needed = (stride as usize).saturating_mul(h as usize);
        if self.pool.len() < needed {
            let _ = self.pool.resize(needed);
        }
        let Ok((buffer, canvas)) =
            self.pool
                .create_buffer(w, h, stride, wl_shm::Format::Argb8888)
        else {
            return;
        };

        // Pure opaque black background: little-endian ARGB8888 = [B, G, R, A]
        for px in canvas.as_chunks_mut::<4>().0 {
            *px = [0, 0, 0, 0xFF];
        }

        let d = self.cfg.divider;
        let players = self.cfg.players;
        if d > 0 && players > 1 {
            let (r, g, b) = self.cfg.color_rgb;
            let px_val = [b, g, r, 0xFF];
            let mut fill_rect = |x: i32, y: i32, rw: i32, rh: i32| {
                let x0 = x.max(0).min(w);
                let y0 = y.max(0).min(h);
                let x1 = x.saturating_add(rw).max(0).min(w);
                let y1 = y.saturating_add(rh).max(0).min(h);
                for yy in y0..y1 {
                    let row_start = (yy as usize) * (stride as usize);
                    for xx in x0..x1 {
                        let off = row_start + (xx as usize) * 4;
                        if off + 4 <= canvas.len() {
                            canvas[off..off + 4].copy_from_slice(&px_val);
                        }
                    }
                }
            };

            if players == 2 && self.cfg.vertical {
                fill_rect((w / 2) - d, 0, d * 2, h);
            } else if players == 2 {
                fill_rect(0, (h / 2) - d, w, d * 2);
            } else if players == 3 && self.cfg.layout_mode == "3x1" {
                fill_rect((w / 3) - d, 0, d * 2, h);
                fill_rect(((w * 2) / 3) - d, 0, d * 2, h);
            } else if players == 3 && self.cfg.layout_mode == "1x3" {
                fill_rect(0, (h / 3) - d, w, d * 2);
                fill_rect(0, ((h * 2) / 3) - d, w, d * 2);
            } else if players == 3 {
                fill_rect(0, (h / 2) - d, w, d * 2);
                fill_rect((w / 2) - d, h / 2, d * 2, h / 2);
            } else {
                fill_rect((w / 2) - d, 0, d * 2, h);
                fill_rect(0, (h / 2) - d, w, d * 2);
            }
        }

        let surf = self.layer.wl_surface();
        surf.damage_buffer(0, 0, w, h);
        let _ = buffer.attach_to(surf);
        surf.commit();
    }
}

impl CompositorHandler for BackdropApp {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }
    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }
    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for BackdropApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
    fn update_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
}

impl ShmHandler for BackdropApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl LayerShellHandler for BackdropApp {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let (cw, ch) = configure.new_size;
        self.width = if cw > 0 { cw } else { 1920 };
        self.height = if ch > 0 { ch } else { 1080 };
        self.configured = true;
        self.draw();
    }
}

impl ProvidesRegistryState for BackdropApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers!(OutputState);
}

delegate_registry!(BackdropApp);
delegate_dispatch2!(BackdropApp);

fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    if !hex.starts_with('#') || hex.len() != 7 || !hex.is_ascii() {
        return (0, 0, 0);
    }
    let r = hex.get(1..3).and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(0);
    let g = hex.get(3..5).and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(0);
    let b = hex.get(5..7).and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(0);
    (r, g, b)
}

fn session_alive(cfg: &Config) -> bool {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(meta) = fs::symlink_metadata(&cfg.session_file) else {
        return false;
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 256 {
        return false;
    }
    let Ok(mut f) = fs::OpenOptions::new()
        .read(true)
        .custom_flags((nix::fcntl::OFlag::O_NOFOLLOW | nix::fcntl::OFlag::O_NONBLOCK).bits())
        .open(&cfg.session_file)
    else {
        return false;
    };
    let mut s = String::new();
    if f.read_to_string(&mut s).is_err() {
        return false;
    }
    s.trim() == cfg.sid
}

fn signal_ready_fd(ready_fd: &mut Option<i32>) {
    if let Some(fd) = ready_fd.take()
        && fd >= 3
    {
        // SAFETY: fd comes strictly from `--ready-fd >= 3` and is consumed once here.
        let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
        let _ = nix::unistd::write(borrowed, b"1\n");
        let _ = nix::unistd::close(fd);
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-backdrop <slug> <sid> [--divider PX] [--color #RRGGBB] [--players N] [--horizontal|--vertical] [--layout-mode auto|3x1|1x3] [--ready-fd FD]"
        );
        return ExitCode::SUCCESS;
    }
    if args.len() < 2 || !valid_slug(&args[0]) {
        return ExitCode::FAILURE;
    }
    let slug = &args[0];
    let sid = args[1].clone();
    let mut divider = 0i32;
    let mut color = "#000000".to_string();
    let mut players = 2u8;
    let mut vertical = true;
    let mut layout_mode = "auto".to_string();
    let mut ready_fd: Option<i32> = None;

    let mut i = 2;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--divider" && i + 1 < args.len() {
            if let Ok(n) = args[i + 1].parse::<i32>() {
                divider = n.clamp(0, 16);
            }
            i += 2;
        } else if a == "--color" && i + 1 < args.len() {
            if valid_hex_color(&args[i + 1]) {
                color = args[i + 1].clone();
            }
            i += 2;
        } else if a == "--players" && i + 1 < args.len() {
            if let Ok(n) = args[i + 1].parse::<u8>() {
                players = n.clamp(1, 4);
            }
            i += 2;
        } else if a == "--horizontal" {
            vertical = false;
            i += 1;
        } else if a == "--vertical" {
            vertical = true;
            i += 1;
        } else if a == "--layout-mode" && i + 1 < args.len() {
            layout_mode = args[i + 1].trim().to_lowercase();
            i += 2;
        } else if a == "--ready-fd" && i + 1 < args.len() {
            if let Ok(fd) = args[i + 1].parse::<i32>()
                && fd >= 3
            {
                ready_fd = Some(fd);
            }
            i += 2;
        } else {
            i += 1;
        }
    }

    let rt = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", nix::unistd::getuid())));
    let cfg = Config {
        divider,
        color_rgb: parse_hex_rgb(&color),
        players,
        vertical,
        layout_mode,
        session_file: rt.join("split-run").join(format!("{slug}.session")),
        sid,
        ready_fd,
    };

    EXIT_FLAG.store(false, Ordering::Relaxed);
    unsafe {
        let _ = signal(Signal::SIGTERM, SigHandler::Handler(on_signal));
        let _ = signal(Signal::SIGINT, SigHandler::Handler(on_signal));
    }

    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("[split-backdrop] ERROR: Cannot connect to Wayland display.");
        return ExitCode::FAILURE;
    };
    let Ok((globals, mut event_queue)) = registry_queue_init(&conn) else {
        eprintln!("[split-backdrop] ERROR: Wayland registry init failed.");
        return ExitCode::FAILURE;
    };
    let qh = event_queue.handle();
    let Ok(compositor) = CompositorState::bind(&globals, &qh) else {
        eprintln!("[split-backdrop] ERROR: wl_compositor unavailable.");
        return ExitCode::FAILURE;
    };
    let Ok(layer_shell) = LayerShell::bind(&globals, &qh) else {
        eprintln!("[split-backdrop] ERROR: zwlr_layer_shell_v1 unavailable.");
        return ExitCode::FAILURE;
    };
    let Ok(shm) = Shm::bind(&globals, &qh) else {
        eprintln!("[split-backdrop] ERROR: wl_shm unavailable.");
        return ExitCode::FAILURE;
    };
    let Ok(pool) = SlotPool::new(1920 * 1080 * 4, &shm) else {
        eprintln!("[split-backdrop] ERROR: Cannot create wl_shm SlotPool.");
        return ExitCode::FAILURE;
    };

    let surface = compositor.create_surface(&qh);
    // Empty input region so all mouse/touch clicks pass through to games/desktop
    if let Ok(empty_region) = Region::new(&compositor) {
        surface.set_input_region(Some(empty_region.wl_region()));
    }
    let layer = layer_shell.create_layer_surface(
        &qh,
        surface,
        Layer::Background,
        Some("splitgames-backdrop"),
        None,
    );
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.set_size(0, 0);
    layer.commit();

    let mut app = BackdropApp {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        layer,
        width: 0,
        height: 0,
        configured: false,
        exit: false,
        cfg,
    };

    let _ = event_queue.roundtrip(&mut app);
    if app.configured {
        signal_ready_fd(&mut app.cfg.ready_fd);
    }

    while !app.exit && !EXIT_FLAG.load(Ordering::Relaxed) {
        if !session_alive(&app.cfg) {
            break;
        }
        if event_queue.dispatch_pending(&mut app).is_err() {
            break;
        }
        if app.configured {
            signal_ready_fd(&mut app.cfg.ready_fd);
        }
        if conn.flush().is_err() {
            break;
        }
        if let Some(guard) = event_queue.prepare_read() {
            let borrowed_fd = guard.connection_fd();
            let mut pfd = [PollFd::new(borrowed_fd.as_fd(), PollFlags::POLLIN)];
            match poll(&mut pfd, PollTimeout::from(500u16)) {
                Ok(n) if n > 0 => {
                    let rev = pfd[0].revents().unwrap_or(PollFlags::empty());
                    if wayland_poll_should_exit(rev) {
                        drop(guard);
                        break;
                    }
                    let _ = guard.read();
                }
                Ok(_) => drop(guard),
                Err(nix::errno::Errno::EINTR) => drop(guard),
                Err(_) => {
                    drop(guard);
                    break;
                }
            }
        }
    }

    ExitCode::SUCCESS
}

fn wayland_poll_should_exit(revents: PollFlags) -> bool {
    revents.intersects(PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL)
        && !revents.contains(PollFlags::POLLIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_exit_check_handles_hangup_and_error() {
        assert!(wayland_poll_should_exit(PollFlags::POLLHUP));
        assert!(wayland_poll_should_exit(PollFlags::POLLERR));
        assert!(!wayland_poll_should_exit(PollFlags::POLLIN));
        assert!(!wayland_poll_should_exit(PollFlags::POLLIN | PollFlags::POLLHUP));
    }

    #[test]
    fn parse_hex_rgb_handles_valid_and_malformed_inputs() {
        assert_eq!(parse_hex_rgb("#0a1b2c"), (0x0a, 0x1b, 0x2c));
        assert_eq!(parse_hex_rgb(""), (0, 0, 0));
        assert_eq!(parse_hex_rgb("#123"), (0, 0, 0));
        assert_eq!(parse_hex_rgb("#éééé"), (0, 0, 0));
        assert_eq!(parse_hex_rgb("0011223"), (0, 0, 0));
    }

    #[test]
    fn signal_ready_fd_writes_once_and_closes() {
        use std::io::Read;
        use std::os::fd::IntoRawFd;
        let (r_fd, w_fd) = nix::unistd::pipe2(nix::fcntl::OFlag::O_CLOEXEC).expect("pipe2");
        let mut opt = Some(w_fd.into_raw_fd());
        signal_ready_fd(&mut opt);
        assert!(opt.is_none());
        let mut file = std::fs::File::from(r_fd);
        let mut buf = String::new();
        file.read_to_string(&mut buf).expect("read");
        assert_eq!(buf, "1\n");
    }
}
